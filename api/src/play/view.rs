//! What one viewer may see. The only place hidden information is filtered — the engine and
//! the persisted state hold everything in the clear, and the socket layer never sends a
//! `RoomState`, only what these functions return.
//!
//! Visibility rules:
//! - **Library**: never visible to anyone (a count). A `look_top` / `search_library` answer
//!   is a one-off [`Peek`](crate::play::types::Peek), not a change in visibility.
//! - **Hand**: the owner sees ids + cards; everyone else sees a count, plus any card the
//!   owner `revealed` to the table, plus — for a seat, never a spectator — any card the owner
//!   showed to *that seat* with `show_hand` (`CardInstance::shown_to`). Those cards then
//!   appear in `SeatSnapshot::hand` for that viewer too, in hand order. A card's `shown_to`
//!   reaches its owner whole and anyone else filtered to their own seat (`[me]` or `[]`), so a
//!   client can tell "shown to you privately" from "revealed to the table" and nobody learns
//!   who *else* was shown it. Both flags end when the card leaves the hand
//!   (`engine::table::conceal`), and neither covers a card drawn later.
//! - A changed card a viewer may not see goes into that viewer's patch `removed` — the same
//!   whether it went hidden (unshown, left a hand for the library) or was never visible to
//!   them (a draw). The one exception is a private show (`Changes::private_show`, from
//!   `show_hand`): only the seat it names gets an unseen card in `removed` (it was just
//!   unshown to it); every other viewer gets nothing about those cards, not even their ids,
//!   so nobody but the target learns *which* cards were shown.
//! - Ids are random per room but **stable for a card's life on the table**: a viewer who has
//!   once seen a card (a public zone, a reveal, a show) can recognise its id later — when it
//!   lands in their `removed` on going back to the library, or stays the same face down. See
//!   `docs/tradeoffs.md` (re-keying a card as it goes hidden is the fix, not done).
//! - **Battlefield / graveyard / exile / command**: public — except a `face_down`
//!   battlefield card, which its controller sees whole and everyone else sees as an id with
//!   `def: None`, no `face_index` and no `power_toughness` (its `counters` stay: they are
//!   public on a face-down permanent in paper too).
//! - A spectator (`viewer == None`) sees what "everyone else" sees.

use crate::play::engine::Changes;
use crate::play::types::{
    CardId, CardInstance, CardView, Patch, RoomState, SNAPSHOT_LOG, SeatId, SeatSnapshot,
    SeatState, Snapshot, Zone,
};

/// The card in the clear — every field, `def` and the whole `shown_to` included. Used for
/// the private `peek` answers (library cards, shown to their owner — `shown_to` is always
/// empty there) and, through [`card_view`], which filters `shown_to` for anyone but the owner.
pub fn full_card_view(card: &CardInstance) -> CardView {
    CardView {
        id: card.id,
        def: Some(card.def.clone()),
        owner: card.owner,
        controller: card.controller,
        zone: card.zone,
        tapped: card.tapped,
        face_down: card.face_down,
        face_index: card.face_index,
        revealed: card.revealed,
        shown_to: card.shown_to.clone(),
        counters: card.counters.clone(),
        x: card.x,
        y: card.y,
        attached_to: card.attached_to,
        power_toughness: card.power_toughness.clone(),
    }
}

/// The card as `viewer` sees it; `None` when the viewer may not know it is there at all
/// (in a library, or in someone else's hand and neither revealed nor shown to the viewer).
///
/// A face-down permanent someone else controls keeps only what a sleeve face-down on a real
/// table shows: it loses its `def`, its `face_index` (0 — which face is up is part of what
/// the card *is*, and a 1 would say "this is a double-faced card") and its
/// `power_toughness` (a printed 3/3 on a morph is a tell). Its `counters` stay: counters
/// sit on top of the card in paper and everyone can count them.
pub fn card_view(card: &CardInstance, viewer: Option<SeatId>) -> Option<CardView> {
    let mut view = match card.zone {
        // A library is a count to everyone, its owner included — the order is the secret.
        Zone::Library => return None,
        Zone::Hand => {
            if hand_card_visible(card, viewer) {
                full_card_view(card)
            } else {
                return None;
            }
        }
        Zone::Battlefield if card.face_down && viewer != Some(card.controller) => {
            let mut view = full_card_view(card);
            view.def = None;
            view.face_index = 0;
            view.power_toughness = None;
            view
        }
        _ => full_card_view(card),
    };
    // Who else a hand card was shown to is the owner's business: anyone else learns at most
    // that it was shown to *them*. (Outside a hand the list is always empty — `conceal` — but
    // it is filtered on every branch so that never has to be relied on.)
    if viewer != Some(card.owner) {
        view.shown_to.retain(|seat| Some(*seat) == viewer);
    }
    Some(view)
}

