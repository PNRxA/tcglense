//! What one viewer may see. The only place hidden information is filtered — the engine and
//! the persisted state hold everything in the clear, and the socket layer never sends a
//! `RoomState`, only what these functions return.
//!
//! Visibility rules:
//! - **Library**: a count to everyone, its owner included. A `look_top` / `search_library`
//!   answer is a one-off [`Peek`](crate::play::types::Peek), not a change in visibility.
//!   The one exception is the seat's **shown top** ([`shown_top`]: a `reveal_top`, or the
//!   top card while it plays with it revealed) — those cards are full views with
//!   `zone: library` and `revealed: true` for **every** viewer alike, listed top first in
//!   `SeatSnapshot::library_top`; no library card outside that prefix is ever shown, whatever
//!   `SeatState::revealed_top` holds.
//!   A shown card carries no counters (every zone change clears them, so no library card has
//!   any) and shows its `commander_casts` (a commander shuffled into its library keeps them,
//!   and every viewer may read the card) — the engine's card trackers refuse it all the same
//!   (`engine::table::tracked_card`: a library is not a zone a counter or a cast is recorded in).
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
//!   them (a draw). Two exceptions. A private show (`Changes::private_to`, from
//!   `show_hand`, or a concede ending one): only the seats it names get an unseen card in
//!   `removed` (it was just unshown to them); every other viewer gets nothing about those
//!   cards, not even their ids, so nobody but the target learns *which* cards were shown.
//!   And a change only the card's readers can see (`Changes::readers_only`: `toggle_face` on a
//!   card the table can't read): a viewer [`sees_def`] says no to gets nothing about the card —
//!   not its id in `removed`, nor the unchanged scrubbed view of a face-down permanent, whose
//!   id would say which one was turned.
//!   A privately shown hand card that goes face down is re-minted (`relocate`); its old id
//!   reaches its owner (`Remint::held_by`) and the seats it was shown to (`private_to` under
//!   the old id) — the same seats, by the same record. A hand put back by a mulligan is
//!   re-minted with every viewer holding the old ids (each saw them drawn, as `removed`), so
//!   a shown card there tells nobody anything a never-shown one doesn't.
//! - Ids are random per room and stable except through a re-mint (below): a viewer who has
//!   once seen a card (a public zone, a reveal, a show) can recognise its id later while it
//!   keeps it — when it lands in their `removed` on going back to the library, or turns face
//!   down on the battlefield in front of them. A randomised library, a hidden card going face
//!   down and a face-down card going back into hiding all shed it. See `docs/tradeoffs.md`.
//! - **Battlefield / graveyard / exile / command**: public — except a `face_down`
//!   battlefield card, which its controller sees whole and everyone else sees as an id with
//!   `def: None`, no `face_index`, no `power_toughness` and no `commander_casts` (its
//!   `counters` stay: they are public on a face-down permanent in paper too). Counters on a
//!   card in a graveyard, exile or the command zone are public like the card.
//! - **A face-down card in exile** is seen whole by its one `visible_to` seat and by nobody
//!   else — its owner included when the owner is not that seat, every other seat and every
//!   spectator get an id with no identity and nothing stale ([`scrubbed_exile_view`]: no
//!   `def`, face 0, no P/T, no counters, no `commander_casts`, `x`/`y` 0, untapped,
//!   unrevealed, unattached, controller = owner). `visible_to` itself rides every view: *who*
//!   may look is public. It is still *known of* by everyone ([`knows_of`]: it sits in a
//!   public zone), so the card trackers answer it `wrong_zone`, never `no_such_card`. The
//!   graveyard has no face-down state and stays public.
//! - **Sideboard**: the owner sees ids + cards; everyone else — opponents, spectators, an
//!   assistant seat — a count (`sideboard_count`) and nothing more. Never revealed, so unlike
//!   a hand there is no exception: another seat's sideboard card has no view at all (so no
//!   `commander_casts` either; it carries no counters — every zone change clears them), and a
//!   card moving into it reaches everyone else's patch as `removed`.
//! - **The table-wide state** (`TableState`: monarch, initiative, day/night) and every seat's
//!   `flags` and player counters are public, and ride every snapshot and patch.
//! - A spectator (`viewer == None`) sees what "everyone else" sees.
//! - **Re-mints** (`Changes::reminted`, the one mechanism: a library randomisation, a card
//!   going face down out of a hidden zone, a face-down card going back into one):
//!   [`patch_for`] tells the old id (in `removed`) only to the viewers whose view could hold
//!   it (`Remint::held_by`), and the new id only as a visible card — never in `removed` — so
//!   no patch links an id a viewer once saw to the card it became.

