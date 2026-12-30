//! `find_cards`: the assistant's catalog search, over the card listing's own filter
//! ([`filter_cards`]). It stands in for the MCP server's `search_cards`, whose rows have no
//! type line, size, colours or text.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    handlers::catalog::{CardFilter, filter_cards},
    mcp::tools::{
        MAX_SEARCH_SYNTAX_CHARS, ToolFailure, check_len, check_range, input_schema, read_only,
        search::MAX_QUERY_CHARS, trimmed,
    },
    state::AppState,
};

use super::row::CardRow;

pub(super) const NAME: &str = "find_cards";
const DEFAULT_LIMIT: u8 = 15;
const MAX_LIMIT: u8 = 30;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub(super) struct Input {
    /// Words of the card's name, in any order: `krenko mob`.
    #[serde(default)]
    #[schemars(with = "String", length(max = MAX_QUERY_CHARS))]
    name: Option<String>,
    /// Search syntax every result must match: `t:token t:human`, `c:g` (colour), `pow=4 tou=4`,
    /// `kw:flying`, `o:"draw a card"` (rules text), `set:blb`, `art:squirrel` (slugs from
    /// search_art_tags), `otag:ramp` (slugs from search_oracle_tags), `!"Sol Ring"` (exact name).
    #[serde(default)]
    #[schemars(with = "String", length(max = MAX_SEARCH_SYNTAX_CHARS))]
    filter: Option<String>,
    /// Default 15.
    #[serde(default)]
    #[schemars(with = "u8", range(min = 1, max = MAX_LIMIT))]
    limit: Option<u8>,
}

#[derive(Debug, Serialize)]
pub(super) struct Output {
    cards: Vec<CardRow>,
    /// More matched: narrow the filter.
    has_more: bool,
}

pub(super) fn tool() -> Tool {
    Tool::new(
        NAME,
        "Find cards and tokens in the catalog by `name`, `filter` or both. Each card appears \
         once, as one matching printing, most played first; `unique:prints` in the filter lists \
         every printing. Tokens that share a name differ in size, colours or text. `card_id` can \
         be proposed directly.",
        input_schema::<Input>(),
    )
    .with_annotations(read_only("Find cards"))
}

pub(super) async fn run(state: &AppState, game: &str, input: Input) -> Result<Output, ToolFailure> {
    let limit = check_range("limit", input.limit.unwrap_or(DEFAULT_LIMIT), MAX_LIMIT)?;
    let name = trimmed(input.name.as_deref());
    let filter = trimmed(input.filter.as_deref());
    if name.is_none() && filter.is_none() {
        return Err(ToolFailure::new("give a name, a filter, or both"));
    }
    check_len("name", name.unwrap_or_default(), MAX_QUERY_CHARS)?;
    let filter = filter.unwrap_or_default();
    check_len("filter", filter, MAX_SEARCH_SYNTAX_CHARS)?;
    let filter = CardFilter::parse(game, filter, state.dialect())?;
    let found = filter_cards(state, game, &filter, name, 0, usize::from(limit)).await?;
    Ok(Output {
        cards: found.data.into_iter().map(CardRow::from).collect(),
        has_more: found.has_more,
    })
}
