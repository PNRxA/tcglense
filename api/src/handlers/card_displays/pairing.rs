//! The signed-in user's side of pairing a card display: preview a code, then approve it.
//! `SessionUser` both; the shared device pairing cores (`handlers::devices::pairing`, kind
//! `card_display`) — one generic `404` for an unknown, expired, already used, malformed or
//! other-kind code. Bounded like the other kinds': the 40-bit code, its 10-minute life, the
//! per-user General bucket and the per-IP `IpRoute::CardDisplayClaim` class.

use axum::{Json, extract::State, http::StatusCode};

use super::{dto::CardDisplayInfo, manage::info_of};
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

/// `POST /api/card-displays/pairing/preview` — what device is asking, before the user
/// approves.
pub async fn preview_pairing(
    State(state): State<AppState>,
    SessionUser(_user): SessionUser,
    JsonBody(body): JsonBody<PairingPreviewRequest>,
) -> Result<Json<PairingPreview>, AppError> {
    Ok(Json(
        preview_for(&state, DeviceKind::CardDisplay, &body.code).await?,
    ))
}

/// `POST /api/card-displays/pairing/approve` — pair the device to the caller's account. `201`
/// with the display; `422` for a bad name or at the twelve-display cap.
pub async fn approve_pairing(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    JsonBody(body): JsonBody<ApprovePairingRequest>,
) -> Result<(StatusCode, Json<CardDisplayInfo>), AppError> {
    let device = approve_for(&state, DeviceKind::CardDisplay, &user, body).await?;
    Ok((StatusCode::CREATED, Json(info_of(&state, device).await?)))
}
