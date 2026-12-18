//! Housekeeping for the printer tables, run from `tasks.rs`: every maintenance tick
//! (whatever the flag — it is a no-op on empty tables) and, while `PRINTERS_ENABLED`, on
//! its own short period so queued rasters don't linger for hours.
//!
//! The pass only bounds storage — nothing here is load-bearing for correctness: every rule
//! it applies (a pairing's expiry, a job's TTL) is also enforced in the queries that read.

use chrono::Utc;
use sea_orm::{ColumnTrait, Condition, DatabaseConnection, EntityTrait, QueryFilter};

use super::PAIRING_TTL;
use crate::{
    entities::{
        prelude::{Printer, PrinterPairing},
        printer, printer_pairing,
    },
    error::AppError,
};

/// What one pass removed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Pruned {
    pub pairings: u64,
    pub unclaimed_printers: u64,
    pub jobs_expired: u64,
    pub rasters_dropped: u64,
    pub jobs_deleted: u64,
}

/// One pass, in dependency order: dead pairings (expired, or already exchanged), then
/// printers whose token was never collected (their pairing's exchange window is over, so
/// nothing can ever give them one), then the job queue's own pass.
pub async fn run(db: &DatabaseConnection) -> Result<Pruned, AppError> {
    let now = Utc::now();
    let pairings = PrinterPairing::delete_many()
        .filter(
            Condition::any()
                .add(printer_pairing::Column::ExpiresAt.lte(now))
                .add(printer_pairing::Column::ExchangedAt.is_not_null()),
        )
        .exec(db)
        .await?
        .rows_affected;
    // An approval re-arms its pairing for one more TTL, so a token-less printer older than
    // that (plus a minute of slack) can no longer be collected.
    let unclaimed_printers = Printer::delete_many()
        .filter(printer::Column::TokenHash.is_null())
        .filter(printer::Column::CreatedAt.lte(now - PAIRING_TTL - chrono::Duration::minutes(1)))
        .exec(db)
        .await?
        .rows_affected;
    let (jobs_expired, rasters_dropped, jobs_deleted) = super::jobs::prune(db).await?;
    Ok(Pruned {
        pairings,
        unclaimed_printers,
        jobs_expired,
        rasters_dropped,
        jobs_deleted,
    })
}
