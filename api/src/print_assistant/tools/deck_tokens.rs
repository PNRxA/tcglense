//! `get_deck_tokens`: the tokens and emblems one of the caller's decks makes — the deck
//! page's own token analysis, without prices and links. Ownership is `load_deck`'s, first.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    handlers::decks::owned_deck_tokens,
    mcp::tools::{
        ToolContext, ToolFailure, input_schema, rate::ANALYSIS, read_only, resolve_deck_id,
    },
};

pub(super) const NAME: &str = "get_deck_tokens";

/// Most of a token's sources named; the count stays exact.
const MAX_SOURCES: usize = 5;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub(super) struct Input {
    /// A seat's `deck_id`, or one from list_decks.
    #[schemars(range(min = 1))]
    deck_id: i64,
}

#[derive(Debug, Serialize)]
pub(super) struct Output {
    tokens: Vec<Token>,
    /// Cards of the deck whose tokens aren't known yet: above 0, the list may be incomplete.
    unchecked_count: i64,
}

#[derive(Debug, Serialize)]
struct Token {
    name: String,
    type_line: Option<String>,
    /// Absent when the catalog has no printing of it (then only a custom slip can show it).
    #[serde(skip_serializing_if = "Option::is_none")]
    card: Option<TokenCard>,
    made_by: Vec<String>,
    made_by_count: i64,
}

#[derive(Debug, Serialize)]
struct TokenCard {
    card_id: String,
    set_code: String,
    collector_number: String,
    power: Option<String>,
    toughness: Option<String>,
    colors: Vec<String>,
    text: Option<String>,
}

pub(super) fn tool() -> Tool {
    Tool::new(
        NAME,
        "The tokens and emblems one of the player's own decks makes, most-made first, with the \
         cards that make each. A token's `card_id` can be proposed directly.",
        input_schema::<Input>(),
    )
    .with_annotations(read_only("Deck tokens"))
}

pub(super) async fn run(
    ctx: &ToolContext<'_>,
    game: &str,
    input: Input,
) -> Result<Output, ToolFailure> {
    let deck_id = resolve_deck_id(input.deck_id)?;
    // The deck page's analysis reads' budget, as every tool doing that work.
    ANALYSIS.charge(ctx, NAME).await?;
    let made = owned_deck_tokens(ctx.state, ctx.principal.user.id, game, deck_id).await?;
    Ok(Output {
        unchecked_count: made.unchecked_count,
        tokens: made
            .tokens
            .into_iter()
            .map(|token| Token {
                name: token.name,
                type_line: token.type_line,
                card: token.card.map(|card| TokenCard {
                    card_id: card.id,
                    set_code: card.set_code,
                    collector_number: card.collector_number,
                    power: card.power,
                    toughness: card.toughness,
                    colors: card.colors,
                    text: card.oracle_text,
                }),
                made_by: token
                    .sources
                    .into_iter()
                    .take(MAX_SOURCES)
                    .map(|source| source.name)
                    .collect(),
                made_by_count: token.source_count,
            })
            .collect(),
    })
}