use std::collections::BTreeSet;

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
        visible_to: card.visible_to,
        commander_casts: card.commander_casts,
    }
}

/// A face-down exiled card for anyone but its `visible_to` seat: the id, its owner and zone,
/// that it is face down and who may look — and nothing else, not even a stale field (any field
/// that outlived the card's last public moment would be a fingerprint of what it was —
/// `moves::relocate` already resets a position on leaving the battlefield, but this view does
/// not rely on it). Built field by field (no `..` spread), so a
/// new `CardView` field is a compile error here until it is decided: `commander_casts` is 0
/// (a cast count says "this is a commander"; the instance keeps it), `counters` empty (none
/// can be put on it while it is face down, and turning one face down clears them),
/// `shown_to` empty (a hand-only fact, cleared on leaving the hand).
fn scrubbed_exile_view(card: &CardInstance) -> CardView {
    CardView {
        id: card.id,
        def: None,
        owner: card.owner,
        controller: card.owner,
        zone: card.zone,
        tapped: false,
        face_down: true,
        face_index: 0,
        revealed: false,
        // Only a hand card is ever shown to a seat (`conceal` clears it on leaving the hand),
        // and nothing about this card is shown: empty, decided here, not inherited.
        shown_to: Vec::new(),
        counters: Default::default(),
        x: 0.0,
        y: 0.0,
        attached_to: None,
        power_toughness: None,
        visible_to: card.visible_to,
        commander_casts: 0,
    }
}

/// The library cards `seat` shows the table, top first — **the** definition, used by the
/// views and by the engine alike: the longest prefix of the library whose ids are all in
/// `revealed_top` (a one-shot `reveal_top`), extended to at least the top card while
/// `keeps_top_revealed` holds and the library is not empty. A stale id in `revealed_top` —
/// one that left the library, or no longer sits in that prefix — is never shown.
pub fn shown_top(seat: &SeatState) -> Vec<CardId> {
    let mut n = seat
        .library
        .iter()
        .take_while(|id| seat.revealed_top.contains(id))
        .count();
    if seat.keeps_top_revealed && !seat.library.is_empty() {
        n = n.max(1);
    }
    seat.library[..n].to_vec()
}

/// Every seat's shown library top, as one set — the `shown` that [`sees_def`] and
/// [`card_view_with`] take (computed once per snapshot / patch / action).
pub fn shown_library_cards(state: &RoomState) -> BTreeSet<CardId> {
    state.seats.iter().flat_map(shown_top).collect()
}

/// May `viewer` see what this card **is** (its `def`)? The one visibility predicate: both
/// [`card_view_with`] (and through it every snapshot and patch, and the hand list of
/// [`seat_snapshot`]) and the engine's `clone_card` (a seat may copy only a card it can see)
/// call it, so a new kind of hidden card is one change here and every reader follows.
/// `shown` is [`shown_library_cards`] — the one way a library card becomes readable.
///
/// - a library card: everyone while it is in its owner's shown top (`shown`), nobody
///   otherwise (its owner included — the order is the secret);
/// - a hand card: its owner, everyone once it is `revealed`, and exactly the seats in its
///   `shown_to` (a `show_hand` to that seat — never a spectator). Reading is all it grants:
///   `clone_card` keeps the hand out by zone (`wrong_zone`), and every other card-addressed
///   action needs the actor to control the card;
/// - a sideboard card: its owner only, never revealed (seeing it is not copying it —
///   `clone_card` refuses its owner as `wrong_zone`, and every other seat as `no_such_card`);
/// - a face-down battlefield card: its controller only;
/// - a face-down card in exile: its one `visible_to` seat only — not its owner unless the
///   owner is that seat, nobody at all while it is `None` (a spectator never);
/// - everything else (battlefield face up, graveyard, exile face up, command zone): everyone.
pub fn sees_def(card: &CardInstance, viewer: Option<SeatId>, shown: &BTreeSet<CardId>) -> bool {
    match card.zone {
        Zone::Library => shown.contains(&card.id),
        Zone::Hand => {
            viewer == Some(card.owner)
                || card.revealed
                || viewer.is_some_and(|seat| card.shown_to.contains(&seat))
        }
        Zone::Sideboard => viewer == Some(card.owner),
        Zone::Battlefield if card.face_down => viewer == Some(card.controller),
        Zone::Exile if card.face_down => viewer.is_some() && viewer == card.visible_to,
        Zone::Battlefield | Zone::Graveyard | Zone::Exile | Zone::Command => true,
    }
}

