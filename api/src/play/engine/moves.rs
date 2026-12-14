//! Everything that moves a card between zones, plus the two library reads that answer with
//! a private [`Peek`].
//!
//! One body ([`move_card_core`]) does every move: it lifts the card out of whichever seat's
//! list holds it, applies the battlefield resets, deletes a token that left the battlefield,
//! detaches whatever was strapped to it, and puts it down at the placement asked for. The
//! two public doors differ only in where the card is allowed to start — `move_card` refuses
//! a library card as unknown, `move_library_card` requires one *that a peek has shown the
//! actor* (`SeatState::peeked`, kept by `table`'s helpers): the library is the one zone a
//! client may address without being able to see it, so anything it was not shown reads back
//! as `NoSuchCard`. `reorder_top` (the top of a scry, back in a chosen order) and
//! `bottom_random` (shown cards to the bottom in an order the engine draws) are held to the
//! same rule.
//!
//! The peek lasts while the order it showed holds: a shuffle, a mulligan, a draw or a card
//! entering the library from another zone clears it; a peeked card that leaves the library,
//! is moved within it or is bottomed at random drops out of it alone.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::play::engine::layout::{Row, auto_slot, row_for};
use crate::play::engine::log::{cards_phrase, move_label, push_log, zone_label};
use crate::play::engine::table::{
    clamp01, clear_peeked, controlled, forget_peeked, holder_of, remove_from_zone, require_seat,
    seat_name, seat_pos, set_peeked, was_peeked, zone_vec_mut,
};
use crate::play::engine::{ActionError, Changes, Remint};
use crate::play::rng::PlayRng;
use crate::play::types::{
    CardId, LogKind, MAX_DRAW, MAX_HAND_SIZE, Peek, PeekKind, Placement, RoomState, SeatId, Zone,
};
use crate::play::view::full_card_view;

/// Draw `n` from the top of the library into the hand, clamped to what is there.
pub(super) fn draw(
    state: &mut RoomState,
    actor: SeatId,
    n: u32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if n == 0 || n > MAX_DRAW {
        return Err(ActionError::Invalid("draw between 1 and 30 cards"));
    }
    let pos = require_seat(state, actor)?;
    let take = (n as usize).min(state.seats[pos].library.len());
    let drawn: Vec<CardId> = state.seats[pos].library.drain(0..take).collect();
    for id in &drawn {
        if let Some(card) = state.cards.get_mut(id) {
            card.zone = Zone::Hand;
            card.revealed = false;
        }
        changes.cards.insert(*id);
    }
    state.seats[pos].hand.extend_from_slice(&drawn);
    // A draw comes off the top: whatever a peek showed is no longer where it was.
    state.seats[pos].peeked.clear();
    changes.seats.insert(actor);
    let text = if take == 0 {
        format!("{who} tried to draw from an empty library")
    } else {
        format!("{who} drew {}", cards_phrase(take))
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Shuffle the actor's library.
pub(super) fn shuffle(
    state: &mut RoomState,
    actor: SeatId,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let pos = require_seat(state, actor)?;
    let mut library = std::mem::take(&mut state.seats[pos].library);
    rng.shuffle(&mut library);
    state.seats[pos].library = library;
    state.seats[pos].peeked.clear();
    changes.seats.insert(actor);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} shuffled their library"),
    );

    Ok(())
}

