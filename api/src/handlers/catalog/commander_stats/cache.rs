//! The commander landscape's process-local memo: one serialized body per game, shared by every
//! visitor until the data it was computed from can have changed — a configuration of the
//! shared [`EpochMemo`] (single-flight per game, an error never memoised, the TTL backstop and
//! a degraded `None` epoch keyed on the TTL alone; see that module for the mechanics).
//!
//! **Keyed on the game's analytics price epoch**
//! ([`crate::analytics_cache::AnalyticsCache::price_epoch`]). Nothing here is a price, but the
//! epoch is the one signal already bumped when the background sync tick finishes — and that
//! tick is what rewrites everything this reads: the card sync (type lines, legality, EDHREC
//! ranks, the Game Changers flag) and the Commander Spellbook combo import both run inside
//! it. The backfill and foil enrichment bump it too, so a few recomputes are spent on epochs
//! that changed nothing here — cheap next to a new counter every writer would have to bump.
//! [`BODY_TTL`] is the backstop. Bounded: one body per registered game.

use std::sync::Arc;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;
use crate::handlers::shared::epoch_memo::EpochMemo;

/// The memo handle held in [`crate::state::AppState`].
pub struct CommanderStatsCache {
    memo: EpochMemo<Option<i64>, Vec<u8>>,
}

impl Default for CommanderStatsCache {
    fn default() -> Self {
        Self {
            memo: EpochMemo::new(BODY_TTL),
        }
    }
}

impl CommanderStatsCache {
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
        self.memo.get_or_compute(game, epoch, compute).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commander_landscape_ages_out_at_the_body_ttl() {
        assert_eq!(CommanderStatsCache::default().memo.ttl(), BODY_TTL);
    }
}
