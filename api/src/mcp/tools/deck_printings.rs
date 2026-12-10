//! `change_deck_card_printings`: swap a printing in one of the caller's decks for another
//! printing of the same card, per item, through the REST printing-change core
//! ([`crate::handlers::decks::change_deck_card_printing_in`] — the same-card check before any
//! write, counts preserved, merging into a row of the target printing the section already
//! holds; one transaction per item, `touch_deck` first).
//!
//! Sections are addressed by name ([`super::deck_sections`]): `section` omitted is the single
//! section holding that printing (the removal rule), and a named one must hold it. Every item
//! is resolved against the deck as the call's earlier items leave it, so a printing swapped
//! in by one item can be swapped again by a later one. Never creates a section.
//!
//! A write tool: `server.rs`'s dispatch refuses it for a read-only credential before `run`
//! is reached. `preview: true` ([`super::preview`]) runs every item in one transaction it then
//! rolls back (each swap a savepoint, so a refused item rolls back alone and a later item sees
//! an earlier one's swap), with nothing written.

use std::collections::HashMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::{Deserialize, Serialize};

use crate::entities::{card, deck};
use crate::handlers::decks::{change_deck_card_printing_on, load_deck};
use crate::handlers::shared::CardResponse;

use super::super::dto::CardLine;
use super::deck_cards::{
    DECK_CARDS_CONFIRMATION, DeckRef, MAX_CARD_ID_CHARS, MAX_DECK_ITEMS, SECTIONS_RULE,
    deck_ref_on, unknown_card,
};
use super::deck_sections::{DeckSections, holding_sections, sole_holder};
use super::deck_snapshots::SnapshotSummary;
use super::deck_snapshots::autosnapshot::{self, AUTO_SNAPSHOT_RULE};
use super::decks::MAX_SECTION_CHARS;
use super::{
    ToolContext, ToolFailure, app_error_message, cards_by_external_id, input_schema, item_id,
    preview, resolve_deck_id, resolve_game, trimmed, write,
};

pub const NAME: &str = "change_deck_card_printings";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ChangePrintingsInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// The swaps, 1–100 items.
    #[schemars(length(min = 1, max = MAX_DECK_ITEMS))]
    pub items: Vec<PrintingItem>,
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
pub struct PrintingItem {
    /// The `id` of the printing the deck holds now (from get_deck).
    #[schemars(length(min = 1, max = MAX_CARD_ID_CHARS))]
    pub card_id: String,
    /// The `id` of the printing to hold instead — another printing of the same card (from
    /// list_printings).
    #[schemars(length(min = 1, max = MAX_CARD_ID_CHARS))]
    pub new_card_id: String,
    /// The section holding `card_id`, by name (case-insensitive). Omitted = the one section
    /// holding it (after this call's earlier items).
    #[schemars(length(max = MAX_SECTION_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub section: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ChangePrintingsOutput {
    pub deck: DeckRef,
    pub items: Vec<PrintingResult>,
    /// The snapshot taken before this edit ([`autosnapshot`]); absent when none was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_snapshot: Option<SnapshotSummary>,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

/// One swap's outcome. `quantity` / `foil_quantity` are the new printing's resulting absolute
/// counts **in `section`** (merged with any copies already there); `section` and both counts
/// are `null` when the item failed (`error`). `from` / `to` are `null` for an unknown id.
#[derive(Debug, Serialize)]
pub struct PrintingResult {
    pub card_id: String,
    pub new_card_id: String,
    /// The printing swapped out.
    pub from: Option<CardLine>,
    /// The printing swapped in.
    pub to: Option<CardLine>,
    pub section: Option<String>,
    pub quantity: Option<i32>,
    pub foil_quantity: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Swap cards in one of the user's decks to another printing of the same card (a \
             different set, art or finish treatment — list_printings gives a card's \
             printings). Each item replaces the printing `card_id` in one section with \
             `new_card_id`, keeping its regular and foil counts; when the section already \
             holds `new_card_id` the two rows merge (counts summed). With no `section` the one \
             section holding `card_id` is used (if it is in several, name one). A \
             `new_card_id` that is a different card is refused on its item. Items apply in \
             order, each on its own, so a failed item (an unknown id, a card not in the deck, \
             a different card) is reported on its item while the others still apply. Never \
             creates a section. {SECTIONS_RULE} Returns each item's old and new printing and \
             the new printing's resulting counts in its section. With `preview: true` nothing \
             is written and the answer is exactly what the call would return. \
             {AUTO_SNAPSHOT_RULE} {DECK_CARDS_CONFIRMATION}"
        ),
        input_schema::<ChangePrintingsInput>(),
    )
    .with_title("Change deck card printings")
    .with_annotations(write("Change deck card printings", true))
}

