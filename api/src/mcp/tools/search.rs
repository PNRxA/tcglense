//! `search_cards`: the MCP server's one card search, in two modes.
//!
//! **Without `filter`** it resolves several card names at once through the universal
//! search's card leg ([`crate::handlers::catalog::search_cards`]) — every word an
//! order-independent name substring, where a word the name lacks may name the printing's set
//! or be its collector number ("sol ring cmr", "cmr 129"). One distinct name per hit. The
//! rest of this module doc describes that mode.
//!
//! **With `filter`** — the listing's own search grammar (`art:<slug>`, `set:<code>`, `t:`,
//! `c:` …), compiled once up front by the listing's compiler ([`CardFilter::parse`]; a
//! malformed filter refuses the whole call) — each query (or, with none, the filter alone)
//! runs through the listing's own builder ([`filter_cards`]): every query word must be in
//! the name (never a set code or collector number — that is `set:` / `cn:`), one printing per
//! card by default (`unique:cards`, grouped by oracle id: a set's showcase / borderless /
//! extended variants and duplicate printings collapse onto one row per card name), most
//! popular first, the filter's `unique:` / `order:` / `direction:` overriding those defaults
//! as on the listing — so a whole set, or a set's collector numbers, is
//! `set:<code> unique:prints` (with `order:number` for collector order), which the
//! descriptions say. There is **no** newest-printing swap here: it
//! would replace the printing the filter matched (the tagged artwork, the named set) with
//! one that may not match. An empty result carries a short `note`, since an unknown art tag
//! or set code matches nothing.
//!
//! **Paging** is a filter-mode feature: with a filter and at most one query, `page` walks
//! the listing's own order (`offset = (page - 1) × limit`, every order ending on the row
//! id), and `limit` goes up to [`MAX_PAGE_LIMIT`] (default [`DEFAULT_LISTING_LIMIT`]), so
//! "every card in set BLB" (`set:blb unique:prints`) is a loop over pages until `has_more`
//! is false. A batch of several queries is a lookup, not a
//! listing: its `limit` stays at [`MAX_LIMIT`] per query and `page > 1` is refused, as it is
//! without a filter (the by-name mode is a resolver, whose order is a relevance rank).
//!
//! **`compact: true`** (either mode) answers [`CardRow::Compact`] rows — no `image_url`,
//! `url` or `set_name` — and one top-level `links` object of templates
//! ([`Links::card_templates`](super::super::dto::Links::card_templates)); absent or false, the
//! answer is the full shape, unchanged.
//!
//! **Which printing represents a name** follows the importers, not the search box: the card
//! leg's own representative is the fold's pick (lowest id — usually the oldest printing),
//! which is right for a suggestion list but wrong for "add a Sol Ring". So a hit the query
//! matched **by name alone** (every word is in the card's name — the card leg's
//! `by_name_alone` rule, re-checked per card in Rust) is replaced by the newest non-foil-★
//! printing of that exact name, through the bare-name rule the collection and deck
//! importers share ([`resolve_newest_printing_by_name`]). A hit that needed a set or
//! collector-number word keeps the printing that word picked. The card leg looks a collector
//! number beside a word that is exactly a set code up in that set alone (`tla 129` never
//! reaches an Ou*tla*ws #129), so every hit of a code-and-number query is in the named set
//! and kept as is.
//!
//! **A word that is exactly a set code pins that set**, even when it is also a substring of
//! the card's name (`eld` is in "Shi*eld*breaker", `one` in "B*one*…"): the card leg can't
//! tell those apart (every printing matches through the name, and its fold keeps an
//! arbitrary one), so such a hit is resolved here to that name's printing in the named
//! set(s) — the one with a named collector number when there is one, else the newest — and
//! only a name with no printing in those sets falls back to the by-name rule above.
//! Bounded: one batched resolve and at most two batched fetches for the whole call, however
//! many queries it carries.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use std::collections::{HashMap, HashSet};

use sea_orm::{ColumnTrait, EntityTrait, Order, QueryFilter, QueryOrder};

use crate::collection_import::reconcile::resolve_newest_printing_by_name;
use crate::entities::card;
use crate::error::AppError;
use crate::handlers::catalog::{CardFilter, filter_cards, search_cards};
use crate::handlers::shared::{CardResponse, set_name_map};
use crate::scryfall::FOIL_STAR;

