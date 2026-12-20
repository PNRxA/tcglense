//! Binder header writes: create, patch (name / description / colour / page shape / cover page
//! / sharing — never `linked`), delete. All take [`WritableUser`] (a read-only key is `403`).

use axum::{Json, extract::State, http::StatusCode};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait,
};

use crate::analytics_cache::HoldingsSurface;
use crate::ratelimit::{StricterClass, charge_user_class};

use crate::auth::extractor::WritableUser;
use crate::entities::prelude::{Binder, BinderCard, BinderReservation};
use crate::entities::{binder, binder_card, binder_reservation, user};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::{require_game, validate_name, validate_optional};
use crate::state::AppState;

use super::import::{import_in, ordered_source, resolve_options};
use super::read::{BinderViewer, binder_detail};
use super::{
    BinderDetail, CreateBinderRequest, DEFAULT_BINDER_COLOR, DEFAULT_BINDER_DIM,
    MAX_BINDER_DESCRIPTION, MAX_BINDER_NAME, MAX_BINDERS_PER_GAME, UpdateBinderRequest,
    begin_binder_write, cover_pocket_number, load_binder, now, validate_color,
    validate_cover_slots, validate_dim,
};

/// `409` when making a binder public before the owner has a username (a public binder is
/// addressed by handle) — the deck visibility toggle's rule.
fn require_handle_to_publish(user: &user::Model, public: bool) -> Result<(), AppError> {
    if public && user.username.is_none() {
        return Err(AppError::Conflict(
            "set a username before making a binder public".to_string(),
        ));
    }
    Ok(())
}

/// Create binder
///
/// `POST /api/binders/{game}` -> create a binder and return its detail. `linked` is required
/// and fixed for the binder's life. With `import` the new binder is filled from a set or a
/// sealed product in the same transaction (the import route's rules and refusals — a refused
/// import creates nothing; the per-user import budget applies, `429` past it — an import never
/// fills the cover). `cover_slots` (`0..=12`, default `0`) gives it a cover page of that many
/// display pockets, addressed as positions `-1..=-cover_slots`. `422` for a blank/oversized
/// name, a bad colour, page shape or cover size, or over the per-game cap (100); `409` making
/// it public without a username.
#[utoipa::path(
    post,
    path = "/api/binders/{game}",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
    ),
    request_body = CreateBinderRequest,
    responses(
        (status = 200, description = "The new binder (empty, or filled by `import`).", body = BinderDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the import's unknown set or product."),
        (status = 409, description = "`is_public: true` without a username set."),
        (status = 422, description = "Blank/oversized name or description, a colour that isn't `#rrggbb`, rows/cols outside 1–6, cover_slots outside 0–12, over the per-game binder cap, or a refused import (as `POST …/{binder_id}/import`, code `not_in_collection` included)."),
        (status = 429, description = "`import` past the per-user import budget."),
    ),
)]
pub async fn create_binder(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path(game): Path<String>,
    JsonBody(payload): JsonBody<CreateBinderRequest>,
) -> Result<Json<BinderDetail>, AppError> {
    require_game(&game)?;
    let name = validate_name(&payload.name, "name", MAX_BINDER_NAME)?;
    let description =
        validate_optional(payload.description, "description", MAX_BINDER_DESCRIPTION)?;
    let color = match payload.color {
        Some(color) => validate_color(&color)?,
        None => DEFAULT_BINDER_COLOR.to_string(),
    };
    let rows = validate_dim(payload.rows.unwrap_or(DEFAULT_BINDER_DIM), "rows")?;
    let cols = validate_dim(payload.cols.unwrap_or(DEFAULT_BINDER_DIM), "cols")?;
    let cover_slots = validate_cover_slots(payload.cover_slots.unwrap_or(0))?;
    let is_public = payload.is_public.unwrap_or(false);
    require_handle_to_publish(&user, is_public)?;

    // Create-with-import: the import's own work, so the import's rate class (charged here —
    // the path is the plain create's), its options checked against the new binder's kind and
    // its source resolved before anything is written.
    let import = match &payload.import {
        Some(request) => {
            if let Err(wait) = charge_user_class(&state, StricterClass::Import, user.id).await {
                return Err(AppError::TooManyRequests(format!(
                    "too many imports; try again in {} seconds",
                    wait.as_secs().max(1)
                )));
            }
            let spec = request.spec();
            let options = resolve_options(
                &spec,
                payload.linked,
                request.add_to_collection.unwrap_or(false),
            )?;
            let source = ordered_source(&state, &game, &spec, &options).await?;
            Some((source, options))
        }
        None => None,
    };

    // One transaction: the cap check, the binder and (with `import`) its contents — a refused
    // import creates nothing.
    let txn = state.db.begin().await?;
    let created = match create_in(
        &txn,
        &user,
        &game,
        payload.linked,
        BinderFields {
            name,
            description,
            color,
            rows,
            cols,
            cover_slots,
            is_public,
        },
    )
    .await
    {
        Ok(created) => created,
        Err(error) => {
            txn.rollback().await?;
            return Err(error);
        }
    };
    let mut added = 0;
    if let Some((source, options)) = &import {
        match import_in(&txn, &created, source, options).await {
            Ok((_, copies)) => added = copies,
            Err(error) => {
                txn.rollback().await?;
                return Err(error);
            }
        }
    }
    txn.commit().await?;
    if added > 0 {
        state
            .analytics_cache
            .bump_surface_holdings(HoldingsSurface::Collection, user.id, &created.game)
            .await;
    }

    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &created, handle, BinderViewer::Owner).await?,
    ))
}

