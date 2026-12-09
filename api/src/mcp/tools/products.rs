//! `search_products` / `get_product`: the catalog's sealed products, through the sealed
//! browse's and product page's cores ([`crate::handlers::catalog::product_page`],
//! [`crate::handlers::shared::load_product`], `product_components`,
//! `product_card_section_list`, `product_cards_page`) plus the precons that ship in a
//! product ([`crate::handlers::precons::precons_shipped_in`]). Read-only, over the public
//! catalog.
//!
//! The sealed wording rule (`docs/invariants.md` § "Sealed products and booster odds")
//! holds here as on the page: only `contains` cards are guaranteed contents; `exclusive` /
//! `booster` are a pull pool and `variable` "may be included"; card sections list distinct
//! cards with no quantities, so a section's count is `distinct_cards` and nothing here reads
//! as "the number of cards in the product". Every `get_product` answer carries [`NOTE`].
//!
//! `search_products` takes the sealed browse's `sort` / `dir` / `page`, and `get_product`
//! the product-cards route's `q` (as `query`), `sort` and `dir` — the REST params, passed
//! through to the same cores. A `query` narrows the section list too (as the page does), so
//! the sections, their `distinct_cards` and the paged cards all describe the matching cards.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::catalog::{
    ProductCardSectionsParams, ProductCardsParams, ProductListParams, product_card_section_list,
    product_cards_page, product_components, product_page,
};
use crate::handlers::precons::precons_shipped_in;
use crate::handlers::shared::{ProductResponse, load_product, product_response, set_name_map};

use super::super::dto::{CardLine, Links};
use super::holdings_list::SortDirection;
use super::{
    ToolContext, ToolFailure, check_len, check_range, input_schema, read_only, resolve_game,
    trimmed,
};

pub const SEARCH_NAME: &str = "search_products";
pub const GET_NAME: &str = "get_product";
/// Longest `query`, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 200;
/// Longest `set` code, in characters.
pub const MAX_SET_CHARS: usize = 20;
/// Longest `type`, in characters.
pub const MAX_TYPE_CHARS: usize = 100;
/// Longest `product_id` / `component`, in characters.
pub const MAX_ID_CHARS: usize = 200;
/// Results when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 10;
/// Most results one search returns.
pub const MAX_LIMIT: u8 = 25;
/// Highest search `page` accepted.
pub const MAX_SEARCH_PAGE: u32 = 1_000;
/// Longest `get_product` card `query`, in characters (after trimming) — the shared
/// search-grammar cap ([`super::MAX_SEARCH_SYNTAX_CHARS`]).
pub const MAX_CARD_QUERY_CHARS: usize = super::MAX_SEARCH_SYNTAX_CHARS;
/// Cards per `get_product` page.
pub const CARD_PAGE_SIZE: u64 = 100;
/// Highest `page` accepted (a million cards — far past any product).
pub const MAX_CARD_PAGE: u32 = 10_000;
/// The rule every `get_product` answer restates: what the card sections do and do not mean.
pub const NOTE: &str = "Only `contains` cards are guaranteed in every copy. `exclusive` and \
     `booster` cards are the pool its boosters can open and `variable` cards may be included \
     — they are not contents. Card sections list each distinct card once, with no \
     quantities (`distinct_cards` is not a count of cards in the box); for a deck product \
     use get_precon (see `precons`) for exact counts.";

/// How `search_products` orders its results (the sealed browse's `sort` keys).
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "lowercase")]
pub enum ProductSortArg {
    /// By name, A–Z (the default).
    Name,
    /// By market price, priciest first.
    Price,
    /// By release date, newest first.
    Released,
}

impl ProductSortArg {
    fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Price => "price",
            Self::Released => "released",
        }
    }
}

/// How `get_product` orders a page of cards (the shared card-list `sort` keys).
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "lowercase")]
pub enum ProductCardSort {
    Name,
    /// Collector number.
    Number,
    /// Rarest first.
    Rarity,
    /// Mana value.
    Cmc,
    /// Priciest first (USD, the foil price when a card has no regular one).
    Price,
    /// Newest printing first.
    Released,
    /// Most played on EDHREC first.
    Edhrec,
}

