//! The actions that change a permanent rather than move it: tapping, counters, faces,
//! attachments, changing controller, and the two ways a new card appears on the table
//! (a token typed in at the table, and a copy of something already there).
//!
//! Every one of these starts with the same ownership question — [`controlled`] — and most
//! then insist on the battlefield, which is the only zone where these concepts mean
//! anything. The exceptions: counters (and a commander's cast count) are recorded on a card in
//! any public zone — but never on a face-down card in exile — and `set_face_down` works in
//! exile too, where `let_look` hands the look at a face-down exiled card to another seat.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

use crate::play::engine::layout::{auto_slot, row_for};
use crate::play::engine::log::{hidden_label, public_name, push_log, zone_label};
use crate::play::engine::players::counter_name_fits;
use crate::play::engine::table::{
    clamp01, controlled, holder_of, known_card, remove_from_zone, require_seat, seat_name,
    seat_pos, set_revealed, tracked_card,
};
use crate::play::engine::{
    ActionError, Changes, MAX_SEAT_TOKENS, MAX_TOKEN_COUNT, MAX_TOTAL, valid_delta,
};
use crate::play::rng::PlayRng;
use crate::play::types::{
    CardDef, CardFace, CardId, CardInstance, LogKind, MAX_CARD_COUNTERS, MAX_COMMANDER_CASTS,
    MAX_COUNTER_NAME, RoomState, SeatId, Zone,
};
use crate::play::view::{sees_def, shown_library_cards};

/// A typed-in token's name / type line bound.
const MAX_TOKEN_TEXT: usize = 120;
/// A token's catalog id, when one was picked from the search (an `external_id`, never long).
const MAX_TOKEN_CARD_ID: usize = 64;
/// A typed-in token's power/toughness (`10/10`, `*/*`).
const MAX_TOKEN_PT: usize = 16;
/// The colour letters a token may carry, at most one of each.
const COLOR_LETTERS: [&str; 5] = ["W", "U", "B", "R", "G"];
/// How far each extra copy of a token made *at a given position* is nudged so a stack of
/// them is separable (without a position each copy takes its own slot instead).
const TOKEN_SPREAD: f32 = 0.02;
/// The game slug an empty table falls back to when a token is made before any card exists.
const DEFAULT_GAME: &str = "mtg";

/// Drag a permanent around its controller's battlefield. Deliberately not logged.
pub(super) fn set_position(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    x: f32,
    y: f32,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let instance = controlled(state, card, actor)?;
    if instance.zone != Zone::Battlefield {
        return Err(ActionError::WrongZone);
    }
    if let Some(instance) = state.cards.get_mut(&card) {
        instance.x = clamp01(x);
        instance.y = clamp01(y);
    }
    changes.cards.insert(card);

    Ok(())
}

pub(super) fn tap(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    tapped: bool,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let instance = on_own_battlefield(state, card, actor)?;
    let label = hidden_label(instance);
    if let Some(instance) = state.cards.get_mut(&card) {
        instance.tapped = tapped;
    }
    changes.cards.insert(card);
    let verb = if tapped { "tapped" } else { "untapped" };
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} {verb} {label}"),
    );

    Ok(())
}

/// Untap everything the actor controls.
pub(super) fn untap_all(
    state: &mut RoomState,
    actor: SeatId,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let ids: Vec<CardId> = state
        .cards
        .values()
        .filter(|c| c.zone == Zone::Battlefield && c.controller == actor && c.tapped)
        .map(|c| c.id)
        .collect();
    for id in ids {
        if let Some(card) = state.cards.get_mut(&id) {
            card.tapped = false;
        }
        changes.cards.insert(id);
    }
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} untapped everything"),
    );

    Ok(())
}

