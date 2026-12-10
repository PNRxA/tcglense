//! `list_deck_snapshots` / `snapshot_deck` / `restore_deck_snapshot` / `delete_deck_snapshot`:
//! a deck's saved versions (issue #764), through the REST snapshot routes' own cores in
//! `handlers::decks::snapshots` ([`list_deck_snapshots`], [`take_deck_snapshot`] — the label
//! rule and the per-deck manual cap; [`restore_deck_snapshot_on`] — one transaction, the automatic
//! undo snapshot first; [`delete_deck_snapshot`]). "What changed since a snapshot" is
//! `compare_decks` with a `snapshot_id`, not a tool of its own.
//!
//! Every tool [`load_deck`]s first — a deck that is not the caller's is the one `"deck not
//! found"` — and the cores scope the snapshot by that deck: an unknown snapshot and another
//! deck's snapshot are the one `"snapshot not found"`. The three writes are refused for a
//! read-only credential in `server.rs`'s dispatch before `run` is reached. Every snapshot
//! route is the General per-user class (`ratelimit/per_user.rs`), so nothing is charged
//! beyond `/api/mcp`'s own bucket.
//!
//! `restore_deck_snapshot` takes `preview: true` ([`super::preview`]): the real restore runs —
//! the automatic undo snapshot and its pruning included — in a transaction that is then rolled
//! back, so the answer shows what the deck would gain and lose (`restored_cards`, `skipped`,
//! the deck's header after it) and no automatic snapshot is left behind, none pruned.
//!
//! [`load_deck`]: crate::handlers::decks::load_deck

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::prelude::DateTimeUtc;
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::{Deserialize, Serialize};

use crate::entities::deck;
use crate::handlers::decks::load_deck;
use crate::handlers::decks::snapshots::{
    DeckSnapshotMissingCard, DeckSnapshotOrigin, DeckSnapshotSummary, MAX_ASSISTANT_SNAPSHOTS,
    MAX_AUTO_SNAPSHOTS, MAX_MANUAL_SNAPSHOTS, MAX_SNAPSHOT_LABEL, delete_deck_snapshot,
    list_deck_snapshots, load_snapshot, restore_deck_snapshot_on, take_deck_snapshot,
};

use super::decks::DeckSummary;
use super::{
    ToolContext, ToolFailure, check_len, input_schema, preview, read_only, resolve_deck_id,
    resolve_game, trimmed, write,
};

pub mod autosnapshot;

pub const LIST_NAME: &str = "list_deck_snapshots";
pub const TAKE_NAME: &str = "snapshot_deck";
pub const RESTORE_NAME: &str = "restore_deck_snapshot";
pub const DELETE_NAME: &str = "delete_deck_snapshot";

/// The sentence every snapshot write tool's description ends with: the user sees which deck
/// and which snapshot, and what the call does, and confirms it first. A snapshot taken as
/// the first step of a deck edit is part of that edit's plan, so the one confirmation the
/// plan gets covers it — it still needs one; there is no carve-out.
pub const SNAPSHOT_CONFIRMATION: &str = "Only call this after showing the user which deck \
     and which snapshot (its label and date, or the new one's label) and what the call will \
     do, and getting their explicit confirmation — a snapshot shown as the first step of a \
     deck edit is confirmed together with that edit.";