/// May `viewer` see this hand card? Its owner, everyone once it is `revealed`, and exactly the
/// seats in its `shown_to` (never a spectator).
fn hand_card_visible(card: &CardInstance, viewer: Option<SeatId>) -> bool {
    viewer == Some(card.owner)
        || card.revealed
        || viewer.is_some_and(|seat| card.shown_to.contains(&seat))
}

/// One seat as `viewer` sees it (see the module docs for `hand`).
///
/// The room is a parameter because `revealed` / `shown_to` live on the card instances, not
/// on the seat: for a non-owner viewer the hand lists exactly the cards this seat has revealed
/// or shown to that viewer.
pub fn seat_snapshot(state: &RoomState, seat: &SeatState, viewer: Option<SeatId>) -> SeatSnapshot {
    let hand = if viewer == Some(seat.id) {
        seat.hand.clone()
    } else {
        seat.hand
            .iter()
            .copied()
            .filter(|id| {
                state
                    .cards
                    .get(id)
                    .is_some_and(|c| hand_card_visible(c, viewer))
            })
            .collect()
    };
    SeatSnapshot {
        id: seat.id,
        seat_index: seat.seat_index,
        name: seat.name.clone(),
        is_host: seat.is_host,
        is_assistant: seat.is_assistant,
        deck_name: seat.deck_name.clone(),
        life: seat.life,
        counters: seat.counters.clone(),
        commander_damage: seat.commander_damage.clone(),
        out: seat.out,
        connected: seat.connections > 0,
        library_count: seat.library.len() as u32,
        hand_count: seat.hand.len() as u32,
        hand: Some(hand),
        battlefield: seat.battlefield.clone(),
        graveyard: seat.graveyard.clone(),
        exile: seat.exile.clone(),
        command: seat.command.clone(),
    }
}

/// Seats in table order (`seat_index`, then id as the tie-break).
fn ordered_seats(state: &RoomState) -> Vec<&SeatState> {
    let mut seats: Vec<&SeatState> = state.seats.iter().collect();
    seats.sort_by_key(|s| (s.seat_index, s.id));
    seats
}

/// The whole table for `viewer`: every seat, every visible card, the last
/// `SNAPSHOT_LOG` log entries.
pub fn snapshot_for(state: &RoomState, viewer: Option<SeatId>) -> Snapshot {
    let seats = ordered_seats(state)
        .into_iter()
        .map(|seat| seat_snapshot(state, seat, viewer))
        .collect();
    let cards = state
        .cards
        .values()
        .filter_map(|card| card_view(card, viewer))
        .collect();
    let from = state.log.len().saturating_sub(SNAPSHOT_LOG);
    Snapshot {
        version: state.version,
        status: state.status,
        format: state.format.clone(),
        starting_life: state.starting_life,
        viewer_seat: viewer,
        seats,
        cards,
        turn: state.turn,
        log: state.log[from..].to_vec(),
        winner: state.winner,
    }
}

/// The delta `changes` produced, as `viewer` sees it: every changed seat in full, every
/// changed card that is visible, every changed-but-not-visible or removed card in
/// `removed` (a private show's unseen cards only for the seat it names — module docs), the
/// log entries from `changes.log_from`.
pub fn patch_for(state: &RoomState, changes: &Changes, viewer: Option<SeatId>) -> Patch {
    let seats = ordered_seats(state)
        .into_iter()
        .filter(|seat| changes.seats.contains(&seat.id))
        .map(|seat| seat_snapshot(state, seat, viewer))
        .collect();

    let mut cards = Vec::new();
    let mut removed: Vec<CardId> = changes.removed.iter().copied().collect();
    for id in &changes.cards {
        match state.cards.get(id) {
            // A card that changed into a zone this viewer can't see reads the same as one
            // that left the table: drop it from their local map.
            Some(card) => match card_view(card, viewer) {
                Some(view) => cards.push(view),
                // A private show (`show_hand`): only the named seat can have held the card (it
                // just lost it on an unshow). Anyone else never saw it, and its id in their
                // `removed` would say which hand card was shown — so they hear nothing.
                None if changes
                    .private_show
                    .is_some_and(|seat| viewer != Some(seat)) => {}
                None => removed.push(*id),
            },
            None => removed.push(*id),
        }
    }
    removed.sort_unstable();
    removed.dedup();

    let from = changes.log_from.min(state.log.len());
    Patch {
        version: state.version,
        status: state.status,
        seats,
        cards,
        removed,
        turn: state.turn,
        log: state.log[from..].to_vec(),
        winner: state.winner,
    }
}
