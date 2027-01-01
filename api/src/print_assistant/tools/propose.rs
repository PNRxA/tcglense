//! `propose_prints`: how the model answers. It validates what it is given exactly as the print
//! routes will — the card exists, the slip passes the slip validator and fits on a strip — so
//! a proposal the person confirms is one that prints. A bad one is an error the model reads
//! and corrects. It queues nothing: there is no path from here to a printer.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::{
    handlers::printers::dto::{CustomSlipRequest, SlipArtRequest, SlipRequest},
    mcp::tools::{
        ToolFailure, cards_by_external_id, input_schema, item_id,
        printers::print::{CustomToken, helper_ids},
        read_only,
    },
    print_assistant::{
        AssistAnswer, MAX_PROPOSALS, Proposal,
        run_loop::{MAX_MESSAGE_CHARS, shown},
    },
    printers::print::{MAX_CARD_ID_CHARS, MAX_COPIES, check_copies, render_slip_for},
    state::AppState,
};

pub(super) const NAME: &str = "propose_prints";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub(super) struct Input {
    /// One short friendly sentence for the player about what you found.
    #[schemars(length(min = 1, max = MAX_MESSAGE_CHARS))]
    message: String,
    #[schemars(length(min = 1, max = MAX_PROPOSALS))]
    prints: Vec<Print>,
}

/// Exactly one of `card_id`, `helper` or `custom`.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(deny_unknown_fields)]
struct Print {
    /// A card's `id` from a lookup in this conversation; never one from memory.
    #[serde(default)]
    #[schemars(with = "String", length(min = 1, max = MAX_CARD_ID_CHARS))]
    card_id: Option<String>,
    /// A tabletop reminder in fixed wording; day_night prints both sides, ring is The Ring
    /// Tempts You.
    #[serde(default)]
    #[schemars(with = "String", extend("enum" = helper_ids()))]
    helper: Option<String>,
    /// A token with the text given here, for when no real card fits; Latin letters and common
    /// punctuation only.
    #[serde(default)]
    #[schemars(with = "CustomToken")]
    custom: Option<CustomToken>,
    /// Default 1.
    #[serde(default)]
    #[schemars(with = "i32", range(min = 1, max = MAX_COPIES))]
    copies: Option<i32>,
}

pub(super) fn tool() -> Tool {
    Tool::new(
        NAME,
        "Show the player what to print and finish. Nothing prints until they confirm. If an \
         entry is refused, fix it and call this again with every entry.",
        input_schema::<Input>(),
    )
    .with_annotations(read_only("Propose prints"))
}

pub(super) async fn run(
    state: &AppState,
    game: &str,
    input: Input,
) -> Result<AssistAnswer, ToolFailure> {
    let message = shown(&input.message);
    if message.is_empty() {
        return Err(ToolFailure::new("message can't be empty"));
    }
    if input.prints.is_empty() || input.prints.len() > MAX_PROPOSALS {
        return Err(ToolFailure::new(format!(
            "prints must have 1 to {MAX_PROPOSALS} entries"
        )));
    }
    let ids: Vec<String> = input
        .prints
        .iter()
        .filter_map(|print| print.card_id.as_deref())
        .map(|id| item_id("card_id", id, MAX_CARD_ID_CHARS).map(str::to_string))
        .collect::<Result<_, _>>()?;
    let cards = cards_by_external_id(state, game, ids).await?;
    let mut proposals = Vec::with_capacity(input.prints.len());
    for (index, print) in input.prints.into_iter().enumerate() {
        let refuse =
            |ToolFailure(why): ToolFailure| ToolFailure::new(format!("prints[{index}]: {why}"));
        let copies = check_copies(print.copies).map_err(|err| refuse(err.into()))?;
        proposals.push(match (print.card_id, print.helper, print.custom) {
            (Some(card_id), None, None) => {
                let card_id = card_id.trim();
                let card = cards.get(card_id).ok_or_else(|| {
                    refuse(ToolFailure::new(format!(
                        "no card has the id {card_id}; use an id from a lookup"
                    )))
                })?;
                Proposal::Card {
                    card: Box::new(card.clone().into()),
                    copies,
                }
            }
            (None, helper, custom) if helper.is_some() != custom.is_some() => {
                let slip = SlipRequest {
                    helper,
                    custom: custom.map(|token| custom_slip(token, game)),
                };
                let spec = slip.spec().map_err(|err| refuse(err.into()))?;
                // Rendered as it would print, so one too long for the strip — or art no card
                // has — is caught here.
                let rendered = render_slip_for(state, &spec)
                    .await
                    .map_err(|err| refuse(err.into()))?;
                Proposal::Slip {
                    slip: Box::new(slip),
                    title: rendered.title,
                    art: rendered.art,
                    copies,
                }
            }
            _ => {
                return Err(refuse(ToolFailure::new(
                    "give exactly one of card_id, helper or custom",
                )));
            }
        });
    }
    Ok(AssistAnswer { message, proposals })
}

/// The model's custom token as the print route's body, its art from `game`'s catalog.
fn custom_slip(token: CustomToken, game: &str) -> CustomSlipRequest {
    CustomSlipRequest {
        name: token.name,
        type_line: token.type_line,
        text: token.text,
        power: token.power,
        toughness: token.toughness,
        art: token.art_card_id.map(|card_id| SlipArtRequest {
            game: Some(game.to_string()),
            card_id,
        }),
    }
}
