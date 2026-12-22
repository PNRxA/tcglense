//! The user's card displays: list, rename, unpair — all `SessionUser` (a delegated credential
//! never manages a device). A foreign, unknown or other-kind id is `404`. Also the one place a
//! device row, its state and its current card's catalog row become a [`CardDisplayInfo`].

use std::collections::HashMap;

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use super::dto::{CardDisplayCurrent, CardDisplayInfo, CardDisplayList, RenameCardDisplayRequest};
use crate::{
    auth::extractor::SessionUser,
    card_displays::states::{self, Intent},
    devices::{self, DeviceKind, MAX_DEVICE_NAME_CHARS, store},
    entities::{card, paired_device, prelude::Card},
    error::AppError,
    extract::{JsonBody, Path},
    state::AppState,
};

const KIND: DeviceKind = DeviceKind::CardDisplay;

pub(super) fn display_not_found() -> AppError {
    AppError::NotFound("card display not found".to_string())
}

/// `404` unless `id` is one of `user_id`'s displays.
pub(super) async fn require_display(
    state: &AppState,
    id: i32,
    user_id: i32,
) -> Result<paired_device::Model, AppError> {
    store::find_for_user(&state.db, KIND, id, user_id)
        .await?
        .ok_or_else(display_not_found)
}

/// `(game, external id)` → `(name, set code, collector number)`.
type CardLabels = HashMap<(String, String), (String, String, String)>;

/// The names the current cards are listed under, in one query (at most one card a display).
async fn card_labels(
    state: &AppState,
    intents: impl Iterator<Item = &Intent>,
) -> Result<CardLabels, AppError> {
    let ids: Vec<String> = intents.map(|intent| intent.card_id.clone()).collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(String, String, String, String, String)> = Card::find()
        .select_only()
        .columns([
            card::Column::Game,
            card::Column::ExternalId,
            card::Column::Name,
            card::Column::SetCode,
            card::Column::CollectorNumber,
        ])
        .filter(card::Column::ExternalId.is_in(ids))
        .into_tuple()
        .all(&state.db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(game, id, name, set, number)| ((game, id), (name, set, number)))
        .collect())
}

/// The wire shape of `devices` (the caller's own), in order.
async fn infos_of(
    state: &AppState,
    devices: Vec<paired_device::Model>,
) -> Result<Vec<CardDisplayInfo>, AppError> {
    let mut states =
        states::load_many(&state.db, devices.iter().map(|device| device.id).collect()).await?;
    let labels = card_labels(
        state,
        states.values().filter_map(|state| state.intent.as_ref()),
    )
    .await?;
    let now = Utc::now();
    Ok(devices
        .into_iter()
        .map(|device| {
            let state = states.remove(&device.id).unwrap_or_default();
            let version = state.version(device.id);
            let current = state.intent.map(|intent| {
                let key = (intent.game, intent.card_id);
                // A printing the catalog has since dropped is still named by its id.
                let (name, set_code, collector_number) = labels
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| (key.1.clone(), String::new(), String::new()));
                CardDisplayCurrent {
                    game: key.0,
                    card_id: key.1,
                    face: intent.face,
                    name,
                    set_code,
                    collector_number,
                    sent_at: intent.sent_at,
                    version,
                }
            });
            CardDisplayInfo {
                online: store::is_online(&device, now),
                id: device.id,
                name: device.name,
                model: device.model,
                firmware: device.firmware,
                created_at: device.created_at,
                last_seen_at: device.last_seen_at,
                panel: state.panel.map(Into::into),
                battery_percent: state.battery_percent,
                current,
                shown: state.shown.map(Into::into),
            }
        })
        .collect())
}

/// [`infos_of`] for one display.
pub(super) async fn info_of(
    state: &AppState,
    device: paired_device::Model,
) -> Result<CardDisplayInfo, AppError> {
    infos_of(state, vec![device])
        .await?
        .pop()
        .ok_or_else(display_not_found)
}

/// `GET /api/card-displays` — the caller's displays, oldest first.
pub async fn list_card_displays(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
) -> Result<Json<CardDisplayList>, AppError> {
    let devices = store::list_for_user(&state.db, KIND, user.id).await?;
    Ok(Json(CardDisplayList {
        displays: infos_of(&state, devices).await?,
    }))
}

/// `PATCH /api/card-displays/{id}` — rename.
pub async fn rename_card_display(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
    JsonBody(body): JsonBody<RenameCardDisplayRequest>,
) -> Result<Json<CardDisplayInfo>, AppError> {
    let name = devices::clean_required(&body.name, "name", MAX_DEVICE_NAME_CHARS)?;
    let device = store::rename(&state.db, KIND, id, user.id, &name)
        .await?
        .ok_or_else(display_not_found)?;
    Ok(Json(info_of(&state, device).await?))
}

/// `DELETE /api/card-displays/{id}` — unpair: the token is dead at once, the display's state
/// goes with it, and a poll waiting on this instance ends (`401`).
pub async fn unpair_card_display(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    if !store::unpair(&state.db, KIND, id, user.id).await? {
        return Err(display_not_found());
    }
    state.device_signals.wake(id);
    Ok(StatusCode::NO_CONTENT)
}
