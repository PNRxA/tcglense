//! What a seat does to itself and to the table's clock: life, its player counters, commander
//! damage taken, its seat flags, the table-wide designations (the monarch, the initiative,
//! day/night), whose turn it is, dice and chat, and the two ways a game ends.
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
use crate::play::engine::{MAX_DICE, MAX_DIE_SIDES, MIN_DIE_SIDES};
use crate::play::rng::PlayRng;
use crate::play::types::{
    DayNight, Designation, LogKind, MAX_CHAT, MAX_COUNTER_NAME, MAX_PLAYER_COUNTER_NAME_BYTES,
    MAX_PLAYER_COUNTERS, Phase, RoomState, RoomStatus, SeatFlag, SeatId,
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
    let verb = if life > before { "gained" } else { "lost" };
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} {verb} {} life ({life})", life.abs_diff(before)),
    );

    Ok(())
}

/// A player counter's name as the table stores it: trimmed, internal whitespace collapsed to
/// one space, lowercased — so "  Rad ", "rad" and "RAD" are one counter. `None` for a name
/// that is empty, longer than [`MAX_COUNTER_NAME`] characters or
/// [`MAX_PLAYER_COUNTER_NAME_BYTES`] UTF-8 bytes, or holds a control character.
pub(super) fn player_counter_name(raw: &str) -> Option<String> {
    // Checked on the raw text too: collapsing whitespace would swallow a tab or a newline.
    if raw.chars().any(char::is_control) {
        return None;
    }
    let name = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    counter_name_fits(&name).then_some(name)
}

/// The bounds every counter name the table stores is held to — 1..=[`MAX_COUNTER_NAME`]
/// characters, at most [`MAX_PLAYER_COUNTER_NAME_BYTES`] UTF-8 bytes, no control character —
/// shared by a player counter ([`player_counter_name`], after normalising) and a **new** name
/// on a card (`cards::counter_change`; a card counter name is stored as typed, trimmed).
pub(super) fn counter_name_fits(name: &str) -> bool {
    !name.chars().any(char::is_control)
        && (1..=MAX_COUNTER_NAME).contains(&name.chars().count())
        && name.len() <= MAX_PLAYER_COUNTER_NAME_BYTES
}

