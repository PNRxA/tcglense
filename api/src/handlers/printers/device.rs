//! The device protocol (`/api/printers/device/…`) — the firmware's whole contract, written
//! up in `docs/api-contracts.md#thermal-printer-device-protocol`.

use std::time::Duration;

use axum::{Json, extract::State, http::StatusCode, response::Response};

use super::dto::{
    DeviceAckRequest, DeviceJob, DevicePairRequest, DevicePairResponse, DeviceTokenRequest,
    DeviceTokenResponse, NextJobQuery, NextJobResponse,
};
use crate::{
    devices::{
        DeviceKind,
        long_poll::{Look, long_poll},
        store,
    },
    error::AppError,
    extract::{JsonBody, Path, Query},
    handlers::devices::{
        pairing::{TokenPoll, pair_for, token_for},
        raster::{RasterQuery, raster_response},
    },
    printers::{
        self,
        extractor::PrinterDevice,
        jobs::{self, ClaimedJob},
    },
    state::AppState,
};

/// Max characters of an ack's `detail`.
const MAX_ACK_DETAIL_CHARS: usize = 200;

/// `POST /api/printers/device/pair` — open a pairing. Unauthenticated (per-IP limited,
/// `IpRoute::PrinterPair`).
pub async fn pair(
    State(state): State<AppState>,
    JsonBody(body): JsonBody<DevicePairRequest>,
) -> Result<Json<DevicePairResponse>, AppError> {
    Ok(Json(pair_for(&state, DeviceKind::Printer, body).await?))
}

/// `POST /api/printers/device/token` — `pending` until approved, then the token exactly
/// once; `401` for an unknown, expired or already exchanged secret.
pub async fn token(
    State(state): State<AppState>,
    JsonBody(body): JsonBody<DeviceTokenRequest>,
) -> Result<Json<DeviceTokenResponse>, AppError> {
    match token_for(&state, DeviceKind::Printer, body).await? {
        TokenPoll::Pending => Ok(Json(DeviceTokenResponse::Pending)),
        TokenPoll::Approved { token, device } => Ok(Json(DeviceTokenResponse::Approved {
            token,
            printer_id: device.id,
            name: device.name,
        })),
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
    store::stamp_seen(&state.db, DeviceKind::Printer, printer.id).await?;
    let wait = Duration::from_secs(query.wait.unwrap_or(0).min(printers::MAX_WAIT_SECS));
    let job = long_poll(
        &state,
        DeviceKind::Printer,
        printer.id,
        None,
        wait,
        || async {
            Ok(match jobs::claim_next(&state.db, printer.id).await? {
                Some(job) => Look::Ready(Some(device_job(job))),
                None => Look::Unchanged(None),
            })
        },
    )
    .await?;
    if job.is_some() {
        store::stamp_seen(&state.db, DeviceKind::Printer, printer.id).await?;
    }
    Ok(Json(NextJobResponse { job }))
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
    store::stamp_seen(&state.db, DeviceKind::Printer, printer.id).await?;
    Ok(raster_response(&bytes, &query))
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
        store::stamp_seen(&state.db, DeviceKind::Printer, printer.id).await?;
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::NotFound("job not found".to_string()))
    }
}
