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
//! [`relocate`] is the **one**, log-free move body: `move_card`, `move_library_card`, each
//! card of a `move_cards` batch (`engine::batch`) and `move_from_library` all go through it,
//! and each action writes its own one log line.
//!
//! The peek lasts while the order it showed holds: a shuffle, a mulligan, a draw or a card
//! entering the library from another zone clears it; a peeked card that leaves the library,
//! is moved within it or is bottomed at random drops out of it alone.
//!
//! Every randomisation re-mints the ids it randomises (`library::remint`): `shuffle`,
//! `mulligan` and `redraw_hand` the whole library, `bottom_random` the cards it moves — so no id the table
//! knew (a shown top, a hand, a public card put into the library) survives into the new
//! order. The move body re-mints through the same [`Remint`] record in the two face-down
//! directions ([`relocate`]): a card going face down out of a hidden zone, and a face-down
//! card going back into one.
//!
//! **Face down** is decided in one place, [`going_face_down`]: onto the battlefield (the
//! controller-sees rule) or into **exile** — where the card lands in its owner's exile with
//! one `visible_to` seat that may look at it (the actor of a move that showed it the card;
//! nobody after a no-look `move_from_library`).

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::play::engine::layout::{Row, auto_slot, row_for};
use crate::play::engine::library::{rekey, remint};
use crate::play::engine::log::{
    cards_phrase, library_position_phrase, move_label, push_log, zone_label,
};
use crate::play::engine::table::{
    clamp01, clear_peeked, conceal, controlled, forget_peeked, holder_of, remove_from_zone,
    require_seat, seat_name, seat_pos, set_peeked, was_peeked, zone_vec_mut,
};
use crate::play::engine::{ActionError, Changes, HeldBy, Remint};
use crate::play::rng::PlayRng;
use crate::play::types::{
    CardId, CardInstance, LogKind, MAX_DECK_CARDS, MAX_DRAW, MAX_HAND_SIZE, Peek, PeekKind,
    Placement, RoomState, SeatId, Zone,
};
use crate::play::view::{full_card_view, sees_def, shown_library_cards};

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
            // Off the library: nothing to carry, but a card entering a hand starts unshown.
            conceal(card);
            // A zone change makes a new object (CR 400.7); a library card carries none anyway,
            // and arrives on its front face (as every move off the battlefield does, `relocate`).
            card.counters.clear();
            card.face_index = 0;
        }
        changes.cards.insert(*id);
    }
    state.seats[pos].hand.extend_from_slice(&drawn);
    // A draw comes off the top: whatever a peek (or a one-shot reveal) showed is no longer
    // where it was.
    clear_peeked(state, actor);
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
    // Fresh ids first, so no id the table knew survives the shuffle (`library::remint`).
    let ids = state.seats[pos].library.clone();
    remint(state, pos, &ids, rng, changes);
    let mut library = std::mem::take(&mut state.seats[pos].library);
    rng.shuffle(&mut library);
    state.seats[pos].library = library;
    clear_peeked(state, actor);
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
    let take = hand_into_library_and_draw(state, pos, actor, hand_size, rng, changes);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} mulliganed to {}", cards_phrase(take)),
    );

    Ok(())
}

/// Shuffle the hand into the library and draw `n` — [`mulligan`]'s body (re-minted ids and
/// all), worded for what it is ("shuffle your hand into your library, then draw that many")
/// rather than as a mulligan. `n` defaults to the size of the hand it shuffled away, capped
/// at [`MAX_HAND_SIZE`]; an explicit `n` over that cap is refused like a mulligan's. An empty
/// hand is allowed: it is a shuffle and a draw of `n` (zero by default).
pub(super) fn redraw_hand(
    state: &mut RoomState,
    actor: SeatId,
    n: Option<u32>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if n.is_some_and(|n| n > MAX_HAND_SIZE) {
        return Err(ActionError::Invalid("that hand is too big"));
    }
    let pos = require_seat(state, actor)?;
    let held = u32::try_from(state.seats[pos].hand.len()).unwrap_or(u32::MAX);
    let n = n.unwrap_or_else(|| held.min(MAX_HAND_SIZE));
    let take = hand_into_library_and_draw(state, pos, actor, n, rng, changes);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!(
            "{who} shuffled their hand into their library and drew {}",
            cards_phrase(take)
        ),
    );

    Ok(())
}