/// A new binder's validated header fields.
struct BinderFields {
    name: String,
    description: Option<String>,
    color: String,
    rows: i32,
    cols: i32,
    cover_slots: i32,
    is_public: bool,
}

/// Insert a binder on `txn` after the per-game cap check (read through the same
/// transaction).
async fn create_in(
    txn: &DatabaseTransaction,
    user: &user::Model,
    game: &str,
    linked: bool,
    fields: BinderFields,
) -> Result<binder::Model, AppError> {
    let count = Binder::find()
        .filter(binder::Column::UserId.eq(user.id))
        .filter(binder::Column::Game.eq(game))
        .count(txn)
        .await?;
    if count >= MAX_BINDERS_PER_GAME {
        return Err(AppError::Validation(format!(
            "you can have at most {MAX_BINDERS_PER_GAME} binders per game"
        )));
    }
    let now = now();
    Ok(binder::ActiveModel {
        user_id: Set(user.id),
        game: Set(game.to_string()),
        name: Set(fields.name),
        description: Set(fields.description),
        color: Set(fields.color),
        rows: Set(fields.rows),
        cols: Set(fields.cols),
        cover_slots: Set(fields.cover_slots),
        linked: Set(linked),
        is_public: Set(fields.is_public),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(txn)
    .await?)
}

/// Update binder
///
/// `PATCH /api/binders/{game}/{binder_id}` -> change any of name, description (blank
/// clears), colour, rows, cols, `cover_slots` and `is_public`; absent fields are unchanged.
/// `linked` can't be changed (an unknown field is a `422`). Re-shaping never moves a card: a
/// slot keeps its position, so its page follows the new shape. Growing the cover moves
/// nothing; shrinking it below a filled or reserved cover pocket is a `422` (move or remove
/// the card, or clear the reservation, first) — never a silent hide. Runs under the binder write lock, so it can't interleave with
/// a placement into a pocket being removed.
#[utoipa::path(
    patch,
    path = "/api/binders/{game}/{binder_id}",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    request_body = UpdateBinderRequest,
    responses(
        (status = 200, description = "The updated binder.", body = BinderDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the binder is not the caller's."),
        (status = 409, description = "`is_public: true` without a username set."),
        (status = 422, description = "A bad field (as on create), a field that can't be patched (`linked`), or `cover_slots` shrunk below a filled or reserved cover pocket."),
    ),
)]
pub async fn update_binder(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<UpdateBinderRequest>,
) -> Result<Json<BinderDetail>, AppError> {
    require_game(&game)?;
    // The binder write lock first (a foreign/unknown binder is the 404 before any field is
    // judged), so a cover shrink reads the occupied pockets through the same transaction a
    // concurrent placement would have to queue behind.
    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    let updated = match update_in(&txn, &user, binder, payload).await {
        Ok(updated) => updated,
        Err(error) => {
            txn.rollback().await?;
            return Err(error);
        }
    };
    txn.commit().await?;

    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &updated, handle, BinderViewer::Owner).await?,
    ))
}

