//! Binder slot writes: place copies (all or nothing), remove one slot, move/swap one slot.
//! Each is one transaction opened by [`begin_binder_write`] (the binder row locked by a write
//! first); a linked placement also runs the [`allocation`](super::allocation) seam on it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use axum::{Json, extract::State};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, DatabaseConnection, DatabaseTransaction, EntityTrait, QueryFilter, QuerySelect,
    Set,
};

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
/// (`409` if filled; a reserved slot is taken, ending its reservation); absent = the first slot
/// reserved for that printing (a foil-★ takes its base's) — cover pockets first, in cover
/// order, then page slots ascending — else the lowest page slot neither filled nor reserved,
/// in request order (never an unreserved cover pocket). In a
/// **linked** binder each copy must be covered by the collection (the copies
/// already in the caller's linked binders count against it) — else `422` with code
/// `not_in_collection`, unless `add_to_collection: true`, which adds exactly the uncovered
/// copies to the collection in the same transaction (`added_to_collection`). A standalone
/// binder takes any card of the game and never touches the collection. `reserved_only: true`
/// lands every copy on a slot reserved for its printing (its grid row) or places nothing:
/// every item must be position-less (`422` otherwise), and an item with no still-unclaimed
/// reserved slot for it is a `422` with code `no_reserved_gap` — never the lowest free slot.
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
        (status = 422, description = "An empty or oversized batch, a position out of range (a cover pocket the binder doesn't have included) or repeated, the binder's page slots full, `add_to_collection` on a standalone binder, a `position` with `reserved_only`, (code `no_reserved_gap`) a `reserved_only` item with no reserved slot waiting for it, or (code `not_in_collection`) a linked placement the collection doesn't cover."),
    ),
)]
pub async fn place_binder_cards(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<PlaceBinderCardsRequest>,
) -> Result<Json<PlaceBinderCardsResponse>, AppError> {
    require_game(&game)?;
    let mode = PlaceMode {
        add_to_collection: payload.add_to_collection.unwrap_or(false),
        reserved_only: payload.reserved_only.unwrap_or(false),
    };
    let items = payload.items;
    check_batch(items.iter().map(|i| i.position), "place", "cards")?;
    check_reserved_only(mode, items.iter().map(|i| i.position))?;
    let resolved =
        resolve_cards(&state.db, &game, items.iter().map(|i| i.card_id.as_str())).await?;
    let mut placements: Vec<(Option<i32>, FinishKey)> = Vec::with_capacity(items.len());
    for item in &items {
        let card_id = resolved_card(&resolved, &item.card_id)?;
        placements.push((item.position, (card_id, item.foil.unwrap_or(false))));
    }

    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    let outcome = place_in(&txn, &binder, &placements, mode).await;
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

/// A batch's shape, checked before anything is read: 1–[`MAX_PLACE_ITEMS`] items (`verb`/`noun`
/// word the 422, e.g. "place … cards"), each explicit position in range and requested once.
/// Shared by the placement and the manual reserve.
pub(super) fn check_batch(
    positions: impl ExactSizeIterator<Item = Option<i32>>,
    verb: &str,
    noun: &str,
) -> Result<(), AppError> {
    if !(1..=MAX_PLACE_ITEMS).contains(&positions.len()) {
        return Err(AppError::Validation(format!(
            "{verb} between 1 and {MAX_PLACE_ITEMS} {noun} at a time"
        )));
    }
    let mut requested: HashSet<i32> = HashSet::new();
    for position in positions.flatten() {
        validate_position(position, "position")?;
        if !requested.insert(position) {
            return Err(AppError::Validation(format!(
                "position {position} is requested twice"
            )));
        }
    }
    Ok(())
}

/// Resolve external card ids to the catalog rows of `game` (`external id → cards.id`); an
/// id not in the map is unknown ([`resolved_card`]). Read before the binder is locked.
pub(super) async fn resolve_cards<'a>(
    db: &DatabaseConnection,
    game: &str,
    external_ids: impl Iterator<Item = &'a str>,
) -> Result<HashMap<String, i32>, AppError> {
    let external_ids: Vec<String> = external_ids
        .map(str::to_owned)
        .collect::<HashSet<String>>()
        .into_iter()
        .collect();
    Ok(Card::find()
        .select_only()
        .column(card::Column::ExternalId)
        .column(card::Column::Id)
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::ExternalId.is_in(external_ids))
        .into_tuple::<(String, i32)>()
        .all(db)
        .await?
        .into_iter()
        .collect())
}

