//! The at-random picks: what a manual table cannot do by hand without someone choosing.
//! Each draws its result here, from the room's [`PlayRng`] over candidates enumerated in a
//! fixed order from the state (never from anything the client sent but the pool it may
//! propose), and announces it in **one** [`LogKind::Random`] line the whole table reads.
//!
//! - [`random_from_hand`] — the actor's **own** hand only: `count` cards drawn without
//!   replacement, then discarded / exiled through the ordinary log-free move
//!   (`moves::relocate`, so every side effect of a move holds — `table::conceal` ending a
//!   reveal or a private show, `Changes::private_to`) or revealed through the one reveal seam
//!   (`table::set_revealed`, the same flag `reveal` / `reveal_hand` set; a show is left as it
//!   was). The outcomes are exactly those three — never the sideboard, the library or the
//!   battlefield. The pick is uniform over the whole hand, whatever is revealed or shown, and
//!   drawn in random order, so the log line — the picks' names, never a position — says
//!   nothing about which slots they came from. A reveal over a hand already fully revealed is a
//!   no-op, refused like `reveal_hand`'s ("your hand is already revealed"). The log
//!   names the picks — they land somewhere public or are revealed — through
//!   `log::move_label` / `log::hidden_label`.
//! - [`random_card`] — any seat's graveyard or exile, the whole zone or a proposed subset of
//!   it, only among cards the public may read (`view::sees_def` with no viewer — the view's
//!   one readability rule, so a card the view hides can never be a candidate or be named).
//!   A **face-down exiled card** is never one — not even for the seat allowed to look at it
//!   (eligibility is the public's view, not the actor's): naming it in `cards` is refused as
//!   "the table can't see that card" (its back, and so its id, is on the table for everyone —
//!   no oracle), and the "K of the M cards" line counts only the readable cards (M), so the
//!   odds say nothing about the face-down ones.
//!   An id the actor cannot know is there (a library card, another seat's hand or sideboard
//!   card) answers `NoSuchCard`, exactly like a made-up id. It **only announces**: nothing
//!   moves and no card changes, whoever's zone it is; the owner then moves the named card.
//! - [`random_player`] — a seat still in the game (or an opponent). Announces only.
//!
//! Who may act is `apply`'s gate, as for every action: a seat that is `out` is refused
//! (`SeatOut`) and a spectator has no seat to act from.

use chrono::{DateTime, Utc};

use crate::play::engine::log::{hidden_label, move_label, push_log, zone_label};
use crate::play::engine::moves::relocate;
use crate::play::engine::table::{require_seat, seat_name, seat_pos, set_revealed, turn_order};
use crate::play::engine::{ActionError, Changes, MAX_RANDOM_CANDIDATES, MAX_RANDOM_CARDS};
use crate::play::rng::PlayRng;
use crate::play::types::{CardId, LogKind, Placement, RandomHandOutcome, RoomState, SeatId, Zone};
use crate::play::view::{knows_of, sees_def, shown_library_cards};

/// "a card" / "3 cards" — the at-random lines' count.
fn count_phrase(n: usize) -> String {
    if n == 1 {
        "a card".to_string()
    } else {
        format!("{n} cards")
    }
}

/// Pick `count` cards (1..=[`MAX_RANDOM_CARDS`], clamped to the hand) at random from the
/// actor's hand — every card in it a candidate, a revealed one too — and discard, exile or
/// reveal them. An empty hand is refused.
pub(super) fn random_from_hand(
    state: &mut RoomState,
    actor: SeatId,
    count: u32,
    outcome: RandomHandOutcome,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if count == 0 || count > MAX_RANDOM_CARDS {
        return Err(ActionError::Invalid(
            "pick between 1 and 20 cards at random",
        ));
    }
    let pos = require_seat(state, actor)?;
    // Hand order is the candidates' order: fixed by the state, never by the client.
    let hand = state.seats[pos].hand.clone();
    if hand.is_empty() {
        return Err(ActionError::Invalid("your hand is empty"));
    }
    // The table's no-op rule, as `hand::reveal_hand` words it: when every card in the hand is
    // already revealed, a reveal — at random or not — could make nothing new public, so it is
    // refused (same message) before anything is drawn. A partly revealed hand is not a no-op:
    // the pick is still drawn over the *whole* hand, and a pick already revealed stays so.
    if outcome == RandomHandOutcome::Reveal
        && hand
            .iter()
            .all(|id| state.cards.get(id).is_none_or(|c| c.revealed))
    {
        return Err(ActionError::Invalid("your hand is already revealed"));
    }
    let picked: Vec<CardId> = rng
        .sample(hand.len(), count as usize)
        .into_iter()
        .map(|i| hand[i])
        .collect();

    // What the table was shown as the action began, for `relocate`'s face-down rule (never
    // engaged here: every outcome lands face up).
    let library_shown = shown_library_cards(state);
    let mut names = Vec::with_capacity(picked.len());
    for id in &picked {
        match outcome {
            RandomHandOutcome::Reveal => {
                // The same reveal as `reveal` / `reveal_hand` (`table::set_revealed`): the
                // card is public until it leaves the hand or its seat concedes
                // (`table::conceal`), and any private show (`shown_to`) is left as it was.
                set_revealed(state, *id, true, changes);
                if let Some(card) = state.cards.get(id) {
                    names.push(hidden_label(card));
                }
            }
            RandomHandOutcome::Discard | RandomHandOutcome::Exile => {
                let to = if outcome == RandomHandOutcome::Discard {
                    Zone::Graveyard
                } else {
                    Zone::Exile
                };
                if let Some(card) = state.cards.get(id) {
                    names.push(move_label(&card.def.name, Zone::Hand, to, false, false));
                }
                // The log-free move: this action logs once, below. Face up, exactly the
                // ordinary hand → graveyard / exile move (`move_card`): a hidden hand card
                // landing face up somewhere public keeps its id — the table watches it land,
                // so there is no id to unlink (`relocate` re-mints only a face-down crossing).
                // The same room `PlayRng` as the pick, for anything `relocate` draws.
                relocate(
                    state,
                    actor,
                    *id,
                    to,
                    Some(Placement::Top),
                    None,
                    None,
                    Some(false),
                    None,
                    true,
                    &library_shown,
                    rng,
                    changes,
                );
            }
        }
    }
    changes.seats.insert(actor);

    let n = names.len();
    let cards = count_phrase(n);
    let list = names.join(", ");
    let text = match outcome {
        RandomHandOutcome::Discard => format!("{who} discarded {cards} at random: {list}"),
        RandomHandOutcome::Exile => {
            format!("{who} exiled {cards} at random from their hand: {list}")
        }
        RandomHandOutcome::Reveal => {
            format!("{who} revealed {cards} at random from their hand: {list}")
        }
    };
    push_log(state, now, LogKind::Random, Some(actor), text);

    Ok(())
}

