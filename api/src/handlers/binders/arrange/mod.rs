//! Re-arranging a binder's **page order** in one request (`POST …/{binder_id}/arrange`): move
//! a block of pockets and close up behind it, shift everything after a slot, remove pockets
//! (optionally closing up), or compact. A binder's page slots are an ordered list of pockets,
//! each holding a card, a reserved gap or nothing; cards **and gaps** move together, and the
//! cover is never part of the order (a negative position anywhere is a `422`).
//!
//! Split by concern: the wire shapes ([`dto`]), the pure planner ([`plan`] — occupancy + op →
//! deletions and an old → new mapping, or the refusal) and the apply on the binder's write
//! transaction ([`apply`] — two-phase, ids kept). The handler here is the seam: the shape check
//! before the transaction, the occupancy read under [`begin_binder_write`]'s lock, and a plan
//! that changes nothing rolled back (not even the lock's `updated_at`). It never reads or
//! writes the collection: a removed card simply stops being allocated, as with
//! `DELETE …/cards/{position}`.

use axum::{Json, extract::State};
use sea_orm::DatabaseTransaction;

use crate::auth::extractor::WritableUser;
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::read::{BinderViewer, binder_detail};
use super::{MAX_BINDER_SLOTS, begin_binder_write, now};

mod apply;
mod dto;
mod plan;

pub use dto::{ArrangeBinderRequest, ArrangeBinderResponse};

use apply::{Applied, apply_plan, read_layout};
use plan::{Op, plan};

/// Arrange binder pages
///
/// `POST /api/binders/{game}/{binder_id}/arrange` -> one page-order operation, all or nothing,
/// on the binder's **page slots** (`0..1080`; the cover is not part of the order — move a cover
/// card with `…/cards/move`). Cards and reserved gaps move together (a gap is a list element,
/// never released by a move); a card keeps its identity wherever it goes.
///
/// - `move` — the pockets at `positions` (taken in ascending order; an empty one travels as
///   spacing) become one block starting at `to`; everything else between the block's old and
///   new place keeps its order and closes up, nothing outside that span moves (one position =
///   take the card out, close up, insert it at `to`).
/// - `shift` — every card and gap at `from` or later moves by `to - from`; leftward only into
///   empty slots (`409` naming the first slot in the way), rightward only within the binder
///   (`422` naming the overflow); nothing at or after `from` is a no-op.
/// - `remove` — empty the pockets at `positions`: a card is deleted (never touching the
///   collection), a gap cleared, an empty pocket ignored; with `close_up: true` the pockets
///   themselves go and everything after each moves back to close it.
/// - `compact` — every card and gap at `from` (default `0`) or later packs together, in order.
///
/// A plan that changes nothing writes nothing and answers `200` with zero counts.
#[utoipa::path(
    post,
    path = "/api/binders/{game}/{binder_id}/arrange",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    request_body = ArrangeBinderRequest,
    responses(
        (status = 200, description = "What moved, what was removed and cleared, and the binder.", body = ArrangeBinderResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the binder is not the caller's."),
        (status = 409, description = "A leftward shift would land on a filled or reserved slot."),
        (status = 422, description = "An unknown op or field, a position that is a cover pocket or out of range, an empty, oversized or repeated selection, `from` equal to `to`, or a move or shift that would run past the binder's last page slot."),
    ),
)]
pub async fn arrange_binder(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<ArrangeBinderRequest>,
) -> Result<Json<ArrangeBinderResponse>, AppError> {
    require_game(&game)?;
    let op = Op::from_request(payload, MAX_BINDER_SLOTS)?;

    let (txn, binder) = begin_binder_write(&state.db, user.id, &game, binder_id, now()).await?;
    let applied = match arrange_in(&txn, binder.id, &op).await {
        // Nothing to change: nothing written (not even the lock's `updated_at`).
        Ok(applied) if applied == Applied::default() => {
            txn.rollback().await?;
            applied
        }
        Ok(applied) => {
            txn.commit().await?;
            applied
        }
        Err(error) => {
            txn.rollback().await?;
            return Err(error);
        }
    };

    let handle = crate::auth::username::handle_of(&user);
    let binder = binder_detail(&state.db, &binder, handle, BinderViewer::Owner).await?;
    Ok(Json(ArrangeBinderResponse {
        moved: applied.moved,
        removed: applied.removed,
        cleared: applied.cleared,
        binder,
    }))
}

/// The arrange core on the binder's write transaction (after [`begin_binder_write`]): read the
/// page-slot occupancy under the lock, plan, and apply. A plan that changes nothing writes
/// nothing and answers zeros (the caller rolls back).
async fn arrange_in(
    txn: &DatabaseTransaction,
    binder_id: i32,
    op: &Op,
) -> Result<Applied, AppError> {
    let layout = read_layout(txn, binder_id).await?;
    let plan = plan(&layout.occupied(), op, MAX_BINDER_SLOTS)?;
    if plan.is_noop() {
        return Ok(Applied::default());
    }
    apply_plan(txn, binder_id, &layout, &plan).await
}

/// [`arrange_in`] from a request body, for the Postgres integration suite (which has no
/// session to drive the route with): the shape check, then the core on `txn`. Answers
/// `(moved, removed, cleared)`.
#[cfg(test)]
pub(crate) async fn arrange_request_in(
    txn: &DatabaseTransaction,
    binder_id: i32,
    request: ArrangeBinderRequest,
) -> Result<(i64, i64, i64), AppError> {
    let op = Op::from_request(request, MAX_BINDER_SLOTS)?;
    let applied = arrange_in(txn, binder_id, &op).await?;
    Ok((applied.moved, applied.removed, applied.cleared))
}