/// The body [`mulligan`] and [`redraw_hand`] share: the hand goes into the library, the whole
/// merged library is re-minted (`library::remint`, the one [`Remint`] record) and shuffled, `n`
/// come off the top (clamped to what is there), and the peek is forgotten. Answers how many
/// were drawn. Validation is the caller's.
fn hand_into_library_and_draw(
    state: &mut RoomState,
    pos: usize,
    actor: SeatId,
    hand_size: u32,
    rng: &mut PlayRng,
    changes: &mut Changes,
) -> usize {
    let old: Vec<CardId> = std::mem::take(&mut state.seats[pos].hand);
    for id in &old {
        if let Some(card) = state.cards.get_mut(id) {
            card.zone = Zone::Library;
            conceal(card);
            card.counters.clear();
            // A card turned over in hand goes back on its front (and so is drawn on it).
            card.face_index = 0;
        }
        changes.cards.insert(*id);
    }
    state.seats[pos].library.extend_from_slice(&old);
    // The whole merged library gets fresh ids before the redraw, so neither the new hand nor
    // what stays behind can be followed by an id the table knew — the old hand's ids go to
    // every viewer as `removed` (`library::remint`).
    let ids = state.seats[pos].library.clone();
    remint(state, pos, &ids, rng, changes);
    let mut library = std::mem::take(&mut state.seats[pos].library);
    rng.shuffle(&mut library);
    let take = (hand_size as usize).min(library.len());
    let hand: Vec<CardId> = library.drain(0..take).collect();
    for id in &hand {
        if let Some(card) = state.cards.get_mut(id) {
            card.zone = Zone::Hand;
            card.counters.clear();
            card.face_index = 0;
        }
        changes.cards.insert(*id);
    }
    state.seats[pos].library = library;
    state.seats[pos].hand = hand;
    clear_peeked(state, actor);
    changes.seats.insert(actor);
    take
}

/// Move a card the actor controls and can see.
///
/// `face` picks the face a card enters the battlefield showing (a modal double-faced card
/// played as its back). It is honoured only where it means something — the battlefield,
/// face up — and ignored elsewhere, as `face_down` is off the battlefield and `placement`
/// on it; where it is honoured it must name one of the card's faces (`def.faces`, the same
/// list `toggle_face` flips through: a second face exists iff `faces.len() > 1`), or the
/// move is refused before anything changes — but only for a card the actor can read
/// (`view::sees_def`): for one it can't (a face-down card in exile its owner may not look
/// at), `face` is ignored, so accept-or-refuse can't say whether it has a back face.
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
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    check_placement(placement)?;
    let face = check_move(state, actor, card, zone, face_down, face)?;
    move_card_core(
        state, actor, card, zone, placement, x, y, face_down, face, rng, now, changes,
    );

    Ok(())
}

/// Everything `move_card` checks of one card (a `move_cards` batch checks each of its cards
/// with this very function, before any moves): one the actor may move and can see — a library
/// card is not addressable here: the actor was never shown it, so it reads as unknown
/// (`move_library_card` is the peek-driven door) — and so is another seat's sideboard card;
/// a face-down exiled card answers to its owner and its `visible_to` seat (`controlled` →
/// `answers_to`); one that may enter `zone` ([`may_enter`]); and a `face` that names one of
/// its faces. Answers the face to honour: only the battlefield, face up, honours `face` — a
/// move into the sideboard (or any other zone) ignores it and lands on face 0 like every zone
/// reset — and only for a card the actor can read (`view::sees_def`). Reads only this card's
/// own zone, owner, controller, `visible_to` and faces (and the shown library tops, which no
/// move of a non-library card changes) — so a batch may check every card against the state
/// before the first move.
pub(super) fn check_move(
    state: &RoomState,
    actor: SeatId,
    card: CardId,
    zone: Zone,
    face_down: Option<bool>,
    face: Option<u8>,
) -> Result<Option<u8>, ActionError> {
    let instance = controlled(state, card, actor)?;
    may_enter(instance, actor, zone)?;
    let readable = sees_def(instance, Some(actor), &shown_library_cards(state));
    if zone == Zone::Battlefield && face_down != Some(true) && readable {
        match face {
            Some(index) if usize::from(index) >= instance.def.faces.len() => {
                Err(ActionError::Invalid("that card has no such face"))
            }
            face => Ok(face),
        }
    } else {
        Ok(None)
    }
}