/// Any counter the seat wants to track, by a bounded free-text name ([`player_counter_name`];
/// [`PLAYER_COUNTERS`](crate::play::types::PLAYER_COUNTERS) are only the suggestions). The
/// result floors at zero (which removes the key) and clamps at [`MAX_TOTAL`]; a seat holds at
/// most [`MAX_PLAYER_COUNTERS`] names at once — a new one past that is refused, while an
/// existing one still moves.
pub(super) fn player_counter(
    state: &mut RoomState,
    actor: SeatId,
    name: String,
    delta: i32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let Some(name) = player_counter_name(&name) else {
        return Err(ActionError::Invalid("that counter name is out of bounds"));
    };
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
    if before == 0 && seat.counters.len() >= MAX_PLAYER_COUNTERS {
        return Err(ActionError::Invalid(
            "a seat can track at most 12 player counters",
        ));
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

/// Take (`held`) or give up a table-wide designation. Taking it moves it from whoever had it
/// (any seat still in the game may — `apply` already refused a seat that is out); giving it
/// up is its holder's alone. Nothing else happens: the monarch's draw and the initiative's
/// venture are the players' to do by hand.
pub(super) fn set_designation(
    state: &mut RoomState,
    actor: SeatId,
    designation: Designation,
    held: bool,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    require_seat(state, actor)?;
    let holder = state.table.holder(designation);
    let text = if held {
        if holder == Some(actor) {
            return Err(ActionError::Invalid("you already hold that"));
        }
        *state.table.holder_mut(designation) = Some(actor);
        match designation {
            Designation::Monarch => format!("{who} became the monarch"),
            Designation::Initiative => format!("{who} took the initiative"),
        }
    } else {
        if holder != Some(actor) {
            return Err(ActionError::Invalid("you don't hold that"));
        }
        *state.table.holder_mut(designation) = None;
        match designation {
            Designation::Monarch => format!("{who} is no longer the monarch"),
            Designation::Initiative => format!("{who} gave up the initiative"),
        }
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Turn one of the actor's own seat flags on or off.
pub(super) fn set_seat_flag(
    state: &mut RoomState,
    actor: SeatId,
    flag: SeatFlag,
    on: bool,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let pos = require_seat(state, actor)?;
    let flags = &mut state.seats[pos].flags;
    let changed = if on {
        flags.insert(flag)
    } else {
        flags.remove(&flag)
    };
    if !changed {
        return Err(ActionError::Invalid(match (flag, on) {
            (SeatFlag::CitysBlessing, true) => "you already have the city's blessing",
            (SeatFlag::CitysBlessing, false) => "you don't have the city's blessing",
        }));
    }
    changes.seats.insert(actor);
    let text = match (flag, on) {
        (SeatFlag::CitysBlessing, true) => format!("{who} has the city's blessing"),
        (SeatFlag::CitysBlessing, false) => format!("{who} no longer has the city's blessing"),
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Make it day, night, or neither — any seat still in the game.
pub(super) fn set_day_night(
    state: &mut RoomState,
    actor: SeatId,
    value: Option<DayNight>,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    require_seat(state, actor)?;
    if state.table.day_night == value {
        return Err(ActionError::Invalid(match value {
            Some(DayNight::Day) => "it is already day",
            Some(DayNight::Night) => "it is already night",
            None => "it is already neither day nor night",
        }));
    }
    state.table.day_night = value;
    let text = match value {
        Some(DayNight::Day) => format!("{who} made it day"),
        Some(DayNight::Night) => format!("{who} made it night"),
        None => format!("{who} cleared day/night"),
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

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

/// Roll `count` dice (missing = 1) — every result drawn here, all of them in one
/// [`LogKind::Random`] line; one die keeps its original wording.
pub(super) fn roll(
    state: &mut RoomState,
    actor: SeatId,
    sides: u32,
    count: Option<u32>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if !(MIN_DIE_SIDES..=MAX_DIE_SIDES).contains(&sides) {
        return Err(ActionError::Invalid("a die has between 2 and 1000 sides"));
    }
    let count = count.unwrap_or(1);
    if count == 0 || count > MAX_DICE {
        return Err(ActionError::Invalid("roll between 1 and 20 dice"));
    }
    let values: Vec<u32> = (0..count).map(|_| rng.below(sides) + 1).collect();
    let text = if let [value] = values[..] {
        format!("{who} rolled a d{sides}: {value}")
    } else {
        let total: u32 = values.iter().sum();
        let each: Vec<String> = values.iter().map(u32::to_string).collect();
        format!(
            "{who} rolled {count}d{sides}: {} (total {total})",
            each.join(", ")
        )
    };
    push_log(state, now, LogKind::Random, Some(actor), text);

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
        LogKind::Random,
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

/// The actor drops out; the last seat standing wins. A designation the seat held (the
/// monarch, the initiative) is left **unclaimed** — any seat still in may take it — and its
/// seat flags stay (it is greyed out). When the game goes on and the actor held the turn,
/// the turn moves on exactly as a pass would ([`advance_turn`]: the next seat still in,
/// `Untap`, the count +1) — an out seat can't act, so leaving the turn on it would strand
/// the table. Still one log line: "… conceded — the monarch is unclaimed — Cara's turn
/// (turn 4)".
///
/// The conceding seat's hand stays where it is but goes back to hidden: every card it had
/// revealed to the table or shown to other seats is concealed (`table::conceal`) — an out
/// seat can no longer act, so it could never stop revealing or showing them. A card that was
/// revealed to the table goes in every other viewer's `removed`; one only shown privately
/// goes in `removed` for the seats it was shown to and nobody else (`Changes::private_to`),
/// exactly as a `show_hand` stop would. Showing a hand *to* an out seat stays allowed: it
/// still watches. All of it — the concealing, the designations, the turn — is this one
/// action: one version, one log line.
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
    let mut released = Vec::new();
    for designation in [Designation::Monarch, Designation::Initiative] {
        let holder = state.table.holder_mut(designation);
        if *holder == Some(actor) {
            *holder = None;
            released.push(designation);
        }
    }
    let mut text = format!("{who} conceded");
    match released.as_slice() {
        [] => {}
        [Designation::Monarch] => text.push_str(" — the monarch is unclaimed"),
        [Designation::Initiative] => text.push_str(" — the initiative is unclaimed"),
        _ => text.push_str(" — the monarch and the initiative are unclaimed"),
    }
    let alive: Vec<usize> = (0..state.seats.len())
        .filter(|i| !state.seats[*i].out)
        .collect();
    if alive.len() == 1 {
        let winner = state.seats[alive[0]].id;
        let winner_name = state.seats[alive[0]].name.clone();
        state.status = RoomStatus::Finished;
        state.winner = Some(winner);
        changes.seats.insert(winner);
        text.push_str(&format!(" — {winner_name} wins"));
    } else if !alive.is_empty()
        && state.turn.active_seat == Some(actor)
        && let Some((next_name, number)) = advance_turn(state)
    {
        text.push_str(&format!(" — {next_name}'s turn (turn {number})"));
    }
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
