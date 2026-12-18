//! The signed-in user's side of pairing: preview a code, then approve it. `SessionUser`
//! both (an API key or OAuth token can never pair a device), one lookup core
//! (`printers::pairing::find_live`), one generic `404` for an unknown, expired, already
//! used or malformed code. Code guessing is bounded by the 40-bit code, its 10-minute
//! life, and two limiters: the per-user General bucket and the per-IP
//! `IpRoute::PrinterClaim` class.

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;

use super::dto::{ApprovePairingRequest, PairingPreview, PairingPreviewRequest, PrinterInfo};
use crate::{
    auth::extractor::SessionUser,
    error::AppError,
    extract::JsonBody,
    printers::{
        self, MAX_PRINTERS_PER_USER,
        pairing::{self, Approval},
    },
    state::AppState,
};

/// Max characters of a printer's name.
pub const MAX_PRINTER_NAME_CHARS: usize = 40;

/// `POST /api/printers/pairing/preview` — what device is asking, before the user approves.
pub async fn preview_pairing(
    State(state): State<AppState>,
    SessionUser(_user): SessionUser,
    JsonBody(body): JsonBody<PairingPreviewRequest>,
) -> Result<Json<PairingPreview>, AppError> {
    let found = pairing::find_live(&state.db, &body.code)
        .await?
        .ok_or_else(pairing::not_found)?;
    Ok(Json(PairingPreview {
        model: found.model,
        firmware: found.firmware,
        created_at: found.created_at,
        expires_at: found.expires_at,
    }))
}

/// `POST /api/printers/pairing/approve` — pair the device to the caller's account. `201`
/// with the printer; `422` for a bad name or when the account already has five printers.
pub async fn approve_pairing(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    JsonBody(body): JsonBody<ApprovePairingRequest>,
) -> Result<(StatusCode, Json<PrinterInfo>), AppError> {
    // Validate the name first, so a typo never spends the code.
    let name = printers::clean_required(&body.name, "name", MAX_PRINTER_NAME_CHARS)?;
    match pairing::approve(&state.db, user.id, user.session_version, &body.code, &name).await? {
        Approval::Approved(printer) => Ok((
            StatusCode::CREATED,
            Json(PrinterInfo::from_model(printer, Utc::now())),
        )),
        Approval::NotFound => Err(pairing::not_found()),
        Approval::AtCap => Err(AppError::Validation(format!(
            "you already have the maximum of {MAX_PRINTERS_PER_USER} printers; unpair one first"
        ))),
    }
}
