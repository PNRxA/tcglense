//! Authenticated, per-user wish-list endpoints.
//!
//! A wish list records how many copies of each card **and sealed product** a signed-in
//! user wants to buy, per game (`/api/wishlist/{game}/...`) — the collection's "want"
//! twin, with the same holding shape (`(user, game, card) -> { quantity, foil_quantity }`,
//! both-zero deletes the row) but its own `wishlist_items` table, so a card can be owned
//! and wanted independently. Sealed products live in their own `wishlist_product_items`
//! table under `/api/wishlist/{game}/products...`; the collection has an independent
//! product-holdings table and matching route family. Every route requires a valid access
//! token (via
//! [`AuthUser`](crate::auth::extractor::AuthUser)) and is wired into the router's
//! `private` group, so responses are `Cache-Control: no-store` — per-user data must
//! never be shared-cached.
//!
//! Card and product ids in the path are the provider's **external** id (the same id the
//! public catalog exposes); each is resolved to the internal `cards.id`/`products.id`
//! before storage, so a wish-list row survives a catalog re-import. Rows are always
//! scoped by `user.id` from the token, so one user can never read or mutate another's
//! wish list.
//!
//! The handlers are split across submodules by concern — [`read`] (list / summary /
//! wanted-count reads), [`sets`] (per-set landing + by-drop), [`write`] (the
//! wanted-count upsert and its additive `adjust` twin), [`products`] (the sealed-product wants), [`breakdown`] (the
//! collection breakdown's twin, issue #680), [`export`] (the `.txt` search export),
//! [`buy_list`] (the shopping-list rows behind "Buy all", issue #292 — the one read with no
//! collection twin: you don't buy what you own) and [`trade`] (the trade matcher: this wish
//! list against a friend's public collection, and theirs against the caller's collection) — mirroring `handlers::collection` minus its
//! import/sync (a wish list has nothing to import) and its price-history analytics. The
//! card wire DTOs and params are the collection's own, reused from
//! [`crate::handlers::shared::holdings`] so the wish list needs no new generated TS
//! types; on this side of the API their "owned" fields simply read as "wanted". Sealed
//! products use the shared [`crate::handlers::shared::product_holdings`] engine and its
//! `ProductHoldingEntry` / `ProductHoldingSummary` DTOs. Browse-grid badges are fed by a
//! batch wanted-counts lookup (`POST .../products/counts`) that reuses the shared counts
//! DTOs.

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::entities::prelude::WishlistItem;
use crate::entities::wishlist_item;
use crate::error::AppError;
use crate::state::AppState;

mod breakdown;
mod buy_list;
mod export;
mod products;
mod read;
mod sets;
mod trade;
mod write;

#[cfg(test)]
mod tests;

pub use breakdown::wishlist_breakdown;
pub use buy_list::wishlist_buy_list;
pub(crate) use buy_list::wishlist_buy_list_for;
pub use export::export_wishlist_cards;
pub use products::{
    get_wishlist_product_entry, list_wishlist_product_sets, list_wishlist_products,
    set_wishlist_product_entry, wishlist_product_counts, wishlist_product_summary,
};
pub use read::{get_wishlist_entry, list_wishlist, wishlist_counts, wishlist_summary};
pub use sets::{wishlist_set_drops, wishlist_set_subtypes, wishlist_sets};
pub use trade::wishlist_trade;
pub use write::{adjust_wishlist_entry, set_wishlist_entry};

// The `user_id`-parameterised read cores, reused by the public sharing handlers
// (`crate::handlers::sharing::public`) so a public wish-list read shares the exact
// query/shaping logic — only how `user_id` is resolved differs (issue #493). The wish-list
// twins of the `collection::owned_*` cores.
pub(crate) use products::{
    wanted_product_counts, wanted_product_sets, wanted_product_summary, wanted_products_page,
};
pub(crate) use read::{summary, wanted_counts_map, wanted_list_page};
pub(crate) use sets::{wanted_drop_page, wanted_sets, wanted_subtype_page};
// The card export's statement, split out as the core the MCP `export_holdings` tool pages.
pub(crate) use export::wishlist_cards_export_statement;

// The breakdown's extractor-free core (the cached JSON body the route serves), reused by the
// MCP `get_holdings_analysis` tool so it rides the same analytics cache.
pub(crate) use breakdown::breakdown_body;

// The `#[utoipa::path]`-generated route metadata structs, re-exported so
// `crate::openapi::ApiDoc` can name them at `crate::handlers::wishlist::__path_<fn>`
// (see the note in `crate::handlers::catalog`).
pub use breakdown::__path_wishlist_breakdown;
pub use buy_list::__path_wishlist_buy_list;
pub use export::__path_export_wishlist_cards;
pub use products::{
    __path_get_wishlist_product_entry, __path_list_wishlist_product_sets,
    __path_list_wishlist_products, __path_set_wishlist_product_entry,
    __path_wishlist_product_counts, __path_wishlist_product_summary,
};
pub use read::{
    __path_get_wishlist_entry, __path_list_wishlist, __path_wishlist_counts,
    __path_wishlist_summary,
};
pub use sets::{__path_wishlist_set_drops, __path_wishlist_set_subtypes, __path_wishlist_sets};
pub use trade::__path_wishlist_trade;
pub use write::{__path_adjust_wishlist_entry, __path_set_wishlist_entry};

/// The user's wish-list row for a card, if any. Shared by the get/set entry handlers.
async fn find_row(
    state: &AppState,
    user_id: i32,
    game: &str,
    card_id: i32,
) -> Result<Option<wishlist_item::Model>, AppError> {
    Ok(WishlistItem::find()
        .filter(wishlist_item::Column::UserId.eq(user_id))
        .filter(wishlist_item::Column::Game.eq(game))
        .filter(wishlist_item::Column::CardId.eq(card_id))
        .one(&state.db)
        .await?)
}
