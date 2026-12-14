//! The batch actions — `move_cards`, `tap_cards`, `counter_cards` — that act on many cards as
//! **one** action: one version, one log line, all or nothing.
//!
//! None of them is a second implementation. Each card is checked by the very function its
//! single twin uses (`table::controlled` for a move, `cards::on_own_battlefield` for a tap or
//! a counter), and changed by the very body (`moves::move_card_core`, `cards::add_counter`).
//! What a batch adds is the order of operations: **validate every id, then mutate** — the
//! list's shape (1..=[`MAX_BATCH_CARDS`] distinct ids) first, then each card — so one bad id
//! refuses the whole action before anything moved and the engine's "a refused action changes
//! nothing" holds. And one line in the log, built by `log`'s batch helpers over the same
//! labels a single line would use (a count whenever any card is hidden or there are more than
//! `log::NAMED_BATCH_CAP`); a batch of one logs exactly what its single twin logs.
//!
//! Why one action and not N frames: a socket is limited to 20 frames a second (burst 40), so
//! "move my graveyard into my library" as N `move_card`s is throttled and, worse, half-applied
//! when one is refused or the connection drops between frames; every other viewer also sees N
//! versions and N log lines for what was one gesture.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::play::engine::cards::{add_counter, counter_step, counter_text, on_own_battlefield};
use crate::play::engine::log::{Label, batch_move_text, batch_targets, card_label, push_log};
use crate::play::engine::moves::move_card_core;
use crate::play::engine::table::{controlled, seat_name};
use crate::play::engine::{ActionError, Changes};
use crate::play::types::{
    CardId, LogKind, MAX_BATCH_CARDS, Placement, RoomState, SeatId, Zone,
};

/// The list's own shape, before any card is looked at: not empty, at most
/// [`MAX_BATCH_CARDS`], no id twice.
fn check_list(cards: &[CardId]) -> Result<(), ActionError> {
    if cards.is_empty() {
        return Err(ActionError::Invalid("no cards given"));
    }
    if cards.len() > MAX_BATCH_CARDS {
        return Err(ActionError::Invalid("that is too many cards at once"));
    }
    let unique: BTreeSet<CardId> = cards.iter().copied().collect();
    if unique.len() != cards.len() {
        return Err(ActionError::Invalid("those cards repeat"));
    }
    Ok(())
}

/// Move many cards the actor controls to `zone`, as `move_card` moves one (a library card is
/// unknown here too — the library stays peek-only). No position: battlefield arrivals take
/// the auto-layout one at a time, each placed card already on the board when the next is
/// slotted, so none share a slot. For an ordered zone the list is the moved block's final
/// top-to-bottom order: with `Top` (the default) the first listed ends on top, with `Bottom`
/// the last listed ends at the very bottom. A card already in `zone` is moved as `move_card`
/// moves it (taken out and put back at the placement — or, on the battlefield, re-slotted and
/// reset).
#[allow(clippy::too_many_arguments)]
pub(super) fn move_cards(
    state: &mut RoomState,
    actor: SeatId,
    cards: Vec<CardId>,
    zone: Zone,
    placement: Option<Placement>,
    face_down: Option<bool>,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    check_list(&cards)?;
    for id in &cards {
        controlled(state, *id, actor)?;
    }

    let who = seat_name(state, actor);
    // Each insert at the top pushes the previous one down, so a top placement walks the list
    // backwards to leave the first listed on top; everything else (the bottom, a hand, the
    // battlefield) appends in list order.
    let ordered = !matches!(zone, Zone::Hand | Zone::Battlefield);
    let backwards = ordered && placement.unwrap_or(Placement::Top) == Placement::Top;
    let order: Vec<CardId> = if backwards {
        cards.iter().rev().copied().collect()
    } else {
        cards.clone()
    };
    let mut moved = Vec::with_capacity(order.len());
    for id in order {
        if let Some(one) =
            move_card_core(state, actor, id, zone, placement, None, None, face_down, changes)
        {
            moved.push(one);
        }
    }
    if backwards {
        // The log reads in the order the client listed.
        moved.reverse();
    }

    let from = moved.first().map(|m| m.from);
    let from = from.filter(|from| moved.iter().all(|m| m.from == *from));
    let labels: Vec<Label> = moved.into_iter().map(|m| m.label).collect();
    let text = batch_move_text(&who, &labels, from, zone);
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Tap (or untap) many of the actor's permanents, each checked as `tap` checks one. A card
/// already in the requested state stays as it is; the action still succeeds.
pub(super) fn tap_cards(
    state: &mut RoomState,
    actor: SeatId,
    cards: Vec<CardId>,
    tapped: bool,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    check_list(&cards)?;
    let mut labels = Vec::with_capacity(cards.len());
    for id in &cards {
        labels.push(card_label(on_own_battlefield(state, *id, actor)?));
    }

    let who = seat_name(state, actor);
    for id in &cards {
        if let Some(instance) = state.cards.get_mut(id) {
            instance.tapped = tapped;
        }
        changes.cards.insert(*id);
    }
    let verb = if tapped { "tapped" } else { "untapped" };
    // `tap`'s line for one card ("Alice tapped Forest"), the batch's names-or-count otherwise.
    let targets = match labels.as_slice() {
        [one] => one.text().to_string(),
        _ => batch_targets(&labels),
    };
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} {verb} {targets}"),
    );

    Ok(())
}

/// Add `delta` to a named counter on many of the actor's permanents, each checked as `counter`
/// checks one (the name and step first, then every card).
#[allow(clippy::too_many_arguments)]
pub(super) fn counter_cards(
    state: &mut RoomState,
    actor: SeatId,
    cards: Vec<CardId>,
    name: String,
    delta: i32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    check_list(&cards)?;
    let trimmed = counter_step(&name, delta)?;
    let mut labels = Vec::with_capacity(cards.len());
    for id in &cards {
        labels.push(card_label(on_own_battlefield(state, *id, actor)?));
    }

    let who = seat_name(state, actor);
    let mut last_total = 0;
    for id in &cards {
        if let Some(instance) = state.cards.get_mut(id) {
            last_total = add_counter(instance, &trimmed, delta);
        }
        changes.cards.insert(*id);
    }
    // One card: exactly `counter`'s line, total and all. Several: no totals (they differ per
    // card) — "on each of" the names, or of a count.
    let text = match labels.as_slice() {
        [one] => format!(
            "{} ({last_total})",
            counter_text(&who, delta, &trimmed, one.text())
        ),
        _ => counter_text(
            &who,
            delta,
            &trimmed,
            &format!("each of {}", batch_targets(&labels)),
        ),
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}
