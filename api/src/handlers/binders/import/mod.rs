//! Importing a **whole set** or a **sealed product's guaranteed contents** into a binder —
//! ordered by collector number, name or type, optionally leaving reserved gaps for the cards
//! the owner doesn't have yet — plus the dry run and the create-with-import path
//! (`write::create_binder`).
//!
//! Split by concern: [`source`] resolves the entries through the seams that already define a
//! set's printings and a product's contents, [`plan`] is the pure ordering / fill / layout
//! algorithm, [`apply`] reads what the plan needs and writes it through the placement's own
//! statements (`cards::place_in`). The import rides the per-user `Import` rate class (its
//! path in `UserRoute::from_path`; the create-with-import charges the class in-handler), the
//! dry run the `Analytics` class.

use axum::{Json, extract::State};

use crate::analytics_cache::HoldingsSurface;
use crate::auth::extractor::{AuthUser, WritableUser};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::read::{BinderViewer, binder_detail};
use super::{DEFAULT_BINDER_DIM, begin_binder_write, load_binder, now, validate_dim};

mod apply;
mod dto;
mod plan;
mod source;

pub(crate) use apply::{ImportOptions, import_in, inventory, resolve_options};
pub use dto::{
    BinderImportFill, BinderImportOrder, BinderImportPlan, BinderImportSource, BinderImportSpec,
    BinderImportStart, ImportBinderRequest, ImportBinderResponse, PreviewBinderImportRequest,
};
pub(crate) use plan::{Inventory, Want};

use apply::{Target, compute_plan, plan_body};
use plan::order_entries;
use source::Source;

/// Resolve `spec`'s source and put its entries in the requested order.
pub(crate) async fn ordered_source(
    state: &AppState,
    game: &str,
    spec: &BinderImportSpec,
    options: &ImportOptions,
) -> Result<Source, AppError> {
    let mut source = source::resolve_source(state, game, &spec.source).await?;
    order_entries(&mut source.entries, options.order);
    Ok(source)
}

/// Import into binder
///
/// `POST /api/binders/{game}/{binder_id}/import` -> lay a set's printings (one per printing)
/// or a sealed product's guaranteed cards (one per card, in the finish the list states) into
/// the binder, in `order`, from the first slot of the page after the last filled or reserved
/// slot (`start: "next_slot"`: the slot right after it; an empty binder starts at 0). `fill`
/// `owned` (a linked binder's default) places only the entries the collection has a free
/// copy of — a held foil-★ covers its base, each copy used once, copies already in a linked
/// binder excluded; `all` (a standalone binder's default and only option) places every
/// entry. `leave_gaps` reserves a slot for each entry not placed. All or nothing, in one
/// transaction; it fits or is refused, never truncated. Same refusals as the dry run reports.
#[utoipa::path(
    post,
    path = "/api/binders/{game}/{binder_id}/import",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    request_body = ImportBinderRequest,
    responses(
        (status = 200, description = "The plan carried out, the copies added to the collection, and the binder.", body = ImportBinderResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, set or product, or the binder is not the caller's."),
        (status = 422, description = "A product with no fixed card list, nothing to import, an import that doesn't fit the binder, `fill: \"owned\"` or `add_to_collection` on a standalone binder, `add_to_collection` with `fill: \"owned\"`, or (code `not_in_collection`) copies the collection can't cover."),
    ),
)]
pub async fn import_binder(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<ImportBinderRequest>,
) -> Result<Json<ImportBinderResponse>, AppError> {
    require_game(&game)?;
    // Prove the binder is the caller's (and learn its kind) before reading the catalog.
    let binder = load_binder(&state.db, user.id, &game, binder_id).await?;
    let spec = payload.spec();
    let options = resolve_options(
        &spec,
        binder.linked,
        payload.add_to_collection.unwrap_or(false),
    )?;
    let source = ordered_source(&state, &game, &spec, &options).await?;

    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    let (plan, added) = match import_in(&txn, &binder, &source, &options).await {
        Ok(done) => done,
        Err(error) => {
            txn.rollback().await?;
            return Err(error);
        }
    };
    txn.commit().await?;
    if added > 0 {
        // The collection changed through the adjust engine: pay its side effect.
        state
            .analytics_cache
            .bump_surface_holdings(HoldingsSurface::Collection, user.id, &game)
            .await;
    }
    let handle = crate::auth::username::handle_of(&user);
    let binder = binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?;
    Ok(Json(ImportBinderResponse {
        plan,
        added_to_collection: added,
        binder,
    }))
}

/// Preview a binder import
///
/// `POST /api/binders/{game}/import/preview` -> what importing `import` would do — into an
/// existing binder (`binder_id`) or a new, empty one (`linked`, with `rows`/`cols`) — without
/// writing anything: how many entries get a copy or a reserved slot, how many copies the
/// collection can't cover, where it starts and whether it fits. The real import refuses
/// exactly when this reports nothing to import, `fits: false`, or `uncovered > 0` without
/// `add_to_collection`.
#[utoipa::path(
    post,
    path = "/api/binders/{game}/import/preview",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
    ),
    request_body = PreviewBinderImportRequest,
    responses(
        (status = 200, description = "The import's plan.", body = BinderImportPlan),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, set or product, or the binder is not the caller's."),
        (status = 422, description = "Neither or both of `binder_id` and `linked`, `rows`/`cols` with `binder_id` or out of range, a product with no fixed card list, or `fill: \"owned\"` for a standalone binder."),
    ),
)]
pub async fn preview_binder_import(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    JsonBody(payload): JsonBody<PreviewBinderImportRequest>,
) -> Result<Json<BinderImportPlan>, AppError> {
    require_game(&game)?;
    let target = match (payload.binder_id, payload.linked) {
        (Some(binder_id), None) => {
            if payload.rows.is_some() || payload.cols.is_some() {
                return Err(AppError::Validation(
                    "rows and cols apply only to a new binder (with linked), not binder_id"
                        .to_string(),
                ));
            }
            Target::of(&load_binder(&state.db, user.id, &game, binder_id).await?)
        }
        (None, Some(linked)) => {
            let rows = validate_dim(payload.rows.unwrap_or(DEFAULT_BINDER_DIM), "rows")?;
            let cols = validate_dim(payload.cols.unwrap_or(DEFAULT_BINDER_DIM), "cols")?;
            Target {
                user_id: user.id,
                game: game.clone(),
                linked,
                page_size: rows * cols,
                binder_id: None,
            }
        }
        _ => {
            return Err(AppError::Validation(
                "give exactly one of binder_id (an existing binder) or linked (a new one)"
                    .to_string(),
            ));
        }
    };
    let options = resolve_options(&payload.import, target.linked, false)?;
    let source = ordered_source(&state, &game, &payload.import, &options).await?;
    let plan = compute_plan(&state.db, &target, &source.entries, &options, false).await?;
    Ok(Json(plan_body(&source.name, &plan)))
}
