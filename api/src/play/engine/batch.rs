//! The batch actions — `move_cards`, `tap_cards`, `counter_cards` — that act on many cards as
//! **one** action: one version, one log line, all or nothing. (Not to be confused with the MCP
//! `play_action`'s `actions` batch, `registry::apply_batch_for_caller`: that is up to 20
//! *actions* in a row, each its own version and log line, stopping at the first refusal — and
//! any of these three may be one of its steps.)
//!
//! None of them is a second implementation. Each card is checked by the very function its
//! single twin uses (`moves::check_move` for a move — control, the sideboard's `may_enter`, a
//! foreign sideboard or any library id as `NoSuchCard`; `cards::on_own_battlefield` for a tap
//! or a counter, with `cards::counter_step` for the counter's name and step), and changed by
//! the very body (`moves::relocate`, the one log-free move body; `cards::set_counter`). What a
//! batch adds is the order of operations: **validate every id, then mutate** — the list's
//! shape (1..=[`MAX_BATCH_CARDS`] distinct ids) first, then each card against the state
//! *before* the first change (every check reads only that card's own zone, owner, controller
//! and faces, which no other card's move changes, and the mutate phase cannot fail) — so one
//! bad id refuses the whole action before anything moved, and the engine's "a refused action
//! changes nothing" holds. And one line in the log, built by `log`'s batch helpers over the
//! same hiding predicates a single line uses (a count whenever any card is hidden or there are
//! more than `log::NAMED_BATCH_CAP`); a batch of one runs its single twin's own body, so it
//! logs exactly what that logs.
//!
//! Why one action and not N frames: a socket is limited to 20 frames a second (burst 40), so
//! "move my graveyard into my library" as N `move_card`s is throttled and, worse, half-applied
//! when one is refused or the connection drops between frames; every other viewer also sees N
//! versions and N log lines for what was one gesture.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::play::engine::cards::{
    counter_step, counter_text, counter_total, on_own_battlefield, set_counter, unchanged_counter,
};
use crate::play::engine::log::{
    LibraryLanding, batch_move_text, batch_targets, card_hidden, hidden_label,
    library_position_phrase, move_hides, push_log,
};
use crate::play::engine::moves::{
    check_move, check_placement, going_face_down, move_card_core, relocate,
};
use crate::play::engine::table::{seat_name, seat_pos};
use crate::play::engine::{ActionError, Changes};
use crate::play::types::{CardId, LogKind, MAX_BATCH_CARDS, Placement, RoomState, SeatId, Zone};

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

/// One card of a batch as it was before anything moved: what the log may call it, where it
/// came from and whose it is.
struct Before {
    label: Option<String>,
    from: Zone,
    owner: SeatId,
}

