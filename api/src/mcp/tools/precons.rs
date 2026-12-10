//! `search_precons` / `get_precon`: the catalog's preconstructed decks, through the precon
//! browse's cores ([`crate::handlers::precons::precon_page`] — the one `filtered_query`
//! every precon listing reads — and [`crate::handlers::precons::precon_detail`]). Read-only,
//! over the public catalog.
//!
//! A precon is the assistant's way to "start from a published list": its `slug` goes to
//! `create_deck`'s `from_precon`, or its card ids to `add_cards` / `add_deck_cards`.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::precons::{PreconDeckResponse, PreconListParams, precon_detail, precon_page};

use super::super::dto::{CardLine, Links};
use super::{
    MAX_LIST_CARDS, ToolContext, ToolFailure, check_len, check_range, input_schema, read_only,
    resolve_game, trimmed,
};

pub const SEARCH_NAME: &str = "search_precons";
pub const GET_NAME: &str = "get_precon";
/// Longest `query`, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 200;
/// Longest `set` code, in characters.
pub const MAX_SET_CHARS: usize = 20;
/// Longest `type`, in characters.
pub const MAX_TYPE_CHARS: usize = 100;
/// Longest `slug`, in characters.
pub const MAX_SLUG_CHARS: usize = 200;
/// Results when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 10;
/// Most results one search returns.
pub const MAX_LIMIT: u8 = 25;
/// Highest search `page` accepted.
pub const MAX_PAGE: u32 = 1_000;

/// How `search_precons` orders its results.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum PreconSort {
    /// Newest release first (the default).
    #[default]
    Released,
    /// By name.
    Name,
    /// Most valuable first.
    Price,
}

