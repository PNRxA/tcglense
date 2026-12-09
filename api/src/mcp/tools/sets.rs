//! `list_sets` / `get_set`: the catalog's sets, through the set list's query
//! ([`crate::handlers::catalog::set_rows`], `GET /sets`) and the set page's
//! ([`crate::handlers::catalog::set_detail`], `GET /sets/{code}`, plus the by-drop and
//! by-sub-type groupings' cores, `set_drop_page` / `set_subtype_page`). Read-only, over the
//! public catalog.
//!
//! The REST set list has no filters — it answers every set, newest first — so `list_sets`
//! narrows that one list in memory (name words or the exact code, and the set type) and
//! pages it, with the exact `total`. Only the returned page is dressed as a tile, through
//! the bounded seams the universal search's set leg uses
//! ([`crate::handlers::catalog::dress_sets_in`]): `/sets` dresses every set with whole-game
//! scans it can afford under the CDN, and an uncached tool call must not pay them. `get_set` never lists a set's cards: they are read with
//! `search_cards` and a `set:<code> unique:prints` filter (the tool's default folds a card's
//! printings in the set into one row), which the description says.

use std::collections::BTreeMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::entities::card_set;
use crate::handlers::catalog::{
    ListParams, SetResponse, dress_sets_in, set_detail, set_drop_page, set_rows, set_subtype_page,
};
use crate::handlers::shared::{MAX_DROP_PAGE_SIZE, load_set, require_game};

use super::super::dto::Links;
use super::{
    ToolContext, ToolFailure, check_len, check_range, input_schema, read_only, required,
    resolve_game, trimmed,
};

