//! The `card_display_states` rows: what each display should show, the panel it last described
//! and what it last reported. One row per display, created lazily; ownership is the caller's
//! (the device extractor, or [`devices::store::lock_for_write`] here for the owner's writes).
//!
//! The device (panel, battery, ack) and the owner (send, clear) write different columns, each
//! with a column-wise `UPDATE`, so neither can overwrite the other's half.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, Set,
    TransactionTrait,
    sea_query::{Expr, OnConflict},
};
use serde::{Deserialize, Serialize};

use super::{panel::Panel, version::version_of};
use crate::{
    devices::{DeviceKind, store},
    entities::{card_display_state, prelude::CardDisplayState},
    error::AppError,
};

/// The card a display should show: an intent, never pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intent {
    pub game: String,
    /// External card id.
    pub card_id: String,
    pub face: i32,
    pub sent_at: DateTime<Utc>,
}

/// What a device reports about a version (the ack's `status`, and the `shown_status` column).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum CardDisplayShownStatus {
    Shown,
    Failed,
}

impl CardDisplayShownStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Shown => "shown",
            Self::Failed => "failed",
        }
    }
}

/// The device's last report on a version that was current when it reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub version: String,
    pub status: CardDisplayShownStatus,
    pub at: DateTime<Utc>,
    pub detail: Option<String>,
}

/// One display's state, typed. [`Default`] is a display with no row yet: never polled, never
/// sent a card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayState {
    pub revision: i64,
    pub panel: Option<Panel>,
    pub intent: Option<Intent>,
    pub shown: Option<Shown>,
    pub battery_percent: Option<i32>,
}

impl DisplayState {
    fn from_row(row: card_display_state::Model) -> Self {
        let panel = match (
            row.panel_width,
            row.panel_height,
            row.panel_bits,
            row.panel_rotation,
        ) {
            // Re-validated: a stored panel sizes the render's buffers.
            (Some(w), Some(h), Some(b), Some(r)) => {
                Panel::new(w.into(), h.into(), b.into(), r.into()).ok()
            }
            _ => None,
        };
        let intent = match (row.game, row.card_id, row.face, row.sent_at) {
            (Some(game), Some(card_id), Some(face), Some(sent_at)) => Some(Intent {
                game,
                card_id,
                face,
                sent_at,
            }),
            _ => None,
        };
        let shown = match (row.shown_version, row.shown_status, row.shown_at) {
            (Some(version), Some(status), Some(at)) => Some(Shown {
                version,
                status: if status == CardDisplayShownStatus::Shown.as_str() {
                    CardDisplayShownStatus::Shown
                } else {
                    CardDisplayShownStatus::Failed
                },
                at,
                detail: row.shown_detail,
            }),
            _ => None,
        };
        Self {
            revision: row.revision,
            panel,
            intent,
            shown,
            battery_percent: row.battery_percent,
        }
    }

    /// The version of what `device_id` should be showing now.
    pub fn version(&self, device_id: i32) -> String {
        version_of(device_id, self.revision, self.intent.as_ref(), self.panel)
    }
}

/// One display's state ([`DisplayState::default`] before it has a row).
pub async fn load<C: ConnectionTrait>(db: &C, device_id: i32) -> Result<DisplayState, AppError> {
    Ok(CardDisplayState::find_by_id(device_id)
        .one(db)
        .await?
        .map(DisplayState::from_row)
        .unwrap_or_default())
}

