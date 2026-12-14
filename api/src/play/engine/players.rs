//! What a seat does to itself and to the table's clock: life, the three player counters,
//! commander damage taken, whose turn it is, dice and chat, and the two ways a game ends.
//!
//! A seat only ever changes its **own** totals — commander damage is keyed by the source
//! seat but stored on, and written by, the seat that took it. The host powers
//! (`set_active`, `end_game`) check [`require_host`] first.

use chrono::{DateTime, Utc};

use crate::play::engine::log::push_log;
use crate::play::engine::table::{
    conceal, require_host, require_seat, seat_name, seat_pos, turn_order,
};
use crate::play::engine::{ActionError, Changes, MAX_LIFE, MAX_TOTAL, MIN_LIFE, valid_delta};
use crate::play::engine::{MAX_DIE_SIDES, MIN_DIE_SIDES};
use crate::play::rng::PlayRng;
use crate::play::types::{
    LogKind, MAX_CHAT, PLAYER_COUNTERS, Phase, RoomState, RoomStatus, SeatId,
};

pub(super) fn life(
    state: &mut RoomState,
    actor: SeatId,
    delta: i32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    // Bounded before anything touches it: `i32::MIN.abs()` panics.
    if !valid_delta(delta) {
        return Err(ActionError::Invalid("that life change is out of bounds"));
    }
    let pos = require_seat(state, actor)?;
    let before = state.seats[pos].life;
    let life = before.saturating_add(delta).clamp(MIN_LIFE, MAX_LIFE);
    // A step the clamp swallows whole would log a change that never happened.
    if life == before {
        return Err(ActionError::Invalid(if delta > 0 {
            "life is already at its maximum"
        } else {
            "life is already at its minimum"
        }));
    }
    state.seats[pos].life = life;
    changes.seats.insert(actor);
    let verb = if delta > 0 { "gained" } else { "lost" };
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} {verb} {} life ({life})", delta.unsigned_abs()),
    );

    Ok(())
}

/// One of [`PLAYER_COUNTERS`]; the result floors at zero (which removes the key) and
/// clamps at [`MAX_TOTAL`]. A step that changes nothing (a decrement at zero, an increment
/// at the ceiling) is refused, so the log never records a no-op.
pub(super) fn player_counter(
    state: &mut RoomState,
    actor: SeatId,
    name: String,
    delta: i32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let name = name.trim().to_string();
    if !PLAYER_COUNTERS.contains(&name.as_str()) {
        return Err(ActionError::Invalid("no such player counter"));
    }
    if !valid_delta(delta) {
        return Err(ActionError::Invalid("that counter change is out of bounds"));
    }
    let pos = require_seat(state, actor)?;
    let seat = &mut state.seats[pos];
    let before = seat.counters.get(&name).copied().unwrap_or(0);
    let total = before.saturating_add(delta).clamp(0, MAX_TOTAL);
    if total == before {
        return Err(ActionError::Invalid(if delta > 0 {
            "that counter is already at its maximum"
        } else {
            "that counter is already at zero"
        }));
    }
    if total == 0 {
        seat.counters.remove(&name);
    } else {
        seat.counters.insert(name.clone(), total);
    }
    changes.seats.insert(actor);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who}'s {name} is now {total}"),
    );

    Ok(())
}

/// Commander damage the actor **took** from `from_seat`'s commander; the total floors at
/// zero (which removes the entry) and clamps at [`MAX_TOTAL`]. A step that changes nothing
/// is refused, like [`player_counter`]'s.
pub(super) fn commander_damage(
    state: &mut RoomState,
    actor: SeatId,
    from_seat: SeatId,
    delta: i32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if !valid_delta(delta) {
        return Err(ActionError::Invalid("that damage change is out of bounds"));
    }
    let source = seat_pos(state, from_seat).ok_or(ActionError::NoSuchSeat)?;
    let source_name = state.seats[source].name.clone();
    let pos = require_seat(state, actor)?;
    let seat = &mut state.seats[pos];
    let before = seat.commander_damage.get(&from_seat).copied().unwrap_or(0);
    let total = before.saturating_add(delta).clamp(0, MAX_TOTAL);
    if total == before {
        return Err(ActionError::Invalid(if delta > 0 {
            "that commander damage is already at its maximum"
        } else {
            "that commander damage is already at zero"
        }));
    }
    if total == 0 {
        seat.commander_damage.remove(&from_seat);
    } else {
        seat.commander_damage.insert(from_seat, total);
    }
    changes.seats.insert(actor);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} has taken {total} commander damage from {source_name}"),
    );

    Ok(())
}

/// Hand the turn to the next seat still in the game, wrapping.
pub(super) fn pass_turn(
    state: &mut RoomState,
    actor: SeatId,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if state.seats.is_empty() {
        return Err(ActionError::NoSuchSeat);
    }
    let Some((next_name, number)) = advance_turn(state) else {
        return Err(ActionError::Invalid("no seat is left to take a turn"));
    };
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} passed the turn to {next_name} (turn {number})"),
    );

    Ok(())
}