pub const LIST_NAME: &str = "list_sets";
pub const GET_NAME: &str = "get_set";
/// Longest `query`, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 100;
/// Longest `set_type`, in characters.
pub const MAX_SET_TYPE_CHARS: usize = 50;
/// Longest `code`, in characters.
pub const MAX_CODE_CHARS: usize = 20;
/// Longest `drop` filter, in characters.
pub const MAX_DROP_CHARS: usize = 100;
/// Sets when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 25;
/// Most sets one call returns.
pub const MAX_LIMIT: u8 = 100;
/// Highest `page` accepted.
pub const MAX_PAGE: u32 = 1_000;
/// Drops per `drops_page`.
pub const DROP_PAGE_SIZE: u64 = 10;
/// Most cards listed per drop (`card_count` is exact).
pub const MAX_DROP_CARDS: usize = 30;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListSetsInput {
    /// Words in the set's name (every word must appear, in any order), or its exact code,
    /// e.g. "bloomburrow" or "blb". Omit to list every set.
    #[schemars(length(max = 100))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub query: Option<String>,
    /// Only sets of this type, exactly as a result's `set_type` reads, e.g. "expansion",
    /// "commander", "masters" (`set_types` lists them).
    #[schemars(length(max = 50))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set_type: Option<String>,
    /// Most sets to return (1–100, default 25).
    #[schemars(range(min = 1, max = 100))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page of `limit` sets (default 1).
    #[schemars(range(min = 1, max = 1000))]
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
pub struct GetSetInput {
    /// The set's code, e.g. "blb" (list_sets, or a card's `set_code`).
    #[schemars(length(min = 1, max = 20))]
    pub code: String,
    /// For a set grouped into drops (`has_drops`): which page of 10 drops (default 1).
    #[schemars(range(min = 1, max = 1000))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub drops_page: Option<u32>,
    /// For a set grouped into drops: only drops whose title contains this text.
    #[schemars(length(max = 100))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub drop: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// One set, as the set tools report it.
#[derive(Debug, Serialize)]
pub struct SetSummary {
    /// The set's code: get_set's `code`, search_cards' `set:<code>`.
    pub code: String,
    pub name: String,
    /// "expansion", "core", "commander", "masters", "promo", "token", …
    pub set_type: Option<String>,
    pub released_at: Option<String>,
    /// Printings the set's card list shows.
    pub card_count: i32,
    /// The set this one belongs to (a set's tokens or promos name their main set).
    pub parent_set_code: Option<String>,
    /// Its cards are grouped into drops (get_set lists them).
    pub has_drops: bool,
    /// What one of those groups is called ("drop", "treatment"); `null` without drops.
    pub drop_noun: Option<String>,
    /// It has specially treated printings (borderless, showcase, …) — get_set's `subtypes`.
    pub has_subtypes: bool,
    /// An absolute link to the set's page on the site.
    pub url: String,
}

impl SetSummary {
    fn new(links: &Links, game: &str, set: SetResponse) -> Self {
        Self {
            url: links.set_page(game, &set.code),
            code: set.code,
            name: set.name,
            set_type: set.set_type,
            released_at: set.released_at,
            card_count: set.card_count,
            parent_set_code: set.parent_set_code,
            has_drops: set.has_drops,
            drop_noun: set.drop_noun,
            has_subtypes: set.has_subtypes,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ListSetsOutput {
    /// Newest first.
    pub sets: Vec<SetSummary>,
    /// Sets matching the filters (exact).
    pub total: usize,
    pub page: u32,
    /// Whether a later `page` has more.
    pub has_more: bool,
    /// Every set type among the sets matching `query`, with how many sets have it.
    pub set_types: BTreeMap<String, usize>,
}

#[derive(Debug, Serialize)]
pub struct GetSetOutput {
    pub set: SetSummary,
    /// The set's printings by treatment (Normal, Borderless, Showcase, …) with how many of
    /// each; `null` when the set has no special treatments.
    pub subtypes: Option<Vec<SubtypeLine>>,
    /// A page of the set's drops; `null` when the set is not grouped into drops.
    pub drops: Option<DropsOut>,
    /// How to read the set's cards.
    pub note: String,
}

#[derive(Debug, Serialize)]
pub struct SubtypeLine {
    pub slug: Option<String>,
    pub title: String,
    /// Printings with this treatment.
    pub card_count: usize,
}

#[derive(Debug, Serialize)]
pub struct DropsOut {
    pub page: u64,
    /// Drops matching `drop` (exact).
    pub total: u64,
    /// Whether a later `drops_page` has more.
    pub has_more: bool,
    pub drops: Vec<DropLine>,
}

#[derive(Debug, Serialize)]
pub struct DropLine {
    /// `null` for the catch-all "Other" group.
    pub slug: Option<String>,
    pub title: String,
    /// The drop's release date; `null` when its cards carry none (or for "Other").
    pub released_at: Option<String>,
    /// Printings in the drop.
    pub card_count: usize,
    /// Each distinct card at its cheapest printing anywhere in the catalog, summed, USD;
    /// `null` when nothing is priced.
    pub cheapest_prints_usd: Option<String>,
    /// The drop's printings, collector-number order (at most 30).
    pub cards: Vec<DropCard>,
    pub cards_truncated: bool,
    /// An absolute link to the drop on the set's page (`null` for "Other").
    pub url: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DropCard {
    /// The printing's `card_id`.
    pub id: String,
    pub name: String,
    pub collector_number: String,
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "Browse the catalog's sets (expansions, Commander sets, Secret Lair, promos, tokens, …), \
         newest first, optionally narrowed by name words or exact code (`query`) and \
         `set_type`. Returns a page of sets with the exact `total`, `has_more`, and the set \
         types among the matches. Use a set's `code` with get_set for its detail, and with \
         search_cards (filter set:<code> unique:prints) for its cards.",
        input_schema::<ListSetsInput>(),
    )
    .with_title("List sets")
    .with_annotations(read_only("List sets"))
}

pub fn get_tool() -> Tool {
    Tool::new(
        GET_NAME,
        "Read one set by its `code`: its detail, its printings grouped by treatment \
         (`subtypes`: Normal, Borderless, Showcase, … with counts; null when the set has no \
         special treatments) and, for a set grouped into drops such as Secret Lair \
         (`has_drops`), a page of 10 drops (`drops_page`, optionally narrowed by title with \
         `drop`), each with its release date, its printings (at most 30 listed, \
         `card_count` exact) and a cheapest-printings total. It does not list the set's \
         cards: read them with search_cards and the filter set:<code> unique:prints \
         (`unique:prints` keeps every printing — without it a card's variants in the set \
         collapse into one row — so paging to the end matches the set's `card_count`; add \
         order:number for collector order and more terms to narrow), and look up collector \
         numbers with set:<code> unique:prints (cn:1 or cn:2 …).",
        input_schema::<GetSetInput>(),
    )
    .with_title("Get set")
    .with_annotations(read_only("Get set"))
}

/// The validated `list_sets` filters.
struct SetFilter {
    /// Lower-cased query words.
    words: Vec<String>,
    /// The whole query, lower-cased (a code matches it exactly).
    code: Option<String>,
    set_type: Option<String>,
    limit: usize,
    page: u32,
}

fn list_filter(input: &ListSetsInput) -> Result<SetFilter, ToolFailure> {
    let query = trimmed(input.query.as_deref());
    let set_type = trimmed(input.set_type.as_deref());
    if let Some(query) = query {
        check_len("query", query, MAX_QUERY_CHARS)?;
    }
    if let Some(set_type) = set_type {
        check_len("set_type", set_type, MAX_SET_TYPE_CHARS)?;
    }
    let limit = check_range("limit", input.limit.unwrap_or(DEFAULT_LIMIT), MAX_LIMIT)?;
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;
    let lower = query.map(str::to_lowercase);
    Ok(SetFilter {
        words: lower
            .as_deref()
            .map(|q| q.split_whitespace().map(str::to_string).collect())
            .unwrap_or_default(),
        code: lower,
        set_type: set_type.map(str::to_lowercase),
        limit: usize::from(limit),
        page,
    })
}

impl SetFilter {
    /// Name words (every one, as a substring) or the whole query as the exact code.
    fn matches_query(&self, set: &card_set::Model) -> bool {
        let Some(code) = &self.code else {
            return true;
        };
        if set.code.to_lowercase() == *code {
            return true;
        }
        let name = set.name.to_lowercase();
        self.words.iter().all(|word| name.contains(word.as_str()))
    }

    fn matches_type(&self, set: &card_set::Model) -> bool {
        self.set_type.as_deref().is_none_or(|wanted| {
            set.set_type
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(wanted))
        })
    }
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListSetsInput,
) -> Result<ListSetsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let filter = list_filter(&input)?;
    let named: Vec<card_set::Model> = set_rows(ctx.state, &game)
        .await?
        .into_iter()
        .filter(|set| filter.matches_query(set))
        .collect();
    let mut set_types: BTreeMap<String, usize> = BTreeMap::new();
    for set in &named {
        if let Some(set_type) = &set.set_type {
            *set_types.entry(set_type.clone()).or_default() += 1;
        }
    }
    let matching: Vec<card_set::Model> = named
        .into_iter()
        .filter(|set| filter.matches_type(set))
        .collect();
    let total = matching.len();
    let start = (filter.page as usize - 1).saturating_mul(filter.limit);
    let page: Vec<card_set::Model> = matching
        .into_iter()
        .skip(start)
        .take(filter.limit)
        .collect();
    let sets: Vec<SetSummary> = dress_sets_in(ctx.state, &game, page)
        .await?
        .into_iter()
        .map(|set| SetSummary::new(ctx.links, &game, set))
        .collect();
    Ok(ListSetsOutput {
        has_more: start.saturating_add(sets.len()) < total,
        sets,
        total,
        page: filter.page,
        set_types,
    })
}

pub async fn get(ctx: &ToolContext<'_>, input: GetSetInput) -> Result<GetSetOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let code = required("code", &input.code, MAX_CODE_CHARS)?;
    let drop = trimmed(input.drop.as_deref());
    if let Some(drop) = drop {
        check_len("drop", drop, MAX_DROP_CHARS)?;
    }
    let drops_page = check_range("drops_page", input.drops_page.unwrap_or(1), MAX_PAGE)?;
    let game_meta = require_game(&game)?;

    let row = load_set(ctx.state, &game, code).await?;
    let set = set_detail(ctx.state, &game, row.clone()).await?;
    if !set.has_drops && (drop.is_some() || input.drops_page.is_some()) {
        return Err(ToolFailure::new(format!(
            "set '{}' is not grouped into drops, so `drop` and `drops_page` do not apply",
            set.code
        )));
    }

    let subtypes = if set.has_subtypes {
        // Every sub-type in one page (there are a handful); only the counts are kept.
        let params = ListParams {
            page: Some(1),
            page_size: Some(MAX_DROP_PAGE_SIZE),
            ..ListParams::default()
        };
        Some(
            set_subtype_page(ctx.state, game_meta, &row, &params)
                .await?
                .data
                .into_iter()
                .map(|group| SubtypeLine {
                    slug: group.slug,
                    title: group.title,
                    card_count: group.card_count,
                })
                .collect(),
        )
    } else {
        None
    };

    let drops = if set.has_drops {
        let params = ListParams {
            page: Some(u64::from(drops_page)),
            page_size: Some(DROP_PAGE_SIZE),
            drop: drop.map(str::to_string),
            ..ListParams::default()
        };
        let page = set_drop_page(ctx.state, game_meta, &row, &params).await?;
        Some(DropsOut {
            page: page.page,
            total: page.total,
            has_more: page.has_more,
            drops: page
                .data
                .into_iter()
                .map(|group| {
                    let url = group
                        .slug
                        .is_some()
                        .then(|| ctx.links.drop_page(&game, &set.code, &group.title));
                    let cards_truncated = group.cards.len() > MAX_DROP_CARDS;
                    DropLine {
                        slug: group.slug,
                        title: group.title,
                        released_at: group.released_at,
                        card_count: group.card_count,
                        cheapest_prints_usd: group.cheapest_prints_usd,
                        cards: group
                            .cards
                            .into_iter()
                            .take(MAX_DROP_CARDS)
                            .map(|card| DropCard {
                                id: card.id,
                                name: card.name,
                                collector_number: card.collector_number,
                            })
                            .collect(),
                        cards_truncated,
                        url,
                    }
                })
                .collect(),
        })
    } else {
        None
    };

    let note = format!(
        "This lists no cards: call search_cards with the filter set:{} unique:prints to read \
         every printing (paging to the end matches card_count).",
        set.code
    );
    Ok(GetSetOutput {
        set: SetSummary::new(ctx.links, &game, set),
        subtypes,
        drops,
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(query: Option<&str>, set_type: Option<&str>, limit: Option<u8>) -> ListSetsInput {
        ListSetsInput {
            query: query.map(str::to_string),
            set_type: set_type.map(str::to_string),
            limit,
            page: None,
            game: None,
        }
    }

    fn set(code: &str, name: &str, set_type: Option<&str>) -> card_set::Model {
        card_set::Model {
            id: 0,
            game: "mtg".to_string(),
            code: code.to_string(),
            name: name.to_string(),
            set_type: set_type.map(str::to_string),
            released_at: None,
            card_count: 0,
            digital: false,
            icon_svg_uri: None,
            parent_set_code: None,
            external_id: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn list_caps_refuse_the_whole_call() {
        assert!(list_filter(&input(None, None, Some(0))).is_err());
        assert!(list_filter(&input(None, None, Some(101))).is_err());
        assert!(list_filter(&input(Some(&"x".repeat(101)), None, None)).is_err());
        assert!(list_filter(&input(None, Some(&"x".repeat(51)), None)).is_err());
        let mut paged = input(None, None, None);
        paged.page = Some(0);
        assert!(list_filter(&paged).is_err());
        assert_eq!(list_filter(&input(None, None, None)).unwrap().limit, 25);
    }

    #[test]
    fn a_query_matches_every_name_word_or_the_exact_code() {
        let filter = list_filter(&input(Some(" Base  dummy "), None, None)).unwrap();
        assert!(filter.matches_query(&set("dmb", "Dummy Base Set", None)));
        assert!(!filter.matches_query(&set("dmu", "Dummy Universe", None)));
        let code = list_filter(&input(Some("DMU"), None, None)).unwrap();
        assert!(code.matches_query(&set("dmu", "Dummy Universe", None)));
        // A code is matched whole, never as a substring.
        let partial = list_filter(&input(Some("dm"), None, None)).unwrap();
        assert!(!partial.matches_query(&set("dmu", "Universe", None)));

        let typed = list_filter(&input(None, Some("Expansion"), None)).unwrap();
        assert!(typed.matches_type(&set("dmb", "Dummy", Some("expansion"))));
        assert!(!typed.matches_type(&set("dmb", "Dummy", Some("core"))));
        assert!(!typed.matches_type(&set("dmb", "Dummy", None)));
    }
}