/// One item's resolved `cards.id`, or the unknown-card `404`.
pub(super) fn resolved_card(
    resolved: &HashMap<String, i32>,
    external_id: &str,
) -> Result<i32, AppError> {
    resolved
        .get(external_id)
        .copied()
        .ok_or_else(|| AppError::NotFound(format!("card '{external_id}' not found")))
}

/// The stable `code` of a `reserved_only` placement with an item no reserved slot waits for
/// (the `422` body's `code`, a wire contract the SPA's "scan into the gaps" mode branches on).
pub(crate) const NO_RESERVED_GAP: &str = "no_reserved_gap";

/// How a placement assigns and covers its copies (both off = the plain placement).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlaceMode {
    /// Linked binders only: add the copies the collection can't cover instead of refusing
    /// with [`NOT_IN_COLLECTION`].
    pub add_to_collection: bool,
    /// Every copy must land on a slot reserved for its grid identity — no explicit position,
    /// no fallback to the lowest free page slot ([`NO_RESERVED_GAP`]).
    pub reserved_only: bool,
}

/// The shape check of a `reserved_only` placement, before anything is read: every item is
/// position-less (the reserved slot *is* the position). A no-op without the flag.
pub(crate) fn check_reserved_only(
    mode: PlaceMode,
    mut positions: impl Iterator<Item = Option<i32>>,
) -> Result<(), AppError> {
    if mode.reserved_only && positions.any(|position| position.is_some()) {
        return Err(AppError::Validation(
            "reserved_only places each copy on a slot reserved for it, so no item may carry a \
             position"
                .to_string(),
        ));
    }
    Ok(())
}

/// The filled positions of `binder_id`, read under the binder lock.
pub(super) async fn filled_positions(
    txn: &DatabaseTransaction,
    binder_id: i32,
) -> Result<BTreeSet<i32>, AppError> {
    Ok(BinderCard::find()
        .select_only()
        .column(binder_card::Column::Position)
        .filter(binder_card::Column::BinderId.eq(binder_id))
        .into_tuple::<i32>()
        .all(txn)
        .await?
        .into_iter()
        .collect())
}

/// The `409` for an explicit position on a filled slot.
pub(super) fn slot_filled(position: i32) -> AppError {
    AppError::Conflict(format!("slot {position} is already filled"))
}

/// The `422` for a binder with no slot left for a position-less item.
pub(super) fn binder_full() -> AppError {
    AppError::Validation(format!(
        "the binder is full ({MAX_BINDER_SLOTS} page slots, reserved slots included; cover \
         pockets are taken only by position)"
    ))
}

