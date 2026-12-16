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
//! **Single-flight per game.** A miss takes the game's compute gate (an async lock held across
//! the computation) and re-checks the memo under it, so concurrent misses compute once, and at
//! most one window's computation runs per game at a time — the gate bounds the database work a
//! cold burst can cause to one computation, and it is what lets the reference be filled and
//! read without a lock of its own. A hit never touches the gate. A cancelled leader drops the
//! gate; the next waiter computes instead. A computation error (the reference's load
//! included) is returned to its caller and never memoised.
//!
//! Bounded: one body entry per `(game, window)` — six fixed windows per game — and one
//! reference per game, replaced (never accumulated) when the epoch moves or it ages out.
//! Games are validated against the registry before they reach the memo.
//!
//! Held per-[`crate::state::AppState`] (like the product card index) because the test suites
//! build many independent states over independent databases in one process.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;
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

/// A memoised value, valid for one epoch and at most [`BODY_TTL`] past `read_at`.
struct Memo<T> {
    epoch: Option<i64>,
    /// When the data behind it was read — for a body, its reference's read time, so a body is
    /// never served longer than the TTL past the latest slice it compared against.
    read_at: Instant,
    value: Arc<T>,
}

impl<T> Memo<T> {
    /// Whether this memo answers a read at `epoch` made at `now`.
    fn answers(&self, epoch: Option<i64>, now: Instant) -> bool {
        self.epoch == epoch && now.saturating_duration_since(self.read_at) < BODY_TTL
    }
}

type Key = (String, MoverWindowSel);

/// The memo handle held in [`crate::state::AppState`].
#[derive(Default)]
pub struct MarketTrendsCache {
    entries: Mutex<HashMap<Key, Memo<TrendBodies>>>,
    /// One shared reference per game.
    references: Mutex<HashMap<String, Memo<Reference>>>,
    /// One async compute gate per game.
    gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl MarketTrendsCache {
    fn hit(&self, key: &Key, epoch: Option<i64>) -> Option<Arc<TrendBodies>> {
        let entries = self.entries.lock().expect("market trends memo mutex");
        entries
            .get(key)
            .filter(|memo| memo.answers(epoch, Instant::now()))
            .map(|memo| memo.value.clone())
    }

    /// The game's memoised reference at `epoch`, with when it was read.
    fn reference_hit(&self, game: &str, epoch: Option<i64>) -> Option<(Arc<Reference>, Instant)> {
        let references = self
            .references
            .lock()
            .expect("market trends reference mutex");
        references
            .get(game)
            .filter(|memo| memo.answers(epoch, Instant::now()))
            .map(|memo| (memo.value.clone(), memo.read_at))
    }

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
        let key: Key = (game.to_string(), window);
        if let Some(bodies) = self.hit(&key, epoch) {
            return Ok(bodies);
        }
        let gate = {
            let mut gates = self.gates.lock().expect("market trends gates mutex");
            gates.entry(game.to_string()).or_default().clone()
        };
        let _held = gate.lock().await;
        // A leader may have published while this request queued on the gate.
        if let Some(bodies) = self.hit(&key, epoch) {
            return Ok(bodies);
        }
        let (reference, read_at) = match self.reference_hit(game, epoch) {
            Some(found) => found,
            None => {
                let read_at = Instant::now();
                let reference = Arc::new(load_reference().await?);
                // Replaces the game's previous reference (an older epoch's, or aged out).
                self.references
                    .lock()
                    .expect("market trends reference mutex")
                    .insert(
                        game.to_string(),
                        Memo {
                            epoch,
                            read_at,
                            value: reference.clone(),
                        },
                    );
                (reference, read_at)
            }
        };
        let bodies = Arc::new(compute(reference).await?);
        self.entries
            .lock()
            .expect("market trends memo mutex")
            .insert(
                key,
                Memo {
                    epoch,
                    read_at,
                    value: bodies.clone(),
                },
            );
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
        assert_eq!(cache.references.lock().unwrap().len(), 1, "one per game");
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
        assert!(cache.references.lock().unwrap().is_empty());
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