impl ProductCardSort {
    fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Number => "number",
            Self::Rarity => "rarity",
            Self::Cmc => "cmc",
            Self::Price => "price",
            Self::Released => "released",
            Self::Edhrec => "edhrec",
        }
    }
}

/// A sort direction's REST spelling.
fn dir_key(dir: SortDirection) -> &'static str {
    match dir {
        SortDirection::Asc => "asc",
        SortDirection::Desc => "desc",
    }
}

/// Which card section of a product `get_product` pages.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum ProductSection {
    /// Guaranteed in every copy (the default).
    #[default]
    Contains,
    /// Booster pulls exclusive to this product's booster family.
    Exclusive,
    /// The shared booster pull pool.
    Booster,
    /// May be included (randomised inserts).
    Variable,
}

impl ProductSection {
    fn as_str(self) -> &'static str {
        match self {
            Self::Contains => "contains",
            Self::Exclusive => "exclusive",
            Self::Booster => "booster",
            Self::Variable => "variable",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchProductsInput {
    /// Words in the product's name (every word must appear, in any order), e.g.
    /// "collector booster". Omit to list every product.
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub query: Option<String>,
    /// Only products from this set code, e.g. "dsk".
    #[schemars(length(max = 20))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set: Option<String>,
    /// Only products of this type, exactly as a result's `product_type` reads, e.g.
    /// "collector_display". The get_catalog_info tool lists every valid type.
    #[schemars(length(max = 100))]
    #[serde(default, rename = "type")]
    #[schemars(with = "String")]
    pub product_type: Option<String>,
    /// Order: "name" (default, A–Z), "price" (priciest first) or "released" (newest first).
    #[serde(default)]
    #[schemars(with = "ProductSortArg")]
    pub sort: Option<ProductSortArg>,
    /// "asc" or "desc"; default is the sort's natural direction.
    #[serde(default)]
    #[schemars(with = "SortDirection")]
    pub dir: Option<SortDirection>,
    /// Most products to return (1–25, default 10).
    #[schemars(range(min = 1, max = 25))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page of `limit` products (1-based, default 1); `has_more` says whether to ask
    /// for the next.
    #[schemars(range(min = 1, max = MAX_SEARCH_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetProductInput {
    /// The product's `id`, as returned by search_products.
    #[schemars(length(min = 1, max = 200))]
    pub product_id: String,
    /// Which card section to page: "contains", "exclusive", "booster" or "variable" — see
    /// `sections` for the ones this product has. Omitted = "contains", or with `component`
    /// every section of that component.
    #[serde(default)]
    #[schemars(with = "ProductSection")]
    pub section: Option<ProductSection>,
    /// Restrict the page to the cards packed in one unlisted box component — a `component`
    /// value from `sections`. Without `section` the page covers the whole component (each
    /// card's `membership` says how certain it is).
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub component: Option<String>,
    /// Search syntax narrowing the product's cards — the same grammar as search_cards'
    /// filter, e.g. "r:mythic", "t:creature c:g", "lightning" (name words). The sections
    /// and their `distinct_cards` then describe only the matching cards.
    #[schemars(length(max = MAX_CARD_QUERY_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub query: Option<String>,
    /// Order of the page's cards: "name", "number", "rarity", "cmc", "price", "released" or
    /// "edhrec". Default: the product's own order (guaranteed cards first, then by set
    /// number). With no `section`, it orders the cards within each section.
    #[serde(default)]
    #[schemars(with = "ProductCardSort")]
    pub sort: Option<ProductCardSort>,
    /// "asc" or "desc" for `sort`; default is the sort's natural direction (e.g. priciest
    /// first for "price").
    #[serde(default)]
    #[schemars(with = "SortDirection")]
    pub dir: Option<SortDirection>,
    /// Which page of 100 cards (default 1).
    #[schemars(range(min = 1, max = 10000))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// One sealed product, as the product tools report it.
#[derive(Debug, Serialize)]
pub struct ProductSummary {
    /// get_product's `product_id`.
    pub id: String,
    pub name: String,
    pub set_code: String,
    pub set_name: Option<String>,
    pub product_type: String,
    pub released_at: Option<String>,
    /// The product's market price, USD, as a decimal string.
    pub usd: Option<String>,
    /// An absolute link to the product's page on the site.
    pub url: String,
}

impl ProductSummary {
    pub(super) fn new(links: &Links, game: &str, product: ProductResponse) -> Self {
        Self {
            url: links.product_page(game, &product.id),
            id: product.id,
            name: product.name,
            set_code: product.set_code,
            set_name: product.set_name,
            product_type: product.product_type,
            released_at: product.released_at,
            usd: product.prices.usd,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SearchProductsOutput {
    pub products: Vec<ProductSummary>,
    pub page: u64,
    /// How many products match in all.
    pub total: u64,
    /// Whether more matched than were returned.
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct GetProductOutput {
    pub product: ProductSummary,
    /// What is in the box, as line items ("6 × Play Booster Pack").
    pub components: Vec<ComponentLine>,
    /// The preconstructed decks this product ships (exact decklists: get_precon).
    pub precons: Vec<ShippedPrecon>,
    /// The product's card sections, in display order.
    pub sections: Vec<SectionLine>,
    /// One page of the requested section's cards.
    pub cards: CardPage,
    /// What the card sections mean — read it before describing contents.
    pub note: &'static str,
}

/// One line item of a product's composition.
#[derive(Debug, Serialize)]
pub struct ComponentLine {
    /// "sealed" (a pack/box), "deck", "card" (a fixed promo) or "other".
    pub kind: String,
    pub name: String,
    /// How many of this piece the product holds.
    pub quantity: u32,
    /// The piece's own product id, when it is sold on its own (get_product).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_id: Option<String>,
    /// The card the piece is, for a fixed promo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
}

/// A precon that ships in the product.
#[derive(Debug, Serialize)]
pub struct ShippedPrecon {
    /// get_precon's `slug`.
    pub slug: String,
    pub name: String,
    /// Copies in the deck proper.
    pub card_count: i32,
}

/// One card section of a product.
#[derive(Debug, Serialize)]
pub struct SectionLine {
    /// "contains", "exclusive", "booster" or "variable" (get_product's `section`).
    pub key: String,
    /// How many **distinct** cards the section lists — not a count of cards in the box.
    pub distinct_cards: u64,
    /// The unlisted box component the section's cards are packed in (get_product's
    /// `component`), or `null`.
    pub component: Option<String>,
    /// Every card arrived through a sub-product sold on its own (see `components`).
    pub inherited: bool,
}

/// A page of a product's cards.
#[derive(Debug, Serialize)]
pub struct CardPage {
    /// The section paged; `null` for a whole component (`component` without `section`).
    pub section: Option<ProductSection>,
    pub component: Option<String>,
    /// The card `query` applied, if any.
    pub query: Option<String>,
    pub page: u64,
    /// How many **distinct** cards the paged section or component lists (matching `query`)
    /// — not a count of cards in the box.
    pub distinct_cards: u64,
    pub has_more: bool,
    pub items: Vec<ProductCardLine>,
}

/// One distinct card of a product section (no quantity: sections carry none).
#[derive(Debug, Serialize)]
pub struct ProductCardLine {
    #[serde(flatten)]
    pub card: CardLine,
    /// "contains", "booster" or "variable" — the card's strongest membership.
    pub membership: String,
    /// The card appears in this product only as a foil.
    pub foil_only: bool,
    /// A booster pull no other booster family of the set can open.
    pub exclusive: bool,
}

pub fn search_tool() -> Tool {
    Tool::new(
        SEARCH_NAME,
        "Search the catalog's sealed products (booster boxes and packs, bundles, Commander \
         decks, Secret Lair drops, …) by name words, set code and/or product type \
         (get_catalog_info lists the types). Every filter is optional. Order with `sort` \
         (\"name\" A–Z by default, \"price\" priciest first, \"released\" newest first) \
         and `dir`; `total` is the exact match count, and while `has_more` is true the next \
         `page` has more. Use a result's `id` with get_product to see what is in it.",
        input_schema::<SearchProductsInput>(),
    )
    .with_title("Search products")
    .with_annotations(read_only("Search products"))
}

pub fn get_tool() -> Tool {
    Tool::new(
        GET_NAME,
        "Read one sealed product: what is in the box (`components`), the preconstructed decks \
         it ships (`precons`), its card sections and one page of 100 cards from one section (default \
         `contains`) or one `component` (all its sections unless `section` is given). \
         Narrow the cards with `query` (search syntax, e.g. \"r:mythic\", \"t:creature\") and \
         order them with `sort` / `dir` (e.g. `sort: \"price\"` for the priciest first); \
         `page` walks the rest while `has_more` is true. Only `contains` cards are guaranteed in every copy; `exclusive` and `booster` cards \
         are the pool its boosters can open and `variable` cards may be included — never \
         describe those as contents. A section lists each distinct card once with no \
         quantities, so `distinct_cards` is not how many cards the box holds; for a deck \
         product, get_precon on its `precons` gives exact counts. A card's `id` is the \
         `card_id` the other tools take; search_cards or list_printings give its links.",
        input_schema::<GetProductInput>(),
    )
    .with_title("Get product")
    .with_annotations(read_only("Get product"))
}

/// Validate a search before it runs: an out-of-range call is refused whole.
fn search_params(input: &SearchProductsInput) -> Result<ProductListParams, ToolFailure> {
    let query = trimmed(input.query.as_deref());
    let set = trimmed(input.set.as_deref());
    let product_type = trimmed(input.product_type.as_deref());
    if let Some(query) = query {
        check_len("query", query, MAX_QUERY_CHARS)?;
    }
    if let Some(set) = set {
        check_len("set", set, MAX_SET_CHARS)?;
    }
    if let Some(product_type) = product_type {
        check_len("type", product_type, MAX_TYPE_CHARS)?;
    }
    let limit = check_range("limit", input.limit.unwrap_or(DEFAULT_LIMIT), MAX_LIMIT)?;
    let page = check_range("page", input.page.unwrap_or(1), MAX_SEARCH_PAGE)?;
    Ok(ProductListParams {
        page: Some(u64::from(page)),
        page_size: Some(u64::from(limit)),
        q: query.map(str::to_string),
        set: set.map(str::to_string),
        type_filter: product_type.map(str::to_string),
        sort: input.sort.map(|sort| sort.key().to_string()),
        dir: input.dir.map(|dir| dir_key(dir).to_string()),
    })
}

pub async fn search(
    ctx: &ToolContext<'_>,
    input: SearchProductsInput,
) -> Result<SearchProductsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let params = search_params(&input)?;
    let page = product_page(ctx.state, &game, &params).await?;
    Ok(SearchProductsOutput {
        products: page
            .data
            .into_iter()
            .map(|product| ProductSummary::new(ctx.links, &game, product))
            .collect(),
        page: page.page,
        total: page.total,
        has_more: page.has_more,
    })
}

pub async fn get(
    ctx: &ToolContext<'_>,
    input: GetProductInput,
) -> Result<GetProductOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let product_id = input.product_id.trim();
    if product_id.is_empty() {
        return Err(ToolFailure::new("product_id must not be empty"));
    }
    check_len("product_id", product_id, MAX_ID_CHARS)?;
    let component = trimmed(input.component.as_deref()).map(str::to_string);
    if let Some(component) = &component {
        check_len("component", component, MAX_ID_CHARS)?;
    }
    let page = check_range("page", input.page.unwrap_or(1), MAX_CARD_PAGE)?;
    let query = trimmed(input.query.as_deref()).map(str::to_string);
    if let Some(query) = &query {
        check_len("query", query, MAX_CARD_QUERY_CHARS)?;
    }
    if input.dir.is_some() && input.sort.is_none() {
        return Err(ToolFailure::new("`dir` applies only with `sort`"));
    }
    // A component alone pages the whole component (as REST's `?component=` does); the
    // product alone pages its guaranteed contents.
    let section = match (input.section, &component) {
        (Some(section), _) => Some(section),
        (None, Some(_)) => None,
        (None, None) => Some(ProductSection::Contains),
    };

    let product = load_product(ctx.state, &game, product_id).await?;
    let components = product_components(ctx.state, &game, &product)
        .await?
        .into_iter()
        .map(|component| ComponentLine {
            kind: component.kind,
            name: component.name,
            quantity: component.quantity,
            product_id: component.product.map(|p| p.id),
            card_id: component.card.map(|c| c.id),
        })
        .collect();
    let precons = precons_shipped_in(ctx.state, &game, product.id)
        .await?
        .into_iter()
        .map(|precon| ShippedPrecon {
            slug: precon.slug,
            name: precon.name,
            card_count: precon.card_count,
        })
        .collect();
    let sections = product_card_section_list(
        ctx.state,
        &game,
        &product,
        &ProductCardSectionsParams { q: query.clone() },
    )
    .await?
    .into_iter()
    .map(|section| SectionLine {
        key: section.key,
        distinct_cards: section.total,
        component: section.component,
        inherited: section.inherited,
    })
    .collect();
    let cards = product_cards_page(
        ctx.state,
        &game,
        &product,
        &ProductCardsParams {
            page: Some(u64::from(page)),
            page_size: Some(CARD_PAGE_SIZE),
            section: section.map(|s| s.as_str().to_string()),
            component: component.clone(),
            q: query.clone(),
            sort: input.sort.map(|sort| sort.key().to_string()),
            dir: input.dir.map(|dir| dir_key(dir).to_string()),
        },
    )
    .await?;

    let names = set_name_map(ctx.state, &game).await?;
    let summary = ProductSummary::new(ctx.links, &game, product_response(product, &names));
    Ok(GetProductOutput {
        product: summary,
        components,
        precons,
        sections,
        cards: CardPage {
            section,
            component,
            query,
            page: cards.page,
            distinct_cards: cards.total,
            has_more: cards.has_more,
            items: cards
                .data
                .into_iter()
                .map(|entry| ProductCardLine {
                    card: CardLine::from(entry.card),
                    membership: entry.membership,
                    foil_only: entry.foil,
                    exclusive: entry.exclusive,
                })
                .collect(),
        },
        note: NOTE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_caps_refuse_the_whole_call() {
        let input = |set: Option<&str>, limit| SearchProductsInput {
            query: None,
            set: set.map(str::to_string),
            product_type: None,
            sort: None,
            dir: None,
            limit,
            page: None,
            game: None,
        };
        assert!(search_params(&input(None, Some(0))).is_err());
        assert!(search_params(&input(None, Some(26))).is_err());
        assert!(search_params(&input(Some(&"x".repeat(21)), None)).is_err());
        let params = search_params(&input(Some(" dmb "), Some(3))).expect("valid");
        assert_eq!(params.set.as_deref(), Some("dmb"));
        assert_eq!(params.page_size, Some(3));
        assert_eq!(params.page, Some(1));
        assert_eq!((params.sort, params.dir), (None, None));
    }

    #[test]
    fn search_passes_sort_direction_and_page_through() {
        let input = |sort, dir, page| SearchProductsInput {
            query: None,
            set: None,
            product_type: None,
            sort,
            dir,
            limit: None,
            page,
            game: None,
        };
        let params = search_params(&input(
            Some(ProductSortArg::Price),
            Some(SortDirection::Asc),
            Some(4),
        ))
        .expect("valid");
        assert_eq!(params.sort.as_deref(), Some("price"));
        assert_eq!(params.dir.as_deref(), Some("asc"));
        assert_eq!(params.page, Some(4));
        for page in [0, MAX_SEARCH_PAGE + 1] {
            assert!(
                search_params(&input(None, None, Some(page))).is_err(),
                "{page}"
            );
        }
        assert!(search_params(&input(None, None, Some(MAX_SEARCH_PAGE))).is_ok());
    }

    #[test]
    fn the_note_keeps_the_sealed_wording_rule() {
        assert!(NOTE.contains("Only `contains` cards are guaranteed"));
        assert!(NOTE.contains("no quantities"));
    }
}
