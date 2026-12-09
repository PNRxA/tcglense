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
//! ([`public_list_owner`]): an unknown handle and a list its owner has not made public are
//! the list's one not-found — the same message `list_product_holdings` gives for that list —
//! never an existence oracle.
//!
//! `compact: true` drops each row's `url` (the one link a held row carries) for one
//! top-level `links` object of templates — the `search_cards` / `list_printings` mechanism —
//! and marks a card without an image `no_image: true`, as their compact rows do, so the
//! `card_image` template is never applied to a card the image proxy has nothing for.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::shared::{ListParams, require_game};
use crate::handlers::{collection, wishlist};

use super::super::dto::{CardLine, CardLinkTemplates};
use super::adjust::HoldingList;
use super::public_handle::{MAX_HANDLE_CHARS, public_handle, public_list_owner};
use super::{
    COMPACT_HINT, MAX_SEARCH_SYNTAX_CHARS, ToolContext, ToolFailure, check_len, check_range,
    input_schema, read_only, resolve_game, trimmed,
};

pub const NAME: &str = "list_holdings";
/// Cards per page when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 25;
/// Most cards one page returns (`search_cards`' page; REST's listing allows 200).
pub const MAX_LIMIT: u8 = 100;
/// Highest `page` accepted.
pub const MAX_PAGE: u32 = 10_000;
/// Longest `query`, in characters (after trimming) — the shared search-grammar cap.
pub const MAX_QUERY_CHARS: usize = MAX_SEARCH_SYNTAX_CHARS;
/// Longest `set` code, in characters.
pub const MAX_SET_CHARS: usize = 20;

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
    /// e.g. "t:creature c:r", "kw:flying", "otag:ramp id<=bg usd<2" (a role's slug from
    /// search_oracle_tags), "lightning" (name words). It matches what a card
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
    /// Cards per page (1–100, default 25).
    #[schemars(range(min = 1, max = MAX_LIMIT))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page (1-based, default 1).
    #[schemars(range(min = 1, max = MAX_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// `true` for long listings: each card leaves out its page link (`url`, the one link a
    /// held row carries) and the answer carries one `links` object of URL templates instead
    /// (put a card's `id` in place of `{id}`); a card without an image is marked
    /// `no_image: true`. Default false.
    #[serde(default)]
    pub compact: bool,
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
    /// With `compact: true` only: the card link templates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links: Option<CardLinkTemplates>,
}

/// One held printing and its counts on the list.
#[derive(Debug, Serialize)]
pub struct HeldCard {
    #[serde(flatten)]
    pub card: CardLine,
    /// An absolute link to the card's page on the site (absent with `compact: true`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// With `compact: true` only, and set (to `true`) only when the card has no image — so
    /// `links.card_image` does not apply to it (the search listings' compact marker).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_image: bool,
    /// Regular copies held (wanted, on the wish list).
    pub quantity: i32,
    /// Foil copies held (wanted, on the wish list).
    pub foil_quantity: i32,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "List the cards on the user's collection (default) or wish list, one page at a time \
         (`limit` 1–100, default 25; `page`), with each printing's regular and foil counts, \
         its prices (one copy) and page link; `total` is the exact number of matching held \
         printings and `has_more` says whether to ask for the next page. Narrow with `query` \
         (search syntax, as in search_cards' filter: name words, t:, c:, kw:, r:, otag: …), \
         `set` \
         and the held-copy filters `finish` / `min_copies` / `max_copies`. The query matches \
         what a card is, never what is held — `is:foil` there means the card exists in \
         foil, not that a foil copy is held; use `finish: \"foil\"` for that. Order with \
         `sort` (default: most recently changed first) and `dir`. With `handle`, reads \
         another user's public list (an unknown handle and a list that is not public are \
         the same not-found). Sealed products are in list_product_holdings; totals and value \
         are in get_holdings_analysis. This lists held cards only: for the printings of a set \
         the collection lacks (and what they would cost), use get_holdings_analysis kind \
         \"set_missing\". To list the printings of one card the user holds, query its exact \
         name: '!\"Sol Ring\"'. {COMPACT_HINT} A compact card without an image is marked \
         `no_image: true`."
        ),
        input_schema::<ListHoldingsInput>(),
    )
    .with_title("List holdings")
    .with_annotations(read_only("List holdings"))
}

