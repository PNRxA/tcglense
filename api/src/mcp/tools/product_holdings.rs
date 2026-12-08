//! `get_product_holdings` / `list_product_holdings`: the caller's sealed-product holdings
//! on the collection and the wish list — the sealed twins of `get_holdings`, through the
//! shared product-holding engine's per-surface cores (`collection::owned_product_counts` /
//! `wishlist::wanted_product_counts`, the `POST …/products/owned` and `…/products/counts`
//! reads; `owned_products_page` / `wanted_products_page` and `owned_product_summary` /
//! `wanted_product_summary`, the `GET …/products` and `…/products/summary` reads).
//!
//! The sealed wording rule (`docs/invariants.md` § "Sealed products and booster odds")
//! holds: a sealed-product holding counts sealed copies of the product, never the cards
//! inside it, so every count here is named and noted as copies ([`NOTE`]).
//!
//! `list_product_holdings` with a `handle` reads another player's **public** list instead,
//! through the public routes' own cores (`public_products_for` /
//! `public_product_summary_for` and their wish-list twins — `GET /api/u/{handle}/{game}/
//! products{,/summary}` and `…/wishlist/{game}/products{,/summary}`), each gated on that
//! list's own visibility flag: an unknown handle and a private list are one not-found.

use std::collections::HashSet;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::shared::ProductHoldingListParams;
use crate::handlers::sharing::public::{
    public_product_summary_for, public_products_for, public_wishlist_product_summary_for,
    public_wishlist_products_for,
};
use crate::handlers::{collection, wishlist};

use super::super::dto::Counts;
use super::adjust::HoldingList;
use super::products::{MAX_ID_CHARS, MAX_QUERY_CHARS, MAX_SET_CHARS, ProductSummary};
use super::public_profile::{PublicSurface, not_public, public_handle};
use super::{ToolContext, ToolFailure, check_len, input_schema, read_only, resolve_game, trimmed};

