//! `search_cards`: resolve several card names at once through the universal search's card
//! leg ([`crate::handlers::catalog::search_cards`]) — every word an order-independent name
//! substring, where a word the name lacks may name the printing's set or be its collector
//! number ("sol ring cmr", "cmr 129"). One distinct name per hit.
//!
//! **Which printing represents a name** follows the importers, not the search box: the card
//! leg's own representative is the fold's pick (lowest id — usually the oldest printing),
//! which is right for a suggestion list but wrong for "add a Sol Ring". So a hit the query
//! matched **by name alone** (every word is in the card's name — the card leg's
//! `by_name_alone` rule, re-checked per card in Rust) is replaced by the newest non-foil-★
//! printing of that exact name, through the bare-name rule the collection and deck
//! importers share ([`resolve_newest_printing_by_name`]). A hit that needed a set or
//! collector-number word keeps the printing that word picked. Bounded: one batched resolve
//! and one batched fetch for the whole call, however many queries it carries.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use std::collections::{HashMap, HashSet};

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::collection_import::reconcile::resolve_newest_printing_by_name;
use crate::entities::card;
use crate::error::AppError;
use crate::handlers::catalog::search_cards;
use crate::handlers::shared::{CardResponse, set_name_map};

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
         as one printing: the newest printing of that name unless the query named a set — \
         put a set code (and optionally a collector number) in the query to get that set's \
         printing. Use the returned `id` as `card_id` in the other tools. To see every \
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
    let mut hits: Vec<(String, Result<Vec<CardResponse>, AppError>)> =
        Vec::with_capacity(queries.len());
    for query in queries {
        let group = search_cards(ctx.state, &game, &query, limit, &set_names).await;
        hits.push((query, group.map(|group| group.data)));
    }

    // Every name a query matched by name alone gets its newest printing — one batched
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
        .map(|(query, cards)| match cards {
            Ok(cards) => QueryResult {
                cards: cards
                    .into_iter()
                    .map(|card| {
                        let card = match newest.get(&card.name) {
                            Some(newest) if matched_by_name_alone(&query, &card.name) => {
                                newest.clone()
                            }
                            _ => card,
                        };
                        ctx.links.summary(&game, card)
                    })
                    .collect(),
                query,
                error: None,
            },
            Err(error) => QueryResult {
                query,
                cards: Vec::new(),
                error: Some(app_error_message(&error)),
            },
        })
        .collect();
    Ok(SearchCardsOutput { results })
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
    use super::matched_by_name_alone;

    #[test]
    fn a_word_outside_the_name_pins_the_printing() {
        assert!(matched_by_name_alone("sol ring", "Sol Ring"));
        assert!(matched_by_name_alone("RING sol", "Sol Ring"));
        assert!(matched_by_name_alone("  sol  ", "Sol Ring"));
        assert!(!matched_by_name_alone("sol ring cmr", "Sol Ring"));
        assert!(!matched_by_name_alone("cmr 129", "Sol Ring"));
    }
}
