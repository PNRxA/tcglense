//! The small shared lookups every action does over a [`RoomState`]: finding a seat, the
//! table's turn order, which seat's list holds a card, and the ownership check that decides
//! whether the actor may touch it at all.
//!
//! Nothing here mutates anything interesting — it is the vocabulary the reducer's arms are
//! written in, extracted so the ownership rule (`holder_of` + [`controlled`]) has exactly
//! one definition.

use crate::play::engine::{ActionError, Changes};
use crate::play::types::{CardId, CardInstance, RoomState, SeatId, SeatState, Zone};
use crate::play::view::{knows_of, shown_library_cards, shown_top};

pub(super) fn seat_pos(state: &RoomState, seat: SeatId) -> Option<usize> {
    state.seats.iter().position(|s| s.id == seat)
}

pub(super) fn require_seat(state: &RoomState, seat: SeatId) -> Result<usize, ActionError> {
    seat_pos(state, seat).ok_or(ActionError::NoSuchSeat)
}

pub(super) fn require_host(state: &RoomState, seat: SeatId) -> Result<(), ActionError> {
    let pos = require_seat(state, seat)?;
    if state.seats[pos].is_host {
        Ok(())
    } else {
        Err(ActionError::HostOnly)
    }
}

pub(super) fn seat_name(state: &RoomState, seat: SeatId) -> String {
    seat_pos(state, seat)
        .map(|p| state.seats[p].name.clone())
        .unwrap_or_default()
}

/// Seat positions in table order (`seat_index`, then id as the tie-break).
pub(super) fn turn_order(state: &RoomState) -> Vec<usize> {
    let mut order: Vec<usize> = (0..state.seats.len()).collect();
    order.sort_by_key(|i| (state.seats[*i].seat_index, state.seats[*i].id));
    order
}

/// The seat whose zone list holds this card: the controller on the battlefield, the owner
/// everywhere else.
pub(super) fn holder_of(card: &CardInstance) -> SeatId {
    if card.zone == Zone::Battlefield {
        card.controller
    } else {
        card.owner
    }
}

/// Look up a card `actor` controls. A library card is never addressable this way — even one
/// shown on top of a library: the library doors are the peek-driven ones — and a card the
/// actor's view does not hold at all ([`knows_of`]: another seat's unrevealed hand card, any
/// sideboard card but its own) is [`ActionError::NoSuchCard`] **before** any ownership
/// answer, exactly what a made-up id gets. Opponents legitimately remember many hidden ids (a
/// draw puts every drawn id in everyone else's `removed`, a bounced permanent keeps its id),
/// so "`NotYourCard` = still in that hand, `NoSuchCard` = gone" would be an oracle — one that
/// says which hand card was just re-minted face down. Only a card the actor's view holds (a
/// public one, a hand card revealed or shown to it) gets [`ActionError::NotYourCard`].
///
/// The one widening: a **face-down card in exile** answers to its owner *and* to its
/// `visible_to` seat (the one seat that may look at it — a Gonti player may play the card it
/// exiled from an opponent). Every caller that is not about exile insists on its own zone
/// (the battlefield, the hand) after this check, and `toggle_face` refuses a face-down exiled
/// card outright, so the widening reaches only a move, `set_face_down` and `let_look`
/// (`give_control` is battlefield-only; `clone_card` asks `view::sees_def`, not this).
pub(super) fn controlled(
    state: &RoomState,
    id: CardId,
    actor: SeatId,
) -> Result<&CardInstance, ActionError> {
    let card = state.cards.get(&id).ok_or(ActionError::NoSuchCard)?;
    if card.zone == Zone::Library || !knows_of(card, Some(actor), &shown_library_cards(state)) {
        return Err(ActionError::NoSuchCard);
    }
    if !answers_to(card, actor) {
        return Err(ActionError::NotYourCard);
    }
    Ok(card)
}

