//! `change_card_printings`: move held copies of a card on the caller's collection or wish
//! list to another printing of the same card, per item, through the holdings move core
//! ([`crate::handlers::shared::move_card_holding`] — the same-card check before any write,
//! one transaction per item whose first statements lock both rows in card-id order, exactly
//! the copies removed added to the target, refusing rather than saturating, bumping the
//! surface's analytics caches). The collection twin of `change_deck_card_printings`.
//!
//! Items apply in order, each on its own, so a printing moved in by one item can be the
//! source of a later one (A→B then B→C). Shape problems refuse the whole call before
//! anything is written ([`plan`]).
//!
//! A write tool: `server.rs`'s dispatch refuses it for a read-only credential before `run`
//! is reached.
//!
//! With `preview: true` ([`super::preview`]) every move runs through the core's `_in` form
//! ([`move_card_holding_in`]) on one transaction that is then rolled back — each move a
//! savepoint, so a refused move rolls back alone and A→B then B→C still chains — and no
//! analytics version is bumped.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::shared::{CardResponse, move_card_holding, move_card_holding_in};

use super::super::dto::{CardSummary, Counts};
use super::adjust::{HoldingList, MAX_ITEM_QUANTITY, check_item_count};
use super::deck_cards::{MAX_CARD_ID_CHARS, unknown_card};
use super::{
    CARD_CONFIRMATION, ToolContext, ToolFailure, app_error_message, cards_by_external_id,
    input_schema, item_id, preview, resolve_game, write,
};

pub const NAME: &str = "change_card_printings";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ChangeCardPrintingsInput {
    /// Which list to change: "collection" (default) or "wishlist".
    #[serde(default)]
    #[schemars(with = "HoldingList")]
    pub list: Option<HoldingList>,
    /// The moves, 1–50 items.
    #[schemars(length(min = 1, max = 50))]
    pub items: Vec<CardPrintingItem>,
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
pub struct CardPrintingItem {
    /// The `id` of the printing held now (from list_holdings or search_cards).
    #[schemars(length(min = 1, max = 200))]
    pub card_id: String,
    /// The `id` of the printing to hold instead — another printing of the same card (from
    /// list_printings).
    #[schemars(length(min = 1, max = 200))]
    pub new_card_id: String,
    /// true to move foil copies (etched copies are held as foil), false for regular ones.
    /// Default false.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub foil: Option<bool>,
    /// How many copies to move: 1–100. Omitted = every copy of that finish held.
    #[schemars(range(min = 1, max = 100))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub quantity: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct ChangeCardPrintingsOutput {
    pub list: HoldingList,
    pub items: Vec<CardPrintingResult>,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

/// One move's outcome. `moved` is how many copies moved; `from_counts` / `to_counts` are
/// both printings' resulting absolute counts on the list — all three `null` when the item
/// failed (`error`). `from` / `to` are `null` for an unknown id.
#[derive(Debug, Serialize)]
pub struct CardPrintingResult {
    pub card_id: String,
    pub new_card_id: String,
    pub foil: bool,
    /// The printing moved from.
    pub from: Option<CardSummary>,
    /// The printing moved to.
    pub to: Option<CardSummary>,
    pub moved: Option<i32>,
    pub from_counts: Option<Counts>,
    pub to_counts: Option<Counts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Move held copies of a card on the user's collection (default) or wish list to \
             another printing of the same card (a different set, art or treatment — \
             list_printings gives a card's printings) in one step, instead of a remove_cards \
             plus an add_cards. Each item moves `quantity` copies (default: every copy held) \
             of one finish — the foil count when `foil` is true (etched copies are held as \
             foil), else the regular one — from `card_id` to `new_card_id`, joining any \
             copies of `new_card_id` already held; exactly the copies removed are added. A \
             different card, a printing not held in that finish, or a `quantity` above what \
             is held is refused on its item and nothing changes for it; the other items \
             still apply, in order. Returns how many moved and both printings' resulting \
             counts (`preview: true` answers the same without writing anything). Show the \
             user both printings. {CARD_CONFIRMATION}"
        ),
        input_schema::<ChangeCardPrintingsInput>(),
    )
    .with_title("Change card printings")
    .with_annotations(write("Change card printings", true))
}

/// A validated move: the trimmed ids, the finish and the count (`None` = every copy).
#[derive(Debug)]
struct Planned {
    card_id: String,
    new_card_id: String,
    foil: bool,
    quantity: Option<i32>,
}

