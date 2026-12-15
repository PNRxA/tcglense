//! `create_deck_section` / `update_deck_section` / `delete_deck_section` /
//! `reorder_deck_sections`: the sections of one of the caller's decks, through the deck page's
//! section cores ([`crate::handlers::decks::create_section_in`] — validation, the per-deck
//! cap, exact-name uniqueness, appended last; [`crate::handlers::decks::update_section_in`];
//! [`crate::handlers::decks::delete_section_on`] — the cards re-filed into the fallback
//! section, merging; [`crate::handlers::decks::reorder_sections_in`]).
//!
//! Sections are addressed by name ([`super::deck_sections`]: exact first, then the one
//! ASCII-case-insensitive match — several is "ambiguous"); only `create_deck_section` ever
//! creates one, and neither it nor a rename takes a name another section has ignoring case.
//! Every answer carries the deck's sections as they stand after the change.
//!
//! All four are write tools: `server.rs`'s dispatch refuses them for a read-only credential
//! before `run` is reached. Every input is validated before anything is written; a deck that
//! is not the caller's is `"deck not found"` ([`load_deck`]).
//!
//! `delete_deck_section` alone takes `preview: true` ([`super::preview`]): the real delete
//! (where the cards are re-filed, merged) runs in a transaction that is then rolled back, so
//! the answer says where the cards would go and how many, with nothing written. The other
//! three tools' outcomes are plain from their arguments.

use rmcp::model::Tool;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, TransactionTrait};
use serde::Serialize;

use crate::auth::username::handle_of;
use crate::entities::prelude::DeckCard;
use crate::entities::{deck, deck_card};
use crate::error::AppError;
use crate::handlers::decks::{
    MAX_SECTIONS_PER_DECK, UpdateSectionRequest, create_section_in, deck_detail_on,
    delete_section_on, is_maybeboard_section_name, load_deck, reorder_sections_in,
    update_section_in,
};

use super::deck_cards::{DeckRef, deck_ref_on};
use super::deck_sections::DeckSections;
use super::deck_snapshots::SnapshotSummary;
use super::deck_snapshots::autosnapshot::{self, AUTO_SNAPSHOT_RULE};
use super::decks::{MAX_SECTION_CHARS, SectionSummary, section_summaries};
use super::{
    SECTION_CONFIRMATION, ToolContext, ToolFailure, input_schema, preview, required,
    resolve_deck_id, resolve_game, write,
};

mod inputs;

pub use inputs::{
    CreateDeckSectionInput, DeleteDeckSectionInput, ReorderDeckSectionsInput,
    UpdateDeckSectionInput,
};

pub const CREATE_NAME: &str = "create_deck_section";
pub const UPDATE_NAME: &str = "update_deck_section";
pub const DELETE_NAME: &str = "delete_deck_section";
pub const REORDER_NAME: &str = "reorder_deck_sections";
/// Most names a reorder takes — the per-deck section cap (a deck never has more).
pub const MAX_REORDER_SECTIONS: usize = MAX_SECTIONS_PER_DECK as usize;
/// Highest `position` `update_deck_section` stores. REST takes any `i32`; over MCP it is a
/// non-negative sort key, far above the section cap (a reorder numbers them `0..n`).
pub const MAX_SECTION_POSITION: i64 = 10_000;

/// The sentence `delete_deck_section`'s description ends with: preview first, then show the
/// user which deck and section and where its cards go, and get their explicit confirmation.
/// The other three section tools keep [`SECTION_CONFIRMATION`].
pub const SECTION_DELETE_CONFIRMATION: &str = "Before the real call, call it with `preview: \
     true` (nothing is written, and no automatic snapshot is taken) and show the user which \
     deck and section will be deleted and \
     where its cards go — the section `deleted.moved_to` names and how many copies \
     (`deleted.card_count`) — then make the real call only after getting their explicit \
     confirmation.";

