//! Housekeeping for the device tables, run from `tasks.rs`: every maintenance tick
//! (whatever the flags — it is a no-op on empty tables) and, while any device feature is on
//! (`PRINTERS_ENABLED`, `LIFE_DEVICES_ENABLED`, `CARD_DISPLAYS_ENABLED`), on its own short
//! period so queued rasters don't linger for hours. A card display's state has no pass of its
//! own: one row per display, gone with it.
//!
//! The pass only bounds storage — nothing here is load-bearing for correctness: every rule
//! it applies (a pairing's expiry, a job's TTL, a `change_id`'s 24 h memory, a print
//! proposal's 10 minutes) is also enforced in the queries that read.

use chrono::Utc;
use sea_orm::{ColumnTrait, Condition, DatabaseConnection, EntityTrait, QueryFilter};

use super::PAIRING_TTL;
use crate::{
    entities::{
        device_pairing, paired_device,
        prelude::{DevicePairing, PairedDevice},
    },
    error::AppError,
};

/// What one pass removed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Pruned {
    pub pairings: u64,
    pub unclaimed_devices: u64,
    pub jobs_expired: u64,
    pub rasters_dropped: u64,
    pub jobs_deleted: u64,
    pub life_changes_deleted: u64,
    pub life_proposals_deleted: u64,
}

/// One pass, in dependency order: dead pairings (expired, or already exchanged — every
/// kind), then devices whose token was never collected (their pairing's exchange window is
/// over, so nothing can ever give them one — every kind), then the print queue's own pass,
/// then the life counters' remembered `change_id`s past their 24 hours and their print
/// proposals past their use.
pub async fn run(db: &DatabaseConnection) -> Result<Pruned, AppError> {
    let now = Utc::now();
    let pairings = DevicePairing::delete_many()
        .filter(
            Condition::any()
                .add(device_pairing::Column::ExpiresAt.lte(now))
                .add(device_pairing::Column::ExchangedAt.is_not_null()),
        )
        .exec(db)
        .await?
        .rows_affected;
    // An approval re-arms its pairing for one more TTL, so a token-less device older than
    // that (plus a minute of slack) can no longer be collected.
    let unclaimed_devices = PairedDevice::delete_many()
        .filter(paired_device::Column::TokenHash.is_null())
        .filter(
            paired_device::Column::CreatedAt.lte(now - PAIRING_TTL - chrono::Duration::minutes(1)),
        )
        .exec(db)
        .await?
        .rows_affected;
    let (jobs_expired, rasters_dropped, jobs_deleted) = crate::printers::jobs::prune(db).await?;
    let life_changes_deleted = crate::life_devices::changes::prune(db).await?;
    let life_proposals_deleted = crate::life_devices::proposals::prune(db).await?;
    Ok(Pruned {
        pairings,
        unclaimed_devices,
        jobs_expired,
        rasters_dropped,
        jobs_deleted,
        life_changes_deleted,
        life_proposals_deleted,
    })
}