pub const GET_NAME: &str = "get_product_holdings";
pub const LIST_NAME: &str = "list_product_holdings";
/// Most product ids in one `get_product_holdings` call (as `get_holdings`' card ids).
pub const MAX_PRODUCT_IDS: usize = 100;
/// Products per page when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 10;
/// Most products one `list_product_holdings` page returns.
pub const MAX_LIMIT: u8 = 25;
/// Highest `page` accepted.
pub const MAX_PAGE: u32 = 10_000;
/// What every count these tools (and `add_products` / `remove_products`) report means.
pub const NOTE: &str = "Counts are sealed copies of each product, never the cards inside it; \
     holding a product does not hold its cards (get_holdings reads cards).";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetProductHoldingsInput {
    /// Sealed product `id`s (from search_products or get_product), 1–100.
    #[schemars(length(min = 1, max = 100), inner(length(min = 1, max = 200)))]
    pub product_ids: Vec<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetProductHoldingsOutput {
    pub holdings: Vec<ProductHoldings>,
    /// What the counts mean.
    pub note: &'static str,
}

/// One product's sealed copies on each list.
#[derive(Debug, Serialize)]
pub struct ProductHoldings {
    pub product_id: String,
    pub collection: Counts,
    pub wishlist: Counts,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListProductHoldingsInput {
    /// Which list to read: "collection" (default) or "wishlist".
    #[serde(default)]
    #[schemars(with = "HoldingList")]
    pub list: Option<HoldingList>,
    /// Words in the product's name (every word must appear, in any order), e.g.
    /// "collector booster". Omit for every held product.
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub query: Option<String>,
    /// Only products from this set code, e.g. "dsk".
    #[schemars(length(max = 20))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set: Option<String>,
    /// Products per page (1–25, default 10).
    #[schemars(range(min = 1, max = 25))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page (1-based, default 1), most recently changed first.
    #[schemars(range(min = 1, max = 10000))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Another player's public handle (e.g. "alice-0001"): read their **public** collection
    /// or wish list instead of the user's own. Omit for the user's own.
    #[schemars(length(max = 25))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListProductHoldingsOutput {
    pub list: HoldingList,
    /// This page's held products, most recently changed first.
    pub products: Vec<HeldProduct>,
    pub page: u64,
    /// How many held products match the filters in all.
    pub total: u64,
    /// Whether a later page has more.
    pub has_more: bool,
    /// The whole list's sealed products (unfiltered).
    pub summary: ProductListSummary,
    /// What the counts mean.
    pub note: &'static str,
}

/// One held sealed product and its counts on the list.
#[derive(Debug, Serialize)]
pub struct HeldProduct {
    pub product: ProductSummary,
    /// Regular sealed copies.
    pub quantity: i32,
    /// Foil sealed copies.
    pub foil_quantity: i32,
}

/// The list's sealed products as a whole.
#[derive(Debug, Serialize)]
pub struct ProductListSummary {
    /// How many different products the list holds.
    pub unique_products: i64,
    /// Sealed copies held, regular + foil — not a count of cards.
    pub total_products: i64,
    /// Market value of those copies, USD, as a decimal string (`null` if none is priced).
    pub total_value_usd: Option<String>,
}

pub fn get_tool() -> Tool {
    Tool::new(
        GET_NAME,
        "How many sealed copies of each product (booster box, bundle, Commander deck, …) the \
         user has in their collection and on their wish list, split into regular and foil. \
         These count sealed products, never the cards inside them — a held product's cards \
         are not in get_holdings. A product that is not held — or an unknown id — reads as \
         zero.",
        input_schema::<GetProductHoldingsInput>(),
    )
    .with_title("Get product holdings")
    .with_annotations(read_only("Get product holdings"))
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "List the sealed products on the user's collection (default) or wish list, most \
         recently changed first, with each product's regular and foil sealed-copy counts, \
         optionally narrowed by name words (`query`) and set code; plus the whole list's \
         summary (`unique_products`, `total_products` — sealed copies, not cards — and \
         `total_value_usd`). These count sealed products, never the cards inside them. Use \
         `page` for more. With `handle` (another player's public handle, e.g. \
         \"alice-0001\") it reads that player's public collection or wish list instead — \
         only a list they made public; an unknown handle and a list they keep private \
         answer the same not-found.",
        input_schema::<ListProductHoldingsInput>(),
    )
    .with_title("List product holdings")
    .with_annotations(read_only("List product holdings"))
}

pub async fn get(
    ctx: &ToolContext<'_>,
    input: GetProductHoldingsInput,
) -> Result<GetProductHoldingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    if input.product_ids.is_empty() || input.product_ids.len() > MAX_PRODUCT_IDS {
        return Err(ToolFailure::new(format!(
            "product_ids must contain between 1 and {MAX_PRODUCT_IDS} entries"
        )));
    }
    // Deduplicated, in the order given; every id checked before anything is read.
    let mut seen = HashSet::new();
    let mut ids = Vec::with_capacity(input.product_ids.len());
    for id in &input.product_ids {
        let id = id.trim();
        check_len("product_id", id, MAX_ID_CHARS)?;
        if !id.is_empty() && seen.insert(id.to_string()) {
            ids.push(id.to_string());
        }
    }

    let user_id = ctx.principal.user.id;
    let owned = collection::owned_product_counts(ctx.state, user_id, &game, ids.clone()).await?;
    let wanted = wishlist::wanted_product_counts(ctx.state, user_id, &game, ids.clone()).await?;

    let holdings = ids
        .into_iter()
        .map(|product_id| ProductHoldings {
            collection: owned
                .data
                .get(&product_id)
                .map(Counts::from)
                .unwrap_or_default(),
            wishlist: wanted
                .data
                .get(&product_id)
                .map(Counts::from)
                .unwrap_or_default(),
            product_id,
        })
        .collect();
    Ok(GetProductHoldingsOutput {
        holdings,
        note: NOTE,
    })
}

