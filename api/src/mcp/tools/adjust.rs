//! `add_cards` / `remove_cards`: move the caller's collection or wish-list counts **by** a
//! delta per item, through the holdings `adjust` core
//! ([`crate::handlers::shared::adjust_card_holding`] — atomic, saturating at zero, deleting a
//! row whose counts both reach zero, bumping the analytics caches). Never an absolute set.
//!
//! Both are write tools: `server.rs`'s dispatch refuses them for a read-only credential
//! before `run` is reached.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::analytics_cache::HoldingsSurface;
use crate::handlers::shared::{CardResponse, HoldingDelta, adjust_card_holding};

use super::super::dto::CardSummary;
use super::{
    ToolContext, ToolFailure, app_error_message, cards_by_external_id, input_schema, resolve_game,
    write,
};

pub const ADD_NAME: &str = "add_cards";
pub const REMOVE_NAME: &str = "remove_cards";
/// Most items in one call.
pub const MAX_ITEMS: usize = 50;
/// Most copies one item may move.
pub const MAX_ITEM_QUANTITY: u32 = 100;

/// Which of the user's lists a change applies to — shared with the sealed-product tools
/// (`product_holdings`, `product_adjust`).
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum HoldingList {
    /// What the user owns.
    #[default]
    Collection,
    /// What the user wants.
    Wishlist,
}

