//! The market trends' process-local memo: one computed set of response bodies per
//! `(game, window)` — every `min_price` floor's body from the one computation — shared by every
//! visitor until the prices it was computed from can have changed.
//!
//! **Keyed on the game's analytics price epoch**
//! ([`crate::analytics_cache::AnalyticsCache::price_epoch`]), the counter every background pass
//! that writes prices or price history bumps when it finishes (the sync tick — snapshot
//! included — the TCGCSV backfill, the foil enrichment). A snapshot written mid-tick is
//! therefore never memoised past the tick that wrote it: the bump at the tick's end makes the
//! next read recompute over the finished slices. Like the collection's buildable-precons memo it
//! also ages out after [`BODY_TTL`]: the epoch is only as reliable as that cache (a failed bump,
//! a reset counter, another replica's sync), and a degraded backend (`None` epoch) keys on the
//! TTL alone — never a per-request recompute, so a cache outage can't turn a public, unauthed
//! read into a whole-catalog scan per hit.
//!
//! **Single-flight per game.** A miss takes the game's compute gate (an async lock held across
//! the computation) and re-checks the memo under it, so concurrent misses compute once, and at
//! most one window's two-slice read runs per game at a time — the gate bounds the database work
//! a cold burst can cause to one computation. A hit never touches the gate. A cancelled leader
//! drops the gate; the next waiter computes instead. A computation error is returned to its
//! caller and never memoised.
//!
//! Bounded: one entry per `(game, window)` — six fixed windows per game.
//!
//! Held per-[`crate::state::AppState`] (like the product card index) because the test suites
//! build many independent states over independent databases in one process.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;
use crate::handlers::shared::price_window::MoverWindowSel;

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

struct Memo {
    epoch: Option<i64>,
    computed_at: Instant,
    bodies: Arc<TrendBodies>,
}

impl Memo {
    /// Whether this memo answers a read at `epoch` made at `now`.
    fn answers(&self, epoch: Option<i64>, now: Instant) -> bool {
        self.epoch == epoch && now.saturating_duration_since(self.computed_at) < BODY_TTL
    }
}

type Key = (String, MoverWindowSel);

/// The memo handle held in [`crate::state::AppState`].
#[derive(Default)]
pub struct MarketTrendsCache {
    entries: Mutex<HashMap<Key, Memo>>,
    /// One async compute gate per game.
    gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl MarketTrendsCache {
    fn hit(&self, key: &Key, epoch: Option<i64>) -> Option<Arc<TrendBodies>> {
        let entries = self.entries.lock().expect("market trends memo mutex");
        entries
            .get(key)
            .filter(|memo| memo.answers(epoch, Instant::now()))
            .map(|memo| memo.bodies.clone())
    }

    /// The bodies for `(game, window)` at `epoch`, from the memo or computed now (at most once
    /// across concurrent callers of the same game).
    pub(super) async fn get_or_compute<F, Fut>(
        &self,
        game: &str,
        window: MoverWindowSel,
        epoch: Option<i64>,
        compute: F,
    ) -> Result<Arc<TrendBodies>, AppError>
    where
        F: FnOnce() -> Fut,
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
        let computed_at = Instant::now();
        let bodies = Arc::new(compute().await?);
        self.entries
            .lock()
            .expect("market trends memo mutex")
            .insert(
                key,
                Memo {
                    epoch,
                    computed_at,
                    bodies: bodies.clone(),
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

    #[tokio::test]
    async fn a_memo_is_reused_within_its_epoch_and_recomputed_on_a_bump() {
        let cache = MarketTrendsCache::default();
        let calls = AtomicUsize::new(0);
        let compute = |tag: u8| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Ok(bodies(tag)) }
        };
        let first = cache
            .get_or_compute("mtg", MoverWindowSel::Week, Some(3), || compute(1))
            .await
            .unwrap();
        let again = cache
            .get_or_compute("mtg", MoverWindowSel::Week, Some(3), || compute(2))
            .await
            .unwrap();
        assert_eq!(first.body(1), Some(&[1u8][..]));
        assert_eq!(again.body(1), Some(&[1u8][..]), "same epoch: the memo");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Another window is its own entry; a bumped epoch recomputes.
        cache
            .get_or_compute("mtg", MoverWindowSel::Day, Some(3), || compute(3))
            .await
            .unwrap();
        let bumped = cache
            .get_or_compute("mtg", MoverWindowSel::Week, Some(4), || compute(4))
            .await
            .unwrap();
        assert_eq!(bumped.body(1), Some(&[4u8][..]));
        assert_eq!(bumped.body(5), None);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn concurrent_misses_compute_once_and_errors_are_not_memoised() {
        let cache = Arc::new(MarketTrendsCache::default());
        let calls = Arc::new(AtomicUsize::new(0));
        let failed = cache
            .get_or_compute("mtg", MoverWindowSel::Month, None, || async {
                Err(AppError::Internal("boom".into()))
            })
            .await;
        assert!(failed.is_err());

        let mut handles = Vec::new();
        for _ in 0..8 {
            let (cache, calls) = (cache.clone(), calls.clone());
            handles.push(tokio::spawn(async move {
                cache
                    .get_or_compute("mtg", MoverWindowSel::Month, None, || async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        tokio::task::yield_now().await;
                        Ok(bodies(9))
                    })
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
