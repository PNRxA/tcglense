//! Binder slot writes: place copies (all or nothing), remove one slot, move/swap one slot.
//! Each is one transaction opened by [`begin_binder_write`] (the binder row locked by a write
//! first); a linked placement also runs the [`allocation`](super::allocation) seam on it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use axum::{Json, extract::State};
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QuerySelect, Set};

use crate::analytics_cache::HoldingsSurface;
use crate::auth::extractor::WritableUser;
use crate::entities::prelude::{BinderCard, Card};
use crate::entities::{binder, binder_card, card, collection_item};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::collection::grid_id;
use crate::handlers::shared::holdings_adjust::apply_delta_in;
use crate::handlers::shared::{HoldingDelta, require_game};
use crate::state::AppState;

use super::allocation::{
    FinishKey, NOT_IN_COLLECTION, allocated_counts, allocated_rows, lock_collection_rows,
    owned_counts, uncovered_new_copies,
};
use super::read::{BinderViewer, binder_detail};
use super::reservations::{release_slots, reserved_slots};
use super::{
    BinderDetail, MAX_BINDER_SLOTS, MAX_PLACE_ITEMS, MoveBinderCardRequest,
    PlaceBinderCardsRequest, PlaceBinderCardsResponse, begin_binder_write, now, validate_position,
    validate_slot,
};

/// Place cards in binder
///
/// `POST /api/binders/{game}/{binder_id}/cards` -> place 1–100 copies, all or nothing. An
/// item's `position` is its slot — a page slot `0..1080`, or a cover pocket `-1..=-cover_slots`
/// (`409` if filled; a reserved slot is taken, ending its reservation); absent = the lowest
/// page slot reserved for that printing (a foil-★ takes its base's), else the lowest page slot
/// neither filled nor reserved, in request order — never a cover pocket. In a
/// **linked** binder each copy must be covered by the collection (the copies
/// already in the caller's linked binders count against it) — else `422` with code
/// `not_in_collection`, unless `add_to_collection: true`, which adds exactly the uncovered
/// copies to the collection in the same transaction (`added_to_collection`). A standalone
/// binder takes any card of the game and never touches the collection.
#[utoipa::path(
    post,
    path = "/api/binders/{game}/{binder_id}/cards",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    request_body = PlaceBinderCardsRequest,
    responses(
        (status = 200, description = "The filled positions, the copies added to the collection, and the binder.", body = PlaceBinderCardsResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the binder is not the caller's, or an unknown card."),
        (status = 409, description = "A requested position is already filled."),
        (status = 422, description = "An empty or oversized batch, a position out of range (a cover pocket the binder doesn't have included) or repeated, the binder's page slots full, `add_to_collection` on a standalone binder, or (code `not_in_collection`) a linked placement the collection doesn't cover."),
    ),
)]
pub async fn place_binder_cards(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<PlaceBinderCardsRequest>,
) -> Result<Json<PlaceBinderCardsResponse>, AppError> {
    require_game(&game)?;
    let add_to_collection = payload.add_to_collection.unwrap_or(false);
    let items = payload.items;
    if items.is_empty() || items.len() > MAX_PLACE_ITEMS {
        return Err(AppError::Validation(format!(
            "place between 1 and {MAX_PLACE_ITEMS} cards at a time"
        )));
    }
    let mut requested: HashSet<i32> = HashSet::new();
    for item in &items {
        if let Some(position) = item.position {
            validate_position(position, "position")?;
            if !requested.insert(position) {
                return Err(AppError::Validation(format!(
                    "position {position} is requested twice"
                )));
            }
        }
    }

    // Resolve every card (external id → catalog row of this game) before locking anything.
    let external_ids: Vec<String> = items
        .iter()
        .map(|i| i.card_id.clone())
        .collect::<HashSet<String>>()
        .into_iter()
        .collect();
    let resolved: HashMap<String, i32> = Card::find()
        .select_only()
        .column(card::Column::ExternalId)
        .column(card::Column::Id)
        .filter(card::Column::Game.eq(&game))
        .filter(card::Column::ExternalId.is_in(external_ids.iter().cloned()))
        .into_tuple::<(String, i32)>()
        .all(&state.db)
        .await?
        .into_iter()
        .collect();
    let mut placements: Vec<(Option<i32>, FinishKey)> = Vec::with_capacity(items.len());
    for item in &items {
        let card_id = resolved
            .get(&item.card_id)
            .copied()
            .ok_or_else(|| AppError::NotFound(format!("card '{}' not found", item.card_id)))?;
        placements.push((item.position, (card_id, item.foil.unwrap_or(false))));
    }

    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    let outcome = place_in(&txn, &binder, &placements, add_to_collection).await;
    let (positions, added) = match outcome {
        Ok(done) => done,
        Err(error) => {
            txn.rollback().await?;
            return Err(error);
        }
    };
    txn.commit().await?;

    if added > 0 {
        // The collection changed through the adjust engine: pay its side effect, as the
        // collection's own `…/adjust` does.
        state
            .analytics_cache
            .bump_surface_holdings(HoldingsSurface::Collection, user.id, &game)
            .await;
    }

    let handle = crate::auth::username::handle_of(&user);
    let binder = binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?;
    Ok(Json(PlaceBinderCardsResponse {
        positions,
        added_to_collection: added,
        binder,
    }))
}

