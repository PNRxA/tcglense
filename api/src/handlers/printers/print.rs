//! Server-rendered prints over [`crate::printers::print`]: print a catalog card, preview the
//! exact raster a print of it would send, and queue the calibration test print. The SPA's
//! print dialog uses these too — the browser composes nothing.
//!
//! Print and test print are `WritableUser` (per-user `Import` class for the card print:
//! rendering fetches art and burns CPU); the preview is `AuthUser` (`Analytics` class — a
//! read, and a memoised one).

use axum::{Json, extract::State, http::StatusCode};
use base64::Engine;
use chrono::Utc;

use super::dto::{
    PrintCardRequest, PrintCardResponse, PrintJobInfo, PrintPreview, PrintPreviewQuery,
    PrintRenderInfo,
};
use crate::{
    auth::extractor::{AuthUser, WritableUser},
    error::AppError,
    extract::{JsonBody, Path, Query},
    mcp::tools::DEFAULT_GAME,
    printers::{print as core, raster::WIDTH_DOTS},
    state::AppState,
};

fn game_of(game: Option<&str>) -> &str {
    game.map(str::trim)
        .filter(|g| !g.is_empty())
        .unwrap_or(DEFAULT_GAME)
}

/// Print a card
///
/// Render a catalog card for the 58 mm strip — name and cost, the art crop dithered, type
/// line, rules text, P/T or loyalty, set and collector number, every face of a multi-faced
/// card — and queue it on the printer. If the art cannot be fetched the card prints without
/// it (`render.missing_art`). A card too long for one strip even at the smaller text size is
/// a `422`, never truncated.
#[utoipa::path(
    post,
    path = "/api/printers/{id}/print",
    tag = "Printers",
    security(("api_key" = [])),
    params(("id" = i32, Path, description = "Printer id (from `GET /api/printers`)")),
    request_body = PrintCardRequest,
    responses(
        (status = 201, description = "The queued job and how the card rendered.", body = PrintCardResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only (`code: read_only_credential`)."),
        (status = 404, description = "Printers are not enabled on this instance, the printer is not the caller's, or an unknown game or card."),
        (status = 422, description = "Bad copies or card id, a card too long for one strip, or 20 jobs already waiting."),
        (status = 429, description = "Rate limited (the per-user import class, 10 a minute)."),
    ),
)]
pub async fn print_card(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path(id): Path<i32>,
    JsonBody(body): JsonBody<PrintCardRequest>,
) -> Result<(StatusCode, Json<PrintCardResponse>), AppError> {
    let printed = core::print_card_for(
        &state,
        user.id,
        id,
        game_of(body.game.as_deref()),
        &body.card_id,
        body.copies,
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(PrintCardResponse {
            job: PrintJobInfo::from_row(printed.job, Utc::now()),
            render: PrintRenderInfo::of(&printed.print),
        }),
    ))
}

/// Preview a card print
///
/// Exactly the raster `POST /api/printers/{id}/print` would queue for this card, to draw as a
/// preview: 384 dots wide, `height` rows, packed 48 bytes a row (most significant bit =
/// leftmost dot, 1 = black), standard base64. Needs no printer.
#[utoipa::path(
    get,
    path = "/api/printers/preview",
    tag = "Printers",
    security(("api_key" = [])),
    params(PrintPreviewQuery),
    responses(
        (status = 200, description = "The rendered print.", body = PrintPreview),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Printers are not enabled on this instance, or an unknown game or card."),
        (status = 422, description = "A malformed card id, or a card too long for one strip."),
        (status = 429, description = "Rate limited (the per-user analytics class, 30 a minute)."),
    ),
)]
pub async fn preview_print(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
    Query(query): Query<PrintPreviewQuery>,
) -> Result<Json<PrintPreview>, AppError> {
    let rendered =
        core::render_card_for(&state, game_of(query.game.as_deref()), &query.card_id).await?;
    let print = &rendered.print;
    Ok(Json(PrintPreview {
        title: rendered.title,
        width: WIDTH_DOTS,
        height: i32::try_from(print.height).unwrap_or(i32::MAX),
        raster: base64::engine::general_purpose::STANDARD.encode(&print.raster),
        render: PrintRenderInfo::of(print),
    }))
}

/// Queue a test print
///
/// The calibration strip — a millimetre ruler across all 384 dots, a dithered grey ramp, a
/// checkerboard and sample text at print size — rendered server-side and queued.
#[utoipa::path(
    post,
    path = "/api/printers/{id}/test-print",
    tag = "Printers",
    security(("api_key" = [])),
    params(("id" = i32, Path, description = "Printer id (from `GET /api/printers`)")),
    responses(
        (status = 201, description = "The queued job.", body = PrintJobInfo),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only (`code: read_only_credential`)."),
        (status = 404, description = "Printers are not enabled on this instance, or the printer is not the caller's."),
        (status = 422, description = "20 jobs already waiting."),
    ),
)]
pub async fn test_print(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path(id): Path<i32>,
) -> Result<(StatusCode, Json<PrintJobInfo>), AppError> {
    let job = core::test_print_for(&state, user.id, id).await?;
    Ok((
        StatusCode::CREATED,
        Json(PrintJobInfo::from_row(job, Utc::now())),
    ))
}