use super::super::dto::{CardLinkTemplates, CardRow};
use super::{
    COMPACT_HINT, MAX_SEARCH_SYNTAX_CHARS, ToolContext, ToolFailure, app_error_message,
    check_range, input_schema, read_only, resolve_game, trimmed_queries,
};

pub const NAME: &str = "search_cards";
/// Most queries in one call.
pub const MAX_QUERIES: usize = 20;
/// Longest query, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 200;
/// Longest `filter`, in characters (after trimming) — the shared search-grammar cap.
pub const MAX_FILTER_CHARS: usize = MAX_SEARCH_SYNTAX_CHARS;
/// The `note` on a filter-mode result with no cards: an unknown art tag, oracle tag or set
/// code matches nothing (as on Scryfall), so an empty answer may mean a misspelt one rather
/// than no card.
pub const NO_MATCH_NOTE: &str = "No cards matched. An unknown art tag, oracle tag or set code \
     matches nothing — check art tags with search_art_tags and oracle tags with \
     search_oracle_tags.";
/// Matches per query when a lookup (no filter, or several queries) names no `limit`.
pub const DEFAULT_LIMIT: u8 = 5;
/// Matches per page when a listing (a filter with at most one query) names no `limit`.
pub const DEFAULT_LISTING_LIMIT: u8 = 25;
/// Most matches per query in a batch of several queries.
pub const MAX_LIMIT: u8 = 10;
/// Most matches one page returns for a single query or a filter alone (a listing).
pub const MAX_PAGE_LIMIT: u8 = 100;
/// Highest `page` accepted (100 000 cards at the largest `limit`).
pub const MAX_PAGE: u32 = 1_000;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchCardsInput {
    /// Card names to look up, one entry per card (1–20); may be omitted when `filter` is
    /// given. Every word must appear in the name, in any order. Without a filter a word may
    /// instead be a set code or a collector number ("sol ring cmr", "cmr 129"); with a
    /// filter it may not (use `set:` / `cn:` in the filter).
    #[schemars(length(max = 20), inner(length(min = 1, max = 200)))]
    #[serde(default)]
    pub queries: Vec<String>,
    /// Optional search syntax every result must match, e.g. `art:squirrel art:sword`,
    /// `set:tla`, `t:fish`, `c:blue`, `r:mythic`, `year>=2020`, `a:"rebecca guay"`,
    /// `o:flying`, `kw:flying`, `otag:ramp`. Art-tag slugs come from search_art_tags and
    /// `otag:` (role) slugs from search_oracle_tags; `set:` takes a set code; `kw:` takes a
    /// keyword name (search_keywords explains one). One row per card
    /// name unless `unique:prints`: a whole set is `set:<code> unique:prints` (add
    /// `order:number` for collector order), set + numbers `set:<code> unique:prints (cn:1 or
    /// cn:2)`.
    #[schemars(length(max = MAX_SEARCH_SYNTAX_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub filter: Option<String>,
    /// Most matches to return per query: up to 100 for one query or a filter alone, up to 10
    /// each when several queries are given. Default 25 for a filter with at most one query
    /// (a listing), else 5.
    #[schemars(range(min = 1, max = MAX_PAGE_LIMIT))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page of `limit` matches (1-based, default 1). Needs a `filter` and at most one
    /// query; keep asking for the next page while `has_more` is true.
    #[schemars(range(min = 1, max = MAX_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// `true` for long listings: each card leaves out its links and set name (`image_url`,
    /// `url`, `set_name`) and the answer carries one `links` object of URL templates
    /// instead (put a card's `id` in place of `{id}`). Default false.
    #[serde(default)]
    pub compact: bool,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchCardsOutput {
    pub results: Vec<QueryResult>,
    /// The page answered (always 1 without a filter).
    pub page: u32,
    /// With `compact: true` only: the card link templates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links: Option<CardLinkTemplates>,
}

#[derive(Debug, Serialize)]
pub struct QueryResult {
    /// The query as given (trimmed); `""` for a filter-only search.
    pub query: String,
    pub cards: Vec<CardRow>,
    /// Whether more matched than this page returned (with a filter: ask for the next
    /// `page`).
    pub has_more: bool,
    /// A hint when a filter search matched nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
    /// Set when this one query could not run (the others still did).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Find cards in the TCGLense catalog. By name: pass every card the user mentioned in \
         one call (up to 20 queries); each query returns up to `limit` distinct cards, each \
         as one printing: the newest printing of that name unless the query named a set — \
         put a set code (and optionally a collector number) in the query to get that set's \
         printing. With `filter` (search syntax: `art:<slug>` from search_art_tags — several \
         `art:` terms must all be depicted — `set:<code>`, `t:`, `c:`, `r:`, `year>=`, `a:`, \
         `o:`, `kw:<keyword>`, `otag:<slug>` for a role such as ramp, from \
         search_oracle_tags …): query words must all be in the name (put set codes and collector numbers \
         in the filter as `set:`/`cn:`), `queries` may be omitted, and each card appears \
         once, as a printing that matches the filter, most popular first; add `unique:prints` \
         to list every matching printing (e.g. every Sol Ring printing with that art) or \
         `unique:art` for one per artwork; `order:`/`direction:` work too (e.g. `order:usd` \
         for the priciest first, `order:number` for collector-number order). Without \
         `unique:prints` a set's showcase, borderless and other variants of a card collapse \
         into one row, so to list every card in a set use `set:<code> unique:prints` (the walk \
         then matches get_set's `card_count`), and to look up a set's collector numbers use \
         `set:<code> unique:prints (cn:1 or cn:12 or …)`. To list a whole result set, give the \
         filter with at most one query (`limit` default 25, up to 100) and page with `page` \
         until `has_more` is false; several queries return at most 10 each (default 5) and \
         cannot page. An unknown art tag, oracle tag or set code matches nothing. Use the returned `id` \
         as `card_id` in the other tools. To see every printing of a card, call \
         list_printings. {COMPACT_HINT} A compact card without an image is marked \
         `no_image: true`."
        ),
        input_schema::<SearchCardsInput>(),
    )
    .with_title("Search cards")
    .with_annotations(read_only("Search cards"))
}