/// May `viewer` know this card is **there** at all — is it in their view, with or without its
/// `def`? Exactly when [`card_view_with`] answers `Some`: a card whose `def` they may read
/// ([`sees_def`]), or one in a public zone (a face-down permanent someone else controls is an
/// id with no identity, but it is on the table for everyone). The engine's card trackers
/// (`counter`, `commander_cast`) refuse a card this says no to as `NoSuchCard`, the answer a
/// made-up id gets, so they are no oracle over what the view hides.
pub fn knows_of(card: &CardInstance, viewer: Option<SeatId>, shown: &BTreeSet<CardId>) -> bool {
    match card.zone {
        Zone::Library | Zone::Hand | Zone::Sideboard => sees_def(card, viewer, shown),
        Zone::Battlefield | Zone::Graveyard | Zone::Exile | Zone::Command => true,
    }
}

/// [`card_view_with`] for a table with no library top shown — every library card `None`.
/// (Only for callers that hold no `RoomState`, i.e. tests; the views pass the real set.)
#[cfg(test)]
pub fn card_view(card: &CardInstance, viewer: Option<SeatId>) -> Option<CardView> {
    card_view_with(card, viewer, &BTreeSet::new())
}

/// The card as `viewer` sees it, `shown` being [`shown_library_cards`]; `None` when the
/// viewer may not know it is there at all (in a library outside its owner's shown top, in
/// someone else's hand and neither revealed nor shown to the viewer, or in someone else's
/// sideboard). A shown library top card is a full view with `revealed: true` for every
/// viewer — told apart from a revealed hand card by its `zone`.
///
/// A hand card's `shown_to` reaches its owner whole and anyone else filtered to their own
/// seat (`[me]` or `[]`): who *else* was shown it is the owner's business.
///
/// A face-down permanent someone else controls keeps only what a sleeve face-down on a real
/// table shows: it loses its `def`, its `face_index` (0 — which face is up is part of what
/// the card *is*, and a 1 would say "this is a double-faced card") and its
/// `power_toughness` (a printed 3/3 on a morph is a tell) and its `commander_casts` (only a
/// commander has any). Its `counters` stay: counters sit on top of the card in paper and
/// everyone can count them.
pub fn card_view_with(
    card: &CardInstance,
    viewer: Option<SeatId>,
    shown: &BTreeSet<CardId>,
) -> Option<CardView> {
    let mut view = if sees_def(card, viewer, shown) {
        let mut view = full_card_view(card);
        // A shown library top is public to every viewer alike, and says so.
        if card.zone == Zone::Library {
            view.revealed = true;
        }
        view
    } else {
        match card.zone {
            // A hidden zone: the viewer may not know the card is there at all (a sideboard is
            // its owner's alone — nothing there is ever revealed, so it has no exception; a
            // library card outside its owner's shown top is a count to everyone).
            Zone::Library | Zone::Hand | Zone::Sideboard => return None,
            // A face-down card in exile the viewer may not look at: nothing stale either.
            Zone::Exile => scrubbed_exile_view(card),
            // A public zone holding a card the viewer may not read: an id with no identity.
            Zone::Battlefield | Zone::Graveyard | Zone::Command => {
                let mut view = full_card_view(card);
                view.def = None;
                view.face_index = 0;
                view.power_toughness = None;
                // A cast count says "this is a commander" — and which one, to anyone counting.
                view.commander_casts = 0;
                view
            }
        }
    };
    // Outside a hand the list is always empty (`conceal`), but it is filtered on every
    // branch so that never has to be relied on.
    if viewer != Some(card.owner) {
        view.shown_to.retain(|seat| Some(*seat) == viewer);
    }
    Some(view)
}