/// The sentence `restore_deck_snapshot`'s description ends with: preview first, then show the
/// user which deck and snapshot and what the deck gains and loses, and get their explicit
/// confirmation. `snapshot_deck` and `delete_deck_snapshot` keep [`SNAPSHOT_CONFIRMATION`].
pub const RESTORE_CONFIRMATION: &str = "Before the real call, call it with `preview: true` \
     (nothing is written) and show the user which deck and which snapshot (its label and \
     date) and what the deck will gain and lose — with compare_decks for the cards, and the \
     preview's `restored_cards` and `skipped` — then make the real call only after getting \
     their explicit confirmation.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListDeckSnapshotsInput {
    /// One of the user's decks (a `deck_id` from list_decks).
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SnapshotDeckInput {
    /// One of the user's decks (a `deck_id` from list_decks).
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// An optional label (up to 100 characters), e.g. "Before the ramp swap". Blank = none.
    #[schemars(length(max = 100))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub label: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// `restore_deck_snapshot`: one snapshot of one deck, and whether to preview.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct RestoreDeckSnapshotInput {
    /// One of the user's decks (a `deck_id` from list_decks).
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// One of that deck's snapshots (a `snapshot_id` from list_deck_snapshots).
    #[schemars(range(min = 1))]
    pub snapshot_id: i64,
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
pub struct DeckSnapshotInput {
    /// One of the user's decks (a `deck_id` from list_decks).
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// One of that deck's snapshots (a `snapshot_id` from list_deck_snapshots).
    #[schemars(range(min = 1))]
    pub snapshot_id: i64,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// The deck a snapshot tool worked on.
#[derive(Debug, Serialize)]
pub struct SnapshotDeck {
    pub deck_id: i32,
    pub name: String,
    /// An absolute link to the deck's page on the site.
    pub url: String,
}

impl SnapshotDeck {
    fn of(ctx: &ToolContext<'_>, deck: &deck::Model) -> Self {
        Self {
            deck_id: deck.id,
            name: deck.name.clone(),
            url: ctx.links.deck_page(&deck.game, deck.id),
        }
    }
}

/// One snapshot — everything but its contents.
#[derive(Debug, Serialize)]
pub struct SnapshotSummary {
    /// The id restore_deck_snapshot, delete_deck_snapshot and compare_decks take.
    pub snapshot_id: i32,
    /// The label, or `null`. An automatic snapshot's says what it was taken before.
    pub label: Option<String>,
    /// `manual` (taken with snapshot_deck), `auto` (taken by TCGLense before a restore) or
    /// `assistant` (taken by TCGLense before an assistant deck edit, at most one per half hour
    /// per deck).
    pub origin: DeckSnapshotOrigin,
    /// Copies in the deck proper (maybeboards excluded) when the snapshot was taken.
    pub card_count: i64,
    pub created_at: DateTimeUtc,
}

impl From<DeckSnapshotSummary> for SnapshotSummary {
    fn from(summary: DeckSnapshotSummary) -> Self {
        Self {
            snapshot_id: summary.id,
            label: summary.label,
            origin: summary.origin,
            card_count: summary.card_count,
            created_at: summary.created_at,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ListDeckSnapshotsOutput {
    pub deck: SnapshotDeck,
    /// Every snapshot of the deck, newest first.
    pub snapshots: Vec<SnapshotSummary>,
    /// The most manual snapshots a deck keeps: snapshot_deck is refused at this many until
    /// one is deleted.
    pub max_manual: u64,
    /// The most `auto` snapshots a deck keeps: each restore prunes the oldest beyond it.
    pub max_auto: u64,
    /// The most `assistant` snapshots a deck keeps: each new one prunes the oldest of them
    /// beyond it (never an `auto` or `manual` one).
    pub max_assistant: u64,
}

#[derive(Debug, Serialize)]
pub struct SnapshotDeckOutput {
    pub deck: SnapshotDeck,
    /// The new snapshot (origin `manual`).
    pub snapshot: SnapshotSummary,
}

#[derive(Debug, Serialize)]
pub struct RestoreDeckSnapshotOutput {
    /// The restored deck — same `deck_id`; name, format, description, folder and sharing
    /// unchanged.
    pub deck: DeckSummary,
    /// The snapshot that was restored.
    pub restored: SnapshotSummary,
    /// The automatic snapshot of the deck as it was just before this restore: restore it to
    /// undo this one. Absent on a preview — none is taken (a real restore takes it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo_snapshot: Option<SnapshotSummary>,
    /// Copies (regular + foil, every section, maybeboards included) written back.
    pub restored_cards: i64,
    /// Cards the snapshot held that are no longer in the catalog, skipped (by name, with
    /// their section and counts).
    pub skipped: Vec<DeckSnapshotMissingCard>,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

#[derive(Debug, Serialize)]
pub struct DeleteDeckSnapshotOutput {
    pub deck: SnapshotDeck,
    /// The snapshot that was deleted.
    pub deleted: SnapshotSummary,
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        format!(
            "List the snapshots (saved versions) of one of the user's decks (`deck_id` from \
             list_decks), newest first: each one's `snapshot_id`, label, origin (`manual`, \
             taken with snapshot_deck; `auto`, taken by TCGLense before a restore; or \
             `assistant`, taken by TCGLense before an assistant deck edit, at most one per half \
             hour), how many cards the deck proper held then, and when. A deck keeps at \
             most {MAX_MANUAL_SNAPSHOTS} manual, {MAX_AUTO_SNAPSHOTS} auto and \
             {MAX_ASSISTANT_SNAPSHOTS} assistant snapshots (`max_manual`, `max_auto`, \
             `max_assistant`; the automatic kinds prune their own oldest). To see what changed since one, call compare_decks with \
             the deck as both decks and the snapshot as `snapshot_id`. A deck that is not the \
             user's is \"deck not found\"."
        ),
        input_schema::<ListDeckSnapshotsInput>(),
    )
    .with_title("List deck snapshots")
    .with_annotations(read_only("List deck snapshots"))
}

pub fn take_tool() -> Tool {
    Tool::new(
        TAKE_NAME,
        format!(
            "Take a snapshot of one of the user's decks: save its sections and cards as they \
             are now, with an optional `label`, so restore_deck_snapshot can put them back \
             later. Take one before a multi-step deck edit, with a label (the automatic \
             snapshot a deck edit takes has a fixed label, and at most one per half hour). \
             The deck itself is not changed. A \
             deck keeps at most {MAX_MANUAL_SNAPSHOTS} snapshots taken this way; past that the \
             call is refused until one is deleted with delete_deck_snapshot. Returns the new \
             snapshot's `snapshot_id`. {SNAPSHOT_CONFIRMATION}"
        ),
        input_schema::<SnapshotDeckInput>(),
    )
    .with_title("Snapshot deck")
    .with_annotations(write("Snapshot deck", false))
}

pub fn restore_tool() -> Tool {
    Tool::new(
        RESTORE_NAME,
        format!(
            "Restore one of the user's decks to one of its snapshots (`snapshot_id` from \
             list_deck_snapshots) — how to undo deck edits. The deck's sections and cards are \
             replaced by the snapshot's: every card and section added since is removed. The \
             deck's name, format, description, folder and sharing are never changed. First \
             TCGLense takes an automatic snapshot of the deck as it is now, returned as \
             `undo_snapshot`: restoring that `snapshot_id` undoes this restore (its origin is \
             `auto`; a deck keeps only its {MAX_AUTO_SNAPSHOTS} newest `auto` snapshots). Cards no longer in the \
             catalog are skipped and listed in `skipped`. Before calling, show what will \
             change: compare_decks with the deck as both decks and this snapshot as \
             `other_snapshot_id` lists what the restore adds and removes, and `preview: true` \
             returns this call's answer (the deck after it, `restored_cards`, `skipped`; no \
             `undo_snapshot`) with nothing written. Another deck's snapshot is \"snapshot not \
             found\". {RESTORE_CONFIRMATION}"
        ),
        input_schema::<RestoreDeckSnapshotInput>(),
    )
    .with_title("Restore deck snapshot")
    .with_annotations(write("Restore deck snapshot", true))
}

pub fn delete_tool() -> Tool {
    Tool::new(
        DELETE_NAME,
        format!(
            "Delete one snapshot of one of the user's decks (`snapshot_id` from \
             list_deck_snapshots). The deck is not changed, but the snapshot cannot be \
             restored afterwards — this cannot be undone. Another deck's snapshot is \
             \"snapshot not found\". {SNAPSHOT_CONFIRMATION}"
        ),
        input_schema::<DeckSnapshotInput>(),
    )
    .with_title("Delete deck snapshot")
    .with_annotations(write("Delete deck snapshot", true))
}

/// A `snapshot_id` argument as the internal id (`1..=i32::MAX`); `field` names it in the
/// refusal (`compare_decks` has two).
pub fn resolve_snapshot_id(field: &str, snapshot_id: i64) -> Result<i32, ToolFailure> {
    i32::try_from(snapshot_id)
        .ok()
        .filter(|id| *id >= 1)
        .ok_or_else(|| ToolFailure::new(format!("{field} must be a positive integer")))
}

/// The game and the caller's deck — the one "deck not found" for anything else.
async fn own_deck(
    ctx: &ToolContext<'_>,
    game: Option<&str>,
    deck_id: i64,
) -> Result<deck::Model, ToolFailure> {
    let game = resolve_game(game)?;
    let deck_id = resolve_deck_id(deck_id)?;
    Ok(load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?)
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListDeckSnapshotsInput,
) -> Result<ListDeckSnapshotsOutput, ToolFailure> {
    let deck = own_deck(ctx, input.game.as_deref(), input.deck_id).await?;
    let snapshots = list_deck_snapshots(ctx.state, &deck).await?;
    Ok(ListDeckSnapshotsOutput {
        deck: SnapshotDeck::of(ctx, &deck),
        snapshots: snapshots.into_iter().map(SnapshotSummary::from).collect(),
        max_manual: MAX_MANUAL_SNAPSHOTS,
        max_auto: MAX_AUTO_SNAPSHOTS,
        max_assistant: MAX_ASSISTANT_SNAPSHOTS,
    })
}

pub async fn take(
    ctx: &ToolContext<'_>,
    input: SnapshotDeckInput,
) -> Result<SnapshotDeckOutput, ToolFailure> {
    // The label is checked before any DB work (the core restates it).
    let label = trimmed(input.label.as_deref());
    if let Some(label) = label {
        check_len("label", label, MAX_SNAPSHOT_LABEL)?;
    }
    let label = label.map(str::to_string);
    let deck = own_deck(ctx, input.game.as_deref(), input.deck_id).await?;
    let snapshot = take_deck_snapshot(ctx.state, &deck, label).await?;
    Ok(SnapshotDeckOutput {
        deck: SnapshotDeck::of(ctx, &deck),
        snapshot: snapshot.into(),
    })
}

pub async fn restore(
    ctx: &ToolContext<'_>,
    input: RestoreDeckSnapshotInput,
) -> Result<RestoreDeckSnapshotOutput, ToolFailure> {
    let snapshot_id = resolve_snapshot_id("snapshot_id", input.snapshot_id)?;
    let deck = own_deck(ctx, input.game.as_deref(), input.deck_id).await?;

    // The deck is loaded and every argument validated: nothing has been written yet. A step
    // that must precede the write (and be part of it) goes here.
    if preview::requested(input.preview) {
        let txn = preview::begin(ctx.state).await?;
        let mut output = restore_on(ctx, &txn, &deck, snapshot_id).await?;
        preview::discard(txn).await?;
        // The undo snapshot was rolled back with the rest: its id is not a real one.
        output.undo_snapshot = None;
        output.preview = true;
        Ok(output)
    } else {
        restore_on(ctx, &ctx.state.db, &deck, snapshot_id).await
    }
}

/// The restore and the answer, on `db` (the pool, or a preview's transaction).
async fn restore_on<C: ConnectionTrait + TransactionTrait>(
    ctx: &ToolContext<'_>,
    db: &C,
    deck: &deck::Model,
    snapshot_id: i32,
) -> Result<RestoreDeckSnapshotOutput, ToolFailure> {
    let outcome = restore_deck_snapshot_on(db, deck, snapshot_id).await?;
    Ok(RestoreDeckSnapshotOutput {
        deck: DeckSummary::new(ctx.links, outcome.deck),
        restored: outcome.restored.into(),
        undo_snapshot: Some(outcome.undo_snapshot.into()),
        restored_cards: outcome.restored_cards,
        skipped: outcome.skipped,
        preview: false,
    })
}

pub async fn delete(
    ctx: &ToolContext<'_>,
    input: DeckSnapshotInput,
) -> Result<DeleteDeckSnapshotOutput, ToolFailure> {
    let snapshot_id = resolve_snapshot_id("snapshot_id", input.snapshot_id)?;
    let deck = own_deck(ctx, input.game.as_deref(), input.deck_id).await?;
    // Read first, for the answer; the core proves it is this deck's again before deleting.
    let snapshot = load_snapshot(ctx.state, deck.id, snapshot_id).await?;
    delete_deck_snapshot(ctx.state, &deck, snapshot.id).await?;
    Ok(DeleteDeckSnapshotOutput {
        deck: SnapshotDeck::of(ctx, &deck),
        deleted: DeckSnapshotSummary::from(&snapshot).into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_id_must_fit_the_internal_id() {
        assert_eq!(resolve_snapshot_id("snapshot_id", 1).ok(), Some(1));
        assert_eq!(
            resolve_snapshot_id("snapshot_id", i64::from(i32::MAX)).ok(),
            Some(i32::MAX)
        );
        for bad in [0, -1, i64::from(i32::MAX) + 1] {
            let failure = resolve_snapshot_id("other_snapshot_id", bad).expect_err("refused");
            assert_eq!(failure.0, "other_snapshot_id must be a positive integer");
        }
    }

    #[test]
    fn the_confirmation_covers_a_pre_edit_snapshot_without_a_carve_out() {
        assert!(RESTORE_CONFIRMATION.contains("explicit confirmation"));
        assert!(RESTORE_CONFIRMATION.contains("`preview: true`"));
        assert!(SNAPSHOT_CONFIRMATION.contains("explicit confirmation"));
        assert!(SNAPSHOT_CONFIRMATION.contains("confirmed together with that edit"));
    }
}
