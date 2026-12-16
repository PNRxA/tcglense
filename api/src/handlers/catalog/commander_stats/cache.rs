//! The commander landscape's process-local memo: one serialized body per game, shared by every
//! visitor until the data it was computed from can have changed — the market trends' memo
//! pattern (`handlers::catalog::trends::cache`), cut down to a single body per game.
//!
//! **Keyed on the game's analytics price epoch**
//! ([`crate::analytics_cache::AnalyticsCache::price_epoch`]). Nothing here is a price, but the
//! epoch is the one signal already bumped when the background sync tick finishes — and that
//! tick is what rewrites everything this reads: the card sync (type lines, legality, EDHREC
//! ranks, the Game Changers flag) and the Commander Spellbook combo import both run inside
//! it. The backfill and foil enrichment bump it too, so a few recomputes are spent on epochs
//! that changed nothing here — cheap next to a new counter every writer would have to bump.
//!
//! **[`BODY_TTL`] stays as a backstop** for the same reasons the trends memo keeps it: the
//! in-process epoch moves only on the instance that ran the tick, a failed Redis bump is
//! only logged, and a degraded backend (`None` epoch) keys on the TTL alone — never a
//! per-request recompute of a public, unauthed read.
//!
//! **Single-flight per game**: a miss takes the game's compute gate and re-checks the memo
//! under it, so a cold burst computes once; a hit never touches the gate; an error is
//! returned to its caller and never memoised. Bounded: one body per registered game
//! (games are validated before they reach the memo), replaced — never accumulated.
//!
//! Held per-[`crate::state::AppState`] (like the trends memo) because the test suites build
//! many independent states over independent databases in one process.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;

/// A memoised body, valid for one epoch and at most [`BODY_TTL`] past `computed_at`.
struct Memo {
    epoch: Option<i64>,
    computed_at: Instant,
    body: Arc<Vec<u8>>,
}

impl Memo {
    fn answers(&self, epoch: Option<i64>, now: Instant) -> bool {
        self.epoch == epoch && now.saturating_duration_since(self.computed_at) < BODY_TTL
    }
}

/// The memo handle held in [`crate::state::AppState`].
#[derive(Default)]
pub struct CommanderStatsCache {
    entries: Mutex<HashMap<String, Memo>>,
    gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl CommanderStatsCache {
    fn hit(&self, game: &str, epoch: Option<i64>) -> Option<Arc<Vec<u8>>> {
        let entries = self.entries.lock().expect("commander stats memo mutex");
        entries
            .get(game)
            .filter(|memo| memo.answers(epoch, Instant::now()))
            .map(|memo| memo.body.clone())
    }

    /// The game's body at `epoch`, from the memo or computed now (at most once across
    /// concurrent callers of the same game).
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
            let mut gates = self.gates.lock().expect("commander stats gates mutex");
            gates.entry(game.to_string()).or_default().clone()
        };
        let _held = gate.lock().await;
        // A leader may have published while this request queued on the gate.
        if let Some(body) = self.hit(game, epoch) {
            return Ok(body);
        }
        let computed_at = Instant::now();
        let body = Arc::new(compute().await?);
        self.entries
            .lock()
            .expect("commander stats memo mutex")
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
    async fn a_body_is_reused_within_its_epoch_and_recomputed_on_a_bump() {
        let cache = CommanderStatsCache::default();
        let calls = AtomicUsize::new(0);
        let compute = |tag: u8| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Ok(vec![tag]) }
        };
        let first = cache.get_or_compute("mtg", Some(1), || compute(1)).await;
        let again = cache.get_or_compute("mtg", Some(1), || compute(2)).await;
        assert_eq!(*first.unwrap(), [1]);
        assert_eq!(*again.unwrap(), [1], "same epoch: the memo");
        let bumped = cache.get_or_compute("mtg", Some(2), || compute(3)).await;
        assert_eq!(*bumped.unwrap(), [3]);
        // A degraded epoch is its own key, memoised under the TTL like any other.
        let degraded = cache.get_or_compute("mtg", None, || compute(4)).await;
        let degraded_again = cache.get_or_compute("mtg", None, || compute(5)).await;
        assert_eq!(*degraded.unwrap(), [4]);
        assert_eq!(*degraded_again.unwrap(), [4]);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(cache.entries.lock().unwrap().len(), 1, "one body per game");
    }

    #[tokio::test]
    async fn concurrent_misses_compute_once_and_errors_are_not_memoised() {
        let cache = Arc::new(CommanderStatsCache::default());
        let failed = cache
            .get_or_compute("mtg", Some(1), || async {
                Err(AppError::Internal("boom".into()))
            })
            .await;
        assert!(failed.is_err());
        assert!(cache.entries.lock().unwrap().is_empty());

        let calls = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let (cache, calls) = (cache.clone(), calls.clone());
            handles.push(tokio::spawn(async move {
                cache
                    .get_or_compute("mtg", Some(1), || async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        tokio::task::yield_now().await;
                        Ok(vec![9])
                    })
                    .await
                    .unwrap()
            }));
        }
        for handle in handles {
            assert_eq!(*handle.await.unwrap(), [9]);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "single-flight");
    }
}
