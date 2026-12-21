//! The paired devices: resolving a device's token, the owner's list / rename / unpair, and
//! the password-reset sweep. **Every lookup names its kind** — a printer list never shows a
//! life counter, a life counter's token never resolves on a printer route, an id of one
//! kind is a 404 on the other's management routes. The deliberate exceptions: the
//! password-reset sweep (`revoke_all_for_user`, every kind by design) and `unpair`'s deletes
//! keyed by a device id it has already kind-checked. Nothing outside `crate::devices` queries
//! these tables (pinned by the source scan in `devices/mod.rs`).

use chrono::Utc;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, TransactionTrait, sea_query::Expr,
};

use super::DeviceKind;
use crate::{
    auth::secret::sha256_hex,
    entities::{
        card_display_state, device_pairing, life_device_change, paired_device,
        prelude::{CardDisplayState, DevicePairing, LifeDeviceChange, PairedDevice, PrintJob},
        print_job,
    },
    error::AppError,
};

/// The device of `kind` a presented token belongs to, or `None` for anything that is not a
/// live token of that kind (wrong label, unknown, unpaired, another kind's). One indexed
/// lookup on the hash.
pub async fn resolve_token(
    db: &DatabaseConnection,
    kind: DeviceKind,
    presented: &str,
) -> Result<Option<paired_device::Model>, AppError> {
    if !presented.starts_with(kind.token_prefix()) {
        return Ok(None);
    }
    Ok(PairedDevice::find()
        .filter(paired_device::Column::TokenHash.eq(sha256_hex(presented)))
        .filter(paired_device::Column::Kind.eq(kind.slug()))
        .one(db)
        .await?)
}

/// Whether the device still exists (a long poll re-checks it so an unpair ends the wait).
pub async fn exists(
    db: &DatabaseConnection,
    kind: DeviceKind,
    device_id: i32,
) -> Result<bool, AppError> {
    Ok(PairedDevice::find_by_id(device_id)
        .filter(paired_device::Column::Kind.eq(kind.slug()))
        .one(db)
        .await?
        .is_some())
}

/// Record that the device polled just now.
pub async fn stamp_seen(
    db: &DatabaseConnection,
    kind: DeviceKind,
    device_id: i32,
) -> Result<(), AppError> {
    PairedDevice::update_many()
        .col_expr(paired_device::Column::LastSeenAt, Expr::value(Utc::now()))
        .filter(paired_device::Column::Id.eq(device_id))
        .filter(paired_device::Column::Kind.eq(kind.slug()))
        .exec(db)
        .await?;
    Ok(())
}

/// The account's devices of `kind`, oldest first.
pub async fn list_for_user(
    db: &DatabaseConnection,
    kind: DeviceKind,
    user_id: i32,
) -> Result<Vec<paired_device::Model>, AppError> {
    Ok(PairedDevice::find()
        .filter(paired_device::Column::UserId.eq(user_id))
        .filter(paired_device::Column::Kind.eq(kind.slug()))
        .order_by_asc(paired_device::Column::Id)
        .all(db)
        .await?)
}

/// One of the account's devices of `kind`; `None` for an unknown id, another account's, or
/// another kind's.
pub async fn find_for_user<C: ConnectionTrait>(
    db: &C,
    kind: DeviceKind,
    device_id: i32,
    user_id: i32,
) -> Result<Option<paired_device::Model>, AppError> {
    Ok(PairedDevice::find_by_id(device_id)
        .filter(paired_device::Column::UserId.eq(user_id))
        .filter(paired_device::Column::Kind.eq(kind.slug()))
        .one(db)
        .await?)
}

/// Lock one of the account's devices of `kind` for the rest of `txn` (a no-op `UPDATE`,
/// which takes SQLite's writer lock and Postgres' row lock, and is also the ownership
/// check). `false` for a foreign/unknown/other-kind id.
pub async fn lock_for_write<C: ConnectionTrait>(
    txn: &C,
    kind: DeviceKind,
    device_id: i32,
    user_id: i32,
) -> Result<bool, AppError> {
    let locked = PairedDevice::update_many()
        .col_expr(
            paired_device::Column::Name,
            Expr::col(paired_device::Column::Name).into(),
        )
        .filter(paired_device::Column::Id.eq(device_id))
        .filter(paired_device::Column::UserId.eq(user_id))
        .filter(paired_device::Column::Kind.eq(kind.slug()))
        .exec(txn)
        .await?;
    Ok(locked.rows_affected == 1)
}

