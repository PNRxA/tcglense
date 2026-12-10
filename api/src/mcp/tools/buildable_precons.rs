//! `get_buildable_precons`: the catalog's preconstructed decks ranked by how much of each the
//! user's collection already holds — the REST `GET /api/collection/{game}/buildable/precons`
//! read through its core ([`buildable_precons_body`], the cached JSON body the route serves,
//! decoded here), so an assistant reads the ranking the app shows.
//!
//! The REST stances ride along unchanged: the precon browse's filters (`query`, `set`,
//! `type`); counts are copies of the deck proper (command zone + mainboard, never the
//! sideboard), owned by card — any printing, regular and foil together — capped at what the
//! list runs; the `share` is over the non-basic cards; the missing cost is at each card's
//! cheapest printing, `null` (never `"0.00"`) when nothing missing is priced, and a floor
//! while `missing_unpriced_cards` is above 0. The user's own decks are not subtracted.
//!
//! The REST route is in the per-user Analytics class, so the tool charges that class itself
//! ([`rate::BUILDABLE`]) after the argument checks and before any DB work. One precon's
//! missing cards are `get_needed_cards` / `get_buy_list` with `precon` (its `slug`).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::handlers::collection::{
    BuildablePrecon, BuildablePreconsParams, BuildableSort, buildable_precons_body,
};
use crate::handlers::shared::Page;

use super::super::dto::Links;
use super::precons::{MAX_QUERY_CHARS, MAX_SET_CHARS, MAX_TYPE_CHARS, PreconSummary};
use super::{
    ToolContext, ToolFailure, check_len, check_range, input_schema, rate, read_only, resolve_game,
    trimmed,
};

pub const NAME: &str = "get_buildable_precons";
/// Precons per page when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 10;
/// Most precons one page returns.
pub const MAX_LIMIT: u8 = 25;
/// Highest `page` accepted.
pub const MAX_PAGE: u32 = 1_000;

/// How the ranking is ordered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum RankSort {
    /// The share of the non-basic cards already owned, highest first.
    #[default]
    Share,
    /// Cheapest to finish: complete decks first, then by the missing cards' cost.
    Cost,
}

