//! What a **linked** binder's copies mean against the collection — the one seam.
//!
//! For a `(card, finish)`:
//!
//! - **allocated** = the slots holding it across **all** the owner's linked binders for the
//!   game (one slot = one copy);
//! - **owned** = the collection's count for that finish (`collection_items.quantity` for
//!   regular, `foil_quantity` for foil — etched is held as foil, the collection's rule).
//!
//! A placement is covered while `allocated + placed ≤ owned`. Past that it is refused with
//! `422` and the stable code [`NOT_IN_COLLECTION`] — unless the caller opted into
//! `add_to_collection`, in which case exactly the uncovered **new** copies
//! ([`uncovered_new_copies`]) are added through the collection's own additive engine
//! (`shared::holdings_adjust::apply_delta_in`) on the placement's transaction, so the slot and
//! its collection copy commit or roll back together, with the adjust's side effect (the
//! analytics bump) paid by the caller after commit.
//!
//! **Reads are tolerant.** Nothing here deletes or refuses because the collection shrank
//! later: [`missing_slot_ids`] flags the excess and the detail reports it per slot. Coverage
//! goes by placement order (`binder_cards.id`, kept across moves and swaps), **newest
//! first**: per `(card, finish)` the `owned` most recently placed copies across every linked
//! binder are covered, the older ones missing. With the charging rule above that gives one
//! simple guarantee — a placement's own copies always read covered, and a placement never
//! changes another slot's flag (already over-allocated: the copies it adds cover exactly the
//! new slots; otherwise everything stays covered) — so "added to your collection" is never
//! answered with the new slot flagged. `missing_count` is the number that matters; which
//! older slot carries a flag is a stable, arbitrary-but-deterministic choice.
//!
//! **Concurrency.** A placement first write-locks the binder ([`super::begin_binder_write`]),
//! then [`lock_collection_rows`] — a no-op `UPDATE` of each placed card's collection row, in
//! ascending card-id order, the order every multi-row `collection_items` writer locks in (the
//! printing move, the import's `apply_plan`), so a placement can't deadlock against another
//! placement, a move or an import on Postgres — **before**
//! reading `owned` and `allocated`. Two placements into different linked binders of the same
//! card therefore queue on that collection row (Postgres row lock; SQLite's writer lock
//! already serialises every write transaction), and the second reads the first's slot. When
//! no collection row exists there is nothing to lock — and nothing owned: an unopted
//! placement is refused regardless, and two opted-in ones each add their own copy (the
//! upsert's unique index serialises them), so the totals still agree.

use std::collections::{HashMap, HashSet};

use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, JoinType, QueryFilter, QuerySelect, RelationTrait,
};

use crate::entities::prelude::{BinderCard, CollectionItem};
use crate::entities::{binder, binder_card, collection_item};
use crate::error::AppError;

/// The stable `code` of a linked placement the collection can't cover (the `422` body's
/// `code`, a wire contract the SPA branches on to offer `add_to_collection`).
pub(crate) const NOT_IN_COLLECTION: &str = "not_in_collection";

/// A `(card id, foil)` key — one printing in one finish.
pub(crate) type FinishKey = (i32, bool);

/// Write-lock the caller's collection rows for `card_ids` (deduplicated and ascending, so
/// concurrent placements lock in one order) with a no-op `UPDATE` — `updated_at` set to
/// itself, so nothing observable changes. Must run on the placement's transaction, after the
/// binder lock and before [`owned_counts`] / [`allocated_rows`].
pub(crate) async fn lock_collection_rows<C: ConnectionTrait>(
    txn: &C,
    user_id: i32,
    game: &str,
    card_ids: &[i32],
) -> Result<(), AppError> {
    let mut ids: Vec<i32> = card_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    for card_id in ids {
        CollectionItem::update_many()
            .col_expr(
                collection_item::Column::UpdatedAt,
                Expr::col(collection_item::Column::UpdatedAt).into(),
            )
            .filter(collection_item::Column::UserId.eq(user_id))
            .filter(collection_item::Column::Game.eq(game))
            .filter(collection_item::Column::CardId.eq(card_id))
            .exec(txn)
            .await?;
    }
    Ok(())
}

/// The collection's count per `(card, finish)` for `card_ids` (absent = owned none).
pub(crate) async fn owned_counts<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
    card_ids: &[i32],
) -> Result<HashMap<FinishKey, i64>, AppError> {
    if card_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i32, i32, i32)> = CollectionItem::find()
        .select_only()
        .column(collection_item::Column::CardId)
        .column(collection_item::Column::Quantity)
        .column(collection_item::Column::FoilQuantity)
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game))
        .filter(collection_item::Column::CardId.is_in(card_ids.iter().copied()))
        .into_tuple()
        .all(db)
        .await?;
    let mut owned = HashMap::new();
    for (card_id, quantity, foil_quantity) in rows {
        owned.insert((card_id, false), i64::from(quantity));
        owned.insert((card_id, true), i64::from(foil_quantity));
    }
    Ok(owned)
}

/// One slot of a linked binder holding a card asked about: `(binder_cards.id, card id, foil)`.
pub(crate) type AllocatedSlot = (i32, i32, bool);