/// Transform / flip a double-faced card; a single-faced one just turns over. Deliberately
/// not battlefield-only — reading the back of an MDFC in hand is the common case.
/// Not in a sideboard, though: its owner already sees both faces there, and a turn the table
/// can't see would only put a hidden card's id in everyone else's patch.
///
/// **A card the table can't read** (`log::public_name` is `None`: an unrevealed hand card — one
/// shown to a seat included — or a face-down permanent) is turned as a private read of its
/// other face: the version moves, but **no log line** is written (the engine's "at most one"),
/// because "transformed" vs "turned over" would tell the table whether the hidden card is
/// double-faced — and since a client offers "Transform" only for a card that has a back, so
/// would any line at all. Nor does its id reach a viewer who can't read it: it is listed in
/// `Changes::readers_only`, so `view::patch_for` sends it to the viewers who may read it (its
/// owner, a seat it is shown to, the controller of a face-down permanent) and tells nobody
/// else anything — no id in `removed` (a hand id they once saw land there would say *which*
/// card was turned), and no unchanged scrubbed view of a face-down permanent (which would say
/// which permanent was turned). All the rest of the table sees is the version moving. A
/// publicly readable card keeps its line. A face-down card in exile is refused outright
/// (below).
pub(super) fn toggle_face(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let instance = controlled(state, card, actor)?;
    // Not in a sideboard; and a face-down card in exile has no face to show — the log's
    // "transformed" / "turned over" would tell the table whether it is double-faced.
    if instance.zone == Zone::Sideboard || (instance.zone == Zone::Exile && instance.face_down) {
        return Err(ActionError::WrongZone);
    }
    let name = public_name(instance);
    let mut flipped = false;
    if let Some(instance) = state.cards.get_mut(&card)
        && instance.def.faces.len() > 1
    {
        instance.face_index = u8::from(instance.face_index == 0);
        flipped = true;
    }
    changes.cards.insert(card);
    let Some(name) = name else {
        // A private read: no line, and no id for anyone who can't see the card.
        changes.readers_only.insert(card);
        return Ok(());
    };
    let text = if flipped {
        format!("{who} transformed {name}")
    } else {
        format!("{who} turned {name} over")
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Turn a card face down or face up in place: a permanent (its controller), or an exiled
/// card. In exile, turning a face-up card face down (its owner — a face-up exiled card
/// answers to its owner alone) makes the actor its `visible_to` seat; turning a face-down
/// one face up (its owner or its `visible_to` seat) makes it public and ends the look.
pub(super) fn set_face_down(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    face_down: bool,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let instance = controlled(state, card, actor)?;
    let zone = instance.zone;
    if !matches!(zone, Zone::Battlefield | Zone::Exile) {
        return Err(ActionError::WrongZone);
    }
    let was_face_down = instance.face_down;
    // Going face down, the label is what the table can see *now* — so an already-hidden
    // card is not named on the way down (and a face-up one, public until this action, is).
    // Coming face up, the card becomes public with this very action, so it is named.
    let label = if face_down {
        hidden_label(instance)
    } else {
        instance.def.name.clone()
    };
    if let Some(instance) = state.cards.get_mut(&card) {
        instance.face_down = face_down;
        if face_down {
            instance.face_index = 0;
        }
        if zone == Zone::Exile {
            // A card turned down in exile: the actor (its owner) is the one who may look —
            // one already face down keeps whoever may look. Face up, nobody needs to.
            instance.visible_to = match (face_down, was_face_down) {
                (true, true) => instance.visible_to,
                (true, false) => Some(actor),
                (false, _) => None,
            };
            // A face-down exiled card carries no counters (none may be put on it, and every
            // non-looker's scrubbed view shows none): turning one down sheds the counters it
            // had face up, so the looker's view can't differ from the others' by them and they
            // don't come back when it is turned up. (`commander_casts` is not a counter: it is
            // kept, and hidden by the scrub.)
            if face_down {
                instance.counters.clear();
            }
        }
    }
    changes.cards.insert(card);
    let verb = if face_down { "face down" } else { "face up" };
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} turned {label} {verb}"),
    );

    Ok(())
}

