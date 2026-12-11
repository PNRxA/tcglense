//! `move_deck_cards`: move a printing's whole row (regular + foil) from one section of a
//! deck to another, merging into a row the target already holds — per item, through the
//! REST move's core ([`crate::handlers::decks::move_deck_card_between`]).
//!
//! Sections are addressed by name ([`super::deck_sections`]): `from_section` omitted is the
//! single section holding that printing (the removal rule), and a named one must hold it; a
//! `to_section` the deck lacks is created first (the add rule). Every source is resolved
//! against the deck as the call's earlier items leave it — a dry run before any write, which
//! decides the sections to create, then again at apply time — so one printing can be moved
//! twice in a call, and a target section is created only for an item whose source resolves.
//!
//! A write tool: `server.rs`'s dispatch refuses it for a read-only credential before `run`
//! is reached. `preview: true` ([`super::preview`]) runs every item — and every section it
//! creates — in one transaction it then rolls back (each move a savepoint), so items moving
//! one card interact exactly as in the real call and nothing is written.

use std::collections::HashMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;

use crate::entities::{card, deck};
use crate::handlers::decks::{load_deck, move_deck_card_between_on};
use crate::handlers::shared::CardResponse;

use super::super::dto::CardLine;
use super::deck_cards::{
    DECK_CARDS_CONFIRMATION, DeckCardResult, DeckCardsOutput, MAX_CARD_ID_CHARS, MAX_DECK_ITEMS,
    SECTIONS_RULE, deck_ref_on, unknown_card,
};
use super::deck_sections::{DeckSections, holding_sections, sole_holder};
use super::deck_snapshots::autosnapshot::{self, AUTO_SNAPSHOT_RULE};
use super::decks::MAX_SECTION_CHARS;
use super::{
    ToolContext, ToolFailure, app_error_message, cards_by_external_id, input_schema, item_id,
    preview, resolve_deck_id, resolve_game, trimmed, write,
};

pub const NAME: &str = "move_deck_cards";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct MoveDeckCardsInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// The moves, 1–100 items.
    #[schemars(length(min = 1, max = 100))]
    pub items: Vec<MoveItem>,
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
pub struct MoveItem {
    /// The card's `id` (from get_deck) — the exact printing.
    #[schemars(length(min = 1, max = 200))]
    pub card_id: String,
    /// The section to move it to, by name (case-insensitive); created when the deck has
    /// none by that name.
    #[schemars(length(min = 1, max = 100))]
    pub to_section: String,
    /// The section to move it from, by name; it must hold the card. Omitted = the one
    /// section holding it (after this call's earlier moves).
    #[schemars(length(max = 100))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub from_section: Option<String>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Move cards between sections of one of the user's decks — e.g. into \
             \"Commander\" to make a card the commander, or into \"Sideboard\" or \
             \"Maybeboard\". Each item moves one printing's whole row (regular and foil \
             copies) from `from_section` (omitted = the one section holding it) to \
             `to_section`, merging into a row already there; items apply in order, so a card \
             can be moved again by a later item. A `to_section` the deck does not have yet is \
             created (listed in `created_sections`) only for an item that can move. {SECTIONS_RULE} Returns each \
             card's resulting counts in `to_section`. With `preview: true` nothing is \
             written and the answer is exactly what the call would return. \
             {AUTO_SNAPSHOT_RULE} {DECK_CARDS_CONFIRMATION}"
        ),
        input_schema::<MoveDeckCardsInput>(),
    )
    .with_title("Move deck cards")
    .with_annotations(write("Move deck cards", false))
}

/// A validated move: the trimmed id and section names.
struct Planned {
    card_id: String,
    to_section: String,
    from_section: Option<String>,
}

