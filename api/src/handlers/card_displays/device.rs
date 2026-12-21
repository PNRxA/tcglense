//! The card-display device protocol (`/api/card-displays/device/…`) — the firmware's whole
//! contract, written up in `docs/api-contracts.md#card-display-device-protocol`.
//!
//! Pairing is the shared device flow (kind `card_display`). The three frame routes take a
//! [`CardDisplayDevice`] and reach only that display's own current card: a state poll reports
//! the panel and learns the current version, the raster of **that** version is fetched, and an
//! ack says how drawing it went.

use std::time::Duration;

use axum::{Json, extract::State, http::StatusCode, response::Response};

use super::dto::{CardDisplayTokenResponse, Frame, FrameAckRequest, StateQuery, StateResponse};
use crate::{
    card_displays::{
        MAX_ACK_DETAIL_CHARS, MAX_WAIT_SECS, NEXT_CHECK_SECS,
        extractor::CardDisplayDevice,
        panel::Panel,
        raster::raster_for,
        states::{self, DisplayState},
    },
    devices::{
        DeviceKind, clean_optional,
        extractor::unauthorized,
        long_poll::{Look, long_poll},
        store,
    },
    error::AppError,
    extract::{JsonBody, Path, Query},
    handlers::{
        devices::{
            dto::{DevicePairRequest, DevicePairResponse, DeviceTokenRequest},
            pairing::{TokenPoll, pair_for, token_for},
            raster::{RasterQuery, raster_response},
        },
        shared::load_card,
    },
    state::AppState,
};

const KIND: DeviceKind = DeviceKind::CardDisplay;

/// `POST /api/card-displays/device/pair` — open a pairing. Unauthenticated (per-IP limited,
/// `IpRoute::CardDisplayPair`).
pub async fn pair(
    State(state): State<AppState>,
    JsonBody(body): JsonBody<DevicePairRequest>,
) -> Result<Json<DevicePairResponse>, AppError> {
    Ok(Json(pair_for(&state, KIND, body).await?))
}

/// `POST /api/card-displays/device/token` — `pending` until approved, then the `tcge_` token
/// exactly once; `401` for an unknown, expired, already exchanged or other-kind secret.
pub async fn token(
    State(state): State<AppState>,
    JsonBody(body): JsonBody<DeviceTokenRequest>,
) -> Result<Json<CardDisplayTokenResponse>, AppError> {
    match token_for(&state, KIND, body).await? {
        TokenPoll::Pending => Ok(Json(CardDisplayTokenResponse::Pending)),
        TokenPoll::Approved { token, device } => Ok(Json(CardDisplayTokenResponse::Approved {
            token,
            device_id: device.id,
            name: device.name,
        })),
    }
}

/// The panel a state poll describes: `422` for a missing, malformed or out-of-range value.
fn panel_of(query: &StateQuery) -> Result<Panel, AppError> {
    let number = |field: &str, raw: Option<&String>| -> Result<i64, AppError> {
        raw.and_then(|raw| raw.trim().parse().ok())
            .ok_or_else(|| AppError::Validation(format!("{field} must be a whole number")))
    };
    Panel::new(
        number("width", query.width.as_ref())?,
        number("height", query.height.as_ref())?,
        number("bits", query.bits.as_ref())?,
        match &query.rotation {
            Some(rotation) => number("rotation", Some(rotation))?,
            None => 0,
        },
    )
}

/// The battery a state poll reports; anything but a whole 0–100 is ignored.
fn battery_of(query: &StateQuery) -> Option<i32> {
    let percent = query.battery.as_ref()?.trim().parse().ok()?;
    (0..=100).contains(&percent).then_some(percent)
}

fn state_response(device_id: i32, state: &DisplayState) -> StateResponse {
    let frame = state.intent.as_ref().and(state.panel).map(|panel| Frame {
        width: panel.width,
        height: panel.height,
        bits: panel.bits,
        size: panel.size(),
    });
    StateResponse {
        version: state.version(device_id),
        frame,
        next_check_seconds: NEXT_CHECK_SECS,
    }
}

/// `GET /api/card-displays/device/state?width=&height=&bits=&rotation=&have=&wait=&battery=` —
/// what to show, at once unless `have` is already it; then wait (≤ 25 s) for a change, holding
/// no database connection. Stores the panel and battery and stamps `last_seen_at`. An unpair
/// or a password reset during the wait is the `401`.
pub async fn state(
    State(state): State<AppState>,
    CardDisplayDevice(device): CardDisplayDevice,
    Query(query): Query<StateQuery>,
) -> Result<Json<StateResponse>, AppError> {
    let panel = panel_of(&query)?;
    store::stamp_seen(&state.db, KIND, device.id).await?;
    if let Err(err) = states::record_report(&state.db, device.id, panel, battery_of(&query)).await {
        // Unpaired since the token resolved: the row can't be written, and the token is dead.
        if !store::exists(&state.db, KIND, device.id).await? {
            return Err(unauthorized(KIND));
        }
        return Err(err);
    }
    let wait = Duration::from_secs(query.wait.unwrap_or(0).min(MAX_WAIT_SECS));
    let have = query.have.as_deref();
    let answer = long_poll(&state, KIND, device.id, None, wait, || async {
        let current = state_response(device.id, &states::load(&state.db, device.id).await?);
        Ok(if have == Some(current.version.as_str()) {
            Look::Unchanged(current)
        } else {
            Look::Ready(current)
        })
    })
    .await?;
    Ok(Json(answer))
}

/// `GET /api/card-displays/device/frames/{version}/raster?offset=&limit=` — the raw bytes of
/// the display's **current** frame: whole with no parameters, else a chunk of at most 16 KiB
/// (`416` at or past the end). `404` for any other version, `503` when the card's image can't
/// be had just now (the display keeps what it shows and tries again on its next wake).
pub async fn frame_raster(
    State(state): State<AppState>,
    CardDisplayDevice(device): CardDisplayDevice,
    Path(version): Path<String>,
    Query(query): Query<RasterQuery>,
) -> Result<Response, AppError> {
    let display = states::load(&state.db, device.id).await?;
    let is_current = display.version(device.id) == version;
    let (Some(intent), Some(panel), true) = (display.intent, display.panel, is_current) else {
        return Err(AppError::NotFound("frame not found".to_string()));
    };
    let raster = match load_card(&state, &intent.game, &intent.card_id).await {
        Ok(card) => raster_for(&state, &card, intent.face, panel).await,
        Err(err) => Err(err),
    };
    let raster = raster.map_err(|err| match err {
        // The catalog lost the card (or its image) after it was sent. A `404` would tell the
        // device to poll again for the very same version; this is "not now" instead.
        AppError::NotFound(_) | AppError::Validation(_) | AppError::CodedValidation { .. } => {
            AppError::ServiceUnavailable("this card can't be shown just now".to_string())
        }
        other => other,
    })?;
    Ok(raster_response(&raster, &query))
}

/// `POST /api/card-displays/device/frames/{version}/ack` — the device's `shown` / `failed`
/// report. Always `204`; recorded only when `version` is still the current one.
pub async fn ack_frame(
    State(state): State<AppState>,
    CardDisplayDevice(device): CardDisplayDevice,
    Path(version): Path<String>,
    JsonBody(body): JsonBody<FrameAckRequest>,
) -> Result<StatusCode, AppError> {
    let detail = clean_optional(body.detail.as_deref(), "detail", MAX_ACK_DETAIL_CHARS)?;
    states::record_shown(&state.db, device.id, &version, body.status, detail).await?;
    Ok(StatusCode::NO_CONTENT)
}
