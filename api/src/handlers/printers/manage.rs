//! The user's printers: list (`AuthUser` — an API key or OAuth app may see them, to print),
//! rename and unpair (`SessionUser` — a delegated credential never manages a device). A
//! foreign or unknown id is `404`.

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;

use super::{
    dto::{PrinterInfo, PrinterList, RenamePrinterRequest},
    pairing::MAX_PRINTER_NAME_CHARS,
};
use crate::{
    auth::extractor::{AuthUser, SessionUser},
    error::AppError,
    extract::{JsonBody, Path},
    printers::{self, devices, print::printer_not_found},
    state::AppState,
};

/// List printers
///
/// The caller's paired printers, oldest first: name, model and firmware as the device
/// reported them, when it last polled, and whether it is online (polled in the last 60 s).
/// Never a device token. Printers are paired in the app (a session-only flow).
#[utoipa::path(
    get,
    path = "/api/printers",
    tag = "Printers",
    security(("api_key" = [])),
    responses(
        (status = 200, description = "The caller's printers.", body = PrinterList),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Printers are not enabled on this instance."),
    ),
)]
pub async fn list_printers(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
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
