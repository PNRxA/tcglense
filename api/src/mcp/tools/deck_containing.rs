//! `find_decks_with_card`: which of the user's decks contain a card — the card page's "in your
//! decks" read (`GET /api/decks/{game}/containing/{id}`) through its core
//! ([`decks_containing_for`]). Containment is at gameplay identity: **any printing** of the
//! card counts, and the copies are split between the deck proper and the maybeboard, with the
//! exact printings behind them.
//!
//! A read in the General class (as on REST). Bounded at [`MAX_DECKS`] decks, most recently
//! updated first, with the exact count.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::decks::decks_containing_for;
use crate::handlers::shared::{CardResponse, load_card};

use super::super::dto::CardLine;
use super::deck_cards::MAX_CARD_ID_CHARS;
use super::decks::{DeckSummary, ListedDeck};
use super::{ToolContext, ToolFailure, input_schema, read_only, required, resolve_game};

pub const NAME: &str = "find_decks_with_card";
/// Most decks one answer lists; `total` is exact.
pub const MAX_DECKS: usize = 100;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct FindDecksWithCardInput {
    /// The card's `card_id` (from search_cards or list_printings). Any printing of the card
    /// counts.
    #[schemars(length(min = 1, max = 200))]
    pub card_id: String,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FindDecksWithCardOutput {
    /// The card asked about (the exact printing named).
    pub card: CardLine,
    /// The user's decks holding any printing of it, most recently updated first.
    pub decks: Vec<DeckWithCard>,
    /// How many decks hold it in all.
    pub total: usize,
    /// Whether `decks` was cut at 100.
    pub truncated: bool,
    /// The user's decks left out of this search because they are in play against you at the
    /// online table (listed whatever the card; searchable again when that game ends).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_searched: Vec<i32>,
}

/// One deck holding the card.
#[derive(Debug, Serialize)]
pub struct DeckWithCard {
    /// The deck's summary as list_decks gives it (the description cut to 200 characters).
    pub deck: ListedDeck,
    /// Copies (regular + foil, any printing) in the deck proper — maybeboards excluded.
    pub quantity: i64,
    /// Copies in the deck's maybeboard sections: a deck with only these is considering the
    /// card, not running it.
    pub maybeboard_quantity: i64,
    /// The exact printings behind those copies, most copies first.
    pub printings: Vec<PrintingCopies>,
}

/// One exact printing a deck holds of the card.
#[derive(Debug, Serialize)]
pub struct PrintingCopies {
    pub card_id: String,
    pub set_code: String,
    pub collector_number: String,
    /// Copies of this printing (regular + foil, maybeboard included).
    pub quantity: i64,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Which of the user's decks contain a card (`card_id` from search_cards) — any printing \
         of it counts. Each deck comes with its summary (as list_decks gives it: the description \
         cut to 200 characters), the copies in \
         the deck proper (`quantity`) and in its maybeboards (`maybeboard_quantity`, counted \
         apart: a deck with only those is still considering the card), and the exact printings \
         behind them. Most recently updated deck first, up to 100 with the exact `total`; no \
         deck holding it is an empty list. A deck in play against you at an online play table \
         is not searched until that game ends: it is listed in `not_searched` whatever the \
         card.",
        input_schema::<FindDecksWithCardInput>(),
    )
    .with_title("Find decks with card")
    .with_annotations(read_only("Find decks with card"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: FindDecksWithCardInput,
) -> Result<FindDecksWithCardOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let card_id = required("card_id", &input.card_id, MAX_CARD_ID_CHARS)?;
    // The REST route's own lookup: an unknown card is its "card '…' not found".
    let card = load_card(ctx.state, &game, card_id).await?;
    let mut found = decks_containing_for(ctx.state, ctx.principal.user.id, &game, &card).await?;
    // The deck seal: a deck in play against the caller's assistant is not searched at all —
    // left out whatever it holds, and named in `not_searched` whatever the card, so the answer
    // says nothing about its contents.
    let not_searched = ctx.seal.own(ctx.principal.user.id);
    found.retain(|found| !ctx.seal.is_sealed(found.deck.id));

    let total = found.len();
    let decks = found
        .into_iter()
        .take(MAX_DECKS)
        .map(|found| DeckWithCard {
            // The listings' summary: the description cut as list_decks cuts it.
            deck: DeckSummary::new(ctx.links, found.deck).listed_for(&ctx.seal),
            quantity: found.quantity,
            maybeboard_quantity: found.maybeboard_quantity,
            printings: found
                .printings
                .into_iter()
                .map(|printing| PrintingCopies {
                    card_id: printing.id,
                    set_code: printing.set_code,
                    collector_number: printing.collector_number,
                    quantity: printing.quantity,
                })
                .collect(),
        })
        .collect();
    Ok(FindDecksWithCardOutput {
        card: CardLine::from(CardResponse::from(card)),
        decks,
        total,
        truncated: total > MAX_DECKS,
        not_searched,
    })
}
