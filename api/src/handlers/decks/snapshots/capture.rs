//! Taking a snapshot, and the list/delete bookkeeping around it.
//!
//! [`take_snapshot_in`] is the one writer of `deck_snapshots`: it runs on the caller's
//! transaction (a manual snapshot opens its own; a restore runs it inside its rollback), locks
//! the deck row first so the capture can't interleave with a card write (every deck-card write
//! takes the same row through `touch_deck` as its first statement), applies the per-kind budget
//! — a manual snapshot past [`MAX_MANUAL_SNAPSHOTS`] is refused, an automatic one (`auto`,
//! `assistant`) prunes the oldest of **its own kind** down to that kind's cap — then reads the
//! deck and writes the row.
//!
//! [`take_assistant_snapshot`] is the MCP deck edit's safety net: lock the deck, then — under
//! that lock, so two concurrent edits take one snapshot, not two — skip when the deck's newest
//! assistant snapshot is younger than [`ASSISTANT_SNAPSHOT_QUIET`], else take one.
use chrono::{DateTime, Utc};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait,
};

use crate::entities::prelude::{Card, Deck, DeckCard, DeckSection, DeckSnapshot};
use crate::entities::{card, deck, deck_card, deck_section, deck_snapshot};
use crate::error::AppError;
use crate::state::AppState;

use super::super::validate_optional;
use super::payload::{PAYLOAD_VERSION, SnapshotCard, SnapshotPayload, SnapshotSection};
use super::{
    ASSISTANT_SNAPSHOT_LABEL, ASSISTANT_SNAPSHOT_QUIET, DeckSnapshotOrigin, DeckSnapshotSummary,
    MAX_ASSISTANT_SNAPSHOTS, MAX_AUTO_SNAPSHOTS, MAX_MANUAL_SNAPSHOTS, MAX_SNAPSHOT_LABEL,
    load_snapshot,
};

impl DeckSnapshotOrigin {
    /// How many snapshots of this kind one deck keeps. Past it a `Manual` snapshot is refused;
    /// the automatic kinds prune their own oldest instead.
    pub(crate) fn budget(self) -> u64 {
        match self {
            Self::Manual => MAX_MANUAL_SNAPSHOTS,
            Self::Auto => MAX_AUTO_SNAPSHOTS,
            Self::Assistant => MAX_ASSISTANT_SNAPSHOTS,
        }
    }
}

/// Read deck `deck_id`'s sections (display order) and cards into a payload, with the deck
/// proper's copy count.
///
/// The cards **inner-join `cards`**: a row whose catalog card is already gone is not part of
/// the deck the owner sees (`deck_detail` skips it, `card_count` doesn't count it), so it is
/// not part of the snapshot either — and the join is what gives every row its name.
pub(super) async fn capture_payload<C: ConnectionTrait>(
    db: &C,
    deck_id: i32,
) -> Result<(SnapshotPayload, i64), AppError> {
    let sections = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck_id))
        .order_by_asc(deck_section::Column::Position)
        .order_by_asc(deck_section::Column::Id)
        .all(db)
        .await?;
    // `(section_id, card_id, quantity, foil_quantity, name)`.
    type Row = (i32, i32, i32, i32, String);
    let rows: Vec<Row> = DeckCard::find()
        .select_only()
        .column(deck_card::Column::SectionId)
        .column(deck_card::Column::CardId)
        .column(deck_card::Column::Quantity)
        .column(deck_card::Column::FoilQuantity)
        .column(card::Column::Name)
        .inner_join(Card)
        .filter(deck_card::Column::DeckId.eq(deck_id))
        .order_by_asc(card::Column::Name)
        .order_by_asc(deck_card::Column::Id)
        .into_tuple()
        .all(db)
        .await?;

    let index: std::collections::HashMap<i32, usize> = sections
        .iter()
        .enumerate()
        .map(|(at, section)| (section.id, at))
        .collect();
    let mut card_count = 0i64;
    let mut cards = Vec::with_capacity(rows.len());
    for (section_id, card_id, quantity, foil_quantity, name) in rows {
        // A row whose section didn't come back is dropped — the copy seam's tolerance.
        let Some(&section) = index.get(&section_id) else {
            continue;
        };
        if !sections[section].is_maybeboard {
            card_count += i64::from(quantity) + i64::from(foil_quantity);
        }
        cards.push(SnapshotCard {
            section,
            card_id,
            name,
            quantity,
            foil_quantity,
        });
    }
    let payload = SnapshotPayload {
        v: PAYLOAD_VERSION,
        sections: sections
            .into_iter()
            .map(|section| SnapshotSection {
                name: section.name,
                position: section.position,
                is_maybeboard: section.is_maybeboard,
            })
            .collect(),
        cards,
    };
    Ok((payload, card_count))
}