/// A section tool's answer: the deck, the section the call created or changed (or the one
/// it deleted), and every section of the deck after the change, in order.
#[derive(Debug, Serialize)]
pub struct DeckSectionsOutput {
    pub deck: DeckRef,
    /// The section created or updated, as stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<SectionSummary>,
    /// The section deleted, and where its cards went.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<DeletedSection>,
    /// Every section of the deck after the change, in order.
    pub sections: Vec<SectionSummary>,
    /// The snapshot taken before this edit ([`autosnapshot`]); absent when none was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_snapshot: Option<SnapshotSummary>,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

#[derive(Debug, Serialize)]
pub struct DeletedSection {
    pub name: String,
    /// Copies (regular + foil) the section held, now in `moved_to`.
    pub card_count: i64,
    /// The section its cards were re-filed into (merged with copies already there).
    pub moved_to: String,
}

/// What a section's name means, for the two tools that set one. Unlike the card tools'
/// `SECTIONS_RULE` (whose sections are created with the flag seeded from the name), these
/// can set `is_maybeboard` against the name, and a rename never changes it — the column is
/// the only thing that puts a section in or out of the deck.
pub const SECTION_NAME_RULE: &str = "A section's name decides two things: the section \
     named \"Commander\" is the command zone (in a format with a command zone — Commander, \
     Brawl, Oathbreaker, … — the deck's commander, colours and legality are read from it) and \
     \"Sideboard\" is the sideboard. Whether a section is a maybeboard (outside the deck) is \
     its `is_maybeboard` flag alone, never its name.";

pub fn create_tool() -> Tool {
    Tool::new(
        CREATE_NAME,
        format!(
            "Add a section to one of the user's decks, after its last section. The name must \
             not be one the deck already has, ignoring case. `is_maybeboard` omitted is true \
             only for a maybeboard name (\"Maybeboard\", \"Considering\"); given, it wins over \
             the name. A maybeboard's cards don't count as part of the deck. \
             {SECTION_NAME_RULE} add_deck_cards and move_deck_cards create a \
             missing section themselves, so this is only needed for an empty one or an \
             explicit flag. Returns the new section and the deck's sections. \
             {AUTO_SNAPSHOT_RULE} {SECTION_CONFIRMATION}"
        ),
        input_schema::<CreateDeckSectionInput>(),
    )
    .with_title("Create deck section")
    .with_annotations(write("Create deck section", false))
}

pub fn update_tool() -> Tool {
    Tool::new(
        UPDATE_NAME,
        format!(
            "Rename a section of one of the user's decks, move it with a new `position`, or \
             flip `is_maybeboard`. Give at least one of `new_name`, `is_maybeboard`, \
             `position`; an omitted field is left as it is. Flipping `is_maybeboard` moves the \
             whole section in or out of the deck without touching its cards: true makes it a \
             maybeboard, whose cards don't count as part of the deck (card count, value, \
             legality, analysis); false counts them again. {SECTION_NAME_RULE} So a rename can \
             make or unmake the command zone or the sideboard, but never moves a section in or \
             out of the deck: when renaming to or from a maybeboard name (\"Maybeboard\", \
             \"Considering\"), set `is_maybeboard` explicitly. The new name must not be another \
             section's, ignoring case. To put several sections in order, use \
             reorder_deck_sections. Never creates a section. Returns the section as stored \
             and the deck's sections. {AUTO_SNAPSHOT_RULE} {SECTION_CONFIRMATION}"
        ),
        input_schema::<UpdateDeckSectionInput>(),
    )
    .with_title("Update deck section")
    .with_annotations(write("Update deck section", true))
}

pub fn delete_tool() -> Tool {
    Tool::new(
        DELETE_NAME,
        format!(
            "Delete a section of one of the user's decks. Its cards are not deleted: they are \
             re-filed into the deck's first remaining section (the first in the deck's order \
             — whatever it is, even \"Commander\" or a maybeboard), merged with copies of the \
             same printing already there; `deleted.moved_to` names it, so to send the cards \
             somewhere else move them with move_deck_cards first. The last section of a deck \
             cannot be deleted. Never creates a section. Returns the deck's remaining \
             sections. With `preview: true` nothing is written and the answer is exactly what \
             the call would return. {AUTO_SNAPSHOT_RULE} {SECTION_DELETE_CONFIRMATION}"
        ),
        input_schema::<DeleteDeckSectionInput>(),
    )
    .with_title("Delete deck section")
    .with_annotations(write("Delete deck section", true))
}

pub fn reorder_tool() -> Tool {
    Tool::new(
        REORDER_NAME,
        format!(
            "Put the sections of one of the user's decks in a new order. `sections` must name \
             every one of the deck's sections exactly once (get_deck lists them), in the order \
             wanted; a list with a section missing, unknown or repeated is refused and \
             nothing changes. Their positions become 0, 1, 2, … in that order. Never creates \
             a section. Returns the deck's sections in the new order. {AUTO_SNAPSHOT_RULE} \
             {SECTION_CONFIRMATION}"
        ),
        input_schema::<ReorderDeckSectionsInput>(),
    )
    .with_title("Reorder deck sections")
    .with_annotations(write("Reorder deck sections", false))
}

/// A required section-name argument, trimmed: blank or over the deck rule's length is the
/// whole call refused.
fn required_name<'a>(field: &str, value: &'a str) -> Result<&'a str, ToolFailure> {
    required(field, value, MAX_SECTION_CHARS)
}

