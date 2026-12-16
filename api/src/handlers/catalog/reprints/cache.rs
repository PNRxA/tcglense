//! The reprint watch's process-local memo: one serialized body per game, shared by every
//! visitor until the catalog it was folded from can have changed — a configuration of the
//! shared [`EpochMemo`] (single-flight per game, an error never memoised, the TTL backstop;
//! see that module for the mechanics).
//!
//! **Keyed on the game's analytics price epoch**
//! ([`crate::analytics_cache::AnalyticsCache::price_epoch`]) — the counter the card sync tick
//! bumps when it finishes, the pass that writes both the printings and their live prices — with
//! the [`BODY_TTL`] age-out as the backstop. Bounded: one body per registered game.

use std::sync::Arc;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;
use crate::handlers::shared::epoch_memo::EpochMemo;

/// The memo handle held in [`crate::state::AppState`].
pub struct ReprintStatsCache {
    memo: EpochMemo<Option<i64>, Vec<u8>>,
}

impl Default for ReprintStatsCache {
    fn default() -> Self {
        Self {
            memo: EpochMemo::new(BODY_TTL),
        }
    }
}

impl ReprintStatsCache {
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
        self.memo.get_or_compute(game, epoch, compute).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reprint_watch_ages_out_at_the_body_ttl() {
        assert_eq!(ReprintStatsCache::default().memo.ttl(), BODY_TTL);
    }
}
