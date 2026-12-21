//! [`LifeCounterDevice`]: the life-counter game routes' one credential.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::{
    devices::{DeviceKind, extractor},
    entities::paired_device,
    error::AppError,
    state::AppState,
};

/// A request from a paired life counter: `Authorization: Bearer tcgd_…` resolved to its
/// device row (kind `life_counter`). Every other credential — a session JWT, a `tcgl_` API
/// key, a `tcgo_` OAuth token, a printer's `tcgp_` token — and a missing, unknown or
/// unpaired token is the same `401` (the firmware wipes its token and pairs again on it).
/// The token is the device's whole authority: its owner's life-counter games, nothing else.
pub struct LifeCounterDevice(pub paired_device::Model);

/// The one rejection of a life-counter game route.
pub fn unauthorized() -> AppError {
    extractor::unauthorized(DeviceKind::LifeCounter)
}

impl FromRequestParts<AppState> for LifeCounterDevice {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        extractor::authenticate(parts, state, DeviceKind::LifeCounter)
            .await
            .map(LifeCounterDevice)
    }
}