/// The answer every section tool gives: the deck and its sections as they now stand, and the
/// snapshot taken before the edit, if one was.
async fn answer(
    ctx: &ToolContext<'_>,
    deck: &deck::Model,
    touched: Option<i32>,
    auto_snapshot: Option<SnapshotSummary>,
) -> Result<DeckSectionsOutput, ToolFailure> {
    let output = answer_on(ctx, &ctx.state.db, deck, touched, None).await?;
    Ok(DeckSectionsOutput {
        auto_snapshot,
        ..output
    })
}

/// [`answer`] read on `db` (the pool, or a preview's transaction).
async fn answer_on<C: ConnectionTrait>(
    ctx: &ToolContext<'_>,
    db: &C,
    deck: &deck::Model,
    touched: Option<i32>,
    deleted: Option<DeletedSection>,
) -> Result<DeckSectionsOutput, ToolFailure> {
    let detail = deck_detail_on(db, deck, handle_of(&ctx.principal.user)).await?;
    let sections = section_summaries(&detail);
    // `section_summaries` keeps the detail's section order, so an index carries over.
    let section = touched
        .and_then(|id| detail.sections.iter().position(|s| s.id == id))
        .and_then(|index| sections.get(index).cloned());
    Ok(DeckSectionsOutput {
        deck: deck_ref_on(ctx, db, deck).await?,
        section,
        deleted,
        sections,
        auto_snapshot: None,
        preview: false,
    })
}

/// Load the caller's deck and its sections, and resolve `name` among them.
async fn load_with_section(
    ctx: &ToolContext<'_>,
    game: &str,
    deck_id: i32,
    name: &str,
) -> Result<(deck::Model, DeckSections, i32), ToolFailure> {
    let deck = load_deck(ctx.state, ctx.principal.user.id, game, deck_id).await?;
    let sections = DeckSections::load(ctx.state, &deck).await?;
    let id = sections.get(name).map_err(ToolFailure::new)?.id;
    Ok((deck, sections, id))
}

pub async fn create(
    ctx: &ToolContext<'_>,
    input: CreateDeckSectionInput,
) -> Result<DeckSectionsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let name = required_name("name", &input.name)?;
    let is_maybeboard = input
        .is_maybeboard
        .unwrap_or_else(|| is_maybeboard_section_name(name));

    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;
    // REST's uniqueness is exact; over MCP a name only case tells apart from an existing one
    // is refused too, so by-name addressing never meets a pair this tool made. The cap is
    // the core's own refusal, decided here so a refused call takes no automatic snapshot.
    let sections = DeckSections::load(ctx.state, &deck).await?;
    sections.check_new_name(name, None)?;
    sections.check_room(1)?;
    let auto_snapshot = autosnapshot::before_deck_edit(ctx, &deck).await?;
    let created = create_section_in(ctx.state, &deck, name, is_maybeboard).await?;
    answer(ctx, &deck, Some(created.id), auto_snapshot).await
}

pub async fn update(
    ctx: &ToolContext<'_>,
    input: UpdateDeckSectionInput,
) -> Result<DeckSectionsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let section = required_name("section", &input.section)?;
    if input.new_name.is_none() && input.is_maybeboard.is_none() && input.position.is_none() {
        return Err(ToolFailure::new(
            "give at least one of new_name, is_maybeboard or position",
        ));
    }
    let new_name = match input.new_name.as_deref() {
        Some(name) => Some(required_name("new_name", name)?.to_string()),
        None => None,
    };
    let position = match input.position {
        // In range, so the cast is exact.
        Some(p) if (0..=MAX_SECTION_POSITION).contains(&p) => Some(p as i32),
        Some(_) => {
            return Err(ToolFailure::new(format!(
                "position must be between 0 and {MAX_SECTION_POSITION}"
            )));
        }
        None => None,
    };

    let (deck, sections, section_id) = load_with_section(ctx, &game, deck_id, section).await?;
    if let Some(name) = &new_name {
        sections.check_new_name(name, Some(section_id))?;
    }
    let request = UpdateSectionRequest {
        name: new_name,
        position,
        is_maybeboard: input.is_maybeboard,
    };
    let auto_snapshot = autosnapshot::before_deck_edit(ctx, &deck).await?;
    update_section_in(ctx.state, &deck, section_id, request).await?;
    answer(ctx, &deck, Some(section_id), auto_snapshot).await
}