/// The turn walk [`pass_turn`] and [`concede`] share: from the seat after the active one in
/// table order (the first seat when none is active), wrapping, the first seat not `out`
/// becomes active — the active seat itself comes last, so it keeps the turn only when it is
/// the one seat still in. The phase goes back to `Untap` and the turn count goes up by one.
/// Answers the new active seat's name and the turn number, or `None` (nothing written)
/// when every seat is out.
fn advance_turn(state: &mut RoomState) -> Option<(String, u32)> {
    let order = turn_order(state);
    let current = state
        .turn
        .active_seat
        .and_then(|id| order.iter().position(|i| state.seats[*i].id == id));
    let start = current.map(|p| p + 1).unwrap_or(0);
    let index = (0..order.len())
        .map(|step| order[(start + step) % order.len()])
        .find(|index| !state.seats[*index].out)?;
    state.turn.active_seat = Some(state.seats[index].id);
    state.turn.phase = Phase::Untap;
    state.turn.number = state.turn.number.saturating_add(1);
    Some((state.seats[index].name.clone(), state.turn.number))
}

pub(super) fn set_phase(
    state: &mut RoomState,
    actor: SeatId,
    phase: Phase,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    state.turn.phase = phase;
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} moved to {}", phase.as_str()),
    );

    Ok(())
}

/// Host only: point the turn at a seat without advancing the count. A seat that is out of
/// the game can't be given the turn — it could do nothing with it. The host may do this even
/// after conceding (see `apply`), so a table whose host is out is never stranded.
pub(super) fn set_active(
    state: &mut RoomState,
    actor: SeatId,
    seat: SeatId,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    require_host(state, actor)?;
    let pos = seat_pos(state, seat).ok_or(ActionError::NoSuchSeat)?;
    if state.seats[pos].out {
        return Err(ActionError::Invalid("that seat is out of the game"));
    }
    let name = state.seats[pos].name.clone();
    state.turn.active_seat = Some(seat);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} made it {name}'s turn"),
    );

    Ok(())
}

pub(super) fn roll(
    state: &mut RoomState,
    actor: SeatId,
    sides: u32,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if !(MIN_DIE_SIDES..=MAX_DIE_SIDES).contains(&sides) {
        return Err(ActionError::Invalid("a die has between 2 and 1000 sides"));
    }
    let value = rng.below(sides) + 1;
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} rolled a d{sides}: {value}"),
    );

    Ok(())
}

pub(super) fn flip_coin(
    state: &mut RoomState,
    actor: SeatId,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let heads = rng.below(2) == 0;
    let face = if heads { "heads" } else { "tails" };
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} flipped a coin: {face}"),
    );

    Ok(())
}

/// The one action a finished game and an out seat still allow.
pub(super) fn chat(
    state: &mut RoomState,
    actor: SeatId,
    text: String,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let text = text.trim().to_string();
    let length = text.chars().count();
    if length == 0 || length > MAX_CHAT {
        return Err(ActionError::Invalid("that message is out of bounds"));
    }
    push_log(state, now, LogKind::Chat, Some(actor), text);

    Ok(())
}

/// The actor drops out; the last seat standing wins. When the game goes on and the actor
/// held the turn, the turn moves on exactly as a pass would ([`advance_turn`]: the next seat
/// still in, `Untap`, the count +1) — an out seat can't act, so leaving the turn on it would
/// strand the table. Still one log line: "… conceded — Cara's turn (turn 4)".
///
/// The conceding seat's hand stays where it is but goes back to hidden: every card it had
/// revealed to the table or shown to other seats is concealed (`table::conceal`) — an out
/// seat can no longer act, so it could never stop revealing or showing them. A card that was
/// revealed to the table goes in every other viewer's `removed`; one only shown privately
/// goes in `removed` for the seats it was shown to and nobody else (`Changes::private_to`),
/// exactly as a `show_hand` stop would. Showing a hand *to* an out seat stays allowed: it
/// still watches.
pub(super) fn concede(
    state: &mut RoomState,
    actor: SeatId,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let pos = require_seat(state, actor)?;
    state.seats[pos].out = true;
    changes.seats.insert(actor);
    for id in state.seats[pos].hand.clone() {
        if let Some(card) = state.cards.get_mut(&id)
            && (card.revealed || !card.shown_to.is_empty())
        {
            // A card only ever shown privately: its id goes to the seats that saw it, no one
            // else (a public card was everyone's, so everyone forgets it).
            if !card.revealed {
                changes
                    .private_to
                    .insert(id, card.shown_to.iter().copied().collect());
            }
            conceal(card);
            changes.cards.insert(id);
        }
    }
    let alive: Vec<usize> = (0..state.seats.len())
        .filter(|i| !state.seats[*i].out)
        .collect();
    let text = if alive.len() == 1 {
        let winner = state.seats[alive[0]].id;
        let winner_name = state.seats[alive[0]].name.clone();
        state.status = RoomStatus::Finished;
        state.winner = Some(winner);
        changes.seats.insert(winner);
        format!("{who} conceded — {winner_name} wins")
    } else if !alive.is_empty() && state.turn.active_seat == Some(actor) {
        match advance_turn(state) {
            Some((next_name, number)) => {
                format!("{who} conceded — {next_name}'s turn (turn {number})")
            }
            None => format!("{who} conceded"),
        }
    } else {
        format!("{who} conceded")
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Host only: finish the game, optionally naming a winner.
pub(super) fn end_game(
    state: &mut RoomState,
    actor: SeatId,
    winner: Option<SeatId>,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    require_host(state, actor)?;
    let winner_name = match winner {
        Some(seat) => {
            let pos = seat_pos(state, seat).ok_or(ActionError::NoSuchSeat)?;
            Some(state.seats[pos].name.clone())
        }
        None => None,
    };
    state.status = RoomStatus::Finished;
    state.winner = winner;
    let text = match winner_name {
        Some(name) => format!("{who} ended the game — {name} wins"),
        None => format!("{who} ended the game"),
    };
    push_log(state, now, LogKind::System, Some(actor), text);

    Ok(())
}