/// Validate every item before anything is written: one out-of-range item rejects the call.
fn plan(input: &MoveDeckCardsInput) -> Result<Vec<Planned>, ToolFailure> {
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
            let Some(to_section) = trimmed(Some(&item.to_section)) else {
                return Err(ToolFailure::new(format!(
                    "every item needs a to_section (card_id {card_id})"
                )));
            };
            let from_section = trimmed(item.from_section.as_deref());
            for name in std::iter::once(to_section).chain(from_section) {
                if name.chars().count() > MAX_SECTION_CHARS {
                    return Err(ToolFailure::new(format!(
                        "section names must be at most {MAX_SECTION_CHARS} characters \
                         (card_id {card_id})"
                    )));
                }
            }
            Ok(Planned {
                card_id: card_id.to_string(),
                to_section: to_section.to_string(),
                from_section: from_section.map(str::to_string),
            })
        })
        .collect()
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: MoveDeckCardsInput,
) -> Result<DeckCardsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let planned = plan(&input)?;
    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;
    let ids: Vec<String> = planned.iter().map(|p| p.card_id.clone()).collect();
    let cards = cards_by_external_id(ctx.state, &game, ids).await?;

    // The deck is loaded and every argument validated: nothing has been written yet. A step
    // that must precede the write (and be part of it) goes here.
    if preview::requested(input.preview) {
        let txn = preview::begin(ctx.state).await?;
        let dry_run = dry_run_on(&txn, &deck, &cards, &planned).await?;
        let mut output = write_on(ctx, &txn, &deck, &cards, planned, dry_run).await?;
        preview::discard(txn).await?;
        output.preview = true;
        Ok(output)
    } else {
        // The dry run — and a whole-call refusal such as the section cap — comes before the
        // automatic snapshot, so a refused call takes none.
        let dry_run = dry_run_on(&ctx.state.db, &deck, &cards, &planned).await?;
        let auto_snapshot = autosnapshot::before_deck_edit(ctx, &deck).await?;
        let output = write_on(ctx, &ctx.state.db, &deck, &cards, planned, dry_run).await?;
        Ok(DeckCardsOutput {
            auto_snapshot,
            ..output
        })
    }
}

/// What [`dry_run_on`] read and decided, for [`write_on`]: the deck's sections and which
/// section holds each card (both as they stand, before any move), each item's check, and the
/// target sections to create.
struct DryRun {
    sections: DeckSections,
    holders: HashMap<i32, Vec<i32>>,
    checks: Vec<Result<(), String>>,
    to_create: Vec<String>,
}

/// Read the deck and resolve every move against it — writing nothing — and refuse the whole
/// call here when its new target sections would pass the per-deck cap (the core's own
/// refusal, [`DeckSections::check_room`]), so a real call takes its automatic snapshot only
/// once the call is known to go ahead. On `db` (the pool, or a preview's transaction).
async fn dry_run_on<C: ConnectionTrait>(
    db: &C,
    deck: &deck::Model,
    cards: &HashMap<String, card::Model>,
    planned: &[Planned],
) -> Result<DryRun, ToolFailure> {
    let sections = DeckSections::load_on(db, deck).await?;
    let card_ids: Vec<i32> = planned
        .iter()
        .filter_map(|p| cards.get(&p.card_id).map(|c| c.id))
        .collect();
    let holders = holding_sections(db, deck, card_ids).await?;

    // A dry run over copies: every item resolved against the deck as the earlier items of
    // this call leave it (a card moved twice is found where the first move put it), with a
    // stand-in for each target section still to be created. Only an item that resolves
    // here adds a section to create, so a failed item never leaves an empty one behind.
    let mut dry_sections = sections.clone();
    let mut dry_holders = holders.clone();
    let mut checks: Vec<Result<(), String>> = Vec::with_capacity(planned.len());
    let mut to_create: Vec<String> = Vec::new();
    for item in planned {
        let Some(card) = cards.get(&item.card_id) else {
            checks.push(Err(unknown_card(&item.card_id)));
            continue;
        };
        let from_id = match resolve_source(
            &dry_sections,
            &dry_holders,
            card.id,
            item.from_section.as_deref(),
        ) {
            Ok(id) => id,
            Err(error) => {
                checks.push(Err(error));
                continue;
            }
        };
        let to_id = match dry_sections.find(&item.to_section) {
            Ok(Some(section)) => section.id,
            Ok(None) => {
                to_create.push(item.to_section.clone());
                dry_sections.placeholder(deck, &item.to_section)
            }
            // Several sections match only ignoring case: name them, never pick (or add a
            // third variant).
            Err(error) => {
                checks.push(Err(error));
                continue;
            }
        };
        record_move(&mut dry_holders, card.id, from_id, to_id);
        checks.push(Ok(()));
    }
    sections.check_room(to_create.len())?;
    Ok(DryRun {
        sections,
        holders,
        checks,
        to_create,
    })
}