/// Hand back into the library, shuffle, redraw `hand_size`.
pub(super) fn mulligan(
    state: &mut RoomState,
    actor: SeatId,
    hand_size: u32,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if hand_size > MAX_HAND_SIZE {
        return Err(ActionError::Invalid("that hand is too big"));
    }
    let pos = require_seat(state, actor)?;
    let old: Vec<CardId> = std::mem::take(&mut state.seats[pos].hand);
    for id in &old {
        if let Some(card) = state.cards.get_mut(id) {
            card.zone = Zone::Library;
            card.revealed = false;
        }
        changes.cards.insert(*id);
    }
    let mut library = std::mem::take(&mut state.seats[pos].library);
    library.extend_from_slice(&old);
    rng.shuffle(&mut library);
    let take = (hand_size as usize).min(library.len());
    let hand: Vec<CardId> = library.drain(0..take).collect();
    for id in &hand {
        if let Some(card) = state.cards.get_mut(id) {
            card.zone = Zone::Hand;
        }
        changes.cards.insert(*id);
    }
    state.seats[pos].library = library;
    state.seats[pos].hand = hand;
    state.seats[pos].peeked.clear();
    changes.seats.insert(actor);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} mulliganed to {}", cards_phrase(take)),
    );

    Ok(())
}

/// Move a card the actor controls and can see.
#[allow(clippy::too_many_arguments)]
pub(super) fn move_card(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    zone: Zone,
    placement: Option<Placement>,
    x: Option<f32>,
    y: Option<f32>,
    face_down: Option<bool>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    // A library card is not addressable here: the actor was never shown it, so it
    // reads as unknown (`move_library_card` is the peek-driven door).
    controlled(state, card, actor)?;
    move_card_core(
        state, actor, card, zone, placement, x, y, face_down, rng, now, changes,
    );

    Ok(())
}

/// Move a card a peek showed the actor, out of their own library. A card the actor was
/// *not* shown — including every card in another seat's library — is `NoSuchCard`,
/// indistinguishable from an id that never existed, so a client cannot tutor from, or
/// probe, a library it has not read.
#[allow(clippy::too_many_arguments)]
pub(super) fn move_library_card(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    zone: Zone,
    placement: Option<Placement>,
    x: Option<f32>,
    y: Option<f32>,
    face_down: Option<bool>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let instance = state.cards.get(&card).ok_or(ActionError::NoSuchCard)?;
    if instance.zone != Zone::Library {
        return Err(ActionError::WrongZone);
    }
    // Someone else's library is as unreadable as an id that never existed — answering
    // `NotYourCard` here would make a guessed id an existence oracle over a hidden zone —
    // and so is a card of the actor's own that no peek has shown them.
    if instance.owner != actor || !was_peeked(state, actor, card) {
        return Err(ActionError::NoSuchCard);
    }
    move_card_core(
        state, actor, card, zone, placement, x, y, face_down, rng, now, changes,
    );

    Ok(())
}

/// Put the cards a peek showed back on top in the given order (the tail of a scry). Every
/// id must be one this seat was shown, or it reads as `NoSuchCard` — the order of a library
/// nobody looked at is not something a client may rearrange, or learn by trying.
pub(super) fn reorder_top(
    state: &mut RoomState,
    actor: SeatId,
    cards: Vec<CardId>,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if cards.is_empty() {
        return Err(ActionError::Invalid("no cards given"));
    }
    let pos = require_seat(state, actor)?;
    let unique: BTreeSet<CardId> = cards.iter().copied().collect();
    if unique.len() != cards.len() {
        return Err(ActionError::Invalid("those cards repeat"));
    }
    if cards.iter().any(|id| !was_peeked(state, actor, *id)) {
        return Err(ActionError::NoSuchCard);
    }
    let library = &state.seats[pos].library;
    if cards.len() > library.len() {
        return Err(ActionError::Invalid(
            "that is more cards than the library has",
        ));
    }
    let top: BTreeSet<CardId> = library[0..cards.len()].iter().copied().collect();
    if top != unique {
        return Err(ActionError::Invalid(
            "those aren't the cards on top of the library",
        ));
    }
    let n = cards.len();
    state.seats[pos].library[0..n].copy_from_slice(&cards);
    changes.seats.insert(actor);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!(
            "{who} rearranged the top {} of their library",
            cards_phrase(n)
        ),
    );

    Ok(())
}

