//! Reserved slots (`binder_reservations`): the gaps for cards the owner doesn't have yet — left
//! by a set/product import or reserved by hand. A reservation is not a copy — no copy reader
//! sees it — and a slot is filled xor reserved xor empty: every write that lands a card on a
//! reserved slot deletes the reservation in its own transaction (placement in `cards.rs`, the
//! move, the import). This file holds the shared reads/deletes, the manual reserve and the two
//! clear routes; filling the gaps (either origin) from the collection in one request is
//! [`super::fill`].

use std::collections::{BTreeMap, HashSet};

use axum::{Json, extract::State};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};

use crate::auth::extractor::WritableUser;
use crate::entities::prelude::{BinderReservation, Card};
use crate::entities::{binder, binder_reservation, card};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::cards::{
    binder_full, check_batch, filled_positions, grid_ids, resolve_cards, resolved_card, slot_filled,
};
use super::read::{BinderViewer, binder_detail};
use super::{
    BinderDetail, MAX_BINDER_SLOTS, ReserveBinderSlotsRequest, ReserveBinderSlotsResponse,
    begin_binder_write, now, validate_slot,
};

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

/// How many reservations `binder_id` has, an orphaned one (its card gone) included — so a
/// reader of the owner's detail, whose `reserved` leaves orphans out, can count them.
pub(crate) async fn count_reservations<C: ConnectionTrait>(
    conn: &C,
    binder_id: i32,
) -> Result<u64, AppError> {
    Ok(BinderReservation::find()
        .filter(binder_reservation::Column::BinderId.eq(binder_id))
        .count(conn)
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

/// Reserve slots
///
/// `POST /api/binders/{game}/{binder_id}/reservations` -> leave 1–100 gaps, all or nothing, in
/// a linked or a standalone binder alike: each reserved slot waits for its card (stored as the
/// card's grid row, so a foil-★ reserves its base, exactly like an import's gap). An item's
/// `position` is its slot — a page slot `0..1080`, or a cover pocket `-1..=-cover_slots`
/// (`409` if filled; an already reserved slot is re-reserved for the new card); absent = the
/// lowest page slot neither filled nor reserved, in request order — never a cover pocket. A
/// reservation is not a copy: it never reads or changes the collection.
#[utoipa::path(
    post,
    path = "/api/binders/{game}/{binder_id}/reservations",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    request_body = ReserveBinderSlotsRequest,
    responses(
        (status = 200, description = "The reserved positions and the binder.", body = ReserveBinderSlotsResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the binder is not the caller's, or an unknown card."),
        (status = 409, description = "A requested position is already filled."),
        (status = 422, description = "An empty or oversized batch, a position out of range (a cover pocket the binder doesn't have included) or repeated, or the binder's page slots full."),
    ),
)]
pub async fn reserve_binder_slots(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<ReserveBinderSlotsRequest>,
) -> Result<Json<ReserveBinderSlotsResponse>, AppError> {
    require_game(&game)?;
    let items = payload.items;
    check_batch(items.iter().map(|i| i.position), "reserve", "slots")?;
    let resolved =
        resolve_cards(&state.db, &game, items.iter().map(|i| i.card_id.as_str())).await?;
    let mut requests: Vec<(Option<i32>, i32)> = Vec::with_capacity(items.len());
    for item in &items {
        requests.push((item.position, resolved_card(&resolved, &item.card_id)?));
    }

    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    let positions = match reserve_in(&txn, &binder, &requests).await {
        Ok(positions) => positions,
        Err(error) => {
            txn.rollback().await?;
            return Err(error);
        }
    };
    txn.commit().await?;

    let handle = crate::auth::username::handle_of(&user);
    let binder = binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?;
    Ok(Json(ReserveBinderSlotsResponse { positions, binder }))
}

/// The manual reserve's statements on the binder's write transaction: assign slots (an
/// explicit position must be one of this binder's slots — a page slot or one of its
/// `cover_slots` cover pockets, checked against the row read under the binder lock (`422`) —
/// and unfilled (`409`), and may already be reserved — that reservation is replaced; a
/// position-less item takes the lowest **page** slot neither filled, reserved nor claimed
/// earlier in the request — the scan starts at `0`, so never a cover pocket), replace the
/// reservations on the chosen slots, insert one row per slot holding the requested card's
/// grid row. Returns the positions in request order.
async fn reserve_in(
    txn: &DatabaseTransaction,
    binder: &binder::Model,
    requests: &[(Option<i32>, i32)],
) -> Result<Vec<i32>, AppError> {
    let binder_id = binder.id;
    let filled = filled_positions(txn, binder_id).await?;
    let reserved: BTreeMap<i32, i32> = reserved_slots(txn, binder_id).await?.into_iter().collect();
    let mut taken: HashSet<i32> = filled.iter().copied().collect();
    for (position, _) in requests {
        if let Some(position) = position {
            validate_slot(*position, binder.cover_slots, "position")?;
            if filled.contains(position) {
                return Err(slot_filled(*position));
            }
            taken.insert(*position);
        }
    }

    let mut next_free = 0;
    let mut positions = Vec::with_capacity(requests.len());
    for (position, _) in requests {
        let position = match position {
            Some(position) => *position,
            None => {
                while taken.contains(&next_free) || reserved.contains_key(&next_free) {
                    next_free += 1;
                }
                if next_free >= MAX_BINDER_SLOTS {
                    return Err(binder_full());
                }
                next_free
            }
        };
        taken.insert(position);
        positions.push(position);
    }

    // A reservation stores the grid row (a folded ★ reserves its base), as an import's does,
    // so a position-less placement of either finds it by grid identity.
    let mut card_ids: Vec<i32> = requests.iter().map(|(_, card_id)| *card_id).collect();
    card_ids.sort_unstable();
    card_ids.dedup();
    let grids = grid_ids(txn, &card_ids).await?;

    // A re-reserved slot's old reservation ends here: one row per slot, never two.
    let replaced: Vec<i32> = positions
        .iter()
        .copied()
        .filter(|p| reserved.contains_key(p))
        .collect();
    release_slots(txn, binder_id, &replaced).await?;

    let created = now();
    let rows: Vec<binder_reservation::ActiveModel> = positions
        .iter()
        .zip(requests)
        .map(|(position, (_, card_id))| binder_reservation::ActiveModel {
            binder_id: Set(binder_id),
            position: Set(*position),
            card_id: Set(grids.get(card_id).copied().unwrap_or(*card_id)),
            created_at: Set(created),
            ..Default::default()
        })
        .collect();
    BinderReservation::insert_many(rows).exec(txn).await?;
    Ok(positions)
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
        ("position" = i32, Path, description = "The reserved slot to clear: a 0-based page slot, or a cover pocket `-1..=-cover_slots`"),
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