/// Validate every item before anything is written: one out-of-range item rejects the call.
fn plan(input: &ChangeCardPrintingsInput) -> Result<Vec<Planned>, ToolFailure> {
    check_item_count(input.items.len())?;
    input
        .items
        .iter()
        .map(|item| {
            let card_id = item_id("card_id", &item.card_id, MAX_CARD_ID_CHARS)?;
            let new_card_id = item_id("new_card_id", &item.new_card_id, MAX_CARD_ID_CHARS)?;
            let quantity = match item.quantity {
                None => None,
                Some(q) if (1..=MAX_ITEM_QUANTITY).contains(&q) => Some(q as i32),
                Some(_) => {
                    return Err(ToolFailure::new(format!(
                        "quantity must be between 1 and {MAX_ITEM_QUANTITY} (card_id {card_id})"
                    )));
                }
            };
            Ok(Planned {
                card_id: card_id.to_string(),
                new_card_id: new_card_id.to_string(),
                foil: item.foil.unwrap_or(false),
                quantity,
            })
        })
        .collect()
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ChangeCardPrintingsInput,
) -> Result<ChangeCardPrintingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let list = input.list.unwrap_or_default();
    let is_preview = preview::requested(input.preview);
    let planned = plan(&input)?;

    // One read for both sides of every item (the summaries, and an unknown id's error).
    let ids: Vec<String> = planned
        .iter()
        .flat_map(|p| [p.card_id.clone(), p.new_card_id.clone()])
        .collect();
    let cards = cards_by_external_id(ctx.state, &game, ids).await?;

    let user_id = ctx.principal.user.id;
    let summary = |card: &crate::entities::card::Model| {
        ctx.links.summary(&game, CardResponse::from(card.clone()))
    };
    // A preview runs every move on one transaction, discarded below.
    let txn = preview::begin_if(ctx.state, is_preview).await?;
    let mut items = Vec::with_capacity(planned.len());
    for item in planned {
        let from = cards.get(&item.card_id);
        let to = cards.get(&item.new_card_id);
        let mut result = CardPrintingResult {
            from: from.map(summary),
            to: to.map(summary),
            card_id: item.card_id,
            new_card_id: item.new_card_id,
            foil: item.foil,
            moved: None,
            from_counts: None,
            to_counts: None,
            error: None,
        };
        let (Some(from), Some(to)) = (from, to) else {
            result.error = Some(match from {
                None => unknown_card(&result.card_id),
                Some(_) => format!(
                    "unknown new_card_id '{}'; use an id returned by list_printings",
                    result.new_card_id
                ),
            });
            items.push(result);
            continue;
        };
        let surface = list.surface();
        let outcome = match &txn {
            // The core without its side effect: nothing is kept, so nothing is bumped.
            Some(txn) => {
                move_card_holding_in(
                    txn,
                    surface,
                    user_id,
                    &game,
                    from,
                    to,
                    item.foil,
                    item.quantity,
                )
                .await
            }
            None => {
                move_card_holding(
                    ctx.state,
                    surface,
                    user_id,
                    &game,
                    from,
                    to,
                    item.foil,
                    item.quantity,
                )
                .await
            }
        };
        match outcome {
            Ok(outcome) => {
                result.moved = Some(outcome.moved);
                result.from_counts = Some(Counts::from(&outcome.from));
                result.to_counts = Some(Counts::from(&outcome.to));
            }
            Err(error) => result.error = Some(app_error_message(&error)),
        }
        items.push(result);
    }
    preview::discard_if(txn).await?;
    Ok(ChangeCardPrintingsOutput {
        list,
        items,
        preview: is_preview,
    })
}

#[cfg(test)]
mod tests {
    use super::super::adjust::MAX_ITEMS;
    use super::*;

    fn input(items: Vec<(&str, &str, Option<u32>)>) -> ChangeCardPrintingsInput {
        ChangeCardPrintingsInput {
            list: None,
            items: items
                .into_iter()
                .map(|(card_id, new_card_id, quantity)| CardPrintingItem {
                    card_id: card_id.to_string(),
                    new_card_id: new_card_id.to_string(),
                    foil: None,
                    quantity,
                })
                .collect(),
            game: None,
            preview: None,
        }
    }

    #[test]
    fn caps_refuse_the_whole_call() {
        assert!(plan(&input(vec![])).is_err());
        assert!(plan(&input(vec![(" ", "b", None)])).is_err());
        assert!(plan(&input(vec![("a", " ", None)])).is_err());
        assert!(plan(&input(vec![("a", &"x".repeat(201), None)])).is_err());
        assert!(plan(&input(vec![("a", "b", Some(0))])).is_err());
        assert!(plan(&input(vec![("a", "b", Some(101))])).is_err());
        let many = (0..MAX_ITEMS + 1).map(|_| ("a", "b", None)).collect();
        assert!(plan(&input(many)).is_err());
        let full = (0..MAX_ITEMS).map(|_| ("a", "b", Some(100))).collect();
        assert_eq!(plan(&input(full)).expect("valid").len(), MAX_ITEMS);

        let planned = plan(&input(vec![(" a ", " b ", None)])).expect("valid");
        assert_eq!(
            (planned[0].card_id.as_str(), planned[0].new_card_id.as_str()),
            ("a", "b")
        );
        assert_eq!((planned[0].foil, planned[0].quantity), (false, None));
    }
}
