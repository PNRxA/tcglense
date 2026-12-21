//! [`PrinterDevice`]: the device routes' one credential.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::{
    devices::{DeviceKind, extractor},
    entities::paired_device,
    error::AppError,
    state::AppState,
};

/// A request from a paired printer: `Authorization: Bearer tcgp_…` resolved to its device
/// row (kind `printer`). Every other credential — a session JWT, a `tcgl_` API key, a
/// `tcgo_` OAuth token, a life counter's `tcgd_` token — and a missing, unknown or unpaired
/// token is the same `401` (the firmware wipes its token and pairs again on it). The token
/// is the printer's whole authority: it reaches nothing but this printer's own jobs.
pub struct PrinterDevice(pub paired_device::Model);

/// The one rejection of a printer device route.
pub fn unauthorized() -> AppError {
    extractor::unauthorized(DeviceKind::Printer)
}

impl FromRequestParts<AppState> for PrinterDevice {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        extractor::authenticate(parts, state, DeviceKind::Printer)
            .await
            .map(PrinterDevice)
    }
}