/// Put cards a peek showed the actor on the bottom of their library in a random order — "the
/// rest on the bottom in a random order". Every id must be one this seat was shown and still
/// in its library, or it reads as `NoSuchCard`, exactly as `reorder_top` does; unlike there,
/// they need not be the top-most cards. The order is drawn here with the engine's RNG, so the
/// client neither chooses nor learns it: the moved ids drop out of the peek, the rest of it
/// survives (cards below a moved one shift up, but they keep the relative order the actor was
/// shown, and the actor chose the move, so nothing it was not shown becomes addressable), and
/// the log names only a count.
pub(super) fn bottom_random(
    state: &mut RoomState,
    actor: SeatId,
    cards: Vec<CardId>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if cards.is_empty() {
        return Err(ActionError::Invalid("no cards given"));
    }
    let pos = require_seat(state, actor)?;
    let unique: BTreeSet<CardId> = cards.iter().copied().collect();
    if unique.len() != cards.len() {
        return Err(ActionError::Invalid("those cards repeat"));
    }
    // `peeked` only ever holds ids that are still in this seat's own library (a card leaving
    // it is forgotten), but check the library too so the rule does not lean on that alone.
    let seat = &state.seats[pos];
    if cards
        .iter()
        .any(|id| !was_peeked(state, actor, *id) || !seat.library.contains(id))
    {
        return Err(ActionError::NoSuchCard);
    }
    let mut moved = cards;
    rng.shuffle(&mut moved);
    let seat = &mut state.seats[pos];
    seat.library.retain(|id| !unique.contains(id));
    seat.library.extend_from_slice(&moved);
    seat.peeked.retain(|id| !unique.contains(id));
    changes.seats.insert(actor);
    let n = moved.len();
    let text = if n == 1 {
        format!("{who} put 1 card on the bottom of their library")
    } else {
        format!(
            "{who} put {} on the bottom of their library in a random order",
            cards_phrase(n)
        )
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Look at the top `n` cards — answered privately, and logged only as a count.
pub(super) fn look_top(
    state: &mut RoomState,
    actor: SeatId,
    n: u32,
    now: DateTime<Utc>,
) -> Result<Peek, ActionError> {
    let who = seat_name(state, actor);
    if n == 0 || n > MAX_DRAW {
        return Err(ActionError::Invalid("look at between 1 and 30 cards"));
    }
    let pos = require_seat(state, actor)?;
    let take = (n as usize).min(state.seats[pos].library.len());
    let ids: Vec<CardId> = state.seats[pos].library[0..take].to_vec();
    let cards = ids
        .iter()
        .filter_map(|id| state.cards.get(id))
        .map(full_card_view)
        .collect();
    set_peeked(state, actor, ids);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!(
            "{who} looked at the top {} of their library",
            cards_phrase(take)
        ),
    );
    Ok(Peek {
        cards,
        kind: PeekKind::LookTop,
    })
}

/// Read the whole library in order — answered privately.
pub(super) fn search_library(
    state: &mut RoomState,
    actor: SeatId,
    now: DateTime<Utc>,
) -> Result<Peek, ActionError> {
    let who = seat_name(state, actor);
    let pos = require_seat(state, actor)?;
    let ids: Vec<CardId> = state.seats[pos].library.clone();
    let cards = ids
        .iter()
        .filter_map(|id| state.cards.get(id))
        .map(full_card_view)
        .collect();
    // A search shows the whole library, so every card in it is addressable until the
    // order changes.
    set_peeked(state, actor, ids);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} searched their library"),
    );
    Ok(Peek {
        cards,
        kind: PeekKind::SearchLibrary,
    })
}

