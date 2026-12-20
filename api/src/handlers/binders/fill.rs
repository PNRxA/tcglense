//! Filling a linked binder's **reserved slots** from the collection
//! (`POST …/{binder_id}/reservations/fill`), and the dry run of it the owner's detail carries
//! (`summary.fillable_count`, `reserved[].fillable`).
//!
//! The cover is the import's, never a second definition: the collection's **free** copies are
//! [`import::inventory`] (owned − allocated across every linked binder; a held foil-★ shares
//! its base's grid row), covered by `Inventory::cover` (every gap's exact printing first, then
//! the grid-row fallback; each free copy used once). One gap per reservation, ascending
//! position, the regular finish asked first (a reservation stores none — the cover tries the
//! other). The real fill runs [`fillable_slots`] **locked** on its `begin_binder_write`
//! transaction (the held rows write-locked ascending, after the binder row) and writes the
//! covered gaps through the placement's own `cards::place_in` at each reservation's own
//! position — which releases the reservation and re-runs the linked cover check, which can't
//! refuse: it reads the same counts under the same locks. It **never** sets
//! `add_to_collection`: a fill places only copies the collection already has free, so it adds
//! nothing and pays no collection bump. The detail's count is the same function, unlocked.

use axum::{Json, extract::State};
use sea_orm::ConnectionTrait;

use crate::auth::extractor::WritableUser;
use crate::entities::{binder, binder_reservation, card};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::collection::grid_id;
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::allocation::FinishKey;
use super::cards::place_in;
use super::import::{Inventory, Want, inventory};
use super::read::{BinderViewer, binder_detail};
use super::reservations::reserved_with_cards;
use super::{FillBinderReservationsResponse, begin_binder_write, now};

/// The gaps the fill can cover: one per reservation whose card still resolves, `(position,
/// want)` in the rows' order (ascending position). An orphan — its card gone — is skipped and
/// keeps its slot.
pub(super) fn gaps_of(
    rows: &[(binder_reservation::Model, Option<card::Model>)],
) -> Vec<(i32, Want)> {
    rows.iter()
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
        .collect()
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
    require_game(&game)?;
    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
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
        Ok::<_, AppError>(place_in(&txn, &binder, &placements, false).await?.0)
    }
    .await;
    let positions = match outcome {
        // Nothing fillable: nothing written (not even the lock's `updated_at`).
        Ok(positions) if positions.is_empty() => {
            txn.rollback().await?;
            positions
        }
        Ok(positions) => {
            txn.commit().await?;
            positions
        }
        Err(error) => {
            txn.rollback().await?;
            return Err(error);
        }
    };
    let handle = crate::auth::username::handle_of(&user);
    let binder = binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?;
    Ok(Json(FillBinderReservationsResponse {
        filled: i64::try_from(positions.len()).unwrap_or(i64::MAX),
        remaining: binder.summary.reserved_count.unwrap_or(0),
        positions,
        binder,
    }))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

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

    #[test]
    fn nothing_held_fills_nothing() {
        assert!(plan_fill(&[(4, want(1, 1))], &mut Inventory::default()).is_empty());
    }
}
