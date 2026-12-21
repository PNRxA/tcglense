//! The signed-in user's side of pairing a life counter: preview a code, then approve it.
//! `SessionUser` both; the shared device pairing cores (`handlers::devices::pairing`, kind
//! `life_counter`) — one generic `404` for an unknown, expired, already used, malformed or
//! other-kind code (a printer's code typed here included). Bounded like the printer's: the
//! 40-bit code, its 10-minute life, the per-user General bucket and the per-IP
//! `IpRoute::LifeDeviceClaim` class.

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;

use super::dto::LifeDeviceInfo;
use crate::{
    auth::extractor::SessionUser,
    devices::DeviceKind,
    error::AppError,
    extract::JsonBody,
    handlers::devices::{
        dto::{ApprovePairingRequest, PairingPreview, PairingPreviewRequest},
        pairing::{approve_for, preview_for},
    },
    state::AppState,
};

/// `POST /api/life-devices/pairing/preview` — what device is asking, before the user
/// approves.
pub async fn preview_pairing(
    State(state): State<AppState>,
    SessionUser(_user): SessionUser,
    JsonBody(body): JsonBody<PairingPreviewRequest>,
) -> Result<Json<PairingPreview>, AppError> {
    Ok(Json(
        preview_for(&state, DeviceKind::LifeCounter, &body.code).await?,
    ))
}

/// `POST /api/life-devices/pairing/approve` — pair the device to the caller's account.
/// `201` with the device; `422` for a bad name or at the twelve-device cap.
pub async fn approve_pairing(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    JsonBody(body): JsonBody<ApprovePairingRequest>,
) -> Result<(StatusCode, Json<LifeDeviceInfo>), AppError> {
    let device = approve_for(&state, DeviceKind::LifeCounter, &user, body).await?;
    Ok((
        StatusCode::CREATED,
        Json(LifeDeviceInfo::from_model(device, Utc::now())),
    ))
}
