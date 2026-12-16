//! Unauthenticated public **binder** reads, addressed by handle: `/api/u/{handle}/binders…`.
//!
//! The per-deck sharing model (`sharing::decks`) applied to binders: the flag is the
//! `is_public` column on the binder row, identity resolution is `resolve_public_user`, and
//! every miss — unknown handle, private / absent binder, a user with nothing public — is the
//! same `404` (no existence oracle). The reads share the owner's shaping cores with
//! [`BinderViewer::Public`], which reads **no** collection data: `missing_from_collection` and
//! `missing_count` are `null`. Lives in the router's `public_holdings` group (CDN-cacheable,
//! ETag'd, per-IP limited).

use axum::{Json, extract::State};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};

use crate::entities::binder;
use crate::entities::prelude::Binder;
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::binders::{
    BinderDetail, BinderResponse, BinderViewer, binder_detail, binder_headers,
};
use crate::handlers::shared::DataBody;
use crate::state::AppState;

use super::resolve_public_user;

/// The one 404 for every "no public binder here" case.
fn not_here() -> AppError {
    AppError::NotFound("binder not found".to_string())
}

/// Resolve a handle, collapsing its unknown-handle 404 into [`not_here`]'s body.
async fn resolve_or_not_here(
    state: &AppState,
    handle: &str,
) -> Result<crate::entities::user::Model, AppError> {
    resolve_public_user(state, handle)
        .await
        .map_err(|e| match e {
            AppError::NotFound(_) => not_here(),
            other => other,
        })
}

/// Whether the user has at least one public binder — lets the public profile resolve for
/// someone who has shared only binders (their binders are already listable).
pub(super) async fn user_has_public_binder(
    db: &sea_orm::DatabaseConnection,
    user_id: i32,
) -> Result<bool, AppError> {
    Ok(Binder::find()
        .filter(binder::Column::UserId.eq(user_id))
        .filter(binder::Column::IsPublic.eq(true))
        .one(db)
        .await?
        .is_some())
}

/// List public binders
///
/// `GET /api/u/{handle}/binders` -> the owner's public binders (across games), most recently
/// updated first. `404` when the handle is unknown **or** the user has no public binder.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/binders",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
    ),
    responses(
        (status = 200, description = "The owner's public binders across games, newest first.", body = DataBody<Vec<BinderResponse>>),
        (status = 404, description = "Unknown handle, or the user has no public binder."),
    ),
)]
pub async fn public_binders(
    State(state): State<AppState>,
    Path(handle): Path<String>,
) -> Result<Json<DataBody<Vec<BinderResponse>>>, AppError> {
    let user = resolve_or_not_here(&state, &handle).await?;
    let binders = Binder::find()
        .filter(binder::Column::UserId.eq(user.id))
        .filter(binder::Column::IsPublic.eq(true))
        .order_by_desc(binder::Column::UpdatedAt)
        .order_by_desc(binder::Column::Id)
        .all(&state.db)
        .await?;
    if binders.is_empty() {
        return Err(not_here());
    }
    let data = binder_headers(&state.db, &binders).await?;
    Ok(Json(DataBody { data }))
}

/// Get public binder
///
/// `GET /api/u/{handle}/binders/{binder_id}` -> a public binder's full detail, without any
/// collection-derived field (`missing_from_collection` / `missing_count` are `null`). `404`
/// when the handle is unknown or the binder is private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/binders/{binder_id}",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("binder_id" = i32, Path, description = "The binder's id"),
    ),
    responses(
        (status = 200, description = "The public binder (the shareable view).", body = BinderDetail),
        (status = 404, description = "Unknown handle, or the binder is private/absent."),
    ),
)]
pub async fn public_binder(
    State(state): State<AppState>,
    Path((handle, binder_id)): Path<(String, i32)>,
) -> Result<Json<BinderDetail>, AppError> {
    let user = resolve_or_not_here(&state, &handle).await?;
    let binder = Binder::find_by_id(binder_id)
        .filter(binder::Column::UserId.eq(user.id))
        .filter(binder::Column::IsPublic.eq(true))
        .one(&state.db)
        .await?
        .ok_or_else(not_here)?;
    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &binder, handle, BinderViewer::Public).await?,
    ))
}
