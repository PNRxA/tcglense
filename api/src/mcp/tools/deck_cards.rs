//! `add_deck_cards` / `remove_deck_cards`: move a deck's card counts **by** a signed delta
//! per item, every surviving item in **one** call to the deck-card adjust core
//! ([`crate::handlers::decks::adjust_deck_cards`] — one transaction, `touch_deck` first,
//! saturating at zero, both-zero deleting the row, over the per-row maximum rolling the
//! whole batch back). Never an absolute set.
//!
//! Sections are addressed by name ([`super::deck_sections`]): an added card goes to the named
//! section, else its type section (`preset_section`), else [`FALLBACK_SECTION`], and a section
//! the deck lacks is created first; a removal reads the named section, else the single
//! section holding that printing, and never creates one. `create_deck`'s `cards` run through
//! exactly [`apply`]'s add path.
//!
//! Both are write tools: `server.rs`'s dispatch refuses them for a read-only credential
//! before `run` is reached.
//!
//! `preview: true` ([`super::preview`]) runs the very same path — the section creation and
//! the one adjust call — inside one transaction it then rolls back, so the answer is what the
//! call would return (the resulting counts after saturation, the sections it would create,
//! every per-item error) with nothing written.

use std::collections::HashMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::{Deserialize, Serialize};

use crate::deck_import::categorize::preset_section;
use crate::entities::{card, deck};
use crate::handlers::decks::{DeckCardDelta, adjust_deck_cards, load_deck};
use crate::handlers::shared::CardResponse;

use super::super::dto::CardLine;
use super::deck_sections::{DeckSections, FALLBACK_SECTION, holding_sections, sole_holder};
use super::deck_snapshots::SnapshotSummary;
use super::deck_snapshots::autosnapshot::{self, AUTO_SNAPSHOT_RULE};
use super::decks::MAX_SECTION_CHARS;
use super::{
    ToolContext, ToolFailure, cards_by_external_id, input_schema, item_id, preview,
    resolve_deck_id, resolve_game, trimmed, write,
};

mod answer;

pub use answer::{DeckCardResult, DeckRef, deck_ref, deck_ref_on, unknown_card};

pub const ADD_NAME: &str = "add_deck_cards";
pub const REMOVE_NAME: &str = "remove_deck_cards";
/// Most items in one call.
pub const MAX_DECK_ITEMS: usize = 100;
/// Most copies one item may move.
pub const MAX_ITEM_QUANTITY: u32 = 100;
/// Longest `card_id`, in characters.
pub const MAX_CARD_ID_CHARS: usize = 200;

