//! The two whole-hand visibility actions: revealing a hand to the table (`reveal_hand` —
//! Thoughtseize, Duress) and showing hand cards to **one** other seat (`show_hand` —
//! Gitaxian Probe, Peek, "target opponent looks at your hand").
//!
//! Both only flip per-card state the view reads (`CardInstance::revealed` /
//! `CardInstance::shown_to`); `view.rs` decides who sees what from it, and `table::conceal`
//! clears both the moment a card leaves the hand — so neither ever covers a card drawn later.
//! Each is one engine action: atomic, one version, one log line, and one frame on the
//! socket's per-connection bucket however big the hand.
//!
//! Log wording: `reveal_hand` names the cards (revealing them *is* the action — the same
//! deliberate exception as `cards::reveal`, and only in that direction, bounded by
//! `log::MAX_NAMED_IN_LINE`); `show_hand` is public and never names a card, nor says which ones —
//! only how many, and to whom.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::play::engine::log::{cards_phrase, name_list, push_log};
use crate::play::engine::table::{controlled, require_seat, seat_name, seat_pos};
use crate::play::engine::{ActionError, Changes};
use crate::play::types::{CardId, LogKind, RoomState, SeatId, Zone};

/// How many card names one `reveal_hand` line carries before it says "and N more" — the
/// log's one bound on a line that names cards (`log::name_list`).
#[cfg(test)]
pub const MAX_REVEAL_NAMES: usize = crate::play::engine::log::MAX_NAMED_IN_LINE;

/// Reveal the actor's whole hand to the table (or stop revealing it). Revealing an empty hand
/// succeeds (every time) — "no cards" is real game information. Like every other no-op, a
/// change that changes nothing is refused with an `Invalid` and touches nothing: revealing a
/// non-empty hand every card of which is already revealed ("your hand is already revealed"),
/// and stopping when nothing is revealed. Only the cards in the hand *now* are flagged.
pub(super) fn reveal_hand(
    state: &mut RoomState,
    actor: SeatId,
    revealed: bool,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let pos = require_seat(state, actor)?;
    let hand = state.seats[pos].hand.clone();
    if !revealed
        && !hand
            .iter()
            .any(|id| state.cards.get(id).is_some_and(|c| c.revealed))
    {
        return Err(ActionError::Invalid("no card in your hand is revealed"));
    }
    if revealed
        && !hand.is_empty()
        && hand
            .iter()
            .all(|id| state.cards.get(id).is_none_or(|c| c.revealed))
    {
        return Err(ActionError::Invalid("your hand is already revealed"));
    }
    // Not `hidden_label`: this action is what makes the cards public.
    let mut names = Vec::with_capacity(hand.len());
    for id in &hand {
        if let Some(card) = state.cards.get_mut(id) {
            if card.revealed != revealed {
                card.revealed = revealed;
                changes.cards.insert(*id);
            }
            names.push(card.def.name.clone());
        }
    }
    changes.seats.insert(actor);
    let text = if !revealed {
        format!("{who} stopped revealing their hand")
    } else if hand.is_empty() {
        format!("{who} revealed their hand (no cards)")
    } else {
        format!("{who} revealed their hand: {}", name_list(&names))
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Show hand cards to one other seat (or stop). `cards: None` is the whole hand as it is now
/// (stopping: every hand card shown to `seat`); `Some` is exactly those cards, each a card in
/// the actor's own hand. Everything is validated before anything changes, and a call that
/// would change nothing is refused — so a refusal leaves the table exactly as it was.
pub(super) fn show_hand(
    state: &mut RoomState,
    actor: SeatId,
    seat: SeatId,
    cards: Option<Vec<CardId>>,
    shown: bool,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let pos = require_seat(state, actor)?;
    if seat == actor {
        return Err(ActionError::Invalid("you can't show your hand to yourself"));
    }
    // An `out` seat is fine: it still watches the table.
    if seat_pos(state, seat).is_none() {
        return Err(ActionError::NoSuchSeat);
    }
    let target = seat_name(state, seat);
    let whole = cards.is_none();
    let chosen: Vec<CardId> = match cards {
        None => {
            let hand = state.seats[pos].hand.clone();
            if shown && hand.is_empty() {
                return Err(ActionError::Invalid("your hand is empty"));
            }
            hand
        }
        Some(list) => {
            if list.is_empty() {
                return Err(ActionError::Invalid("no cards given"));
            }
            let unique: BTreeSet<CardId> = list.iter().copied().collect();
            if unique.len() != list.len() {
                return Err(ActionError::Invalid("those cards repeat"));
            }
            if list.len() > state.seats[pos].hand.len() {
                return Err(ActionError::Invalid(
                    "that is more cards than your hand has",
                ));
            }
            for id in &list {
                let card = controlled(state, *id, actor)?;
                if card.zone != Zone::Hand {
                    return Err(ActionError::WrongZone);
                }
            }
            list
        }
    };
    // The cards whose `shown_to` this call actually changes.
    let changing: Vec<CardId> = chosen
        .into_iter()
        .filter(|id| {
            state
                .cards
                .get(id)
                .is_some_and(|c| c.shown_to.contains(&seat) != shown)
        })
        .collect();
    if changing.is_empty() {
        return Err(ActionError::Invalid(if shown {
            "those cards are already shown to that seat"
        } else {
            "nothing in your hand is shown to that seat"
        }));
    }

    for id in &changing {
        if let Some(card) = state.cards.get_mut(id) {
            if shown {
                if let Err(at) = card.shown_to.binary_search(&seat) {
                    card.shown_to.insert(at, seat);
                }
            } else {
                card.shown_to.retain(|s| *s != seat);
            }
        }
        changes.cards.insert(*id);
        // Only `seat` may learn which cards these are (`view::patch_for`).
        changes.private_to.insert(*id, BTreeSet::from([seat]));
    }
    changes.seats.insert(actor);
    let n = changing.len();
    let text = match (shown, whole) {
        (true, true) => format!("{who} showed their hand to {target}"),
        (true, false) => format!(
            "{who} showed {} from their hand to {target}",
            cards_phrase(n)
        ),
        (false, true) => format!("{who} stopped showing their hand to {target}"),
        (false, false) => format!("{who} stopped showing {} to {target}", cards_phrase(n)),
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}