/// A validated swap: the trimmed ids and the named section, if any.
struct Planned {
    card_id: String,
    new_card_id: String,
    section: Option<String>,
}

/// Validate every item before anything is written: one out-of-range item rejects the call.
fn plan(input: &ChangePrintingsInput) -> Result<Vec<Planned>, ToolFailure> {
    if input.items.is_empty() || input.items.len() > MAX_DECK_ITEMS {
        return Err(ToolFailure::new(format!(
            "items must contain between 1 and {MAX_DECK_ITEMS} entries"
        )));
    }
    input
        .items
        .iter()
        .map(|item| {
            let card_id = item_id("card_id", &item.card_id, MAX_CARD_ID_CHARS)?;
            let new_card_id = item_id("new_card_id", &item.new_card_id, MAX_CARD_ID_CHARS)?;
            let section = trimmed(item.section.as_deref());
            if section.is_some_and(|s| s.chars().count() > MAX_SECTION_CHARS) {
                return Err(ToolFailure::new(format!(
                    "section must be at most {MAX_SECTION_CHARS} characters (card_id {card_id})"
                )));
            }
            Ok(Planned {
                card_id: card_id.to_string(),
                new_card_id: new_card_id.to_string(),
                section: section.map(str::to_string),
            })
        })
        .collect()
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ChangePrintingsInput,
) -> Result<ChangePrintingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let planned = plan(&input)?;
    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;
    let ids: Vec<String> = planned
        .iter()
        .flat_map(|p| [p.card_id.clone(), p.new_card_id.clone()])
        .collect();
    let cards = cards_by_external_id(ctx.state, &game, ids).await?;

    // The deck is loaded and every argument validated: nothing has been written yet. A step
    // that must precede the write (and be part of it) goes here.
    if preview::requested(input.preview) {
        let txn = preview::begin(ctx.state).await?;
        let mut output = write_on(ctx, &txn, &deck, &cards, planned).await?;
        preview::discard(txn).await?;
        output.preview = true;
        Ok(output)
    } else {
        let auto_snapshot = autosnapshot::before_deck_edit(ctx, &deck).await?;
        let output = write_on(ctx, &ctx.state.db, &deck, &cards, planned).await?;
        Ok(ChangePrintingsOutput {
            auto_snapshot,
            ..output
        })
    }
}

