//! Deck **snapshots and restore** (issue #764): freeze a deck's sections and cards, list and
//! read the frozen copies, see what changed since one, and roll the deck back to it.
//!
//! Split by concern:
//!
//! * [`payload`] — the versioned document stored in `deck_snapshots.payload`, and its
//!   validation on the way back out;
//! * [`capture`] — taking a snapshot (the per-deck caps, the automatic prunes, the assistant
//!   snapshot's 30-minute window) and the list/delete bookkeeping;
//! * [`view`] — a snapshot read *as a deck* (a [`DeckDetail`](super::DeckDetail) built from the
//!   payload against the live catalog), which the read and the diff share;
//! * [`restore`] — the rollback: one transaction, `touch_deck` first, an automatic snapshot of
//!   the current state, then the deck's sections and cards replaced through the clone seam's
//!   own insert (`copy::insert_sections_with_cards`);
//! * [`routes`] — the six HTTP handlers, each a thin wrapper over a core above.
//!
//! The load-bearing rules (`docs/invariants.md` §Decks): every route `load_deck`s first and
//! then scopes the snapshot by that deck ([`load_snapshot`]) — a foreign deck, an unknown
//! snapshot, or another deck's snapshot are all the same 404; snapshots are private (never
//! under `/api/u/{handle}`, never carried by a copy); a restore brings back cards and sections
//! only, never the deck header; a card that no longer resolves is skipped and reported by name.

use sea_orm::prelude::DateTimeUtc;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};

use crate::entities::deck_snapshot;
use crate::entities::prelude::DeckSnapshot;
use crate::error::AppError;
use crate::state::AppState;

use super::{DeckDetail, DeckDiff, DeckResponse};

mod capture;
mod payload;
mod restore;
mod routes;
mod view;

pub(crate) use capture::{
    delete_deck_snapshot, list_deck_snapshots, take_assistant_snapshot, take_deck_snapshot,
};
pub(crate) use restore::{restore_deck_snapshot, restore_deck_snapshot_on};
pub(crate) use view::{snapshot_deck_detail, snapshot_diff_for};

pub use routes::{
    __path_create_deck_snapshot, __path_delete_snapshot, __path_diff_snapshot, __path_get_snapshot,
    __path_list_snapshots, __path_restore_snapshot,
};
pub use routes::{
    create_deck_snapshot, delete_snapshot, diff_snapshot, get_snapshot, list_snapshots,
    restore_snapshot,
};

// ---------- Limits ----------

/// The most snapshots the owner can take of one deck. The 26th is refused (`422`) until one
/// is deleted — a manual snapshot is something the owner chose to keep, so it is never
/// silently pruned.
pub(crate) const MAX_MANUAL_SNAPSHOTS: u64 = 25;
/// The most automatic snapshots one deck keeps. Taking another prunes the oldest first, so an
/// automatic snapshot is never refused — and never competes with the manual budget.
pub(crate) const MAX_AUTO_SNAPSHOTS: u64 = 5;
/// The most assistant snapshots one deck keeps — a budget of their own, pruned oldest-first
/// and never refused, so a burst of an assistant's edits never prunes a restore's undo
/// (`auto`) snapshot, and a restore never prunes one of these.
pub(crate) const MAX_ASSISTANT_SNAPSHOTS: u64 = 5;
/// The debounce of the assistant snapshot: an MCP deck edit takes one only when the deck's
/// newest assistant snapshot is at least this old (or there is none) — a fixed window from
/// that snapshot, so at most one per 30 minutes per deck (not "quiet since the last edit": a
/// long session gets one per window, and its earliest undoes the whole session). Decided
/// from `deck_snapshots.created_at` alone, so every app instance agrees without shared
/// in-process state.
pub(crate) const ASSISTANT_SNAPSHOT_QUIET: chrono::TimeDelta = chrono::TimeDelta::minutes(30);
/// The fixed label of an assistant snapshot.
pub(crate) const ASSISTANT_SNAPSHOT_LABEL: &str = "Before an assistant's edit";
/// A snapshot label's length cap — the section/folder name grain.
pub(crate) const MAX_SNAPSHOT_LABEL: usize = super::MAX_SECTION_NAME;

// ---------- Wire types ----------

/// Who took a snapshot: the owner (`manual`), the app before a restore (`auto`, the restore's
/// undo), or the app before an assistant's (MCP) deck edit (`assistant`, at most one per 30
/// minutes per deck). Each has its own per-deck budget; the last two are both "automatic" to the
/// owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum DeckSnapshotOrigin {
    Manual,
    Auto,
    Assistant,
}

