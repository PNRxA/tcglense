//! The arrange **planner**: pure, no database. It takes a binder's occupied page slots (a slot
//! holding a card or a reserved gap — the planner doesn't care which, both are list elements)
//! and one operation, and answers what to delete and where every remaining element goes — or
//! the refusal. The apply (`super::apply`) carries the plan out; the handler (`super`) reads
//! the occupancy under the binder lock between the two.
//!
//! Every plan is a **bijection** over the occupied slots it keeps: each kept element lands on
//! a distinct page slot that no unmoved element holds, so a card never lands on a gap and a
//! gap is never released by a move — only `remove` empties a slot (pinned exhaustively below
//! against a naive Vec-of-pockets model).

use std::collections::BTreeSet;

use crate::error::AppError;

use super::dto::{
    ArrangeBinderCompact, ArrangeBinderMove, ArrangeBinderRemove, ArrangeBinderRequest,
    ArrangeBinderShift,
};

/// One validated operation: positions are page slots `0..capacity`, distinct, ascending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Op {
    /// Lift `positions` out and re-insert them as one block at `to..to + positions.len()`.
    Move { positions: Vec<i32>, to: i32 },
    /// Move every element at `from` or later by `to - from`.
    Shift { from: i32, to: i32 },
    /// Empty `positions`; with `close_up`, remove the pockets from the list too.
    Remove { positions: Vec<i32>, close_up: bool },
    /// Pack every element at `from` or later together.
    Compact { from: i32 },
}

/// What an operation does to the occupied slots: the ones emptied (`deleted`, ascending — an
/// empty selected pocket never appears here) and every element whose slot changes
/// (`moves`, `(old, new)` ascending by `old`; an unmoved element is absent).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Plan {
    pub deleted: Vec<i32>,
    pub moves: Vec<(i32, i32)>,
}

impl Plan {
    /// Whether carrying the plan out would change nothing.
    pub fn is_noop(&self) -> bool {
        self.deleted.is_empty() && self.moves.is_empty()
    }
}

/// A stretch of moving elements that share one `delta`, consecutive in old-slot order among
/// the moving elements: `first..=last` (old slots) holds no other moving element, so once the
/// moving elements are parked (uniform offset) the run lands with one ranged `UPDATE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Run {
    pub first: i32,
    pub last: i32,
    pub delta: i32,
}

/// Compress `moves` (ascending by old slot) into [`Run`]s.
pub(super) fn runs(moves: &[(i32, i32)]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for &(old, new) in moves {
        let delta = new - old;
        match runs.last_mut() {
            Some(run) if run.delta == delta => run.last = old,
            _ => runs.push(Run {
                first: old,
                last: old,
                delta,
            }),
        }
    }
    runs
}

/// The cover isn't part of the page order: every negative position is refused with a pointer
/// to the one-card move, which does take a cover pocket.
fn page_slot(value: i32, field: &str, capacity: i32) -> Result<i32, AppError> {
    if value < 0 {
        return Err(AppError::Validation(format!(
            "{field} {value} is a cover pocket — the cover isn't part of the page order (move a \
             cover card with cards/move)"
        )));
    }
    if value >= capacity {
        return Err(AppError::Validation(format!(
            "{field} must be a page slot between 0 and {}",
            capacity - 1
        )));
    }
    Ok(value)
}

/// A selection: 1..=`capacity` distinct page slots, returned ascending.
fn selection(positions: Vec<i32>, capacity: i32) -> Result<Vec<i32>, AppError> {
    let limit = usize::try_from(capacity).unwrap_or(0);
    if !(1..=limit).contains(&positions.len()) {
        return Err(AppError::Validation(format!(
            "positions must hold between 1 and {capacity} page slots"
        )));
    }
    let mut seen = BTreeSet::new();
    for position in positions {
        page_slot(position, "position", capacity)?;
        if !seen.insert(position) {
            return Err(AppError::Validation(format!(
                "position {position} is requested twice"
            )));
        }
    }
    Ok(seen.into_iter().collect())
}

