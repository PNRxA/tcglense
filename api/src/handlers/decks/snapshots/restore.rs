//! Restore a deck to one of its snapshots.
//!
//! One transaction, [`touch_deck`] first (the deck-card writes' lock order), then:
//!
//! 1. an **automatic snapshot of the current state** (`take_snapshot_in`, origin `auto`), so a
//!    restore is itself undoable — restoring that snapshot puts the deck back;
//! 2. the deck's cards and sections deleted;
//! 3. the snapshot's sections and cards written back through the clone seam's own
//!    `copy::insert_sections_with_cards` — never a second copy of that insert.
//!
//! Only contents come back: the deck row keeps its id (life-counter records, sharing and the
//! folder all follow it) and its header — name, format, description, visibility, folder — is
//! left exactly as it is now. A card whose catalog row has gone since the snapshot was taken is
//! **skipped and reported** by name, rather than failing the restore whole.

use chrono::Utc;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, TransactionTrait};

use crate::entities::deck;
use crate::entities::deck_card;
use crate::entities::deck_section;
use crate::entities::prelude::{Deck, DeckCard, DeckSection};
use crate::error::AppError;
use crate::state::AppState;

use super::super::copy::insert_sections_with_cards;
use super::super::{NewDeckCard, NewDeckSection, deck_header, touch_deck};
use super::capture::take_snapshot_in;
use super::payload::SnapshotPayload;
use super::view::resolve_cards_on;
use super::{
    DeckSnapshotMissingCard, DeckSnapshotOrigin, DeckSnapshotRestore, DeckSnapshotSummary,
    MAX_SNAPSHOT_LABEL, load_snapshot_on,
};

/// The automatic snapshot's label: what it is the undo of.
///
/// An automatic snapshot's own label is one of these (or, for an assistant snapshot, the app's
/// fixed wording), so quoting it would nest a level per undo (`Before restoring “Before
/// restoring “…””`) — any snapshot the app took is named by its date instead; only a manual
/// one's label (the owner's words) is quoted.
fn undo_label(restored: &crate::entities::deck_snapshot::Model) -> String {
    let at = restored.created_at.format("%Y-%m-%d %H:%M UTC");
    let is_auto = DeckSnapshotOrigin::from_column(&restored.origin) != DeckSnapshotOrigin::Manual;
    let what = match &restored.label {
        Some(label) if !is_auto => format!("\u{201c}{label}\u{201d}"),
        _ if is_auto => format!("the automatic snapshot of {at}"),
        _ => format!("the snapshot of {at}"),
    };
    format!("Before restoring {what}")
        .chars()
        .take(MAX_SNAPSHOT_LABEL)
        .collect()
}

/// The sections a restore writes, the cards it has to skip, and the copies it writes.
struct RestorePlan {
    sections: Vec<NewDeckSection>,
    skipped: Vec<DeckSnapshotMissingCard>,
    restored_cards: i64,
}

/// Split a decoded payload into what to write and what no longer resolves (`exists`).
fn plan_restore(payload: SnapshotPayload, exists: impl Fn(i32) -> bool) -> RestorePlan {
    let mut sections: Vec<NewDeckSection> = payload
        .sections
        .iter()
        .map(|section| NewDeckSection {
            // As stored, never trimmed: names differing only by whitespace are distinct
            // sections live, and trimming them would collide on the unique index.
            name: section.name.clone(),
            is_maybeboard: section.is_maybeboard,
            cards: Vec::new(),
        })
        .collect();
    let mut skipped = Vec::new();
    let mut restored_cards = 0i64;
    for card in payload.cards {
        if !exists(card.card_id) {
            skipped.push(DeckSnapshotMissingCard {
                name: card.name,
                section: sections[card.section].name.clone(),
                quantity: card.quantity,
                foil_quantity: card.foil_quantity,
            });
            continue;
        }
        restored_cards += i64::from(card.quantity) + i64::from(card.foil_quantity);
        sections[card.section].cards.push(NewDeckCard {
            card_id: card.card_id,
            quantity: card.quantity,
            foil_quantity: card.foil_quantity,
        });
    }
    RestorePlan {
        sections,
        skipped,
        restored_cards,
    }
}

/// Restore `deck` to its snapshot `snapshot_id` (see the module doc). `404` ("snapshot not
/// found") when the snapshot isn't this deck's.
///
/// The core behind `POST …/snapshots/{id}/restore`, for the MCP tools too: the caller has proved
/// the deck is the user's (`load_deck`).
pub(crate) async fn restore_deck_snapshot(
    state: &AppState,
    deck: &deck::Model,
    snapshot_id: i32,
) -> Result<DeckSnapshotRestore, AppError> {
    restore_deck_snapshot_on(&state.db, deck, snapshot_id).await
}