/// The placement's statements on the binder's write transaction: assign slots, run the
/// linked allocation (refusing, or adding the uncovered copies to the collection), release
/// the reservations the copies land on, insert. Returns the filled positions in request order
/// and the copies added to the collection.
///
/// Slot assignment: an explicit position must be one of this binder's slots — a page slot or
/// one of its `cover_slots` cover pockets, checked against the row read under the binder lock
/// (`422`) — and unfilled (`409`), and takes its slot whether reserved or not; a position-less
/// item takes the lowest still-unclaimed slot **reserved for
/// its grid identity** (`COALESCE(folded_onto_id, id)` of the placed card equal to the
/// reserved card's — a foil-★ fills its base's gap), else the lowest **page** slot neither
/// filled nor reserved (a binder whose free page slots are all reserved is full for it). A
/// position-less item never lands on the cover: the scan starts at `0` and only counts up,
/// and reservations (made only by the import) are never on the cover.
pub(super) async fn place_in(
    txn: &DatabaseTransaction,
    binder: &binder::Model,
    placements: &[(Option<i32>, FinishKey)],
    add_to_collection: bool,
) -> Result<(Vec<i32>, i64), AppError> {
    if add_to_collection && !binder.linked {
        return Err(AppError::Validation(
            "add_to_collection applies only to a binder linked to your collection".to_string(),
        ));
    }

    // Occupancy and reservations, read under the binder lock.
    let occupied: BTreeSet<i32> = BinderCard::find()
        .select_only()
        .column(binder_card::Column::Position)
        .filter(binder_card::Column::BinderId.eq(binder.id))
        .into_tuple::<i32>()
        .all(txn)
        .await?
        .into_iter()
        .collect();
    let reserved: BTreeMap<i32, i32> = reserved_slots(txn, binder.id).await?.into_iter().collect();
    let mut taken: HashSet<i32> = occupied.iter().copied().collect();
    for (position, _) in placements {
        if let Some(position) = position {
            validate_slot(*position, binder.cover_slots, "position")?;
            if occupied.contains(position) {
                return Err(AppError::Conflict(format!(
                    "slot {position} is already filled"
                )));
            }
            taken.insert(*position);
        }
    }

    // The reserved slots per grid identity (ascending) and each placed card's grid — read
    // only when a position-less item could claim a reservation.
    let mut reserved_by_grid: HashMap<i32, VecDeque<i32>> = HashMap::new();
    let mut placed_grids: HashMap<i32, i32> = HashMap::new();
    if !reserved.is_empty() && placements.iter().any(|(position, _)| position.is_none()) {
        let mut ids: Vec<i32> = reserved.values().copied().collect();
        ids.extend(placements.iter().map(|(_, (card_id, _))| *card_id));
        ids.sort_unstable();
        ids.dedup();
        let grids = grid_ids(txn, &ids).await?;
        let grid = |id: i32| grids.get(&id).copied().unwrap_or(id);
        for (&position, &card_id) in &reserved {
            reserved_by_grid
                .entry(grid(card_id))
                .or_default()
                .push_back(position);
        }
        placed_grids = placements
            .iter()
            .map(|(_, (card_id, _))| (*card_id, grid(*card_id)))
            .collect();
    }

    let mut next_free = 0;
    let mut positions = Vec::with_capacity(placements.len());
    for (position, (card_id, _)) in placements {
        let position = match position {
            Some(position) => *position,
            None => {
                // A slot reserved for this printing's grid row, lowest first.
                let mut claimed = None;
                if let Some(grid) = placed_grids.get(card_id)
                    && let Some(queue) = reserved_by_grid.get_mut(grid)
                {
                    while let Some(slot) = queue.pop_front() {
                        if !taken.contains(&slot) {
                            claimed = Some(slot);
                            break;
                        }
                    }
                }
                match claimed {
                    Some(slot) => slot,
                    None => {
                        while taken.contains(&next_free) || reserved.contains_key(&next_free) {
                            next_free += 1;
                        }
                        if next_free >= MAX_BINDER_SLOTS {
                            return Err(AppError::Validation(format!(
                                "the binder is full ({MAX_BINDER_SLOTS} page slots, reserved \
                                 slots included; cover pockets are filled only by position)"
                            )));
                        }
                        next_free
                    }
                }
            }
        };
        taken.insert(position);
        positions.push(position);
    }

    let added = if binder.linked {
        cover_linked_placement(txn, binder, placements, add_to_collection).await?
    } else {
        0
    };

    // The reservations the copies land on end here.
    let landed: Vec<i32> = positions
        .iter()
        .copied()
        .filter(|p| reserved.contains_key(p))
        .collect();
    release_slots(txn, binder.id, &landed).await?;

    let created = now();
    let rows: Vec<binder_card::ActiveModel> = positions
        .iter()
        .zip(placements)
        .map(
            |(position, (_, (card_id, foil)))| binder_card::ActiveModel {
                binder_id: Set(binder.id),
                position: Set(*position),
                card_id: Set(*card_id),
                foil: Set(*foil),
                created_at: Set(created),
                ..Default::default()
            },
        )
        .collect();
    for chunk in rows.chunks(INSERT_CHUNK) {
        BinderCard::insert_many(chunk.to_vec()).exec(txn).await?;
    }
    Ok((positions, added))
}

