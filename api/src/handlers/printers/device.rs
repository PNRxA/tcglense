//! The device protocol (`/api/printers/device/…`) — the firmware's whole contract, written
//! up in `docs/api-contracts.md#thermal-printer-device-protocol`.

use std::time::Duration;

use axum::{
    Json,
    body::Body,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

use super::dto::{
    DeviceAckRequest, DeviceJob, DevicePairRequest, DevicePairResponse, DeviceTokenRequest,
    DeviceTokenResponse, NextJobQuery, NextJobResponse, RasterQuery,
};
use crate::{
    error::AppError,
    extract::{JsonBody, Path, Query},
    printers::{
        self, PAIRING_POLL_INTERVAL_SECS, PAIRING_TTL, codes, devices,
        extractor::{PrinterDevice, unauthorized},
        jobs::{self, ClaimedJob},
        pairing::{self, Exchange},
        raster,
    },
    state::AppState,
};

/// Max characters of the device-reported `model` / `firmware`.
const MAX_DEVICE_FIELD_CHARS: usize = 40;

/// Max characters of an ack's `detail`.
const MAX_ACK_DETAIL_CHARS: usize = 200;

/// How often a long poll re-checks the queue even without a wake-up — what makes a job
/// queued through another instance (or a missed wake) reach the device.
const RECHECK_EVERY: Duration = Duration::from_secs(5);

/// `POST /api/printers/device/pair` — open a pairing. Unauthenticated (per-IP limited,
/// `IpRoute::PrinterPair`).
pub async fn pair(
    State(state): State<AppState>,
    JsonBody(body): JsonBody<DevicePairRequest>,
) -> Result<Json<DevicePairResponse>, AppError> {
    let model = printers::clean_optional(body.model.as_deref(), "model", MAX_DEVICE_FIELD_CHARS)?;
    let firmware =
        printers::clean_optional(body.firmware.as_deref(), "firmware", MAX_DEVICE_FIELD_CHARS)?;
    let opened = pairing::open(&state.db, model, firmware).await?;
    let user_code = codes::display(&opened.user_code);
    Ok(Json(DevicePairResponse {
        device_secret: opened.device_secret,
        verification_url: format!(
            "{}/printers/pair?code={user_code}",
            state.config.public_site_url
        ),
        user_code,
        expires_in: PAIRING_TTL.num_seconds(),
        interval: PAIRING_POLL_INTERVAL_SECS,
    }))
}

/// `POST /api/printers/device/token` — `pending` until approved, then the token exactly
/// once; `401` for an unknown, expired or already exchanged secret.
pub async fn token(
    State(state): State<AppState>,
    JsonBody(body): JsonBody<DeviceTokenRequest>,
) -> Result<Json<DeviceTokenResponse>, AppError> {
    let invalid = || AppError::Unauthorized("invalid or expired pairing".to_string());
    if body.device_secret.is_empty() || body.device_secret.len() > 128 {
        return Err(invalid());
    }
    match pairing::exchange(&state.db, &body.device_secret).await? {
        Exchange::Pending => Ok(Json(DeviceTokenResponse::Pending)),
        Exchange::Approved { token, printer } => Ok(Json(DeviceTokenResponse::Approved {
            token,
            printer_id: printer.id,
            name: printer.name,
        })),
        Exchange::Invalid => Err(invalid()),
    }
}

/// `GET /api/printers/device/jobs/next?wait=<0..25>` — claim the oldest live queued job,
/// waiting up to `wait` seconds (clamped to 25) for one to arrive. No database connection
/// is held while waiting.
pub async fn next_job(
    State(state): State<AppState>,
    PrinterDevice(printer): PrinterDevice,
    Query(query): Query<NextJobQuery>,
) -> Result<Json<NextJobResponse>, AppError> {
    devices::stamp_seen(&state.db, printer.id).await?;
    let wait = Duration::from_secs(query.wait.unwrap_or(0).min(printers::MAX_WAIT_SECS));
    let deadline = tokio::time::Instant::now() + wait;
    let signal = state.printer_signals.handle(printer.id);
    loop {
        // Arm the wake-up before looking, so an enqueue between the look and the wait
        // is never missed.
        let woken = signal.notified();
        tokio::pin!(woken);
        woken.as_mut().enable();

        if let Some(job) = jobs::claim_next(&state.db, printer.id).await? {
            return Ok(Json(NextJobResponse {
                job: Some(device_job(job)),
            }));
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Ok(Json(NextJobResponse { job: None }));
        }
        let nap = (deadline - now).min(RECHECK_EVERY);
        tokio::select! {
            () = &mut woken => {}
            () = tokio::time::sleep(nap) => {}
        }
        // Unpaired (or swept by a password reset) while waiting: the token is dead.
        if !devices::exists(&state.db, printer.id).await? {
            return Err(unauthorized());
        }
    }
}

fn device_job(job: ClaimedJob) -> DeviceJob {
    DeviceJob {
        id: job.id,
        width: job.width,
        height: job.height,
        size: job.size,
        copies: job.copies,
    }
}

/// `GET /api/printers/device/jobs/{job_id}/raster?offset=&limit=` — the raw bytes of this
/// printer's claimed job: whole with no parameters, else a chunk of at most 16 KiB. An
/// `offset` at or past the end is `416` (with `Content-Range: bytes */<size>`).
pub async fn job_raster(
    State(state): State<AppState>,
    PrinterDevice(printer): PrinterDevice,
    Path(job_id): Path<i32>,
    Query(query): Query<RasterQuery>,
) -> Result<Response, AppError> {
    let bytes = jobs::sent_raster(&state.db, printer.id, job_id)
        .await?
        .ok_or_else(|| AppError::NotFound("job not found".to_string()))?;
    let Some((start, end)) = raster::chunk_range(bytes.len(), query.offset, query.limit) else {
        let mut response = (
            StatusCode::RANGE_NOT_SATISFIABLE,
            Json(serde_json::json!({ "error": "offset is past the end of the raster" })),
        )
            .into_response();
        if let Ok(value) = HeaderValue::from_str(&format!("bytes */{}", bytes.len())) {
            response.headers_mut().insert(header::CONTENT_RANGE, value);
        }
        return Ok(response);
    };
    let chunk = bytes[start..end].to_vec();
    let length = chunk.len();
    let mut response = Response::new(Body::from(chunk));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    Ok(response)
}

/// `POST /api/printers/device/jobs/{job_id}/ack` — the device's `printed` / `failed`
/// report on a job it claimed. `204`; a repeat of the same report is `204` too.
pub async fn ack_job(
    State(state): State<AppState>,
    PrinterDevice(printer): PrinterDevice,
    Path(job_id): Path<i32>,
    JsonBody(body): JsonBody<DeviceAckRequest>,
) -> Result<StatusCode, AppError> {
    let detail = printers::clean_optional(body.detail.as_deref(), "detail", MAX_ACK_DETAIL_CHARS)?;
    if jobs::ack(&state.db, printer.id, job_id, body.status, detail).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::NotFound("job not found".to_string()))
    }
}
