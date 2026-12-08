//! `list_holdings`: one page of the cards on the caller's collection or wish list — or on
//! another user's **public** one, by handle — through the REST listing's own cores
//! (`collection::owned_list_page` / `wishlist::wanted_list_page`, the
//! `GET /api/{collection,wishlist}/{game}` and `GET /api/u/{handle}[/wishlist]/{game}`
//! reads), which resolve the request through the shared `resolve_holdings_list` seam.
//!
//! A filter on *what is held* (`finish`, `min_copies`, `max_copies`) is a [`ListParams`]
//! field, never a `q:` leaf (`docs/invariants.md` § "Collection and wish list"): the search
//! grammar is shared with the CDN-cached catalog and matches what a card *is*, not what the
//! user holds — the description says so, because `is:foil` in `query` reads like it would.
//!
//! A `handle` read goes through the public routes' own visibility gate
//! (`require_public_handle` / `require_public_wishlist_handle`): an unknown handle and a
//! list its owner has not made public are the same "not found" ([`public_owner`]), never an
//! existence oracle.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::handlers::shared::{ListParams, require_game};
use crate::handlers::sharing::{require_public_handle, require_public_wishlist_handle};
use crate::handlers::{collection, wishlist};

use super::super::dto::CardLine;
use super::adjust::HoldingList;
use super::{ToolContext, ToolFailure, check_len, input_schema, read_only, resolve_game, trimmed};

pub const NAME: &str = "list_holdings";
/// Cards per page when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 25;
/// Most cards one page returns.
pub const MAX_LIMIT: u8 = 50;
/// Highest `page` accepted.
pub const MAX_PAGE: u32 = 10_000;
/// Longest `query`, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 200;
/// Longest `set` code, in characters.
pub const MAX_SET_CHARS: usize = 20;
/// Longest `handle`, in characters (a real handle is a username plus `-NNNN`).
pub const MAX_HANDLE_CHARS: usize = 64;

/// How the page is ordered (the REST listing's `sort` keys an assistant needs).
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "lowercase")]
pub enum HoldingSort {
    /// Most recently added or changed first (the default).
    Updated,
    /// Most copies held (regular + foil) first.
    Quantity,
    Name,
    /// Rarest first.
    Rarity,
    /// Newest printing first.
    Released,
    /// Mana value.
    Cmc,
    /// Priciest single copy first (not the held value).
    Price,
}

impl HoldingSort {
    fn key(self) -> &'static str {
        match self {
            Self::Updated => "updated",
            Self::Quantity => "quantity",
            Self::Name => "name",
            Self::Rarity => "rarity",
            Self::Released => "released",
            Self::Cmc => "cmc",
            Self::Price => "price",
        }
    }
}

/// A sort direction; absent = the sort key's natural one.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "lowercase")]
pub enum SortDirection {
    Asc,
    Desc,
}

/// Which held counter the copy bounds read.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "lowercase")]
pub enum HeldFinish {
    /// Regular + foil together (the default).
    Any,
    /// Regular copies only — and at least one is held.
    Regular,
    /// Foil copies only — and at least one is held.
    Foil,
}