/// Rows per multi-row statement (and ids per `IN (…)` read) — under SQLite's bind limit
/// with room to spare.
const INSERT_CHUNK: usize = 500;

/// `(card id → grid id)` for `ids` (a card whose row is gone is absent).
async fn grid_ids(txn: &DatabaseTransaction, ids: &[i32]) -> Result<HashMap<i32, i32>, AppError> {
    let mut grids = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(INSERT_CHUNK) {
        let rows: Vec<(i32, Option<i32>)> = Card::find()
            .select_only()
            .column(card::Column::Id)
            .column(card::Column::FoldedOntoId)
            .filter(card::Column::Id.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(txn)
            .await?;
        grids.extend(
            rows.into_iter()
                .map(|(id, folded)| (id, grid_id(id, folded))),
        );
    }
    Ok(grids)
}

/// The linked half of a placement: lock the caller's collection rows for the placed cards,
/// read owned + allocated through the transaction, and either refuse
/// ([`NOT_IN_COLLECTION`]) or add the uncovered copies through the collection's additive
/// engine. Returns the copies added.
async fn cover_linked_placement(
    txn: &DatabaseTransaction,
    binder: &binder::Model,
    placements: &[(Option<i32>, FinishKey)],
    add_to_collection: bool,
) -> Result<i64, AppError> {
    let mut placed: HashMap<FinishKey, i64> = HashMap::new();
    for (_, key) in placements {
        *placed.entry(*key).or_insert(0) += 1;
    }
    let card_ids: Vec<i32> = placed.keys().map(|(card_id, _)| *card_id).collect();

    lock_collection_rows(txn, binder.user_id, &binder.game, &card_ids).await?;
    let owned = owned_counts(txn, binder.user_id, &binder.game, &card_ids).await?;
    let allocated =
        allocated_counts(&allocated_rows(txn, binder.user_id, &binder.game, &card_ids).await?);

    // Uncovered copies per card, split by finish, in card-id order (the lock order).
    let mut uncovered: Vec<(i32, i64, i64)> = Vec::new();
    let mut by_card: HashMap<i32, (i64, i64)> = HashMap::new();
    for (key, count) in &placed {
        let short = uncovered_new_copies(
            allocated.get(key).copied().unwrap_or(0),
            owned.get(key).copied().unwrap_or(0),
            *count,
        );
        if short > 0 {
            let entry = by_card.entry(key.0).or_insert((0, 0));
            if key.1 {
                entry.1 += short;
            } else {
                entry.0 += short;
            }
        }
    }
    uncovered.extend(by_card.into_iter().map(|(id, (q, f))| (id, q, f)));
    uncovered.sort_unstable_by_key(|(id, ..)| *id);

    let total: i64 = uncovered.iter().map(|(_, q, f)| q + f).sum();
    if total == 0 {
        return Ok(0);
    }
    if !add_to_collection {
        return Err(AppError::CodedValidation {
            code: NOT_IN_COLLECTION,
            message: format!(
                "{total} of these copies {} not in your collection (or already in another \
                 linked binder) — set add_to_collection to add them",
                if total == 1 { "is" } else { "are" }
            ),
        });
    }
    for (card_id, quantity, foil_quantity) in uncovered {
        let delta = HoldingDelta {
            quantity: i32::try_from(quantity).unwrap_or(i32::MAX),
            foil_quantity: i32::try_from(foil_quantity).unwrap_or(i32::MAX),
        }
        .validate()?;
        apply_delta_in::<collection_item::Entity, _>(
            txn,
            binder.user_id,
            &binder.game,
            card_id,
            delta,
        )
        .await?;
    }
    Ok(total)
}

/// Remove card from binder
///
/// `DELETE /api/binders/{game}/{binder_id}/cards/{position}` -> empty one slot. Never touches
/// the collection (a linked copy simply stops being allocated). `404` for an empty slot.
#[utoipa::path(
    delete,
    path = "/api/binders/{game}/{binder_id}/cards/{position}",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
        ("position" = i32, Path, description = "The slot to empty: a 0-based page slot, or a cover pocket `-1..=-cover_slots`"),
    ),
    responses(
        (status = 200, description = "The binder after the removal.", body = BinderDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the binder is not the caller's, or the slot is empty."),
    ),
)]
pub async fn remove_binder_card(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id, position)): Path<(String, i32, i32)>,
) -> Result<Json<BinderDetail>, AppError> {
    require_game(&game)?;
    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    let deleted = BinderCard::delete_many()
        .filter(binder_card::Column::BinderId.eq(binder.id))
        .filter(binder_card::Column::Position.eq(position))
        .exec(&txn)
        .await?;
    if deleted.rows_affected == 0 {
        txn.rollback().await?;
        return Err(AppError::NotFound("slot is empty".to_string()));
    }
    txn.commit().await?;
    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?,
    ))
}

