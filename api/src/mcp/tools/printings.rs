//! `list_printings`: every printing of one card — the card itself, then its other
//! printings newest first, through the `/prints` core
//! ([`crate::handlers::catalog::other_printings`]).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::catalog::other_printings;
use crate::handlers::shared::{CardResponse, load_card};

use super::super::dto::CardSummary;
use super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};

pub const NAME: &str = "list_printings";
/// Most printings one call returns (the card itself included); more sets `truncated`.
pub const MAX_PRINTINGS: usize = 60;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListPrintingsInput {
    /// The `id` of any printing of the card, as returned by search_cards.
    #[schemars(length(min = 1, max = 200))]
    pub card_id: String,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListPrintingsOutput {
    /// The requested printing first, then the card's other printings, newest first.
    pub printings: Vec<CardSummary>,
    /// Whether more printings exist than were returned.
    pub truncated: bool,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "List every printing (set, collector number, prices) of one card, given the `id` of \
         any of its printings. The requested printing comes first, then the others newest \
         first. Use it when the user names a specific set, artwork or version.",
        input_schema::<ListPrintingsInput>(),
    )
    .with_title("List printings")
    .with_annotations(read_only("List printings"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ListPrintingsInput,
) -> Result<ListPrintingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let card_id = input.card_id.trim();
    if card_id.is_empty() {
        return Err(ToolFailure::new("card_id must not be empty"));
    }
    let card = load_card(ctx.state, &game, card_id).await?;
    let others = other_printings(ctx.state, &game, &card).await?;

    let mut printings = Vec::with_capacity(others.len().min(MAX_PRINTINGS) + 1);
    printings.push(CardResponse::from(card));
    let truncated = others.len() + 1 > MAX_PRINTINGS;
    printings.extend(others.into_iter().take(MAX_PRINTINGS - 1));
    Ok(ListPrintingsOutput {
        printings: printings
            .into_iter()
            .map(|card| ctx.links.summary(&game, card))
            .collect(),
        truncated,
    })
}