impl PreconSort {
    fn as_str(self) -> &'static str {
        match self {
            Self::Released => "released",
            Self::Name => "name",
            Self::Price => "price",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchPreconsInput {
    /// Words in the deck's name (every word must appear, in any order), e.g. "dandan".
    /// Omit to list the newest precons.
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub query: Option<String>,
    /// Only decks from this set code, e.g. "cmm".
    #[schemars(length(max = 20))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set: Option<String>,
    /// Only decks of this type, exactly as a result's `deck_type` reads, e.g.
    /// "Commander Deck". The get_catalog_info tool lists every valid type.
    #[schemars(length(max = 100))]
    #[serde(default, rename = "type")]
    #[schemars(with = "String")]
    pub deck_type: Option<String>,
    /// "released" (default, newest first), "name", or "price" (most valuable first).
    #[serde(default)]
    #[schemars(with = "PreconSort")]
    pub sort: Option<PreconSort>,
    /// Most decks to return (1–25, default 10).
    #[schemars(range(min = 1, max = 25))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page of `limit` decks (1-based, default 1); `has_more` says whether to ask for
    /// the next.
    #[schemars(range(min = 1, max = MAX_PAGE))]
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
pub struct GetPreconInput {
    /// The precon's `slug`, as returned by search_precons.
    #[schemars(length(min = 1, max = 200))]
    pub slug: String,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// One precon, as the precon tools report it.
#[derive(Debug, Serialize)]
pub struct PreconSummary {
    /// The precon's identity: get_precon's `slug`, create_deck's `from_precon`.
    pub slug: String,
    pub name: String,
    pub set_code: String,
    pub set_name: Option<String>,
    /// The deck's category, e.g. "Commander Deck" (search_precons' `type`).
    pub deck_type: String,
    pub released_at: Option<String>,
    /// WUBRG letters; `[]` colourless, `null` when there is nothing to read a colour off.
    pub color_identity: Option<Vec<String>>,
    /// Copies in the deck proper (mainboard + command zone).
    pub card_count: i32,
    /// Copies in the sideboard, counted apart.
    pub sideboard_count: i32,
    /// Estimated USD value of the deck proper, a decimal string (`null` when unpriced).
    pub price_usd: Option<String>,
    /// The name of the card that fronts the deck: its commander when it has a command zone,
    /// else the first card upstream lists (so for a Jumpstart or starter deck it is not a
    /// commander); `null` when that card has left the catalog. get_precon's
    /// `board: "commander"` rows say what the command zone actually holds.
    pub face_card: Option<String>,
    /// An absolute link to the precon's page on the site.
    pub url: String,
}

impl PreconSummary {
    pub(crate) fn new(links: &Links, game: &str, precon: PreconDeckResponse) -> Self {
        let url = links.precon_page(game, &precon.slug);
        Self {
            slug: precon.slug,
            name: precon.name,
            set_code: precon.set_code,
            set_name: precon.set_name,
            deck_type: precon.deck_type,
            released_at: precon.released_at,
            color_identity: precon.color_identity,
            card_count: precon.card_count,
            sideboard_count: precon.sideboard_count,
            price_usd: precon.price_usd,
            face_card: precon.face_card.map(|face| face.name),
            url,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SearchPreconsOutput {
    pub precons: Vec<PreconSummary>,
    pub page: u64,
    /// How many precons match in all.
    pub total: u64,
    /// Whether more matched than were returned.
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct GetPreconOutput {
    #[serde(flatten)]
    pub precon: PreconSummary,
    /// The deck format its type states (e.g. "commander"), or `null`.
    pub format: Option<String>,
    /// The decklist, command zone first, then the deck, then the sideboard.
    pub cards: Vec<PreconCard>,
    /// Whether the decklist had more rows than were returned.
    pub truncated: bool,
    /// The sealed product the deck ships in, when the catalog holds it.
    pub product: Option<PreconProduct>,
}

/// One decklist row: a single finish of one printing.
#[derive(Debug, Serialize)]
pub struct PreconCard {
    #[serde(flatten)]
    pub card: CardLine,
    /// "commander", "main" or "side".
    pub board: String,
    pub quantity: i32,
    /// true = these are foil copies (the same printing may have a second, non-foil row).
    pub foil: bool,
}

/// The sealed product a precon ships in.
#[derive(Debug, Serialize)]
pub struct PreconProduct {
    /// get_product's `product_id`.
    pub id: String,
    pub name: String,
    /// The product's market price, USD, as a decimal string.
    pub usd: Option<String>,
    /// An absolute link to the product's page on the site.
    pub url: String,
}

pub fn search_tool() -> Tool {
    Tool::new(
        SEARCH_NAME,
        "Search the catalog's preconstructed decks (Commander decks, starter decks, Secret \
         Lair decks, Jumpstart themes, …) by name words, set code and/or deck type \
         (get_catalog_info lists the types), newest first by default. Every filter is \
         optional; with none it lists the newest precons. `total` is the exact match count, \
         and while `has_more` is true the next `page` has more. Use a result's `slug` with get_precon to read its decklist, or as `from_precon` in \
         create_deck to start a deck from it.",
        input_schema::<SearchPreconsInput>(),
    )
    .with_title("Search precons")
    .with_annotations(read_only("Search precons"))
}

pub fn get_tool() -> Tool {
    Tool::new(
        GET_NAME,
        "Read one preconstructed deck's full decklist: each row is a single finish of one \
         printing (`foil: true` means that many foil copies, so the same printing can appear \
         twice), on the \"commander\", \"main\" or \"side\" board, plus the sealed product it \
         ships in. A card's `id` is the `card_id` the other tools take; search_cards or \
         list_printings give its image and page links. To build from it, pass `slug` as \
         `from_precon` to create_deck (a copy of the whole list), or pass card ids to \
         add_cards / add_deck_cards.",
        input_schema::<GetPreconInput>(),
    )
    .with_title("Get precon")
    .with_annotations(read_only("Get precon"))
}

/// Validate a search before it runs: an out-of-range call is refused whole.
fn search_params(input: &SearchPreconsInput) -> Result<PreconListParams, ToolFailure> {
    let query = trimmed(input.query.as_deref());
    let set = trimmed(input.set.as_deref());
    let deck_type = trimmed(input.deck_type.as_deref());
    if let Some(query) = query {
        check_len("query", query, MAX_QUERY_CHARS)?;
    }
    if let Some(set) = set {
        check_len("set", set, MAX_SET_CHARS)?;
    }
    if let Some(deck_type) = deck_type {
        check_len("type", deck_type, MAX_TYPE_CHARS)?;
    }
    let limit = check_range("limit", input.limit.unwrap_or(DEFAULT_LIMIT), MAX_LIMIT)?;
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;
    Ok(PreconListParams {
        page: Some(u64::from(page)),
        page_size: Some(u64::from(limit)),
        q: query.map(str::to_string),
        set: set.map(str::to_string),
        deck_type: deck_type.map(str::to_string),
        sort: Some(input.sort.unwrap_or_default().as_str().to_string()),
        ..PreconListParams::default()
    })
}

pub async fn search(
    ctx: &ToolContext<'_>,
    input: SearchPreconsInput,
) -> Result<SearchPreconsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let params = search_params(&input)?;
    let page = precon_page(ctx.state, &game, &params).await?;
    Ok(SearchPreconsOutput {
        precons: page
            .data
            .into_iter()
            .map(|precon| PreconSummary::new(ctx.links, &game, precon))
            .collect(),
        page: page.page,
        total: page.total,
        has_more: page.has_more,
    })
}

pub async fn get(
    ctx: &ToolContext<'_>,
    input: GetPreconInput,
) -> Result<GetPreconOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let slug = input.slug.trim();
    if slug.is_empty() {
        return Err(ToolFailure::new("slug must not be empty"));
    }
    check_len("slug", slug, MAX_SLUG_CHARS)?;
    let detail = precon_detail(ctx.state, &game, slug).await?;

    let truncated = detail.cards.len() > MAX_LIST_CARDS;
    let cards = detail
        .cards
        .into_iter()
        .take(MAX_LIST_CARDS)
        .map(|entry| PreconCard {
            card: CardLine::from(entry.card),
            board: entry.board,
            quantity: entry.quantity,
            foil: entry.foil,
        })
        .collect();
    let product = detail.product.map(|product| PreconProduct {
        url: ctx.links.product_page(&game, &product.id),
        id: product.id,
        name: product.name,
        usd: product.prices.usd,
    });
    Ok(GetPreconOutput {
        precon: PreconSummary::new(ctx.links, &game, detail.deck),
        format: detail.format,
        cards,
        truncated,
        product,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(query: Option<&str>, limit: Option<u8>) -> SearchPreconsInput {
        SearchPreconsInput {
            query: query.map(str::to_string),
            set: None,
            deck_type: None,
            sort: None,
            limit,
            page: None,
            game: None,
        }
    }

    #[test]
    fn the_page_is_passed_through_and_bounded() {
        assert_eq!(search_params(&input(None, None)).unwrap().page, Some(1));
        let paged = |page| SearchPreconsInput {
            page: Some(page),
            ..input(None, None)
        };
        assert_eq!(search_params(&paged(3)).unwrap().page, Some(3));
        assert!(search_params(&paged(MAX_PAGE)).is_ok());
        for page in [0, MAX_PAGE + 1] {
            assert!(search_params(&paged(page)).is_err(), "{page}");
        }
    }

    #[test]
    fn search_caps_refuse_the_whole_call() {
        assert!(search_params(&input(None, Some(0))).is_err());
        assert!(search_params(&input(None, Some(26))).is_err());
        assert!(search_params(&input(Some(&"x".repeat(201)), None)).is_err());
        let params = search_params(&input(Some("  dandan "), None)).expect("valid");
        assert_eq!(params.q.as_deref(), Some("dandan"));
        assert_eq!(params.page_size, Some(u64::from(DEFAULT_LIMIT)));
        assert_eq!(params.sort.as_deref(), Some("released"));
        // A blank filter is no filter.
        assert_eq!(search_params(&input(Some("  "), None)).unwrap().q, None);
    }
}
