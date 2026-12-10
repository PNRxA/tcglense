//! A snapshot read **as a deck**: the payload's sections and cards resolved against the live
//! catalog and shaped through the deck page's own `shape_deck_detail`, so the client renders
//! it with the deck components and the diff compares it with the existing `diff_decks` fold —
//! never a second diff, never a second summary.

use std::collections::{HashMap, HashSet};

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::entities::prelude::Card;
use crate::entities::{card, deck, deck_card, deck_snapshot, user};
use crate::error::AppError;
use crate::state::AppState;

use super::super::read::shape_deck_detail;
use super::super::{DeckDetail, DeckSectionResponse, deck_detail, diff::diff_decks};
use super::payload::SnapshotPayload;
use super::{DeckSnapshotDiff, DeckSnapshotMissingCard, DeckSnapshotSummary, load_snapshot};

/// Card ids are looked up in bounded batches (the bind-count rationale of the copy seam).
const CARD_LOOKUP_CHUNK: usize = 500;

/// The catalog rows behind `ids` that still exist for `game`, by id.
pub(super) async fn resolve_cards(
    state: &AppState,
    game: &str,
    ids: impl IntoIterator<Item = i32>,
) -> Result<HashMap<i32, card::Model>, AppError> {
    resolve_cards_on(&state.db, game, ids).await
}

/// [`resolve_cards`] on any connection (a transaction's included).
pub(super) async fn resolve_cards_on<C: sea_orm::ConnectionTrait>(
    db: &C,
    game: &str,
    ids: impl IntoIterator<Item = i32>,
) -> Result<HashMap<i32, card::Model>, AppError> {
    let ids: Vec<i32> = ids
        .into_iter()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut found = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(CARD_LOOKUP_CHUNK) {
        let rows = Card::find()
            .filter(card::Column::Id.is_in(chunk.iter().copied()))
            .filter(card::Column::Game.eq(game))
            .all(db)
            .await?;
        found.extend(rows.into_iter().map(|row| (row.id, row)));
    }
    Ok(found)
}

/// The synthetic section id of the payload's `index`-th section: negative, so it can never be
/// mistaken for (or sent back as) a live section id.
fn synthetic_section_id(index: usize) -> i32 {
    -(index as i32) - 1
}

/// Build the [`DeckDetail`] a snapshot reads as, plus the cards it holds that no longer
/// resolve. The header is `deck`'s current one (a snapshot holds contents only) and
/// `updated_at` is the snapshot's `created_at`; see `DeckSnapshotDetail`.
///
/// The core the snapshot read and diff share — and the MCP tools' "build the snapshot as a
/// `DeckDetail`": the caller has proved `deck` is the user's and `snapshot` is `deck`'s
/// (`load_deck` + `load_snapshot`).
pub(crate) async fn snapshot_deck_detail(
    state: &AppState,
    deck: &deck::Model,
    snapshot: &deck_snapshot::Model,
    handle: Option<String>,
) -> Result<(DeckDetail, Vec<DeckSnapshotMissingCard>), AppError> {
    let payload = SnapshotPayload::decode(&snapshot.payload)?;
    let cards = resolve_cards(state, &deck.game, payload.cards.iter().map(|c| c.card_id)).await?;

    let sections: Vec<DeckSectionResponse> = payload
        .sections
        .iter()
        .enumerate()
        .map(|(index, section)| DeckSectionResponse {
            id: synthetic_section_id(index),
            name: section.name.clone(),
            position: index as i32,
            is_maybeboard: section.is_maybeboard,
        })
        .collect();

    let mut rows: Vec<(deck_card::Model, Option<card::Model>)> = Vec::new();
    let mut missing = Vec::new();
    for (index, entry) in payload.cards.iter().enumerate() {
        let Some(found) = cards.get(&entry.card_id).cloned() else {
            missing.push(DeckSnapshotMissingCard {
                name: entry.name.clone(),
                section: payload.sections[entry.section].name.clone(),
                quantity: entry.quantity,
                foil_quantity: entry.foil_quantity,
            });
            continue;
        };
        rows.push((
            deck_card::Model {
                id: index as i32,
                deck_id: deck.id,
                section_id: synthetic_section_id(entry.section),
                card_id: entry.card_id,
                quantity: entry.quantity,
                foil_quantity: entry.foil_quantity,
                created_at: snapshot.created_at,
                updated_at: snapshot.created_at,
            },
            Some(found),
        ));
    }
    // The deck read's order: by card name, then row.
    rows.sort_by(|(a_row, a_card), (b_row, b_card)| {
        let a_name = a_card.as_ref().map(|c| c.name.as_str());
        let b_name = b_card.as_ref().map(|c| c.name.as_str());
        a_name.cmp(&b_name).then(a_row.id.cmp(&b_row.id))
    });

    let mut detail = shape_deck_detail(deck, handle, sections, rows);
    detail.updated_at = snapshot.created_at;
    Ok((detail, missing))
}

/// What changed between snapshot `snapshot_id` of `deck` and the deck now: the existing
/// [`diff_decks`] fold with the **snapshot as base** and the live deck (`deck_detail`) as
/// other. `404` when the snapshot isn't this deck's. The core behind `GET …/snapshots/{id}/diff`.
pub(crate) async fn snapshot_diff_for(
    state: &AppState,
    user: &user::Model,
    deck: &deck::Model,
    snapshot_id: i32,
) -> Result<DeckSnapshotDiff, AppError> {
    let snapshot = load_snapshot(state, deck.id, snapshot_id).await?;
    let handle = crate::auth::username::handle_of(user);
    let (base, missing) = snapshot_deck_detail(state, deck, &snapshot, handle.clone()).await?;
    let current = deck_detail(state, deck, handle).await?;
    Ok(DeckSnapshotDiff {
        snapshot: DeckSnapshotSummary::from(&snapshot),
        diff: diff_decks(&base, &current),
        missing,
    })
}
