//! The almanac's process-local memo: per game, the four serialized bodies of one computation,
//! shared by every visitor until the catalog they were computed from can have changed — a
//! configuration of the shared [`EpochMemo`] (single-flight per game, an error never memoised,
//! the TTL backstop; see that module for the mechanics).
//!
//! **Keyed on the game's analytics price epoch**
//! ([`crate::analytics_cache::AnalyticsCache::price_epoch`]), which every sync tick bumps when
//! it finishes — the tick is also what rewrites the card catalog, rulings and tags; the dummy
//! seed and the no-sync boot's derived passes bump it too (`crate::tasks`) — plus the
//! [`BODY_TTL`] age-out as the backstop. Bounded: one entry per registered game.

use std::sync::Arc;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;
use crate::handlers::shared::epoch_memo::EpochMemo;

/// One computation's serialized bodies, one per endpoint.
#[derive(Debug)]
pub(crate) struct AlmanacBodies {
    pub(super) timeline: Vec<u8>,
    pub(super) records: Vec<u8>,
    pub(super) color_pie: Vec<u8>,
    pub(super) function_tags: Vec<u8>,
}

/// The memo handle held in [`crate::state::AppState`].
pub struct AlmanacCache {
    memo: EpochMemo<Option<i64>, AlmanacBodies>,
}

impl Default for AlmanacCache {
    fn default() -> Self {
        Self {
            memo: EpochMemo::new(BODY_TTL),
        }
    }
}

impl AlmanacCache {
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
        self.memo.get_or_compute(game, epoch, compute).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_almanac_ages_out_at_the_body_ttl() {
        assert_eq!(AlmanacCache::default().memo.ttl(), BODY_TTL);
    }
}
