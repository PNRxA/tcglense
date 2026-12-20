//! Reserved slots (`binder_reservations`): the gaps a set/product import leaves for cards the
//! owner doesn't have yet. A reservation is not a copy — no copy reader sees it — and a slot
//! is filled xor reserved xor empty: every write that lands a card on a reserved slot deletes
//! the reservation in its own transaction (placement in `cards.rs`, the move, the import).
//! This file holds the shared reads/deletes and the two clear routes; filling them from the
//! collection in one request is [`super::fill`].

use axum::{Json, extract::State};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect,
};

use crate::auth::extractor::WritableUser;
use crate::entities::prelude::{BinderReservation, Card};
use crate::entities::{binder_reservation, card};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::read::{BinderViewer, binder_detail};
use super::{BinderDetail, begin_binder_write, now};

/// Positions per `IN (…)` delete, well under SQLite's bind limit.
const POSITIONS_PER_DELETE: usize = 500;

/// Every reservation of `binder_id` as `(position, card id)`, ascending — orphans included
/// (a reservation whose card is gone still holds its slot).
pub(super) async fn reserved_slots<C: ConnectionTrait>(
    conn: &C,
    binder_id: i32,
) -> Result<Vec<(i32, i32)>, AppError> {
    Ok(BinderReservation::find()
        .select_only()
        .column(binder_reservation::Column::Position)
        .column(binder_reservation::Column::CardId)
        .filter(binder_reservation::Column::BinderId.eq(binder_id))
        .order_by_asc(binder_reservation::Column::Position)
        .into_tuple()
        .all(conn)
        .await?)
}

/// Every reservation of `binder_id` with its card (`None` for an orphan), ascending position —
/// the owner's detail lists these and the fill covers them.
pub(super) async fn reserved_with_cards<C: ConnectionTrait>(
    conn: &C,
    binder_id: i32,
) -> Result<Vec<(binder_reservation::Model, Option<card::Model>)>, AppError> {
    Ok(BinderReservation::find()
        .find_also_related(Card)
        .filter(binder_reservation::Column::BinderId.eq(binder_id))
        .order_by_asc(binder_reservation::Column::Position)
        .all(conn)
        .await?)
}

/// Delete the reservations of `binder_id` at `positions` (a card is landing there).
pub(super) async fn release_slots(
    txn: &DatabaseTransaction,
    binder_id: i32,
    positions: &[i32],
) -> Result<(), AppError> {
    for chunk in positions.chunks(POSITIONS_PER_DELETE) {
        BinderReservation::delete_many()
            .filter(binder_reservation::Column::BinderId.eq(binder_id))
            .filter(binder_reservation::Column::Position.is_in(chunk.iter().copied()))
            .exec(txn)
            .await?;
    }
    Ok(())
}

/// Clear a reserved slot
///
/// `DELETE /api/binders/{game}/{binder_id}/reservations/{position}` -> turn one reserved
/// slot back into an empty one. `404` when the slot isn't reserved.
#[utoipa::path(
    delete,
    path = "/api/binders/{game}/{binder_id}/reservations/{position}",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
        ("position" = i32, Path, description = "The 0-based reserved slot to clear"),
    ),
    responses(
        (status = 200, description = "The binder after the reservation was cleared.", body = BinderDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the binder is not the caller's, or the slot is not reserved."),
    ),
)]
pub async fn clear_binder_reservation(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id, position)): Path<(String, i32, i32)>,
) -> Result<Json<BinderDetail>, AppError> {
    require_game(&game)?;
    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    let deleted = BinderReservation::delete_many()
        .filter(binder_reservation::Column::BinderId.eq(binder.id))
        .filter(binder_reservation::Column::Position.eq(position))
        .exec(&txn)
        .await?;
    if deleted.rows_affected == 0 {
        txn.rollback().await?;
        return Err(AppError::NotFound("slot is not reserved".to_string()));
    }
    txn.commit().await?;
    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?,
    ))
}

/// Clear every reserved slot
///
/// `DELETE /api/binders/{game}/{binder_id}/reservations` -> turn every reserved slot of the
/// binder back into an empty one (none reserved is fine). Copies are untouched.
#[utoipa::path(
    delete,
    path = "/api/binders/{game}/{binder_id}/reservations",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    responses(
        (status = 200, description = "The binder with no reserved slots.", body = BinderDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the binder is not the caller's."),
    ),
)]
pub async fn clear_binder_reservations(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
) -> Result<Json<BinderDetail>, AppError> {
    require_game(&game)?;
    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    BinderReservation::delete_many()
        .filter(binder_reservation::Column::BinderId.eq(binder.id))
        .exec(&txn)
        .await?;
    txn.commit().await?;
    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?,
    ))
}