/// Does this card answer to `actor` — the seat whose zone list holds it ([`holder_of`]), or,
/// for a **face-down card in exile**, its `visible_to` seat too (the one widening; see
/// [`controlled`]). Decided on public facts only: the owner, the controller and `visible_to`
/// ride every view of the card.
pub(super) fn answers_to(card: &CardInstance, actor: SeatId) -> bool {
    let looker = card.zone == Zone::Exile && card.face_down && card.visible_to == Some(actor);
    holder_of(card) == actor || looker
}

/// Look up a card for the card trackers (`counter`, `commander_cast`), which live on cards
/// in the four **public** zones only. The readability rule is the view's
/// ([`knows_of`] — [`sees_def`](crate::play::view::sees_def) with the shown library tops):
/// a card the actor's view does not hold at all (any unshown library card, another seat's
/// unrevealed hand card, another seat's sideboard card) is [`ActionError::NoSuchCard`], like a
/// made-up id; a card it may read in a hidden zone — its own hand or sideboard card, a
/// revealed hand card, a library card shown on top (`reveal_top` / `keep_top_revealed`, its
/// own or another seat's: readable by every seat) — is [`ActionError::WrongZone`]. Who may
/// act on it (controller / owner) is the caller's check.
///
/// A **face-down card in exile** is known of by everyone (it sits in a public zone — the
/// scrubbed view lists it) but is no place a tracker records anything: no counter goes on a
/// card the table can't see, and a cast count would say "this is a commander". It is refused
/// here, before the caller looks at anything about the card (a commander or not, its counters,
/// a no-op), and the answer depends only on who is asking — [`ActionError::WrongZone`] to a
/// seat it [`answers_to`] (its owner, its `visible_to` seat), [`ActionError::NotYourCard`] to
/// everyone else (what a face-up card someone else holds answers) — so the refusal is no
/// oracle over what the card is.
pub(super) fn tracked_card(
    state: &RoomState,
    id: CardId,
    actor: SeatId,
) -> Result<&CardInstance, ActionError> {
    let card = state.cards.get(&id).ok_or(ActionError::NoSuchCard)?;
    if !knows_of(card, Some(actor), &shown_library_cards(state)) {
        return Err(ActionError::NoSuchCard);
    }
    // Exhaustive on purpose — a new zone is decided here.
    match card.zone {
        Zone::Exile if card.face_down => Err(if answers_to(card, actor) {
            ActionError::WrongZone
        } else {
            ActionError::NotYourCard
        }),
        Zone::Battlefield | Zone::Graveyard | Zone::Exile | Zone::Command => Ok(card),
        Zone::Hand | Zone::Library | Zone::Sideboard => Err(ActionError::WrongZone),
    }
}

/// Look up a card any seat may hold, for the actions that reach across the table and insist
/// on a zone themselves (`take_control`, an `attach` target): a card the actor's view does not
/// hold ([`knows_of`] — another seat's unrevealed hand or sideboard card, an unshown library
/// card) is [`ActionError::NoSuchCard`], like a made-up id, **before** the caller's zone
/// answer, which would otherwise say the id exists and roughly where. A card it may read in a
/// hidden zone (a revealed hand card, a shown library top) gets the caller's zone answer.
pub(super) fn known_card(
    state: &RoomState,
    id: CardId,
    actor: SeatId,
) -> Result<&CardInstance, ActionError> {
    let card = state.cards.get(&id).ok_or(ActionError::NoSuchCard)?;
    if !knows_of(card, Some(actor), &shown_library_cards(state)) {
        return Err(ActionError::NoSuchCard);
    }
    Ok(card)
}

// ---------- What a seat has been shown of its own library ----------
//
// A library id is not addressable just because the actor owns it: `MoveLibraryCard`,
// `ReorderTop` and `BottomRandom` reach into a zone nobody may read, so the engine tracks what a peek actually
// showed this seat (`SeatState::peeked`) and refuses anything else as `NoSuchCard` — the
// same answer a made-up id gets, so guessing tells a client nothing. A card the seat shows
// the whole table (`view::shown_top`) it has seen exactly as the table has, so it counts too.
//
// The one-shot `reveal_top` (`SeatState::revealed_top`) lasts exactly as long as a peek of
// the same cards would — it shows an order, and the order is what these helpers guard — so
// it is cleared and trimmed by the *same* helpers and cannot drift from the peek's rule.

