//! The user's print queue: list a printer's recent jobs, queue a raw raster, cancel a queued
//! one. Listing is `AuthUser`, queueing and cancelling `WritableUser` (an API key or OAuth app
//! may print; a read-only one is the usual `403 read_only_credential`). A foreign or unknown
//! printer or job is `404`.
//!
//! The raw-raster route is for API clients printing their own artwork or labels: the server
//! validates the geometry and stores the bytes, never interpreting them. Card prints (and the
//! test print) are rendered server-side instead — [`super::print`].

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;

use super::dto::{EnqueuePrintJobRequest, PrintJobInfo, PrintJobList};
use crate::{
    auth::extractor::{AuthUser, WritableUser},
    error::AppError,
    extract::{JsonBody, Path},
    printers::{
        self,
        jobs::{self, Cancel, NewJob},
        print::{self as core, MAX_CARD_ID_CHARS},
        raster,
    },
    state::AppState,
};

/// The job list's length.
const MAX_LISTED_JOBS: u64 = 50;
const MAX_TITLE_CHARS: usize = 100;

/// List a printer's jobs
///
/// The printer's most recent jobs (≤ 50), newest first — never their rasters. A queued job
/// past its 10-minute TTL reads `expired`.
#[utoipa::path(
    get,
    path = "/api/printers/{id}/jobs",
    tag = "Printers",
    security(("api_key" = [])),
    params(("id" = i32, Path, description = "Printer id (from `GET /api/printers`)")),
    responses(
        (status = 200, description = "The printer's recent jobs.", body = PrintJobList),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Printers are not enabled on this instance, or the printer is not the caller's."),
    ),
)]
pub async fn list_print_jobs(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<i32>,
) -> Result<Json<PrintJobList>, AppError> {
    core::require_printer(&state, id, user.id).await?;
    let now = Utc::now();
    let jobs = jobs::list(&state.db, id, MAX_LISTED_JOBS)
        .await?
        .into_iter()
        .map(|row| PrintJobInfo::from_row(row, now))
        .collect();
    Ok(Json(PrintJobList { jobs }))
}

/// Queue a raw raster
///
/// Print your own 1-bit artwork or label: exactly 384 dots wide, 1–1600 rows, packed 48 bytes
/// a row (most significant bit = leftmost dot, 1 = black), standard base64. To print a catalog
/// card, use `POST /api/printers/{id}/print` instead — the server renders it.
#[utoipa::path(
    post,
    path = "/api/printers/{id}/jobs",
    tag = "Printers",
    security(("api_key" = [])),
    params(("id" = i32, Path, description = "Printer id (from `GET /api/printers`)")),
    request_body = EnqueuePrintJobRequest,
    responses(
        (status = 201, description = "The queued job.", body = PrintJobInfo),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only (`code: read_only_credential`)."),
        (status = 404, description = "Printers are not enabled on this instance, or the printer is not the caller's."),
        (status = 422, description = "A bad title, card id, copies, geometry, size or encoding, or 20 jobs already waiting."),
    ),
)]
pub async fn enqueue_print_job(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path(id): Path<i32>,
    JsonBody(body): JsonBody<EnqueuePrintJobRequest>,
) -> Result<(StatusCode, Json<PrintJobInfo>), AppError> {
    // Ownership first: a foreign printer is a 404 whatever the body says.
    core::require_printer(&state, id, user.id).await?;
    let title = printers::clean_required(&body.title, "title", MAX_TITLE_CHARS)?;
    let card_id = printers::clean_optional(body.card_id.as_deref(), "card_id", MAX_CARD_ID_CHARS)?;
    let copies = core::check_copies(body.copies)?;
    let bytes = raster::decode(body.width, body.height, &body.raster)?;
    let job = NewJob {
        title,
        card_id,
        copies,
        height: body.height,
        raster: bytes,
    };
    let row = core::queue(&state, id, user.id, job).await?;
    Ok((
        StatusCode::CREATED,
        Json(PrintJobInfo::from_row(row, Utc::now())),
    ))
}

/// Cancel a queued job
///
/// Cancel a job still waiting in the queue. A job the printer already claimed, or one that
/// finished, was canceled or expired, is a `409`.
#[utoipa::path(
    delete,
    path = "/api/printers/{id}/jobs/{job_id}",
    tag = "Printers",
    security(("api_key" = [])),
    params(
        ("id" = i32, Path, description = "Printer id"),
        ("job_id" = i32, Path, description = "Job id"),
    ),
    responses(
        (status = 204, description = "Canceled."),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only (`code: read_only_credential`)."),
        (status = 404, description = "Printers are not enabled, or the printer or job is not the caller's."),
        (status = 409, description = "The job is no longer waiting in the queue."),
    ),
)]
pub async fn cancel_print_job(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((id, job_id)): Path<(i32, i32)>,
) -> Result<StatusCode, AppError> {
    match jobs::cancel(&state.db, id, user.id, job_id).await? {
        Cancel::Canceled => Ok(StatusCode::NO_CONTENT),
        Cancel::NotFound => Err(AppError::NotFound("job not found".to_string())),
        Cancel::NotQueued => Err(AppError::Conflict(
            "this job is no longer waiting in the queue".to_string(),
        )),
    }
}