/// Announce a card picked at random from `seat`'s graveyard or exile — among `cards` when
/// given (each in that zone, once, at most [`MAX_RANDOM_CANDIDATES`]), else the whole zone.
/// Only cards the table can see are candidates. Moves nothing.
pub(super) fn random_card(
    state: &mut RoomState,
    actor: SeatId,
    seat: SeatId,
    zone: Zone,
    cards: Option<Vec<CardId>>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if !matches!(zone, Zone::Graveyard | Zone::Exile) {
        return Err(ActionError::Invalid(
            "pick at random from a graveyard or exile",
        ));
    }
    let pos = seat_pos(state, seat).ok_or(ActionError::NoSuchSeat)?;
    let pile: Vec<CardId> = match zone {
        Zone::Graveyard => state.seats[pos].graveyard.clone(),
        _ => state.seats[pos].exile.clone(),
    };
    // The view's own shown-library-top set, for `sees_def` / `knows_of`.
    let library_shown = shown_library_cards(state);
    // A candidate is a card the *public* may read where it sits — `sees_def` for a
    // spectator — so the pick can be named to the whole table.
    let shown = |id: &CardId| {
        state
            .cards
            .get(id)
            .is_some_and(|card| sees_def(card, None, &library_shown))
    };

    let candidates: Vec<CardId> = match &cards {
        None => pile.iter().copied().filter(shown).collect(),
        Some(given) => {
            if given.is_empty() {
                return Err(ActionError::Invalid("no cards given"));
            }
            if given.len() > MAX_RANDOM_CANDIDATES {
                return Err(ActionError::Invalid("pick among at most 100 cards"));
            }
            let mut seen = std::collections::BTreeSet::new();
            if !given.iter().all(|id| seen.insert(*id)) {
                return Err(ActionError::Invalid("those cards repeat"));
            }
            for id in given {
                if !pile.contains(id) {
                    // A card the actor knows is there (the view gives it one) is in the wrong
                    // zone; one it does not (a library card, another seat's hand or sideboard
                    // card) reads as unknown — never an existence oracle over a hidden zone.
                    let visible = state
                        .cards
                        .get(id)
                        .is_some_and(|card| knows_of(card, Some(actor), &library_shown));
                    return Err(if visible {
                        ActionError::WrongZone
                    } else {
                        ActionError::NoSuchCard
                    });
                }
                if !shown(id) {
                    return Err(ActionError::Invalid("the table can't see that card"));
                }
            }
            // The zone's own order, not the order proposed.
            pile.iter()
                .copied()
                .filter(|id| given.contains(id))
                .collect()
        }
    };
    if candidates.is_empty() {
        return Err(ActionError::Invalid("there is no card there to pick"));
    }

    let pick = candidates[rng.below(candidates.len() as u32) as usize];
    let name = state.cards.get(&pick).map(hidden_label).unwrap_or_default();
    let whose = if seat == actor {
        "their".to_string()
    } else {
        format!("{}'s", state.seats[pos].name)
    };
    let place = zone_label(zone);
    let text = if cards.is_some() {
        // "K of the M": M counts only the cards everyone can read there, the same pool the
        // whole-zone pick draws from — a face-down exiled card is never a candidate, so the
        // announced odds say nothing about it (its back is on the table; that is all).
        let all = pile.iter().filter(|id| shown(id)).count();
        let noun = if all == 1 { "card" } else { "cards" };
        format!(
            "{who} picked a card at random from {} of the {all} {noun} in {whose} {place}: {name}",
            candidates.len()
        )
    } else {
        format!("{who} picked a card at random from {whose} {place}: {name}")
    };
    push_log(state, now, LogKind::Random, Some(actor), text);

    Ok(())
}

/// Announce a seat still in the game picked at random (with `opponent`, never the actor).
pub(super) fn random_player(
    state: &mut RoomState,
    actor: SeatId,
    opponent: bool,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    // Table order: fixed by the state.
    let candidates: Vec<usize> = turn_order(state)
        .into_iter()
        .filter(|i| !state.seats[*i].out && !(opponent && state.seats[*i].id == actor))
        .collect();
    if candidates.is_empty() {
        return Err(ActionError::Invalid(if opponent {
            "there is no opponent left to pick"
        } else {
            "there is no player left to pick"
        }));
    }
    let pick = candidates[rng.below(candidates.len() as u32) as usize];
    let name = state.seats[pick].name.clone();
    let what = if opponent { "an opponent" } else { "a player" };
    push_log(
        state,
        now,
        LogKind::Random,
        Some(actor),
        format!("{who} picked {what} at random: {name}"),
    );

    Ok(())
}
