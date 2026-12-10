//! `add_cards` / `remove_cards`: move the caller's collection or wish-list counts **by** a
//! delta per item, through the holdings `adjust` core
//! ([`crate::handlers::shared::adjust_card_holding`] — atomic, saturating at zero, deleting a
//! row whose counts both reach zero, bumping the analytics caches). Never an absolute set.
//!
//! Both are write tools: `server.rs`'s dispatch refuses them for a read-only credential
//! before `run` is reached.
//!
//! With `preview: true` ([`super::preview`]) every item runs through the same core's `_in`
//! form ([`adjust_card_holding_in`]) on one transaction that is then rolled back — so a later
//! item sees an earlier one's change, exactly as the real call's items do — and no analytics
//! version is bumped: the answer is what the real call would return, marked `preview: true`.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::analytics_cache::HoldingsSurface;
use crate::handlers::shared::{
    CardResponse, HoldingDelta, adjust_card_holding, adjust_card_holding_in,
};

use super::super::dto::CardSummary;
use super::deck_cards::MAX_CARD_ID_CHARS;
use super::{
    CARD_CONFIRMATION, ToolContext, ToolFailure, app_error_message, cards_by_external_id,
    input_schema, item_id, preview, resolve_game, write,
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
    /// true to preview: nothing is written, and the answer is what the call would return, marked `preview: true`. Default false.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub preview: Option<bool>,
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
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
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

pub fn add_tool() -> Tool {
    Tool::new(
        ADD_NAME,
        format!(
            "Add copies of cards to the user's collection (default) or wish list. Each item \
             adds `quantity` copies (a delta, never a total) of one exact printing, to the \
             foil count when `foil` is true. Returns each card's resulting counts; an \
             unknown card_id is reported on its item and the other items still apply. \
             `preview: true` answers the same without writing anything. {CARD_CONFIRMATION}"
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
             assuming — `preview: true` returns them without writing anything. \
             {CARD_CONFIRMATION}"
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
            let card_id = item_id("card_id", &item.card_id, MAX_CARD_ID_CHARS)?;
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
    let is_preview = preview::requested(input.preview);
    let planned = plan(&input, direction)?;

    // One read for every item's card (the summaries, and an unknown id's per-item error) —
    // on the pool, before a preview's transaction opens.
    let ids: Vec<String> = planned.iter().map(|p| p.card_id.clone()).collect();
    let cards = cards_by_external_id(ctx.state, &game, ids).await?;

    let user_id = ctx.principal.user.id;
    // A preview runs every item on one transaction, discarded below.
    let txn = preview::begin_if(ctx.state, is_preview).await?;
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
        let surface = list.surface();
        let result = match &txn {
            // The core without its side effect: nothing is kept, so nothing is bumped.
            Some(txn) => adjust_card_holding_in(txn, surface, user_id, &game, &card_id, delta)
                .await
                .map(|outcome| outcome.counts),
            None => adjust_card_holding(ctx.state, surface, user_id, &game, &card_id, delta).await,
        };
        match result {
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
    preview::discard_if(txn).await?;
    Ok(AdjustCardsOutput {
        list,
        items,
        preview: is_preview,
    })
}

#[cfg(test)]
mod tests {
    use super::super::card_printings::ChangeCardPrintingsInput;
    use super::super::deck_to_collection::AddDeckToCollectionInput;
    use super::super::product_adjust::AdjustProductsInput;
    use super::super::transfer::collection_import::ImportCollectionInput;
    use super::*;

    /// Every collection-side previewable tool takes an optional boolean `preview` (issue #774)
    /// and none requires it.
    #[test]
    fn the_collection_write_tools_take_an_optional_preview() {
        for (tool, schema) in [
            ("adjust", input_schema::<AdjustCardsInput>()),
            ("printings", input_schema::<ChangeCardPrintingsInput>()),
            ("products", input_schema::<AdjustProductsInput>()),
            ("to collection", input_schema::<AddDeckToCollectionInput>()),
            ("import", input_schema::<ImportCollectionInput>()),
        ] {
            let property = &schema["properties"]["preview"];
            assert_eq!(property["type"], "boolean", "{tool}: {schema:?}");
            let required = schema.get("required").and_then(|r| r.as_array());
            assert!(
                required.is_none_or(|r| !r.iter().any(|name| name == "preview")),
                "{tool}"
            );
        }
        // A real call's answer carries no `preview` key; a preview's carries `true`.
        let output = |preview| AdjustCardsOutput {
            list: HoldingList::Collection,
            items: Vec::new(),
            preview,
        };
        let real = serde_json::to_value(output(false)).unwrap();
        assert!(real.get("preview").is_none(), "{real}");
        assert_eq!(serde_json::to_value(output(true)).unwrap()["preview"], true);
    }
}
