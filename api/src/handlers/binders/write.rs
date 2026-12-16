//! Binder header writes: create, patch (name / description / colour / page shape / sharing —
//! never `linked`), delete. All take [`WritableUser`] (a read-only key is `403`).

use axum::{Json, extract::State, http::StatusCode};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set};

use crate::auth::extractor::WritableUser;
use crate::entities::prelude::Binder;
use crate::entities::{binder, user};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::{require_game, validate_name, validate_optional};
use crate::state::AppState;

use super::read::{BinderViewer, binder_detail};
use super::{
    BinderDetail, CreateBinderRequest, DEFAULT_BINDER_COLOR, DEFAULT_BINDER_DIM,
    MAX_BINDER_DESCRIPTION, MAX_BINDER_NAME, MAX_BINDERS_PER_GAME, UpdateBinderRequest,
    load_binder, now, validate_color, validate_dim,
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
/// `POST /api/binders/{game}` -> create an empty binder and return its detail. `linked` is
/// required and fixed for the binder's life. `422` for a blank/oversized name, a bad colour or
/// page shape, or over the per-game cap (100); `409` making it public without a username.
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
        (status = 200, description = "The new (empty) binder.", body = BinderDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game."),
        (status = 409, description = "`is_public: true` without a username set."),
        (status = 422, description = "Blank/oversized name or description, a colour that isn't `#rrggbb`, rows/cols outside 1–6, or over the per-game binder cap."),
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
    let is_public = payload.is_public.unwrap_or(false);
    require_handle_to_publish(&user, is_public)?;

    let count = Binder::find()
        .filter(binder::Column::UserId.eq(user.id))
        .filter(binder::Column::Game.eq(&game))
        .count(&state.db)
        .await?;
    if count >= MAX_BINDERS_PER_GAME {
        return Err(AppError::Validation(format!(
            "you can have at most {MAX_BINDERS_PER_GAME} binders per game"
        )));
    }

    let now = now();
    let created = binder::ActiveModel {
        user_id: Set(user.id),
        game: Set(game),
        name: Set(name),
        description: Set(description),
        color: Set(color),
        rows: Set(rows),
        cols: Set(cols),
        linked: Set(payload.linked),
        is_public: Set(is_public),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&state.db)
    .await?;

    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &created, handle, BinderViewer::Owner).await?,
    ))
}

/// Update binder
///
/// `PATCH /api/binders/{game}/{binder_id}` -> change any of name, description (blank
/// clears), colour, rows, cols and `is_public`; absent fields are unchanged. `linked` can't be
/// changed (an unknown field is a `422`). Re-shaping never moves a card: a slot keeps its
/// position, so its page follows the new shape.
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
        (status = 422, description = "A bad field (as on create), or a field that can't be patched (`linked`)."),
    ),
)]
pub async fn update_binder(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<UpdateBinderRequest>,
) -> Result<Json<BinderDetail>, AppError> {
    require_game(&game)?;
    let binder = load_binder(&state.db, user.id, &game, binder_id).await?;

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
    if let Some(public) = payload.is_public {
        require_handle_to_publish(&user, public)?;
        active.is_public = Set(public);
    }
    active.updated_at = Set(now());
    let updated = active.update(&state.db).await?;

    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &updated, handle, BinderViewer::Owner).await?,
    ))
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
