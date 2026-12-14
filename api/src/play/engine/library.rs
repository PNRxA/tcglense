//! The library operations that need no look: moving cards straight off either end of one's
//! own library (`move_from_library` — mill, "exile the top card", manifest), and showing
//! the top of it to the whole table in place (`reveal_top`, one-shot; `keep_top_revealed`,
//! the standing Future Sight / Courser rule) — plus the bookkeeping `engine::apply` runs
//! around every action so a revealed top can never go stale.
//!
//! Nothing here answers privately. What the table sees of a library is **derived**, in
//! `view::shown_top` (the one definition): the prefix of the library still formed by the
//! one-shot `revealed_top`, extended to the top card while the standing flag holds. So:
//!
//! - the one-shot reveal is an order the table was shown, and lasts exactly as long as a
//!   peek of the same cards would — it is cleared and trimmed by `table`'s `clear_peeked` /
//!   `forget_peeked` (a draw, a shuffle, a mulligan, a card put in from another zone clear
//!   it; a card leaving the top drops out alone), and `reorder_top` / `bottom_random` take
//!   the cards they rearrange out of it;
//! - the standing flag is never cleared by any of that — the derived top card just changes;
//! - after every successful action, [`normalise_reveals`] trims each `revealed_top` to the
//!   prefix it still forms (a safety net for an action that forgot), and [`note_shown`]
//!   puts every card that entered or left a seat's shown top into `Changes`, so each
//!   viewer's patch shows it or takes it away.
//!
//! **Ids are re-minted whenever the engine randomises a library's order** ([`remint`]:
//! `shuffle` and `mulligan` over the whole library, `bottom_random` over the cards it
//! moves). A shown top gives every viewer a card's id and def, and a public card put into
//! the library keeps the id the table knows it by — a randomisation that kept ids would let
//! the table follow that card through it. Only randomisation re-mints: a known card put on
//! top (or into the library anywhere the actor chose) is legitimately known to be there.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::play::engine::log::{library_move_text, move_label, push_log, reveal_top_text};
use crate::play::engine::moves::{going_face_down, relocate};
use crate::play::engine::table::{require_seat, seat_name};
use crate::play::engine::{ActionError, Changes, HeldBy, Remint};
use crate::play::rng::PlayRng;
use crate::play::types::{
    CardId, CardInstance, LibraryEnd, LogKind, MAX_DRAW, RoomState, SeatId, Zone,
};
use crate::play::view::{shown_library_cards, shown_top};