/// Every slot of `card_ids` across the owner's **linked** binders for `game` — the
/// allocation, row by row (its `id` orders the copies for [`missing_slot_ids`]). Joins from
/// the owner's binders (`idx_binders_user_game`) to their slots on the card side
/// (`idx_binder_cards_card_binder`).
pub(crate) async fn allocated_rows<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
    card_ids: &[i32],
) -> Result<Vec<AllocatedSlot>, AppError> {
    if card_ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(BinderCard::find()
        .select_only()
        .column(binder_card::Column::Id)
        .column(binder_card::Column::CardId)
        .column(binder_card::Column::Foil)
        .join(JoinType::InnerJoin, binder_card::Relation::Binder.def())
        .filter(binder::Column::UserId.eq(user_id))
        .filter(binder::Column::Game.eq(game))
        .filter(binder::Column::Linked.eq(true))
        .filter(binder_card::Column::CardId.is_in(card_ids.iter().copied()))
        .into_tuple()
        .all(db)
        .await?)
}

/// Fold allocation rows into a count per `(card, finish)`.
pub(crate) fn allocated_counts(rows: &[AllocatedSlot]) -> HashMap<FinishKey, i64> {
    let mut counts = HashMap::new();
    for &(_, card_id, foil) in rows {
        *counts.entry((card_id, foil)).or_insert(0) += 1;
    }
    counts
}

/// How many of `placed` new copies of one `(card, finish)` the collection can't cover, given
/// what is already `allocated` to linked binders and what is `owned`. Only the **new** copies
/// count: a slot already uncovered (the collection shrank) is not charged to this placement.
pub(crate) fn uncovered_new_copies(allocated: i64, owned: i64, placed: i64) -> i64 {
    let shortfall = (allocated + placed - owned).max(0);
    shortfall.min(placed.max(0))
}

/// The slots (`binder_cards.id`) not covered by the collection: per `(card, finish)`, the
/// `owned` most recently placed copies (highest ids) are covered, the older ones missing —
/// newest first, so a placement's own copies always read covered (module docs).
pub(crate) fn missing_slot_ids(
    rows: &[AllocatedSlot],
    owned: &HashMap<FinishKey, i64>,
) -> HashSet<i32> {
    let mut by_key: HashMap<FinishKey, Vec<i32>> = HashMap::new();
    for &(id, card_id, foil) in rows {
        by_key.entry((card_id, foil)).or_default().push(id);
    }
    let mut missing = HashSet::new();
    for (key, mut ids) in by_key {
        // Newest first: the highest ids are the covered ones.
        ids.sort_unstable_by(|a, b| b.cmp(a));
        let covered = usize::try_from(owned.get(&key).copied().unwrap_or(0).max(0)).unwrap_or(0);
        missing.extend(ids.into_iter().skip(covered));
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_copies_past_what_is_owned_are_uncovered() {
        // Owned 2, none allocated: one or two new copies are covered, a third is not.
        assert_eq!(uncovered_new_copies(0, 2, 1), 0);
        assert_eq!(uncovered_new_copies(0, 2, 2), 0);
        assert_eq!(uncovered_new_copies(0, 2, 3), 1);
        // Owned none: every new copy is uncovered.
        assert_eq!(uncovered_new_copies(0, 0, 4), 4);
        // Already over-allocated (the collection shrank): only the new copy is charged.
        assert_eq!(uncovered_new_copies(3, 1, 1), 1);
        // Exactly full: one more is one short.
        assert_eq!(uncovered_new_copies(2, 2, 1), 1);
        assert_eq!(uncovered_new_copies(1, 2, 1), 0);
    }

    #[test]
    fn a_placement_never_reads_missing_and_never_moves_another_slots_flag() {
        // Exhaustive over small shapes: `allocated` older slots (ids 1..), `owned` copies,
        // `placed` new slots — covered by the collection or by `add_to_collection` adding
        // exactly `uncovered_new_copies`. The new slots are never missing, and every older
        // slot keeps the flag it had before the placement.
        for allocated in 0..6i64 {
            for owned in 0..6i64 {
                for placed in 1..4i64 {
                    let before: Vec<AllocatedSlot> =
                        (1..=allocated).map(|id| (id as i32, 7, false)).collect();
                    let owned_map = |n: i64| HashMap::from([((7, false), n)]);
                    let flagged_before = missing_slot_ids(&before, &owned_map(owned));
                    let added = uncovered_new_copies(allocated, owned, placed);
                    let mut after = before.clone();
                    after.extend((1..=placed).map(|i| ((allocated + i) as i32, 7, false)));
                    let flagged_after = missing_slot_ids(&after, &owned_map(owned + added));
                    assert_eq!(
                        flagged_after, flagged_before,
                        "allocated {allocated}, owned {owned}, placed {placed}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_oldest_copies_beyond_what_is_owned_are_missing() {
        // Card 7 regular: four copies across binders (ids 10, 3, 25, 4), owned 2 → the two
        // placed last (ids 25 and 10) are covered, the older two (3 and 4) missing. Card 7
        // foil: owned 0 → its one copy is missing. Card 9: owned 5, one copy → covered.
        let rows = vec![
            (10, 7, false),
            (3, 7, false),
            (25, 7, false),
            (4, 7, false),
            (11, 7, true),
            (12, 9, false),
        ];
        let owned = HashMap::from([((7, false), 2), ((7, true), 0), ((9, false), 5)]);
        let missing = missing_slot_ids(&rows, &owned);
        assert_eq!(missing, HashSet::from([3, 4, 11]));
    }

    #[test]
    fn an_unowned_card_has_every_copy_missing_and_counts_fold_by_finish() {
        let rows = vec![(1, 5, false), (2, 5, false), (3, 5, true)];
        assert_eq!(
            missing_slot_ids(&rows, &HashMap::new()),
            HashSet::from([1, 2, 3])
        );
        let counts = allocated_counts(&rows);
        assert_eq!(counts.get(&(5, false)), Some(&2));
        assert_eq!(counts.get(&(5, true)), Some(&1));
    }
}
