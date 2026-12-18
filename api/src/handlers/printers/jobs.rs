//! The user's print queue: list a printer's recent jobs, queue a raster, cancel a queued
//! one. `SessionUser`; a foreign or unknown printer or job is `404`.
//!
//! The SPA composes the 384-dot raster itself (a canvas, dithered, packed 1 bit a pixel)
//! and uploads it; the server only validates its geometry and stores the bytes — it never
//! renders or decodes an image.

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;

use super::{
    dto::{EnqueuePrintJobRequest, PrintJobInfo, PrintJobList},
    manage::printer_not_found,
};
use crate::{
    auth::extractor::SessionUser,
    error::AppError,
    extract::{JsonBody, Path},
    printers::{
        self, MAX_QUEUED_JOBS_PER_PRINTER, devices,
        jobs::{self, Cancel, Enqueue, NewJob},
        raster,
    },
    state::AppState,
};

/// The job list's length.
const MAX_LISTED_JOBS: u64 = 50;
const MAX_TITLE_CHARS: usize = 100;
const MAX_CARD_ID_CHARS: usize = 64;
const MAX_COPIES: i32 = 10;

/// `GET /api/printers/{id}/jobs` — the printer's most recent jobs, newest first.
pub async fn list_print_jobs(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
) -> Result<Json<PrintJobList>, AppError> {
    devices::find_for_user(&state.db, id, user.id)
        .await?
        .ok_or_else(printer_not_found)?;
    let now = Utc::now();
    let jobs = jobs::list(&state.db, id, MAX_LISTED_JOBS)
        .await?
        .into_iter()
        .map(|row| PrintJobInfo::from_row(row, now))
        .collect();
    Ok(Json(PrintJobList { jobs }))
}

/// `POST /api/printers/{id}/jobs` — queue a raster. `201` with the job; `422` for a bad
/// title, copies, geometry, size or encoding, or a full queue.
pub async fn enqueue_print_job(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
    JsonBody(body): JsonBody<EnqueuePrintJobRequest>,
) -> Result<(StatusCode, Json<PrintJobInfo>), AppError> {
    // Ownership first: a foreign printer is a 404 whatever the body says.
    devices::find_for_user(&state.db, id, user.id)
        .await?
        .ok_or_else(printer_not_found)?;
    let title = printers::clean_required(&body.title, "title", MAX_TITLE_CHARS)?;
    let card_id = printers::clean_optional(body.card_id.as_deref(), "card_id", MAX_CARD_ID_CHARS)?;
    let copies = body.copies.unwrap_or(1);
    if !(1..=MAX_COPIES).contains(&copies) {
        return Err(AppError::Validation(format!(
            "copies must be between 1 and {MAX_COPIES}"
        )));
    }
    let bytes = raster::decode(body.width, body.height, &body.raster)?;
    let job = NewJob {
        title,
        card_id,
        copies,
        height: body.height,
        raster: bytes,
    };
    match jobs::enqueue(&state.db, id, user.id, job).await? {
        Enqueue::Queued(row) => {
            state.printer_signals.wake(id);
            Ok((
                StatusCode::CREATED,
                Json(PrintJobInfo::from_row(row, Utc::now())),
            ))
        }
        Enqueue::NotFound => Err(printer_not_found()),
        Enqueue::QueueFull => Err(AppError::Validation(format!(
            "this printer already has {MAX_QUEUED_JOBS_PER_PRINTER} jobs waiting; wait for \
             them to print or cancel some"
        ))),
    }
}

/// `DELETE /api/printers/{id}/jobs/{job_id}` — cancel a job still waiting. `204`; `409`
/// once it was claimed, finished or expired.
pub async fn cancel_print_job(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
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
