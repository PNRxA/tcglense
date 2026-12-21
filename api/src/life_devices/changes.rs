//! The `change_id` a life counter sends with each delta, remembered for
//! [`CHANGE_RETENTION`] in `life_device_changes` so a retry of a change whose response was
//! lost is recognised instead of applied twice. Read and written only inside the life
//! adjust core's transaction (`handlers::tools::life::events::adjust_life_with`), under the
//! session's write lock, so applying a change and remembering it are one atomic step.

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    Set,
};

use super::CHANGE_RETENTION;
use crate::{
    entities::{life_device_change, prelude::LifeDeviceChange},
    error::AppError,
};

/// Shortest and longest accepted `change_id`.
pub const CHANGE_ID_MIN: usize = 8;
pub const CHANGE_ID_MAX: usize = 64;

/// `422` unless `change_id` is 8–64 characters of `A–Z a–z 0–9 _ -`.
pub fn validate_change_id(change_id: &str) -> Result<(), AppError> {
    let shaped = (CHANGE_ID_MIN..=CHANGE_ID_MAX).contains(&change_id.len())
        && change_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if shaped {
        return Ok(());
    }
    Err(AppError::Validation(format!(
        "change_id must be {CHANGE_ID_MIN}–{CHANGE_ID_MAX} characters of A–Z, a–z, 0–9, _ and -"
    )))
}

/// The change this device already sent under `change_id`, if remembered. A row past its
/// retention is forgotten here (deleted on the same connection, so the unique index never
/// refuses the fresh insert), whether or not the prune has run yet.
pub async fn find_on<C: ConnectionTrait>(
    db: &C,
    device_id: i32,
    change_id: &str,
    now: DateTime<Utc>,
) -> Result<Option<life_device_change::Model>, AppError> {
    let Some(row) = LifeDeviceChange::find()
        .filter(life_device_change::Column::DeviceId.eq(device_id))
        .filter(life_device_change::Column::ChangeId.eq(change_id))
        .one(db)
        .await?
    else {
        return Ok(None);
    };
    if row.created_at > now - CHANGE_RETENTION {
        return Ok(Some(row));
    }
    LifeDeviceChange::delete_by_id(row.id).exec(db).await?;
    Ok(None)
}

/// What [`insert_on`] remembers.
pub struct NewChange<'a> {
    pub device_id: i32,
    pub change_id: &'a str,
    pub session_id: i32,
    pub player_id: i32,
    pub event_id: i32,
}

/// Remember an applied change, on the transaction that applied it.
///
/// The lookup in [`find_on`] is serialised only by the *game's* write lock, while the unique
/// index is `(device_id, change_id)` across every game. So two concurrent requests from one
/// device that reuse a `change_id` on two different games (Postgres, or several instances) can
/// both miss in [`find_on`]; the loser's insert then hits the unique index. That is exactly the
/// contracted `422 change_id_reused` (a same-game retry is serialised by the game lock and
/// answers `duplicate`), so the violation is mapped to it here — the caller's transaction is
/// dropped on the error, rolling the life change back, so nothing is applied twice.
pub async fn insert_on<C: ConnectionTrait>(
    db: &C,
    change: NewChange<'_>,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    life_device_change::ActiveModel {
        device_id: Set(change.device_id),
        change_id: Set(change.change_id.to_string()),
        session_id: Set(change.session_id),
        player_id: Set(change.player_id),
        event_id: Set(change.event_id),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .map_err(|err| {
        if crate::db::is_unique_violation(&err) {
            change_id_reused()
        } else {
            AppError::from(err)
        }
    })?;
    Ok(())
}

/// The contracted refusal of a `change_id` this device already used for another game or seat.
pub fn change_id_reused() -> AppError {
    AppError::CodedValidation {
        code: "change_id_reused",
        message: "this change_id was already used for another game or seat".to_string(),
    }
}

/// Delete every remembered change past its retention (the device prune).
pub async fn prune(db: &DatabaseConnection) -> Result<u64, AppError> {
    Ok(LifeDeviceChange::delete_many()
        .filter(life_device_change::Column::CreatedAt.lte(Utc::now() - CHANGE_RETENTION))
        .exec(db)
        .await?
        .rows_affected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_ids_are_bounded_and_url_safe() {
        assert!(validate_change_id("9f2c41d07a3be815-42").is_ok());
        assert!(validate_change_id("abcdefgh").is_ok());
        assert!(validate_change_id(&"a".repeat(64)).is_ok());
        assert!(validate_change_id("A_b-0").is_err(), "too short");
        assert!(validate_change_id(&"a".repeat(65)).is_err(), "too long");
        assert!(validate_change_id("abcd efgh").is_err());
        assert!(validate_change_id("abcdéfgh").is_err());
        assert!(validate_change_id("abcd/efgh").is_err());
        assert!(validate_change_id("").is_err());
    }
}
