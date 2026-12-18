//! The paired printers: resolving a device's `tcgp_` token, the owner's list / rename /
//! unpair, and the password-reset sweep.

use chrono::Utc;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, TransactionTrait, sea_query::Expr,
};

use super::PRINTER_TOKEN_PREFIX;
use crate::{
    auth::secret::sha256_hex,
    entities::{
        prelude::{PrintJob, Printer, PrinterPairing},
        print_job, printer, printer_pairing,
    },
    error::AppError,
};

/// The printer a presented device token belongs to, or `None` for anything that is not a
/// live `tcgp_` token (wrong label, unknown, unpaired). One indexed lookup on the hash.
pub async fn resolve_token(
    db: &DatabaseConnection,
    presented: &str,
) -> Result<Option<printer::Model>, AppError> {
    if !presented.starts_with(PRINTER_TOKEN_PREFIX) {
        return Ok(None);
    }
    Ok(Printer::find()
        .filter(printer::Column::TokenHash.eq(sha256_hex(presented)))
        .one(db)
        .await?)
}

/// Whether the printer still exists (a long poll re-checks it so an unpair ends the wait).
pub async fn exists(db: &DatabaseConnection, printer_id: i32) -> Result<bool, AppError> {
    Ok(Printer::find_by_id(printer_id).one(db).await?.is_some())
}

/// Record that the device polled just now.
pub async fn stamp_seen(db: &DatabaseConnection, printer_id: i32) -> Result<(), AppError> {
    Printer::update_many()
        .col_expr(printer::Column::LastSeenAt, Expr::value(Utc::now()))
        .filter(printer::Column::Id.eq(printer_id))
        .exec(db)
        .await?;
    Ok(())
}

/// The account's printers, oldest first.
pub async fn list_for_user(
    db: &DatabaseConnection,
    user_id: i32,
) -> Result<Vec<printer::Model>, AppError> {
    Ok(Printer::find()
        .filter(printer::Column::UserId.eq(user_id))
        .order_by_asc(printer::Column::Id)
        .all(db)
        .await?)
}

/// One of the account's printers; `None` for an unknown id or another account's.
pub async fn find_for_user<C: ConnectionTrait>(
    db: &C,
    printer_id: i32,
    user_id: i32,
) -> Result<Option<printer::Model>, AppError> {
    Ok(Printer::find_by_id(printer_id)
        .filter(printer::Column::UserId.eq(user_id))
        .one(db)
        .await?)
}

/// Rename one of the account's printers; `None` for a foreign/unknown id.
pub async fn rename(
    db: &DatabaseConnection,
    printer_id: i32,
    user_id: i32,
    name: &str,
) -> Result<Option<printer::Model>, AppError> {
    let updated = Printer::update_many()
        .col_expr(printer::Column::Name, Expr::value(name))
        .filter(printer::Column::Id.eq(printer_id))
        .filter(printer::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    if updated.rows_affected != 1 {
        return Ok(None);
    }
    find_for_user(db, printer_id, user_id).await
}

/// Unpair one of the account's printers: its token stops working at once and its jobs and
/// any pairing row pointing at it go with it. `false` for a foreign/unknown id.
pub async fn unpair(
    db: &DatabaseConnection,
    printer_id: i32,
    user_id: i32,
) -> Result<bool, AppError> {
    let txn = db.begin().await?;
    if find_for_user(&txn, printer_id, user_id).await?.is_none() {
        txn.rollback().await?;
        return Ok(false);
    }
    PrintJob::delete_many()
        .filter(print_job::Column::PrinterId.eq(printer_id))
        .exec(&txn)
        .await?;
    PrinterPairing::delete_many()
        .filter(printer_pairing::Column::PrinterId.eq(printer_id))
        .exec(&txn)
        .await?;
    Printer::delete_many()
        .filter(printer::Column::Id.eq(printer_id))
        .filter(printer::Column::UserId.eq(user_id))
        .exec(&txn)
        .await?;
    txn.commit().await?;
    Ok(true)
}

/// Unpair **every** printer of the account and drop every pairing it approved (exchanged or
/// not), in the caller's connection — the password reset folds this into the transaction
/// that bumps the session generation and revokes keys and OAuth grants, so a printer paired
/// during a compromise does not survive recovery. Returns the ids of the printers removed, so
/// the caller can wake their waiting long polls once its transaction commits (like unpair).
pub async fn revoke_all_for_user<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
) -> Result<Vec<i32>, AppError> {
    let ids: Vec<i32> = Printer::find()
        .select_only()
        .column(printer::Column::Id)
        .filter(printer::Column::UserId.eq(user_id))
        .into_tuple()
        .all(db)
        .await?;
    PrintJob::delete_many()
        .filter(print_job::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    PrinterPairing::delete_many()
        .filter(printer_pairing::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    Printer::delete_many()
        .filter(printer::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    Ok(ids)
}

/// Whether a printer polled within [`super::ONLINE_WINDOW_SECS`] of `now`.
pub fn is_online(printer: &printer::Model, now: chrono::DateTime<Utc>) -> bool {
    printer
        .last_seen_at
        .is_some_and(|seen| now - seen <= chrono::Duration::seconds(super::ONLINE_WINDOW_SECS))
}