impl Op {
    /// The request's **shape**, checked before the binder is read: page slots only (a cover
    /// pocket is a 422 naming `cards/move`), in range, distinct, counted, `from != to`, and a
    /// moved block that fits.
    pub fn from_request(request: ArrangeBinderRequest, capacity: i32) -> Result<Self, AppError> {
        Ok(match request {
            ArrangeBinderRequest::Move(ArrangeBinderMove { positions, to }) => {
                let positions = selection(positions, capacity)?;
                let to = page_slot(to, "to", capacity)?;
                let k = i32::try_from(positions.len()).unwrap_or(i32::MAX);
                if to > capacity - k {
                    return Err(AppError::Validation(format!(
                        "{k} slot{} starting at slot {to} would run past the binder's last \
                         page slot ({})",
                        if k == 1 { "" } else { "s" },
                        capacity - 1
                    )));
                }
                Op::Move { positions, to }
            }
            ArrangeBinderRequest::Shift(ArrangeBinderShift { from, to }) => {
                let from = page_slot(from, "from", capacity)?;
                let to = page_slot(to, "to", capacity)?;
                if from == to {
                    return Err(AppError::Validation(
                        "from and to must be different slots".to_string(),
                    ));
                }
                Op::Shift { from, to }
            }
            ArrangeBinderRequest::Remove(ArrangeBinderRemove {
                positions,
                close_up,
            }) => Op::Remove {
                positions: selection(positions, capacity)?,
                close_up: close_up.unwrap_or(false),
            },
            ArrangeBinderRequest::Compact(ArrangeBinderCompact { from }) => Op::Compact {
                from: page_slot(from.unwrap_or(0), "from", capacity)?,
            },
        })
    }
}

/// Plan `op` over `occupied` (the page slots holding a card or a gap) in a binder of
/// `capacity` page slots. Refusals that depend on the occupancy: a shift that would push an
/// element past the last slot (422) or leftward onto one (409).
pub(super) fn plan(occupied: &BTreeSet<i32>, op: &Op, capacity: i32) -> Result<Plan, AppError> {
    match op {
        Op::Move { positions, to } => Ok(plan_move(occupied, positions, *to)),
        Op::Shift { from, to } => plan_shift(occupied, *from, *to, capacity),
        Op::Remove {
            positions,
            close_up,
        } => Ok(plan_remove(occupied, positions, *close_up)),
        Op::Compact { from } => Ok(plan_compact(occupied, *from)),
    }
}

/// Collect the `(old, new)` pairs of `assigned` that actually change.
fn changed(assigned: impl Iterator<Item = (i32, i32)>) -> Vec<(i32, i32)> {
    let mut moves: Vec<(i32, i32)> = assigned.filter(|(old, new)| old != new).collect();
    moves.sort_unstable();
    moves
}

/// The block move: the span `lo..=hi` covers the block's old slots and its new place; the
/// block takes `to..to + k`, the span's other pockets keep their order in the slots left.
fn plan_move(occupied: &BTreeSet<i32>, positions: &[i32], to: i32) -> Plan {
    let (Some(&first), Some(&last)) = (positions.first(), positions.last()) else {
        return Plan::default();
    };
    let k = i32::try_from(positions.len()).unwrap_or(i32::MAX);
    let lo = first.min(to);
    let hi = last.max(to + k - 1);
    let selected: BTreeSet<i32> = positions.iter().copied().collect();
    // Block pocket `i` lands on `to + i`.
    let block = positions
        .iter()
        .zip(to..)
        .filter(|(old, _)| occupied.contains(old))
        .map(|(&old, new)| (old, new));
    // The span's remaining slots, ascending, skipping the block's new place.
    let free = (lo..=hi).filter(|slot| !(to..to + k).contains(slot));
    let rest = (lo..=hi)
        .filter(|slot| !selected.contains(slot))
        .zip(free)
        .filter(|(old, _)| occupied.contains(old));
    Plan {
        deleted: Vec::new(),
        moves: changed(block.chain(rest)),
    }
}