impl HoldingList {
    pub(super) fn surface(self) -> HoldingsSurface {
        match self {
            Self::Collection => HoldingsSurface::Collection,
            Self::Wishlist => HoldingsSurface::Wishlist,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AdjustCardsInput {
    /// Which list to change: "collection" (default) or "wishlist".
    #[serde(default)]
    #[schemars(with = "HoldingList")]
    pub list: Option<HoldingList>,
    /// The changes, 1–50 items. Each moves one card's count by `quantity`.
    #[schemars(length(min = 1, max = 50))]
    pub items: Vec<AdjustItem>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AdjustItem {
    /// The card's `id` (from search_cards or list_printings) — the exact printing.
    #[schemars(length(min = 1, max = 200))]
    pub card_id: String,
    /// How many copies to add or remove (a delta, not a total): 1–100, default 1.
    #[schemars(range(min = 1, max = 100))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub quantity: Option<u32>,
    /// true to change the foil count instead of the regular one. Default false.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub foil: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct AdjustCardsOutput {
    pub list: HoldingList,
    pub items: Vec<AdjustResult>,
}

/// One item's outcome. `quantity` / `foil_quantity` are the card's resulting absolute
/// counts on the list (after this change); both `null` when the item failed (`error`).
#[derive(Debug, Serialize)]
pub struct AdjustResult {
    pub card_id: String,
    pub card: Option<CardSummary>,
    pub quantity: Option<i32>,
    pub foil_quantity: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

const CONFIRMATION: &str = "Only call this after showing the user the exact cards (name, set, \
     collector number, quantity, foil or not, image link) and getting their explicit \
     confirmation.";

pub fn add_tool() -> Tool {
    Tool::new(
        ADD_NAME,
        format!(
            "Add copies of cards to the user's collection (default) or wish list. Each item \
             adds `quantity` copies (a delta, never a total) of one exact printing, to the \
             foil count when `foil` is true. Returns each card's resulting counts; an \
             unknown card_id is reported on its item and the other items still apply. \
             {CONFIRMATION}"
        ),
        input_schema::<AdjustCardsInput>(),
    )
    .with_title("Add cards")
    .with_annotations(write("Add cards", false))
}

pub fn remove_tool() -> Tool {
    Tool::new(
        REMOVE_NAME,
        format!(
            "Remove copies of cards from the user's collection (default) or wish list. Each \
             item removes `quantity` copies (a delta, never a total) of one exact printing, \
             from the foil count when `foil` is true. A count never goes below zero — \
             removing more than are held leaves zero — and a card with no copies left is \
             removed from the list, so report the resulting counts this returns rather than \
             assuming. {CONFIRMATION}"
        ),
        input_schema::<AdjustCardsInput>(),
    )
    .with_title("Remove cards")
    .with_annotations(write("Remove cards", true))
}

/// Whether the call adds or removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Add,
    Remove,
}

/// A validated item: the trimmed id and the signed delta to apply.
struct Planned {
    card_id: String,
    delta: HoldingDelta,
}

/// Refuse a call whose item list is empty or longer than [`MAX_ITEMS`] — the card and the
/// sealed-product adjust tools share the cap.
pub(super) fn check_item_count(len: usize) -> Result<(), ToolFailure> {
    if len == 0 || len > MAX_ITEMS {
        return Err(ToolFailure::new(format!(
            "items must contain between 1 and {MAX_ITEMS} entries"
        )));
    }
    Ok(())
}

/// One item's signed delta: `quantity` copies (default 1, `1..=MAX_ITEM_QUANTITY`) added or
/// removed per `direction`, on the foil count when `foil` is true, else the regular one.
/// `id_field` / `id` name the item in the out-of-range message. Shared by the card and the
/// sealed-product adjust tools.
pub(super) fn item_delta(
    id_field: &str,
    id: &str,
    quantity: Option<u32>,
    foil: Option<bool>,
    direction: Direction,
) -> Result<HoldingDelta, ToolFailure> {
    let quantity = quantity.unwrap_or(1);
    if !(1..=MAX_ITEM_QUANTITY).contains(&quantity) {
        return Err(ToolFailure::new(format!(
            "quantity must be between 1 and {MAX_ITEM_QUANTITY} ({id_field} {id})"
        )));
    }
    // `quantity` ≤ 100, so the cast is exact.
    let signed = match direction {
        Direction::Add => quantity as i32,
        Direction::Remove => -(quantity as i32),
    };
    Ok(if foil.unwrap_or(false) {
        HoldingDelta {
            quantity: 0,
            foil_quantity: signed,
        }
    } else {
        HoldingDelta {
            quantity: signed,
            foil_quantity: 0,
        }
    })
}

/// Validate every item before anything is written: one out-of-range item rejects the call.
fn plan(input: &AdjustCardsInput, direction: Direction) -> Result<Vec<Planned>, ToolFailure> {
    check_item_count(input.items.len())?;
    input
        .items
        .iter()
        .map(|item| {
            let card_id = item.card_id.trim();
            if card_id.is_empty() {
                return Err(ToolFailure::new("every item needs a card_id"));
            }
            let delta = item_delta("card_id", card_id, item.quantity, item.foil, direction)?;
            Ok(Planned {
                card_id: card_id.to_string(),
                delta,
            })
        })
        .collect()
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: AdjustCardsInput,
    direction: Direction,
) -> Result<AdjustCardsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let list = input.list.unwrap_or_default();
    let planned = plan(&input, direction)?;

    // One read for every item's card (the summaries, and an unknown id's per-item error).
    let ids: Vec<String> = planned.iter().map(|p| p.card_id.clone()).collect();
    let cards = cards_by_external_id(ctx.state, &game, ids).await?;

    let user_id = ctx.principal.user.id;
    let mut items = Vec::with_capacity(planned.len());
    for Planned { card_id, delta } in planned {
        let Some(card) = cards.get(&card_id) else {
            items.push(AdjustResult {
                card_id: card_id.clone(),
                card: None,
                quantity: None,
                foil_quantity: None,
                error: Some(format!(
                    "unknown card_id '{card_id}'; use an id returned by search_cards"
                )),
            });
            continue;
        };
        let summary = ctx.links.summary(&game, CardResponse::from(card.clone()));
        match adjust_card_holding(ctx.state, list.surface(), user_id, &game, &card_id, delta).await
        {
            Ok(counts) => items.push(AdjustResult {
                card_id,
                card: Some(summary),
                quantity: Some(counts.quantity),
                foil_quantity: Some(counts.foil_quantity),
                error: None,
            }),
            Err(error) => items.push(AdjustResult {
                card_id,
                card: Some(summary),
                quantity: None,
                foil_quantity: None,
                error: Some(app_error_message(&error)),
            }),
        }
    }
    Ok(AdjustCardsOutput { list, items })
}
