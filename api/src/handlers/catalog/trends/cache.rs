//! The market trends' process-local memo: one computed set of response bodies per
//! `(game, window)` — every `min_price` floor's body from the one computation — shared by every
//! visitor until the prices it was computed from can have changed, plus one shared
//! [`Reference`] per game (the latest slice + catalog metadata every window of that game
//! compares against, read once per epoch rather than once per window).
//!
//! **Keyed on the game's analytics price epoch**
//! ([`crate::analytics_cache::AnalyticsCache::price_epoch`]), the counter every background pass
//! that writes prices or price history bumps when it finishes (the sync tick — snapshot
//! included — the TCGCSV backfill, the foil enrichment). The latest date itself is never a
//! half-written capture (the reference reads the completed-capture stamp,
//! [`crate::catalog::capture_state`]), so what the epoch adds is turnover: the bump at a pass's
//! end makes the next read recompute over what it wrote.
//!
//! **The [`BODY_TTL`] age-out stays as a backstop, deliberately.** The epoch does not move on
//! every instance that serves this memo: the in-process analytics backend's counter is
//! per-process, so on a multi-instance deploy without Redis only the instance that ran the
//! pass sees its bump (a follower's epoch never moves); a Redis bump that fails is only
//! logged; and the backfill and foil enrichment move prices without a capture stamp. So a
//! memo — body or reference — answers at most `BODY_TTL` after its reference was read,
//! whatever the epoch says. A degraded backend (`None` epoch) keys on the TTL alone — never a
//! per-request recompute, so a cache outage can't turn a public, unauthed read into a
//! whole-catalog scan per hit. The hourly recompute that costs on an instance whose epoch is
//! trustworthy is one reference read plus a baseline slice per window opened (see
//! `docs/tradeoffs.md` §Market trends for the measured figures).
//!
//! **Single-flight per game**, composed from the shared [`EpochMemo`]'s primitives (see that
//! module for the mechanics and why the TTL backstop and single-flight are there): a miss
//! takes the game's compute gate on the bodies memo and re-checks under it, so at most one
//! window's computation runs per game at a time — which is also what lets the reference be
//! filled and read without a gate of its own. A body is stored with its *reference's* read
//! time. A computation error (the reference's load included) is returned and never memoised.
//!
//! Bounded: one body entry per `(game, window)` — six fixed windows per game — and one
//! reference per game, replaced (never accumulated) when the epoch moves or it ages out.

use std::sync::Arc;
use std::time::Instant;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;
use crate::handlers::shared::epoch_memo::EpochMemo;
use crate::handlers::shared::price_window::MoverWindowSel;

use super::reference::Reference;

/// One computation's serialized bodies: `(floor in whole dollars, JSON body)` per allowed
/// `min_price`.
#[derive(Debug)]
pub(crate) struct TrendBodies {
    pub(super) by_floor: Vec<(u32, Vec<u8>)>,
}

impl TrendBodies {
    pub(super) fn body(&self, floor_usd: u32) -> Option<&[u8]> {
        self.by_floor
            .iter()
            .find(|(floor, _)| *floor == floor_usd)
            .map(|(_, body)| body.as_slice())
    }
}

/// The memo handle held in [`crate::state::AppState`].
pub struct MarketTrendsCache {
    /// One computation's bodies per `(game, window)`; its game gate is the trends' gate.
    bodies: EpochMemo<Option<i64>, TrendBodies, MoverWindowSel>,
    /// One shared reference per game, filled under the bodies memo's gate.
    references: EpochMemo<Option<i64>, Reference>,
}

impl Default for MarketTrendsCache {
    fn default() -> Self {
        Self {
            bodies: EpochMemo::new(BODY_TTL),
            references: EpochMemo::new(BODY_TTL),
        }
    }
}