/// Take a snapshot of deck `deck_id` on `db` (normally an open transaction), returning the new
/// row. `label` must already be validated. A `Manual` snapshot past [`MAX_MANUAL_SNAPSHOTS`]
/// is a `422` with nothing written, as is a capture that fails [`SnapshotPayload::validate`];
/// an automatic one (`Auto`, `Assistant`) first deletes the oldest snapshots **of its own
/// kind** so that, with it, at most that kind's [`budget`](DeckSnapshotOrigin::budget)
/// remain — never the one named by `keep` (the snapshot a restore is reading), so restoring an
/// old automatic snapshot can't prune it out from under the owner. One kind never prunes
/// another's.
///
/// The caller has proved the deck is the user's.
pub(crate) async fn take_snapshot_in<C: ConnectionTrait>(
    db: &C,
    deck_id: i32,
    label: Option<String>,
    origin: DeckSnapshotOrigin,
    keep: Option<i32>,
) -> Result<deck_snapshot::Model, AppError> {
    lock_deck(db, deck_id).await?;

    match origin {
        DeckSnapshotOrigin::Manual => {
            let manual = DeckSnapshot::find()
                .filter(deck_snapshot::Column::DeckId.eq(deck_id))
                .filter(deck_snapshot::Column::Origin.eq(DeckSnapshotOrigin::Manual.as_str()))
                .count(db)
                .await?;
            if manual >= MAX_MANUAL_SNAPSHOTS {
                return Err(AppError::Validation(format!(
                    "a deck can keep at most {MAX_MANUAL_SNAPSHOTS} snapshots — delete one first"
                )));
            }
        }
        DeckSnapshotOrigin::Auto | DeckSnapshotOrigin::Assistant => {
            prune_oldest(db, deck_id, origin, keep).await?
        }
    }

    let (payload, card_count) = capture_payload(db, deck_id).await?;
    // Never store what `decode` would refuse: a deck the payload can't represent (in practice
    // only one past the section cap, which concurrent section creates can race past) is a
    // `422` with nothing written — for a restore, before it has replaced anything.
    payload
        .validate()
        .map_err(|why| AppError::Validation(format!("this deck can't be snapshotted ({why})")))?;
    let row = deck_snapshot::ActiveModel {
        deck_id: Set(deck_id),
        label: Set(label),
        origin: Set(origin.as_str().to_string()),
        card_count: Set(card_count),
        payload: Set(payload.encode()?),
        created_at: Set(Utc::now()),
        ..Default::default()
    }
    .insert(db)
    .await?;
    Ok(row)
}

/// Lock the deck row (a no-op write) so a budget check, the 30-minute-window check and the capture
/// see one state of the deck: concurrent card writes and snapshots of this deck serialise
/// behind it. Taking it twice in one transaction is harmless.
async fn lock_deck<C: ConnectionTrait>(db: &C, deck_id: i32) -> Result<(), AppError> {
    Deck::update_many()
        .col_expr(
            deck::Column::UpdatedAt,
            Expr::col(deck::Column::UpdatedAt).into(),
        )
        .filter(deck::Column::Id.eq(deck_id))
        .exec(db)
        .await?;
    Ok(())
}

