//! The artist statistics' process-local memo: one computed set of response bodies per game —
//! every `?sort=` ordering's body from the one computation — shared by every visitor until the
//! catalog it was computed from can have changed.
//!
//! **Keyed on the game's catalog epoch** (`load::catalog_epoch`: the card-data and art-tag
//! ingest rows, plus a fingerprint of the game's foil-★ folds), read per request — a point read
//! of two rows and a few hundred folded rows over a partial index, where a miss is a
//! whole-catalog fold. Every instance reads the same rows, so unlike the trends' price epoch it
//! moves everywhere at once. The fold fingerprint is there because the real tick records the
//! card import complete *before* its fold pass runs. **[`TTL`] stays as a backstop** for what
//! changes the listed catalog without moving either (a reseed): a memo answers at most `TTL`
//! after its computation started.
//!
//! **Single-flight per game**: a miss takes the game's compute gate and re-checks under it, so a
//! cold burst computes once; a hit never touches the gate. A computation error is returned to
//! its caller and never memoised. Bounded: one entry per registered game, replaced when the
//! epoch moves or it ages out. Held per-[`crate::state::AppState`] (the test suites build many
//! states over independent databases in one process).
//!
//! The shape copies the market trends' memo (`trends/cache.rs`) minus its shared reference;
//! a generic epoch-keyed single-flight memo is the extraction both (and their siblings) want.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::error::AppError;

use super::aggregate::ArtistSort;

/// The backstop age-out. The catalog changes about daily (the card-sync tick), and the epoch
/// catches every ingest-driven change and every fold change, so this only bounds what moves
/// neither (a reseed).
pub(super) const TTL: Duration = Duration::from_secs(6 * 3600);

/// One computation's serialized bodies, one per [`ArtistSort`].
#[derive(Debug)]
pub(crate) struct StatsBodies {
    pub(super) by_sort: Vec<(ArtistSort, Vec<u8>)>,
}

impl StatsBodies {
    pub(super) fn body(&self, sort: ArtistSort) -> Option<&[u8]> {
        self.by_sort
            .iter()
            .find(|(s, _)| *s == sort)
            .map(|(_, body)| body.as_slice())
    }
}

struct Memo {
    epoch: String,
    computed_at: Instant,
    value: Arc<StatsBodies>,
}

/// The memo handle held in [`crate::state::AppState`].
#[derive(Default)]
pub struct ArtistStatsCache {
    entries: Mutex<HashMap<String, Memo>>,
    gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl ArtistStatsCache {
    fn hit(&self, game: &str, epoch: &str) -> Option<Arc<StatsBodies>> {
        let entries = self.entries.lock().expect("artist stats memo mutex");
        entries
            .get(game)
            .filter(|memo| memo.epoch == epoch && memo.computed_at.elapsed() < TTL)
            .map(|memo| memo.value.clone())
    }

    /// The bodies for `game` at `epoch`, from the memo or computed now (at most once across
    /// concurrent callers of the same game).
    pub(super) async fn get_or_compute<F, Fut>(
        &self,
        game: &str,
        epoch: String,
        compute: F,
    ) -> Result<Arc<StatsBodies>, AppError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<StatsBodies, AppError>>,
    {
        if let Some(bodies) = self.hit(game, &epoch) {
            return Ok(bodies);
        }
        let gate = {
            let mut gates = self.gates.lock().expect("artist stats gates mutex");
            gates.entry(game.to_string()).or_default().clone()
        };
        let _held = gate.lock().await;
        if let Some(bodies) = self.hit(game, &epoch) {
            return Ok(bodies);
        }
        let computed_at = Instant::now();
        let bodies = Arc::new(compute().await?);
        self.entries
            .lock()
            .expect("artist stats memo mutex")
            .insert(
                game.to_string(),
                Memo {
                    epoch,
                    computed_at,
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

    fn bodies(tag: u8) -> StatsBodies {
        StatsBodies {
            by_sort: vec![(ArtistSort::Printings, vec![tag])],
        }
    }

    #[tokio::test]
    async fn a_memo_is_reused_within_its_epoch_and_recomputed_when_it_moves() {
        let cache = ArtistStatsCache::default();
        let calls = AtomicUsize::new(0);
        let compute = |tag: u8| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Ok(bodies(tag)) }
        };
        let first = cache
            .get_or_compute("mtg", "e1".into(), || compute(1))
            .await
            .unwrap();
        let again = cache
            .get_or_compute("mtg", "e1".into(), || compute(2))
            .await
            .unwrap();
        assert_eq!(first.body(ArtistSort::Printings), Some(&[1u8][..]));
        assert_eq!(again.body(ArtistSort::Printings), Some(&[1u8][..]));
        assert_eq!(again.body(ArtistSort::Illustrations), None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let moved = cache
            .get_or_compute("mtg", "e2".into(), || compute(3))
            .await
            .unwrap();
        assert_eq!(moved.body(ArtistSort::Printings), Some(&[3u8][..]));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(cache.entries.lock().unwrap().len(), 1, "one entry per game");
    }

    #[tokio::test]
    async fn concurrent_misses_compute_once_and_errors_are_not_memoised() {
        let cache = Arc::new(ArtistStatsCache::default());
        let failed = cache
            .get_or_compute("mtg", String::new(), || async {
                Err(AppError::Internal("db down".into()))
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
                    .get_or_compute("mtg", String::new(), || async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        tokio::task::yield_now().await;
                        Ok(bodies(9))
                    })
                    .await
                    .unwrap()
            }));
        }
        for handle in handles {
            assert_eq!(
                handle.await.unwrap().body(ArtistSort::Printings),
                Some(&[9u8][..])
            );
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "single-flight");
    }
}