impl MarketTrendsCache {
    /// The bodies for `(game, window)` at `epoch`, from the memo or computed now (at most once
    /// across concurrent callers of the same game). A computation runs `compute` over the
    /// game's [`Reference`] at `epoch`, built by `load_reference` only when none is memoised.
    pub(super) async fn get_or_compute<L, LFut, F, Fut>(
        &self,
        game: &str,
        window: MoverWindowSel,
        epoch: Option<i64>,
        load_reference: L,
        compute: F,
    ) -> Result<Arc<TrendBodies>, AppError>
    where
        L: FnOnce() -> LFut,
        LFut: Future<Output = Result<Reference, AppError>>,
        F: FnOnce(Arc<Reference>) -> Fut,
        Fut: Future<Output = Result<TrendBodies, AppError>>,
    {
        if let Some((bodies, _)) = self.bodies.hit(game, &window, &epoch) {
            return Ok(bodies);
        }
        let _gate = self.bodies.gate(game).await;
        // A leader may have published while this request queued on the gate.
        if let Some((bodies, _)) = self.bodies.hit(game, &window, &epoch) {
            return Ok(bodies);
        }
        let (reference, read_at) = match self.references.hit(game, &(), &epoch) {
            Some(found) => found,
            None => {
                let read_at = Instant::now();
                let reference = Arc::new(load_reference().await?);
                // Replaces the game's previous reference (an older epoch's, or aged out).
                self.references
                    .store(game, (), epoch, read_at, reference.clone());
                (reference, read_at)
            }
        };
        let bodies = Arc::new(compute(reference).await?);
        // Stamped with the reference's read time: a body is never served longer than the TTL
        // past the latest slice it compared against.
        self.bodies
            .store(game, window, epoch, read_at, bodies.clone());
        Ok(bodies)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn bodies(tag: u8) -> TrendBodies {
        TrendBodies {
            by_floor: vec![(1, vec![tag])],
        }
    }

    async fn no_reference() -> Result<Reference, AppError> {
        Ok(Reference::default())
    }

    #[tokio::test]
    async fn a_memo_is_reused_within_its_epoch_and_recomputed_on_a_bump() {
        let cache = MarketTrendsCache::default();
        let calls = AtomicUsize::new(0);
        let compute = |tag: u8| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Ok(bodies(tag)) }
        };
        let first = cache
            .get_or_compute("mtg", MoverWindowSel::Week, Some(3), no_reference, |_| {
                compute(1)
            })
            .await
            .unwrap();
        let again = cache
            .get_or_compute("mtg", MoverWindowSel::Week, Some(3), no_reference, |_| {
                compute(2)
            })
            .await
            .unwrap();
        assert_eq!(first.body(1), Some(&[1u8][..]));
        assert_eq!(again.body(1), Some(&[1u8][..]), "same epoch: the memo");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Another window is its own entry; a bumped epoch recomputes.
        cache
            .get_or_compute("mtg", MoverWindowSel::Day, Some(3), no_reference, |_| {
                compute(3)
            })
            .await
            .unwrap();
        let bumped = cache
            .get_or_compute("mtg", MoverWindowSel::Week, Some(4), no_reference, |_| {
                compute(4)
            })
            .await
            .unwrap();
        assert_eq!(bumped.body(1), Some(&[4u8][..]));
        assert_eq!(bumped.body(5), None);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn both_trends_memos_age_out_at_the_body_ttl() {
        let cache = MarketTrendsCache::default();
        assert_eq!(cache.bodies.ttl(), BODY_TTL);
        assert_eq!(cache.references.ttl(), BODY_TTL);
    }

    #[tokio::test]
    async fn the_windows_of_a_game_share_one_reference_per_epoch() {
        let cache = MarketTrendsCache::default();
        let loads = AtomicUsize::new(0);
        let load = |date: &'static str| {
            loads.fetch_add(1, Ordering::SeqCst);
            async move { Ok(Reference::dated(Some(date))) }
        };
        let mut seen = Vec::new();
        for window in [
            MoverWindowSel::Day,
            MoverWindowSel::Week,
            MoverWindowSel::Year,
        ] {
            cache
                .get_or_compute(
                    "mtg",
                    window,
                    Some(1),
                    || load("2026-01-02"),
                    |reference| {
                        seen.push(Arc::as_ptr(&reference) as usize);
                        async { Ok(bodies(0)) }
                    },
                )
                .await
                .unwrap();
        }
        assert_eq!(
            loads.load(Ordering::SeqCst),
            1,
            "one reference read per epoch"
        );
        assert!(seen.windows(2).all(|w| w[0] == w[1]), "the same reference");

        // A bumped epoch reads a fresh reference (and replaces the old one).
        let mut date = None;
        cache
            .get_or_compute(
                "mtg",
                MoverWindowSel::Day,
                Some(2),
                || load("2026-01-03"),
                |reference| {
                    date = reference
                        .date(super::super::load::History::Cards)
                        .map(str::to_string);
                    async { Ok(bodies(0)) }
                },
            )
            .await
            .unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 2);
        assert_eq!(date.as_deref(), Some("2026-01-03"));
        assert_eq!(cache.references.len(), 1, "one per game");
        // A body is stamped with its reference's read time, so it ages out with it.
        let reference_read_at = cache.references.hit("mtg", &(), &Some(2)).unwrap().1;
        let body_read_at = cache
            .bodies
            .hit("mtg", &MoverWindowSel::Day, &Some(2))
            .unwrap()
            .1;
        assert_eq!(body_read_at, reference_read_at);
    }

    #[tokio::test]
    async fn concurrent_misses_compute_once_and_errors_are_not_memoised() {
        let cache = Arc::new(MarketTrendsCache::default());
        let calls = Arc::new(AtomicUsize::new(0));
        let failed_reference = cache
            .get_or_compute(
                "mtg",
                MoverWindowSel::Month,
                None,
                || async { Err(AppError::Internal("db down".into())) },
                |_| async { Ok(bodies(1)) },
            )
            .await;
        assert!(failed_reference.is_err());
        assert_eq!(cache.references.len(), 0);
        let failed = cache
            .get_or_compute(
                "mtg",
                MoverWindowSel::Month,
                None,
                no_reference,
                |_| async { Err(AppError::Internal("boom".into())) },
            )
            .await;
        assert!(failed.is_err());

        let mut handles = Vec::new();
        for _ in 0..8 {
            let (cache, calls) = (cache.clone(), calls.clone());
            handles.push(tokio::spawn(async move {
                cache
                    .get_or_compute(
                        "mtg",
                        MoverWindowSel::Month,
                        None,
                        no_reference,
                        |_| async move {
                            calls.fetch_add(1, Ordering::SeqCst);
                            tokio::task::yield_now().await;
                            Ok(bodies(9))
                        },
                    )
                    .await
                    .unwrap()
            }));
        }
        for handle in handles {
            assert_eq!(handle.await.unwrap().body(1), Some(&[9u8][..]));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "single-flight");
    }
}