/// Rename one of the account's devices of `kind`; `None` for a foreign/unknown/other-kind
/// id.
pub async fn rename(
    db: &DatabaseConnection,
    kind: DeviceKind,
    device_id: i32,
    user_id: i32,
    name: &str,
) -> Result<Option<paired_device::Model>, AppError> {
    let updated = PairedDevice::update_many()
        .col_expr(paired_device::Column::Name, Expr::value(name))
        .filter(paired_device::Column::Id.eq(device_id))
        .filter(paired_device::Column::UserId.eq(user_id))
        .filter(paired_device::Column::Kind.eq(kind.slug()))
        .exec(db)
        .await?;
    if updated.rows_affected != 1 {
        return Ok(None);
    }
    find_for_user(db, kind, device_id, user_id).await
}

/// Unpair one of the account's devices of `kind`: its token stops working at once, and
/// what hangs off it goes with it — a printer's jobs, a life counter's remembered
/// `change_id`s, a card display's state — as does any pairing row pointing at it. `false` for a
/// foreign/unknown/other-kind id.
pub async fn unpair(
    db: &DatabaseConnection,
    kind: DeviceKind,
    device_id: i32,
    user_id: i32,
) -> Result<bool, AppError> {
    let txn = db.begin().await?;
    if find_for_user(&txn, kind, device_id, user_id)
        .await?
        .is_none()
    {
        txn.rollback().await?;
        return Ok(false);
    }
    match kind {
        DeviceKind::Printer => {
            PrintJob::delete_many()
                .filter(print_job::Column::PrinterId.eq(device_id))
                .exec(&txn)
                .await?;
        }
        DeviceKind::LifeCounter => {
            LifeDeviceChange::delete_many()
                .filter(life_device_change::Column::DeviceId.eq(device_id))
                .exec(&txn)
                .await?;
        }
        DeviceKind::CardDisplay => {
            CardDisplayState::delete_many()
                .filter(card_display_state::Column::DeviceId.eq(device_id))
                .exec(&txn)
                .await?;
        }
    }
    DevicePairing::delete_many()
        .filter(device_pairing::Column::DeviceId.eq(device_id))
        .exec(&txn)
        .await?;
    PairedDevice::delete_many()
        .filter(paired_device::Column::Id.eq(device_id))
        .filter(paired_device::Column::UserId.eq(user_id))
        .filter(paired_device::Column::Kind.eq(kind.slug()))
        .exec(&txn)
        .await?;
    txn.commit().await?;
    Ok(true)
}

/// Unpair **every** device of **every** kind of the account and drop every pairing it
/// approved (exchanged or not), in the caller's connection — the password reset folds this
/// into the transaction that bumps the session generation and revokes keys and OAuth
/// grants, so a device paired during a compromise does not survive recovery. Returns the
/// ids of the devices removed, so the caller can wake their waiting long polls once its
/// transaction commits (like unpair).
pub async fn revoke_all_for_user<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
) -> Result<Vec<i32>, AppError> {
    let ids: Vec<i32> = PairedDevice::find()
        .select_only()
        .column(paired_device::Column::Id)
        .filter(paired_device::Column::UserId.eq(user_id))
        .into_tuple()
        .all(db)
        .await?;
    PrintJob::delete_many()
        .filter(print_job::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    if !ids.is_empty() {
        LifeDeviceChange::delete_many()
            .filter(life_device_change::Column::DeviceId.is_in(ids.clone()))
            .exec(db)
            .await?;
        CardDisplayState::delete_many()
            .filter(card_display_state::Column::DeviceId.is_in(ids.clone()))
            .exec(db)
            .await?;
    }
    DevicePairing::delete_many()
        .filter(device_pairing::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    PairedDevice::delete_many()
        .filter(paired_device::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    Ok(ids)
}

/// Whether a device was seen within [`super::ONLINE_WINDOW_SECS`] of `now`.
pub fn is_online(device: &paired_device::Model, now: chrono::DateTime<Utc>) -> bool {
    device
        .last_seen_at
        .is_some_and(|seen| now - seen <= chrono::Duration::seconds(super::ONLINE_WINDOW_SECS))
}
