//! Filling a linked binder's **reserved slots** from the collection
//! (`POST …/{binder_id}/reservations/fill`), and the dry run of it the owner's detail carries
//! (`summary.fillable_count`, `reserved[].fill_copy`).
//!
//! A gap is any `binder_reservations` row — one an import left or one reserved by hand
//! (`reservations::reserve_binder_slots`); both store the card's grid row, so the fill reads
//! them alike. A standalone binder may hold reservations too (by hand), but never reads the
//! collection: its fill is a `422` and its dry run empty.
//!
//! The cover is the import's, never a second definition: the collection's **free** copies are
//! [`import::inventory`] (owned − allocated across every linked binder; a held foil-★ shares
//! its base's grid row), covered by `Inventory::cover` (every gap's exact printing first, then
//! the grid-row fallback; each free copy used once). One gap per reservation — a reserved
//! **cover pocket** is a gap like any other — in the binder's display order (the cover's
//! pockets first in cover order, then the page slots ascending), the regular finish asked first (a reservation stores none — the cover tries the
//! other). The real fill runs [`fillable_slots`] **locked** on its `begin_binder_write`
//! transaction (the held rows write-locked ascending, after the binder row) and writes the
//! covered gaps through the placement's own `cards::place_in` at each reservation's own
//! position (a cover pocket included — `place_in` checks it against the locked row's
//! `cover_slots`) — which releases the reservation and re-runs the linked cover check, which
//! can't refuse: it reads the same counts under the same locks. It **never** sets
//! `add_to_collection`: a fill places only copies the collection already has free, so it adds
//! nothing and pays no collection bump. The detail's count is the same function, unlocked.

use std::collections::HashMap;

use axum::{Json, extract::State};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect, TransactionTrait,
};

use crate::auth::extractor::WritableUser;
use crate::entities::prelude::Card;
use crate::entities::{binder, binder_reservation, card};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::collection::grid_id;
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::allocation::FinishKey;
use super::cards::{PlaceMode, display_order, place_in};
use super::import::{Inventory, Want, inventory};
use super::read::{BinderViewer, binder_detail};
use super::reservations::reserved_with_cards;
use super::{BinderFillCopy, FillBinderReservationsResponse, begin_binder_write, now};

/// Card ids per `IN (…)` read, well under SQLite's bind limit.
const IDS_PER_READ: usize = 500;

/// The gaps the fill can cover: one per reservation whose card still resolves, `(position,
/// want)` in [`display_order`] — a reserved cover pocket first, in cover order (`-1`, `-2`,
/// …), then the page slots ascending — so when free copies are scarcer than one printing's
/// gaps, the ones a reader meets first get them (the real fill and the detail's dry run alike).
/// An orphan — its card gone — is skipped and keeps its slot.
pub(super) fn gaps_of(
    rows: &[(binder_reservation::Model, Option<card::Model>)],
) -> Vec<(i32, Want)> {
    let mut gaps: Vec<(i32, Want)> = rows
        .iter()
        .filter_map(|(slot, card)| {
            card.as_ref().map(|c| {
                (
                    slot.position,
                    Want {
                        card_id: c.id,
                        grid_id: grid_id(c.id, c.folded_onto_id),
                        foil: false,
                    },
                )
            })
        })
        .collect();
    gaps.sort_by_key(|&(position, _)| display_order(position));
    gaps
}

/// Cover `gaps` from `stock`: the `(position, copy)` of every gap that gets a free copy, in
/// gap order. Pure — the cover is `Inventory::cover`.
pub(super) fn plan_fill(gaps: &[(i32, Want)], stock: &mut Inventory) -> Vec<(i32, FinishKey)> {
    let wants: Vec<Want> = gaps.iter().map(|(_, want)| *want).collect();
    gaps.iter()
        .zip(stock.cover(&wants))
        .filter_map(|((position, _), copy)| copy.map(|key| (*position, key)))
        .collect()
}

/// What filling `binder`'s `gaps` from the collection would place right now. A standalone
/// binder (it never reads the collection) or no gaps → nothing, no query. `lock` as
/// [`inventory`]: `true` on the real fill's transaction, `false` for the detail's dry run.
pub(super) async fn fillable_slots<C: ConnectionTrait>(
    conn: &C,
    binder: &binder::Model,
    gaps: &[(i32, Want)],
    lock: bool,
) -> Result<Vec<(i32, FinishKey)>, AppError> {
    if !binder.linked || gaps.is_empty() {
        return Ok(Vec::new());
    }
    let wants: Vec<Want> = gaps.iter().map(|(_, want)| *want).collect();
    let mut stock = inventory(conn, binder.user_id, &binder.game, &wants, lock).await?;
    Ok(plan_fill(gaps, &mut stock))
}