impl HeldFinish {
    fn key(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Regular => "regular",
            Self::Foil => "foil",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListHoldingsInput {
    /// Which list to read: "collection" (default) or "wishlist".
    #[serde(default)]
    #[schemars(with = "HoldingList")]
    pub list: Option<HoldingList>,
    /// Another user's public handle (e.g. "alice-0001", as in their profile link) to read
    /// their *public* list instead of the user's own. Omit for the user's own list.
    #[schemars(length(max = MAX_HANDLE_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// Search syntax narrowing the held cards — the same grammar as search_cards' filter,
    /// e.g. "t:creature c:r", "kw:flying", "lightning" (name words). It matches what a card
    /// is, never what is held: use `finish` / `min_copies` / `max_copies` for that.
    #[schemars(length(max = MAX_QUERY_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub query: Option<String>,
    /// Only cards from this set code, e.g. "dsk".
    #[schemars(length(max = MAX_SET_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set: Option<String>,
    /// With `set`: also the set's related sub-sets (its promos, tokens, commander decks).
    #[serde(default)]
    #[schemars(with = "bool")]
    pub include_related: Option<bool>,
    /// Order of the page (default "updated": most recently changed first).
    #[serde(default)]
    #[schemars(with = "HoldingSort")]
    pub sort: Option<HoldingSort>,
    /// "asc" or "desc"; default is the sort's natural direction.
    #[serde(default)]
    #[schemars(with = "SortDirection")]
    pub dir: Option<SortDirection>,
    /// Which held counter `min_copies` / `max_copies` read: "any" (regular + foil, default),
    /// "regular" or "foil" — the latter two also keep only cards held in that finish, so
    /// `finish: "foil"` alone lists every card held in foil.
    #[serde(default)]
    #[schemars(with = "HeldFinish")]
    pub finish: Option<HeldFinish>,
    /// Only cards held in at least this many copies (of the `finish` counter).
    #[schemars(range(min = 0))]
    #[serde(default)]
    #[schemars(with = "i32")]
    pub min_copies: Option<i32>,
    /// Only cards held in at most this many copies (of the `finish` counter).
    #[schemars(range(min = 0))]
    #[serde(default)]
    #[schemars(with = "i32")]
    pub max_copies: Option<i32>,
    /// Cards per page (1–50, default 25).
    #[schemars(range(min = 1, max = MAX_LIMIT))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page (1-based, default 1).
    #[schemars(range(min = 1, max = MAX_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListHoldingsOutput {
    pub list: HoldingList,
    /// The public handle read, or `null` for the user's own list.
    pub handle: Option<String>,
    /// This page's held cards.
    pub cards: Vec<HeldCard>,
    pub page: u64,
    /// How many held cards match the filters in all (one per printing held).
    pub total: u64,
    /// Whether a later page has more.
    pub has_more: bool,
}

/// One held printing and its counts on the list.
#[derive(Debug, Serialize)]
pub struct HeldCard {
    #[serde(flatten)]
    pub card: CardLine,
    /// An absolute link to the card's page on the site.
    pub url: String,
    /// Regular copies held (wanted, on the wish list).
    pub quantity: i32,
    /// Foil copies held (wanted, on the wish list).
    pub foil_quantity: i32,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "List the cards on the user's collection (default) or wish list, one page at a time \
         (`limit` 1–50, default 25; `page`), with each printing's regular and foil counts, \
         its prices (one copy) and page link; `total` is the exact number of matching held \
         printings and `has_more` says whether to ask for the next page. Narrow with `query` \
         (search syntax, as in search_cards' filter: name words, t:, c:, kw:, r:, …), `set` \
         and the held-copy filters `finish` / `min_copies` / `max_copies`. The query matches \
         what a card is, never what is held — `is:foil` there means the card exists in \
         foil, not that a foil copy is held; use `finish: \"foil\"` for that. Order with \
         `sort` (default: most recently changed first) and `dir`. With `handle`, reads \
         another user's public list (an unknown handle and a list that is not public are \
         the same not-found). Sealed products are in list_product_holdings; totals and value \
         are in get_holdings_analysis.",
        input_schema::<ListHoldingsInput>(),
    )
    .with_title("List holdings")
    .with_annotations(read_only("List holdings"))
}

/// A trimmed, bounded `handle` argument (blank counts as absent).
pub(super) fn handle_arg(handle: Option<&str>) -> Result<Option<String>, ToolFailure> {
    let Some(handle) = trimmed(handle) else {
        return Ok(None);
    };
    check_len("handle", handle, MAX_HANDLE_CHARS)?;
    Ok(Some(handle.to_string()))
}

/// The owner of a public `list` at `handle`, through the public routes' own visibility gate.
/// An unknown handle and a list that is not public are one failure (the REST route's single
/// 404), so the answer never says which.
pub(super) async fn public_owner(
    ctx: &ToolContext<'_>,
    list: HoldingList,
    handle: &str,
    game: &str,
) -> Result<i32, ToolFailure> {
    let owner = match list {
        HoldingList::Collection => require_public_handle(ctx.state, handle, game).await,
        HoldingList::Wishlist => require_public_wishlist_handle(ctx.state, handle, game).await,
    };
    owner.map_err(|error| match error {
        AppError::NotFound(_) => ToolFailure::new(format!(
            "no public {} found for that handle (the handle is unknown or that list is not \
             shared)",
            noun(list)
        )),
        other => other.into(),
    })
}

/// The list's name in a sentence.
fn noun(list: HoldingList) -> &'static str {
    match list {
        HoldingList::Collection => "collection",
        HoldingList::Wishlist => "wish list",
    }
}