/// The states of `device_ids`, keyed by device id (a display without a row is absent).
pub async fn load_many(
    db: &DatabaseConnection,
    device_ids: Vec<i32>,
) -> Result<HashMap<i32, DisplayState>, AppError> {
    if device_ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(CardDisplayState::find()
        .filter(card_display_state::Column::DeviceId.is_in(device_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|row| (row.device_id, DisplayState::from_row(row)))
        .collect())
}

/// Make sure `device_id` has a row (a no-op when it does).
async fn ensure_row<C: ConnectionTrait>(db: &C, device_id: i32) -> Result<(), AppError> {
    CardDisplayState::insert(card_display_state::ActiveModel {
        device_id: Set(device_id),
        revision: Set(0),
        ..Default::default()
    })
    .on_conflict(
        OnConflict::column(card_display_state::Column::DeviceId)
            .do_nothing()
            .to_owned(),
    )
    .exec_without_returning(db)
    .await?;
    Ok(())
}

/// Store what a state poll reported — the panel, and the battery when it sent a usable value —
/// writing only when something changed (a long-polling device repeats itself every 25 s).
pub async fn record_report(
    db: &DatabaseConnection,
    device_id: i32,
    panel: Panel,
    battery: Option<i32>,
) -> Result<(), AppError> {
    let known = load(db, device_id).await?;
    let new_battery = battery.filter(|b| known.battery_percent != Some(*b));
    if known.panel == Some(panel) && new_battery.is_none() {
        return Ok(());
    }
    ensure_row(db, device_id).await?;
    let mut update = CardDisplayState::update_many()
        .col_expr(
            card_display_state::Column::PanelWidth,
            Expr::value(panel.width as i32),
        )
        .col_expr(
            card_display_state::Column::PanelHeight,
            Expr::value(panel.height as i32),
        )
        .col_expr(
            card_display_state::Column::PanelBits,
            Expr::value(panel.bits as i32),
        )
        .col_expr(
            card_display_state::Column::PanelRotation,
            Expr::value(panel.rotation as i32),
        );
    if let Some(battery) = new_battery {
        update = update.col_expr(
            card_display_state::Column::BatteryPercent,
            Expr::value(battery),
        );
    }
    update
        .filter(card_display_state::Column::DeviceId.eq(device_id))
        .exec(db)
        .await?;
    Ok(())
}

/// Set (or, with `None`, clear) the current card of one of `user_id`'s displays. `false` for a
/// foreign, unknown or other-kind id. A send always bumps the revision (sending the same card
/// again redraws it); clearing a display that shows nothing changes nothing.
pub async fn set_card(
    db: &DatabaseConnection,
    device_id: i32,
    user_id: i32,
    card: Option<&Intent>,
) -> Result<bool, AppError> {
    let txn = db.begin().await?;
    if !store::lock_for_write(&txn, DeviceKind::CardDisplay, device_id, user_id).await? {
        txn.rollback().await?;
        return Ok(false);
    }
    let mut update = CardDisplayState::update_many()
        .col_expr(
            card_display_state::Column::Revision,
            Expr::col(card_display_state::Column::Revision).add(1),
        )
        .col_expr(
            card_display_state::Column::Game,
            Expr::value(card.map(|c| c.game.clone())),
        )
        .col_expr(
            card_display_state::Column::CardId,
            Expr::value(card.map(|c| c.card_id.clone())),
        )
        .col_expr(
            card_display_state::Column::Face,
            Expr::value(card.map(|c| c.face)),
        )
        .col_expr(
            card_display_state::Column::SentAt,
            Expr::value(card.map(|c| c.sent_at)),
        )
        .filter(card_display_state::Column::DeviceId.eq(device_id));
    if card.is_some() {
        ensure_row(&txn, device_id).await?;
    } else {
        update = update.filter(card_display_state::Column::CardId.is_not_null());
    }
    update.exec(&txn).await?;
    txn.commit().await?;
    Ok(true)
}

/// Record the device's report on `version` — only when it is this display's current one (a
/// stale report is accepted and dropped), and only when it says something new. The revision in
/// the predicate keeps a report from landing on a card sent in between.
pub async fn record_shown(
    db: &DatabaseConnection,
    device_id: i32,
    version: &str,
    status: CardDisplayShownStatus,
    detail: Option<String>,
) -> Result<(), AppError> {
    let state = load(db, device_id).await?;
    if state.version(device_id) != version {
        return Ok(());
    }
    if state
        .shown
        .as_ref()
        .is_some_and(|s| s.version == version && s.status == status && s.detail == detail)
    {
        return Ok(());
    }
    CardDisplayState::update_many()
        .col_expr(
            card_display_state::Column::ShownVersion,
            Expr::value(version),
        )
        .col_expr(
            card_display_state::Column::ShownStatus,
            Expr::value(status.as_str()),
        )
        .col_expr(card_display_state::Column::ShownAt, Expr::value(Utc::now()))
        .col_expr(card_display_state::Column::ShownDetail, Expr::value(detail))
        .filter(card_display_state::Column::DeviceId.eq(device_id))
        .filter(card_display_state::Column::Revision.eq(state.revision))
        .exec(db)
        .await?;
    Ok(())
}

/// The store on a live connection, on either backend: run by the SQLite test below and by
/// `integration_pg.rs` on Postgres (the typed NULL binds are what differ).
#[cfg(test)]
pub(crate) mod checks {
    use sea_orm::ActiveModelTrait;

    use super::*;
    use crate::entities::paired_device;

    pub(crate) async fn check(db: &DatabaseConnection) {
        let user_id = crate::test_support::insert_user(db, "display-states@example.com").await;
        let device_id = paired_device::ActiveModel {
            user_id: Set(user_id),
            name: Set("Desk".into()),
            created_at: Set(Utc::now()),
            kind: Set(DeviceKind::CardDisplay.slug().into()),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("device")
        .id;
        let panel = Panel::new(800, 480, 1, 90).unwrap();
        let card = Intent {
            game: "mtg".into(),
            card_id: "abc".into(),
            face: 1,
            sent_at: Utc::now(),
        };

        assert_eq!(load(db, device_id).await.unwrap(), DisplayState::default());
        // Clearing before anything was sent writes nothing.
        assert!(set_card(db, device_id, user_id, None).await.unwrap());
        assert_eq!(load(db, device_id).await.unwrap().revision, 0);

        record_report(db, device_id, panel, Some(80)).await.unwrap();
        record_report(db, device_id, panel, None).await.unwrap();
        let polled = load(db, device_id).await.unwrap();
        assert_eq!(polled.panel, Some(panel));
        assert_eq!(polled.battery_percent, Some(80), "kept when not reported");

        assert!(
            !set_card(db, device_id, user_id + 1, Some(&card))
                .await
                .unwrap()
        );
        assert!(set_card(db, device_id, user_id, Some(&card)).await.unwrap());
        let sent = load(db, device_id).await.unwrap();
        assert_eq!(sent.revision, 1);
        assert_eq!(sent.intent.as_ref().map(|i| i.face), Some(1));
        assert_eq!(sent.panel, Some(panel), "a send leaves the panel alone");
        assert_ne!(polled.version(device_id), sent.version(device_id));

        // A stale ack is dropped, the current one recorded, a repeat leaves its time alone.
        let shown = CardDisplayShownStatus::Shown;
        record_shown(db, device_id, &polled.version(device_id), shown, None)
            .await
            .unwrap();
        assert_eq!(load(db, device_id).await.unwrap().shown, None);
        let current = sent.version(device_id);
        record_shown(db, device_id, &current, shown, None)
            .await
            .unwrap();
        let first = load(db, device_id).await.unwrap().shown.expect("recorded");
        record_shown(db, device_id, &current, shown, None)
            .await
            .unwrap();
        assert_eq!(load(db, device_id).await.unwrap().shown, Some(first));

        assert!(set_card(db, device_id, user_id, None).await.unwrap());
        let cleared = load(db, device_id).await.unwrap();
        assert_eq!((cleared.revision, cleared.intent.clone()), (2, None));
        assert!(set_card(db, device_id, user_id, None).await.unwrap());
        assert_eq!(load(db, device_id).await.unwrap(), cleared, "idempotent");

        // Unpairing takes the row with it.
        assert!(
            store::unpair(db, DeviceKind::CardDisplay, device_id, user_id)
                .await
                .unwrap()
        );
        assert!(
            CardDisplayState::find_by_id(device_id)
                .one(db)
                .await
                .unwrap()
                .is_none()
        );
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn the_store_keeps_each_half_and_only_moves_what_changed() {
        let db = crate::test_support::migrated_memory_db().await;
        super::checks::check(&db).await;
    }
}