/// Delete the oldest `origin` snapshots of `deck_id` (never `keep`) so one more fits under
/// that kind's budget. Only rows of that kind are ever considered.
async fn prune_oldest<C: ConnectionTrait>(
    db: &C,
    deck_id: i32,
    origin: DeckSnapshotOrigin,
    keep: Option<i32>,
) -> Result<(), AppError> {
    // Bounded: at most the kind's budget (plus `keep`) rows ever exist.
    let ids: Vec<i32> = DeckSnapshot::find()
        .select_only()
        .column(deck_snapshot::Column::Id)
        .filter(deck_snapshot::Column::DeckId.eq(deck_id))
        .filter(deck_snapshot::Column::Origin.eq(origin.as_str()))
        .order_by_asc(deck_snapshot::Column::CreatedAt)
        .order_by_asc(deck_snapshot::Column::Id)
        .into_tuple()
        .all(db)
        .await?;
    let doomed = prune_plan(&ids, keep, origin.budget() as usize);
    if !doomed.is_empty() {
        DeckSnapshot::delete_many()
            .filter(deck_snapshot::Column::Id.is_in(doomed))
            .exec(db)
            .await?;
    }
    Ok(())
}

/// The pure debounce rule: whether an assistant edit at `now` takes a snapshot, given when the
/// deck's newest assistant snapshot was taken (if it has one) — only once that snapshot is at
/// least [`ASSISTANT_SNAPSHOT_QUIET`] old, so at most one per 30 minutes per deck (a fixed
/// window from the last snapshot, not from the last edit). A `newest` in the future (another instance's clock
/// ahead of this one) reads as recent: the net is skipped rather than doubled.
pub(super) fn assistant_snapshot_due(newest: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    newest.is_none_or(|at| now.signed_duration_since(at) >= ASSISTANT_SNAPSHOT_QUIET)
}

/// Take an **assistant** snapshot of `deck` before an MCP deck edit, unless the deck's newest
/// assistant snapshot is younger than [`ASSISTANT_SNAPSHOT_QUIET`] (`Ok(None)`, nothing
/// written). One transaction of its own, committed before the edit's: the deck row is locked
/// first, and the window check runs under that lock, so concurrent edits take one
/// snapshot between them.
///
/// The safety net never blocks the edit: a deck the payload can't represent (the capture's
/// `validate` refuses it — a `422` for a manual snapshot) is `Ok(None)` with everything rolled
/// back, the prune included. A database error still propagates.
///
/// The caller has proved the deck is the user's (`load_deck`).
pub(crate) async fn take_assistant_snapshot(
    state: &AppState,
    deck: &deck::Model,
) -> Result<Option<deck_snapshot::Model>, AppError> {
    let txn = state.db.begin().await?;
    lock_deck(&txn, deck.id).await?;
    let newest: Option<DateTime<Utc>> = DeckSnapshot::find()
        .select_only()
        .column(deck_snapshot::Column::CreatedAt)
        .filter(deck_snapshot::Column::DeckId.eq(deck.id))
        .filter(deck_snapshot::Column::Origin.eq(DeckSnapshotOrigin::Assistant.as_str()))
        .order_by_desc(deck_snapshot::Column::CreatedAt)
        .into_tuple()
        .one(&txn)
        .await?;
    if !assistant_snapshot_due(newest, Utc::now()) {
        txn.rollback().await?;
        return Ok(None);
    }
    let taken = take_snapshot_in(
        &txn,
        deck.id,
        Some(ASSISTANT_SNAPSHOT_LABEL.to_string()),
        DeckSnapshotOrigin::Assistant,
        None,
    )
    .await;
    match taken {
        Ok(row) => {
            txn.commit().await?;
            Ok(Some(row))
        }
        // Only the capture's `validate` answers `Validation` for this kind (no cap refuses it).
        Err(AppError::Validation(_)) => {
            txn.rollback().await?;
            Ok(None)
        }
        Err(other) => Err(other),
    }
}

/// The pure pruning rule: given one kind's existing snapshot ids **oldest first**, the ids to
/// delete so that one more fits under `cap` — the oldest first, skipping `keep`.
pub(super) fn prune_plan(oldest_first: &[i32], keep: Option<i32>, cap: usize) -> Vec<i32> {
    let excess = (oldest_first.len() + 1).saturating_sub(cap);
    oldest_first
        .iter()
        .copied()
        .filter(|id| Some(*id) != keep)
        .take(excess)
        .collect()
}