impl From<RankSort> for BuildableSort {
    fn from(sort: RankSort) -> Self {
        match sort {
            RankSort::Share => BuildableSort::Share,
            RankSort::Cost => BuildableSort::Cost,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetBuildablePreconsInput {
    /// Words in the deck's name (every word must appear, in any order), as search_precons.
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub query: Option<String>,
    /// Only decks from this set code, e.g. "cmm".
    #[schemars(length(max = 20))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set: Option<String>,
    /// Only decks of this type, exactly as get_catalog_info lists it, e.g. "Commander Deck".
    #[schemars(length(max = 100))]
    #[serde(default, rename = "type", alias = "deck_type")]
    #[schemars(with = "String")]
    pub deck_type: Option<String>,
    /// "share" (default: most of the non-basic cards already owned first) or "cost"
    /// (cheapest to finish first).
    #[serde(default)]
    #[schemars(with = "RankSort")]
    pub sort: Option<RankSort>,
    /// Precons per page (1–25, default 10).
    #[schemars(range(min = 1, max = 25))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page (1-based, default 1); `has_more` says whether to ask for the next.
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
pub struct GetBuildablePreconsOutput {
    pub sort: RankSort,
    /// This page of precons, best first by `sort`.
    pub precons: Vec<Buildable>,
    pub page: u64,
    /// How many precons match in all.
    pub total: u64,
    /// Whether a later page has more.
    pub has_more: bool,
}

/// One precon against the user's collection. Counts are copies of the deck proper (command
/// zone + mainboard).
#[derive(Debug, Serialize)]
pub struct Buildable {
    #[serde(flatten)]
    pub precon: PreconSummary,
    /// Copies the deck runs.
    pub total: i64,
    /// Copies the collection covers (any printing, regular and foil together, capped at what
    /// the deck runs).
    pub owned: i64,
    /// Copies still to get.
    pub missing_count: i64,
    /// Distinct cards still to get.
    pub missing_cards: i64,
    /// The same three counts over the cards that are not basic lands.
    pub nonbasic_total: i64,
    pub nonbasic_owned: i64,
    pub nonbasic_missing_count: i64,
    /// 0–1: `nonbasic_owned / nonbasic_total` (over every card for a deck of only basics).
    pub share: f64,
    /// The missing copies at each card's cheapest printing, USD; `null` when nothing missing
    /// is priced (or nothing is missing) — never free.
    pub missing_cheapest_usd: Option<String>,
    /// Missing cards with no price; while above 0, `missing_cheapest_usd` is a floor.
    pub missing_unpriced_cards: i64,
}

impl Buildable {
    pub fn new(links: &Links, game: &str, row: BuildablePrecon) -> Self {
        Self {
            precon: PreconSummary::new(links, game, row.precon),
            total: row.total,
            owned: row.owned,
            missing_count: row.missing_count,
            missing_cards: row.missing_cards,
            nonbasic_total: row.nonbasic_total,
            nonbasic_owned: row.nonbasic_owned,
            nonbasic_missing_count: row.nonbasic_missing_count,
            share: row.share,
            missing_cheapest_usd: row.missing_cheapest_usd,
            missing_unpriced_cards: row.missing_unpriced_cards,
        }
    }
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "What can the user build: the catalog's preconstructed decks ranked by how much of \
             each the user's collection already holds. Each precon (its `slug` works in \
             get_precon, create_deck's `from_precon`, and get_needed_cards / get_buy_list's \
             `precon`) gives `total` copies in the deck (command zone + mainboard, never the \
             sideboard), `owned` (any printing, regular and foil together, capped at what the \
             deck runs — the user's own decks are not subtracted), `missing_count` and \
             `missing_cards`, the same over the non-basic cards, `share` (0–1, of the \
             non-basic cards, so basic lands don't inflate it) and `missing_cheapest_usd` \
             (the missing copies at each card's cheapest printing; `null` means unpriced, \
             never free, and it is a floor while `missing_unpriced_cards` is above 0). \
             Filter by name words (`query`), `set` and `type` as search_precons; `sort` \
             \"share\" (default) or \"cost\" (cheapest to finish). Up to 25 a page with the \
             exact `total` and `has_more`. For one precon's missing cards call \
             get_needed_cards with `precon`, or get_buy_list with source \"precon\" for a \
             store-ready list. {}",
            rate::BUILDABLE.sentence()
        ),
        input_schema::<GetBuildablePreconsInput>(),
    )
    .with_title("Get buildable precons")
    .with_annotations(read_only("Get buildable precons"))
}

/// Validate a call before it runs: an out-of-range call is refused whole, before the charge.
fn params(input: &GetBuildablePreconsInput) -> Result<BuildablePreconsParams, ToolFailure> {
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
    Ok(BuildablePreconsParams {
        page: Some(u64::from(page)),
        page_size: Some(u64::from(limit)),
        q: query.map(str::to_string),
        set: set.map(str::to_string),
        include_related: None,
        deck_type: deck_type.map(str::to_string),
        sort: input.sort.unwrap_or_default().into(),
    })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetBuildablePreconsInput,
) -> Result<GetBuildablePreconsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let params = params(&input)?;
    // The REST route's Analytics class, charged before any read.
    rate::BUILDABLE.charge(ctx, NAME).await?;
    let body = buildable_precons_body(ctx.state, ctx.principal.user.id, &game, &params).await?;
    // Our own serialised payload: a failure to read it back is an internal error.
    let ranked: Page<BuildablePrecon> = serde_json::from_slice(&body)
        .map_err(|err| AppError::Internal(format!("decode cached buildable precons: {err}")))?;
    Ok(GetBuildablePreconsOutput {
        sort: input.sort.unwrap_or_default(),
        precons: ranked
            .data
            .into_iter()
            .map(|row| Buildable::new(ctx.links, &game, row))
            .collect(),
        page: ranked.page,
        total: ranked.total,
        has_more: ranked.has_more,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> GetBuildablePreconsInput {
        GetBuildablePreconsInput {
            query: None,
            set: None,
            deck_type: None,
            sort: None,
            limit: None,
            page: None,
            game: None,
        }
    }

    #[test]
    fn the_arguments_map_onto_the_rest_params_and_are_bounded() {
        let mut call = input();
        call.query = Some("  turtle  ".to_string());
        call.set = Some(" tmc ".to_string());
        call.deck_type = Some("Commander Deck".to_string());
        call.sort = Some(RankSort::Cost);
        let mapped = params(&call).expect("valid");
        assert_eq!(mapped.q.as_deref(), Some("turtle"));
        assert_eq!(mapped.set.as_deref(), Some("tmc"));
        assert_eq!(mapped.deck_type.as_deref(), Some("Commander Deck"));
        assert_eq!(mapped.sort, BuildableSort::Cost);
        assert_eq!(
            (mapped.page, mapped.page_size),
            (Some(1), Some(u64::from(DEFAULT_LIMIT)))
        );

        let mut bad = Vec::new();
        for (limit, page) in [
            (Some(0), None),
            (Some(26), None),
            (None, Some(0)),
            (None, Some(1_001)),
        ] {
            let mut call = input();
            call.limit = limit;
            call.page = page;
            bad.push(call);
        }
        let mut long = input();
        long.query = Some("x".repeat(MAX_QUERY_CHARS + 1));
        bad.push(long);
        let mut long_type = input();
        long_type.deck_type = Some("x".repeat(MAX_TYPE_CHARS + 1));
        bad.push(long_type);
        for call in bad {
            assert!(params(&call).is_err(), "{call:?}");
        }
    }

    #[test]
    fn deck_type_is_accepted_as_an_alias_of_type() {
        let call: GetBuildablePreconsInput =
            serde_json::from_value(serde_json::json!({ "deck_type": "Jumpstart" })).expect("parse");
        assert_eq!(call.deck_type.as_deref(), Some("Jumpstart"));
        let call: GetBuildablePreconsInput =
            serde_json::from_value(serde_json::json!({ "type": "Jumpstart" })).expect("parse");
        assert_eq!(call.deck_type.as_deref(), Some("Jumpstart"));
    }
}