/// The placement's statements on the binder's write transaction: assign slots, run the
/// linked allocation (refusing, or adding the uncovered copies to the collection), release
/// the reservations the copies land on, insert. Returns the filled positions in request order
/// and the copies added to the collection.
///
/// Slot assignment: an explicit position must be one of this binder's slots — a page slot or
/// one of its `cover_slots` cover pockets, checked against the row read under the binder lock
/// (`422`) — and unfilled (`409`), and takes its slot whether reserved or not; a position-less
/// item takes the first still-unclaimed slot **reserved for its grid identity**
/// (`COALESCE(folded_onto_id, id)` of the placed card equal to the reserved card's — a foil-★
/// fills its base's gap) in [`display_order`] — a cover pocket reserved for it by hand
/// included, cover pockets first — else the lowest **page** slot neither filled nor reserved
/// (a binder whose free page slots are all reserved is full for it). A position-less item
/// never lands on an unreserved cover pocket: that scan starts at `0` and only counts up.
///
/// With `mode.reserved_only` there is no fallback: every item must be position-less
/// ([`check_reserved_only`], re-checked here) and claim a reserved slot, else nothing is placed
/// and the answer is the `422` [`NO_RESERVED_GAP`] (counting every item left without one).
pub(super) async fn place_in(
    txn: &DatabaseTransaction,
    binder: &binder::Model,
    placements: &[(Option<i32>, FinishKey)],
    mode: PlaceMode,
) -> Result<(Vec<i32>, i64), AppError> {
    let add_to_collection = mode.add_to_collection;
    check_reserved_only(mode, placements.iter().map(|(position, _)| *position))?;
    if add_to_collection && !binder.linked {
        return Err(AppError::Validation(
            "add_to_collection applies only to a binder linked to your collection".to_string(),
        ));
    }

    // Occupancy and reservations, read under the binder lock.
    let occupied = filled_positions(txn, binder.id).await?;
    let reserved: BTreeMap<i32, i32> = reserved_slots(txn, binder.id).await?.into_iter().collect();
    let mut taken: HashSet<i32> = occupied.iter().copied().collect();
    for (position, _) in placements {
        if let Some(position) = position {
            validate_slot(*position, binder.cover_slots, "position")?;
            if occupied.contains(position) {
                return Err(slot_filled(*position));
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
        // Display order, so a printing fills its gaps the way the binder reads: cover
        // pockets first in cover order (`-1`, `-2`, …), then page slots ascending.
        let mut in_display_order: Vec<(i32, i32)> =
            reserved.iter().map(|(&p, &c)| (p, c)).collect();
        in_display_order.sort_unstable_by_key(|&(position, _)| display_order(position));
        for (position, card_id) in in_display_order {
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
    let mut ungapped = 0usize;
    let mut positions = Vec::with_capacity(placements.len());
    for (position, (card_id, _)) in placements {
        let position = match position {
            Some(position) => *position,
            None => {
                // A slot reserved for this printing's grid row, in display order.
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
                    // No gap waits for it: refused below, once every item has been tried.
                    None if mode.reserved_only => {
                        ungapped += 1;
                        continue;
                    }
                    None => {
                        while taken.contains(&next_free) || reserved.contains_key(&next_free) {
                            next_free += 1;
                        }
                        if next_free >= MAX_BINDER_SLOTS {
                            return Err(binder_full());
                        }
                        next_free
                    }
                }
            }
        };
        taken.insert(position);
        positions.push(position);
    }
    if ungapped > 0 {
        return Err(AppError::CodedValidation {
            code: NO_RESERVED_GAP,
            message: if ungapped == 1 {
                "1 of these copies has no reserved slot waiting for it in this binder".to_string()
            } else {
                format!(
                    "{ungapped} of these copies have no reserved slot waiting for them in this binder"
                )
            },
        });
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

/// The sort key putting slots in the order a reader meets them: the cover's pockets first, in
/// cover order (`-1`, `-2`, …), then the page slots ascending.
pub(crate) fn display_order(position: i32) -> (bool, i32) {
    (position >= 0, position.saturating_abs())
}

/// Rows per multi-row statement (and ids per `IN (…)` read) — under SQLite's bind limit
/// with room to spare.
const INSERT_CHUNK: usize = 500;

/// `(card id → grid id)` for `ids` (a card whose row is gone is absent).
pub(super) async fn grid_ids(
    txn: &DatabaseTransaction,
    ids: &[i32],
) -> Result<HashMap<i32, i32>, AppError> {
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

#[cfg(test)]
mod tests {
    use super::display_order;

    #[test]
    fn display_order_is_the_cover_in_cover_order_then_the_pages_ascending() {
        let mut slots = vec![5, -2, 0, -12, -1, 1079, 3];
        slots.sort_unstable_by_key(|&p| display_order(p));
        assert_eq!(slots, [-1, -2, -12, 0, 3, 5, 1079]);
    }
}