/// The detail's dry run: the copy the fill would place in each of `rows`' gaps right now,
/// keyed by position, as the wire names it (the printing's external id — the planner's key is
/// the internal one; a grid-row fallback, a held ★ for its base, is looked up). Unlocked.
pub(super) async fn fill_copies<C: ConnectionTrait>(
    conn: &C,
    binder: &binder::Model,
    rows: &[(binder_reservation::Model, Option<card::Model>)],
) -> Result<HashMap<i32, BinderFillCopy>, AppError> {
    let fills = fillable_slots(conn, binder, &gaps_of(rows), false).await?;
    // The gaps' own cards name most copies; only a fallback printing needs a query.
    let mut external: HashMap<i32, String> = rows
        .iter()
        .filter_map(|(_, card)| card.as_ref().map(|c| (c.id, c.external_id.clone())))
        .collect();
    let unknown: Vec<i32> = fills
        .iter()
        .map(|(_, (card_id, _))| *card_id)
        .filter(|id| !external.contains_key(id))
        .collect();
    for chunk in unknown.chunks(IDS_PER_READ) {
        let found: Vec<(i32, String)> = Card::find()
            .select_only()
            .column(card::Column::Id)
            .column(card::Column::ExternalId)
            .filter(card::Column::Id.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(conn)
            .await?;
        external.extend(found);
    }
    Ok(fills
        .into_iter()
        .filter_map(|(position, (card_id, foil))| {
            external.get(&card_id).map(|external_id| {
                (
                    position,
                    BinderFillCopy {
                        card_id: external_id.clone(),
                        foil,
                    },
                )
            })
        })
        .collect())
}

/// Fill reserved slots from collection
///
/// `POST /api/binders/{game}/{binder_id}/reservations/fill` -> place, into each reserved slot
/// of a **linked** binder, a copy the collection has **free** (owned and not already in one
/// of the caller's linked binders; a held foil-★ fills its base's gap, either finish). The
/// rest stay reserved. Nothing is added to or removed from the collection. One transaction;
/// nothing fillable is a `200` with `filled: 0` (nothing written). The owner's binder detail
/// reports the same count beforehand (`summary.fillable_count`).
#[utoipa::path(
    post,
    path = "/api/binders/{game}/{binder_id}/reservations/fill",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    responses(
        (status = 200, description = "The slots filled, the reserved slots left, and the binder.", body = FillBinderReservationsResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the binder is not the caller's."),
        (status = 422, description = "A standalone binder (it never reads your collection)."),
    ),
)]
pub async fn fill_binder_reservations(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
) -> Result<Json<FillBinderReservationsResponse>, AppError> {
    let (binder, positions) = fill_reservations_on(&state.db, user.id, &game, binder_id).await?;
    let handle = crate::auth::username::handle_of(&user);
    let binder = binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?;
    Ok(Json(FillBinderReservationsResponse {
        filled: i64::try_from(positions.len()).unwrap_or(i64::MAX),
        remaining: binder.summary.reserved_count.unwrap_or(0),
        positions,
        binder,
    }))
}

