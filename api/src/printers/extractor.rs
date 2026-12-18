//! [`PrinterDevice`]: the device routes' one credential.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::{auth::bearer::bearer_token, entities::printer, error::AppError, state::AppState};

/// A request from a paired printer: `Authorization: Bearer tcgp_…` resolved to its printer
/// row. Every other credential — a session JWT, a `tcgl_` API key, a `tcgo_` OAuth token —
/// and a missing, unknown or unpaired token is the same `401` (the firmware wipes its token
/// and pairs again on it). The token is the printer's whole authority: it reaches nothing
/// but this printer's own jobs.
pub struct PrinterDevice(pub printer::Model);

/// The one rejection of a device route.
pub fn unauthorized() -> AppError {
    AppError::Unauthorized("invalid or revoked printer token".to_string())
}

impl FromRequestParts<AppState> for PrinterDevice {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = bearer_token(&parts.headers).ok_or_else(unauthorized)?;
        crate::printers::devices::resolve_token(&state.db, token)
            .await?
            .map(PrinterDevice)
            .ok_or_else(unauthorized)
    }
}
