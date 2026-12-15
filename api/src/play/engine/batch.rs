//! The batch actions — `move_cards`, `tap_cards`, `counter_cards` — that act on many cards as
//! **one** action: one version, one log line, all or nothing. (Not to be confused with the MCP
//! `play_action`'s `actions` batch, `registry::apply_batch_for_caller`: that is up to 20
//! *actions* in a row, each its own version and log line, stopping at the first refusal — and
//! any of these three may be one of its steps.)
//!
//! None of them is a second implementation. Each card is checked by the very function its
//! single twin uses (`moves::check_move` for a move — control, the sideboard's `may_enter`, a
//! foreign sideboard or any library id as `NoSuchCard`; `cards::on_own_battlefield` for a tap
//! or a counter, with `cards::counter_step` for the counter's name and step), and changed by
//! the very body (`moves::relocate`, the one log-free move body; `cards::set_counter`). What a
//! batch adds is the order of operations: **validate every id, then mutate** — the list's
//! shape (1..=[`MAX_BATCH_CARDS`] distinct ids) first, then each card against the state
//! *before* the first change (every check reads only that card's own zone, owner, controller
//! and faces, which no other card's move changes, and the mutate phase cannot fail) — so one
//! bad id refuses the whole action before anything moved, and the engine's "a refused action
//! changes nothing" holds. And one line in the log, built by `log`'s batch helpers over the
//! same hiding predicates a single line uses (a count whenever any card is hidden or there are
//! more than `log::NAMED_BATCH_CAP`); a batch of one runs its single twin's own body, so it
//! logs exactly what that logs.
//!
//! Why one action and not N frames: a socket is limited to 20 frames a second (burst 40), so
//! "move my graveyard into my library" as N `move_card`s is throttled and, worse, half-applied
//! when one is refused or the connection drops between frames; every other viewer also sees N
//! versions and N log lines for what was one gesture.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::play::engine::cards::{
    countable, counter_change, counter_step, counter_text, on_own_battlefield, set_counter,
    unchanged_counter,
};
use crate::play::engine::log::{
    LibraryLanding, batch_move_text, batch_targets, hidden_label, library_position_phrase,
    move_name, public_name, push_log,
};
use crate::play::engine::moves::{
    check_move, check_placement, going_face_down, move_card_core, relocate,
};
use crate::play::engine::table::{holder_of, seat_name, seat_pos, zone_vec_mut};
use crate::play::engine::{ActionError, Changes};
use crate::play::rng::PlayRng;
use crate::play::types::{CardId, LogKind, MAX_BATCH_CARDS, Placement, RoomState, SeatId, Zone};
use crate::play::view::shown_library_cards;

/// The list's own shape, before any card is looked at: not empty, at most
/// [`MAX_BATCH_CARDS`], no id twice.
fn check_list(cards: &[CardId]) -> Result<(), ActionError> {
    if cards.is_empty() {
        return Err(ActionError::Invalid("no cards given"));
    }
    if cards.len() > MAX_BATCH_CARDS {
        return Err(ActionError::Invalid("that is too many cards at once"));
    }
    let unique: BTreeSet<CardId> = cards.iter().copied().collect();
    if unique.len() != cards.len() {
        return Err(ActionError::Invalid("those cards repeat"));
    }
    Ok(())
}

/// One card of a batch as it was before anything moved: what the log may call it, where it
/// came from, whose it is and whether the move turns it face down.
struct Before {
    label: Option<String>,
    from: Zone,
    /// The seat whose zone list held it (`table::holder_of`): the actor for a permanent, the
    /// owner elsewhere — not the actor for a face-down exiled card it may look at.
    holder: SeatId,
    owner: SeatId,
    down: bool,
}

