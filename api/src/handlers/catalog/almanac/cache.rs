//! The almanac's process-local memo: per game, the four serialized bodies of one computation,
//! shared by every visitor until the catalog they were computed from can have changed.
//!
//! The same small pattern as the market trends' memo (`trends/cache.rs`), copied rather than
//! extracted on purpose — its key and reference sharing are trends-specific, and this one has
//! no window and no reference: **keyed on the game's analytics price epoch**
//! ([`crate::analytics_cache::AnalyticsCache::price_epoch`]), which every sync tick bumps when
//! it finishes — the tick is also what rewrites the card catalog, rulings and tags; the dummy
//! seed and the no-sync boot's derived passes bump it too (`crate::tasks`) — plus the
//! [`BODY_TTL`] age-out as the backstop (a follower instance of a Redis-less multi-instance
//! deploy never sees another instance's bump; a degraded backend's `None` epoch keys on the
//! TTL alone, never a per-request recompute). **Single-flight per game**: a miss takes the
//! game's gate and re-checks under it, so a cold burst computes once; a hit never touches the
//! gate; an error is returned and never memoised. Bounded: one entry per registered game.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;

/// One computation's serialized bodies, one per endpoint.
#[derive(Debug)]
pub(crate) struct AlmanacBodies {
    pub(super) timeline: Vec<u8>,
    pub(super) records: Vec<u8>,
    pub(super) color_pie: Vec<u8>,
    pub(super) function_tags: Vec<u8>,
}

struct Memo {
    epoch: Option<i64>,
    computed_at: Instant,
    bodies: Arc<AlmanacBodies>,
}

/// The memo handle held in [`crate::state::AppState`].
#[derive(Default)]
pub struct AlmanacCache {
    entries: Mutex<HashMap<String, Memo>>,
    gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl AlmanacCache {
    fn hit(&self, game: &str, epoch: Option<i64>) -> Option<Arc<AlmanacBodies>> {
        let entries = self.entries.lock().expect("almanac memo mutex");
        entries
            .get(game)
            .filter(|memo| memo.epoch == epoch && memo.computed_at.elapsed() < BODY_TTL)
            .map(|memo| memo.bodies.clone())
    }

    /// `game`'s bodies at `epoch`, from the memo or computed now (at most once across
    /// concurrent callers of the same game).
    pub(super) async fn get_or_compute<F, Fut>(
        &self,
        game: &str,
        epoch: Option<i64>,
        compute: F,
    ) -> Result<Arc<AlmanacBodies>, AppError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<AlmanacBodies, AppError>>,
    {
        if let Some(bodies) = self.hit(game, epoch) {
            return Ok(bodies);
        }
        let gate = {
            let mut gates = self.gates.lock().expect("almanac gates mutex");
            gates.entry(game.to_string()).or_default().clone()
        };
        let _held = gate.lock().await;
        if let Some(bodies) = self.hit(game, epoch) {
            return Ok(bodies);
        }
        let computed_at = Instant::now();
        let bodies = Arc::new(compute().await?);
        self.entries.lock().expect("almanac memo mutex").insert(
            game.to_string(),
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

    fn bodies(tag: u8) -> AlmanacBodies {
        AlmanacBodies {
            timeline: vec![tag],
            records: vec![tag],
            color_pie: vec![tag],
            function_tags: vec![tag],
        }
    }

    #[tokio::test]
    async fn one_computation_per_epoch_and_errors_are_not_memoised() {
        let cache = AlmanacCache::default();
        let failed = cache
            .get_or_compute("mtg", Some(1), || async {
                Err(AppError::Internal("db down".into()))
            })
            .await;
        assert!(failed.is_err());
        let first = cache
            .get_or_compute("mtg", Some(1), || async { Ok(bodies(1)) })
            .await
            .unwrap();
        let again = cache
            .get_or_compute("mtg", Some(1), || async { Ok(bodies(2)) })
            .await
            .unwrap();
        assert_eq!(first.timeline, vec![1]);
        assert_eq!(again.records, vec![1], "same epoch: the memo");
        let bumped = cache
            .get_or_compute("mtg", Some(2), || async { Ok(bodies(3)) })
            .await
            .unwrap();
        assert_eq!(bumped.color_pie, vec![3]);
        assert_eq!(cache.entries.lock().unwrap().len(), 1, "one per game");
    }

    #[tokio::test]
    async fn concurrent_misses_compute_once() {
        let cache = Arc::new(AlmanacCache::default());
        let calls = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let (cache, calls) = (cache.clone(), calls.clone());
            handles.push(tokio::spawn(async move {
                cache
                    .get_or_compute("mtg", None, || async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        tokio::task::yield_now().await;
                        Ok(bodies(9))
                    })
                    .await
                    .unwrap()
            }));
        }
        for handle in handles {
            assert_eq!(handle.await.unwrap().timeline, vec![9]);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "single-flight");
    }
}