/// Move many cards the actor controls to `zone`, as `move_card` moves one. No position and no
/// `face`: battlefield arrivals enter on their front face and take the auto-layout one at a
/// time, each placed card already on the board when the next is slotted, so none share a slot.
/// For an ordered zone (library, graveyard, exile, command) the list is the moved block's
/// final top-to-bottom order: `Top` (the default) leaves the first listed on top, `Bottom` the
/// last listed at the very bottom, and `FromTop(n)` puts the block in at that depth, the first
/// listed `n`-th from the top (clamped like a single move: a shorter zone takes the block at
/// its bottom, still in list order). The hand, the battlefield and the sideboard append in list
/// order. A card already in `zone` is moved as `move_card` moves it (taken out and put back at
/// the placement — or, on the battlefield, re-slotted and reset); a `FromTop` depth counts in
/// the zone as it stands when that card goes in.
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
    check_placement(placement)?;
    for id in &cards {
        check_move(state, actor, *id, zone, face_down, None)?;
    }
    if let [id] = cards.as_slice() {
        // One card is exactly `move_card` (no position, no face): same body, same line.
        move_card_core(
            state, actor, *id, zone, placement, None, None, face_down, None, now, changes,
        );
        return Ok(());
    }

    let who = seat_name(state, actor);
    let face_down_now = going_face_down(zone, face_down);
    let before: Vec<Before> = cards
        .iter()
        .filter_map(|id| state.cards.get(id))
        .map(|card| Before {
            label: (!move_hides(card.zone, zone, card.face_down, face_down_now))
                .then(|| card.def.name.clone()),
            from: card.zone,
            owner: card.owner,
        })
        .collect();

    let ordered = matches!(
        zone,
        Zone::Library | Zone::Graveyard | Zone::Exile | Zone::Command
    );
    let placement = placement.unwrap_or(Placement::Top);
    match placement {
        // Each insert at the top pushes the previous one down: walk the list backwards to
        // leave the first listed on top.
        Placement::Top if ordered => {
            for id in cards.iter().rev() {
                relocate(
                    state,
                    actor,
                    *id,
                    zone,
                    Some(Placement::Top),
                    None,
                    None,
                    face_down,
                    None,
                    changes,
                );
            }
        }
        // The i-th card one deeper than the one before it; a clamped depth lands each at the
        // bottom in turn, so the block keeps list order either way.
        Placement::FromTop(n) if ordered => {
            for (i, id) in cards.iter().enumerate() {
                let depth = n.saturating_add(u32::try_from(i).unwrap_or(u32::MAX));
                relocate(
                    state,
                    actor,
                    *id,
                    zone,
                    Some(Placement::FromTop(depth)),
                    None,
                    None,
                    face_down,
                    None,
                    changes,
                );
            }
        }
        // The bottom, and the unordered zones, append in list order.
        _ => {
            for id in &cards {
                relocate(
                    state,
                    actor,
                    *id,
                    zone,
                    Some(placement),
                    None,
                    None,
                    face_down,
                    None,
                    changes,
                );
            }
        }
    }

    let from = before.first().map(|b| b.from);
    let from = from.filter(|from| before.iter().all(|b| b.from == *from));
    let library = (zone == Zone::Library)
        .then(|| library_landing(state, actor, &cards, &before, placement))
        .flatten();
    let labels: Vec<Option<String>> = before.into_iter().map(|b| b.label).collect();
    let text = batch_move_text(&who, &labels, from, zone, library);
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Where a batch into a library put its block, for the log: `Top` and `Bottom` by name, a
/// `FromTop` by where the first listed card actually is now (the single move's own phrase);
/// and whose library — the owners', which are not always the actor's (a borrowed permanent
/// goes home). `None` when nothing of the block is left to point at (every card a token).
fn library_landing(
    state: &RoomState,
    actor: SeatId,
    cards: &[CardId],
    before: &[Before],
    placement: Placement,
) -> Option<LibraryLanding> {
    let owners: BTreeSet<SeatId> = before.iter().map(|b| b.owner).collect();
    let whose = match owners.iter().collect::<Vec<_>>().as_slice() {
        [only] if **only == actor => "their".to_string(),
        [only] => format!("{}'s", seat_name(state, **only)),
        _ => "their owners'".to_string(),
    };
    let position = match placement {
        Placement::Top => "on top of".to_string(),
        Placement::Bottom => "on the bottom of".to_string(),
        Placement::FromTop(_) => {
            let first = cards.iter().find_map(|id| state.cards.get(id))?;
            let pos = seat_pos(state, first.owner)?;
            let library = &state.seats[pos].library;
            let index = library.iter().position(|id| *id == first.id)?;
            library_position_phrase(index, library.len())
        }
    };
    Some(LibraryLanding { position, whose })
}

/// Tap (or untap) many of the actor's permanents, each checked as `tap` checks one. Like a
/// single `tap`, a card already in the requested state is not refused (it is left as it is,
/// and still named / counted).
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
    let mut single = String::new();
    for id in &cards {
        let card = on_own_battlefield(state, *id, actor)?;
        labels.push((!card_hidden(card)).then(|| card.def.name.clone()));
        single = hidden_label(card);
    }

    let who = seat_name(state, actor);
    for id in &cards {
        if let Some(instance) = state.cards.get_mut(id) {
            instance.tapped = tapped;
        }
        changes.cards.insert(*id);
    }
    let verb = if tapped { "tapped" } else { "untapped" };
    // One card: `tap`'s own line ("Alice tapped a face-down card"); several: names or a count.
    let targets = if cards.len() == 1 {
        single
    } else {
        batch_targets(&labels)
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
/// checks one (the name and step first, then every card). A card the step would not change
/// (none of that counter to remove, already at the ceiling) is skipped; the batch is refused —
/// with the single `counter`'s own message — only when it would change **no** card, so a
/// batch of one refuses exactly what `counter` refuses. The log line covers the cards that
/// changed: one is `counter`'s own line, total included; several have no totals (they differ).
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
    // (id, label, hidden label, new total) of every card the step changes.
    let mut changing = Vec::with_capacity(cards.len());
    for id in &cards {
        let card = on_own_battlefield(state, *id, actor)?;
        let before = card.counters.get(&trimmed).copied().unwrap_or(0);
        let total = counter_total(before, delta);
        if total != before {
            changing.push((
                *id,
                (!card_hidden(card)).then(|| card.def.name.clone()),
                hidden_label(card),
                total,
            ));
        }
    }
    if changing.is_empty() {
        return Err(unchanged_counter(delta));
    }

    let who = seat_name(state, actor);
    for (id, _, _, total) in &changing {
        if let Some(instance) = state.cards.get_mut(id) {
            set_counter(instance, &trimmed, *total);
        }
        changes.cards.insert(*id);
    }
    let text = match changing.as_slice() {
        [(_, _, label, total)] => {
            format!("{} ({total})", counter_text(&who, delta, &trimmed, label))
        }
        _ => {
            let labels: Vec<Option<String>> =
                changing.into_iter().map(|(_, label, _, _)| label).collect();
            counter_text(
                &who,
                delta,
                &trimmed,
                &format!("each of {}", batch_targets(&labels)),
            )
        }
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}