/// [`restore_deck_snapshot`] on any connection, every read and write through `db`. On a
/// transaction (an MCP preview, `mcp::tools::preview`) its own transaction is a savepoint:
/// the undo snapshot, its pruning, the delete and the insert all run, and the caller's
/// rollback takes every one of them back — no automatic snapshot is left and none is pruned.
/// The returned `undo_snapshot` then names a row that no longer exists.
pub(crate) async fn restore_deck_snapshot_on<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    deck: &deck::Model,
    snapshot_id: i32,
) -> Result<DeckSnapshotRestore, AppError> {
    let snapshot = load_snapshot_on(db, deck.id, snapshot_id).await?;
    // Decoded (validated) and resolved before the transaction opens: a payload that can't be
    // read refuses the restore with nothing written.
    let payload = SnapshotPayload::decode(&snapshot.payload)?;
    let found = resolve_cards_on(db, &deck.game, payload.cards.iter().map(|c| c.card_id)).await?;
    let plan = plan_restore(payload, |id| found.contains_key(&id));

    let now = Utc::now();
    let txn = db.begin().await?;
    // First statement, as on every deck-card write: it takes the deck row, so nothing else
    // writes this deck's cards between the undo capture and the replace.
    touch_deck(&txn, deck.id, now).await?;
    let undo = take_snapshot_in(
        &txn,
        deck.id,
        Some(undo_label(&snapshot)),
        DeckSnapshotOrigin::Auto,
        Some(snapshot.id),
    )
    .await?;
    // Cards before sections: the explicit order doesn't lean on the section FK's cascade.
    DeckCard::delete_many()
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .exec(&txn)
        .await?;
    DeckSection::delete_many()
        .filter(deck_section::Column::DeckId.eq(deck.id))
        .exec(&txn)
        .await?;
    insert_sections_with_cards(&txn, deck.id, plan.sections, now).await?;
    txn.commit().await?;

    // Re-read for the bumped `updated_at`; the header is built through the one seam.
    let updated = Deck::find_by_id(deck.id)
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("deck not found".to_string()))?;
    Ok(DeckSnapshotRestore {
        deck: deck_header(db, &updated).await?,
        restored: DeckSnapshotSummary::from(&snapshot),
        undo_snapshot: DeckSnapshotSummary::from(&undo),
        restored_cards: plan.restored_cards,
        skipped: plan.skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::super::payload::{PAYLOAD_VERSION, SnapshotCard, SnapshotSection};
    use super::*;

    #[test]
    fn a_vanished_card_is_skipped_and_reported_by_name() {
        let payload = SnapshotPayload {
            v: PAYLOAD_VERSION,
            sections: vec![
                SnapshotSection {
                    name: "Main".into(),
                    position: 0,
                    is_maybeboard: false,
                },
                SnapshotSection {
                    name: "Empty".into(),
                    position: 1,
                    is_maybeboard: true,
                },
            ],
            cards: vec![
                SnapshotCard {
                    section: 0,
                    card_id: 1,
                    name: "Kept".into(),
                    quantity: 2,
                    foil_quantity: 1,
                },
                SnapshotCard {
                    section: 0,
                    card_id: 2,
                    name: "Gone".into(),
                    quantity: 1,
                    foil_quantity: 0,
                },
            ],
        };
        let plan = plan_restore(payload, |id| id == 1);
        assert_eq!(plan.restored_cards, 3);
        // Both sections come back — the empty one too — in order.
        assert_eq!(plan.sections.len(), 2);
        assert_eq!(plan.sections[0].cards.len(), 1);
        assert!(plan.sections[1].is_maybeboard);
        assert_eq!(
            plan.skipped,
            vec![DeckSnapshotMissingCard {
                name: "Gone".into(),
                section: "Main".into(),
                quantity: 1,
                foil_quantity: 0,
            }]
        );
    }

    #[test]
    fn the_undo_label_never_nests() {
        let snapshot = |label: Option<&str>, origin: DeckSnapshotOrigin| {
            crate::entities::deck_snapshot::Model {
                id: 1,
                deck_id: 1,
                label: label.map(str::to_owned),
                origin: origin.as_str().to_owned(),
                card_count: 0,
                payload: String::new(),
                created_at: chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap_or_default(),
            }
        };
        assert_eq!(
            undo_label(&snapshot(Some("v1"), DeckSnapshotOrigin::Manual)),
            "Before restoring \u{201c}v1\u{201d}"
        );
        assert_eq!(
            undo_label(&snapshot(None, DeckSnapshotOrigin::Manual)),
            "Before restoring the snapshot of 2023-11-14 22:13 UTC"
        );
        // Undoing a restore restores an automatic snapshot, whose label is itself one of
        // these: it is named by its date, never quoted.
        assert_eq!(
            undo_label(&snapshot(
                Some("Before restoring \u{201c}v1\u{201d}"),
                DeckSnapshotOrigin::Auto
            )),
            "Before restoring the automatic snapshot of 2023-11-14 22:13 UTC"
        );
        // So is the snapshot taken before an assistant's edit: its fixed label is the app's
        // wording, not the owner's.
        assert_eq!(
            undo_label(&snapshot(
                Some(super::super::ASSISTANT_SNAPSHOT_LABEL),
                DeckSnapshotOrigin::Assistant
            )),
            "Before restoring the automatic snapshot of 2023-11-14 22:13 UTC"
        );
    }
}
