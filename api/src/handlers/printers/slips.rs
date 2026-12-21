//! Text-only slips over [`crate::printers::print`]'s slip core: the catalog of tabletop
//! helpers (and the custom token's field bounds), a preview, and printing one. A slip needs no
//! catalog card; it goes through the same renderer and queue as a card print.
//!
//! The catalog and the preview are `AuthUser` (the preview stays in the per-user General
//! class — it fetches nothing and touches no DB, a few milliseconds of CPU under the render
//! limit, and the SPA re-previews while a custom token is typed); printing is `WritableUser`
//! in the `Import` class, like a card print (paper comes out).

use axum::{Json, extract::State, http::StatusCode};
use base64::Engine;
use chrono::Utc;

use super::dto::{
    CustomSlipLimits, HelperSlipInfo, PrintCardResponse, PrintJobInfo, PrintPreview,
    PrintRenderInfo, PrintSlipRequest, SlipCatalog, SlipRequest,
};
use crate::{
    auth::extractor::{AuthUser, WritableUser},
    error::AppError,
    extract::{JsonBody, Path},
    printers::{
        print as core,
        raster::WIDTH_DOTS,
        slips::{
            CUSTOM_NAME_MAX, CUSTOM_PT_MAX, CUSTOM_TEXT_MAX, CUSTOM_TYPE_LINE_MAX, HelperSlip,
        },
    },
    state::AppState,
};

fn limit(max: usize) -> u32 {
    u32::try_from(max).unwrap_or(u32::MAX)
}

/// List the printable slips
///
/// The built-in tabletop helper slips (The Monarch, The Initiative, Day/Night — both sides on
/// one strip — City's Blessing, The Ring Tempts You) with their ids, and the bounds of a
/// custom token slip's fields.
#[utoipa::path(
    get,
    path = "/api/printers/slips",
    tag = "Printers",
    security(("api_key" = [])),
    responses(
        (status = 200, description = "The helper slips and the custom token's limits.", body = SlipCatalog),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Printers are not enabled on this instance."),
    ),
)]
pub async fn list_slips(AuthUser(_user): AuthUser) -> Json<SlipCatalog> {
    Json(SlipCatalog {
        helpers: HelperSlip::ALL
            .into_iter()
            .map(|helper| HelperSlipInfo {
                id: helper.id().to_string(),
                name: helper.name().to_string(),
                summary: helper.summary().to_string(),
            })
            .collect(),
        custom: CustomSlipLimits {
            name_max: limit(CUSTOM_NAME_MAX),
            type_line_max: limit(CUSTOM_TYPE_LINE_MAX),
            text_max: limit(CUSTOM_TEXT_MAX),
            pt_max: limit(CUSTOM_PT_MAX),
        },
    })
}

/// Preview a slip
///
/// Exactly the raster `POST /api/printers/{id}/slips` would queue for this slip — a tabletop
/// helper (`helper`) or a custom token (`custom`), exactly one — in the card preview's shape.
/// Writes nothing and needs no printer; a `POST` because a custom token's text does not belong
/// in a URL.
#[utoipa::path(
    post,
    path = "/api/printers/slips/preview",
    tag = "Printers",
    security(("api_key" = [])),
    request_body = SlipRequest,
    responses(
        (status = 200, description = "The rendered slip.", body = PrintPreview),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Printers are not enabled on this instance."),
        (status = 422, description = "Both or neither of helper and custom, an unknown helper, a bad custom field, or a slip too long for one strip."),
        (status = 429, description = "Rate limited (the per-user general class)."),
    ),
)]
pub async fn preview_slip(
    AuthUser(_user): AuthUser,
    JsonBody(body): JsonBody<SlipRequest>,
) -> Result<Json<PrintPreview>, AppError> {
    let spec = body.spec()?;
    let rendered = core::render_slip_for(&spec).await?;
    let print = &rendered.print;
    Ok(Json(PrintPreview {
        title: rendered.title,
        width: WIDTH_DOTS,
        height: i32::try_from(print.height).unwrap_or(i32::MAX),
        raster: base64::engine::general_purpose::STANDARD.encode(&print.raster),
        render: PrintRenderInfo::of(print),
    }))
}

/// Print a slip
///
/// Render a text-only slip for the 58 mm strip — a tabletop helper (`helper`: its fixed
/// wording) or a custom token (`custom`: a name, an optional type line, rules text and P/T),
/// exactly one — and queue it on the printer. The job has no `card_id`; its title is the
/// slip's name. A slip too long for one strip even at the smaller text size is a `422`, never
/// truncated.
#[utoipa::path(
    post,
    path = "/api/printers/{id}/slips",
    tag = "Printers",
    security(("api_key" = [])),
    params(("id" = i32, Path, description = "Printer id (from `GET /api/printers`)")),
    request_body = PrintSlipRequest,
    responses(
        (status = 201, description = "The queued job and how the slip rendered.", body = PrintCardResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only (`code: read_only_credential`)."),
        (status = 404, description = "Printers are not enabled on this instance, or the printer is not the caller's."),
        (status = 422, description = "Both or neither of helper and custom, an unknown helper, a bad custom field or copies, a slip too long for one strip, or 20 jobs already waiting."),
        (status = 429, description = "Rate limited (the per-user import class, 10 a minute)."),
    ),
)]
pub async fn print_slip(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path(id): Path<i32>,
    JsonBody(body): JsonBody<PrintSlipRequest>,
) -> Result<(StatusCode, Json<PrintCardResponse>), AppError> {
    let spec = body.spec()?;
    let (job, print) = core::print_slip_for(&state, user.id, id, &spec, body.copies).await?;
    Ok((
        StatusCode::CREATED,
        Json(PrintCardResponse {
            job: PrintJobInfo::from_row(job, Utc::now()),
            render: PrintRenderInfo::of(&print),
        }),
    ))
}
