//! The **completed price capture** stamp: the newest snapshot date whose daily history capture
//! ([`super::capture_snapshots`]) finished writing, per `(game, history table)`.
//!
//! The capture upserts a day's rows in autocommitted batches (`scryfall::price_history`,
//! `tcgcsv::price_history` — 2000 rows each, no wrapping transaction). So
//! while the first capture of a new day runs, `MAX(as_of_date)` is a *partial* day: some
//! entities have today's row, the rest only yesterday's. A reader that compares whole-day
//! slices — the catalog market trends (`handlers::catalog::trends`) — must not take that day as
//! its latest, so it reads this stamp instead: written **after** a capture returned `Ok`, it
//! names a day whose every row is present. A later same-day re-capture (the tick captures
//! before and after the provider refresh) only rewrites rows of a day that is already whole,
//! so it never makes a stamped day partial.
//!
//! Stored as one `ingest_state` row per `(game, dataset)` — `source_updated_at` holds the
//! `YYYY-MM-DD` date, `finished_at` when it was written — through the shared
//! [`super::ingest_state`] seam. The status route pins to the card-data dataset, so these rows
//! never surface there (the same contract as `(all, sync_tick)` and `(mtg, sld_drops)`).
//!
//! **Monotonic**: a stamp never moves back to an earlier date (a capture on a replica whose
//! clock runs behind must not hide a day another already completed). The live capture
//! writes it, and so does the offline dummy seeder once its whole-day history is in (so a
//! database that captured live and is later reseeded isn't pinned to the old stamp). The TCGCSV
//! backfill fills *past* days, each in one transaction (never partial), and writes none. A
//! reader with no stamp falls back to the raw `MAX(as_of_date)` (a fresh database, a deployment
//! that hasn't captured since this stamp shipped).

use chrono::Utc;
use sea_orm::prelude::DateTimeUtc;
use sea_orm::{DatabaseConnection, DbErr};

use super::ingest_state::{self, StateFields};

/// `ingest_state.dataset` of the `card_price_history` capture stamp.
pub(crate) const CARD_CAPTURE: &str = "card_price_capture";

/// `ingest_state.dataset` of the `product_price_history` capture stamp.
pub(crate) const PRODUCT_CAPTURE: &str = "product_price_capture";

/// The newest `as_of_date` whose capture completed for `(game, dataset)`, or `None` when no
/// capture has been stamped yet.
pub(crate) async fn completed_date(
    db: &DatabaseConnection,
    game: &str,
    dataset: &str,
) -> Result<Option<String>, DbErr> {
    Ok(ingest_state::load(db, game, dataset)
        .await?
        .and_then(|row| row.source_updated_at))
}

/// The completed-capture stamp whole: its date and when it was last written. Every capture of
/// the stamped day — the sync tick's pre-refresh capture **and** its post-refresh re-capture,
/// which rewrites that day's rows with the fresh prices — rewrites `finished_at`, so a reader
/// that must notice a same-day rewrite (the big-move alerts' movers cache,
/// [`crate::move_alerts`]) keys on both.
pub(crate) async fn completed_stamp(
    db: &DatabaseConnection,
    game: &str,
    dataset: &str,
) -> Result<Option<(String, Option<DateTimeUtc>)>, DbErr> {
    Ok(ingest_state::load(db, game, dataset)
        .await?
        .and_then(|row| Some((row.source_updated_at?, row.finished_at))))
}

/// Stamp `as_of_date` as completely captured for `(game, dataset)` — called only after the
/// capture returned `Ok`. Never moves the stamp back; re-stamping the same day rewrites its
/// `finished_at` ([`completed_stamp`]). Best-effort: a failed write is logged and
/// leaves the previous stamp, so a reader keeps comparing the last day known whole.
pub(crate) async fn record_completed(
    db: &DatabaseConnection,
    game: &str,
    dataset: &str,
    as_of_date: &str,
    rows: u64,
) {
    let result = async {
        if let Some(stamped) = completed_date(db, game, dataset).await?
            && stamped.as_str() > as_of_date
        {
            return Ok(());
        }
        let now = Utc::now();
        ingest_state::put(
            db,
            StateFields {
                game,
                dataset,
                status: "complete",
                source_updated_at: Some(as_of_date),
                detail: "daily price capture completed",
                sets_imported: 0,
                cards_imported: i32::try_from(rows).unwrap_or(i32::MAX),
                started_at: now,
                finished_at: Some(now),
            },
        )
        .await
    }
    .await;
    if let Err(err) = result {
        tracing::warn!(game, dataset, error = %err, "failed to stamp the completed price capture");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_stamp_round_trips_and_never_moves_back() {
        let db = crate::test_support::migrated_memory_db().await;
        assert_eq!(
            completed_date(&db, "mtg", CARD_CAPTURE).await.unwrap(),
            None
        );

        record_completed(&db, "mtg", CARD_CAPTURE, "2026-03-02", 10).await;
        record_completed(&db, "mtg", CARD_CAPTURE, "2026-03-01", 10).await;
        assert_eq!(
            completed_date(&db, "mtg", CARD_CAPTURE).await.unwrap(),
            Some("2026-03-02".to_string()),
            "an earlier date never replaces a later stamp"
        );
        record_completed(&db, "mtg", CARD_CAPTURE, "2026-03-03", 10).await;
        assert_eq!(
            completed_date(&db, "mtg", CARD_CAPTURE).await.unwrap(),
            Some("2026-03-03".to_string())
        );
        // The two tables keep independent stamps.
        assert_eq!(
            completed_date(&db, "mtg", PRODUCT_CAPTURE).await.unwrap(),
            None
        );
    }

    /// The live capture stamps each table once its upsert returned — today's date, the day a
    /// whole-day-slice reader may now take as its latest.
    #[tokio::test]
    async fn the_daily_capture_stamps_both_tables() {
        let db = crate::test_support::migrated_memory_db().await;
        crate::test_support::insert_card(&db, "c1").await;
        crate::test_support::insert_product(&db, "p1", "Box", "tst", "Booster Box", Some("1.00"))
            .await;
        super::super::capture_snapshots(&db).await;
        let today = crate::scryfall::format_date(Utc::now().date_naive());
        for dataset in [CARD_CAPTURE, PRODUCT_CAPTURE] {
            assert_eq!(
                completed_date(&db, crate::scryfall::GAME, dataset)
                    .await
                    .unwrap(),
                Some(today.clone()),
                "{dataset}"
            );
        }
    }
}