/// Move a card a peek showed the actor (or one it shows the table, `view::shown_top`) out
/// of their own library. A card the actor was *not* shown — including every card in another seat's library — is `NoSuchCard`,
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
    check_placement(placement)?;
    let instance = state.cards.get(&card).ok_or(ActionError::NoSuchCard)?;
    // A card the actor does not own is `NoSuchCard` before anything looks at its zone:
    // answering `NotYourCard`, or `WrongZone` for one that is not in a library, would let a
    // guessed or remembered id probe where another seat's cards are — another seat's
    // sideboard and hand included (every card the actor's view lacks is a card it does not own,
    // or one of its own unshown library cards, refused below).
    if instance.owner != actor {
        return Err(ActionError::NoSuchCard);
    }
    // The actor's own card outside the library is public to them (their own sideboard
    // included): say so.
    if instance.zone != Zone::Library {
        return Err(ActionError::WrongZone);
    }
    // And a card of the actor's own library that no peek has shown them is as unreadable as
    // an id that never existed.
    if !was_peeked(state, actor, card) {
        return Err(ActionError::NoSuchCard);
    }
    may_enter(instance, actor, zone)?;
    move_card_core(
        state, actor, card, zone, placement, x, y, face_down, None, rng, now, changes,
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
    // A rearranged top is private again: the table saw the old order, not this one. (The
    // peek keeps them — the actor chose the order.)
    state.seats[pos]
        .revealed_top
        .retain(|id| !unique.contains(id));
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
    // Fresh ids for the moved cards (`library::remint`): a shown one is known to the whole
    // table, and the random order is only random if nobody can follow it by id. Re-minting
    // also drops them from the peek and the one-shot reveal — nor does the table get to see
    // a random order (a fully revealed short library would otherwise show where each went).
    let mut moved = remint(state, pos, &cards, rng, changes);
    rng.shuffle(&mut moved);
    let fresh: BTreeSet<CardId> = moved.iter().copied().collect();
    let seat = &mut state.seats[pos];
    seat.library.retain(|id| !fresh.contains(id));
    seat.library.extend_from_slice(&moved);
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

/// Refuse a placement no zone could honour — `from_top` 0 (the positions are 1-based) or
/// past any deck — before the door touches anything.
pub(super) fn check_placement(placement: Option<Placement>) -> Result<(), ActionError> {
    match placement {
        Some(Placement::FromTop(n)) if n == 0 || n as usize > MAX_DECK_CARDS => Err(
            ActionError::Invalid("a position from the top is between 1 and 400"),
        ),
        _ => Ok(()),
    }
}

/// Whether a move puts the card face down — the **one** place that decides it. Onto the
/// battlefield when asked; into **exile** when asked, or when an already face-down exiled
/// card is moved within exile (a re-order) without `face_down: false` turning it up.
/// Nowhere else: a graveyard, a hand, a library, the command zone and a sideboard have no
/// face-down state, and `face_down` there is ignored.
pub(super) fn going_face_down(
    from: Zone,
    was_face_down: bool,
    to: Zone,
    face_down: Option<bool>,
) -> bool {
    match to {
        Zone::Battlefield => face_down == Some(true),
        Zone::Exile => {
            face_down == Some(true)
                || (from == Zone::Exile && was_face_down && face_down != Some(false))
        }
        Zone::Library | Zone::Hand | Zone::Graveyard | Zone::Command | Zone::Sideboard => false,
    }
}

/// The shared body of `move_card` / `move_library_card`, after the caller has established
/// that `id` exists and the actor may move it (and, for `face`, that it is one of the card's
/// faces and the move is onto the battlefield face up — `None` otherwise): the move
/// ([`relocate`]) and its one log line — also a `move_cards` batch of one, so the two log the
/// same. A card going into a library is logged by where it
/// actually landed — on top, on the bottom, or N-th from the top.
#[allow(clippy::too_many_arguments)]
pub(super) fn move_card_core(
    state: &mut RoomState,
    actor: SeatId,
    id: CardId,
    to: Zone,
    placement: Option<Placement>,
    x: Option<f32>,
    y: Option<f32>,
    face_down: Option<bool>,
    face: Option<u8>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) {
    let Some(card) = state.cards.get(&id) else {
        return;
    };
    let from = card.zone;
    let owner = card.owner;
    let down = going_face_down(from, card.face_down, to, face_down);
    let label = move_label(&card.def.name, from, to, card.face_down, down);
    // Entering face up on another face: the card is public on arrival (`move_label` named
    // it), so the face it shows is too.
    let back_face = face
        .filter(|index| *index > 0 && label == card.def.name)
        .and_then(|index| card.def.faces.get(usize::from(index)))
        .map(|f| f.name.clone());
    let who = seat_name(state, actor);

    // Both doors showed the actor the card (its own, a public one, a peek): a face-down exile
    // arrival makes it the seat that may look.
    let shown = shown_library_cards(state);
    let landed = relocate(
        state, actor, id, to, placement, x, y, face_down, face, true, &shown, rng, changes,
    );
    let text = match (landed, back_face) {
        (Some(index), _) if to == Zone::Library => {
            // A non-battlefield move lands in the owner's library, which is not always the
            // actor's (a borrowed permanent goes home).
            let whose = if owner == actor {
                "their".to_string()
            } else {
                format!("{}'s", seat_name(state, owner))
            };
            let len = seat_pos(state, owner).map_or(0, |pos| state.seats[pos].library.len());
            format!(
                "{who} put {label} {} {whose} library",
                library_position_phrase(index, len)
            )
        }
        (_, Some(face_name)) => format!(
            "{who} moved {label} to the {} as {face_name}",
            zone_label(to)
        ),
        // The log shows it went face down (`label` is "a card").
        _ if down && to == Zone::Exile => {
            format!("{who} moved {label} to the {} face down", zone_label(to))
        }
        _ => format!("{who} moved {label} to the {}", zone_label(to)),
    };
    push_log(state, now, LogKind::Action, Some(actor), text);
}

/// Move one card, without logging: lift it out of whichever seat's list holds it, apply the
/// battlefield resets, delete a token that left the battlefield, detach whatever was strapped
/// to it, put it down at the placement asked for, and keep the peek honest. Answers the index
/// it landed at in an ordered zone (graveyard, exile, library, command), `None` for the hand,
/// the battlefield, the sideboard (unordered: cards keep the order they arrive in, placement
/// ignored) or a deleted token. `face` is the face a card enters the battlefield showing,
/// already validated by the door (`None` = its front; ignored off the battlefield). The caller
/// has established that `id` exists and the actor may move it — and may move it into `to`
/// (`may_enter`) — and logs the move itself (one line per action).
///
/// **Face down** ([`going_face_down`]): onto the battlefield, or into **exile**, where the
/// card lands in its owner's exile face down with one `visible_to` seat — the actor when
/// `looked` (the door showed it the card), nobody otherwise (`move_from_library`'s no-look
/// exile); a re-order within exile keeps whoever it had. Every other move lands face up with
/// `visible_to` cleared.
///
/// **Re-mint** (the one [`Remint`] record `library::remint` uses too), so no stable id ties a
/// face-down card to the card it is, in either direction:
/// - going face down out of a **hidden zone** — a library outside its owner's shown top
///   (`shown`: [`shown_library_cards`] as the action began), an unrevealed hand, a sideboard —
///   whose id the table may have known before (a public card bounced to hand or put back on
///   a library). Its old id is held by the owner alone ([`HeldBy::Seat`]: its hand, its
///   sideboard, its peek) or, for a library card no peek showed, by nobody. A card from a
///   public zone, a revealed hand card or a shown library top keeps its id — the table
///   watched it go down;
/// - a **face-down** card (exile or battlefield) going into a hand, a library or a sideboard —
///   every viewer held its (scrubbed) id ([`HeldBy::Everyone`]), and the card played face up
///   later under that id would say which face-down card it was.
///
/// A hand card shown privately to seats (`shown_to`) and going face down is a hidden source
/// too; those seats held its old id as well, so they are listed under it in
/// `changes.private_to` and hear it in `removed` alongside the owner — no one else does.
///
/// The old id leaves the peek and `changes.cards`; the new one goes into `changes.cards`.
#[allow(clippy::too_many_arguments)]
pub(super) fn relocate(
    state: &mut RoomState,
    actor: SeatId,
    id: CardId,
    to: Zone,
    placement: Option<Placement>,
    x: Option<f32>,
    y: Option<f32>,
    face_down: Option<bool>,
    face: Option<u8>,
    looked: bool,
    shown: &BTreeSet<CardId>,
    rng: &mut PlayRng,
    changes: &mut Changes,
) -> Option<usize> {
    let card = state.cards.get(&id)?;
    let from = card.zone;
    let holder = holder_of(card);
    let owner = card.owner;
    let is_token = card.def.is_token;
    let was_face_down = card.face_down;
    let going_face_down = going_face_down(from, was_face_down, to, face_down);
    let into_exile_face_down = going_face_down && to == Zone::Exile;
    // The one seat that may look at it in exile: kept on a re-order, else the actor if it was
    // shown the card, else nobody.
    let visible_to = if !into_exile_face_down {
        None
    } else if from == Zone::Exile && was_face_down {
        card.visible_to
    } else if looked {
        Some(actor)
    } else {
        None
    };
    let hidden_source = match from {
        Zone::Library => !shown.contains(&id),
        Zone::Hand => !card.revealed,
        Zone::Sideboard => true,
        Zone::Battlefield | Zone::Graveyard | Zone::Exile | Zone::Command => false,
    };
    let hidden_destination = matches!(to, Zone::Hand | Zone::Library | Zone::Sideboard);
    let remint = if going_face_down && hidden_source {
        let peeked = from == Zone::Library
            && seat_pos(state, owner).is_some_and(|pos| state.seats[pos].peeked.contains(&id));
        Some(if from != Zone::Library || peeked {
            HeldBy::Seat(owner)
        } else {
            HeldBy::Nobody
        })
    } else if was_face_down && matches!(from, Zone::Exile | Zone::Battlefield) && hidden_destination
    {
        Some(HeldBy::Everyone)
    } else {
        None
    };
    // A hand card shown privately (`show_hand`) was held by the seats it was shown to as well
    // as by its owner: a re-mint tells them its old id too (`Changes::private_to` under the
    // old id widens `held_by` in `view::patch_for`), and nobody else.
    let shown_privately: BTreeSet<SeatId> = if remint.is_some() && from == Zone::Hand {
        card.shown_to.iter().copied().collect()
    } else {
        BTreeSet::new()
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
        return None;
    }

    let touching_battlefield = from == Zone::Battlefield || to == Zone::Battlefield;
    if let Some(card) = state.cards.get_mut(&id) {
        card.zone = to;
        card.controller = destination;
        // Any move ends a reveal / a show — out of the hand, or even hand → hand (it was
        // picked up and put back: the table saw it go).
        conceal(card);
        if touching_battlefield {
            card.tapped = false;
            card.attached_to = None;
            card.face_index = if to == Zone::Battlefield {
                face.unwrap_or(0)
            } else {
                0
            };
        }
        // Face down only where `going_face_down` says (a battlefield or exile arrival, or an
        // exile re-order that keeps it); every other move lands it face up — a face-down
        // exiled card leaving exile included — and a face-down card shows face 0.
        card.face_down = going_face_down;
        if going_face_down {
            card.face_index = 0;
        }
        card.visible_to = visible_to;
        // Every zone change clears the card's counters, not only leaving the battlefield
        // (CR 400.7: a card that changes zones is a new object) — a suspended card gets its
        // time counters after it lands in exile and loses them when it is cast. A move within
        // one zone (a graveyard reordered) keeps them — except an exile re-order that leaves
        // the card face down: a face-down exiled card carries none (the scrubbed view shows
        // none, and `set_face_down` clears them the same way), so turning one down on the way
        // can't hide counters that reappear when it is turned up. `commander_casts` is not a
        // counter and always survives (a re-mint below moves the whole instance).
        if from != to || into_exile_face_down {
            card.counters.clear();
        }
        // A card changing zones lands on its front face (the battlefield's arrival face is
        // decided above, from `face`): a card flipped in hand to read its back must not show
        // that back in a graveyard, sit on it on a shown library top, be drawn back on it, or
        // wait on it in a sideboard (nothing turns a card over in there). A move within one
        // zone keeps the face it shows.
        if from != to && to != Zone::Battlefield {
            card.face_index = 0;
        }
        // Off the battlefield a card has no position: its last coordinates would follow it
        // into a graveyard, exile, a hand or a library and back out to every viewer
        // (`view::full_card_view` sends `x`/`y` for every visible card) — a fingerprint linking
        // a re-minted face-down permanent to the card it later shows up as. Back to the centre
        // every card starts at (`engine::start_game`).
        if leaving_battlefield {
            card.x = 0.5;
            card.y = 0.5;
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

    // The peek forgets the id it knew, before any re-mint (re-adding it below is the move's
    // own business — `clear_peeked` for a card put into the library).
    if from == Zone::Library {
        forget_peeked(state, owner, id);
    }
    // A hidden card going face down, or a face-down card going back into hiding, sheds the id
    // the table may once have seen it under. Nothing else names the old id: whatever was
    // attached to it was detached above, and the peek forgot it.
    // (The counters were cleared above, by the zone change, before the re-key.)
    let id = match remint.and_then(|held_by| Some((held_by, rekey(state, id, rng)?))) {
        Some((held_by, fresh)) => {
            changes.cards.remove(&id);
            if !shown_privately.is_empty() {
                changes.private_to.insert(id, shown_privately);
            }
            changes.reminted.push(Remint {
                old: id,
                new: fresh,
                held_by,
            });
            fresh
        }
        None => id,
    };

    let mut landed = None;
    if let Some(pos) = seat_pos(state, destination) {
        let list = zone_vec_mut(&mut state.seats[pos], to);
        match to {
            // A sideboard keeps the order cards arrive in, like a hand: no placement applies
            // there (a `from_top` into it is ignored, like `top`/`bottom`).
            Zone::Hand | Zone::Battlefield | Zone::Sideboard => list.push(id),
            Zone::Library | Zone::Graveyard | Zone::Exile | Zone::Command => {
                let at = match placement.unwrap_or(Placement::Top) {
                    Placement::Top => 0,
                    Placement::Bottom => list.len(),
                    // 1-based, clamped to the bottom of a shorter zone (validated ≥ 1 by the
                    // doors; `saturating_sub` keeps a 0 that slipped past them on top).
                    Placement::FromTop(n) => (n as usize).saturating_sub(1).min(list.len()),
                };
                list.insert(at, id);
                landed = Some(at);
            }
        }
    }
    // The peek is only good while the order it showed holds: a card that left the library
    // is addressable the ordinary way now, and a card put *into* one from another zone
    // invalidates the rest. A peeked card moved *within* the library (only
    // `move_library_card` reaches here from the library, so owner == actor == destination)
    // drops out alone. Absolute positions shift (the cards below it move up), but the rest of
    // the peek keeps the relative order the actor was shown, and the actor chose the move, so
    // nothing it was not shown becomes addressable; `reorder_top` still requires its cards to
    // be the current top n. The one-shot reveal of the top follows the same two helpers (the
    // card leaving the library was forgotten above, under the id the peek knew).
    if to == Zone::Library && from != Zone::Library {
        clear_peeked(state, destination);
    }
    changes.cards.insert(id);
    landed
}