/// The PATCH's validation and write on the binder's write transaction.
async fn update_in(
    txn: &DatabaseTransaction,
    user: &user::Model,
    binder: binder::Model,
    payload: UpdateBinderRequest,
) -> Result<binder::Model, AppError> {
    let binder_id = binder.id;
    let current_cover = binder.cover_slots;
    let mut active: binder::ActiveModel = binder.into();
    if let Some(name) = payload.name {
        active.name = Set(validate_name(&name, "name", MAX_BINDER_NAME)?);
    }
    if payload.description.is_some() {
        active.description = Set(validate_optional(
            payload.description,
            "description",
            MAX_BINDER_DESCRIPTION,
        )?);
    }
    if let Some(color) = payload.color {
        active.color = Set(validate_color(&color)?);
    }
    if let Some(rows) = payload.rows {
        active.rows = Set(validate_dim(rows, "rows")?);
    }
    if let Some(cols) = payload.cols {
        active.cols = Set(validate_dim(cols, "cols")?);
    }
    if let Some(cover_slots) = payload.cover_slots {
        let cover_slots = validate_cover_slots(cover_slots)?;
        if cover_slots < current_cover {
            refuse_cover_shrink(txn, binder_id, cover_slots).await?;
        }
        active.cover_slots = Set(cover_slots);
    }
    if let Some(public) = payload.is_public {
        require_handle_to_publish(user, public)?;
        active.is_public = Set(public);
    }
    active.updated_at = Set(now());
    Ok(active.update(txn).await?)
}

/// `422` when shrinking the cover to `cover_slots` would cut off a cover pocket that still
/// holds a card or a reservation (a cover pocket can be reserved by hand): any position below
/// `-cover_slots`. Names the first such pocket (`-1` = pocket 1).
async fn refuse_cover_shrink(
    txn: &DatabaseTransaction,
    binder_id: i32,
    cover_slots: i32,
) -> Result<(), AppError> {
    let filled: Option<i32> = BinderCard::find()
        .select_only()
        .column(binder_card::Column::Position)
        .filter(binder_card::Column::BinderId.eq(binder_id))
        .filter(binder_card::Column::Position.lt(-cover_slots))
        .order_by_desc(binder_card::Column::Position)
        .into_tuple()
        .one(txn)
        .await?;
    let reserved: Option<i32> = BinderReservation::find()
        .select_only()
        .column(binder_reservation::Column::Position)
        .filter(binder_reservation::Column::BinderId.eq(binder_id))
        .filter(binder_reservation::Column::Position.lt(-cover_slots))
        .order_by_desc(binder_reservation::Column::Position)
        .into_tuple()
        .one(txn)
        .await?;
    let Some(position) = filled.max(reserved) else {
        return Ok(());
    };
    let what = if filled == Some(position) {
        "still holds a card — move or remove it"
    } else {
        "is still reserved — clear it"
    };
    Err(AppError::Validation(format!(
        "cover pocket {} (position {position}) {what} before shrinking the cover to \
         {cover_slots}",
        cover_pocket_number(position)
    )))
}

/// Delete binder
///
/// `DELETE /api/binders/{game}/{binder_id}` -> delete the binder and its slots. The
/// collection is never touched — a linked binder's copies simply stop being allocated.
#[utoipa::path(
    delete,
    path = "/api/binders/{game}/{binder_id}",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    responses(
        (status = 204, description = "The binder (and its slots) was deleted."),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the binder is not the caller's."),
    ),
)]
pub async fn delete_binder(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
) -> Result<StatusCode, AppError> {
    require_game(&game)?;
    let binder = load_binder(&state.db, user.id, &game, binder_id).await?;
    Binder::delete_by_id(binder.id).exec(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}