/// Move many cards the actor controls to `zone`, as `move_card` moves one. No position and no
/// `face`: battlefield arrivals enter on their front face and take the auto-layout one at a
/// time, each placed card already on the board when the next is slotted, so none share a slot.
/// `face_down` follows the single move's one rule (`moves::going_face_down`): onto the
/// battlefield, or into exile — where each card lands face down with the actor as the one seat
/// that may look, exactly as `move_card` puts one there.
///
/// For an ordered zone (library, graveyard, exile, command) the list is the moved block's
/// final top-to-bottom order: `Top` (the default) leaves the first listed on top, `Bottom` the
/// last listed at the very bottom, and `FromTop(n)` puts the block in at that depth, the first
/// listed `n`-th from the top (clamped like a single move: a shorter zone takes the block at
/// its bottom, still in list order). The hand, the battlefield and the sideboard append in list
/// order. A card already in `zone` is moved as `move_card` moves it (taken out and put back at
/// the placement — or, on the battlefield, re-slotted and reset); a `FromTop` depth counts in
/// the zone as it stands **without the batch's own cards**, and each destination list (each
/// owner's zone: a borrowed permanent goes home) takes its cards as its own contiguous run
/// from that depth ([`place_block`]) — so a batch of one lands exactly where `move_card` puts
/// it.
///
/// A card may be **re-minted** by its own move (`relocate`: a hidden card going face down, a
/// face-down card going back into hiding). That re-keys that card alone — no other card of the
/// batch, which is why every card can still be checked against the pre-state — and rides
/// `Changes::reminted` exactly as for a single move, so every viewer's patch follows it; the
/// batch's own bookkeeping (the library landing) follows the new id too, and the log line
/// names no id at all.
#[allow(clippy::too_many_arguments)]
pub(super) fn move_cards(
    state: &mut RoomState,
    actor: SeatId,
    cards: Vec<CardId>,
    zone: Zone,
    placement: Option<Placement>,
    face_down: Option<bool>,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    check_list(&cards)?;
    check_placement(placement)?;
    for id in &cards {
        check_move(state, actor, *id, zone, face_down, None)?;
    }
    if let [id] = cards.as_slice() {
        // One card is exactly `move_card` (no position, no face): same body, same line.
        move_card_core(
            state, actor, *id, zone, placement, None, None, face_down, None, rng, now, changes,
        );
        return Ok(());
    }

    let who = seat_name(state, actor);
    let before: Vec<Before> = cards
        .iter()
        .filter_map(|id| state.cards.get(id))
        .map(|card| {
            let down = going_face_down(card.zone, card.face_down, zone, face_down);
            Before {
                label: move_name(&card.def.name, card.zone, zone, card.face_down, down),
                from: card.zone,
                holder: holder_of(card),
                owner: card.owner,
                down,
            }
        })
        .collect();
    // As `move_card_core` does: the shown library tops as the action began (no card of a batch
    // is a library card, so no move of it changes them), and every card was shown to the
    // actor, so a face-down exile arrival makes it the seat that may look.
    let shown = shown_library_cards(state);

    let ordered = matches!(
        zone,
        Zone::Library | Zone::Graveyard | Zone::Exile | Zone::Command
    );
    let placement = placement.unwrap_or(Placement::Top);
    // (index in the list, the placement that card goes in with), in the order they move.
    let steps: Vec<(usize, Placement)> = match placement {
        // Each insert at the top pushes the previous one down: walk the list backwards to
        // leave the first listed on top.
        Placement::Top if ordered => (0..cards.len())
            .rev()
            .map(|i| (i, Placement::Top))
            .collect(),
        // Every card to the bottom in list order first; the block is then lifted into place
        // below (`place_block`), once none of the batch's cards is where it was.
        Placement::FromTop(_) if ordered => {
            (0..cards.len()).map(|i| (i, Placement::Bottom)).collect()
        }
        // The bottom, and the unordered zones, append in list order.
        _ => (0..cards.len()).map(|i| (i, placement)).collect(),
    };
    // Where each listed card is now: its id after the move (a fresh one if its move re-minted
    // it), `None` for a token that ceased to exist.
    let mut landed: Vec<Option<CardId>> = vec![None; cards.len()];
    for (i, at) in steps {
        let id = cards[i];
        relocate(
            state,
            actor,
            id,
            zone,
            Some(at),
            None,
            None,
            face_down,
            None,
            true,
            &shown,
            rng,
            changes,
        );
        let now_id = changes
            .reminted
            .iter()
            .rev()
            .find(|r| r.old == id)
            .map_or(id, |r| r.new);
        landed[i] = state.cards.contains_key(&now_id).then_some(now_id);
    }
    if let Placement::FromTop(n) = placement
        && ordered
    {
        place_block(state, zone, &landed, n);
    }

    let from = before.first().map(|b| b.from);
    let from = from
        .filter(|from| before.iter().all(|b| b.from == *from))
        .map(|from| (from, whose(state, actor, before.iter().map(|b| b.holder))));
    let all_down = before.iter().all(|b| b.down);
    let library = (zone == Zone::Library)
        .then(|| library_landing(state, actor, &landed, &before, placement))
        .flatten();
    let labels: Vec<Option<String>> = before.into_iter().map(|b| b.label).collect();
    let text = batch_move_text(&who, &labels, from, zone, all_down, library);
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}