impl DeckSnapshotOrigin {
    /// The stored column value.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Auto => "auto",
            Self::Assistant => "assistant",
        }
    }

    /// Read the stored column value; anything unknown reads as `manual` (the kind that is
    /// never pruned), so a bad row can only ever be kept, never silently dropped.
    pub(crate) fn from_column(value: &str) -> Self {
        match value {
            "auto" => Self::Auto,
            "assistant" => Self::Assistant,
            _ => Self::Manual,
        }
    }
}

/// One snapshot in a deck's list — everything but its contents.
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckSnapshotSummary {
    pub id: i32,
    /// The owner's label, or null.
    pub label: Option<String>,
    pub origin: DeckSnapshotOrigin,
    /// Copies in the deck proper (maybeboards excluded) when the snapshot was taken — the
    /// deck list's `card_count` grain.
    pub card_count: i64,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
}

impl From<&deck_snapshot::Model> for DeckSnapshotSummary {
    fn from(row: &deck_snapshot::Model) -> Self {
        Self {
            id: row.id,
            label: row.label.clone(),
            origin: DeckSnapshotOrigin::from_column(&row.origin),
            card_count: row.card_count,
            created_at: row.created_at,
        }
    }
}

/// A card a snapshot holds whose catalog row no longer resolves — named from the snapshot
/// itself, since there is no card left to show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckSnapshotMissingCard {
    /// The card's name as it was when the snapshot was taken.
    pub name: String,
    /// The section it sat in.
    pub section: String,
    pub quantity: i32,
    pub foil_quantity: i32,
}

/// A snapshot read as a deck.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckSnapshotDetail {
    pub snapshot: DeckSnapshotSummary,
    /// The snapshot's sections and cards in the deck page's own shape. The header (`id`,
    /// `name`, `format`, `description`, `folder_id`, `is_public`, `handle`, `created_at`) is the
    /// deck's **current** one — a snapshot holds contents only; `updated_at` is the snapshot's
    /// `created_at`. Section ids are synthetic (negative, never a live section's id): they
    /// only tie `cards[].section_id` to `sections[]`.
    pub deck: DeckDetail,
    /// Cards the snapshot holds that no longer resolve in the catalog (absent from `deck`).
    pub missing: Vec<DeckSnapshotMissingCard>,
}

/// What changed between a snapshot and the deck now.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckSnapshotDiff {
    pub snapshot: DeckSnapshotSummary,
    /// The deck diff with the **snapshot as `base`** and the **current deck as `other`**:
    /// `added` = in the deck now but not in the snapshot, `removed` = in the snapshot but no
    /// longer in the deck. `base.id` is the deck's id (both sides are the same deck).
    pub diff: DeckDiff,
    /// Cards the snapshot holds that no longer resolve — they cannot be compared, so they
    /// are listed here rather than in `diff`.
    pub missing: Vec<DeckSnapshotMissingCard>,
}

/// The outcome of a restore.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckSnapshotRestore {
    /// The restored deck's list header (same id; name, format, folder and sharing unchanged).
    pub deck: DeckResponse,
    /// The snapshot that was restored.
    pub restored: DeckSnapshotSummary,
    /// The automatic snapshot of the deck as it was just before the restore — restore it to
    /// undo this one.
    pub undo_snapshot: DeckSnapshotSummary,
    /// Copies (regular + foil, every section, maybeboards included) written back.
    pub restored_cards: i64,
    /// Cards the snapshot held that no longer resolve, skipped rather than failing the restore.
    pub skipped: Vec<DeckSnapshotMissingCard>,
}

/// Body of `POST /api/decks/{game}/{deck_id}/snapshots`: an optional label (trimmed; blank =
/// none; at most 100 characters).
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CreateDeckSnapshotRequest {
    #[serde(default)]
    pub label: Option<String>,
}

// ---------- Shared helpers ----------

/// Load a snapshot by id, proving it belongs to `deck_id` (which the caller has already
/// proved is theirs through `load_deck`). An unknown snapshot and another deck's snapshot —
/// even another deck of the same user — are the same **404**.
pub(crate) async fn load_snapshot(
    state: &AppState,
    deck_id: i32,
    snapshot_id: i32,
) -> Result<deck_snapshot::Model, AppError> {
    load_snapshot_on(&state.db, deck_id, snapshot_id).await
}

/// [`load_snapshot`] on any connection (a transaction's included).
pub(crate) async fn load_snapshot_on<C: sea_orm::ConnectionTrait>(
    db: &C,
    deck_id: i32,
    snapshot_id: i32,
) -> Result<deck_snapshot::Model, AppError> {
    DeckSnapshot::find_by_id(snapshot_id)
        .filter(deck_snapshot::Column::DeckId.eq(deck_id))
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("snapshot not found".to_string()))
}
