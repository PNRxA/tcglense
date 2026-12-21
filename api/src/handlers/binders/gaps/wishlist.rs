//! Adding a binder's gaps to the **wish list** (`POST …/{binder_id}/reservations/wishlist`):
//! for each printing with gaps to buy ([`super::gaps_to_buy`]), the wish list is raised to want
//! **at least** that many copies of it — regular and foil together — the shortfall added as
//! regular copies. Idempotent: a second call finds every printing already wanted and adds
//! nothing. The binder itself is only read (its `updated_at` never moves).
//!
//! The writes are the wish list's own additive engine (`holdings_adjust::apply_delta_in` on
//! `wishlist_items`), all on one transaction, cards in ascending internal id (the lock order of
//! every multi-row holdings writer), and the wish-list write's side effect is the adjust
//! route's: `bump_surface_holdings(Wishlist, …)` after commit, only when a copy was added.
//!
//! **Concurrency.** "Raise to at least" reads before it writes, so the core serialises itself:
//! its first statement takes the per-account lock (`auth::refresh::lock_user_session_state`, a
//! no-op write on the user row — a Postgres row lock, SQLite's writer lock), so two of these
//! calls for one user — a double click, two binders sharing a printing — run one after the
//! other and the second sees the first's rows, even for a printing with no wish-list row yet.
//! It then write-locks the wish-list rows it will read (`lock_holding_rows`, ascending), so an
//! ordinary wish-list write (the PUT, the adjust, an import — they don't take the account lock)
//! can't slip between the read and the write of an existing row. What remains: such an
//! ordinary write *creating* a row for one of these printings concurrently isn't excluded —
//! both commit and the wish list ends wanting more than the gaps, never fewer (the adjust is
//! additive, so no write is ever lost).

use std::collections::HashMap;

use axum::{Json, extract::State};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect, TransactionTrait,
};

use crate::analytics_cache::HoldingsSurface;
use crate::auth::extractor::WritableUser;
use crate::auth::refresh::lock_user_session_state;
use crate::entities::prelude::WishlistItem;
use crate::entities::wishlist_item;
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::holdings_adjust::{apply_delta_in, lock_holding_rows};
use crate::handlers::shared::{HoldingDelta, require_game};
use crate::state::AppState;

use super::super::{BinderGapsToWishlistResponse, load_binder};
use super::gaps_to_buy;

/// Card ids per `IN (…)` read, well under SQLite's bind limit.
const IDS_PER_READ: usize = 500;

/// Add binder gaps to wish list
///
/// `POST /api/binders/{game}/{binder_id}/reservations/wishlist` -> make the wish list want
/// every **gap to buy** of the binder: each reserved slot whose card still exists — minus, in
/// a **linked** binder, the gaps the collection can fill right now (fill those instead). Per
/// reserved printing the wish list is raised to want **at least** its number of gaps (regular
/// and foil wanted copies together); only the shortfall is added, as regular copies — so
/// calling it again adds nothing. One transaction; nothing to add is a `200` with
/// `added: 0` (nothing written). The binder is not changed.
#[utoipa::path(
    post,
    path = "/api/binders/{game}/{binder_id}/reservations/wishlist",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    responses(
        (status = 200, description = "What was added to the wish list, what it already wanted, and the gaps left out as fillable.", body = BinderGapsToWishlistResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the binder is not the caller's."),
    ),
)]
pub async fn add_binder_gaps_to_wishlist(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, binder_id)): Path<(String, i32)>,
) -> Result<Json<BinderGapsToWishlistResponse>, AppError> {
    Ok(Json(
        add_gaps_to_wishlist(&state, user.id, &game, binder_id).await?,
    ))
}

/// The real write: [`add_gaps_to_wishlist_in`] on its own transaction (committed only when a
/// copy was added, else rolled back), then the wish-list write's side effect. The core behind
/// [`add_binder_gaps_to_wishlist`], for an in-process caller's real call.
pub(crate) async fn add_gaps_to_wishlist(
    state: &AppState,
    user_id: i32,
    game: &str,
    binder_id: i32,
) -> Result<BinderGapsToWishlistResponse, AppError> {
    require_game(game)?;
    let txn = state.db.begin().await?;
    let outcome = match add_gaps_to_wishlist_in(&txn, user_id, game, binder_id).await {
        Ok(outcome) => outcome,
        Err(error) => {
            txn.rollback().await?;
            return Err(error);
        }
    };
    if outcome.added == 0 {
        // Nothing to add: nothing written (the account lock's no-op write included).
        txn.rollback().await?;
        return Ok(outcome);
    }
    txn.commit().await?;
    // The wish list changed through the adjust engine: pay its side effect, as the wish list's
    // own `…/adjust` does.
    state
        .analytics_cache
        .bump_surface_holdings(HoldingsSurface::Wishlist, user_id, game)
        .await;
    Ok(outcome)
}