/// The sentence the deck **card** write tools' descriptions end with (`add_deck_cards`,
/// `remove_deck_cards`, `move_deck_cards`, `change_deck_card_printings`): preview first, show
/// the user the exact change, then get their explicit confirmation. `create_deck`,
/// `update_deck` and `delete_deck` keep [`super::DECK_CONFIRMATION`].
pub const DECK_CARDS_CONFIRMATION: &str = "Before the real call, call it with `preview: true` \
     (nothing is written, and no automatic snapshot is taken) and show the user exactly what will change — for each card: name, \
     set, collector number, quantity, foil or not, section, and which deck, with the counts \
     and sections the preview returned — then make the real call only after getting their \
     explicit confirmation.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct DeckCardsInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// The changes, 1–100 items. Each moves one printing's count in one section by
    /// `quantity`.
    #[schemars(length(min = 1, max = 100))]
    pub items: Vec<DeckCardItem>,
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
pub struct DeckCardItem {
    /// The card's `id` (from search_cards, list_printings, get_deck or get_precon) — the
    /// exact printing.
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
    /// The section, by name (case-insensitive), e.g. "Commander", "Lands", "Sideboard",
    /// "Maybeboard". Adding: omitted = the card's type section ("Creatures", "Lands", …) or
    /// "Mainboard"; a section the deck lacks is created. Removing: omitted = the one section
    /// holding that printing.
    #[schemars(length(max = 100))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub section: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DeckCardsOutput {
    pub deck: DeckRef,
    /// Sections this call created (always empty for a removal).
    pub created_sections: Vec<String>,
    pub items: Vec<DeckCardResult>,
    /// The snapshot taken before this edit ([`autosnapshot`]); absent when none was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_snapshot: Option<SnapshotSummary>,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

/// How the deck tools' descriptions name the special sections (shared by the card tools).
pub const SECTIONS_RULE: &str = "The command zone is the section named \"Commander\" (in a \
     format with a command zone — Commander, Brawl, Oathbreaker, … — the deck's commander, \
     colours and legality are read from it), \"Sideboard\" is the sideboard and \
     \"Maybeboard\" sits outside the deck.";

pub fn add_tool() -> Tool {
    Tool::new(
        ADD_NAME,
        format!(
            "Add copies of cards to one of the user's decks. Each item adds `quantity` copies \
             (a delta, never a total) of one exact printing to one section, to the foil count \
             when `foil` is true. With no `section` a card is filed by its type (\"Creatures\", \
             \"Lands\", …, else \"Mainboard\"); a named section the deck does not have yet is \
             created (listed in `created_sections`). {SECTIONS_RULE} Returns each card's \
             resulting counts in its section; an unknown card_id is reported on its item and \
             the other items still apply. With `preview: true` nothing is written and the \
             answer is exactly what the call would return. {AUTO_SNAPSHOT_RULE} \
             {DECK_CARDS_CONFIRMATION}"
        ),
        input_schema::<DeckCardsInput>(),
    )
    .with_title("Add deck cards")
    .with_annotations(write("Add deck cards", false))
}

pub fn remove_tool() -> Tool {
    Tool::new(
        REMOVE_NAME,
        format!(
            "Remove copies of cards from one of the user's decks. Each item removes `quantity` \
             copies (a delta, never a total) of one exact printing from one section, from the \
             foil count when `foil` is true. With no `section` the one section holding that \
             printing is used (if it is in several, name one). A count never goes below zero \
             and a printing with no copies left leaves the section, so report the resulting \
             counts this returns rather than assuming — `preview: true` returns them with \
             nothing written. Never creates a section. {SECTIONS_RULE} \
             {AUTO_SNAPSHOT_RULE} {DECK_CARDS_CONFIRMATION}"
        ),
        input_schema::<DeckCardsInput>(),
    )
    .with_title("Remove deck cards")
    .with_annotations(write("Remove deck cards", true))
}

/// Whether the call adds or removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Add,
    Remove,
}

/// A validated item: the trimmed id, the signed deltas and the named section, if any.
#[derive(Debug)]
pub struct Planned {
    card_id: String,
    quantity: i32,
    foil_quantity: i32,
    section: Option<String>,
}

