//! `search_cards`: resolve several card names at once through the universal search's card
//! leg ([`crate::handlers::catalog::search_cards`]) — every word an order-independent name
//! substring, where a word the name lacks may name the printing's set or be its collector
//! number ("sol ring cmr", "cmr 129"). One distinct name per hit, each as one representative
//! printing (the fold's representative, or the named set's printing when a set word picked one).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::catalog::search_cards;
use crate::handlers::shared::set_name_map;

use super::super::dto::CardSummary;
use super::{ToolContext, ToolFailure, app_error_message, input_schema, read_only, resolve_game};

pub const NAME: &str = "search_cards";
/// Most queries in one call.
pub const MAX_QUERIES: usize = 20;
/// Longest query, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 200;
/// Matches per query when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 5;
/// Most matches per query.
pub const MAX_LIMIT: u8 = 10;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchCardsInput {
    /// Card names to look up, one entry per card (1–20). Every word must appear in the
    /// name, in any order; a word may instead be a set code or a collector number, so
    /// "sol ring cmr" finds Sol Ring from Commander Legends and "cmr 129" finds that
    /// set's card 129.
    #[schemars(length(min = 1, max = 20), inner(length(min = 1, max = 200)))]
    pub queries: Vec<String>,
    /// Most matches to return per query (1–10, default 5).
    #[schemars(range(min = 1, max = 10))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchCardsOutput {
    pub results: Vec<QueryResult>,
}

#[derive(Debug, Serialize)]
pub struct QueryResult {
    pub query: String,
    pub cards: Vec<CardSummary>,
    /// Set when this one query could not run (the others still did).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Find cards in the TCGLense catalog by name. Pass every card the user mentioned in \
         one call (up to 20 queries); each query returns up to `limit` distinct cards, each \
         as one representative printing — put a set code (and optionally a collector \
         number) in the query to get that set's printing. Use the returned `id` as `card_id` in the other tools. To see every \
         printing of a card, call list_printings.",
        input_schema::<SearchCardsInput>(),
    )
    .with_title("Search cards")
    .with_annotations(read_only("Search cards"))
}

/// Validate the input before any query runs: an out-of-range call is rejected whole.
fn validate(input: &SearchCardsInput) -> Result<(Vec<String>, usize), ToolFailure> {
    if input.queries.is_empty() || input.queries.len() > MAX_QUERIES {
        return Err(ToolFailure::new(format!(
            "queries must contain between 1 and {MAX_QUERIES} entries"
        )));
    }
    let mut queries = Vec::with_capacity(input.queries.len());
    for query in &input.queries {
        let query = query.trim();
        let chars = query.chars().count();
        if chars == 0 || chars > MAX_QUERY_CHARS {
            return Err(ToolFailure::new(format!(
                "each query must be 1 to {MAX_QUERY_CHARS} characters"
            )));
        }
        queries.push(query.to_string());
    }
    let limit = input.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(ToolFailure::new(format!(
            "limit must be between 1 and {MAX_LIMIT}"
        )));
    }
    Ok((queries, limit as usize))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: SearchCardsInput,
) -> Result<SearchCardsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (queries, limit) = validate(&input)?;
    // The set map resolves the card leg's set words; load it once for every query.
    let set_names = set_name_map(ctx.state, &game).await?;

    // Sequential on purpose: each query is one bounded, indexed read, and a pile of 20
    // should not take 20 pool connections at once.
    let mut results = Vec::with_capacity(queries.len());
    for query in queries {
        let result = match search_cards(ctx.state, &game, &query, limit, &set_names).await {
            Ok(group) => QueryResult {
                query,
                cards: group
                    .data
                    .into_iter()
                    .map(|card| ctx.links.summary(&game, card))
                    .collect(),
                error: None,
            },
            Err(error) => QueryResult {
                query,
                cards: Vec::new(),
                error: Some(app_error_message(&error)),
            },
        };
        results.push(result);
    }
    Ok(SearchCardsOutput { results })
}