/// The statements of [`add_gaps_to_wishlist`] on a caller's open transaction, **without** a
/// commit and without the side effect — the caller commits (or, for an MCP preview, rolls
/// back) and owes `bump_surface_holdings(Wishlist, …)` when `added > 0`. Every read and write
/// goes through `conn`. A foreign/unknown binder is the `404`; an `Err` after a write means
/// the caller must roll back.
pub(crate) async fn add_gaps_to_wishlist_in<C: ConnectionTrait>(
    conn: &C,
    user_id: i32,
    game: &str,
    binder_id: i32,
) -> Result<BinderGapsToWishlistResponse, AppError> {
    require_game(game)?;
    // The per-account lock first (module docs), so the reads below are this call's alone.
    if !lock_user_session_state(conn, user_id).await? {
        return Err(AppError::Unauthorized("user no longer exists".to_string()));
    }
    let binder = load_binder(conn, user_id, game, binder_id).await?;
    let gaps = gaps_to_buy(conn, &binder).await?;

    // The gaps per reserved printing, in the lock order (ascending internal card id).
    let mut needs: Vec<(i32, i64)> = gaps
        .cards
        .iter()
        .map(|gap| (gap.card.id, gap.copies))
        .collect();
    needs.sort_unstable_by_key(|(card_id, _)| *card_id);
    let card_ids: Vec<i32> = needs.iter().map(|(card_id, _)| *card_id).collect();

    lock_holding_rows::<wishlist_item::Entity, _>(conn, user_id, game, &card_ids).await?;
    let wanted = wanted_counts(conn, user_id, game, &card_ids).await?;

    let mut response = BinderGapsToWishlistResponse {
        added: 0,
        cards_added: 0,
        already_wanted: 0,
        skipped_fillable: gaps.skipped_fillable,
    };
    for (card_id, need) in needs {
        let (covered, short) = shortfall(need, wanted.get(&card_id).copied().unwrap_or(0));
        response.already_wanted += covered;
        if short == 0 {
            continue;
        }
        let delta = HoldingDelta {
            quantity: i32::try_from(short).unwrap_or(i32::MAX),
            foil_quantity: 0,
        }
        .validate()?;
        apply_delta_in::<wishlist_item::Entity, _>(conn, user_id, game, card_id, delta).await?;
        response.added += short;
        response.cards_added += 1;
    }
    Ok(response)
}

/// For a printing with `need` gaps to buy and `wanted` copies already on the wish list (any
/// finish): `(gaps already covered, copies to add)`. Pure.
pub(crate) fn shortfall(need: i64, wanted: i64) -> (i64, i64) {
    let covered = need.min(wanted.max(0));
    (covered, need - covered)
}

/// The wish list's wanted copies (regular + foil) per card for `card_ids` (absent = none).
async fn wanted_counts<C: ConnectionTrait>(
    conn: &C,
    user_id: i32,
    game: &str,
    card_ids: &[i32],
) -> Result<HashMap<i32, i64>, AppError> {
    let mut wanted = HashMap::with_capacity(card_ids.len());
    for chunk in card_ids.chunks(IDS_PER_READ) {
        let rows: Vec<(i32, i32, i32)> = WishlistItem::find()
            .select_only()
            .column(wishlist_item::Column::CardId)
            .column(wishlist_item::Column::Quantity)
            .column(wishlist_item::Column::FoilQuantity)
            .filter(wishlist_item::Column::UserId.eq(user_id))
            .filter(wishlist_item::Column::Game.eq(game))
            .filter(wishlist_item::Column::CardId.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(conn)
            .await?;
        wanted.extend(
            rows.into_iter()
                .map(|(card_id, q, f)| (card_id, i64::from(q) + i64::from(f))),
        );
    }
    Ok(wanted)
}

#[cfg(test)]
mod tests {
    use super::shortfall;

    #[test]
    fn the_wish_list_is_raised_to_at_least_the_gaps() {
        // Nothing wanted: every gap is added.
        assert_eq!(shortfall(3, 0), (0, 3));
        // Partly wanted (regular and foil already summed): only the rest.
        assert_eq!(shortfall(3, 1), (1, 2));
        // Wanted as many or more: nothing added, every gap covered.
        assert_eq!(shortfall(3, 3), (3, 0));
        assert_eq!(shortfall(2, 9), (2, 0));
    }
}