/// The listing's order and held-copy filters in this tool's vocabulary — the inputs
/// `list_holdings` takes beside its `query` / `set` / paging, which `export_holdings` and
/// `get_buy_list` forward too (the REST card export and wish-list buy list take the whole
/// `ListParams`), so the three tools speak one vocabulary for one seam: each is a
/// [`ListParams`] field resolved in `resolve_holdings_list`, never a `q:` leaf.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeldListOptions {
    pub include_related: Option<bool>,
    pub sort: Option<HoldingSort>,
    pub dir: Option<SortDirection>,
    pub finish: Option<HeldFinish>,
    pub min_copies: Option<i32>,
    pub max_copies: Option<i32>,
}

impl HeldListOptions {
    /// Whether any option is given (a tool shape that takes none refuses them).
    pub fn is_given(&self) -> bool {
        self.include_related.is_some()
            || self.sort.is_some()
            || self.dir.is_some()
            || self.finish.is_some()
            || self.min_copies.is_some()
            || self.max_copies.is_some()
    }

    /// `params` with these options written onto the REST listing's own fields.
    pub fn apply(self, params: ListParams) -> ListParams {
        ListParams {
            sort: self.sort.map(|s| s.key().to_string()),
            dir: self.dir.map(|d| {
                match d {
                    SortDirection::Asc => "asc",
                    SortDirection::Desc => "desc",
                }
                .to_string()
            }),
            include_related: self.include_related,
            min_copies: self.min_copies,
            max_copies: self.max_copies,
            finish: self.finish.map(|f| f.key().to_string()),
            ..params
        }
    }
}

/// The REST listing's own checks of the order and the copy bounds (an unknown sort, a
/// negative bound, a ceiling below the floor), run on `params` before a tool charges its
/// rate class or reads anything — they are pure, so a malformed call costs nothing; the
/// cores run them again.
pub fn check_held_params(params: &ListParams) -> Result<(), ToolFailure> {
    params.sort_spec()?;
    params.copy_filter()?;
    Ok(())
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
    let limit = check_range("limit", input.limit.unwrap_or(DEFAULT_LIMIT), MAX_LIMIT)?;
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;
    let options = HeldListOptions {
        include_related: input.include_related,
        sort: input.sort,
        dir: input.dir,
        finish: input.finish,
        min_copies: input.min_copies,
        max_copies: input.max_copies,
    };
    Ok(options.apply(ListParams {
        page: Some(u64::from(page)),
        page_size: Some(u64::from(limit)),
        q: query.map(str::to_string),
        // Set codes are stored lower-case (the catalog search folds them the same way).
        set: set.map(str::to_lowercase),
        ..ListParams::default()
    }))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ListHoldingsInput,
) -> Result<ListHoldingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let meta = require_game(&game)?;
    let list = input.list.unwrap_or_default();
    let handle = public_handle(input.handle.as_deref())?;
    let params = list_params(&input)?;

    let user_id = match handle {
        Some(handle) => public_list_owner(ctx, list, handle, &game).await?,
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
        handle: handle.map(str::to_string),
        cards: page
            .data
            .into_iter()
            .map(|entry| HeldCard {
                url: (!input.compact).then(|| ctx.links.card_page(&game, &entry.card.id)),
                no_image: input.compact && !entry.card.has_image,
                card: CardLine::from(entry.card),
                quantity: entry.quantity,
                foil_quantity: entry.foil_quantity,
            })
            .collect(),
        page: page.page,
        total: page.total,
        has_more: page.has_more,
        links: input.compact.then(|| ctx.links.card_templates(&game)),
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
            compact: false,
            game: None,
        }
    }

    #[test]
    fn caps_refuse_the_whole_call() {
        for (limit, page) in [(Some(0), None), (Some(101), None), (None, Some(0))] {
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
        assert!(public_handle(Some(&"h".repeat(MAX_HANDLE_CHARS + 1))).is_err());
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
        assert_eq!(public_handle(Some("  ")).ok(), Some(None));
        assert_eq!(
            public_handle(Some(" alice-0001 ")).ok(),
            Some(Some("alice-0001"))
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
            "1–100",
            "`compact: true`",
        ] {
            assert!(description.contains(phrase), "{phrase}");
        }
    }
}
