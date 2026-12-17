//! The artist statistics' process-local memo: one computed set of response bodies per game —
//! every `?sort=` ordering's body from the one computation — shared by every visitor until the
//! catalog it was computed from can have changed. A configuration of the shared [`EpochMemo`]
//! (single-flight per game, an error never memoised; see that module for the mechanics) with
//! its own epoch and backstop:
//!
//! **Keyed on the game's catalog epoch** (`load::catalog_epoch`: the card-data and art-tag
//! ingest rows, plus a fingerprint of the game's foil-★ folds), read per request — a point read
//! of two rows and a few hundred folded rows over a partial index, where a miss is a
//! whole-catalog fold. Every instance reads the same rows, so unlike the trends' price epoch it
//! moves everywhere at once. The fold fingerprint is there because the real tick records the
//! card import complete *before* its fold pass runs. **[`TTL`] stays as a backstop** for what
//! changes the listed catalog without moving either (a reseed): a memo answers at most `TTL`
//! after its computation started. Bounded: one entry per registered game.

use std::sync::Arc;
use std::time::Duration;

use crate::error::AppError;
use crate::handlers::shared::epoch_memo::EpochMemo;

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

/// The memo handle held in [`crate::state::AppState`].
pub struct ArtistStatsCache {
    memo: EpochMemo<String, StatsBodies>,
}

impl Default for ArtistStatsCache {
    fn default() -> Self {
        Self {
            memo: EpochMemo::new(TTL),
        }
    }
}

impl ArtistStatsCache {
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
        self.memo.get_or_compute(game, epoch, compute).await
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

    #[test]
    fn the_artist_stats_age_out_at_their_own_backstop() {
        assert_eq!(ArtistStatsCache::default().memo.ttl(), TTL);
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
        assert_eq!(cache.memo.len(), 1, "one entry per game");
    }
}
