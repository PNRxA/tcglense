//! The **assistant snapshot** (issue #774): the safety net under an assistant's deck edits.
//!
//! Before an MCP tool changes an **existing** deck's sections or cards — `add_deck_cards`,
//! `remove_deck_cards`, `move_deck_cards`, `change_deck_card_printings`,
//! `create_deck_section`, `update_deck_section`, `delete_deck_section`,
//! `reorder_deck_sections` — it calls [`before_deck_edit`] once, after the deck is loaded and
//! every argument validated, on its **real** branch only (a preview takes none). The core
//! ([`take_assistant_snapshot`]) takes an `assistant` snapshot unless the deck's newest one is
//! younger than 30 minutes — a fixed window from that snapshot, so at most one per half hour
//! per deck — in its own transaction committed **before** the edit's (a snapshot of a state
//! the edit then fails to change is harmless), and the tool returns it as `auto_snapshot` so
//! the assistant can tell the user how to undo the edit.
//!
//! Not here: `restore_deck_snapshot` (it takes its own undo), the snapshot tools themselves,
//! `update_deck` (a restore never brings the header back), `delete_deck`, the tools that make
//! a new deck (`create_deck`, `copy_deck`, `import_deck` — nothing to protect yet) and the
//! folder tools. REST and the web app never take one: this is the MCP layer's net only.

use crate::entities::deck;
use crate::handlers::decks::snapshots::{DeckSnapshotSummary, take_assistant_snapshot};

use super::super::{ToolContext, ToolFailure};
use super::SnapshotSummary;

/// The sentence each of the eight tools' descriptions carries (before its confirmation
/// sentence, which stays last).
pub const AUTO_SNAPSHOT_RULE: &str = "Unless an edit already saved one in the last half hour, \
     this call first saves an automatic snapshot of the deck, returned as `auto_snapshot` (at \
     most one per half hour, so in a long session the earliest one undoes the whole session): \
     restoring that `snapshot_id` with restore_deck_snapshot puts the deck back as it was \
     before this call, undoing every edit since.";

/// Take the assistant snapshot of `deck` if one is due (see the module doc): `Some` with its
/// summary when one was taken, `None` when the deck already has one from the last 30 minutes or when the deck can't be
/// captured (the edit goes ahead without the net). The caller has `load_deck`ed `deck`.
pub async fn before_deck_edit(
    ctx: &ToolContext<'_>,
    deck: &deck::Model,
) -> Result<Option<SnapshotSummary>, ToolFailure> {
    let taken = take_assistant_snapshot(ctx.state, deck).await?;
    Ok(taken.map(|row| DeckSnapshotSummary::from(&row).into()))
}
