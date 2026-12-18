//! The user's printers: list, rename, unpair. `SessionUser`; a foreign or unknown id is
//! `404`.

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;

use super::{
    dto::{PrinterInfo, PrinterList, RenamePrinterRequest},
    pairing::MAX_PRINTER_NAME_CHARS,
};
use crate::{
    auth::extractor::SessionUser,
    error::AppError,
    extract::{JsonBody, Path},
    printers::{self, devices},
    state::AppState,
};

pub fn printer_not_found() -> AppError {
    AppError::NotFound("printer not found".to_string())
}

/// `GET /api/printers` — the caller's printers, oldest first.
pub async fn list_printers(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
) -> Result<Json<PrinterList>, AppError> {
    let now = Utc::now();
    let printers = devices::list_for_user(&state.db, user.id)
        .await?
        .into_iter()
        .map(|printer| PrinterInfo::from_model(printer, now))
        .collect();
    Ok(Json(PrinterList { printers }))
}

/// `PATCH /api/printers/{id}` — rename.
pub async fn rename_printer(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
    JsonBody(body): JsonBody<RenamePrinterRequest>,
) -> Result<Json<PrinterInfo>, AppError> {
    let name = printers::clean_required(&body.name, "name", MAX_PRINTER_NAME_CHARS)?;
    let printer = devices::rename(&state.db, id, user.id, &name)
        .await?
        .ok_or_else(printer_not_found)?;
    Ok(Json(PrinterInfo::from_model(printer, Utc::now())))
}

/// `DELETE /api/printers/{id}` — unpair: the token is dead at once, the jobs are dropped,
/// and a poll waiting on this instance ends.
pub async fn unpair_printer(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    if !devices::unpair(&state.db, id, user.id).await? {
        return Err(printer_not_found());
    }
    state.printer_signals.wake(id);
    Ok(StatusCode::NO_CONTENT)
}
