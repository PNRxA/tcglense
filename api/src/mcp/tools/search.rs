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
//! collector-number word keeps the printing that word picked.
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
use crate::handlers::catalog::search_cards;
use crate::handlers::shared::{CardResponse, set_name_map};
use crate::scryfall::FOIL_STAR;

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
        .map(|(query, cards)| match cards {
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
                            ctx.links.summary(&game, card)
                        })
                        .collect(),
                    query,
                    error: None,
                }
            }
            Err(error) => QueryResult {
                query,
                cards: Vec::new(),
                error: Some(app_error_message(&error)),
            },
        })
        .collect();
    Ok(SearchCardsOutput { results })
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

    #[test]
    fn a_word_outside_the_name_pins_the_printing() {
        assert!(matched_by_name_alone("sol ring", "Sol Ring"));
        assert!(matched_by_name_alone("RING sol", "Sol Ring"));
        assert!(matched_by_name_alone("  sol  ", "Sol Ring"));
        assert!(!matched_by_name_alone("sol ring cmr", "Sol Ring"));
        assert!(!matched_by_name_alone("cmr 129", "Sol Ring"));
    }
}