/// Validate every item before anything is written: one out-of-range item rejects the call.
/// `min_items` is 1 for the card tools and 0 for `create_deck`'s `cards`.
pub fn plan(
    items: &[DeckCardItem],
    direction: Direction,
    min_items: usize,
) -> Result<Vec<Planned>, ToolFailure> {
    if items.len() < min_items || items.len() > MAX_DECK_ITEMS {
        return Err(ToolFailure::new(format!(
            "items must contain between {min_items} and {MAX_DECK_ITEMS} entries"
        )));
    }
    items
        .iter()
        .map(|item| {
            let card_id = item_id("card_id", &item.card_id, MAX_CARD_ID_CHARS)?;
            let quantity = item.quantity.unwrap_or(1);
            if !(1..=MAX_ITEM_QUANTITY).contains(&quantity) {
                return Err(ToolFailure::new(format!(
                    "quantity must be between 1 and {MAX_ITEM_QUANTITY} (card_id {card_id})"
                )));
            }
            let section = trimmed(item.section.as_deref());
            if section.is_some_and(|s| s.chars().count() > MAX_SECTION_CHARS) {
                return Err(ToolFailure::new(format!(
                    "section must be at most {MAX_SECTION_CHARS} characters (card_id {card_id})"
                )));
            }
            // `quantity` ≤ 100, so the cast is exact.
            let signed = match direction {
                Direction::Add => quantity as i32,
                Direction::Remove => -(quantity as i32),
            };
            let (quantity, foil_quantity) = if item.foil.unwrap_or(false) {
                (0, signed)
            } else {
                (signed, 0)
            };
            Ok(Planned {
                card_id: card_id.to_string(),
                quantity,
                foil_quantity,
                section: section.map(str::to_string),
            })
        })
        .collect()
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: DeckCardsInput,
    direction: Direction,
) -> Result<DeckCardsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let planned = plan(&input.items, direction, 1)?;
    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;
    let cards = lookup_cards(ctx, &game, &planned).await?;

    // The deck is loaded and every argument validated: nothing has been written yet. A step
    // that must precede the write (and be part of it) goes here.
    if preview::requested(input.preview) {
        let txn = preview::begin(ctx.state).await?;
        let resolution = resolve_on(&txn, &deck, &cards, &planned, direction).await?;
        let mut output = write_on(ctx, &txn, &deck, &cards, planned, resolution).await?;
        preview::discard(txn).await?;
        output.preview = true;
        Ok(output)
    } else {
        // Resolved — and a whole-call refusal such as the section cap decided — before the
        // automatic snapshot, so a refused call takes none.
        let resolution = resolve_on(&ctx.state.db, &deck, &cards, &planned, direction).await?;
        let auto_snapshot = autosnapshot::before_deck_edit(ctx, &deck).await?;
        let output = write_on(ctx, &ctx.state.db, &deck, &cards, planned, resolution).await?;
        Ok(DeckCardsOutput {
            auto_snapshot,
            ..output
        })
    }
}

/// The write and the answer, on `db` (the pool, or a preview's transaction).
async fn write_on<C: ConnectionTrait + TransactionTrait>(
    ctx: &ToolContext<'_>,
    db: &C,
    deck: &deck::Model,
    cards: &HashMap<String, card::Model>,
    planned: Vec<Planned>,
    resolution: Resolution,
) -> Result<DeckCardsOutput, ToolFailure> {
    let (created_sections, items) = write_resolved_on(db, deck, cards, planned, resolution).await?;
    Ok(DeckCardsOutput {
        deck: deck_ref_on(ctx, db, deck).await?,
        created_sections,
        items,
        auto_snapshot: None,
        preview: false,
    })
}

/// Every planned item's card, in one catalog read (before any write or preview transaction).
async fn lookup_cards(
    ctx: &ToolContext<'_>,
    game: &str,
    planned: &[Planned],
) -> Result<HashMap<String, card::Model>, ToolFailure> {
    if planned.is_empty() {
        return Ok(HashMap::new());
    }
    let ids: Vec<String> = planned.iter().map(|p| p.card_id.clone()).collect();
    cards_by_external_id(ctx.state, game, ids).await
}

/// One item on its way to the core: its slot in the output, and where it lands.
struct Resolved {
    index: usize,
    card_row_id: i32,
    section_name: String,
    section_key: SectionKey,
}

/// A target section: one the deck has, or one this call creates first.
enum SectionKey {
    Existing(i32),
    Created(String),
}

/// Apply planned items to `deck` (already loaded — the caller's): resolve every card in one
/// read and every section by name, create the missing target sections (adding only), then
/// send every surviving item to the adjust core in **one** call. Returns the created section
/// names and the per-item results, in input order. A core failure fails the whole call with
/// its message, and no card is written.
pub async fn apply(
    ctx: &ToolContext<'_>,
    game: &str,
    deck: &deck::Model,
    planned: Vec<Planned>,
    direction: Direction,
) -> Result<(Vec<String>, Vec<DeckCardResult>), ToolFailure> {
    let cards = lookup_cards(ctx, game, &planned).await?;
    apply_on(&ctx.state.db, deck, &cards, planned, direction).await
}