/// The swaps and the answer, every read and write on `db` (the pool, or a preview's
/// transaction).
async fn write_on<C: ConnectionTrait + TransactionTrait>(
    ctx: &ToolContext<'_>,
    db: &C,
    deck: &deck::Model,
    cards: &HashMap<String, card::Model>,
    planned: Vec<Planned>,
) -> Result<ChangePrintingsOutput, ToolFailure> {
    let sections = DeckSections::load_on(db, deck).await?;
    // Both sides of every swap: a printing swapped in by one item can be the source of a
    // later one, so the holder map tracks it from the start.
    let card_ids: Vec<i32> = cards.values().map(|c| c.id).collect();
    let mut holders = holding_sections(db, deck, card_ids).await?;

    let line = |card: &card::Model| CardLine::from(CardResponse::from(card.clone()));
    let mut items = Vec::with_capacity(planned.len());
    for item in planned {
        let current = cards.get(&item.card_id);
        let replacement = cards.get(&item.new_card_id);
        let mut result = PrintingResult {
            from: current.map(line),
            to: replacement.map(line),
            card_id: item.card_id,
            new_card_id: item.new_card_id,
            section: None,
            quantity: None,
            foil_quantity: None,
            error: None,
        };
        let (Some(current), Some(replacement)) = (current, replacement) else {
            result.error = Some(match current {
                None => unknown_card(&result.card_id),
                Some(_) => format!(
                    "unknown new_card_id '{}'; use an id returned by list_printings",
                    result.new_card_id
                ),
            });
            items.push(result);
            continue;
        };
        let section =
            match resolve_section(&sections, &holders, current.id, item.section.as_deref()) {
                Ok(section) => section,
                Err(error) => {
                    result.error = Some(error);
                    items.push(result);
                    continue;
                }
            };
        match change_deck_card_printing_on(db, deck, section.0, current, replacement).await {
            Ok(counts) => {
                record_swap(&mut holders, current.id, replacement.id, section.0);
                result.section = Some(section.1);
                result.quantity = Some(counts.quantity);
                result.foil_quantity = Some(counts.foil_quantity);
            }
            Err(error) => result.error = Some(app_error_message(&error)),
        }
        items.push(result);
    }
    Ok(ChangePrintingsOutput {
        deck: deck_ref_on(ctx, db, deck).await?,
        items,
        auto_snapshot: None,
        preview: false,
    })
}

/// The section a swap reads internal card `card_id` from, given `holders` (the sections
/// holding each card): a named `section` must exist **and** hold the card; omitted, the one
/// section holding it ([`sole_holder`]). `(id, name)`, or the item's message.
fn resolve_section(
    sections: &DeckSections,
    holders: &HashMap<i32, Vec<i32>>,
    card_id: i32,
    section: Option<&str>,
) -> Result<(i32, String), String> {
    let held = holders.get(&card_id);
    let found = match section {
        Some(name) => {
            let found = sections.get(name)?;
            if !held.is_some_and(|ids| ids.contains(&found.id)) {
                return Err(format!("this card is not in the section '{}'", found.name));
            }
            found
        }
        None => sole_holder(sections, held, "section")?,
    };
    Ok((found.id, found.name.clone()))
}

/// Record in `holders` that section `section_id`'s row of `from` now holds `to` (merging into
/// a row of `to` already there). Swapping a printing for itself changes nothing.
fn record_swap(holders: &mut HashMap<i32, Vec<i32>>, from: i32, to: i32, section_id: i32) {
    if from == to {
        return;
    }
    if let Some(held) = holders.get_mut(&from) {
        held.retain(|id| *id != section_id);
    }
    let held = holders.entry(to).or_default();
    if !held.contains(&section_id) {
        held.push(section_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(items: Vec<(&str, &str, Option<&str>)>) -> ChangePrintingsInput {
        ChangePrintingsInput {
            deck_id: 1,
            items: items
                .into_iter()
                .map(|(card_id, new_card_id, section)| PrintingItem {
                    card_id: card_id.to_string(),
                    new_card_id: new_card_id.to_string(),
                    section: section.map(str::to_string),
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
        assert!(plan(&input(vec![("a", "b", Some(&"s".repeat(101)))])).is_err());
        let many = (0..101).map(|_| ("a", "b", None)).collect();
        assert!(plan(&input(many)).is_err());
        let planned = plan(&input(vec![(" a ", " b ", Some(" "))])).expect("valid");
        assert_eq!(
            (planned[0].card_id.as_str(), planned[0].new_card_id.as_str()),
            ("a", "b")
        );
        assert_eq!(planned[0].section, None);
    }

    #[test]
    fn a_recorded_swap_is_where_the_next_item_finds_the_printing() {
        let mut holders: HashMap<i32, Vec<i32>> = HashMap::from([(7, vec![1, 2])]);
        record_swap(&mut holders, 7, 8, 1);
        assert_eq!(holders[&7], vec![2]);
        assert_eq!(holders[&8], vec![1]);
        // Merging into a row already there leaves one entry.
        record_swap(&mut holders, 7, 8, 1);
        assert_eq!(holders[&8], vec![1]);
        // A printing for itself: nothing changes.
        record_swap(&mut holders, 8, 8, 1);
        assert_eq!(holders[&8], vec![1]);
    }
}