/// One seat as `viewer` sees it (see the module docs for `hand`).
///
/// The room is a parameter because `revealed` / `shown_to` live on the card instances, not
/// on the seat: for a non-owner viewer the hand lists exactly the hand cards [`sees_def`]
/// lets it read — revealed to the table, or shown to that viewer.
pub fn seat_snapshot(state: &RoomState, seat: &SeatState, viewer: Option<SeatId>) -> SeatSnapshot {
    let hand = if viewer == Some(seat.id) {
        seat.hand.clone()
    } else {
        // A hand card's readability never depends on a library's shown top.
        let no_library = BTreeSet::new();
        seat.hand
            .iter()
            .copied()
            .filter(|id| {
                state
                    .cards
                    .get(id)
                    .is_some_and(|c| sees_def(c, viewer, &no_library))
            })
            .collect()
    };
    // The sideboard's ids are the owner's alone; everyone else is told how many.
    let sideboard = if viewer == Some(seat.id) {
        seat.sideboard.clone()
    } else {
        Vec::new()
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
        flags: seat.flags.iter().copied().collect(),
        connected: seat.connections > 0,
        library_count: seat.library.len() as u32,
        library_top: shown_top(seat),
        keeps_top_revealed: seat.keeps_top_revealed,
        hand_count: seat.hand.len() as u32,
        hand: Some(hand),
        battlefield: seat.battlefield.clone(),
        graveyard: seat.graveyard.clone(),
        exile: seat.exile.clone(),
        command: seat.command.clone(),
        sideboard_count: seat.sideboard.len() as u32,
        sideboard,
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
    let shown = shown_library_cards(state);
    let cards = state
        .cards
        .values()
        .filter_map(|card| card_view_with(card, viewer, &shown))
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
        table: state.table,
        log: state.log[from..].to_vec(),
        winner: state.winner,
    }
}

/// The delta `changes` produced, as `viewer` sees it: every changed seat in full, every
/// changed card that is visible, every changed-but-not-visible or removed card in
/// `removed`, the log entries from `changes.log_from`.
///
/// **Re-mints** ([`Changes::reminted`]) are the one exception to "not visible → `removed`":
/// - the **old** id goes into `removed` only for a viewer whose view could hold it
///   ([`crate::play::engine::Remint::held_by`]: everyone, one seat, or nobody — widened by
///   the seats [`Changes::private_to`] lists under the old id: a privately shown hand card
///   going face down was held by the seats it was shown to as well as by its owner) —
///   telling anyone else would link an id they once saw public (and had already dropped) to
///   the card it now is, or say which hand card was shown;
/// - the **new** id is sent in `cards` when the viewer may see it and is otherwise skipped,
///   never put in `removed` — that would hand the viewer the new id of a card it can't see.
///
/// **A private show ending** (`show_hand`, a concede — [`Changes::private_to`]) is another:
/// a changed card the viewer can't see goes into `removed` only for the seats it was shown
/// to; anyone else never saw it, and its id in their `removed` would say which hand card was
/// shown — so they hear nothing.
///
/// **A change only the card's readers can see** (a private `toggle_face` —
/// [`Changes::readers_only`]) is the third: a viewer [`sees_def`] says no to hears nothing
/// about the card — no id in `removed`, and no view in `cards` even where the zone is public
/// (a face-down permanent's scrubbed view is unchanged, and its id alone would say which one
/// was turned).
pub fn patch_for(state: &RoomState, changes: &Changes, viewer: Option<SeatId>) -> Patch {
    let seats = ordered_seats(state)
        .into_iter()
        .filter(|seat| changes.seats.contains(&seat.id))
        .map(|seat| seat_snapshot(state, seat, viewer))
        .collect();

    let shown = shown_library_cards(state);
    let mut cards = Vec::new();
    let mut removed: Vec<CardId> = changes.removed.iter().copied().collect();
    // Is `viewer` one of the seats a private show listed?
    let held = |seats: &BTreeSet<SeatId>| viewer.is_some_and(|v| seats.contains(&v));
    removed.extend(
        changes
            .reminted
            .iter()
            .filter(|r| {
                r.held_by.includes(viewer) || changes.private_to.get(&r.old).is_some_and(held)
            })
            .map(|r| r.old),
    );
    let fresh: BTreeSet<CardId> = changes.reminted.iter().map(|r| r.new).collect();
    for id in &changes.cards {
        match state.cards.get(id) {
            // A card that changed into a zone this viewer can't see reads the same as one
            // that left the table: drop it from their local map — unless it is a re-minted
            // card's new id, which this viewer never had and must not be told. (`engine::apply`
            // puts every card that entered or left a seat's shown library top into
            // `changes.cards`.)
            // A change only the card's readers can see (a private `toggle_face`): anyone else
            // hears nothing — not even an unchanged scrubbed view, whose id would say which
            // face-down permanent was turned.
            Some(card) if changes.readers_only.contains(id) && !sees_def(card, viewer, &shown) => {}
            Some(card) => match card_view_with(card, viewer, &shown) {
                Some(view) => cards.push(view),
                None if fresh.contains(id) => {}
                // A private show ending: only the seats it was shown to can have held the card.
                None if changes.private_to.get(id).is_some_and(|seats| !held(seats)) => {}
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
        table: state.table,
        log: state.log[from..].to_vec(),
        winner: state.winner,
    }
}