/// A validated call.
#[derive(Debug, PartialEq)]
struct SearchRequest {
    /// Trimmed queries, in order; empty only when `filter` is set.
    queries: Vec<String>,
    /// The trimmed filter text; `None` when absent or blank.
    filter: Option<String>,
    limit: usize,
    page: u32,
}

/// Validate the input before any query runs: an out-of-range call is rejected whole.
fn validate(input: &SearchCardsInput) -> Result<SearchRequest, ToolFailure> {
    let filter = input
        .filter
        .as_deref()
        .map(str::trim)
        .filter(|filter| !filter.is_empty());
    if filter.is_some_and(|filter| filter.chars().count() > MAX_FILTER_CHARS) {
        return Err(ToolFailure::new(format!(
            "filter must be at most {MAX_FILTER_CHARS} characters"
        )));
    }
    if input.queries.is_empty() && filter.is_none() {
        return Err(ToolFailure::new(
            "give queries (card names), a filter, or both",
        ));
    }
    if input.queries.len() > MAX_QUERIES {
        return Err(ToolFailure::new(format!(
            "queries must contain at most {MAX_QUERIES} entries"
        )));
    }
    let queries = trimmed_queries(&input.queries, MAX_QUERY_CHARS)?;
    // A listing (a filter with at most one query) pages, so it defaults to a bigger page.
    let listing = filter.is_some() && queries.len() <= 1;
    let limit = input.limit.unwrap_or(if listing {
        DEFAULT_LISTING_LIMIT
    } else {
        DEFAULT_LIMIT
    });
    let limit = if queries.len() > 1 {
        check_range("limit", limit, MAX_LIMIT).map_err(|_| {
            ToolFailure::new(format!(
                "limit must be between 1 and {MAX_LIMIT} with several queries (up to \
                 {MAX_PAGE_LIMIT} with one query or a filter alone)"
            ))
        })?
    } else {
        check_range("limit", limit, MAX_PAGE_LIMIT)?
    };
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;
    if page > 1 && filter.is_none() {
        return Err(ToolFailure::new(
            "page needs a filter: paging walks a filtered listing (e.g. filter \"set:blb\"); \
             a name lookup returns its best matches on page 1",
        ));
    }
    if page > 1 && queries.len() > 1 {
        return Err(ToolFailure::new(
            "page needs at most one query: page through one query (or the filter alone) at \
             a time",
        ));
    }
    Ok(SearchRequest {
        queries,
        filter: filter.map(str::to_string),
        limit: usize::from(limit),
        page,
    })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: SearchCardsInput,
) -> Result<SearchCardsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let request = validate(&input)?;
    let page = request.page;
    let compact = input.compact;
    let results = match request.filter.as_deref() {
        Some(filter) => {
            let offset = u64::from(page - 1) * request.limit as u64;
            run_filtered(
                ctx,
                &game,
                filter,
                request.queries,
                offset,
                request.limit,
                compact,
            )
            .await?
        }
        None => run_by_name(ctx, &game, request.queries, request.limit, compact).await?,
    };
    Ok(SearchCardsOutput {
        results,
        page,
        links: compact.then(|| ctx.links.card_templates(&game)),
    })
}