/// Move `n` cards straight off the top (default) or bottom of the actor's own library into
/// `zone`, without looking: no peek, nothing answered privately. Clamped to what is there
/// (an empty library succeeds with a "tried to" line, as `draw` does). From the top the
/// cards leave top-first, so in the graveyard / exile the deepest one ends up on top, as if
/// milled one at a time; from the bottom the bottom-most leaves first. Battlefield arrivals
/// are auto-placed (face down: the creature row, whatever they are). Each moved id drops out
/// of the peek and the one-shot reveal alone (`relocate` → `forget_peeked`).
///
/// **Face down into exile** is the honest "exile the top card face down without looking":
/// each card lands in the actor's exile face down with `visible_to: None` — nobody may look,
/// the actor included, since nobody saw it (its owner, or a later `let_look`, decides who
/// may). Like every card going face down out of a hidden zone it gets a new id (`relocate`),
/// and the log says only how many — "a card". A card the table was shown on top
/// (`view::shown_top`, judged as the action began) keeps its id: everyone watched it go.
#[allow(clippy::too_many_arguments)]
pub(super) fn move_from_library(
    state: &mut RoomState,
    actor: SeatId,
    n: u32,
    zone: Zone,
    from: Option<LibraryEnd>,
    face_down: Option<bool>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    if n == 0 || n > MAX_DRAW {
        return Err(ActionError::Invalid("move between 1 and 30 cards"));
    }
    // Exhaustive on purpose — a new zone must be decided here, never let through by a
    // wildcard. Not destinations: the library itself, the command zone, and the sideboard
    // (the cards a seat brought from outside the game — a blind move never fills it; a
    // shown card goes there through `move_library_card`, where `may_enter` applies).
    match zone {
        Zone::Graveyard | Zone::Exile | Zone::Battlefield | Zone::Hand => {}
        Zone::Library | Zone::Command | Zone::Sideboard => {
            return Err(ActionError::Invalid(
                "cards come off the library into the graveyard, exile, the battlefield or the hand",
            ));
        }
    }
    if face_down == Some(true) && !matches!(zone, Zone::Battlefield | Zone::Exile) {
        return Err(ActionError::Invalid(
            "only the battlefield and exile take cards face down",
        ));
    }
    let pos = require_seat(state, actor)?;
    let who = seat_name(state, actor);
    let end = from.unwrap_or_default();
    let face_down_now = going_face_down(Zone::Library, false, zone, face_down);
    // What the table was shown as the action began: a card that becomes the shown top only
    // because the ones above it left in this same action was never seen.
    let shown = shown_library_cards(state);

    let library = &state.seats[pos].library;
    let take = (n as usize).min(library.len());
    let leaving: Vec<CardId> = match end {
        LibraryEnd::Top => library[..take].to_vec(),
        LibraryEnd::Bottom => library[library.len() - take..]
            .iter()
            .rev()
            .copied()
            .collect(),
    };
    let labels: Vec<String> = leaving
        .iter()
        .filter_map(|id| state.cards.get(id))
        .map(|card| move_label(&card.def.name, Zone::Library, zone, false, face_down_now))
        .collect();

    for id in &leaving {
        // Each onto the top of an ordered zone in turn; the hand and the battlefield append.
        // Nobody looked: a face-down exile arrival has no `visible_to`.
        relocate(
            state, actor, *id, zone, None, None, None, face_down, None, false, &shown, rng, changes,
        );
    }
    changes.seats.insert(actor);
    let text = library_move_text(&who, end, zone, face_down_now, n, &labels);
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Reveal the top `n` cards of the actor's library to the table, in place (replacing an
/// earlier one-shot reveal); `n == 0` stops it. Logged with the names — they are public now.
pub(super) fn reveal_top(
    state: &mut RoomState,
    actor: SeatId,
    n: u32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    if n > MAX_DRAW {
        return Err(ActionError::Invalid("reveal between 0 and 30 cards"));
    }
    let pos = require_seat(state, actor)?;
    let who = seat_name(state, actor);
    let seat = &state.seats[pos];
    let revealed: Vec<CardId> = if n == 0 {
        if seat.revealed_top.is_empty() {
            return Err(ActionError::Invalid("nothing is revealed"));
        }
        Vec::new()
    } else {
        if seat.library.is_empty() {
            return Err(ActionError::Invalid("the library is empty"));
        }
        let take = (n as usize).min(seat.library.len());
        seat.library[..take].to_vec()
    };
    let cards: Vec<&CardInstance> = revealed
        .iter()
        .filter_map(|id| state.cards.get(id))
        .collect();
    let text = reveal_top_text(&who, &cards);
    state.seats[pos].revealed_top = revealed;
    changes.seats.insert(actor);
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Turn the standing "play with the top card of your library revealed" on or off (refused
/// when it is already so). The log announces the rule, never each new top card — the table
/// sees that.
pub(super) fn keep_top_revealed(
    state: &mut RoomState,
    actor: SeatId,
    on: bool,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let pos = require_seat(state, actor)?;
    let who = seat_name(state, actor);
    if state.seats[pos].keeps_top_revealed == on {
        return Err(ActionError::Invalid(if on {
            "the top card of your library is already revealed"
        } else {
            "the top card of your library isn't being revealed"
        }));
    }
    state.seats[pos].keeps_top_revealed = on;
    changes.seats.insert(actor);
    let text = if on {
        format!("{who} is playing with the top card of their library revealed")
    } else {
        format!("{who} is no longer playing with the top card of their library revealed")
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

// ---------- Fresh ids when the order is randomised ----------

/// Give every card in `ids` (each must sit in seat `pos`'s library; any other id is skipped)
/// a **fresh** `CardId` — called by every action that randomises a library's order
/// (`shuffle` and `mulligan` over the whole library, `bottom_random` over the cards it
/// moves), so nobody can follow a card through the randomisation by its id.
///
/// Ids never change otherwise, and a library card's id is not always secret: a shown top
/// (`reveal_top`, `keep_top_revealed`) gave every viewer its id and def, a hand card's id
/// was in its owner's (and, revealed, everyone's) map, a graveyard card's id is public. Kept
/// through a shuffle, that id would still say which card it is: a later draw puts it in
/// every non-owner's `removed` ("X was drawn"), a face-down permanent keeps it, and so on.
/// A fresh id is a card nobody has seen.
///
/// Answers the fresh ids, in the order of `ids` (skipped ones left out).
///
/// The `state.cards` entry is re-keyed and its `id` field set; the old id is replaced in the
/// library in place (so the caller's order is kept) and dropped from `peeked` /
/// `revealed_top`. Each re-mint is recorded as a [`Remint`] in `changes.reminted` — the one
/// mechanism `moves::relocate`'s face-down re-mints use too, filtered per viewer by
/// `view::patch_for`. Whose view holds the old id ([`HeldBy`]): every viewer's for the seat's
/// shown top before the call and for any id this action already put in `changes.cards` (a
/// mulligan's old hand, moved into the library first — which leaves that set in turn: every
/// viewer's patch of its draw carried the id); nobody's for any other library card (a card
/// entering the library from another zone was already sent to everyone as `removed` by that
/// action's patch), so sending them all would only grow every patch by the library's size and
/// tell nothing. (`apply`'s `note_shown` also lists the shown ones, as a card that left the
/// shown top and is no longer in `state.cards`.) The new ids are never in `changes.cards`
/// here — a library card is nobody's to see, unless `note_shown` finds it on a shown top.
/// Nothing else holds a library id across an action: a library card carries no attachment,
/// no other card points at it, and no layer caches ids between calls.
/// Give the card `old` a fresh id: the **whole** instance moves to the new key (its `id`
/// field set) — so whatever belongs to the card for the game (`commander_casts`) survives
/// every re-mint, a shuffle's and `moves::relocate`'s alike, and whatever the caller already
/// cleared (a zone change's counters) stays cleared. The one re-keying body; recording the
/// [`Remint`] and fixing up the zone lists is the caller's. `None` for an unknown id.
pub(super) fn rekey(state: &mut RoomState, old: CardId, rng: &mut PlayRng) -> Option<CardId> {
    if !state.cards.contains_key(&old) {
        return None;
    }
    // Drawn while the old entry is still in the map, so the fresh id can never be the old one.
    let fresh = rng.card_id(&state.cards);
    let mut card = state.cards.remove(&old)?;
    card.id = fresh;
    state.cards.insert(fresh, card);
    Some(fresh)
}

pub(super) fn remint(
    state: &mut RoomState,
    pos: usize,
    ids: &[CardId],
    rng: &mut PlayRng,
    changes: &mut Changes,
) -> Vec<CardId> {
    let mut minted = Vec::with_capacity(ids.len());
    let shown: BTreeSet<CardId> = shown_top(&state.seats[pos]).into_iter().collect();
    for old in ids {
        let Some(at) = state.seats[pos].library.iter().position(|c| c == old) else {
            continue;
        };
        let Some(fresh) = rekey(state, *old, rng) else {
            continue;
        };
        let seat = &mut state.seats[pos];
        seat.library[at] = fresh;
        seat.peeked.retain(|c| c != old);
        seat.revealed_top.retain(|c| c != old);
        let held_by = if changes.cards.remove(old) || shown.contains(old) {
            HeldBy::Everyone
        } else {
            HeldBy::Nobody
        };
        changes.reminted.push(Remint {
            old: *old,
            new: fresh,
            held_by,
        });
        minted.push(fresh);
    }
    minted
}

// ---------- Around every action (`engine::apply`) ----------

/// Every seat's shown library top, by seat — taken before and after an action.
pub(super) fn shown_tops(state: &RoomState) -> Vec<(SeatId, Vec<CardId>)> {
    state
        .seats
        .iter()
        .map(|seat| (seat.id, shown_top(seat)))
        .collect()
}

/// Trim each seat's one-shot `revealed_top` to the library prefix it still forms — the
/// safety net that keeps a stale reveal from outliving the order it showed, whatever action
/// (this file's or a future one) forgot to clear it. The view never shows a stale id anyway;
/// this keeps the state honest too.
pub(super) fn normalise_reveals(state: &mut RoomState) {
    for seat in &mut state.seats {
        if seat.revealed_top.is_empty() {
            continue;
        }
        let kept = seat
            .library
            .iter()
            .take_while(|id| seat.revealed_top.contains(id))
            .count();
        if seat.revealed_top.len() != kept || seat.revealed_top[..] != seat.library[..kept] {
            seat.revealed_top = seat.library[..kept].to_vec();
        }
    }
}

/// Put every card that entered or left a seat's shown top into `changes` (and the seat, for
/// its `library_top`), so `view::patch_for` sends a newly shown card to every viewer and puts
/// one no longer shown into their `removed`.
pub(super) fn note_shown(
    before: &[(SeatId, Vec<CardId>)],
    after: &[(SeatId, Vec<CardId>)],
    changes: &mut Changes,
) {
    for ((seat, was), (_, now)) in before.iter().zip(after) {
        if was == now {
            continue;
        }
        let was: BTreeSet<CardId> = was.iter().copied().collect();
        let now: BTreeSet<CardId> = now.iter().copied().collect();
        changes
            .cards
            .extend(was.symmetric_difference(&now).copied());
        // The same set in another order still changes `library_top`.
        changes.seats.insert(*seat);
    }
}