pub async fn delete(
    ctx: &ToolContext<'_>,
    input: DeleteDeckSectionInput,
) -> Result<DeckSectionsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let section = required_name("section", &input.section)?;

    let (deck, sections, section_id) = load_with_section(ctx, &game, deck_id, section).await?;
    // A deck's only section is the core's own refusal (409), decided here — for a preview and
    // a real call alike — so a refused call takes no automatic snapshot.
    sections.check_deletable(section_id)?;
    // Read before the delete, for the answer: the section's name, its copies and where the
    // core re-files them (its own rule, restated by `fallback_for`).
    let name = sections
        .by_id(section_id)
        .map(|s| s.name.clone())
        .unwrap_or_default();
    let moved_to = sections
        .fallback_for(section_id)
        .map(|s| s.name.clone())
        .unwrap_or_default();
    let card_count: i64 = DeckCard::find()
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .filter(deck_card::Column::SectionId.eq(section_id))
        .all(&ctx.state.db)
        .await
        .map_err(|e| ToolFailure::from(AppError::from(e)))?
        .iter()
        .map(|row| i64::from(row.quantity) + i64::from(row.foil_quantity))
        .sum();

    let deleted = DeletedSection {
        name,
        card_count,
        moved_to,
    };

    // The deck is loaded and every argument validated: nothing has been written yet. A step
    // that must precede the write (and be part of it) goes here.
    if preview::requested(input.preview) {
        let txn = preview::begin(ctx.state).await?;
        let mut output = delete_on(ctx, &txn, &deck, section_id, deleted).await?;
        preview::discard(txn).await?;
        output.preview = true;
        Ok(output)
    } else {
        let auto_snapshot = autosnapshot::before_deck_edit(ctx, &deck).await?;
        let output = delete_on(ctx, &ctx.state.db, &deck, section_id, deleted).await?;
        Ok(DeckSectionsOutput {
            auto_snapshot,
            ..output
        })
    }
}

/// The delete and the answer, on `db` (the pool, or a preview's transaction).
async fn delete_on<C: ConnectionTrait + TransactionTrait>(
    ctx: &ToolContext<'_>,
    db: &C,
    deck: &deck::Model,
    section_id: i32,
    deleted: DeletedSection,
) -> Result<DeckSectionsOutput, ToolFailure> {
    delete_section_on(db, deck, section_id).await?;
    answer_on(ctx, db, deck, None, Some(deleted)).await
}

pub async fn reorder(
    ctx: &ToolContext<'_>,
    input: ReorderDeckSectionsInput,
) -> Result<DeckSectionsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    if input.sections.is_empty() || input.sections.len() > MAX_REORDER_SECTIONS {
        return Err(ToolFailure::new(format!(
            "sections must contain between 1 and {MAX_REORDER_SECTIONS} names"
        )));
    }
    for name in &input.sections {
        required_name("sections", name)?;
    }

    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;
    let sections = DeckSections::load(ctx.state, &deck).await?;
    let ids = sections
        .resolve_order(&input.sections)
        .map_err(ToolFailure::new)?;
    let auto_snapshot = autosnapshot::before_deck_edit(ctx, &deck).await?;
    reorder_sections_in(ctx.state, &deck, &ids).await?;
    answer(ctx, &deck, None, auto_snapshot).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_rule_never_says_a_name_makes_a_maybeboard() {
        let create = create_tool();
        let update = update_tool();
        for tool in [&create, &update] {
            let description = tool.description.as_deref().unwrap_or_default();
            assert!(description.contains(SECTION_NAME_RULE), "{}", tool.name);
            assert!(
                !description.contains("sits outside the deck"),
                "{}",
                tool.name
            );
            assert!(description.contains("ignoring case"), "{}", tool.name);
        }
        let update = update.description.as_deref().unwrap_or_default();
        assert!(
            update.contains("never moves a section in or out of the deck"),
            "{update}"
        );
        assert!(
            update.contains("set `is_maybeboard` explicitly"),
            "{update}"
        );
        let create = create.description.as_deref().unwrap_or_default();
        assert!(create.contains("given, it wins over the name"), "{create}");
    }

    #[test]
    fn a_required_name_is_trimmed_and_bounded() {
        assert_eq!(required_name("name", "  Tokens ").ok(), Some("Tokens"));
        assert!(required_name("name", "   ").is_err());
        assert!(required_name("name", &"s".repeat(101)).is_err());
        assert!(required_name("name", &"é".repeat(100)).is_ok());
    }
}