/// Filter mode (see the module docs): the filter compiled once, before any query, then one
/// [`filter_cards`] read per query — or one for the filter alone, reported as
/// `query: ""` — from row `offset` (non-zero only for a single query's later page).
async fn run_filtered(
    ctx: &ToolContext<'_>,
    game: &str,
    filter: &str,
    queries: Vec<String>,
    offset: u64,
    limit: usize,
    compact: bool,
) -> Result<Vec<QueryResult>, ToolFailure> {
    let filter = CardFilter::parse(game, filter, ctx.state.dialect())?;
    let queries = if queries.is_empty() {
        vec![String::new()]
    } else {
        queries
    };
    // Sequential, like the by-name mode: each query is one bounded read.
    let mut results = Vec::with_capacity(queries.len());
    for query in queries {
        let name = (!query.is_empty()).then_some(query.as_str());
        let result = match filter_cards(ctx.state, game, &filter, name, offset, limit).await {
            Ok(group) => QueryResult {
                // Past the last page is an empty page, not "no cards matched".
                note: (group.data.is_empty() && offset == 0).then_some(NO_MATCH_NOTE),
                has_more: group.has_more,
                cards: group
                    .data
                    .into_iter()
                    .map(|card| ctx.links.row(game, card, compact))
                    .collect(),
                query,
                error: None,
            },
            Err(error) => QueryResult {
                query,
                cards: Vec::new(),
                has_more: false,
                note: None,
                error: Some(app_error_message(&error)),
            },
        };
        results.push(result);
    }
    Ok(results)
}

/// By-name mode (no filter): the universal search's card leg plus the printing rules the
/// module docs describe.
async fn run_by_name(
    ctx: &ToolContext<'_>,
    game: &str,
    queries: Vec<String>,
    limit: usize,
    compact: bool,
) -> Result<Vec<QueryResult>, ToolFailure> {
    let game = game.to_string();
    // The set map resolves the card leg's set words; load it once for every query.
    let set_names = set_name_map(ctx.state, &game).await?;

    // Sequential on purpose: each query is one bounded, indexed read, and a pile of 20
    // should not take 20 pool connections at once.
    let mut hits: Vec<(String, Result<Vec<CardResponse>, AppError>)> =
        Vec::with_capacity(queries.len());
    let mut more = Vec::with_capacity(queries.len());
    for query in queries {
        let group = search_cards(ctx.state, &game, &query, limit, &set_names).await;
        more.push(group.as_ref().is_ok_and(|group| group.has_more));
        hits.push((query, group.map(|group| group.data)));
    }

    // A hit whose query named a set code is resolved within that set (see the module docs):
    // one batched fetch of the candidate printings for the whole call.
    let set_pinned = set_pinned_printings(ctx, &game, &hits, &set_names).await?;

    // Every other name a query matched by name alone gets its newest printing — one batched
    // resolve for the whole call (at most 20 × 10 names).
    let unpinned: Vec<String> = hits
        .iter()
        .filter_map(|(query, cards)| Some((query, cards.as_ref().ok()?)))
        .flat_map(|(query, cards)| {
            cards
                .iter()
                .filter(|card| matched_by_name_alone(query, &card.name))
                .map(|card| card.name.clone())
        })
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let newest = newest_printings(ctx, &game, &unpinned).await?;

    let results = hits
        .into_iter()
        .zip(more)
        .map(|((query, cards), has_more)| match cards {
            Ok(cards) => {
                let words = QueryWords::parse(&query, &set_names);
                QueryResult {
                    cards: cards
                        .into_iter()
                        .map(|card| {
                            let card = match words.pick(&card, &set_pinned) {
                                Pick::Keep => card,
                                Pick::Printing(printing) => printing.clone(),
                                Pick::NewestByName => match newest.get(&card.name) {
                                    Some(newest) if matched_by_name_alone(&query, &card.name) => {
                                        newest.clone()
                                    }
                                    _ => card,
                                },
                            };
                            ctx.links.row(&game, card, compact)
                        })
                        .collect(),
                    query,
                    has_more,
                    note: None,
                    error: None,
                }
            }
            Err(error) => QueryResult {
                query,
                cards: Vec::new(),
                has_more: false,
                note: None,
                error: Some(app_error_message(&error)),
            },
        })
        .collect();
    Ok(results)
}

