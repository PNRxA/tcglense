//! The reprint watch's process-local memo: one serialized body per game, shared by every
//! visitor until the catalog it was folded from can have changed.
//!
//! A local mirror of the market trends' memo (`trends/cache.rs`) without its per-window
//! reference: **keyed on the game's analytics price epoch**
//! ([`crate::analytics_cache::AnalyticsCache::price_epoch`]) — the counter the card sync tick
//! bumps when it finishes, the pass that writes both the printings and their live prices — with
//! the [`BODY_TTL`] age-out kept as the same backstop (an epoch that doesn't move on every
//! instance, a failed Redis bump). A degraded backend (`None` epoch) keys on the TTL alone,
//! never a per-request recompute. **Single-flight per game**: a miss takes the game's async
//! gate and re-checks under it, so a cold burst folds the catalog once; an error is returned
//! and never memoised. Bounded: one body per registered game (games are validated before they
//! reach the memo).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;

struct Memo {
    epoch: Option<i64>,
    computed_at: Instant,
    body: Arc<Vec<u8>>,
}

/// The memo handle held in [`crate::state::AppState`].
#[derive(Default)]
pub struct ReprintStatsCache {
    entries: Mutex<HashMap<String, Memo>>,
    gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl ReprintStatsCache {
    fn hit(&self, game: &str, epoch: Option<i64>) -> Option<Arc<Vec<u8>>> {
        let entries = self.entries.lock().expect("reprint stats memo mutex");
        entries
            .get(game)
            .filter(|memo| {
                memo.epoch == epoch
                    && Instant::now().saturating_duration_since(memo.computed_at) < BODY_TTL
            })
            .map(|memo| memo.body.clone())
    }

    /// `game`'s body at `epoch`, from the memo or computed now (at most once across
    /// concurrent callers).
    pub(super) async fn get_or_compute<F, Fut>(
        &self,
        game: &str,
        epoch: Option<i64>,
        compute: F,
    ) -> Result<Arc<Vec<u8>>, AppError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<u8>, AppError>>,
    {
        if let Some(body) = self.hit(game, epoch) {
            return Ok(body);
        }
        let gate = {
            let mut gates = self.gates.lock().expect("reprint stats gates mutex");
            gates.entry(game.to_string()).or_default().clone()
        };
        let _held = gate.lock().await;
        if let Some(body) = self.hit(game, epoch) {
            return Ok(body);
        }
        let computed_at = Instant::now();
        let body = Arc::new(compute().await?);
        self.entries
            .lock()
            .expect("reprint stats memo mutex")
            .insert(
                game.to_string(),
                Memo {
                    epoch,
                    computed_at,
                    body: body.clone(),
                },
            );
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[tokio::test]
    async fn reused_within_an_epoch_recomputed_on_a_bump_single_flight_and_errors_not_kept() {
        let cache = Arc::new(ReprintStatsCache::default());
        let calls = Arc::new(AtomicUsize::new(0));

        let failed = cache
            .get_or_compute("mtg", Some(1), || async {
                Err(AppError::Internal("db down".into()))
            })
            .await;
        assert!(failed.is_err());
        assert!(cache.entries.lock().unwrap().is_empty());

        let mut handles = Vec::new();
        for _ in 0..8 {
            let (cache, calls) = (cache.clone(), calls.clone());
            handles.push(tokio::spawn(async move {
                cache
                    .get_or_compute("mtg", Some(1), || async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        tokio::task::yield_now().await;
                        Ok(vec![1])
                    })
                    .await
                    .unwrap()
            }));
        }
        for handle in handles {
            assert_eq!(*handle.await.unwrap(), vec![1]);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "single-flight");

        let same = cache
            .get_or_compute("mtg", Some(1), || async { Ok(vec![2]) })
            .await
            .unwrap();
        assert_eq!(*same, vec![1], "same epoch: the memo");
        let bumped = cache
            .get_or_compute("mtg", Some(2), || async { Ok(vec![3]) })
            .await
            .unwrap();
        assert_eq!(*bumped, vec![3]);
        assert_eq!(cache.entries.lock().unwrap().len(), 1, "one body per game");
    }
}
