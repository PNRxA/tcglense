//! The paired devices: resolving a device's token, the owner's list / rename / unpair, and
//! the password-reset sweep. **Every lookup names its kind** — a printer list never shows a
//! life counter, a life counter's token never resolves on a printer route, an id of one
//! kind is a 404 on the other's management routes. The deliberate exceptions: the
//! password-reset sweep (`revoke_all_for_user`, every kind by design) and `unpair`'s deletes
//! keyed by a device id it has already kind-checked. Nothing outside `crate::devices` queries
//! these tables (pinned by the source scan in `devices/mod.rs`).
//!
//! **Lock order** (Postgres row locks): pairing rows, then device rows, then what hangs off a
//! device (jobs, `change_id`s, print proposals, a display's state). Every multi-statement writer
//! follows it — the token exchange takes pairing → device, a print or a card send device → child
//! (a life counter's print the printer's row, then its own proposal's) — so `unpair` and the
//! sweep must too, or the two sides deadlock (40P01).
//! (The approval inserts its device before claiming the pairing, but nobody can be waiting on a
//! row that isn't committed yet.)

use chrono::Utc;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, TransactionTrait, sea_query::Expr,
};

use super::DeviceKind;
use crate::{
    auth::secret::sha256_hex,
    entities::{
        card_display_state, device_pairing, life_device_change, life_device_proposal,
        paired_device,
        prelude::{
            CardDisplayState, DevicePairing, LifeDeviceChange, LifeDeviceProposal, PairedDevice,
            PrintJob,
        },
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
/// `change_id`s and print proposals, a card display's state — as does any pairing row pointing
/// at it. `false` for a foreign/unknown/other-kind id.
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
    // In the module's lock order: the pairings, then the device row, then its children.
    DevicePairing::delete_many()
        .filter(device_pairing::Column::DeviceId.eq(device_id))
        .exec(&txn)
        .await?;
    if !lock_for_write(&txn, kind, device_id, user_id).await? {
        // Unpaired by someone else since the look above.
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
            LifeDeviceProposal::delete_many()
                .filter(life_device_proposal::Column::DeviceId.eq(device_id))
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
    // In the module's lock order: the pairings, then the device rows (a no-op `UPDATE`, as
    // `lock_for_write`), then their children.
    DevicePairing::delete_many()
        .filter(device_pairing::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    PairedDevice::update_many()
        .col_expr(
            paired_device::Column::Name,
            Expr::col(paired_device::Column::Name).into(),
        )
        .filter(paired_device::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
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
        LifeDeviceProposal::delete_many()
            .filter(life_device_proposal::Column::DeviceId.is_in(ids.clone()))
            .exec(db)
            .await?;
        CardDisplayState::delete_many()
            .filter(card_display_state::Column::DeviceId.is_in(ids.clone()))
            .exec(db)
            .await?;
    }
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

/// Unpair and the sweep on a live connection, on either backend: run by the SQLite test below
/// and by `integration_pg.rs` on Postgres.
#[cfg(test)]
pub(crate) mod checks {
    use std::time::Duration;

    use sea_orm::{ActiveModelTrait, PaginatorTrait, Set};

    use super::*;

    const KINDS: [DeviceKind; 3] = [
        DeviceKind::Printer,
        DeviceKind::LifeCounter,
        DeviceKind::CardDisplay,
    ];

    /// A device of `kind` with one pairing row and one row in each of its kind's own tables.
    async fn seed(db: &DatabaseConnection, kind: DeviceKind, user_id: i32, tag: &str) -> i32 {
        let now = Utc::now();
        let device_id = paired_device::ActiveModel {
            user_id: Set(user_id),
            name: Set("Desk".into()),
            created_at: Set(now),
            kind: Set(kind.slug().into()),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("device")
        .id;
        device_pairing::ActiveModel {
            device_secret_hash: Set(format!("secret-{tag}-{device_id}")),
            user_code_hash: Set(format!("code-{tag}-{device_id}")),
            created_at: Set(now),
            expires_at: Set(now),
            user_id: Set(Some(user_id)),
            device_id: Set(Some(device_id)),
            approved_at: Set(Some(now)),
            kind: Set(kind.slug().into()),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("pairing");
        match kind {
            DeviceKind::Printer => {
                print_job::ActiveModel {
                    printer_id: Set(device_id),
                    user_id: Set(user_id),
                    title: Set("Opt".into()),
                    status: Set("queued".into()),
                    copies: Set(1),
                    width: Set(384),
                    height: Set(1),
                    created_at: Set(now),
                    ..Default::default()
                }
                .insert(db)
                .await
                .expect("job");
            }
            DeviceKind::LifeCounter => {
                life_device_change::ActiveModel {
                    device_id: Set(device_id),
                    change_id: Set("change-0001".into()),
                    session_id: Set(1),
                    player_id: Set(1),
                    event_id: Set(1),
                    created_at: Set(now),
                    ..Default::default()
                }
                .insert(db)
                .await
                .expect("change");
                life_device_proposal::ActiveModel {
                    device_id: Set(device_id),
                    proposal_id: Set("proposal-0001".into()),
                    card_id: Set(Some("opt".into())),
                    created_at: Set(now),
                    ..Default::default()
                }
                .insert(db)
                .await
                .expect("proposal");
            }
            DeviceKind::CardDisplay => {
                CardDisplayState::insert(card_display_state::ActiveModel {
                    device_id: Set(device_id),
                    revision: Set(0),
                    ..Default::default()
                })
                .exec_without_returning(db)
                .await
                .expect("state");
            }
        }
        device_id
    }

    /// Rows left in every table a device touches: devices, pairings, and the three kinds' own.
    async fn rows(db: &DatabaseConnection) -> [u64; 6] {
        [
            PairedDevice::find().count(db).await.unwrap(),
            DevicePairing::find().count(db).await.unwrap(),
            PrintJob::find().count(db).await.unwrap(),
            LifeDeviceChange::find().count(db).await.unwrap(),
            LifeDeviceProposal::find().count(db).await.unwrap(),
            CardDisplayState::find().count(db).await.unwrap(),
        ]
    }

    pub(crate) async fn check(db: &DatabaseConnection) {
        let owner = crate::test_support::insert_user(db, "unpair-owner@example.com").await;
        let other = crate::test_support::insert_user(db, "unpair-other@example.com").await;
        for kind in KINDS {
            seed(db, kind, other, "other").await;
        }
        let others = rows(db).await;
        assert_eq!(others, [3, 3, 1, 1, 1, 1]);

        for kind in KINDS {
            let id = seed(db, kind, owner, "one").await;
            let seeded = rows(db).await;
            assert!(!unpair(db, kind, id, other).await.unwrap(), "foreign");
            for wrong in KINDS.into_iter().filter(|other| *other != kind) {
                assert!(!unpair(db, wrong, id, owner).await.unwrap(), "other kind");
            }
            assert_eq!(rows(db).await, seeded, "a refusal deletes nothing");
            assert!(unpair(db, kind, id, owner).await.unwrap());
            assert_eq!(rows(db).await, others, "{}", kind.slug());
            assert!(!unpair(db, kind, id, owner).await.unwrap(), "already gone");
        }

        let mut ids = Vec::new();
        for kind in KINDS {
            ids.push(seed(db, kind, owner, "all").await);
        }
        let mut swept = revoke_all_for_user(db, owner).await.unwrap();
        swept.sort_unstable();
        assert_eq!(swept, ids);
        assert_eq!(rows(db).await, others);
    }

    /// Postgres only: with `set_card`'s or the token exchange's first lock already held, an
    /// unpair or a sweep waits for it, and the holder's second lock is still free — the opposite
    /// order would abort one of the two (40P01).
    pub(crate) async fn check_lock_order(db: &DatabaseConnection) {
        for (round, sweep) in [false, true].into_iter().enumerate() {
            for exchange in [false, true] {
                let email = format!("lock-order-{round}-{exchange}@example.com");
                let user_id = crate::test_support::insert_user(db, &email).await;
                let kind = DeviceKind::CardDisplay;
                let id = seed(db, kind, user_id, "lock").await;

                let holder = db.begin().await.unwrap();
                if exchange {
                    DevicePairing::update_many()
                        .col_expr(device_pairing::Column::ExchangedAt, Expr::value(Utc::now()))
                        .filter(device_pairing::Column::DeviceId.eq(id))
                        .exec(&holder)
                        .await
                        .unwrap();
                } else {
                    assert!(lock_for_write(&holder, kind, id, user_id).await.unwrap());
                }
                let waiting = tokio::spawn({
                    let db = db.clone();
                    async move {
                        if sweep {
                            let txn = db.begin().await?;
                            let ids = revoke_all_for_user(&txn, user_id).await?;
                            txn.commit().await?;
                            Ok::<_, AppError>(ids == [id])
                        } else {
                            unpair(&db, kind, id, user_id).await
                        }
                    }
                });
                // Long enough for it to reach (and block on) the held row.
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert!(!waiting.is_finished(), "it waits for the holder's lock");
                if exchange {
                    assert!(lock_for_write(&holder, kind, id, user_id).await.unwrap());
                } else {
                    CardDisplayState::update_many()
                        .col_expr(card_display_state::Column::Revision, Expr::value(1))
                        .filter(card_display_state::Column::DeviceId.eq(id))
                        .exec(&holder)
                        .await
                        .expect("the state row is free while the device row is held");
                }
                holder.commit().await.unwrap();
                assert!(waiting.await.unwrap().expect("no deadlock"));
            }
        }
        assert_eq!(rows(db).await, [0; 6]);
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn unpair_and_the_sweep_clear_every_kind_and_nothing_else() {
        let db = crate::test_support::migrated_memory_db().await;
        super::checks::check(&db).await;
    }
}