/// Lift a `FromTop(n)` batch's block into place: in each destination list (an ordered zone off
/// the battlefield is its **owner's**, so a batch may fill several — a borrowed permanent goes
/// home), the cards that landed there, in list order, go in as one contiguous run with the
/// first `n`-th from the top of that list *as it stands without them* (clamped to its
/// bottom). The batch's cards were all appended at the bottom by `relocate`, so this is a
/// reorder within each list and nothing else — the zone, counters, peek and re-mints are
/// already the moves' own. A card that was already in the zone counts like any other: its old
/// place does not push the block deeper.
fn place_block(state: &mut RoomState, zone: Zone, landed: &[Option<CardId>], n: u32) {
    let ids: Vec<CardId> = landed.iter().flatten().copied().collect();
    let owners: BTreeSet<SeatId> = ids
        .iter()
        .filter_map(|id| state.cards.get(id))
        .map(|card| card.owner)
        .collect();
    for owner in owners {
        let Some(pos) = seat_pos(state, owner) else {
            continue;
        };
        let block: Vec<CardId> = ids
            .iter()
            .copied()
            .filter(|id| state.cards.get(id).is_some_and(|c| c.owner == owner))
            .collect();
        let list = zone_vec_mut(&mut state.seats[pos], zone);
        list.retain(|id| !block.contains(id));
        let at = (n as usize).saturating_sub(1).min(list.len());
        list.splice(at..at, block);
    }
}

/// Whose zone a batch line names, from the seats whose lists the cards are in: `their` (the
/// actor's), `Bob's`, or `their owners'` when there are several. Owners and controllers ride
/// every view of a card, so this names no one the table can't already see.
fn whose(state: &RoomState, actor: SeatId, seats: impl Iterator<Item = SeatId>) -> String {
    let seats: BTreeSet<SeatId> = seats.collect();
    match seats.iter().collect::<Vec<_>>().as_slice() {
        [only] if **only == actor => "their".to_string(),
        [only] => format!("{}'s", seat_name(state, **only)),
        _ => "their owners'".to_string(),
    }
}

/// Where a batch into a library put its block, for the log: `Top` and `Bottom` by name, a
/// `FromTop` by where the first listed card still on the table actually is now (the single
/// move's own phrase, under its id after the move); and whose library — the owners', which are
/// not always the actor's (a borrowed permanent goes home). `None` when nothing of the block is
/// left to point at (every card a token).
fn library_landing(
    state: &RoomState,
    actor: SeatId,
    landed: &[Option<CardId>],
    before: &[Before],
    placement: Placement,
) -> Option<LibraryLanding> {
    let whose = whose(state, actor, before.iter().map(|b| b.owner));
    let position = match placement {
        Placement::Top => "on top of".to_string(),
        Placement::Bottom => "on the bottom of".to_string(),
        Placement::FromTop(_) => {
            let first = landed.iter().flatten().find_map(|id| state.cards.get(id))?;
            let pos = seat_pos(state, first.owner)?;
            let library = &state.seats[pos].library;
            let index = library.iter().position(|id| *id == first.id)?;
            library_position_phrase(index, library.len())
        }
    };
    Some(LibraryLanding { position, whose })
}

