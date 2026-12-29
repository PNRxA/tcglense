//! `get_deck_tokens`: the tokens and emblems one of the caller's decks makes, and
//! which of them its commander does — the deck page's own token analysis, without prices and
//! links. Ownership is `load_deck`'s, first. Or, for a seat with only a commander, the same
//! analysis over that one card.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    handlers::{
        decks::{
            AnalysisEntry, CardFacts, CommanderTokens, DeckAnalysisInput, analyse_commander_tokens,
            owned_deck_commander_tokens,
        },
        shared::load_card,
    },
    mcp::tools::{
        ToolContext, ToolFailure, input_schema, item_id, rate::ANALYSIS, read_only, resolve_deck_id,
    },
    printers::print::MAX_CARD_ID_CHARS,
};

pub(super) const NAME: &str = "get_deck_tokens";

/// Most of a token's sources named; the count stays exact.
const MAX_SOURCES: usize = 5;

/// Exactly one of the two.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub(super) struct Input {
    /// A seat's `deck_id`, or one from list_decks.
    #[serde(default)]
    #[schemars(with = "i64", range(min = 1))]
    deck_id: Option<i64>,
    /// Or one card: a seat's `commander_card_id`, or a card's id from a lookup.
    #[serde(default)]
    #[schemars(with = "String", length(min = 1, max = MAX_CARD_ID_CHARS))]
    card_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct Output {
    /// The deck's commander, or both partners. Absent when it has none, and for one card.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    commanders: Vec<String>,
    tokens: Vec<Token>,
    /// Cards whose tokens aren't known yet: above 0, the list may be incomplete.
    unchecked_count: i64,
}

#[derive(Debug, Serialize)]
struct Token {
    name: String,
    type_line: Option<String>,
    /// Absent when the catalog has no printing of it (then only a custom slip can show it).
    #[serde(skip_serializing_if = "Option::is_none")]
    card: Option<TokenCard>,
    /// The deck's commander makes it, whether or not `made_by` has room to say so.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    made_by_commander: bool,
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
        "The tokens and emblems one of the player's own decks makes, with the cards that make \
         each: first the ones its commander makes (`made_by_commander`), then most-made first. \
         Or, with a `card_id` instead of a `deck_id`, the ones that card makes. A token's \
         `card_id` can be proposed directly.",
        input_schema::<Input>(),
    )
    .with_annotations(read_only("Deck tokens"))
}

pub(super) async fn run(
    ctx: &ToolContext<'_>,
    game: &str,
    input: Input,
) -> Result<Output, ToolFailure> {
    let made = match (input.deck_id, input.card_id) {
        (Some(deck_id), None) => {
            let deck_id = resolve_deck_id(deck_id)?;
            // The deck page's analysis reads' budget, as every tool doing that work.
            ANALYSIS.charge(ctx, NAME).await?;
            owned_deck_commander_tokens(ctx.state, ctx.principal.user.id, game, deck_id).await?
        }
        (None, Some(card_id)) => {
            let card_id = item_id("card_id", &card_id, MAX_CARD_ID_CHARS)?;
            made_by_card(ctx, game, card_id).await?
        }
        _ => return Err(ToolFailure::new("give exactly one of deck_id or card_id")),
    };
    let mut tokens = made.tokens.tokens;
    tokens.sort_by_key(|token| !made.commander_keys.contains(&token.key));
    Ok(Output {
        commanders: made.commanders,
        unchecked_count: made.tokens.unchecked_count,
        tokens: tokens
            .into_iter()
            .map(|token| Token {
                made_by_commander: made.commander_keys.contains(&token.key),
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

/// One card's tokens: the deck analysis over a deck of just that card.
async fn made_by_card(
    ctx: &ToolContext<'_>,
    game: &str,
    card_id: &str,
) -> Result<CommanderTokens, ToolFailure> {
    let card = load_card(ctx.state, game, card_id).await?;
    let alone = DeckAnalysisInput {
        sections: Vec::new(),
        entries: vec![AnalysisEntry {
            facts: CardFacts::from(&card),
            section_id: 0,
            quantity: 1,
            foil_quantity: 0,
        }],
    };
    Ok(analyse_commander_tokens(ctx.state, game, None, &alone).await?)
}