/// Take a **manual** snapshot of `deck` with an optional `label` (trimmed, blank = none, at most
/// [`MAX_SNAPSHOT_LABEL`] characters — `422` otherwise). `422` at [`MAX_MANUAL_SNAPSHOTS`].
///
/// The core behind `POST …/snapshots`, for the MCP tools too: the caller has proved the deck is
/// the user's (`load_deck`).
pub(crate) async fn take_deck_snapshot(
    state: &AppState,
    deck: &deck::Model,
    label: Option<String>,
) -> Result<DeckSnapshotSummary, AppError> {
    let label = validate_optional(label, "label", MAX_SNAPSHOT_LABEL)?;
    let txn = state.db.begin().await?;
    let row = take_snapshot_in(&txn, deck.id, label, DeckSnapshotOrigin::Manual, None).await?;
    txn.commit().await?;
    Ok(DeckSnapshotSummary::from(&row))
}

/// Every snapshot of `deck`, newest first, without their contents. The core behind
/// `GET …/snapshots`; the caller has proved the deck is the user's. Bounded by the two budgets.
pub(crate) async fn list_deck_snapshots(
    state: &AppState,
    deck: &deck::Model,
) -> Result<Vec<DeckSnapshotSummary>, AppError> {
    // `(id, label, origin, card_count, created_at)` — never the payload.
    type Row = (
        i32,
        Option<String>,
        String,
        i64,
        sea_orm::prelude::DateTimeUtc,
    );
    let rows: Vec<Row> = DeckSnapshot::find()
        .select_only()
        .column(deck_snapshot::Column::Id)
        .column(deck_snapshot::Column::Label)
        .column(deck_snapshot::Column::Origin)
        .column(deck_snapshot::Column::CardCount)
        .column(deck_snapshot::Column::CreatedAt)
        .filter(deck_snapshot::Column::DeckId.eq(deck.id))
        .order_by_desc(deck_snapshot::Column::CreatedAt)
        .order_by_desc(deck_snapshot::Column::Id)
        .into_tuple()
        .all(&state.db)
        .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, label, origin, card_count, created_at)| DeckSnapshotSummary {
                id,
                label,
                origin: DeckSnapshotOrigin::from_column(&origin),
                card_count,
                created_at,
            },
        )
        .collect())
}