/// [`apply`] with the cards already looked up, every section read and write on `db` (the
/// pool, or a preview's transaction): [`resolve_on`], then [`write_resolved_on`].
async fn apply_on<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    deck: &deck::Model,
    cards: &HashMap<String, card::Model>,
    planned: Vec<Planned>,
    direction: Direction,
) -> Result<(Vec<String>, Vec<DeckCardResult>), ToolFailure> {
    let resolution = resolve_on(db, deck, cards, &planned, direction).await?;
    write_resolved_on(db, deck, cards, planned, resolution).await
}

/// Where every planned item lands, read but not yet written: the deck's sections, the
/// per-item failures so far (`None` = resolved), the resolved items and the target sections
/// still to be created.
#[derive(Default)]
struct Resolution {
    sections: DeckSections,
    results: Vec<Option<DeckCardResult>>,
    resolved: Vec<Resolved>,
    to_create: Vec<String>,
}

/// The read half of [`apply_on`]: resolve every card's section by name — writing nothing —
/// and refuse the whole call here when its new sections would pass the per-deck cap (the
/// core's own refusal, [`DeckSections::check_room`]), so a real call can take its automatic
/// snapshot between this and [`write_resolved_on`] knowing the call goes ahead.
async fn resolve_on<C: ConnectionTrait>(
    db: &C,
    deck: &deck::Model,
    cards: &HashMap<String, card::Model>,
    planned: &[Planned],
    direction: Direction,
) -> Result<Resolution, ToolFailure> {
    if planned.is_empty() {
        return Ok(Resolution::default());
    }
    let sections = DeckSections::load_on(db, deck).await?;
    let holders = match direction {
        Direction::Add => Default::default(),
        Direction::Remove => {
            let unnamed: Vec<i32> = planned
                .iter()
                .filter(|p| p.section.is_none())
                .filter_map(|p| cards.get(&p.card_id).map(|c| c.id))
                .collect();
            holding_sections(db, deck, unnamed).await?
        }
    };

    let mut results: Vec<Option<DeckCardResult>> = Vec::with_capacity(planned.len());
    let mut resolved = Vec::new();
    let mut to_create: Vec<String> = Vec::new();
    for (index, item) in planned.iter().enumerate() {
        let Some(card) = cards.get(&item.card_id) else {
            results.push(Some(DeckCardResult::failed(
                item.card_id.clone(),
                None,
                unknown_card(&item.card_id),
            )));
            continue;
        };
        let target = match direction {
            Direction::Add => {
                let name = item
                    .section
                    .clone()
                    .or_else(|| preset_section(card.type_line.as_deref()).map(str::to_string))
                    .unwrap_or_else(|| FALLBACK_SECTION.to_string());
                match sections.find(&name) {
                    Ok(Some(section)) => {
                        Ok((section.name.clone(), SectionKey::Existing(section.id)))
                    }
                    Ok(None) => {
                        if !to_create.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                            to_create.push(name.clone());
                        }
                        Ok((name.clone(), SectionKey::Created(name)))
                    }
                    // Several sections match only ignoring case: the item names them rather
                    // than picking one or creating a third variant.
                    Err(error) => Err(error),
                }
            }
            Direction::Remove => match &item.section {
                Some(name) => sections
                    .get(name)
                    .map(|s| (s.name.clone(), SectionKey::Existing(s.id))),
                None => sole_holder(&sections, holders.get(&card.id), "section")
                    .map(|s| (s.name.clone(), SectionKey::Existing(s.id))),
            },
        };
        match target {
            Ok((section_name, section_key)) => {
                results.push(None);
                resolved.push(Resolved {
                    index,
                    card_row_id: card.id,
                    section_name,
                    section_key,
                });
            }
            Err(error) => results.push(Some(DeckCardResult::failed(
                item.card_id.clone(),
                Some(CardLine::from(CardResponse::from(card.clone()))),
                error,
            ))),
        }
    }

    sections.check_room(to_create.len())?;
    Ok(Resolution {
        sections,
        results,
        resolved,
        to_create,
    })
}

