//! Persisted card-sync tick bookkeeping (the 2026-08 price-snapshot outage fix).
//!
//! The periodic card sync used to be a boot-anchored `tokio::time::interval`: its schedule
//! died with the process, and a tick lost to a held leader lock — or to a killed/hung
//! leader — was not retried for a whole `SYNC_INTERVAL_HOURS`. A restart landing near the
//! tick therefore pushed the day's sync (and with it the daily price snapshot) into the
//! same failure window night after night, with no self-healing. The fix mirrors the Secret
//! Lair scrape's design ([`crate::scryfall::sld_tasks`]): persist the last *completed* tick
//! in the shared `ingest_state` table, defer the first attempt at boot until the next one is
//! due, and retry an incomplete tick after a short delay instead of a full interval (see
//! [`crate::tasks`]).
//!
//! What the schedule ([`super::sync_schedule`]) reads back is that tick's **start**: counting
//! from its finish moved every tick later by the previous one's duration.
//!
//! The row is `(game = "all", dataset = "sync_tick")` — the tick spans every game in
//! [`super::GAMES`], so it isn't any one game's row. The status route pins to the card-data
//! dataset, so this extra row never surfaces there (the same contract as the
//! `(mtg, sld_drops)` row).

use chrono::Utc;
use sea_orm::DatabaseConnection;
use sea_orm::prelude::DateTimeUtc;

use super::ingest_state::{self, StateFields};

/// `ingest_state.game` for the tick bookkeeping row: the tick covers every game, so a
/// synthetic key rather than any real game id.
const GAME: &str = "all";

/// `ingest_state.dataset` for the tick bookkeeping row.
const DATASET: &str = "sync_tick";

/// When the last card-sync tick that fully completed (refresh + snapshot) **started**, or
/// `None` if no completion is recorded. Rows written before the schedule counted from starts
/// hold the finish in both columns, which only makes the next tick due that much later. A
/// read error is treated as "never completed" (the loop just runs now) — the worst case is
/// one redundant, version-gated-cheap sync, never a refused one.
pub(crate) async fn last_completed_start(db: &DatabaseConnection) -> Option<DateTimeUtc> {
    match ingest_state::load(db, GAME, DATASET).await {
        Ok(row) => row.and_then(|r| r.started_at.or(r.finished_at)),
        Err(err) => {
            tracing::warn!(error = %err, "failed to read the card-sync tick state");
            None
        }
    }
}

/// Record a fully-completed tick: `started_at` is when it began, the value the schedule
/// counts from, and `finished_at` is stamped now. Only called after refresh + snapshot both
/// returned — a skipped, timed-out, or killed tick leaves the prior row untouched, so the next attempt stays soon. Best-effort:
/// a write failure costs at most one redundant sync after the next restart.
pub(crate) async fn record_completed(db: &DatabaseConnection, started_at: DateTimeUtc) {
    if let Err(err) = ingest_state::put(
        db,
        StateFields {
            game: GAME,
            dataset: DATASET,
            status: "complete",
            source_updated_at: None,
            detail: "card-sync tick completed",
            sets_imported: 0,
            cards_imported: 0,
            started_at,
            finished_at: Some(Utc::now()),
        },
    )
    .await
    {
        tracing::warn!(error = %err, "failed to record the card-sync tick state");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The schedule reads back the completed tick's start, not when it was recorded: a fresh
    /// DB reads as "never completed", and each completion replaces the last.
    #[tokio::test]
    async fn roundtrips_the_last_completed_ticks_start() {
        let db = crate::test_support::migrated_memory_db().await;
        assert_eq!(last_completed_start(&db).await, None);

        for hours_ago in [26, 2] {
            let started = Utc::now() - chrono::Duration::hours(hours_ago);
            record_completed(&db, started).await;
            let recorded = last_completed_start(&db)
                .await
                .expect("a completed tick must be readable back");
            assert!((recorded - started).num_seconds().abs() < 1);
        }
        let row = ingest_state::load(&db, GAME, DATASET)
            .await
            .expect("load")
            .expect("row");
        let finished = row.finished_at.expect("finished");
        assert!((Utc::now() - finished).num_seconds() < 60);
    }

    /// A row from before ticks recorded their real start holds the finish in both columns (or
    /// no start at all): it still schedules, without running at once or waiting forever.
    #[tokio::test]
    async fn a_legacy_row_still_schedules() {
        use crate::catalog::sync_schedule::SyncSchedule;
        use crate::entities::prelude::IngestState;
        use sea_orm::{EntityTrait, sea_query::Expr};

        let db = crate::test_support::migrated_memory_db().await;
        let finished = Utc::now() - chrono::Duration::hours(3);
        record_completed(&db, finished).await;
        for start in [Some(finished), None] {
            IngestState::update_many()
                .col_expr(
                    crate::entities::ingest_state::Column::StartedAt,
                    Expr::value(start),
                )
                .col_expr(
                    crate::entities::ingest_state::Column::FinishedAt,
                    Expr::value(Some(finished)),
                )
                .exec(&db)
                .await
                .expect("update");
            let last = last_completed_start(&db).await;
            let delay = SyncSchedule::new(24, None)
                .first_tick(last, Utc::now())
                .delay;
            assert!((20 * 3600..=21 * 3600).contains(&delay.as_secs()));
        }
    }
}
