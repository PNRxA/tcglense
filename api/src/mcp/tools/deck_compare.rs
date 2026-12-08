//! `compare_decks`: what differs between two of the user's decks, through the REST diff's
//! core ([`diff_decks_for`] — both decks [`load_deck`]ed, both read through the deck page's
//! `deck_detail`, then the pure fold). The fold is by card **name**: every printing and both
//! finishes of a card are one entry, so a printing swap is not a change and a split playset
//! is one card; a different regular/foil split alone is a `finish` change. The deck-wide list
//! is over the deck proper (maybeboards out); the per-section lists match sections by name
//! and include maybeboards, flagged.
//!
//! A read. `GET …/diff/{other_id}` is the General per-user class, so nothing is charged
//! beyond `/api/mcp`'s own bucket. Bounded: at most [`MAX_DIFF_CARDS`] deck-wide entries and
//! [`MAX_SECTION_ENTRIES`] per-section entries in all, each list with its exact total.
//!
//! [`load_deck`]: crate::handlers::decks::load_deck

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::decks::{DeckDiff, DeckDiffChange, DeckDiffEntry, diff_decks_for};

use super::{ToolContext, ToolFailure, input_schema, read_only, resolve_deck_id, resolve_game};

pub const NAME: &str = "compare_decks";
/// Most deck-wide entries one answer carries; more sets `truncated` (with the exact count).
pub const MAX_DIFF_CARDS: usize = 200;
/// Most per-section entries one answer carries, across every section.
pub const MAX_SECTION_ENTRIES: usize = 200;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CompareDecksInput {
    /// The base deck (a `deck_id` from list_decks).
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// The deck to compare it with (another `deck_id` from list_decks).
    #[schemars(range(min = 1))]
    pub other_deck_id: i64,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CompareDecksOutput {
    pub base: DiffSide,
    pub other: DiffSide,
    /// How many cards (names, not rows) differ per kind of change over the deck proper,
    /// and how many are held identically — exact, whatever `cards` was cut to.
    pub summary: crate::handlers::decks::DeckDiffSummary,
    /// The deck-wide differences over the deck proper (maybeboards excluded), section-
    /// agnostic — a card moved between sections nets to nothing here: added first, then
    /// removed, changed, finish; by name within each. At most 200.
    pub cards: Vec<DiffLine>,
    /// How many deck-wide entries there are in all.
    pub cards_total: usize,
    /// Per section, matched by name (the base deck's order, then sections only the other
    /// deck has), listed only when something in it differs. A card moved between sections
    /// shows in both. At most 200 entries across every section.
    pub sections: Vec<DiffSection>,
    /// Whether `cards` or any section's `entries` was cut.
    pub truncated: bool,
}

/// One side of the comparison.
#[derive(Debug, Serialize)]
pub struct DiffSide {
    pub deck_id: i32,
    pub name: String,
    pub format: Option<String>,
    /// Copies in the deck proper (maybeboards excluded).
    pub total_cards: i64,
    /// An absolute link to the deck's page.
    pub url: String,
}

/// One card that differs, folded across every printing and both finishes.
#[derive(Debug, Serialize)]
pub struct DiffLine {
    /// The card's name — what the fold is keyed by.
    pub name: String,
    /// `added` (only in the other deck), `removed` (only in the base deck), `changed` (a
    /// different number of copies) or `finish` (same copies, different regular/foil split).
    pub change: DeckDiffChange,
    /// Copies in the base deck, every printing and finish (0 when added).
    pub base_quantity: i64,
    /// Copies in the other deck (0 when removed).
    pub other_quantity: i64,
    /// `other_quantity - base_quantity`.
    pub delta: i64,
    pub base_foil_quantity: i64,
    pub other_foil_quantity: i64,
    /// One printing of the card (the base deck's first, else the other's): its `card_id`
    /// for the card tools, set code and collector number.
    pub card_id: String,
    pub set_code: String,
    pub collector_number: String,
}

impl From<DeckDiffEntry> for DiffLine {
    fn from(entry: DeckDiffEntry) -> Self {
        Self {
            name: entry.name,
            change: entry.change,
            base_quantity: entry.base_quantity,
            other_quantity: entry.other_quantity,
            delta: entry.delta,
            base_foil_quantity: entry.base_foil_quantity,
            other_foil_quantity: entry.other_foil_quantity,
            card_id: entry.card.id,
            set_code: entry.card.set_code,
            collector_number: entry.card.collector_number,
        }
    }
}

/// The differences within one section.
#[derive(Debug, Serialize)]
pub struct DiffSection {
    pub name: String,
    /// Whether each deck has a section of this name.
    pub in_base: bool,
    pub in_other: bool,
    /// The section sits outside the deck proper (the base's flag, else the other's).
    pub is_maybeboard: bool,
    /// Cards held identically in this section of both decks.
    pub unchanged: i64,
    /// The cards that differ here, in the deck-wide order.
    pub entries: Vec<DiffLine>,
    /// How many entries the section has in all.
    pub entries_total: usize,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Compare two of the user's decks (`deck_id` is the base, `other_deck_id` the other; \
         both from list_decks): which cards the other deck adds, removes, or runs a different \
         number of copies of, and which differ only in their regular/foil split (`finish`). \
         Cards are folded by name across every printing and both finishes, so swapping one \
         printing for another is not a difference and a playset split across printings is one \
         card. `cards` and `summary` cover the deck proper (maybeboards excluded) and ignore \
         which section a card is in; `sections` matches sections by name (maybeboards \
         included, flagged), so a card moved between sections shows as removed from one and \
         added to the other there. Up to 200 deck-wide entries and 200 section entries in all, \
         with exact totals and `truncated`. A deck that is not the user's is \"deck not \
         found\"; a deck compared with itself has no differences.",
        input_schema::<CompareDecksInput>(),
    )
    .with_title("Compare decks")
    .with_annotations(read_only("Compare decks"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: CompareDecksInput,
) -> Result<CompareDecksOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let other_id = resolve_deck_id(input.other_deck_id)
        .map_err(|_| ToolFailure::new("other_deck_id must be a positive integer"))?;
    let diff = diff_decks_for(ctx.state, &ctx.principal.user, &game, deck_id, other_id).await?;
    Ok(project(ctx, &game, diff))
}

/// Shape the diff for an assistant, within the caps.
fn project(ctx: &ToolContext<'_>, game: &str, diff: DeckDiff) -> CompareDecksOutput {
    let side = |side: crate::handlers::decks::DeckDiffSide| DiffSide {
        url: ctx.links.deck_page(game, side.id),
        deck_id: side.id,
        name: side.name,
        format: side.format,
        total_cards: side.total_cards,
    };
    let (cards, cards_total, mut truncated) = capped(diff.cards, MAX_DIFF_CARDS);
    let mut budget = MAX_SECTION_ENTRIES;
    let sections = diff
        .sections
        .into_iter()
        .map(|section| {
            let (entries, entries_total, cut) = capped(section.entries, budget);
            budget -= entries.len();
            truncated |= cut;
            DiffSection {
                name: section.name,
                in_base: section.base_section_id.is_some(),
                in_other: section.other_section_id.is_some(),
                is_maybeboard: section.is_maybeboard,
                unchanged: section.unchanged,
                entries,
                entries_total,
            }
        })
        .collect();
    CompareDecksOutput {
        base: side(diff.base),
        other: side(diff.other),
        summary: diff.summary,
        cards,
        cards_total,
        sections,
        truncated,
    }
}

/// The first `cap` entries as lines, the total, and whether any were cut.
fn capped<T, U: From<T>>(entries: Vec<T>, cap: usize) -> (Vec<U>, usize, bool) {
    let total = entries.len();
    let lines = entries.into_iter().take(cap).map(U::from).collect();
    (lines, total, total > cap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capping_keeps_the_head_and_the_exact_total() {
        let (lines, total, cut) = capped::<u8, u16>(vec![0, 1, 2, 3, 4], 3);
        assert_eq!((lines, total, cut), (vec![0, 1, 2], 5, true));
        let (lines, total, cut) = capped::<u8, u16>(vec![7], 3);
        assert_eq!((lines, total, cut), (vec![7], 1, false));
        // A spent budget lists nothing but still counts the section's entries.
        let (lines, total, cut) = capped::<u8, u16>(vec![7], 0);
        assert_eq!((lines, total, cut), (vec![], 1, true));
    }
}