/// The write half of [`apply_on`]: create the missing target sections, then send every
/// resolved item to the adjust core in **one** call. Returns the created section names and
/// the per-item results, in input order.
async fn write_resolved_on<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    deck: &deck::Model,
    cards: &HashMap<String, card::Model>,
    planned: Vec<Planned>,
    resolution: Resolution,
) -> Result<(Vec<String>, Vec<DeckCardResult>), ToolFailure> {
    let Resolution {
        mut sections,
        mut results,
        mut resolved,
        to_create,
    } = resolution;
    // Sections first (a failure stops the call before any card is written), then every
    // surviving item in one transaction.
    let created = sections.create_missing(db, deck, &to_create).await?;
    let mut deltas = Vec::with_capacity(resolved.len());
    for item in &mut resolved {
        let section_id = match &item.section_key {
            SectionKey::Existing(id) => *id,
            SectionKey::Created(name) => {
                let section = sections.get(name).map_err(|_| {
                    ToolFailure::new(format!("section '{name}' could not be created"))
                })?;
                item.section_name = section.name.clone();
                section.id
            }
        };
        let planned_item = &planned[item.index];
        deltas.push(DeckCardDelta {
            card_id: item.card_row_id,
            section_id,
            quantity: planned_item.quantity,
            foil_quantity: planned_item.foil_quantity,
        });
    }
    let counts = if deltas.is_empty() {
        Vec::new()
    } else {
        adjust_deck_cards(db, deck, &deltas).await?
    };

    for (item, count) in resolved.into_iter().zip(counts) {
        let planned_item = &planned[item.index];
        let card = cards
            .get(&planned_item.card_id)
            .map(|c| CardLine::from(CardResponse::from(c.clone())));
        results[item.index] = Some(DeckCardResult {
            card_id: planned_item.card_id.clone(),
            card,
            section: Some(item.section_name),
            quantity: Some(count.quantity),
            foil_quantity: Some(count.foil_quantity),
            error: None,
        });
    }
    let items = results
        .into_iter()
        .zip(&planned)
        .map(|(result, item)| {
            result.unwrap_or_else(|| {
                DeckCardResult::failed(item.card_id.clone(), None, "not applied".to_string())
            })
        })
        .collect();
    Ok((created, items))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(card_id: &str, quantity: Option<u32>, section: Option<&str>) -> DeckCardItem {
        DeckCardItem {
            card_id: card_id.to_string(),
            quantity,
            foil: None,
            section: section.map(str::to_string),
        }
    }

    #[test]
    fn caps_refuse_the_whole_call() {
        assert!(plan(&[], Direction::Add, 1).is_err());
        assert!(plan(&[], Direction::Add, 0).is_ok());
        let many: Vec<DeckCardItem> = (0..101).map(|i| item(&i.to_string(), None, None)).collect();
        assert!(plan(&many, Direction::Add, 0).is_err());
        assert!(plan(&[item("a", Some(0), None)], Direction::Add, 1).is_err());
        assert!(plan(&[item("a", Some(101), None)], Direction::Add, 1).is_err());
        assert!(plan(&[item(" ", None, None)], Direction::Add, 1).is_err());
        assert!(plan(&[item(&"x".repeat(201), None, None)], Direction::Add, 1).is_err());
        assert!(
            plan(
                &[item("a", None, Some(&"s".repeat(101)))],
                Direction::Add,
                1
            )
            .is_err()
        );
    }

    #[test]
    fn deltas_are_signed_and_blank_sections_are_absent() {
        let planned = plan(
            &[
                item(" a ", Some(3), Some("  ")),
                item("b", None, Some(" Lands ")),
            ],
            Direction::Remove,
            1,
        )
        .expect("valid");
        assert_eq!(planned[0].card_id, "a");
        assert_eq!((planned[0].quantity, planned[0].foil_quantity), (-3, 0));
        assert_eq!(planned[0].section, None);
        assert_eq!(planned[1].section.as_deref(), Some("Lands"));
    }
}