/// The shared body of `move_card` / `move_library_card`, after the caller has established
/// that `id` exists and the actor may move it.
///
/// **Face down.** `face_down: true` is honoured onto the battlefield (the controller-sees
/// rule) and into **exile**: the card lands in its owner's exile face down with the actor as
/// its `visible_to` seat (the one seat that may look). An exile → exile move of a card that
/// is already face down keeps it face down and keeps its `visible_to` unless `face_down:
/// false` turns it up. Every other move clears both — a graveyard has no face-down state.
///
/// **Re-mint.** A card gets a fresh id in two directions, so no stable id ties a face-down
/// card to the card it is:
/// - going face down (battlefield or exile) out of a library or an unrevealed hand — the
///   table may have seen this instance under its old id before (a public card bounced to hand
///   or put back on a library). Only the owner's view could hold the old id (`seen_by:
///   Some(owner)`). A card coming from a public zone, or a revealed hand card, keeps its id —
///   the table watched it go down.
/// - a face-down card (exile or battlefield) going back into a hand or library — every seat
///   saw its scrubbed id, and the card played face up later under that id would say which
///   face-down card it was. Every view held the old id (`seen_by: None`); the new one is
///   visible only where `card_view` says (its owner's hand; nobody in a library).
///
/// The old id goes out of the peek and into `Changes::reminted` — never `Changes::removed`,
/// which every viewer gets — and the new one into `Changes::cards`.
#[allow(clippy::too_many_arguments)]
fn move_card_core(
    state: &mut RoomState,
    actor: SeatId,
    id: CardId,
    to: Zone,
    placement: Option<Placement>,
    x: Option<f32>,
    y: Option<f32>,
    face_down: Option<bool>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) {
    let Some(card) = state.cards.get(&id) else {
        return;
    };
    let from = card.zone;
    let holder = holder_of(card);
    let owner = card.owner;
    let was_face_down = card.face_down;
    let was_revealed = card.revealed;
    let old_visible_to = card.visible_to;
    let is_token = card.def.is_token;
    let name = card.def.name.clone();
    let who = seat_name(state, actor);

    let face_down_onto_battlefield = to == Zone::Battlefield && face_down == Some(true);
    // Into exile face down: asked for, or an exile → exile re-order of a card that already
    // is (unless the move turns it face up).
    let reorder_face_down = from == Zone::Exile && was_face_down && face_down != Some(false);
    let face_down_into_exile = to == Zone::Exile && (face_down == Some(true) || reorder_face_down);
    let going_face_down = face_down_onto_battlefield || face_down_into_exile;
    // The one seat that may look at it in exile: kept on a re-order, else the actor.
    let visible_to = if !face_down_into_exile {
        None
    } else if reorder_face_down {
        old_visible_to
    } else {
        Some(actor)
    };
    let hidden_source = from == Zone::Library || (from == Zone::Hand && !was_revealed);
    let hidden_destination = matches!(to, Zone::Hand | Zone::Library);
    // Whose view could hold the old id: the owner's alone for a hidden source, everyone's for
    // a face-down card (its id was on every table, scrubbed).
    let remint_seen_by = if going_face_down && hidden_source {
        Some(Some(owner))
    } else if was_face_down
        && matches!(from, Zone::Exile | Zone::Battlefield)
        && hidden_destination
    {
        Some(None)
    } else {
        None
    };

    let label = move_label(&name, from, to, was_face_down, going_face_down);
    let text = if face_down_into_exile {
        format!("{who} moved {label} to the {} face down", zone_label(to))
    } else {
        format!("{who} moved {label} to the {}", zone_label(to))
    };

    // Only the battlefield is the *controller's*: every other zone belongs to the card's
    // owner, so a borrowed permanent goes to its owner's graveyard and the loan ends there.
    let destination = if to == Zone::Battlefield {
        actor
    } else {
        owner
    };

    remove_from_zone(state, holder, from, id);
    changes.seats.insert(holder);
    changes.seats.insert(destination);

    if from == Zone::Battlefield {
        // Whatever was strapped to this card stays where it is, unattached.
        let attached: Vec<CardId> = state
            .cards
            .values()
            .filter(|c| c.attached_to == Some(id))
            .map(|c| c.id)
            .collect();
        for other in attached {
            if let Some(card) = state.cards.get_mut(&other) {
                card.attached_to = None;
            }
            changes.cards.insert(other);
        }
    }

    let leaving_battlefield = from == Zone::Battlefield && to != Zone::Battlefield;
    if leaving_battlefield && is_token {
        state.cards.remove(&id);
        changes.removed.insert(id);
        push_log(state, now, LogKind::Action, Some(actor), text);
        return;
    }

    let touching_battlefield = from == Zone::Battlefield || to == Zone::Battlefield;
    if let Some(card) = state.cards.get_mut(&id) {
        card.zone = to;
        card.controller = destination;
        card.revealed = false;
        if touching_battlefield {
            card.tapped = false;
            card.attached_to = None;
            card.face_index = 0;
        }
        if going_face_down {
            card.face_index = 0;
        }
        // Face down only where it was asked for (or kept, an exile re-order); every other
        // move — off the battlefield, out of exile, into a graveyard — lands it face up.
        card.face_down = going_face_down;
        card.visible_to = visible_to;
        if leaving_battlefield {
            card.counters.clear();
        }
    }
    if to == Zone::Battlefield {
        // No position at all (the menu's "Play", an assistant's move): the auto-layout files
        // it into its type's row beside what is there — read off the face the table sees, so
        // a face-down card takes the creature row whatever it is. One coordinate given keeps
        // the other at the centre, as before.
        let (x, y) = match (x, y) {
            (None, None) => {
                let row = state
                    .cards
                    .get(&id)
                    .map_or(Row::Other, |c| row_for(&c.def, c.face_index, c.face_down));
                auto_slot(state, destination, row, Some(id))
            }
            (x, y) => (clamp01(x.unwrap_or(0.5)), clamp01(y.unwrap_or(0.5))),
        };
        if let Some(card) = state.cards.get_mut(&id) {
            card.x = x;
            card.y = y;
        }
    }

    // The peek is only good while the order it showed holds: a card that left the library
    // is addressable the ordinary way now, and a card put *into* one from another zone
    // invalidates the rest. A peeked card moved *within* the library (only
    // `move_library_card` reaches here from the library, so owner == actor == destination)
    // drops out alone. Absolute positions shift (the cards below it move up), but the rest of
    // the peek keeps the relative order the actor was shown, and the actor chose the move, so
    // nothing it was not shown becomes addressable; `reorder_top` still requires its cards to
    // be the current top n. Done on the id the peek knew, before any re-mint.
    if from == Zone::Library {
        forget_peeked(state, owner, id);
    }

    // A hidden card going face down, or a face-down card going back into hiding, sheds the
    // id the table may once have seen it under. Nothing else names the old id: a face-down
    // card has nothing attached to it (attachments are detached on leaving the battlefield),
    // and the peek forgot it above (a library destination clears the peek below).
    let id = if let Some(seen_by) = remint_seen_by {
        let fresh = rng.card_id(&state.cards);
        if let Some(mut card) = state.cards.remove(&id) {
            card.id = fresh;
            state.cards.insert(fresh, card);
        }
        changes.reminted.push(Remint {
            old: id,
            new: fresh,
            seen_by,
        });
        fresh
    } else {
        id
    };

    if let Some(pos) = seat_pos(state, destination) {
        let list = zone_vec_mut(&mut state.seats[pos], to);
        match to {
            Zone::Hand | Zone::Battlefield => list.push(id),
            _ => match placement.unwrap_or(Placement::Top) {
                Placement::Top => list.insert(0, id),
                Placement::Bottom => list.push(id),
            },
        }
    }
    if to == Zone::Library && from != Zone::Library {
        clear_peeked(state, destination);
    }
    changes.cards.insert(id);
    push_log(state, now, LogKind::Action, Some(actor), text);
}