/// Record exactly what a peek showed (`look_top` = the top n, `search_library` = all of it).
pub(super) fn set_peeked(state: &mut RoomState, seat: SeatId, ids: Vec<CardId>) {
    if let Some(pos) = seat_pos(state, seat) {
        state.seats[pos].peeked = ids;
    }
}

/// Forget the whole peek — and the one-shot reveal of the top: the order the seat was shown
/// no longer holds (a shuffle, a mulligan, a draw off the top, a card put into the library
/// from another zone). A peeked card moved within the library, or bottomed at random, is
/// dropped alone instead. The standing `keeps_top_revealed` is never cleared here.
pub(super) fn clear_peeked(state: &mut RoomState, seat: SeatId) {
    if let Some(pos) = seat_pos(state, seat) {
        state.seats[pos].peeked.clear();
        state.seats[pos].revealed_top.clear();
    }
}

/// Drop one id from the peek and the one-shot reveal — it has left the library (addressable
/// the ordinary way now), or moved within it to a place the rest of the peek does not vouch
/// for.
pub(super) fn forget_peeked(state: &mut RoomState, seat: SeatId, id: CardId) {
    if let Some(pos) = seat_pos(state, seat) {
        state.seats[pos].peeked.retain(|c| *c != id);
        state.seats[pos].revealed_top.retain(|c| *c != id);
    }
}

/// Was this library card shown to `seat` — by a peek, or because the seat shows it to the
/// whole table (`view::shown_top`)?
pub(super) fn was_peeked(state: &RoomState, seat: SeatId, id: CardId) -> bool {
    seat_pos(state, seat).is_some_and(|pos| {
        let seat = &state.seats[pos];
        seat.peeked.contains(&id) || shown_top(seat).contains(&id)
    })
}

pub(super) fn zone_vec_mut(seat: &mut SeatState, zone: Zone) -> &mut Vec<CardId> {
    match zone {
        Zone::Library => &mut seat.library,
        Zone::Hand => &mut seat.hand,
        Zone::Battlefield => &mut seat.battlefield,
        Zone::Graveyard => &mut seat.graveyard,
        Zone::Exile => &mut seat.exile,
        Zone::Command => &mut seat.command,
        Zone::Sideboard => &mut seat.sideboard,
    }
}

pub(super) fn remove_from_zone(state: &mut RoomState, holder: SeatId, zone: Zone, id: CardId) {
    if let Some(pos) = seat_pos(state, holder) {
        let list = zone_vec_mut(&mut state.seats[pos], zone);
        if let Some(at) = list.iter().position(|c| *c == id) {
            list.remove(at);
        }
    }
}

/// A card leaves a hand: whatever it was shown as there — to the table (`revealed`) or to
/// particular seats (`shown_to`) — ends with it. Every path that takes a card out of a hand
/// calls this, so no path can forget one of the two.
pub(super) fn conceal(card: &mut CardInstance) {
    card.revealed = false;
    card.shown_to.clear();
}

/// Reveal a hand card to the table, or stop revealing it — the one writer of
/// `CardInstance::revealed` besides [`conceal`], shared by `cards::reveal` (one card),
/// `hand::reveal_hand` (the whole hand) and `random::random_from_hand` (cards at random), so a
/// card revealed any of these ways is the same revealed card everywhere (`view::sees_def`).
/// It leaves `shown_to` alone, as every reveal does: a reveal widens a show, it does not end
/// it. Marks the card changed only when the flag actually flips, and answers whether it did.
pub(super) fn set_revealed(
    state: &mut RoomState,
    id: CardId,
    revealed: bool,
    changes: &mut Changes,
) -> bool {
    match state.cards.get_mut(&id) {
        Some(card) if card.zone == Zone::Hand && card.revealed != revealed => {
            card.revealed = revealed;
            changes.cards.insert(id);
            true
        }
        _ => false,
    }
}

pub(super) fn clamp01(v: f32) -> f32 {
    if v.is_nan() { 0.5 } else { v.clamp(0.0, 1.0) }
}
