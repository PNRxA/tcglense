//! The signed-in user's side of pairing a printer: preview a code, then approve it.
//! `SessionUser` both (an API key or OAuth token can never pair a device); the shared
//! device pairing cores (`handlers::devices::pairing`, kind `printer`) — one generic `404`
//! for an unknown, expired, already used, malformed or other-kind code. Code guessing is
//! bounded by the 40-bit code, its 10-minute life, and two limiters: the per-user General
//! bucket and the per-IP `IpRoute::PrinterClaim` class.

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;

use super::dto::{ApprovePairingRequest, PairingPreview, PairingPreviewRequest, PrinterInfo};
use crate::{
    auth::extractor::SessionUser,
    devices::DeviceKind,
    error::AppError,
    extract::JsonBody,
    handlers::devices::pairing::{approve_for, preview_for},
    state::AppState,
};

/// `POST /api/printers/pairing/preview` — what device is asking, before the user approves.
pub async fn preview_pairing(
    State(state): State<AppState>,
    SessionUser(_user): SessionUser,
    JsonBody(body): JsonBody<PairingPreviewRequest>,
) -> Result<Json<PairingPreview>, AppError> {
    Ok(Json(
        preview_for(&state, DeviceKind::Printer, &body.code).await?,
    ))
}

/// `POST /api/printers/pairing/approve` — pair the device to the caller's account. `201`
/// with the printer; `422` for a bad name or when the account already has five printers.
pub async fn approve_pairing(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    JsonBody(body): JsonBody<ApprovePairingRequest>,
) -> Result<(StatusCode, Json<PrinterInfo>), AppError> {
    let printer = approve_for(&state, DeviceKind::Printer, &user, body).await?;
    Ok((
        StatusCode::CREATED,
        Json(PrinterInfo::from_model(printer, Utc::now())),
    ))
}