/// The shift: everything at `from` or later moves by `to - from`, as one run.
fn plan_shift(
    occupied: &BTreeSet<i32>,
    from: i32,
    to: i32,
    capacity: i32,
) -> Result<Plan, AppError> {
    let delta = to - from;
    let Some(&last) = occupied.range(from..).next_back() else {
        return Ok(Plan::default());
    };
    if delta > 0 && last + delta >= capacity {
        let over = last + delta - (capacity - 1);
        return Err(AppError::Validation(format!(
            "shifting by {delta} would push slot {last} {over} slot{} past the binder's last \
             page slot ({})",
            if over == 1 { "" } else { "s" },
            capacity - 1
        )));
    }
    if delta < 0
        && let Some(&blocking) = occupied.range(to..from).next()
    {
        return Err(AppError::Conflict(format!(
            "slot {blocking} is in the way — move or remove it first"
        )));
    }
    Ok(Plan {
        deleted: Vec::new(),
        moves: occupied
            .range(from..)
            .map(|&old| (old, old + delta))
            .collect(),
    })
}

/// The removal: the selected occupied slots are emptied; with `close_up` every other element
/// moves back by the number of selected pockets before it (empty ones included).
fn plan_remove(occupied: &BTreeSet<i32>, positions: &[i32], close_up: bool) -> Plan {
    let selected: BTreeSet<i32> = positions.iter().copied().collect();
    let deleted: Vec<i32> = positions
        .iter()
        .copied()
        .filter(|p| occupied.contains(p))
        .collect();
    if !close_up {
        return Plan {
            deleted,
            moves: Vec::new(),
        };
    }
    let kept = occupied.iter().copied().filter(|p| !selected.contains(p));
    let moves = changed(kept.map(|old| {
        let before = i32::try_from(selected.range(..old).count()).unwrap_or(i32::MAX);
        (old, old - before)
    }));
    Plan { deleted, moves }
}