/// Validate a call before it reads anything, into the REST listing's own params. The
/// copy-count bounds' own rules (not negative, ceiling ≥ floor) are the core's to enforce.
fn list_params(input: &ListHoldingsInput) -> Result<ListParams, ToolFailure> {
    let query = trimmed(input.query.as_deref());
    if let Some(query) = query {
        check_len("query", query, MAX_QUERY_CHARS)?;
    }
    let set = trimmed(input.set.as_deref());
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
    Ok(ListParams {
        page: Some(u64::from(page)),
        page_size: Some(u64::from(limit)),
        q: query.map(str::to_string),
        sort: input.sort.map(|s| s.key().to_string()),
        dir: input.dir.map(|d| {
            match d {
                SortDirection::Asc => "asc",
                SortDirection::Desc => "desc",
            }
            .to_string()
        }),
        // Set codes are stored lower-case (the catalog search folds them the same way).
        set: set.map(str::to_lowercase),
        include_related: input.include_related,
        format: None,
        min_copies: input.min_copies,
        max_copies: input.max_copies,
        finish: input.finish.map(|f| f.key().to_string()),
    })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ListHoldingsInput,
) -> Result<ListHoldingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let meta = require_game(&game)?;
    let list = input.list.unwrap_or_default();
    let handle = handle_arg(input.handle.as_deref())?;
    let params = list_params(&input)?;

    let user_id = match &handle {
        Some(handle) => public_owner(ctx, list, handle, &game).await?,
        None => ctx.principal.user.id,
    };
    let page = match list {
        HoldingList::Collection => {
            collection::owned_list_page(ctx.state, meta, user_id, &game, &params).await?
        }
        HoldingList::Wishlist => {
            wishlist::wanted_list_page(ctx.state, meta, user_id, &game, &params).await?
        }
    };

    Ok(ListHoldingsOutput {
        list,
        handle,
        cards: page
            .data
            .into_iter()
            .map(|entry| HeldCard {
                url: ctx.links.card_page(&game, &entry.card.id),
                card: CardLine::from(entry.card),
                quantity: entry.quantity,
                foil_quantity: entry.foil_quantity,
            })
            .collect(),
        page: page.page,
        total: page.total,
        has_more: page.has_more,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> ListHoldingsInput {
        ListHoldingsInput {
            list: None,
            handle: None,
            query: None,
            set: None,
            include_related: None,
            sort: None,
            dir: None,
            finish: None,
            min_copies: None,
            max_copies: None,
            limit: None,
            page: None,
            game: None,
        }
    }

    #[test]
    fn caps_refuse_the_whole_call() {
        for (limit, page) in [(Some(0), None), (Some(51), None), (None, Some(0))] {
            let call = ListHoldingsInput {
                limit,
                page,
                ..input()
            };
            assert!(list_params(&call).is_err(), "{limit:?} {page:?}");
        }
        let call = ListHoldingsInput {
            page: Some(MAX_PAGE + 1),
            ..input()
        };
        assert!(list_params(&call).is_err());
        let call = ListHoldingsInput {
            query: Some("q".repeat(MAX_QUERY_CHARS + 1)),
            ..input()
        };
        assert!(list_params(&call).is_err());
        let call = ListHoldingsInput {
            set: Some("s".repeat(MAX_SET_CHARS + 1)),
            ..input()
        };
        assert!(list_params(&call).is_err());
        assert!(handle_arg(Some(&"h".repeat(MAX_HANDLE_CHARS + 1))).is_err());
    }

    #[test]
    fn the_call_maps_onto_the_rest_listing_params() {
        let call = ListHoldingsInput {
            query: Some("  t:creature ".into()),
            set: Some(" DSK ".into()),
            include_related: Some(true),
            sort: Some(HoldingSort::Price),
            dir: Some(SortDirection::Asc),
            finish: Some(HeldFinish::Foil),
            min_copies: Some(2),
            max_copies: Some(4),
            limit: Some(5),
            page: Some(3),
            ..input()
        };
        let params = list_params(&call).expect("valid");
        assert_eq!(params.q.as_deref(), Some("t:creature"));
        assert_eq!(params.set.as_deref(), Some("dsk"));
        assert_eq!(params.include_related, Some(true));
        assert_eq!(params.sort.as_deref(), Some("price"));
        assert_eq!(params.dir.as_deref(), Some("asc"));
        assert_eq!(params.finish.as_deref(), Some("foil"));
        assert_eq!((params.min_copies, params.max_copies), (Some(2), Some(4)));
        assert_eq!((params.page, params.page_size), (Some(3), Some(5)));
        // The REST params resolve the sort keys this tool sends.
        assert!(params.sort_spec().is_ok());
        assert!(params.copy_filter().is_ok());

        // Defaults: blank strings are absent, the page is 1 of 25.
        let params = list_params(&ListHoldingsInput {
            query: Some("  ".into()),
            ..input()
        })
        .expect("valid");
        assert!(params.q.is_none() && params.set.is_none() && params.sort.is_none());
        assert_eq!(
            (params.page, params.page_size),
            (Some(1), Some(u64::from(DEFAULT_LIMIT)))
        );
        assert_eq!(handle_arg(Some("  ")).ok(), Some(None));
        assert_eq!(
            handle_arg(Some(" alice-0001 ")).ok(),
            Some(Some("alice-0001".into()))
        );
    }

    #[test]
    fn every_sort_key_is_one_the_listing_accepts() {
        for sort in [
            HoldingSort::Updated,
            HoldingSort::Quantity,
            HoldingSort::Name,
            HoldingSort::Rarity,
            HoldingSort::Released,
            HoldingSort::Cmc,
            HoldingSort::Price,
        ] {
            let params = list_params(&ListHoldingsInput {
                sort: Some(sort),
                ..input()
            })
            .expect("valid");
            assert!(params.sort_spec().is_ok(), "{sort:?}");
        }
    }

    #[test]
    fn the_description_states_the_held_filter_caveat() {
        let tool = tool();
        let description = tool.description.as_deref().unwrap_or_default();
        for phrase in [
            "never what is held",
            "finish: \"foil\"",
            "same not-found",
            "1–50",
        ] {
            assert!(description.contains(phrase), "{phrase}");
        }
    }
}
