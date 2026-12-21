//! The gaps' **shopping list** (`GET …/{binder_id}/reservations/buy-list`): a binder's gaps to
//! buy ([`super::gaps_to_buy`]) as the shared `BuyList` rows a store's bulk-entry page takes —
//! the third fold-shaped reader of `handlers::shared::buy_list` (after the deck and precon
//! shortfalls), built through its `card_row_from_model` + `cap_rows`, never a forked shape.

use axum::{Json, extract::State};
use sea_orm::ConnectionTrait;

use crate::auth::extractor::AuthUser;
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::{
    BuyList, build_buy_list, cap_rows, card_row_from_model, require_game,
};
use crate::state::AppState;

use super::super::load_binder;
use super::{GapsToBuy, gaps_to_buy};

/// Binder gaps as bulk-buy rows
///
/// `GET /api/binders/{game}/{binder_id}/reservations/buy-list` -> the binder's **gaps to buy**
/// as the rows a store's bulk-entry page takes (the wish list's `BuyList` shape): every
/// reserved slot whose card still exists, one row per reserved printing with its number of
/// gaps as `quantity` (`foil_quantity` is always `0` — a gap has no finish), in the order the
/// binder reads (cover pockets first, then page slots). In a **linked** binder the gaps your
/// collection can fill right now (those with a `fill_copy` on the detail) are left out — fill
/// them instead; a standalone binder never reads the collection, so all its gaps are listed.
/// Never any sealed products. Capped at 500 rows, `truncated` + `total_cards` say what was cut.
#[utoipa::path(
    get,
    path = "/api/binders/{game}/{binder_id}/reservations/buy-list",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("binder_id" = i32, Path, description = "Binder id"),
    ),
    responses(
        (status = 200, description = "The gaps to buy as bulk-buy rows (at most 500); `products` is always empty.", body = BuyList),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, or the binder is not the caller's."),
    ),
)]
pub async fn binder_gaps_buy_list(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, binder_id)): Path<(String, i32)>,
) -> Result<Json<BuyList>, AppError> {
    Ok(Json(
        binder_gaps_buy_list_for(&state.db, user.id, &game, binder_id).await?,
    ))
}

/// The core behind [`binder_gaps_buy_list`], for an in-process caller (an MCP tool): prove
/// the binder is `user_id`'s (`404` otherwise), read its gaps to buy, shape them. Read-only;
/// every read goes through `conn`.
pub(crate) async fn binder_gaps_buy_list_for<C: ConnectionTrait>(
    conn: &C,
    user_id: i32,
    game: &str,
    binder_id: i32,
) -> Result<BuyList, AppError> {
    require_game(game)?;
    let binder = load_binder(conn, user_id, game, binder_id).await?;
    Ok(buy_list_of(&gaps_to_buy(conn, &binder).await?))
}

/// Gaps to buy as bulk-buy rows: each printing's gap count as regular copies, capped at the
/// buy-list row cap, never any sealed products.
pub(crate) fn buy_list_of(gaps: &GapsToBuy) -> BuyList {
    let cards = gaps
        .cards
        .iter()
        // A binder holds at most ~1,100 slots, so the count always fits; saturate regardless.
        .map(|gap| card_row_from_model(&gap.card, i32::try_from(gap.copies).unwrap_or(i32::MAX), 0))
        .collect();
    let (cards, total) = cap_rows(cards);
    build_buy_list(cards, total, Vec::new(), 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::binders::gaps::GapCard;
    use crate::test_support::card_model;

    #[test]
    fn each_printing_is_one_row_of_regular_copies() {
        let gaps = GapsToBuy {
            cards: vec![
                GapCard {
                    card: card_model(9),
                    copies: 2,
                },
                GapCard {
                    card: card_model(7),
                    copies: 1,
                },
            ],
            skipped_fillable: 4,
        };
        let list = buy_list_of(&gaps);
        let rows: Vec<(String, i32, i32)> = list
            .cards
            .iter()
            .map(|row| (row.card_id.clone(), row.quantity, row.foil_quantity))
            .collect();
        assert_eq!(
            rows,
            [
                (card_model(9).external_id, 2, 0),
                (card_model(7).external_id, 1, 0)
            ]
        );
        assert_eq!((list.total_cards, list.total_products), (2, 0));
        assert!(list.products.is_empty());
        assert!(!list.truncated);
    }
}