/// Hand the look at a face-down card in exile to another seat (`Some`), to the actor itself,
/// or to nobody (`None`). Its owner or its current `visible_to` seat only ([`controlled`]);
/// anything but a face-down exiled card is `WrongZone`, a seat that isn't at the table
/// `NoSuchSeat`, a seat out of the game `Invalid` — the rule `give_control` and `set_active`
/// apply to a seat they name (a looker who concedes later keeps the look: the card is still
/// exiled, and its owner can take it back). Handing the look to whoever already has it is
/// refused with an "already …" `Invalid`, like every no-op. The log names the seats, never the
/// card.
pub(super) fn let_look(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    seat: Option<SeatId>,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let instance = controlled(state, card, actor)?;
    if instance.zone != Zone::Exile || !instance.face_down {
        return Err(ActionError::WrongZone);
    }
    let current = instance.visible_to;
    if let Some(seat) = seat {
        let pos = require_seat(state, seat)?;
        if state.seats[pos].out {
            return Err(ActionError::Invalid("that seat is out of the game"));
        }
    }
    if current == seat {
        return Err(ActionError::Invalid(match seat {
            Some(seat) if seat == actor => "you may already look at that card",
            Some(_) => "that seat may already look at that card",
            None => "nobody may look at that card already",
        }));
    }
    if let Some(instance) = state.cards.get_mut(&card) {
        instance.visible_to = seat;
    }
    changes.cards.insert(card);
    let text = match seat {
        Some(seat) if seat == actor => {
            format!("{who} may now look at a face-down card in exile")
        }
        Some(seat) => {
            let name = seat_name(state, seat);
            format!("{who} let {name} look at a face-down card in exile")
        }
        None => format!("{who} let nobody look at a face-down card in exile"),
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Add `delta` to a named counter on a card; a result at or below zero removes it, and the
/// total clamps at [`MAX_TOTAL`]. Any **public** zone — the battlefield, a graveyard, exile,
/// the command zone (a suspended card's time counters, an exiled card with an ability that
/// counts them; a companion there too) — never a hand, a library or a sideboard: counters
/// there would be bookkeeping nobody can check, and the log line would have to name a card the
/// table was never shown. Off the battlefield the card's controller is its owner, so only the
/// owner counts on it. Every zone change clears them (`moves`), so a card only ever carries the
/// counters of where it is.
pub(super) fn counter(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    name: String,
    delta: i32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let trimmed = counter_step(&name, delta)?;
    let instance = countable(state, card, actor)?;
    // A step the floor or the ceiling swallows whole would log a change that never happened.
    let Some((before, total)) = counter_change(instance, &trimmed, delta)? else {
        return Err(unchanged_counter(delta));
    };
    let label = hidden_label(instance);
    if let Some(instance) = state.cards.get_mut(&card) {
        set_counter(instance, &trimmed, total);
    }
    changes.cards.insert(card);
    let step = total.abs_diff(before);
    let text = format!(
        "{} ({total})",
        counter_text(&who, total > before, step, &trimmed, &label)
    );
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// "Alice added 2 +1/+1 counters on {target}" — the counter line's stem, shared with the
/// batch (`counter_cards`), which names its cards through `log::batch_targets`.
pub(super) fn counter_text(who: &str, up: bool, step: u32, name: &str, target: &str) -> String {
    let verb = if up { "added" } else { "removed" };
    let plural = if step == 1 { "" } else { "s" };
    format!("{who} {verb} {step} {name} counter{plural} on {target}")
}

/// The check `tap` (and `tap_cards`) makes of each card: one the actor controls
/// ([`controlled`]), on the battlefield (`WrongZone` otherwise).
pub(super) fn on_own_battlefield(
    state: &RoomState,
    card: CardId,
    actor: SeatId,
) -> Result<&CardInstance, ActionError> {
    let instance = controlled(state, card, actor)?;
    if instance.zone != Zone::Battlefield {
        return Err(ActionError::WrongZone);
    }
    Ok(instance)
}

/// The check `counter` (and `counter_cards`) makes of each card: the view's readability rule
/// first (`tracked_card`; a face-down card in exile is refused there, by who is asking alone),
/// then who may count on it — the controller on the battlefield, the owner everywhere else
/// (`holder_of`).
pub(super) fn countable(
    state: &RoomState,
    card: CardId,
    actor: SeatId,
) -> Result<&CardInstance, ActionError> {
    let instance = tracked_card(state, card, actor)?;
    if holder_of(instance) != actor {
        return Err(ActionError::NotYourCard);
    }
    Ok(instance)
}

/// A counter step's shape, checked before any card is looked at: the trimmed name
/// (1..=[`MAX_COUNTER_NAME`] chars) and a [`valid_delta`] — bounded before any arithmetic:
/// `i32::MIN.abs()` panics, and an unbounded step would overflow the total it is added to.
pub(super) fn counter_step(name: &str, delta: i32) -> Result<String, ActionError> {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_COUNTER_NAME {
        return Err(ActionError::Invalid("that counter name is out of bounds"));
    }
    if !valid_delta(delta) {
        return Err(ActionError::Invalid("that counter change is out of bounds"));
    }
    Ok(trimmed)
}

/// What a (shape-checked) step does to one card: `(before, after)`, or `None` when it changes
/// nothing (the single `counter` refuses that, a `counter_cards` batch skips the card). A step
/// that puts a **new** name on the card — one it does not carry — is held to the bounds every
/// stored counter name keeps (`players::counter_name_fits`: no control character, at most
/// [`MAX_PLAYER_COUNTER_NAME_BYTES`](crate::play::types::MAX_PLAYER_COUNTER_NAME_BYTES) bytes)
/// and refused past [`MAX_CARD_COUNTERS`] names on the card; a name the card already carries
/// always moves, so a table saved before those bounds keeps working. Both refusals are
/// [`ActionError::Invalid`] — a batch refuses whole on them (never a skip: the card *would*
/// change).
pub(super) fn counter_change(
    card: &CardInstance,
    name: &str,
    delta: i32,
) -> Result<Option<(i32, i32)>, ActionError> {
    let before = card.counters.get(name).copied().unwrap_or(0);
    let total = counter_total(before, delta);
    if total == before {
        return Ok(None);
    }
    if before == 0 {
        if !counter_name_fits(name) {
            return Err(ActionError::Invalid("that counter name is out of bounds"));
        }
        if card.counters.len() >= MAX_CARD_COUNTERS {
            return Err(ActionError::Invalid(
                "a card can carry at most 12 kinds of counter",
            ));
        }
    }
    Ok(Some((before, total)))
}

/// A counter's total after a (validated) step: saturating, floored at 0, capped at
/// [`MAX_TOTAL`]. Equal to `before` when the step changes nothing.
pub(super) fn counter_total(before: i32, delta: i32) -> i32 {
    before.saturating_add(delta).clamp(0, MAX_TOTAL)
}

/// The refusal of a step that would change nothing (removing a counter the card doesn't have,
/// adding at the ceiling) — the single `counter`'s and a `counter_cards` batch's alike.
pub(super) fn unchanged_counter(delta: i32) -> ActionError {
    ActionError::Invalid(if delta > 0 {
        "that counter is already at its maximum"
    } else {
        "that card has none of that counter to remove"
    })
}

/// Write a counter's new total (0 removes it).
pub(super) fn set_counter(instance: &mut CardInstance, name: &str, total: i32) {
    if total == 0 {
        instance.counters.remove(name);
    } else {
        instance.counters.insert(name.to_string(), total);
    }
}

/// Record a cast of the actor's own commander from the command zone (or take one back):
/// `commander_casts` moves by `delta`, floored at 0 and capped at [`MAX_COMMANDER_CASTS`]. The
/// **owner's** to record wherever the card sits — the tax is the owner's even while someone
/// else controls the permanent — and only on a commander in a public zone, face up (a
/// face-down card's casts are hidden from the table, so they are not changed blind either).
pub(super) fn commander_cast(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    delta: i32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    if !valid_delta(delta) {
        return Err(ActionError::Invalid(
            "that cast count change is out of bounds",
        ));
    }
    // The view's readability rule first (`tracked_card`: an unreadable card is `NoSuchCard`,
    // a readable one in a hidden zone — a revealed library top included — `WrongZone`, a
    // face-down card in exile refused by who is asking alone), then the owner's alone,
    // wherever the card sits — and only then anything about the card (face down, a commander,
    // a no-op), so no refusal says what a hidden card is.
    let instance = tracked_card(state, card, actor)?;
    if instance.owner != actor {
        return Err(ActionError::NotYourCard);
    }
    if instance.face_down {
        return Err(ActionError::Invalid("that card is face down"));
    }
    if !instance.def.is_commander {
        return Err(ActionError::Invalid("that card isn't a commander"));
    }
    let before = instance.commander_casts;
    let casts = before.saturating_add(delta).clamp(0, MAX_COMMANDER_CASTS);
    if casts == before {
        return Err(ActionError::Invalid(if delta > 0 {
            "that cast count is already at its maximum"
        } else {
            "that commander hasn't been cast"
        }));
    }
    let label = hidden_label(instance);
    if let Some(instance) = state.cards.get_mut(&card) {
        instance.commander_casts = casts;
    }
    changes.cards.insert(card);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!(
            "{who} has cast {label} from the command zone {casts} time{} (tax {})",
            if casts == 1 { "" } else { "s" },
            casts * 2
        ),
    );

    Ok(())
}

/// Show a hand card to the table (or stop showing it). The one action that names a hand
/// card in the log on purpose — showing it *is* the action — and only in that direction:
/// stopping says "a card", because the card goes back to being hidden.
pub(super) fn reveal(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    revealed: bool,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let instance = controlled(state, card, actor)?;
    if instance.zone != Zone::Hand {
        return Err(ActionError::WrongZone);
    }
    // Not `hidden_label`: this action is what makes the card public.
    let name = instance.def.name.clone();
    set_revealed(state, card, revealed, changes);
    // Re-sent even when the flag was already so (this action has never refused that).
    changes.cards.insert(card);
    changes.seats.insert(actor);
    let text = if revealed {
        format!("{who} revealed {name} from their hand")
    } else {
        format!("{who} stopped revealing a card")
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Attach to another battlefield card, or detach (`to: None`).
pub(super) fn attach(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    to: Option<CardId>,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let instance = controlled(state, card, actor)?;
    if instance.zone != Zone::Battlefield {
        return Err(ActionError::WrongZone);
    }
    let label = hidden_label(instance);
    let target_label = match to {
        None => None,
        Some(target) => {
            if target == card {
                return Err(ActionError::Invalid("a card can't attach to itself"));
            }
            // A card the actor's view lacks (another seat's hand or sideboard card, an unshown
            // library card) answers like an id that never existed.
            let other = known_card(state, target, actor)?;
            if other.zone != Zone::Battlefield {
                return Err(ActionError::WrongZone);
            }
            if attachment_loops(state, target, card) {
                return Err(ActionError::Invalid("that would attach in a loop"));
            }
            Some(hidden_label(other))
        }
    };
    if let Some(instance) = state.cards.get_mut(&card) {
        instance.attached_to = to;
    }
    changes.cards.insert(card);
    let text = match target_label {
        Some(target) => format!("{who} attached {label} to {target}"),
        None => format!("{who} unattached {label}"),
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Gain control of a battlefield card another seat controls.
pub(super) fn take_control(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    x: Option<f32>,
    y: Option<f32>,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    // A card the actor's view lacks (another seat's hand or sideboard card, an unshown library
    // card) answers like an id that never existed — before the zone answer.
    let instance = known_card(state, card, actor)?;
    if instance.zone != Zone::Battlefield {
        return Err(ActionError::WrongZone);
    }
    if instance.controller == actor {
        return Err(ActionError::Invalid("you already control that card"));
    }
    let from = instance.controller;
    let label = hidden_label(instance);
    change_controller(state, card, from, actor, x, y, changes);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} took control of {label}"),
    );

    Ok(())
}

/// Hand a battlefield card the actor controls to seat `to` — the giving direction of
/// [`take_control`], through the same [`change_controller`] body, so whatever one does to
/// the card the other does too. The receiver must be another seat ([`ActionError::Invalid`]
/// for the actor itself), a real one ([`ActionError::NoSuchSeat`]) and still in the game
/// ([`ActionError::Invalid`] for a seat that is `out` — it can't act on the card any more).
/// No position: the card takes the first free slot of its row on the receiver's board.
///
/// A face-down card stays face down: the view shows a face-down permanent whole to its
/// **controller** only (`view::sees_def`), so from here on the receiver sees what it is and
/// every other seat — the giver included — sees an id with no `def`; the log says "a
/// face-down card".
pub(super) fn give_control(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    to: SeatId,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let instance = controlled(state, card, actor)?;
    if instance.zone != Zone::Battlefield {
        return Err(ActionError::WrongZone);
    }
    let label = hidden_label(instance);
    if to == actor {
        return Err(ActionError::Invalid("you already control that card"));
    }
    let receiver = require_seat(state, to)?;
    if state.seats[receiver].out {
        return Err(ActionError::Invalid("that seat is out of the game"));
    }
    let to_name = state.seats[receiver].name.clone();
    change_controller(state, card, actor, to, None, None, changes);
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} gave control of {label} to {to_name}"),
    );

    Ok(())
}

/// The one body of a change of control, after the caller has validated it: lift a battlefield
/// card out of `from`'s battlefield and put it on `to`'s at `x`/`y` (with neither, the first
/// free slot of its row, read off the face the table sees — a face-down card is a creature).
/// Only `controller` and the position change: ownership never moves, and tapped state,
/// counters, face, face-down-ness and attachments (both the card's own `attached_to` and
/// whatever is attached to it) are left exactly as they were.
fn change_controller(
    state: &mut RoomState,
    card: CardId,
    from: SeatId,
    to: SeatId,
    x: Option<f32>,
    y: Option<f32>,
    changes: &mut Changes,
) {
    let Some(instance) = state.cards.get(&card) else {
        return;
    };
    let row = row_for(&instance.def, instance.face_index, instance.face_down);
    let (x, y) = match (x, y) {
        (None, None) => auto_slot(state, to, row, Some(card)),
        (x, y) => (clamp01(x.unwrap_or(0.5)), clamp01(y.unwrap_or(0.5))),
    };
    remove_from_zone(state, from, Zone::Battlefield, card);
    if let Some(instance) = state.cards.get_mut(&card) {
        instance.controller = to;
        instance.x = x;
        instance.y = y;
    }
    if let Some(pos) = seat_pos(state, to) {
        state.seats[pos].battlefield.push(card);
    }
    changes.cards.insert(card);
    changes.seats.insert(from);
    changes.seats.insert(to);
}

/// Mint `count` identical tokens on the actor's battlefield.
///
/// Every field is free text a client typed, so every field is bounded here: the name
/// (1..=[`MAX_TOKEN_TEXT`] after trim), the catalog id it claims to be
/// ([`MAX_TOKEN_CARD_ID`]), the type line ([`MAX_TOKEN_TEXT`]), the power/toughness
/// ([`MAX_TOKEN_PT`]) and the colours (letters from [`COLOR_LETTERS`], deduplicated, so at
/// most five). A token lives in `state.cards` and rides every snapshot to every viewer —
/// an unbounded one would be a cheap way to make the table unusable for everyone — so a seat's
/// live tokens are bounded too ([`check_token_room`], copies included).
#[allow(clippy::too_many_arguments)]
pub(super) fn create_token(
    state: &mut RoomState,
    actor: SeatId,
    name: String,
    card_id: Option<String>,
    type_line: Option<String>,
    power_toughness: Option<String>,
    colors: Vec<String>,
    x: Option<f32>,
    y: Option<f32>,
    count: u32,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let name = name.trim().to_string();
    if name.is_empty() || name.chars().count() > MAX_TOKEN_TEXT {
        return Err(ActionError::Invalid("that token name is out of bounds"));
    }
    if !(1..=MAX_TOKEN_COUNT).contains(&count) {
        return Err(ActionError::Invalid("make between 1 and 20 tokens"));
    }
    if let Some(line) = &type_line
        && line.chars().count() > MAX_TOKEN_TEXT
    {
        return Err(ActionError::Invalid("that type line is too long"));
    }
    if let Some(id) = &card_id
        && id.chars().count() > MAX_TOKEN_CARD_ID
    {
        return Err(ActionError::Invalid("that card id is too long"));
    }
    // A blank id is no id: it would claim an image (`has_image`) the SPA can't address.
    let card_id = card_id.filter(|id| !id.trim().is_empty());
    if let Some(pt) = &power_toughness
        && pt.chars().count() > MAX_TOKEN_PT
    {
        return Err(ActionError::Invalid("that power/toughness is too long"));
    }
    let colors = dedup_colors(colors)?;
    let pos = require_seat(state, actor)?;
    check_token_room(state, actor, count)?;
    let has_image = card_id.is_some();
    let def = CardDef {
        card_id,
        game: table_game(state),
        name: name.clone(),
        faces: vec![CardFace {
            name: name.clone(),
            mana_cost: None,
            type_line: type_line.clone(),
            oracle_text: None,
            power: None,
            toughness: None,
            loyalty: None,
        }],
        back_image: false,
        has_image,
        colors,
        cmc: None,
        is_commander: false,
        is_token: true,
        is_companion: false,
        is_sideboard: false,
    };
    // No position: each copy takes the next free slot of the token's row (the previous copy
    // is on the board by then, so they line up side by side). A position given keeps the
    // small cascade from that point.
    let row = row_for(&def, 0, false);
    let explicit = match (x, y) {
        (None, None) => None,
        (x, y) => Some((x.unwrap_or(0.5), y.unwrap_or(0.5))),
    };
    for i in 0..count {
        let (x, y) = match explicit {
            Some((x, y)) => (clamp01(x + TOKEN_SPREAD * i as f32), clamp01(y)),
            None => auto_slot(state, actor, row, None),
        };
        let id = rng.card_id(&state.cards);
        let instance = CardInstance {
            id,
            def: def.clone(),
            owner: actor,
            controller: actor,
            zone: Zone::Battlefield,
            tapped: false,
            face_down: false,
            face_index: 0,
            revealed: false,
            shown_to: Vec::new(),
            counters: BTreeMap::new(),
            x,
            y,
            attached_to: None,
            power_toughness: power_toughness.clone(),
            visible_to: None,
            commander_casts: 0,
        };
        state.cards.insert(id, instance);
        state.seats[pos].battlefield.push(id);
        changes.cards.insert(id);
    }
    changes.seats.insert(actor);
    let text = if count == 1 {
        format!("{who} created a {name} token")
    } else {
        format!("{who} created {count} {name} tokens")
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Copy, as a token under the actor's control, any card the actor can **see** in a public
/// zone: a battlefield, graveyard, exile or command zone, any seat's.
///
/// What the actor may copy is exactly what the view lets it read — [`sees_def`], the one
/// predicate `view::card_view_with` filters with, given the same shown-library-top set — so a
/// card whose `def` the actor may not see (another seat's face-down permanent, another seat's
/// unrevealed hand card, any library card outside its owner's shown top) answers
/// [`ActionError::NoSuchCard`], the very answer a made-up id gets: refusing it any other way
/// would turn the copy into an oracle over what the view hides. A card it may see but that
/// sits in a hand (its own, one revealed to the table, or one shown to the actor alone by
/// `show_hand`) is [`ActionError::WrongZone`]: a copied
/// spell has been cast, so on this table it is on a battlefield or in a graveyard already,
/// and copying out of a hand would only ever show the table a hidden card. The same for the
/// actor's **own** sideboard card (another seat's is `NoSuchCard`, above all) and for a card
/// shown on top of a library (`reveal_top` / `keep_top_revealed`): readable by every seat, but
/// not clonable — the copy's zones are the four public ones, never "any card it can read".
///
/// The copy carries the source's `def` (as a token, never a commander) and — only when the
/// source is on a battlefield — its `face_index`, its typed `power_toughness` override and,
/// for the actor's own face-down permanent, its face-down-ness (a copy must not be a way to
/// show the table what the original is; the log then says "a face-down card"). Never its
/// counters, attachments or tapped state: this is a manual table, add those by hand. The
/// copy is the actor's (owner and controller); a copy of the actor's own permanent lands
/// beside it, anything else takes the first free slot of its row on the actor's battlefield.
/// It is a token, so leaving the battlefield deletes it.
///
/// A **face-down card in exile** follows the same one rule: [`sees_def`] lets only its
/// `visible_to` seat read it, so everyone else — its owner too, when the owner may not look —
/// gets `NoSuchCard`, exactly like a face-down permanent of another seat's. The seat that may
/// look may copy it, and the copy — a face-up token, public like every copy of a card off the
/// battlefield — shows the table what the card is: the looker chose to reveal it, as turning
/// it face up would, so the log names it too (never "a face-down card" beside a named token).
/// The original stays face down, its `visible_to` untouched.
pub(super) fn clone_card(
    state: &mut RoomState,
    actor: SeatId,
    card: CardId,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    let who = seat_name(state, actor);
    let instance = state.cards.get(&card).ok_or(ActionError::NoSuchCard)?;
    // A card the actor may not read answers like an id that never existed — checked first,
    // ahead of any zone answer (another seat's sideboard or unrevealed hand card included).
    // `shown_library_cards` is the view's own set: a card on top of a library that its owner
    // shows the table (`view::shown_top`) is readable by every seat, exactly as the view
    // renders it — so an unshown library card stays `NoSuchCard` (no existence oracle) while
    // a shown one gets the zone answer below.
    let shown = shown_library_cards(state);
    if !sees_def(instance, Some(actor), &shown) {
        return Err(ActionError::NoSuchCard);
    }
    // Copying is limited to the public zones — battlefield, graveyard, exile, command —
    // **not** "any card whose def the actor can see". A readable card in a hidden zone is
    // `WrongZone`: a hand card (its owner's, revealed, or shown to the actor by `show_hand`),
    // the actor's own sideboard card (a token copied from it would show the table a hidden
    // card, and nothing but a move applies there), and a library card shown on top (`reveal_top` / `keep_top_revealed`):
    // readable by everyone, but a library is not a zone a copy comes out of. Exhaustive on
    // purpose — a new zone is decided here.
    match instance.zone {
        Zone::Hand | Zone::Library | Zone::Sideboard => return Err(ActionError::WrongZone),
        Zone::Battlefield | Zone::Graveyard | Zone::Exile | Zone::Command => {}
    }
    let pos = require_seat(state, actor)?;
    check_token_room(state, actor, 1)?;
    let mut def = instance.def.clone();
    def.is_token = true;
    def.is_commander = false;
    def.is_companion = false;
    def.is_sideboard = false;
    // A face-down exiled card is readable here only by its `visible_to` seat (`sees_def`
    // above), and its copy is public: the copy reveals it, so the line names it.
    let label = if instance.zone == Zone::Exile && instance.face_down {
        instance.def.name.clone()
    } else {
        hidden_label(instance)
    };
    let on_battlefield = instance.zone == Zone::Battlefield;
    let beside_own = on_battlefield && instance.controller == actor;
    let (face_down, face_index, power_toughness) = if on_battlefield {
        (
            instance.face_down,
            instance.face_index,
            instance.power_toughness.clone(),
        )
    } else {
        (false, 0, None)
    };
    let text = if beside_own {
        format!("{who} copied {label}")
    } else if on_battlefield {
        format!(
            "{who} copied {}'s {label}",
            seat_name(state, instance.controller)
        )
    } else if instance.owner == actor {
        format!(
            "{who} copied {label} from their {}",
            zone_label(instance.zone)
        )
    } else {
        format!(
            "{who} copied {label} from {}'s {}",
            seat_name(state, instance.owner),
            zone_label(instance.zone)
        )
    };
    let (x, y) = if beside_own {
        (clamp01(instance.x + TOKEN_SPREAD), clamp01(instance.y))
    } else {
        auto_slot(state, actor, row_for(&def, face_index, face_down), None)
    };
    let id = rng.card_id(&state.cards);
    let copy = CardInstance {
        id,
        def,
        owner: actor,
        controller: actor,
        zone: Zone::Battlefield,
        tapped: false,
        face_down,
        face_index,
        revealed: false,
        shown_to: Vec::new(),
        counters: BTreeMap::new(),
        x,
        y,
        attached_to: None,
        power_toughness,
        visible_to: None,
        // A copy is a new object, and never a commander: it has been cast from nowhere.
        commander_casts: 0,
    };
    state.cards.insert(id, copy);
    state.seats[pos].battlefield.push(id);
    changes.cards.insert(id);
    changes.seats.insert(actor);
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Would `count` more tokens keep the actor's live tokens — the tokens it owns on the
/// battlefield, copies included (a token leaving the battlefield is deleted, so these are all
/// that exist) — within [`MAX_SEAT_TOKENS`]? A token rides every snapshot to every viewer: the
/// per-action bound ([`MAX_TOKEN_COUNT`]) alone, repeated at the socket's frame rate, would let
/// one seat grow the table without end. Refused [`ActionError::Invalid`], nothing made.
fn check_token_room(state: &RoomState, actor: SeatId, count: u32) -> Result<(), ActionError> {
    let live = state
        .cards
        .values()
        .filter(|c| c.def.is_token && c.owner == actor && c.zone == Zone::Battlefield)
        .count();
    if live + count as usize > MAX_SEAT_TOKENS {
        return Err(ActionError::Invalid(
            "a seat can have at most 400 tokens on the table",
        ));
    }
    Ok(())
}

/// The colour letters a token may carry: each one of [`COLOR_LETTERS`], at most one of
/// each, in the order given. Anything else is [`ActionError::Invalid`] rather than silently
/// dropped — a colour the table can't render is a client bug worth telling it about.
fn dedup_colors(colors: Vec<String>) -> Result<Vec<String>, ActionError> {
    let mut out: Vec<String> = Vec::with_capacity(COLOR_LETTERS.len());
    for color in colors {
        let letter = color.trim().to_uppercase();
        if !COLOR_LETTERS.contains(&letter.as_str()) {
            return Err(ActionError::Invalid("that isn't a colour"));
        }
        if !out.contains(&letter) {
            out.push(letter);
        }
    }
    Ok(out)
}

/// Would attaching something to `target` reach `card` again? Walks the `attached_to` chain.
fn attachment_loops(state: &RoomState, target: CardId, card: CardId) -> bool {
    let mut seen: BTreeSet<CardId> = BTreeSet::new();
    let mut at = Some(target);
    while let Some(id) = at {
        if id == card {
            return true;
        }
        if !seen.insert(id) {
            // An existing loop in the data: stop rather than spin.
            return true;
        }
        at = state.cards.get(&id).and_then(|c| c.attached_to);
    }
    false
}

/// The catalog game the table's cards come from; a token minted before any card exists
/// falls back to the default.
fn table_game(state: &RoomState) -> String {
    state
        .cards
        .values()
        .next()
        .map(|c| c.def.game.clone())
        .or_else(|| {
            state
                .seats
                .iter()
                .find_map(|s| s.deck.first().map(|d| d.game.clone()))
        })
        .unwrap_or_else(|| DEFAULT_GAME.to_string())
}