/// The compaction: the elements at `from` or later take `from`, `from + 1`, … in order.
fn plan_compact(occupied: &BTreeSet<i32>, from: i32) -> Plan {
    Plan {
        deleted: Vec::new(),
        moves: changed(occupied.range(from..).copied().zip(from..)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny binder for the exhaustive checks.
    const CAP: i32 = 6;

    fn set(slots: &[i32]) -> BTreeSet<i32> {
        slots.iter().copied().collect()
    }

    /// The occupied slots of a bitmask over `CAP` pockets.
    fn from_mask(mask: u32) -> BTreeSet<i32> {
        (0..CAP).filter(|i| mask & (1 << i) != 0).collect()
    }

    /// The naive model: a vector of pockets, each holding the element's original slot.
    fn pockets(occupied: &BTreeSet<i32>) -> Vec<Option<i32>> {
        (0..CAP)
            .map(|i| occupied.contains(&i).then_some(i))
            .collect()
    }

    /// Carry `plan` out on the pocket model, asserting it is a bijection onto page slots: no
    /// element lands outside `0..CAP`, on another element, or is lost; a deleted slot was
    /// occupied and is the only way an element leaves.
    fn carry_out(occupied: &BTreeSet<i32>, plan: &Plan) -> Vec<Option<i32>> {
        let mut seen = BTreeSet::new();
        for (old, _) in &plan.moves {
            assert!(
                occupied.contains(old),
                "moves an empty slot {old}: {plan:?}"
            );
            assert!(seen.insert(*old), "moves {old} twice: {plan:?}");
        }
        assert!(plan.moves.windows(2).all(|w| w[0].0 < w[1].0), "{plan:?}");
        for d in &plan.deleted {
            assert!(occupied.contains(d), "deletes an empty slot {d}: {plan:?}");
            assert!(!seen.contains(d), "moves a deleted slot {d}: {plan:?}");
        }
        let moved: std::collections::HashMap<i32, i32> = plan.moves.iter().copied().collect();
        let mut out = vec![None; usize::try_from(CAP).unwrap_or(0)];
        for &old in occupied {
            if plan.deleted.contains(&old) {
                continue;
            }
            let new = moved.get(&old).copied().unwrap_or(old);
            assert!(
                (0..CAP).contains(&new),
                "{old} → {new} off the page: {plan:?}"
            );
            let pocket = &mut out[usize::try_from(new).unwrap_or(0)];
            assert!(
                pocket.is_none(),
                "{old} → {new} lands on another element: {plan:?}"
            );
            *pocket = Some(old);
        }
        out
    }

    fn pad(mut v: Vec<Option<i32>>) -> Vec<Option<i32>> {
        v.resize(usize::try_from(CAP).unwrap_or(0), None);
        v
    }

    /// Every non-empty subset of `0..CAP`, as ascending slots.
    fn selections() -> impl Iterator<Item = Vec<i32>> {
        (1u32..(1 << CAP)).map(|mask| from_mask(mask).into_iter().collect())
    }

    fn op(request: ArrangeBinderRequest) -> Result<Op, AppError> {
        Op::from_request(request, CAP)
    }

    #[test]
    fn a_block_move_is_remove_then_insert_on_the_pocket_list() {
        for mask in 0u32..(1 << CAP) {
            let occupied = from_mask(mask);
            for positions in selections() {
                for to in 0..CAP {
                    let request = ArrangeBinderRequest::Move(ArrangeBinderMove {
                        positions: positions.iter().rev().copied().collect(),
                        to,
                    });
                    let k = i32::try_from(positions.len()).unwrap_or(0);
                    let Ok(op) = op(request) else {
                        assert!(to + k > CAP, "{positions:?} → {to} refused");
                        continue;
                    };
                    let plan = plan(&occupied, &op, CAP).expect("a move never refuses");
                    assert!(plan.deleted.is_empty());
                    // Naive: lift the block out (ascending), insert it at `to`.
                    let mut naive = pockets(&occupied);
                    let block: Vec<Option<i32>> = positions
                        .iter()
                        .map(|&p| naive[usize::try_from(p).unwrap_or(0)])
                        .collect();
                    for &p in positions.iter().rev() {
                        naive.remove(usize::try_from(p).unwrap_or(0));
                    }
                    let at = usize::try_from(to).unwrap_or(0);
                    naive.splice(at..at, block);
                    assert_eq!(
                        carry_out(&occupied, &plan),
                        naive,
                        "{occupied:?} {positions:?} → {to}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_removal_empties_or_closes_up_like_the_pocket_list() {
        for mask in 0u32..(1 << CAP) {
            let occupied = from_mask(mask);
            for positions in selections() {
                for close_up in [false, true] {
                    let op = op(ArrangeBinderRequest::Remove(ArrangeBinderRemove {
                        positions: positions.clone(),
                        close_up: Some(close_up),
                    }))
                    .expect("valid");
                    let plan = plan(&occupied, &op, CAP).expect("a removal never refuses");
                    let mut naive = pockets(&occupied);
                    if close_up {
                        for &p in positions.iter().rev() {
                            naive.remove(usize::try_from(p).unwrap_or(0));
                        }
                        naive = pad(naive);
                    } else {
                        for &p in &positions {
                            naive[usize::try_from(p).unwrap_or(0)] = None;
                        }
                    }
                    assert_eq!(
                        carry_out(&occupied, &plan),
                        naive,
                        "{occupied:?} remove {positions:?} close_up={close_up}"
                    );
                    let expected: Vec<i32> = positions
                        .iter()
                        .copied()
                        .filter(|p| occupied.contains(p))
                        .collect();
                    assert_eq!(plan.deleted, expected);
                }
            }
        }
    }

    #[test]
    fn a_compaction_packs_the_tail_in_order() {
        for mask in 0u32..(1 << CAP) {
            let occupied = from_mask(mask);
            for from in 0..CAP {
                let op = op(ArrangeBinderRequest::Compact(ArrangeBinderCompact {
                    from: Some(from),
                }))
                .expect("valid");
                let plan = plan(&occupied, &op, CAP).expect("a compaction never refuses");
                let naive = pockets(&occupied);
                let at = usize::try_from(from).unwrap_or(0);
                let mut packed: Vec<Option<i32>> = naive[..at].to_vec();
                packed.extend(naive[at..].iter().filter(|p| p.is_some()).copied());
                assert_eq!(
                    carry_out(&occupied, &plan),
                    pad(packed),
                    "{occupied:?} {from}"
                );
            }
        }
    }

    #[test]
    fn a_shift_moves_the_tail_or_refuses_without_moving_anything() {
        for mask in 0u32..(1 << CAP) {
            let occupied = from_mask(mask);
            for from in 0..CAP {
                for to in 0..CAP {
                    let Ok(op) = op(ArrangeBinderRequest::Shift(ArrangeBinderShift { from, to }))
                    else {
                        assert_eq!(from, to);
                        continue;
                    };
                    let delta = to - from;
                    let tail: Vec<i32> = occupied.range(from..).copied().collect();
                    let outcome = plan(&occupied, &op, CAP);
                    let blocked = delta < 0 && occupied.range(to..from).next().is_some();
                    let overflows = tail.last().is_some_and(|&last| last + delta >= CAP);
                    match outcome {
                        Err(AppError::Conflict(message)) => {
                            assert!(blocked && !tail.is_empty(), "{occupied:?} {from}→{to}");
                            let first = occupied.range(to..from).next().copied();
                            assert!(
                                message.starts_with(&format!("slot {} ", first.unwrap_or(-1))),
                                "{message}"
                            );
                        }
                        Err(AppError::Validation(_)) => {
                            assert!(overflows && delta > 0, "{occupied:?} {from}→{to}");
                        }
                        Err(other) => panic!("unexpected {other:?}"),
                        Ok(plan) => {
                            assert!(tail.is_empty() || (!blocked && !overflows));
                            let mut naive: Vec<Option<i32>> = pockets(&occupied)
                                .into_iter()
                                .map(|p| p.filter(|&p| p < from))
                                .collect();
                            for &old in &tail {
                                naive[usize::try_from(old + delta).unwrap_or(0)] = Some(old);
                            }
                            assert_eq!(carry_out(&occupied, &plan), naive);
                            assert!(runs(&plan.moves).len() <= 1, "one shift is one run");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_cover_is_not_part_of_the_page_order() {
        let cover = |request| match op(request) {
            Err(AppError::Validation(message)) => {
                assert!(message.contains("cover"), "{message}");
                assert!(message.contains("cards/move"), "{message}");
            }
            other => panic!("expected the cover refusal, got {other:?}"),
        };
        cover(ArrangeBinderRequest::Move(ArrangeBinderMove {
            positions: vec![-1],
            to: 0,
        }));
        cover(ArrangeBinderRequest::Move(ArrangeBinderMove {
            positions: vec![0],
            to: -2,
        }));
        cover(ArrangeBinderRequest::Shift(ArrangeBinderShift {
            from: -1,
            to: 2,
        }));
        cover(ArrangeBinderRequest::Shift(ArrangeBinderShift {
            from: 2,
            to: -1,
        }));
        cover(ArrangeBinderRequest::Remove(ArrangeBinderRemove {
            positions: vec![1, -12],
            close_up: None,
        }));
        cover(ArrangeBinderRequest::Compact(ArrangeBinderCompact {
            from: Some(-3),
        }));
    }

    #[test]
    fn shapes_are_checked_before_anything_is_read() {
        let refused = |request| assert!(op(request).is_err());
        refused(ArrangeBinderRequest::Move(ArrangeBinderMove {
            positions: vec![],
            to: 0,
        }));
        refused(ArrangeBinderRequest::Move(ArrangeBinderMove {
            positions: vec![1, 1],
            to: 0,
        }));
        refused(ArrangeBinderRequest::Move(ArrangeBinderMove {
            positions: vec![CAP],
            to: 0,
        }));
        refused(ArrangeBinderRequest::Move(ArrangeBinderMove {
            positions: vec![0, 1],
            to: CAP - 1,
        }));
        refused(ArrangeBinderRequest::Move(ArrangeBinderMove {
            positions: (0..=CAP).collect(),
            to: 0,
        }));
        refused(ArrangeBinderRequest::Shift(ArrangeBinderShift {
            from: 2,
            to: 2,
        }));
        refused(ArrangeBinderRequest::Shift(ArrangeBinderShift {
            from: 0,
            to: CAP,
        }));
        refused(ArrangeBinderRequest::Remove(ArrangeBinderRemove {
            positions: vec![],
            close_up: None,
        }));
        refused(ArrangeBinderRequest::Compact(ArrangeBinderCompact {
            from: Some(CAP),
        }));
        // Sent in any order, a selection is taken ascending; close_up defaults off.
        assert_eq!(
            op(ArrangeBinderRequest::Move(ArrangeBinderMove {
                positions: vec![4, 0, 2],
                to: 1
            }))
            .ok(),
            Some(Op::Move {
                positions: vec![0, 2, 4],
                to: 1
            })
        );
        assert_eq!(
            op(ArrangeBinderRequest::Remove(ArrangeBinderRemove {
                positions: vec![3],
                close_up: None
            }))
            .ok(),
            Some(Op::Remove {
                positions: vec![3],
                close_up: false
            })
        );
        assert_eq!(
            op(ArrangeBinderRequest::Compact(ArrangeBinderCompact {
                from: None
            }))
            .ok(),
            Some(Op::Compact { from: 0 })
        );
    }

    #[test]
    fn a_single_card_move_rotates_the_range_between() {
        // 0..=4 full; take 1 out, insert it at 3: 2, 3 close up, 1 lands on 3.
        let plan = plan(
            &set(&[0, 1, 2, 3, 4]),
            &Op::Move {
                positions: vec![1],
                to: 3,
            },
            CAP,
        )
        .expect("plan");
        assert_eq!(plan.moves, [(1, 3), (2, 1), (3, 2)]);
        // And back: 3 to 1 pushes 1, 2 along.
        let plan = plan_move(&set(&[0, 1, 2, 3, 4]), &[3], 1);
        assert_eq!(plan.moves, [(1, 2), (2, 3), (3, 1)]);
    }

    #[test]
    fn a_block_gathers_scattered_cards_and_an_empty_pocket_travels_as_spacing() {
        // Cards at 0, 2, 5; gather 2 and 5 next to 0.
        let plan = plan_move(&set(&[0, 2, 5]), &[2, 5], 1);
        assert_eq!(plan.moves, [(2, 1), (5, 2)]);
        // An empty selected pocket (3) keeps its place inside the block.
        let plan = plan_move(&set(&[0, 2, 5]), &[2, 3, 5], 0);
        assert_eq!(plan.moves, [(0, 3), (2, 0), (5, 2)]);
    }

    #[test]
    fn removing_with_close_up_closes_empty_pockets_too() {
        let plan = plan_remove(&set(&[0, 2, 4, 5]), &[1, 2], true);
        assert_eq!(plan.deleted, [2]);
        assert_eq!(plan.moves, [(4, 2), (5, 3)]);
        // Without close_up only the occupied selection is emptied.
        let plan = plan_remove(&set(&[0, 2]), &[1], false);
        assert!(plan.is_noop());
    }

    #[test]
    fn a_shift_names_the_overflow_and_the_slot_in_the_way() {
        let Err(AppError::Validation(message)) = plan_shift(&set(&[1, 4]), 1, 3, CAP).map(|_| ())
        else {
            panic!("expected an overflow");
        };
        assert!(message.contains("1 slot past"), "{message}");
        let Err(AppError::Conflict(message)) = plan_shift(&set(&[0, 2, 4]), 4, 1, CAP) else {
            panic!("expected a conflict");
        };
        assert_eq!(message, "slot 2 is in the way — move or remove it first");
        // Nothing at or after `from`: nothing to do, whatever is in the way.
        assert!(
            plan_shift(&set(&[0, 1]), 3, 0, CAP)
                .expect("no-op")
                .is_noop()
        );
    }

    #[test]
    fn runs_group_moving_elements_by_delta_in_old_order() {
        assert_eq!(runs(&[]), []);
        assert_eq!(
            runs(&[(3, 4), (4, 5), (7, 8), (8, 6), (9, 7)]),
            [
                Run {
                    first: 3,
                    last: 7,
                    delta: 1
                },
                Run {
                    first: 8,
                    last: 9,
                    delta: -2
                },
            ]
        );
        // A long shift is one run.
        let shift = plan_shift(&(0..1_000).collect(), 0, 50, 1_080).expect("fits");
        assert_eq!(runs(&shift.moves).len(), 1);
    }
}
