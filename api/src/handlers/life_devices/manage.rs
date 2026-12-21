//! The user's life counters: list, rename, unpair — all `SessionUser` (a delegated
//! credential never manages a device). A foreign, unknown or other-kind id is `404`.

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;

use super::dto::{LifeDeviceInfo, LifeDeviceList, RenameLifeDeviceRequest};
use crate::{
    auth::extractor::SessionUser,
    devices::{self, DeviceKind, MAX_DEVICE_NAME_CHARS, store},
    error::AppError,
    extract::{JsonBody, Path},
    state::AppState,
};

fn device_not_found() -> AppError {
    AppError::NotFound("life counter not found".to_string())
}

/// `GET /api/life-devices` — the caller's life counters, oldest first.
pub async fn list_life_devices(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
) -> Result<Json<LifeDeviceList>, AppError> {
    let now = Utc::now();
    let devices = store::list_for_user(&state.db, DeviceKind::LifeCounter, user.id)
        .await?
        .into_iter()
        .map(|device| LifeDeviceInfo::from_model(device, now))
        .collect();
    Ok(Json(LifeDeviceList { devices }))
}

/// `PATCH /api/life-devices/{id}` — rename.
pub async fn rename_life_device(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
    JsonBody(body): JsonBody<RenameLifeDeviceRequest>,
) -> Result<Json<LifeDeviceInfo>, AppError> {
    let name = devices::clean_required(&body.name, "name", MAX_DEVICE_NAME_CHARS)?;
    let device = store::rename(&state.db, DeviceKind::LifeCounter, id, user.id, &name)
        .await?
        .ok_or_else(device_not_found)?;
    Ok(Json(LifeDeviceInfo::from_model(device, Utc::now())))
}

/// `DELETE /api/life-devices/{id}` — unpair: the token is dead at once, its remembered
/// `change_id`s go with it, and a poll waiting on this instance ends (`401`). The account's
/// games are untouched.
pub async fn unpair_life_device(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    if !store::unpair(&state.db, DeviceKind::LifeCounter, id, user.id).await? {
        return Err(device_not_found());
    }
    state.device_signals.wake(id);
    Ok(StatusCode::NO_CONTENT)
}