/// Delete snapshot `snapshot_id` of `deck` — `404` ("snapshot not found") when it isn't one of
/// this deck's. The core behind `DELETE …/snapshots/{id}`; the caller has proved the deck is
/// the user's. The deck itself is untouched (its `updated_at` included).
pub(crate) async fn delete_deck_snapshot(
    state: &AppState,
    deck: &deck::Model,
    snapshot_id: i32,
) -> Result<(), AppError> {
    let snapshot = load_snapshot(state, deck.id, snapshot_id).await?;
    DeckSnapshot::delete_by_id(snapshot.id)
        .exec(&state.db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::super::{NewDeckCard, NewDeckSection, copy::insert_sections_with_cards};
    use super::*;
    use crate::test_support::{insert_card, insert_user, migrated_memory_db};

    #[tokio::test]
    async fn a_captured_payload_always_passes_validate() {
        let db = migrated_memory_db().await;
        let user_id = insert_user(&db, "snapshot-capture@test.example").await;
        let card_a = insert_card(&db, "snap-a").await;
        let card_b = insert_card(&db, "snap-b").await;
        let now = Utc::now();
        let deck = deck::ActiveModel {
            user_id: Set(user_id),
            game: Set(crate::scryfall::GAME.to_string()),
            name: Set("Edge cases".to_string()),
            is_public: Set(false),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        // Every edge a live deck can hold: names differing only by whitespace (the unique
        // index compares them as stored), a name at the length cap, the same card in two
        // sections, an empty section.
        let section = |name: String, cards: Vec<NewDeckCard>| NewDeckSection {
            name,
            is_maybeboard: false,
            cards,
        };
        let card = |card_id, quantity, foil_quantity| NewDeckCard {
            card_id,
            quantity,
            foil_quantity,
        };
        insert_sections_with_cards(
            &db,
            deck.id,
            vec![
                section("Main".into(), vec![card(card_a, 4, 1), card(card_b, 1, 0)]),
                section("Main ".into(), vec![card(card_a, 0, 2)]),
                section("x".repeat(super::super::super::MAX_SECTION_NAME), vec![]),
            ],
            now,
        )
        .await
        .unwrap();

        let (payload, card_count) = capture_payload(&db, deck.id).await.unwrap();
        assert_eq!(payload.validate(), Ok(()));
        assert_eq!(card_count, 8);
        let names: Vec<&str> = payload.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names[..2], ["Main", "Main "]);
        assert_eq!(
            SnapshotPayload::decode(&payload.encode().unwrap()).unwrap(),
            payload
        );
    }

    #[test]
    fn autos_prune_oldest_first_down_to_one_below_the_cap() {
        // Under the cap: nothing goes.
        assert!(prune_plan(&[1, 2, 3, 4], None, 5).is_empty());
        // At the cap: the oldest one makes room.
        assert_eq!(prune_plan(&[1, 2, 3, 4, 5], None, 5), vec![1]);
        // Over it (a lowered cap): enough of the oldest go.
        assert_eq!(prune_plan(&[1, 2, 3, 4, 5, 6, 7], None, 5), vec![1, 2, 3]);
    }

    #[test]
    fn the_snapshot_being_restored_is_never_pruned() {
        assert_eq!(prune_plan(&[1, 2, 3, 4, 5], Some(1), 5), vec![2]);
        assert_eq!(prune_plan(&[1, 2, 3, 4, 5], Some(3), 5), vec![1]);
    }

    #[test]
    fn each_automatic_kind_prunes_against_its_own_budget() {
        assert_eq!(DeckSnapshotOrigin::Manual.budget(), MAX_MANUAL_SNAPSHOTS);
        assert_eq!(DeckSnapshotOrigin::Auto.budget(), MAX_AUTO_SNAPSHOTS);
        assert_eq!(
            DeckSnapshotOrigin::Assistant.budget(),
            MAX_ASSISTANT_SNAPSHOTS
        );
        // A full assistant budget makes room by dropping its own oldest; the plan only ever
        // sees one kind's ids (`prune_oldest` filters by origin), so another kind's rows are
        // never in it.
        let cap = DeckSnapshotOrigin::Assistant.budget() as usize;
        assert_eq!(prune_plan(&[11, 12, 13, 14, 15], None, cap), vec![11]);
        assert!(prune_plan(&[11, 12, 13, 14], None, cap).is_empty());
        assert!(ASSISTANT_SNAPSHOT_LABEL.chars().count() <= MAX_SNAPSHOT_LABEL);
    }

    #[test]
    fn an_assistant_snapshot_is_due_only_after_a_quiet_window() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap_or_default();
        // A deck with none takes one.
        assert!(assistant_snapshot_due(None, now));
        // Younger than the window: skipped.
        assert!(!assistant_snapshot_due(Some(now), now));
        let just_inside = now - ASSISTANT_SNAPSHOT_QUIET + chrono::TimeDelta::seconds(1);
        assert!(!assistant_snapshot_due(Some(just_inside), now));
        // Exactly the window, or older: due.
        assert!(assistant_snapshot_due(
            Some(now - ASSISTANT_SNAPSHOT_QUIET),
            now
        ));
        assert!(assistant_snapshot_due(
            Some(now - chrono::TimeDelta::hours(5)),
            now
        ));
        // A timestamp ahead of this clock reads as recent, never as a reason to take another.
        assert!(!assistant_snapshot_due(
            Some(now + chrono::TimeDelta::minutes(5)),
            now
        ));
        assert_eq!(ASSISTANT_SNAPSHOT_QUIET, chrono::TimeDelta::minutes(30));
    }
}