/// Move card in binder
///
/// `POST /api/binders/{game}/{binder_id}/cards/move` -> move the copy at `from` to `to`; when
/// `to` is filled the two copies swap. Either may be a page slot or one of the binder's cover
/// pockets (`-1..=-cover_slots`). One transaction. `404` for an empty `from`; `422` for a
/// position out of range (a cover pocket the binder doesn't have included) or `from == to`.
#[utoipa::path(
    post,
    path = "/api/binders/{game}/{binder_id}/cards/move",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    request_body = MoveBinderCardRequest,
    responses(
        (status = 200, description = "The binder after the move.", body = BinderDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the binder is not the caller's, or `from` is empty."),
        (status = 422, description = "A position out of range (a cover pocket the binder doesn't have included), or `from` equal to `to`."),
    ),
)]
pub async fn move_binder_card(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<MoveBinderCardRequest>,
) -> Result<Json<BinderDetail>, AppError> {
    require_game(&game)?;
    let from = validate_position(payload.from, "from")?;
    let to = validate_position(payload.to, "to")?;
    if from == to {
        return Err(AppError::Validation(
            "from and to must be different slots".to_string(),
        ));
    }
    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    // The per-binder cover bound, against the row read under the binder lock.
    let checked = validate_slot(from, binder.cover_slots, "from")
        .and_then(|_| validate_slot(to, binder.cover_slots, "to"));
    if let Err(error) = checked {
        txn.rollback().await?;
        return Err(error);
    }
    if let Err(error) = move_in(&txn, binder.id, from, to).await {
        txn.rollback().await?;
        return Err(error);
    }
    txn.commit().await?;
    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(
        binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?,
    ))
}

/// Where a swap parks its source for one statement. `i32::MIN` can never be a slot: page slots
/// are `0..MAX_BINDER_SLOTS` and cover pockets `-1..=-MAX_BINDER_COVER_SLOTS` (`-1` was the
/// parking spot before covers existed — it is now cover pocket 1).
const PARKED: i32 = i32::MIN;

/// Set the slot at `from` to `to` in `binder_id`, returning how many rows moved.
async fn set_position(
    txn: &DatabaseTransaction,
    binder_id: i32,
    from: i32,
    to: i32,
) -> Result<u64, AppError> {
    Ok(BinderCard::update_many()
        .col_expr(binder_card::Column::Position, Expr::value(to))
        .filter(binder_card::Column::BinderId.eq(binder_id))
        .filter(binder_card::Column::Position.eq(from))
        .exec(txn)
        .await?
        .rows_affected)
}

/// The move/swap on the binder's write transaction (a reservation on `to` is released). A
/// swap parks the source on [`PARKED`] so the unique `(binder_id, position)` index — checked
/// per statement on both backends — never sees two rows on one slot.
async fn move_in(
    txn: &DatabaseTransaction,
    binder_id: i32,
    from: i32,
    to: i32,
) -> Result<(), AppError> {
    let target_filled = BinderCard::find()
        .filter(binder_card::Column::BinderId.eq(binder_id))
        .filter(binder_card::Column::Position.eq(to))
        .one(txn)
        .await?
        .is_some();
    if target_filled {
        if set_position(txn, binder_id, from, PARKED).await? == 0 {
            return Err(AppError::NotFound("slot is empty".to_string()));
        }
        set_position(txn, binder_id, to, from).await?;
        set_position(txn, binder_id, PARKED, to).await?;
    } else if set_position(txn, binder_id, from, to).await? == 0 {
        return Err(AppError::NotFound("slot is empty".to_string()));
    }
    // A copy now fills `to`: a reservation there ends (`from` was filled, so it had none).
    release_slots(txn, binder_id, &[to]).await?;
    Ok(())
}