/// One query's words, split the way the card leg splits them (whitespace, ASCII case fold),
/// with the ones that are exactly a set code in the catalog picked out.
struct QueryWords {
    /// Lower-cased words that are exactly a known set code.
    set_codes: Vec<String>,
    /// Every lower-cased word.
    words: Vec<String>,
}

/// What [`QueryWords::pick`] decided for one hit.
enum Pick<'a> {
    /// The card leg's printing is the one the query named.
    Keep,
    /// The named set's printing of this name.
    Printing(&'a CardResponse),
    /// No set code in the query (or no printing of this name in the named sets): the
    /// by-name rule decides.
    NewestByName,
}

impl QueryWords {
    fn parse(query: &str, set_names: &HashMap<String, String>) -> Self {
        let words: Vec<String> = query
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        let set_codes = words
            .iter()
            .filter(|word| set_names.contains_key(word.as_str()))
            .cloned()
            .collect();
        Self { set_codes, words }
    }

    /// Words that are neither a set code nor part of `name`: collector-number candidates.
    fn number_words(&self, name: &str) -> Vec<&str> {
        let name = name.to_ascii_lowercase();
        self.words
            .iter()
            .filter(|word| !self.set_codes.contains(word) && !name.contains(word.as_str()))
            .map(String::as_str)
            .collect()
    }

    /// Whether `printing` is in a named set and, when the query carries a collector
    /// number, is that number.
    fn names_printing(&self, printing: &CardResponse) -> bool {
        let numbers = self.number_words(&printing.name);
        self.set_codes
            .contains(&printing.set_code.to_ascii_lowercase())
            && (numbers.is_empty()
                || numbers.contains(&printing.collector_number.to_ascii_lowercase().as_str()))
    }

    fn pick<'a>(
        &self,
        hit: &CardResponse,
        candidates: &'a HashMap<String, Vec<CardResponse>>,
    ) -> Pick<'a> {
        if self.set_codes.is_empty() {
            return Pick::NewestByName;
        }
        if self.names_printing(hit) {
            return Pick::Keep;
        }
        // The candidates come newest first: the named number if there is one, else the
        // newest printing in a named set.
        let in_sets: Vec<&CardResponse> = candidates
            .get(&hit.name)
            .into_iter()
            .flatten()
            .filter(|printing| {
                self.set_codes
                    .contains(&printing.set_code.to_ascii_lowercase())
            })
            .collect();
        match in_sets
            .iter()
            .find(|printing| self.names_printing(printing))
            .or_else(|| in_sets.first())
        {
            Some(printing) => Pick::Printing(printing),
            None => Pick::NewestByName,
        }
    }
}

/// Every printing of each hit's name in the set codes its query named (non-foil-★, newest
/// first, as the importers' rule orders them), keyed by name — one batched fetch for the
/// whole call. Empty when no query names a set code.
async fn set_pinned_printings(
    ctx: &ToolContext<'_>,
    game: &str,
    hits: &[(String, Result<Vec<CardResponse>, AppError>)],
    set_names: &HashMap<String, String>,
) -> Result<HashMap<String, Vec<CardResponse>>, AppError> {
    let mut names = HashSet::new();
    let mut codes = HashSet::new();
    for (query, cards) in hits {
        let Ok(cards) = cards else { continue };
        let words = QueryWords::parse(query, set_names);
        if words.set_codes.is_empty() {
            continue;
        }
        for card in cards.iter().filter(|card| !words.names_printing(card)) {
            names.insert(card.name.clone());
            codes.extend(words.set_codes.iter().cloned());
        }
    }
    if names.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = card::Entity::find()
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::Name.is_in(names))
        .filter(card::Column::SetCode.is_in(codes))
        .filter(card::Column::CollectorNumber.not_like(format!("%{FOIL_STAR}")))
        .order_by_with_nulls(
            card::Column::ReleasedAt,
            Order::Desc,
            sea_orm::sea_query::NullOrdering::Last,
        )
        .order_by_desc(card::Column::Id)
        .all(&ctx.state.db)
        .await?;
    let mut by_name: HashMap<String, Vec<CardResponse>> = HashMap::new();
    for row in rows {
        by_name
            .entry(row.name.clone())
            .or_default()
            .push(CardResponse::from(row));
    }
    Ok(by_name)
}

