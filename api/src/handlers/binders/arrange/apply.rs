//! Carrying an arrange [`Plan`] out on the binder's write transaction: read the page-slot
//! occupancy (cards and reserved gaps), delete what the plan empties, then move every other
//! element **in place** (`binder_cards.id` is kept — the allocation's newest-first cover rule
//! keys on it) in two phases, because the unique `(binder_id, position)` index is checked per
//! row on both backends and a `position + 1` over a range would collide with itself:
//!
//! 1. **park** every moving row at `position - PARK_OFFSET` (one uniform offset, so parked rows
//!    keep their order and never meet a slot, a cover pocket or the swap's `PARKED`), by
//!    chunked `IN (…)` lists;
//! 2. **land** each [`Run`] — moving rows consecutive in old order sharing one delta — with one
//!    ranged `UPDATE` over the parked range per table holding rows in it (a shift is one run).
//!
//! The same mapping applies to `binder_cards` and `binder_reservations`. Nothing here reads or
//! writes the collection.

use std::collections::BTreeSet;

use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QuerySelect};

use crate::entities::prelude::{BinderCard, BinderReservation};
use crate::entities::{binder_card, binder_reservation};
use crate::error::AppError;

use super::plan::{Plan, Run, runs};

/// Where phase 1 parks a moving row: `position - PARK_OFFSET`, so a page slot
/// `0..MAX_BINDER_SLOTS` parks in `-1_000_000..=-998_921` — clear of the cover pockets
/// (`-12..=-1`) and of the one-card swap's `cards::PARKED` (`i32::MIN`).
const PARK_OFFSET: i32 = 1_000_000;

/// Positions per `IN (…)` list, well under SQLite's bind limit (the placement's chunk).
const POSITIONS_PER_STATEMENT: usize = 500;

/// A binder's page-slot occupancy, read under the binder lock: the slots holding a card and
/// the slots holding a reserved gap (a slot is one or the other — never both).
#[derive(Debug, Default)]
pub(super) struct Layout {
    pub cards: BTreeSet<i32>,
    pub gaps: BTreeSet<i32>,
}

impl Layout {
    /// The occupied page slots, cards and gaps alike — what the planner arranges.
    pub fn occupied(&self) -> BTreeSet<i32> {
        self.cards.union(&self.gaps).copied().collect()
    }
}

/// What an apply did: elements moved, cards deleted, gaps cleared.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Applied {
    pub moved: i64,
    pub removed: i64,
    pub cleared: i64,
}

/// The page slots (`position >= 0`) of `binder_id`'s cards and reservations — never the cover.
pub(super) async fn read_layout(
    txn: &DatabaseTransaction,
    binder_id: i32,
) -> Result<Layout, AppError> {
    let cards = BinderCard::find()
        .select_only()
        .column(binder_card::Column::Position)
        .filter(binder_card::Column::BinderId.eq(binder_id))
        .filter(binder_card::Column::Position.gte(0))
        .into_tuple::<i32>()
        .all(txn)
        .await?
        .into_iter()
        .collect();
    let gaps = BinderReservation::find()
        .select_only()
        .column(binder_reservation::Column::Position)
        .filter(binder_reservation::Column::BinderId.eq(binder_id))
        .filter(binder_reservation::Column::Position.gte(0))
        .into_tuple::<i32>()
        .all(txn)
        .await?
        .into_iter()
        .collect();
    Ok(Layout { cards, gaps })
}

/// Carry `plan` (computed over `layout.occupied()`) out on the transaction.
pub(super) async fn apply_plan(
    txn: &DatabaseTransaction,
    binder_id: i32,
    layout: &Layout,
    plan: &Plan,
) -> Result<Applied, AppError> {
    let mut applied = Applied::default();

    // Deletions first, so a close-up can land on a slot just emptied.
    let (cards, gaps) = split(layout, plan.deleted.iter().copied());
    for chunk in cards.chunks(POSITIONS_PER_STATEMENT) {
        let done = BinderCard::delete_many()
            .filter(binder_card::Column::BinderId.eq(binder_id))
            .filter(binder_card::Column::Position.is_in(chunk.iter().copied()))
            .exec(txn)
            .await?;
        applied.removed += i64::try_from(done.rows_affected).unwrap_or(i64::MAX);
    }
    for chunk in gaps.chunks(POSITIONS_PER_STATEMENT) {
        let done = BinderReservation::delete_many()
            .filter(binder_reservation::Column::BinderId.eq(binder_id))
            .filter(binder_reservation::Column::Position.is_in(chunk.iter().copied()))
            .exec(txn)
            .await?;
        applied.cleared += i64::try_from(done.rows_affected).unwrap_or(i64::MAX);
    }

    // Phase 1: park every moving row, one uniform offset.
    let (cards, gaps) = split(layout, plan.moves.iter().map(|(old, _)| *old));
    for chunk in cards.chunks(POSITIONS_PER_STATEMENT) {
        let done = BinderCard::update_many()
            .col_expr(
                binder_card::Column::Position,
                Expr::col(binder_card::Column::Position).sub(PARK_OFFSET),
            )
            .filter(binder_card::Column::BinderId.eq(binder_id))
            .filter(binder_card::Column::Position.is_in(chunk.iter().copied()))
            .exec(txn)
            .await?;
        applied.moved += i64::try_from(done.rows_affected).unwrap_or(i64::MAX);
    }
    for chunk in gaps.chunks(POSITIONS_PER_STATEMENT) {
        let done = BinderReservation::update_many()
            .col_expr(
                binder_reservation::Column::Position,
                Expr::col(binder_reservation::Column::Position).sub(PARK_OFFSET),
            )
            .filter(binder_reservation::Column::BinderId.eq(binder_id))
            .filter(binder_reservation::Column::Position.is_in(chunk.iter().copied()))
            .exec(txn)
            .await?;
        applied.moved += i64::try_from(done.rows_affected).unwrap_or(i64::MAX);
    }

    // Phase 2: land each run with one ranged statement per table that has rows in it. The
    // parked range holds only that run's rows: parked rows are exactly the moving ones, and a
    // run is consecutive among them.
    for Run { first, last, delta } in runs(&plan.moves) {
        let (low, high) = (first - PARK_OFFSET, last - PARK_OFFSET);
        let land = PARK_OFFSET + delta;
        if layout.cards.range(first..=last).next().is_some() {
            BinderCard::update_many()
                .col_expr(
                    binder_card::Column::Position,
                    Expr::col(binder_card::Column::Position).add(land),
                )
                .filter(binder_card::Column::BinderId.eq(binder_id))
                .filter(binder_card::Column::Position.between(low, high))
                .exec(txn)
                .await?;
        }
        if layout.gaps.range(first..=last).next().is_some() {
            BinderReservation::update_many()
                .col_expr(
                    binder_reservation::Column::Position,
                    Expr::col(binder_reservation::Column::Position).add(land),
                )
                .filter(binder_reservation::Column::BinderId.eq(binder_id))
                .filter(binder_reservation::Column::Position.between(low, high))
                .exec(txn)
                .await?;
        }
    }
    Ok(applied)
}

/// Split `positions` into the ones holding a card and the ones holding a gap.
fn split(layout: &Layout, positions: impl Iterator<Item = i32>) -> (Vec<i32>, Vec<i32>) {
    let mut cards = Vec::new();
    let mut gaps = Vec::new();
    for position in positions {
        if layout.cards.contains(&position) {
            cards.push(position);
        }
        if layout.gaps.contains(&position) {
            gaps.push(position);
        }
    }
    (cards, gaps)
}
