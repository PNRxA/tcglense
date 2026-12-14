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
//! Every path that changes a card's zone (`move_card_core`, `draw`, `mulligan`) clears its
//! counters — a card only ever carries the counters of the zone it is in.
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
    seat_name, seat_pos, set_peeked, unseen_sideboard, was_peeked, zone_vec_mut,
};
use crate::play::engine::{ActionError, Changes};
use crate::play::rng::PlayRng;
use crate::play::types::{
    CardId, CardInstance, LogKind, MAX_DRAW, MAX_HAND_SIZE, Peek, PeekKind, Placement, RoomState,
    SeatId, Zone,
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
            // A zone change makes a new object (CR 400.7); a library card carries none anyway.
            card.counters.clear();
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
            card.counters.clear();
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
            card.counters.clear();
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
///
/// `face` picks the face a card enters the battlefield showing (a modal double-faced card
/// played as its back). It is honoured only where it means something — the battlefield,
/// face up — and ignored elsewhere, as `face_down` is off the battlefield and `placement`
/// on it; where it is honoured it must name one of the card's faces (`def.faces`, the same
/// list `toggle_face` flips through: a second face exists iff `faces.len() > 1`), or the
/// move is refused before anything changes.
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
    face: Option<u8>,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    // A library card is not addressable here: the actor was never shown it, so it
    // reads as unknown (`move_library_card` is the peek-driven door) — and so is another
    // seat's sideboard card.
    let instance = controlled(state, card, actor)?;
    may_enter(instance, actor, zone)?;
    // Only the battlefield, face up, honours `face` — a move into the sideboard (or any other
    // zone) ignores it and lands on face 0 like every zone reset.
    let face = if zone == Zone::Battlefield && face_down != Some(true) {
        match face {
            Some(index) if usize::from(index) >= instance.def.faces.len() => {
                return Err(ActionError::Invalid("that card has no such face"));
            }
            face => face,
        }
    } else {
        None
    };
    move_card_core(
        state, actor, card, zone, placement, x, y, face_down, face, now, changes,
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
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let instance = state.cards.get(&card).ok_or(ActionError::NoSuchCard)?;
    // Another seat's sideboard is as unreadable as an id that never existed — before the zone
    // check, which would otherwise confirm the id is there.
    if unseen_sideboard(instance, actor) {
        return Err(ActionError::NoSuchCard);
    }
    if instance.zone != Zone::Library {
        return Err(ActionError::WrongZone);
    }
    // Someone else's library is as unreadable as an id that never existed — answering
    // `NotYourCard` here would make a guessed id an existence oracle over a hidden zone —
    // and so is a card of the actor's own that no peek has shown them.
    if instance.owner != actor || !was_peeked(state, actor, card) {
        return Err(ActionError::NoSuchCard);
    }
    may_enter(instance, actor, zone)?;
    move_card_core(
        state, actor, card, zone, placement, x, y, face_down, None, now, changes,
    );

    Ok(())
}

/// Whether `card` may be moved by `actor` into `to`. Only the sideboard is restricted: it
/// holds the cards a seat brought from outside the game, so only a card the actor **owns**
/// may go there (a borrowed permanent goes home to its owner's zones, never into the
/// borrower's sideboard — and the owner's sideboard is not the borrower's to fill), and never
/// a token, which would cease to exist rather than wait outside the game.
fn may_enter(card: &CardInstance, actor: SeatId, to: Zone) -> Result<(), ActionError> {
    if to != Zone::Sideboard {
        return Ok(());
    }
    if card.def.is_token {
        return Err(ActionError::NotSideboardable(
            "a token can't go to a sideboard",
        ));
    }
    if card.owner != actor {
        return Err(ActionError::NotSideboardable(
            "only a card you own can go to your sideboard",
        ));
    }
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
/// that `id` exists and the actor may move it (and, for `face`, that it is one of the card's
/// faces and the move is onto the battlefield face up — `None` otherwise).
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
    face: Option<u8>,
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
    let is_token = card.def.is_token;
    let name = card.def.name.clone();
    let who = seat_name(state, actor);

    let going_face_down = to == Zone::Battlefield && face_down == Some(true);
    let label = move_label(&name, from, to, was_face_down, going_face_down);
    // Entering face up on another face: the card is public on arrival (`move_label` named
    // it), so the face it shows is too.
    let back_face = face
        .filter(|index| *index > 0 && label == name)
        .and_then(|index| card.def.faces.get(usize::from(index)))
        .map(|f| f.name.clone());
    let text = match back_face {
        Some(face_name) => format!(
            "{who} moved {label} to the {} as {face_name}",
            zone_label(to)
        ),
        None => format!("{who} moved {label} to the {}", zone_label(to)),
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
            card.face_index = if to == Zone::Battlefield {
                face.unwrap_or(0)
            } else {
                0
            };
            card.face_down = going_face_down;
        }
        // Every zone change clears the card's counters, not only leaving the battlefield
        // (CR 400.7: a card that changes zones is a new object) — a suspended card gets its
        // time counters after it lands in exile and loses them when it is cast. A move within
        // one zone (a graveyard reordered) keeps them; `commander_casts` is not a counter and
        // always survives.
        if from != to {
            card.counters.clear();
        }
        // Nothing turns a card over inside a sideboard (`toggle_face` refuses it there), so
        // it waits on its front face — a card flipped in hand doesn't arrive stuck on its back.
        if to == Zone::Sideboard {
            card.face_index = 0;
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

    if let Some(pos) = seat_pos(state, destination) {
        let list = zone_vec_mut(&mut state.seats[pos], to);
        match to {
            // A sideboard keeps the order cards arrive in, like a hand.
            Zone::Hand | Zone::Battlefield | Zone::Sideboard => list.push(id),
            _ => match placement.unwrap_or(Placement::Top) {
                Placement::Top => list.insert(0, id),
                Placement::Bottom => list.push(id),
            },
        }
    }
    // The peek is only good while the order it showed holds: a card that left the library
    // is addressable the ordinary way now, and a card put *into* one from another zone
    // invalidates the rest. A peeked card moved *within* the library (only
    // `move_library_card` reaches here from the library, so owner == actor == destination)
    // drops out alone. Absolute positions shift (the cards below it move up), but the rest of
    // the peek keeps the relative order the actor was shown, and the actor chose the move, so
    // nothing it was not shown becomes addressable; `reorder_top` still requires its cards to
    // be the current top n.
    if from == Zone::Library {
        forget_peeked(state, owner, id);
    }
    if to == Zone::Library && from != Zone::Library {
        clear_peeked(state, destination);
    }
    changes.cards.insert(id);
    push_log(state, now, LogKind::Action, Some(actor), text);
}