/// Whether every word of `query` is in `name` — the card leg's `by_name_alone` rule (the
/// same whitespace split and ASCII case fold as its `LIKE '%word%'` leaves). True means the
/// query named the card, not a printing of it; false means some word matched the card
/// through its set or collector number, so the printing is the one the user asked for.
fn matched_by_name_alone(query: &str, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    query
        .split_whitespace()
        .all(|word| name.contains(&word.to_ascii_lowercase()))
}

/// The newest non-foil-★ printing of each name, as a full card payload: the importers'
/// bare-name rule ([`resolve_newest_printing_by_name`]) and then one fetch of the rows it
/// picked. A name with no printing (impossible for a name the search just returned) is
/// absent, and the caller keeps the search's own pick.
async fn newest_printings(
    ctx: &ToolContext<'_>,
    game: &str,
    names: &[String],
) -> Result<HashMap<String, CardResponse>, AppError> {
    if names.is_empty() {
        return Ok(HashMap::new());
    }
    let picked = resolve_newest_printing_by_name(&ctx.state.db, game, names).await?;
    let ids: Vec<i32> = picked.values().map(|(id, _)| *id).collect();
    let rows = card::Entity::find()
        .filter(card::Column::Id.is_in(ids))
        .all(&ctx.state.db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.name.clone(), CardResponse::from(row)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printing(name: &str, set_code: &str, number: &str) -> CardResponse {
        CardResponse::from(card::Model {
            name: name.to_string(),
            set_code: set_code.to_string(),
            collector_number: number.to_string(),
            ..crate::test_support::card_model(1)
        })
    }

    fn sets() -> HashMap<String, String> {
        [("eld", "Throne of Eldraine"), ("cmr", "Commander Legends")]
            .into_iter()
            .map(|(code, name)| (code.to_string(), name.to_string()))
            .collect()
    }

    /// `eld` is both ELD's code and a substring of "Shieldbreaker": the set wins, so the
    /// hit becomes the ELD printing (the named number when there is one, else the newest).
    #[test]
    fn a_set_code_word_pins_its_set_even_inside_the_name() {
        const NAME: &str = "Embereth Shieldbreaker";
        let candidates: HashMap<String, Vec<CardResponse>> = [(
            NAME.to_string(),
            vec![printing(NAME, "eld", "300"), printing(NAME, "eld", "122")],
        )]
        .into_iter()
        .collect();
        let hit = printing(NAME, "tst", "1");

        let words = QueryWords::parse("embereth shieldbreaker ELD", &sets());
        assert!(matches!(
            words.pick(&hit, &candidates),
            Pick::Printing(p) if p.set_code == "eld" && p.collector_number == "300"
        ));
        let words = QueryWords::parse("embereth shieldbreaker eld 122", &sets());
        assert!(matches!(
            words.pick(&hit, &candidates),
            Pick::Printing(p) if p.collector_number == "122"
        ));
        // A hit already in the named set is kept; no set word is the by-name rule.
        let words = QueryWords::parse("shieldbreaker eld", &sets());
        assert!(matches!(
            words.pick(&printing(NAME, "eld", "122"), &candidates),
            Pick::Keep
        ));
        let words = QueryWords::parse("embereth shieldbreaker", &sets());
        assert!(matches!(words.pick(&hit, &candidates), Pick::NewestByName));
        // A set-code word the name has no printing in was a name word after all.
        let words = QueryWords::parse("embereth shieldbreaker cmr", &sets());
        assert!(matches!(words.pick(&hit, &candidates), Pick::NewestByName));
    }

    fn input(queries: &[&str], filter: Option<&str>) -> SearchCardsInput {
        SearchCardsInput {
            queries: queries.iter().map(|q| q.to_string()).collect(),
            filter: filter.map(str::to_string),
            limit: None,
            page: None,
            compact: false,
            game: None,
        }
    }

    fn paged(queries: &[&str], filter: Option<&str>, limit: u8, page: u32) -> SearchCardsInput {
        SearchCardsInput {
            limit: Some(limit),
            page: Some(page),
            ..input(queries, filter)
        }
    }

    #[test]
    fn one_query_or_a_filter_alone_pages_up_to_a_hundred_a_page() {
        // A listing: a filter alone or with one query takes a limit up to 100 and any page.
        let request = validate(&paged(&[], Some("set:blb"), 100, 3)).expect("valid");
        assert_eq!((request.limit, request.page), (100, 3));
        assert!(validate(&paged(&["dragon"], Some("set:blb"), 100, 2)).is_ok());
        assert_eq!(
            validate(&input(&[], Some("set:blb"))).expect("valid").page,
            1
        );
        // One name lookup without a filter may also ask for 100, on page 1 only.
        assert!(validate(&paged(&["dragon"], None, 100, 1)).is_ok());
        let failure = validate(&paged(&["dragon"], None, 100, 2)).expect_err("no filter");
        assert!(failure.0.contains("page needs a filter"), "{}", failure.0);
        // Bounds.
        assert!(validate(&paged(&[], Some("set:blb"), 101, 1)).is_err());
        assert!(validate(&paged(&[], Some("set:blb"), 0, 1)).is_err());
        assert!(validate(&paged(&[], Some("set:blb"), 10, 0)).is_err());
        assert!(validate(&paged(&[], Some("set:blb"), 10, MAX_PAGE + 1)).is_err());
        assert!(validate(&paged(&[], Some("set:blb"), 10, MAX_PAGE)).is_ok());
    }

    #[test]
    fn a_batch_of_queries_stays_at_ten_each_on_page_one() {
        assert!(validate(&paged(&["a", "b"], None, 10, 1)).is_ok());
        let failure = validate(&paged(&["a", "b"], Some("t:fish"), 11, 1)).expect_err("cap");
        assert!(failure.0.contains("several queries"), "{}", failure.0);
        let failure = validate(&paged(&["a", "b"], Some("t:fish"), 10, 2)).expect_err("page");
        assert!(failure.0.contains("at most one query"), "{}", failure.0);
    }

    #[test]
    fn queries_a_filter_or_both_and_the_caps_refuse_the_whole_call() {
        // Neither (a blank filter is no filter).
        assert!(validate(&input(&[], None)).is_err());
        assert!(validate(&input(&[], Some("   "))).is_err());
        // A filter alone, trimmed; queries alone; both.
        let request = validate(&input(&[], Some("  art:squirrel  "))).expect("valid");
        assert_eq!(request.queries, Vec::<String>::new());
        assert_eq!(request.filter.as_deref(), Some("art:squirrel"));
        assert_eq!(request.limit, DEFAULT_LISTING_LIMIT as usize);
        let request = validate(&input(&[" sol ring "], None)).expect("valid");
        assert_eq!(request.limit, DEFAULT_LIMIT as usize);
        assert_eq!(request.queries, ["sol ring"]);
        assert_eq!(request.filter, None);
        assert!(validate(&input(&["sol ring"], Some("set:cmr"))).is_ok());
        // Caps.
        assert!(validate(&input(&[], Some(&"f".repeat(MAX_FILTER_CHARS + 1)))).is_err());
        assert!(validate(&input(&[], Some(&"f".repeat(MAX_FILTER_CHARS)))).is_ok());
        let many: Vec<String> = (0..21).map(|i| i.to_string()).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(validate(&input(&many, Some("t:fish"))).is_err());
        assert!(validate(&input(&["  "], Some("t:fish"))).is_err());
        let mut limited = input(&["a", "b"], Some("t:fish"));
        limited.limit = Some(11);
        assert!(validate(&limited).is_err());
    }

    #[test]
    fn a_listing_defaults_to_25_and_a_lookup_to_5() {
        let limit = |queries: &[&str], filter: Option<&str>| {
            validate(&input(queries, filter)).expect("valid").limit
        };
        // A listing: a filter with at most one query.
        assert_eq!(limit(&[], Some("set:blb")), 25);
        assert_eq!(limit(&["dragon"], Some("set:blb")), 25);
        // A lookup: no filter, or several queries.
        assert_eq!(limit(&["dragon"], None), 5);
        assert_eq!(limit(&["a", "b"], None), 5);
        assert_eq!(limit(&["a", "b"], Some("t:fish")), 5);
    }

    /// The set-recipe is `unique:prints`, and ~90 collector numbers fit one filter.
    #[test]
    fn the_description_teaches_unique_prints_and_the_filter_fits_ninety_numbers() {
        let text = tool().description.unwrap_or_default().to_string();
        for phrase in [
            "set:<code> unique:prints",
            "order:number",
            "`card_count`",
            "up to 100",
            "default 25",
            "`compact: true`",
            "links.card_image",
        ] {
            assert!(text.contains(phrase), "{phrase}: {text}");
        }
        let numbers: Vec<String> = (1..=90).map(|n| format!("cn:{n}")).collect();
        let filter = format!("set:cmr unique:prints ({})", numbers.join(" or "));
        assert!(
            filter.chars().count() <= MAX_FILTER_CHARS,
            "{}",
            filter.len()
        );
        assert!(validate(&input(&[], Some(&filter))).is_ok());
        // …and the listing's own compiler takes it (its byte and token bounds).
        assert!(crate::scryfall::search::parse(&filter, crate::db::Dialect::Sqlite).is_ok());
    }

    /// Every other place that teaches listing a set's cards says the same recipe — without
    /// `unique:prints` the default `unique:cards` folds a card's variants in the set.
    #[test]
    fn every_description_teaching_the_set_walk_says_unique_prints() {
        for (tool, text) in [
            ("list_sets", super::super::sets::list_tool().description),
            ("get_set", super::super::sets::get_tool().description),
            ("list_releases", super::super::releases::tool().description),
        ] {
            let text = text.unwrap_or_default();
            assert!(text.contains("set:<code> unique:prints"), "{tool}: {text}");
        }
        let releases = super::super::releases::tool()
            .description
            .unwrap_or_default();
        assert!(releases.contains("order:number"), "{releases}");
    }

    /// `search_cards`' own description teaches the same set recipe and the compact option
    /// (the server instructions used to repeat it; the description is its one home now).
    #[test]
    fn the_description_teaches_unique_prints_for_a_set_and_compact() {
        let text = tool().description.unwrap_or_default();
        for phrase in [
            "set:<code> unique:prints",
            "unique:prints (cn:1 or cn:12",
            "compact: true",
            "links.card_image",
            "pass every card the user mentioned in one call",
            "the newest printing of that name unless the query named a set",
        ] {
            assert!(text.contains(phrase), "{phrase}");
        }
        assert!(
            crate::mcp::server::INSTRUCTIONS.contains("one call for all the names the user gave")
        );
    }

    /// `compact` is one input with one meaning on the three listing tools: the two card
    /// listings share one doc; `list_holdings`' rows only ever carried `url`, so its doc
    /// names just that — never `image_url` / `set_name`, which a held row never had.
    #[test]
    fn compact_is_documented_accurately_on_the_three_listings() {
        let doc = |schema: std::sync::Arc<rmcp::model::JsonObject>| {
            schema["properties"]["compact"]["description"]
                .as_str()
                .expect("a compact description")
                .to_string()
        };
        let search = doc(input_schema::<SearchCardsInput>());
        assert_eq!(
            search,
            doc(input_schema::<super::super::printings::ListPrintingsInput>())
        );
        assert!(search.contains("`links`"), "{search}");
        let held = doc(input_schema::<super::super::holdings_list::ListHoldingsInput>());
        for phrase in ["`links`", "`{id}`", "`url`", "`no_image: true`"] {
            assert!(held.contains(phrase), "{phrase}: {held}");
        }
        for wrong in ["image_url", "set_name"] {
            assert!(!held.contains(wrong), "{wrong}: {held}");
        }
        // Every listing's description says how an imageless compact card is marked.
        for description in [
            tool().description.unwrap_or_default(),
            super::super::printings::tool()
                .description
                .unwrap_or_default(),
            super::super::holdings_list::tool()
                .description
                .unwrap_or_default(),
        ] {
            assert!(description.contains("`no_image: true`"), "{description}");
        }
    }

    #[test]
    fn a_word_outside_the_name_pins_the_printing() {
        assert!(matched_by_name_alone("sol ring", "Sol Ring"));
        assert!(matched_by_name_alone("RING sol", "Sol Ring"));
        assert!(matched_by_name_alone("  sol  ", "Sol Ring"));
        assert!(!matched_by_name_alone("sol ring cmr", "Sol Ring"));
        assert!(!matched_by_name_alone("cmr 129", "Sol Ring"));
    }
}
