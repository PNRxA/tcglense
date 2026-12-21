//! Resolving a device route's one credential, for one [`DeviceKind`]. Each kind wraps
//! [`authenticate`] in its own `FromRequestParts` extractor
//! (`printers::extractor::PrinterDevice`, `life_devices::extractor::LifeCounterDevice`,
//! `card_displays::extractor::CardDisplayDevice`).

use axum::http::request::Parts;

use super::{DeviceKind, store};
use crate::{
    auth::bearer::bearer_token, entities::paired_device, error::AppError, state::AppState,
};

/// The device of `kind` the request's `Authorization: Bearer …` names. Every other
/// credential — a session JWT, a `tcgl_` API key, a `tcgo_` OAuth token, another kind's
/// device token — and a missing, unknown or unpaired token is the same `401` (the firmware
/// wipes its token and pairs again on it).
pub async fn authenticate(
    parts: &Parts,
    state: &AppState,
    kind: DeviceKind,
) -> Result<paired_device::Model, AppError> {
    let token = bearer_token(&parts.headers).ok_or_else(|| unauthorized(kind))?;
    store::resolve_token(&state.db, kind, token)
        .await?
        .ok_or_else(|| unauthorized(kind))
}

/// The one rejection of a kind's device routes.
pub fn unauthorized(kind: DeviceKind) -> AppError {
    AppError::Unauthorized(match kind {
        DeviceKind::Printer => "invalid or revoked printer token".to_string(),
        DeviceKind::LifeCounter | DeviceKind::CardDisplay => {
            "invalid or revoked device token".to_string()
        }
    })
}
