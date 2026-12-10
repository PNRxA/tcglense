//! `compare_decks`: what differs between two of the user's decks — either side optionally as
//! it was at one of its snapshots (`snapshot_id` / `other_snapshot_id`) — through the REST
//! diffs' own pieces: both decks [`load_deck`]ed (base first, as `diff_decks_for` does), a
//! live side read through the deck page's `deck_detail`, a snapshot side through the snapshot
//! read's `snapshot_deck_detail` (after `load_snapshot` scopes it to that deck: another deck's
//! snapshot is "snapshot not found"), then the one pure fold, `diff_decks` — never a second
//! diff. With neither snapshot this is exactly `GET …/diff/{other_id}`; with the same deck on
//! both sides and `snapshot_id` it is `GET …/snapshots/{id}/diff` ("what changed since").
//! A snapshot is only ever of one of the caller's own decks — this tool has no public or
//! precon side for one to combine with. The fold is by card **name**: every printing and both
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

use crate::auth::username::handle_of;
use crate::entities::deck;
use crate::handlers::decks::snapshots::{
    DeckSnapshotMissingCard, load_snapshot, snapshot_deck_detail,
};
use crate::handlers::decks::{
    DeckDetail, DeckDiff, DeckDiffChange, DeckDiffEntry, deck_detail, diff_decks, load_deck,
};

use super::deck_snapshots::{SnapshotSummary, resolve_snapshot_id};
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
    /// The deck to compare it with (another `deck_id` from list_decks, or the same one).
    #[schemars(range(min = 1))]
    pub other_deck_id: i64,
    /// Compare the base deck as it was at this snapshot of it (a `snapshot_id` from
    /// list_deck_snapshots for `deck_id`) instead of as it is now.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub snapshot_id: Option<i64>,
    /// Compare the other deck as it was at this snapshot of it (a `snapshot_id` from
    /// list_deck_snapshots for `other_deck_id`) instead of as it is now.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub other_snapshot_id: Option<i64>,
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
    /// Whether `cards`, any section's `entries` or a snapshot side's `missing` was cut.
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
    /// The snapshot this side is the deck as of; absent when it is the deck now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<SnapshotSummary>,
    /// For a snapshot side: the cards it holds that are no longer in the catalog (so not
    /// compared), by name — at most 200, the rest counted in `missing_total`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<Vec<DeckSnapshotMissingCard>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing_total: Option<usize>,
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
         with exact totals and `truncated`. Either side can be the deck as it was at one of \
         its snapshots (`snapshot_id` for the base, `other_snapshot_id` for the other; from \
         list_deck_snapshots): the same deck on both sides with `snapshot_id` says what \
         changed since that snapshot, and with `other_snapshot_id` what restoring it would \
         change. A deck that is not the user's is \"deck not found\" and another deck's \
         snapshot \"snapshot not found\"; a deck compared with itself has no differences.",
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
    let snapshot_id = input
        .snapshot_id
        .map(|id| resolve_snapshot_id("snapshot_id", id))
        .transpose()?;
    let other_snapshot_id = input
        .other_snapshot_id
        .map(|id| resolve_snapshot_id("other_snapshot_id", id))
        .transpose()?;

    // Both sides are ownership-checked first, base then other — `diff_decks_for`'s order, so
    // a foreign id on either is the one "deck not found" before any snapshot is looked at.
    let user = &ctx.principal.user;
    let base = load_deck(ctx.state, user.id, &game, deck_id).await?;
    let other = load_deck(ctx.state, user.id, &game, other_id).await?;
    let base = side_detail(ctx, &base, snapshot_id).await?;
    let other = side_detail(ctx, &other, other_snapshot_id).await?;
    let diff = diff_decks(&base.detail, &other.detail);
    Ok(project(ctx, &game, diff, base.snapshot, other.snapshot))
}

/// One side, read as a deck: the deck now, or as it was at one of its snapshots.
struct Side {
    detail: DeckDetail,
    snapshot: Option<(SnapshotSummary, Vec<DeckSnapshotMissingCard>)>,
}

async fn side_detail(
    ctx: &ToolContext<'_>,
    deck: &deck::Model,
    snapshot_id: Option<i32>,
) -> Result<Side, ToolFailure> {
    let handle = handle_of(&ctx.principal.user);
    let Some(snapshot_id) = snapshot_id else {
        return Ok(Side {
            detail: deck_detail(ctx.state, deck, handle).await?,
            snapshot: None,
        });
    };
    let snapshot = load_snapshot(ctx.state, deck.id, snapshot_id).await?;
    let (detail, missing) = snapshot_deck_detail(ctx.state, deck, &snapshot, handle).await?;
    let summary = crate::handlers::decks::snapshots::DeckSnapshotSummary::from(&snapshot);
    Ok(Side {
        detail,
        snapshot: Some((summary.into(), missing)),
    })
}

/// Shape the diff for an assistant, within the caps.
fn project(
    ctx: &ToolContext<'_>,
    game: &str,
    diff: DeckDiff,
    base_snapshot: Option<(SnapshotSummary, Vec<DeckSnapshotMissingCard>)>,
    other_snapshot: Option<(SnapshotSummary, Vec<DeckSnapshotMissingCard>)>,
) -> CompareDecksOutput {
    let mut truncated = false;
    let mut side =
        |side: crate::handlers::decks::DeckDiffSide,
         snapshot: Option<(SnapshotSummary, Vec<DeckSnapshotMissingCard>)>| {
            let (snapshot, missing, missing_total) = match snapshot {
                Some((summary, missing)) => {
                    let total = missing.len();
                    truncated |= total > MAX_DIFF_CARDS;
                    let kept = missing.into_iter().take(MAX_DIFF_CARDS).collect();
                    (Some(summary), Some(kept), Some(total))
                }
                None => (None, None, None),
            };
            DiffSide {
                url: ctx.links.deck_page(game, side.id),
                deck_id: side.id,
                name: side.name,
                format: side.format,
                total_cards: side.total_cards,
                snapshot,
                missing,
                missing_total,
            }
        };
    let base = side(diff.base, base_snapshot);
    let other = side(diff.other, other_snapshot);
    let (cards, cards_total, cut) = capped(diff.cards, MAX_DIFF_CARDS);
    truncated |= cut;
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
        base,
        other,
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