/// Tap (or untap) many of the actor's permanents, each checked as `tap` checks one. Like a
/// single `tap`, a card already in the requested state is not refused (it is left as it is,
/// and still named / counted).
pub(super) fn tap_cards(
    state: &mut RoomState,
    actor: SeatId,
    cards: Vec<CardId>,
    tapped: bool,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    check_list(&cards)?;
    let mut labels = Vec::with_capacity(cards.len());
    let mut single = String::new();
    for id in &cards {
        let card = on_own_battlefield(state, *id, actor)?;
        labels.push(public_name(card));
        single = hidden_label(card);
    }

    let who = seat_name(state, actor);
    for id in &cards {
        if let Some(instance) = state.cards.get_mut(id) {
            instance.tapped = tapped;
        }
        changes.cards.insert(*id);
    }
    let verb = if tapped { "tapped" } else { "untapped" };
    // One card: `tap`'s own line ("Alice tapped a face-down card"); several: names or a count.
    let targets = if cards.len() == 1 {
        single
    } else {
        batch_targets(&labels)
    };
    push_log(
        state,
        now,
        LogKind::Action,
        Some(actor),
        format!("{who} {verb} {targets}"),
    );

    Ok(())
}

/// Add `delta` to a named counter on many of the actor's cards in public zones (#794: the
/// battlefield, a graveyard, exile face up, the command zone), each checked as `counter`
/// checks one (the name and step first, then every card). A card the step would not change
/// (none of that counter to remove, already at the ceiling) is skipped; the batch is refused —
/// with the single `counter`'s own message — only when it would change **no** card, so a
/// batch of one refuses exactly what `counter` refuses. The log line covers the cards that
/// changed: one is `counter`'s own line, total included; several have no totals (they differ).
#[allow(clippy::too_many_arguments)]
pub(super) fn counter_cards(
    state: &mut RoomState,
    actor: SeatId,
    cards: Vec<CardId>,
    name: String,
    delta: i32,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<(), ActionError> {
    check_list(&cards)?;
    let trimmed = counter_step(&name, delta)?;
    // Each card by `counter`'s own check (`cards::countable`: the view's readability rule,
    // then the controller / owner) — and, of those, every card the step changes: (id, label,
    // hidden label, total before, total after).
    let mut changing = Vec::with_capacity(cards.len());
    for id in &cards {
        let card = countable(state, *id, actor)?;
        // A card at its cap of names, or a new name out of bounds, refuses the whole batch
        // (`counter_change`): it would change, so it is never skipped as a no-op.
        if let Some((before, total)) = counter_change(card, &trimmed, delta)? {
            changing.push((*id, public_name(card), hidden_label(card), before, total));
        }
    }
    if changing.is_empty() {
        return Err(unchanged_counter(delta));
    }

    let who = seat_name(state, actor);
    for (id, _, _, _, total) in &changing {
        if let Some(instance) = state.cards.get_mut(id) {
            set_counter(instance, &trimmed, *total);
        }
        changes.cards.insert(*id);
    }
    let text = match changing.as_slice() {
        // One card changed: exactly `counter`'s line (the step it really took, the total).
        [(_, _, label, before, total)] => format!(
            "{} ({total})",
            counter_text(
                &who,
                total > before,
                total.abs_diff(*before),
                &trimmed,
                label
            )
        ),
        // Several: the step asked for (a clamped card took less), no totals.
        _ => {
            let labels: Vec<Option<String>> = changing
                .into_iter()
                .map(|(_, label, _, _, _)| label)
                .collect();
            counter_text(
                &who,
                delta > 0,
                delta.unsigned_abs(),
                &trimmed,
                &format!("each of {}", batch_targets(&labels)),
            )
        }
    };
    push_log(state, now, LogKind::Action, Some(actor), text);

    Ok(())
}