/// Validate a list call before it runs: an out-of-range call is refused whole.
fn list_params(input: &ListProductHoldingsInput) -> Result<ProductHoldingListParams, ToolFailure> {
    let query = trimmed(input.query.as_deref());
    let set = trimmed(input.set.as_deref());
    if let Some(query) = query {
        check_len("query", query, MAX_QUERY_CHARS)?;
    }
    if let Some(set) = set {
        check_len("set", set, MAX_SET_CHARS)?;
    }
    let limit = input.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(ToolFailure::new(format!(
            "limit must be between 1 and {MAX_LIMIT}"
        )));
    }
    let page = input.page.unwrap_or(1);
    if !(1..=MAX_PAGE).contains(&page) {
        return Err(ToolFailure::new(format!(
            "page must be between 1 and {MAX_PAGE}"
        )));
    }
    Ok(ProductHoldingListParams {
        page: Some(u64::from(page)),
        page_size: Some(u64::from(limit)),
        // Set codes are stored lower-case (the catalog search folds them the same way).
        set: set.map(str::to_lowercase),
        name: query.map(str::to_string),
    })
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListProductHoldingsInput,
) -> Result<ListProductHoldingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let list = input.list.unwrap_or_default();
    let params = list_params(&input)?;
    let handle = public_handle(input.handle.as_deref())?;

    let user_id = ctx.principal.user.id;
    let (page, summary) = match (handle, list) {
        (None, HoldingList::Collection) => (
            collection::owned_products_page(ctx.state, user_id, &game, params).await?,
            collection::owned_product_summary(ctx.state, user_id, &game).await?,
        ),
        (None, HoldingList::Wishlist) => (
            wishlist::wanted_products_page(ctx.state, user_id, &game, params).await?,
            wishlist::wanted_product_summary(ctx.state, user_id, &game).await?,
        ),
        // Another player's public list, through the public routes' own cores (each gated on
        // that list's own visibility flag).
        (Some(handle), HoldingList::Collection) => {
            let hidden = || not_public(handle, &game, PublicSurface::Collection);
            (
                public_products_for(ctx.state, handle, &game, params)
                    .await
                    .map_err(hidden())?,
                public_product_summary_for(ctx.state, handle, &game)
                    .await
                    .map_err(hidden())?,
            )
        }
        (Some(handle), HoldingList::Wishlist) => {
            let hidden = || not_public(handle, &game, PublicSurface::Wishlist);
            (
                public_wishlist_products_for(ctx.state, handle, &game, params)
                    .await
                    .map_err(hidden())?,
                public_wishlist_product_summary_for(ctx.state, handle, &game)
                    .await
                    .map_err(hidden())?,
            )
        }
    };

    Ok(ListProductHoldingsOutput {
        list,
        products: page
            .data
            .into_iter()
            .map(|entry| HeldProduct {
                product: ProductSummary::new(ctx.links, &game, entry.product),
                quantity: entry.quantity,
                foil_quantity: entry.foil_quantity,
            })
            .collect(),
        page: page.page,
        total: page.total,
        has_more: page.has_more,
        summary: ProductListSummary {
            unique_products: summary.unique_products,
            total_products: summary.total_products,
            total_value_usd: summary.total_value_usd,
        },
        note: NOTE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(
        query: Option<&str>,
        set: Option<&str>,
        limit: Option<u8>,
        page: Option<u32>,
    ) -> ListProductHoldingsInput {
        ListProductHoldingsInput {
            list: None,
            query: query.map(str::to_string),
            set: set.map(str::to_string),
            limit,
            page,
            handle: None,
            game: None,
        }
    }

    #[test]
    fn list_caps_refuse_the_whole_call() {
        assert!(list_params(&input(None, None, Some(0), None)).is_err());
        assert!(list_params(&input(None, None, Some(26), None)).is_err());
        assert!(list_params(&input(None, None, None, Some(0))).is_err());
        assert!(list_params(&input(None, None, None, Some(10_001))).is_err());
        assert!(list_params(&input(Some(&"q".repeat(201)), None, None, None)).is_err());
        assert!(list_params(&input(None, Some(&"s".repeat(21)), None, None)).is_err());

        let params =
            list_params(&input(Some(" box "), Some(" DMB "), Some(3), Some(2))).expect("valid");
        assert_eq!(params.name.as_deref(), Some("box"));
        assert_eq!(params.set.as_deref(), Some("dmb"));
        assert_eq!((params.page, params.page_size), (Some(2), Some(3)));

        // Blank filters count as absent; the defaults apply.
        let params = list_params(&input(Some("  "), Some(""), None, None)).expect("valid");
        assert!(params.name.is_none() && params.set.is_none());
        assert_eq!(
            (params.page, params.page_size),
            (Some(1), Some(u64::from(DEFAULT_LIMIT)))
        );
    }

    #[test]
    fn the_note_says_copies_never_cards() {
        assert!(NOTE.contains("sealed copies"));
        assert!(NOTE.contains("never the cards inside"));
    }
}