/// The body of [`fill_binder_reservations`] up to its answer, for an in-process caller too
/// (the MCP `fill_binder_gaps`): prove the binder is `user_id`'s and lock it
/// ([`begin_binder_write`] on `db`), refuse a standalone binder (`422`), fill every gap the
/// collection's free copies cover, and commit — or roll back when nothing was fillable or on
/// an error. Returns the binder row and the positions filled, in display order. On the pool
/// this is the route's own transaction; on an MCP preview's open transaction it is a
/// savepoint under it (the preview discards the outer one). Adds nothing to the collection,
/// so there is no side effect for the caller to pay.
pub(crate) async fn fill_reservations_on<C: TransactionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
    binder_id: i32,
) -> Result<(binder::Model, Vec<i32>), AppError> {
    require_game(game)?;
    let (txn, binder) = begin_binder_write(db, user_id, game, binder_id, now()).await?;
    if !binder.linked {
        txn.rollback().await?;
        return Err(AppError::Validation(
            "a standalone binder never reads your collection, so its reserved slots can't be \
             filled from it"
                .to_string(),
        ));
    }
    let outcome = async {
        let rows = reserved_with_cards(&txn, binder.id).await?;
        let fills = fillable_slots(&txn, &binder, &gaps_of(&rows), true).await?;
        if fills.is_empty() {
            return Ok(Vec::new());
        }
        let placements: Vec<(Option<i32>, FinishKey)> = fills
            .iter()
            .map(|(position, key)| (Some(*position), *key))
            .collect();
        Ok::<_, AppError>(
            place_in(&txn, &binder, &placements, PlaceMode::default())
                .await?
                .0,
        )
    }
    .await;
    match outcome {
        // Nothing fillable: nothing written (not even the lock's `updated_at`).
        Ok(positions) if positions.is_empty() => {
            txn.rollback().await?;
            Ok((binder, positions))
        }
        Ok(positions) => {
            txn.commit().await?;
            Ok((binder, positions))
        }
        Err(error) => {
            txn.rollback().await?;
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::card_model;

    fn want(card_id: i32, grid_id: i32) -> Want {
        Want {
            card_id,
            grid_id,
            foil: false,
        }
    }

    #[test]
    fn a_fill_covers_gaps_in_position_order_from_free_copies_only() {
        // Gaps at 0 (card 1), 3 (card 2), 7 (card 3, base of the held ★ 50), 9 (card 2 again).
        let gaps = [
            (0, want(1, 1)),
            (3, want(2, 2)),
            (7, want(3, 3)),
            (9, want(2, 2)),
        ];
        // Card 1 owned once but already in a linked binder; card 2 owned once in foil; the ★
        // owned once regular.
        let mut stock = Inventory::new(
            &[(1, 1), (2, 2), (50, 3)],
            &HashMap::from([((1, false), 1), ((2, true), 1), ((50, false), 1)]),
            &HashMap::from([((1, false), 1)]),
        );
        assert_eq!(
            plan_fill(&gaps, &mut stock),
            [(3, (2, true)), (7, (50, false))]
        );
    }

    #[test]
    fn an_exact_printing_beats_an_earlier_gaps_fallback() {
        // Gap 0 waits for base 1, gap 1 for its ★ 50 (one grid row); only the ★ is held.
        let gaps = [(0, want(1, 1)), (1, want(50, 1))];
        let mut stock = Inventory::new(
            &[(50, 1)],
            &HashMap::from([((50, true), 1)]),
            &HashMap::new(),
        );
        assert_eq!(plan_fill(&gaps, &mut stock), [(1, (50, true))]);
    }

    fn reservation(position: i32, card_id: i32) -> binder_reservation::Model {
        binder_reservation::Model {
            id: position + 1,
            binder_id: 1,
            position,
            card_id,
            created_at: chrono::DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn two_gaps_for_one_printing_take_the_regular_copy_first_then_the_foil() {
        let rows = [
            (reservation(0, 7), Some(card_model(7))),
            (reservation(1, 7), Some(card_model(7))),
        ];
        let mut stock = Inventory::new(
            &[(7, 7)],
            &HashMap::from([((7, false), 1), ((7, true), 1)]),
            &HashMap::new(),
        );
        assert_eq!(
            plan_fill(&gaps_of(&rows), &mut stock),
            [(0, (7, false)), (1, (7, true))]
        );
    }

    #[test]
    fn an_orphaned_reservation_is_no_gap() {
        // The reservation at 3 lost its catalog row; only 5 is a gap.
        let rows = [
            (reservation(3, 99), None),
            (reservation(5, 7), Some(card_model(7))),
        ];
        let gaps = gaps_of(&rows);
        assert_eq!(
            gaps.iter()
                .map(|(position, _)| *position)
                .collect::<Vec<_>>(),
            [5]
        );
        assert_eq!(gaps[0].1.card_id, 7);
    }

    #[test]
    fn gaps_run_in_display_order_cover_first_in_cover_order_then_the_pages() {
        // Rows arrive by ascending position; scarce copies must go to the gaps a reader meets
        // first: -1, -3 (the cover, in cover order), then 0, 2.
        let rows = [
            (reservation(-3, 7), Some(card_model(7))),
            (reservation(-1, 7), Some(card_model(7))),
            (reservation(0, 7), Some(card_model(7))),
            (reservation(2, 7), Some(card_model(7))),
        ];
        let gaps = gaps_of(&rows);
        assert_eq!(
            gaps.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
            [-1, -3, 0, 2]
        );
        let mut stock = Inventory::new(
            &[(7, 7)],
            &HashMap::from([((7, false), 3)]),
            &HashMap::new(),
        );
        assert_eq!(
            plan_fill(&gaps, &mut stock),
            [(-1, (7, false)), (-3, (7, false)), (0, (7, false))]
        );
    }

    #[test]
    fn nothing_held_fills_nothing() {
        assert!(plan_fill(&[(4, want(1, 1))], &mut Inventory::default()).is_empty());
    }
}