/// The moves and the answer, every read and write on `db` (the pool, or a preview's
/// transaction), after [`dry_run_on`].
async fn write_on<C: ConnectionTrait + TransactionTrait>(
    ctx: &ToolContext<'_>,
    db: &C,
    deck: &deck::Model,
    cards: &HashMap<String, card::Model>,
    planned: Vec<Planned>,
    dry_run: DryRun,
) -> Result<DeckCardsOutput, ToolFailure> {
    let DryRun {
        mut sections,
        mut holders,
        checks,
        to_create,
    } = dry_run;
    let created_sections = sections.create_missing(db, deck, &to_create).await?;

    // The moves, each resolved again at apply time against the live holder map (kept up to
    // date after every successful move), so it matches the dry run unless an earlier move
    // failed in the core.
    let mut items = Vec::with_capacity(planned.len());
    for (item, check) in planned.into_iter().zip(checks) {
        let card = cards.get(&item.card_id);
        let line = card.map(|c| CardLine::from(CardResponse::from(c.clone())));
        let (Some(card), Ok(())) = (card, check.clone()) else {
            let error = check.err().unwrap_or_else(|| unknown_card(&item.card_id));
            items.push(DeckCardResult::failed(item.card_id, line, error));
            continue;
        };
        let from_id =
            match resolve_source(&sections, &holders, card.id, item.from_section.as_deref()) {
                Ok(id) => id,
                Err(error) => {
                    items.push(DeckCardResult::failed(item.card_id, line, error));
                    continue;
                }
            };
        let target = match sections.get(&item.to_section) {
            Ok(target) => target,
            Err(error) => {
                items.push(DeckCardResult::failed(item.card_id, line, error));
                continue;
            }
        };
        match move_deck_card_between_on(db, deck, card.id, from_id, target.id).await {
            Ok(counts) => {
                record_move(&mut holders, card.id, from_id, target.id);
                items.push(DeckCardResult {
                    card_id: item.card_id,
                    card: line,
                    section: Some(target.name.clone()),
                    quantity: Some(counts.quantity),
                    foil_quantity: Some(counts.foil_quantity),
                    error: None,
                });
            }
            Err(error) => items.push(DeckCardResult::failed(
                item.card_id,
                line,
                app_error_message(&error),
            )),
        }
    }
    Ok(DeckCardsOutput {
        deck: deck_ref_on(ctx, db, deck).await?,
        created_sections,
        items,
        auto_snapshot: None,
        preview: false,
    })
}

/// The section a move takes internal card `card_id` from, given `holders` (the sections
/// holding each card): a named `from_section` must exist **and** hold the card; omitted, the
/// one section holding it ([`sole_holder`]). An `Err` is the item's message.
fn resolve_source(
    sections: &DeckSections,
    holders: &HashMap<i32, Vec<i32>>,
    card_id: i32,
    from_section: Option<&str>,
) -> Result<i32, String> {
    let held = holders.get(&card_id);
    match from_section {
        Some(name) => {
            let section = sections.get(name)?;
            if held.is_some_and(|ids| ids.contains(&section.id)) {
                Ok(section.id)
            } else {
                Err(format!(
                    "this card is not in the section '{}'",
                    section.name
                ))
            }
        }
        None => sole_holder(sections, held, "from_section").map(|s| s.id),
    }
}

/// Record in `holders` that `card_id`'s row moved from `from_id` to `to_id` (merging into a
/// row the target already held). Moving onto the same section changes nothing.
fn record_move(holders: &mut HashMap<i32, Vec<i32>>, card_id: i32, from_id: i32, to_id: i32) {
    if from_id == to_id {
        return;
    }
    let held = holders.entry(card_id).or_default();
    held.retain(|id| *id != from_id);
    if !held.contains(&to_id) {
        held.push(to_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(items: Vec<(&str, &str, Option<&str>)>) -> MoveDeckCardsInput {
        MoveDeckCardsInput {
            deck_id: 1,
            items: items
                .into_iter()
                .map(|(card_id, to, from)| MoveItem {
                    card_id: card_id.to_string(),
                    to_section: to.to_string(),
                    from_section: from.map(str::to_string),
                })
                .collect(),
            game: None,
            preview: None,
        }
    }

    #[test]
    fn caps_refuse_the_whole_call() {
        assert!(plan(&input(vec![])).is_err());
        assert!(plan(&input(vec![("a", " ", None)])).is_err());
        assert!(plan(&input(vec![("a", &"s".repeat(101), None)])).is_err());
        assert!(plan(&input(vec![("a", "Lands", Some(&"s".repeat(101)))])).is_err());
        let many = (0..101).map(|_| ("a", "Lands", None)).collect();
        assert!(plan(&input(many)).is_err());
        let planned = plan(&input(vec![(" a ", " Lands ", Some(" "))])).expect("valid");
        assert_eq!(planned[0].to_section, "Lands");
        assert_eq!(planned[0].from_section, None);
    }

    #[test]
    fn a_recorded_move_is_where_the_next_item_finds_the_card() {
        let mut holders: HashMap<i32, Vec<i32>> = HashMap::from([(7, vec![1])]);
        record_move(&mut holders, 7, 1, 2);
        assert_eq!(holders[&7], vec![2]);
        // Merging into a section that already holds it leaves one entry.
        holders.get_mut(&7).unwrap().push(3);
        record_move(&mut holders, 7, 3, 2);
        assert_eq!(holders[&7], vec![2]);
        // Onto the same section: nothing changes.
        record_move(&mut holders, 7, 2, 2);
        assert_eq!(holders[&7], vec![2]);
    }
}
