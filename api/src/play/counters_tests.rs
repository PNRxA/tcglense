//! Whole-sequence tests for counters at the table: counters on cards in every public zone and
//! cleared by every zone change (a suspended card's whole life cycle), a commander's cast
//! count, bounded free-text player counters, and the one no-op rule every total-changing
//! action shares. Each step asserts the engine's contract — a success bumps the version by
//! exactly one and appends at most one log line; a refusal changes nothing at all.

use super::engine::{self, ActionError};
use super::rng::PlayRng;
use super::tests::{
    ALICE, BOB, act, card_def, card_of, commander_of, fails, landed, last_log, mv, now,
    play_from_hand, seat_of, started,
};
use super::types::{
    Action, CardId, MAX_CARD_COUNTERS, MAX_COMMANDER_CASTS, MAX_COUNTER_NAME,
    MAX_PLAYER_COUNTER_NAME_BYTES, MAX_PLAYER_COUNTERS, PLAYER_COUNTERS, Patch, Placement,
    RoomState, SeatId, Zone,
};
use super::view;

/// Apply an action that must succeed: one version, at most one log line. Answers the
/// outcome, for a step that re-mints a card ([`landed`]).
pub(super) fn step(
    state: &mut RoomState,
    rng: &mut PlayRng,
    actor: SeatId,
    action: Action,
) -> engine::Outcome {
    let version = state.version;
    let next_log = state.next_log_id;
    let out = act(state, rng, actor, action);
    assert_eq!(
        state.version,
        version.wrapping_add(1),
        "one version per step"
    );
    assert!(
        state.next_log_id.wrapping_sub(next_log) <= 1,
        "at most one log line per step"
    );
    out
}

/// Apply an action that must be refused, and prove it changed nothing.
pub(super) fn refused(
    state: &mut RoomState,
    rng: &mut PlayRng,
    actor: SeatId,
    action: Action,
) -> ActionError {
    let before = state.clone();
    let err = fails(state, rng, actor, action);
    assert_eq!(*state, before, "a refusal leaves the table untouched");
    err
}

fn counter(card: CardId, name: &str, delta: i32) -> Action {
    Action::Counter {
        card,
        name: name.to_string(),
        delta,
    }
}

fn player_counter(name: &str, delta: i32) -> Action {
    Action::PlayerCounter {
        name: name.to_string(),
        delta,
    }
}

fn cast(card: CardId, delta: i32) -> Action {
    Action::CommanderCast { card, delta }
}

// ---------- Counters on cards ----------

#[test]
fn a_suspended_card_lives_its_whole_life_in_exile() {
    let (mut state, mut rng) = started(2);
    let card = seat_of(&state, ALICE).hand[0];
    let name = card_of(&state, card).def.name.clone();

    // Suspend: hand → exile, then the time counters go on (after it lands, CR 702.62a).
    step(&mut state, &mut rng, ALICE, mv(card, Zone::Exile));
    assert!(card_of(&state, card).counters.is_empty());
    step(&mut state, &mut rng, ALICE, counter(card, "time", 3));
    assert_eq!(card_of(&state, card).counters.get("time"), Some(&3));
    assert_eq!(
        last_log(&state),
        format!("Alice added 3 time counters on {name} (3)"),
        "an exiled card is public, so the log names it"
    );

    // Only its owner counts on it — off the battlefield the controller is the owner.
    assert_eq!(
        refused(&mut state, &mut rng, BOB, counter(card, "time", -1)),
        ActionError::NotYourCard
    );

    // Every viewer — a spectator included — sees the counters on the exiled card.
    for viewer in [Some(ALICE), Some(BOB), None] {
        let seen = view::card_view(card_of(&state, card), viewer).expect("exile is public");
        assert_eq!(seen.counters.get("time"), Some(&3));
    }

    // Upkeep after upkeep: one counter off at a time, the key gone at zero.
    for left in [2, 1, 0] {
        step(&mut state, &mut rng, ALICE, counter(card, "time", -1));
        assert_eq!(
            card_of(&state, card).counters.get("time").copied(),
            (left > 0).then_some(left)
        );
    }
    assert_eq!(
        last_log(&state),
        format!("Alice removed 1 time counter on {name} (0)")
    );
    assert!(card_of(&state, card).counters.is_empty());

    // A further tick has nothing to remove: refused, no version, no log.
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(card, "time", -1)),
        ActionError::Invalid("that card has none of that counter to remove")
    );

    // Even a counter left behind falls off when it is cast — the spell is a new object.
    step(&mut state, &mut rng, ALICE, counter(card, "time", 1));
    step(&mut state, &mut rng, ALICE, mv(card, Zone::Battlefield));
    let cast_card = card_of(&state, card);
    assert_eq!(cast_card.zone, Zone::Battlefield);
    assert!(cast_card.counters.is_empty());
}

#[test]
fn every_zone_change_clears_a_cards_counters() {
    let (mut state, mut rng) = started(2);
    for destination in [Zone::Graveyard, Zone::Exile, Zone::Hand, Zone::Library] {
        let card = play_from_hand(&mut state, &mut rng, ALICE, 0);
        step(&mut state, &mut rng, ALICE, counter(card, "+1/+1", 2));
        step(&mut state, &mut rng, ALICE, counter(card, "stun", 1));
        step(&mut state, &mut rng, ALICE, mv(card, destination));
        assert_eq!(card_of(&state, card).zone, destination);
        assert!(
            card_of(&state, card).counters.is_empty(),
            "{destination:?} keeps no counters"
        );
        if destination == Zone::Hand {
            let mine = view::card_view(card_of(&state, card), Some(ALICE)).expect("my hand");
            assert!(mine.counters.is_empty());
        }
    }

    // A card in the graveyard keeps its counters while it stays there — reordering the pile
    // is no zone change — and loses them moving on to exile.
    let card = seat_of(&state, ALICE).hand[0];
    step(&mut state, &mut rng, ALICE, mv(card, Zone::Graveyard));
    step(&mut state, &mut rng, ALICE, counter(card, "flood", 2));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card,
            zone: Zone::Graveyard,
            placement: Some(Placement::Bottom),
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    assert_eq!(card_of(&state, card).counters.get("flood"), Some(&2));
    step(&mut state, &mut rng, ALICE, mv(card, Zone::Exile));
    assert!(card_of(&state, card).counters.is_empty());

    // Taking control is no zone change: the permanent keeps its counters.
    let theirs = play_from_hand(&mut state, &mut rng, BOB, 0);
    step(&mut state, &mut rng, BOB, counter(theirs, "+1/+1", 1));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: theirs,
            x: None,
            y: None,
        },
    );
    assert_eq!(card_of(&state, theirs).counters.get("+1/+1"), Some(&1));
}

#[test]
fn a_draw_or_a_mulligan_never_carries_a_counter_into_a_hand() {
    // A table persisted before counters were cleared on every move could hold one on a
    // library card; drawing it is a zone change and must clear it.
    let (mut state, mut rng) = started(2);
    let top = seat_of(&state, ALICE).library[0];
    state
        .cards
        .get_mut(&top)
        .expect("the top card")
        .counters
        .insert("time".to_string(), 2);
    step(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    assert_eq!(card_of(&state, top).zone, Zone::Hand);
    assert!(card_of(&state, top).counters.is_empty());

    let in_hand = seat_of(&state, ALICE).hand[0];
    state
        .cards
        .get_mut(&in_hand)
        .expect("a hand card")
        .counters
        .insert("time".to_string(), 2);
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 6 },
    );
    assert!(state.cards.values().all(|c| c.counters.is_empty()));
}

#[test]
fn a_hand_or_library_card_takes_no_counter() {
    let (mut state, mut rng) = started(2);
    let in_hand = seat_of(&state, ALICE).hand[0];
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(in_hand, "time", 1)),
        ActionError::WrongZone
    );
    let in_library = seat_of(&state, ALICE).library[0];
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(in_library, "time", 1)),
        ActionError::NoSuchCard,
        "a library card is unknown, exactly as a made-up id"
    );
    // Another seat's graveyard card: not theirs to count on.
    let card = seat_of(&state, BOB).hand[0];
    step(&mut state, &mut rng, BOB, mv(card, Zone::Graveyard));
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(card, "time", 1)),
        ActionError::NotYourCard
    );
}

#[test]
fn a_face_down_permanents_counters_are_logged_without_its_name() {
    let (mut state, mut rng) = started(2);
    let card = seat_of(&state, ALICE).hand[0];
    let name = card_of(&state, card).def.name.clone();
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
            face: None,
        },
    );
    // Face down out of an unrevealed hand: the card is re-minted.
    let card = landed(&out, card);
    step(&mut state, &mut rng, ALICE, counter(card, "+1/+1", 1));
    assert_eq!(
        last_log(&state),
        "Alice added 1 +1/+1 counter on a face-down card (1)"
    );
    assert!(!last_log(&state).contains(&name));
}

// ---------- Commander casts ----------

#[test]
fn a_commanders_casts_follow_it_through_every_zone() {
    let (mut state, mut rng) = started(2);
    let general = commander_of(&state, ALICE);
    let name = card_of(&state, general).def.name.clone();
    assert_eq!(card_of(&state, general).commander_casts, 0);

    // Cast from the command zone: recorded, then the card moves; back, and cast again.
    step(&mut state, &mut rng, ALICE, cast(general, 1));
    assert_eq!(
        last_log(&state),
        format!("Alice has cast {name} from the command zone 1 time (tax 2)")
    );
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Battlefield));
    assert_eq!(card_of(&state, general).commander_casts, 1);
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Command));
    assert_eq!(card_of(&state, general).commander_casts, 1);
    step(&mut state, &mut rng, ALICE, cast(general, 1));
    assert_eq!(card_of(&state, general).commander_casts, 2);
    assert_eq!(
        last_log(&state),
        format!("Alice has cast {name} from the command zone 2 times (tax 4)")
    );
    // Every viewer sees the count on a face-up commander.
    for viewer in [Some(ALICE), Some(BOB), None] {
        let seen = view::card_view(card_of(&state, general), viewer).expect("public");
        assert_eq!(seen.commander_casts, 2);
    }

    // Not a counter: a counter on it falls off with a move, the cast count does not.
    step(&mut state, &mut rng, ALICE, counter(general, "+1/+1", 1));
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Graveyard));
    assert!(card_of(&state, general).counters.is_empty());
    assert_eq!(card_of(&state, general).commander_casts, 2);
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Command));

    // Only the owner records it, only on a commander, only in a public zone.
    assert_eq!(
        refused(&mut state, &mut rng, BOB, cast(general, 1)),
        ActionError::NotYourCard
    );
    let plain = play_from_hand(&mut state, &mut rng, ALICE, 0);
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, cast(plain, 1)),
        ActionError::Invalid("that card isn't a commander")
    );
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Hand));
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, cast(general, 1)),
        ActionError::WrongZone
    );
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Command));
    assert_eq!(card_of(&state, general).commander_casts, 2);

    // Taken back to zero, then a further −1 is refused; the cap holds too.
    step(&mut state, &mut rng, ALICE, cast(general, -1));
    step(&mut state, &mut rng, ALICE, cast(general, -1));
    assert_eq!(card_of(&state, general).commander_casts, 0);
    assert_eq!(
        last_log(&state),
        format!("Alice has cast {name} from the command zone 0 times (tax 0)")
    );
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, cast(general, -1)),
        ActionError::Invalid("that commander hasn't been cast")
    );
    step(&mut state, &mut rng, ALICE, cast(general, 500));
    assert_eq!(
        card_of(&state, general).commander_casts,
        MAX_COMMANDER_CASTS
    );
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, cast(general, 1)),
        ActionError::Invalid("that cast count is already at its maximum")
    );
    for delta in [0, i32::MIN, i32::MAX] {
        assert!(matches!(
            refused(&mut state, &mut rng, ALICE, cast(general, delta)),
            ActionError::Invalid(_)
        ));
    }
}

#[test]
fn a_face_down_commander_hides_its_casts_and_a_copy_has_none() {
    let (mut state, mut rng) = started(2);
    let general = commander_of(&state, ALICE);
    step(&mut state, &mut rng, ALICE, cast(general, 3));

    // A copy is a new object and no commander: it has been cast from nowhere.
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Battlefield));
    let before: Vec<CardId> = state.cards.keys().copied().collect();
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CloneCard { card: general },
    );
    let copy = *state
        .cards
        .keys()
        .find(|id| !before.contains(id))
        .expect("the copy");
    assert_eq!(card_of(&state, copy).commander_casts, 0);
    assert!(!card_of(&state, copy).def.is_commander);

    // Face down, the count is a tell: only its controller sees it, and it can't be changed
    // blind.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetFaceDown {
            card: general,
            face_down: true,
        },
    );
    let mine = view::card_view(card_of(&state, general), Some(ALICE)).expect("mine");
    assert_eq!(mine.commander_casts, 3);
    for viewer in [Some(BOB), None] {
        let theirs = view::card_view(card_of(&state, general), viewer).expect("an id");
        assert_eq!(theirs.commander_casts, 0);
        assert!(theirs.def.is_none());
    }
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, cast(general, 1)),
        ActionError::Invalid("that card is face down")
    );
    // And the count is still there once it is face up again.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetFaceDown {
            card: general,
            face_down: false,
        },
    );
    let seen = view::card_view(card_of(&state, general), Some(BOB)).expect("public");
    assert_eq!(seen.commander_casts, 3);
}

#[test]
fn a_copy_give_control_and_a_back_face_keep_the_counter_rules() {
    let (mut state, mut rng) = started(2);
    let general = commander_of(&state, ALICE);
    step(&mut state, &mut rng, ALICE, cast(general, 2));
    step(&mut state, &mut rng, ALICE, counter(general, "time", 3));
    let new_card = |state: &RoomState, before: &[CardId]| -> CardId {
        *state
            .cards
            .keys()
            .find(|id| !before.contains(id))
            .expect("the copy")
    };

    // A copy of another seat's command-zone commander carrying counters: a token of Bob's,
    // with no counters and no casts — a copy copies neither.
    let before: Vec<CardId> = state.cards.keys().copied().collect();
    step(
        &mut state,
        &mut rng,
        BOB,
        Action::CloneCard { card: general },
    );
    let copy = new_card(&state, &before);
    let copied = card_of(&state, copy);
    assert_eq!((copied.owner, copied.zone), (BOB, Zone::Battlefield));
    assert!(copied.counters.is_empty());
    assert_eq!(copied.commander_casts, 0);
    assert!(copied.def.is_token && !copied.def.is_commander);
    // …so the cast count is nobody's to record on it.
    assert_eq!(
        refused(&mut state, &mut rng, BOB, cast(copy, 1)),
        ActionError::Invalid("that card isn't a commander")
    );

    // A copy of a battlefield permanent with counters on it has none either.
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Battlefield));
    assert!(card_of(&state, general).counters.is_empty());
    step(&mut state, &mut rng, ALICE, counter(general, "+1/+1", 2));
    let before: Vec<CardId> = state.cards.keys().copied().collect();
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CloneCard { card: general },
    );
    let copy = new_card(&state, &before);
    assert!(card_of(&state, copy).counters.is_empty());
    assert_eq!(card_of(&state, copy).commander_casts, 0);

    // Giving control is no zone change: counters and casts stay, and the cast count is still
    // the owner's to record — never the new controller's.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::GiveControl {
            card: general,
            to: BOB,
        },
    );
    assert_eq!(card_of(&state, general).controller, BOB);
    assert_eq!(card_of(&state, general).counters.get("+1/+1"), Some(&2));
    assert_eq!(card_of(&state, general).commander_casts, 2);
    assert_eq!(
        refused(&mut state, &mut rng, BOB, cast(general, 1)),
        ActionError::NotYourCard
    );
    step(&mut state, &mut rng, ALICE, cast(general, 1));
    assert_eq!(card_of(&state, general).commander_casts, 3);

    // Playing a back face is a zone change like any other: exile → battlefield as the back
    // clears the counters it had in exile.
    let card = seat_of(&state, ALICE).hand[0];
    {
        let def = &mut state.cards.get_mut(&card).expect("the card").def;
        let mut back = def.faces[0].clone();
        back.name = format!("{} // back", def.name);
        def.faces.push(back);
        def.back_image = true;
    }
    step(&mut state, &mut rng, ALICE, mv(card, Zone::Exile));
    step(&mut state, &mut rng, ALICE, counter(card, "time", 4));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: None,
            face: Some(1),
        },
    );
    assert_eq!(card_of(&state, card).face_index, 1);
    assert!(card_of(&state, card).counters.is_empty());
}

// ---------- The sideboard and the companion (#793) ----------

/// A started duel whose decks bring a commander, a companion and a two-card sideboard.
fn started_with_sideboards() -> (RoomState, PlayRng) {
    let deck = |who: &str| {
        let mut deck = Vec::new();
        let mut general = card_def(&format!("{who} General"));
        general.is_commander = true;
        deck.push(general);
        let mut companion = card_def(&format!("{who} Companion"));
        companion.is_companion = true;
        deck.push(companion);
        for n in 0..20 {
            deck.push(card_def(&format!("{who} Main {n}")));
        }
        for n in 0..2 {
            let mut side = card_def(&format!("{who} Side {n}"));
            side.is_sideboard = true;
            deck.push(side);
        }
        deck
    };
    let seats = vec![
        engine::new_seat_state(ALICE, 0, "Alice".into(), true, deck("Alice"), None, 40),
        engine::new_seat_state(BOB, 1, "Bob".into(), false, deck("Bob"), None, 40),
    ];
    let mut state = engine::new_room_state("commander", 40, seats);
    let mut rng = PlayRng::seeded(7);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    state.turn.active_seat = Some(ALICE);
    (state, rng)
}

fn named(state: &RoomState, name: &str) -> CardId {
    state
        .cards
        .values()
        .find(|c| c.def.name == name)
        .unwrap_or_else(|| panic!("{name}"))
        .id
}

/// Apply an accepted step and answer the patch `viewer` receives for it.
fn step_seen_by(
    state: &mut RoomState,
    rng: &mut PlayRng,
    actor: SeatId,
    action: Action,
    viewer: Option<SeatId>,
) -> Patch {
    let version = state.version;
    let outcome = act(state, rng, actor, action);
    assert_eq!(state.version, version.wrapping_add(1));
    view::patch_for(state, &outcome.changes, viewer)
}

/// Neither `viewer`'s snapshot nor anything else it is sent has a view of `card`.
fn unseen_by(state: &RoomState, card: CardId, viewer: Option<SeatId>) {
    assert!(view::card_view(card_of(state, card), viewer).is_none());
    let snapshot = view::snapshot_for(state, viewer);
    assert!(snapshot.cards.iter().all(|c| c.id != card), "{card} leaked");
}

#[test]
fn the_companion_counts_like_the_command_zone_and_the_sideboard_never_carries_a_counter() {
    let (mut state, mut rng) = started_with_sideboards();
    let companion = named(&state, "Alice Companion");
    let general = named(&state, "Alice General");
    let side = named(&state, "Alice Side 0");
    let made_up: CardId = (1..)
        .find(|id| !state.cards.contains_key(id))
        .expect("a free id");
    assert_eq!(card_of(&state, companion).zone, Zone::Command);
    assert_eq!(card_of(&state, side).zone, Zone::Sideboard);

    // The companion is a public command-zone card: its owner counts on it, every viewer sees
    // the counter, another seat may not touch it — and it is no commander, so no cast count.
    step(&mut state, &mut rng, ALICE, counter(companion, "+1/+1", 2));
    for viewer in [Some(ALICE), Some(BOB), None] {
        let seen = view::card_view(card_of(&state, companion), viewer).expect("public");
        assert_eq!(seen.counters.get("+1/+1"), Some(&2));
    }
    assert_eq!(
        refused(&mut state, &mut rng, BOB, counter(companion, "+1/+1", 1)),
        ActionError::NotYourCard
    );
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, cast(companion, 1)),
        ActionError::Invalid("that card isn't a commander")
    );
    // Cast from the command zone: a zone change, so the counter falls off.
    step(
        &mut state,
        &mut rng,
        ALICE,
        mv(companion, Zone::Battlefield),
    );
    assert!(card_of(&state, companion).counters.is_empty());

    // A sideboard card takes no counter and no cast — its owner gets `wrong_zone`, any other
    // seat exactly what a made-up id gets (no existence oracle).
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(side, "+1/+1", 1)),
        ActionError::WrongZone
    );
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, cast(side, 1)),
        ActionError::WrongZone
    );
    for action in [counter(side, "+1/+1", 1), cast(side, 1)] {
        let on_fake = match &action {
            Action::Counter { .. } => counter(made_up, "+1/+1", 1),
            _ => cast(made_up, 1),
        };
        let real = refused(&mut state, &mut rng, BOB, action);
        assert_eq!(real, refused(&mut state, &mut rng, BOB, on_fake));
        assert_eq!(real, ActionError::NoSuchCard);
    }

    // Into the sideboard and out: a permanent with counters loses them going in, and — for
    // everyone but its owner — simply leaves the table (`removed`, no view anywhere).
    step(&mut state, &mut rng, ALICE, counter(companion, "+1/+1", 3));
    let patch = step_seen_by(
        &mut state,
        &mut rng,
        ALICE,
        mv(companion, Zone::Sideboard),
        Some(BOB),
    );
    assert!(patch.removed.contains(&companion));
    assert!(patch.cards.iter().all(|c| c.id != companion));
    assert!(card_of(&state, companion).counters.is_empty());
    unseen_by(&state, companion, Some(BOB));
    unseen_by(&state, companion, None);
    // A wish: sideboard → hand → battlefield, a counter there, then back to the sideboard.
    step(&mut state, &mut rng, ALICE, mv(side, Zone::Hand));
    step(&mut state, &mut rng, ALICE, mv(side, Zone::Battlefield));
    step(&mut state, &mut rng, ALICE, counter(side, "charge", 1));
    step(&mut state, &mut rng, ALICE, mv(side, Zone::Sideboard));
    assert!(card_of(&state, side).counters.is_empty());

    // A commander parked in the sideboard: its counters go, its cast count (not a counter)
    // stays — but nobody else is sent it while it is there, and nothing changes it there.
    step(&mut state, &mut rng, ALICE, cast(general, 2));
    step(&mut state, &mut rng, ALICE, counter(general, "time", 1));
    let patch = step_seen_by(
        &mut state,
        &mut rng,
        ALICE,
        mv(general, Zone::Sideboard),
        Some(BOB),
    );
    assert!(patch.removed.contains(&general));
    assert!(card_of(&state, general).counters.is_empty());
    assert_eq!(card_of(&state, general).commander_casts, 2);
    unseen_by(&state, general, Some(BOB));
    let own = view::card_view(card_of(&state, general), Some(ALICE)).expect("the owner's");
    assert_eq!(own.commander_casts, 2);
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, cast(general, 1)),
        ActionError::WrongZone
    );
    assert_eq!(
        refused(&mut state, &mut rng, BOB, cast(general, 1)),
        ActionError::NoSuchCard
    );
    // Back to the command zone: public again, with its casts and no counter.
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Command));
    let seen = view::card_view(card_of(&state, general), Some(BOB)).expect("public");
    assert_eq!(seen.commander_casts, 2);
    assert!(seen.counters.is_empty());
}

// ---------- Player counters ----------

#[test]
fn player_counters_are_bounded_free_text() {
    let (mut state, mut rng) = started(2);
    // Normalised: trimmed, whitespace collapsed, lowercased — one counter, three spellings.
    step(&mut state, &mut rng, ALICE, player_counter("  Rad ", 1));
    step(&mut state, &mut rng, ALICE, player_counter("RAD", 2));
    assert_eq!(seat_of(&state, ALICE).counters.get("rad"), Some(&3));
    assert_eq!(last_log(&state), "Alice's rad is now 3");
    step(
        &mut state,
        &mut rng,
        ALICE,
        player_counter("Ring   Bearer  Level", 1),
    );
    assert_eq!(
        seat_of(&state, ALICE).counters.get("ring bearer level"),
        Some(&1)
    );

    // Out of bounds: empty, all blanks, too long, a control character.
    let too_long = "x".repeat(MAX_COUNTER_NAME + 1);
    for name in ["", "   ", too_long.as_str(), "poi\u{7}son", "tab\there"] {
        assert_eq!(
            refused(&mut state, &mut rng, ALICE, player_counter(name, 1)),
            ActionError::Invalid("that counter name is out of bounds"),
            "{name:?}"
        );
    }
    let longest = "y".repeat(MAX_COUNTER_NAME);
    step(&mut state, &mut rng, ALICE, player_counter(&longest, 1));

    // The byte bound too: 24 four-byte characters (96 bytes) are refused, 12 (48 bytes)
    // accepted — so are 24 two-byte ones.
    assert_eq!(MAX_PLAYER_COUNTER_NAME_BYTES, 48);
    let emoji_24 = "\u{1f600}".repeat(MAX_COUNTER_NAME);
    let emoji_13 = "\u{1f600}".repeat(13);
    for name in [emoji_24.as_str(), emoji_13.as_str()] {
        assert_eq!(
            refused(&mut state, &mut rng, ALICE, player_counter(name, 1)),
            ActionError::Invalid("that counter name is out of bounds"),
            "{name:?}"
        );
    }
    let emoji_12 = "\u{1f600}".repeat(12);
    step(&mut state, &mut rng, ALICE, player_counter(&emoji_12, 1));
    assert_eq!(seat_of(&state, ALICE).counters.get(&emoji_12), Some(&1));
    let two_byte_24 = "\u{e9}".repeat(MAX_COUNTER_NAME);
    step(&mut state, &mut rng, ALICE, player_counter(&two_byte_24, 1));
    // Back to zero, so the cap fill below starts from the same count as before.
    step(&mut state, &mut rng, ALICE, player_counter(&emoji_12, -1));
    step(
        &mut state,
        &mut rng,
        ALICE,
        player_counter(&two_byte_24, -1),
    );

    // Fill the seat to the cap: the 13th distinct name is refused, an existing one still
    // moves, and taking one to zero frees its slot.
    let mut n = 0;
    while seat_of(&state, ALICE).counters.len() < MAX_PLAYER_COUNTERS {
        step(
            &mut state,
            &mut rng,
            ALICE,
            player_counter(&format!("extra {n}"), 1),
        );
        n += 1;
    }
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            player_counter("one too many", 1)
        ),
        ActionError::Invalid("a seat can track at most 12 player counters")
    );
    step(&mut state, &mut rng, ALICE, player_counter("rad", 1));
    assert_eq!(seat_of(&state, ALICE).counters.get("rad"), Some(&4));
    step(&mut state, &mut rng, ALICE, player_counter("rad", -4));
    assert!(!seat_of(&state, ALICE).counters.contains_key("rad"));
    step(
        &mut state,
        &mut rng,
        ALICE,
        player_counter("one too many", 1),
    );
    assert_eq!(seat_of(&state, ALICE).counters.len(), MAX_PLAYER_COUNTERS);

    // "−" on a counter the seat doesn't hold is a no-op, refused — cap or no cap.
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, player_counter("poison", -1)),
        ActionError::Invalid("that counter is already at zero")
    );
    // Another seat's counters are its own.
    assert!(seat_of(&state, BOB).counters.is_empty());
}

#[test]
fn the_suggested_player_counters_are_valid_names_as_they_stand() {
    assert_eq!(MAX_PLAYER_COUNTERS, 12, "the cap's refusal message says 12");
    for name in PLAYER_COUNTERS {
        let (mut state, mut rng) = started(2);
        step(&mut state, &mut rng, ALICE, player_counter(name, 1));
        assert_eq!(
            seat_of(&state, ALICE).counters.get(name),
            Some(&1),
            "{name}"
        );
    }
}

#[test]
fn a_saved_vocabulary_counter_keeps_working() {
    // A table saved when only poison / energy / experience existed reads and moves as before.
    let (mut state, mut rng) = started(2);
    let pos = state.seats.iter().position(|s| s.id == ALICE).unwrap();
    state.seats[pos].counters.insert("poison".to_string(), 4);
    state.seats[pos]
        .counters
        .insert("experience".to_string(), 1);
    step(&mut state, &mut rng, ALICE, player_counter("Poison", 1));
    assert_eq!(seat_of(&state, ALICE).counters.get("poison"), Some(&5));
}

// ---------- The no-op rule, everywhere ----------

#[test]
fn every_total_that_would_not_move_is_refused() {
    let (mut state, mut rng) = started(2);
    // Commander damage: nothing to take back at zero; capped at the top.
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::CommanderDamage {
                from_seat: BOB,
                delta: -1
            }
        ),
        ActionError::Invalid("that commander damage is already at zero")
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CommanderDamage {
            from_seat: BOB,
            delta: 1,
        },
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CommanderDamage {
            from_seat: BOB,
            delta: -1,
        },
    );
    assert!(seat_of(&state, ALICE).commander_damage.is_empty());
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::CommanderDamage {
                from_seat: BOB,
                delta: -1
            }
        ),
        ActionError::Invalid("that commander damage is already at zero")
    );

    // Life at its floor and its ceiling.
    let pos = state.seats.iter().position(|s| s.id == ALICE).unwrap();
    state.seats[pos].life = engine::MIN_LIFE;
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, Action::Life { delta: -1 }),
        ActionError::Invalid("life is already at its minimum")
    );
    state.seats[pos].life = engine::MAX_LIFE;
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, Action::Life { delta: 5 }),
        ActionError::Invalid("life is already at its maximum")
    );
    step(&mut state, &mut rng, ALICE, Action::Life { delta: -5 });

    // A card counter at zero.
    let card = play_from_hand(&mut state, &mut rng, ALICE, 0);
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(card, "+1/+1", -1)),
        ActionError::Invalid("that card has none of that counter to remove")
    );
}

// ---------- The library: revealed tops, re-minted ids ----------

fn library_move(card: CardId, zone: Zone, placement: Option<Placement>) -> Action {
    Action::MoveLibraryCard {
        card,
        zone,
        placement,
        x: None,
        y: None,
        face_down: None,
    }
}

/// The one id in `state` whose card is named `name` (every test deck's names are unique).
fn id_named(state: &RoomState, name: &str) -> CardId {
    let ids: Vec<CardId> = state
        .cards
        .values()
        .filter(|c| c.def.name == name)
        .map(|c| c.id)
        .collect();
    assert_eq!(ids.len(), 1, "{name}");
    ids[0]
}

#[test]
fn a_revealed_library_top_is_readable_but_takes_no_counter_or_cast() {
    let (mut state, mut rng) = started(2);
    let general = commander_of(&state, ALICE);
    step(&mut state, &mut rng, ALICE, cast(general, 1));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: general,
            zone: Zone::Library,
            placement: Some(Placement::Top),
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 1 });
    assert_eq!(seat_of(&state, ALICE).library[0], general);

    // Every seat can read the shown top (`view::sees_def` with the shown tops) — and acting on
    // it is a zone answer, the one `clone_card` gives a shown top: a library is not a zone a
    // counter or a cast is recorded in, for its owner or anyone else.
    for actor in [ALICE, BOB] {
        assert_eq!(
            refused(&mut state, &mut rng, actor, counter(general, "+1/+1", 1)),
            ActionError::WrongZone,
            "{actor:?} counter"
        );
        assert_eq!(
            refused(&mut state, &mut rng, actor, cast(general, 1)),
            ActionError::WrongZone,
            "{actor:?} cast"
        );
    }
    // A library card below the shown top is unknown to every seat, its owner included — the
    // answer a made-up id gets.
    let below = seat_of(&state, ALICE).library[1];
    for actor in [ALICE, BOB] {
        assert_eq!(
            refused(&mut state, &mut rng, actor, counter(below, "+1/+1", 1)),
            ActionError::NoSuchCard
        );
        assert_eq!(
            refused(&mut state, &mut rng, actor, cast(below, 1)),
            ActionError::NoSuchCard
        );
    }
    // So is another seat's unrevealed hand card (no `not_your_card` existence oracle).
    let bobs = seat_of(&state, BOB).hand[0];
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(bobs, "+1/+1", 1)),
        ActionError::NoSuchCard
    );
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, cast(bobs, 1)),
        ActionError::NoSuchCard
    );
    // Revealed, it is readable: a zone answer.
    step(
        &mut state,
        &mut rng,
        BOB,
        Action::Reveal {
            card: bobs,
            revealed: true,
        },
    );
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(bobs, "+1/+1", 1)),
        ActionError::WrongZone
    );

    // The shown top carries no counters (a library card never has any) and its cast count,
    // which every viewer may read: the card is readable to all of them.
    for viewer in [Some(ALICE), Some(BOB), None] {
        let snapshot = view::snapshot_for(&state, viewer);
        let seen = snapshot
            .cards
            .iter()
            .find(|c| c.id == general)
            .expect("the shown top is in every view");
        assert!(seen.revealed && seen.zone == Zone::Library);
        assert!(seen.counters.is_empty());
        assert_eq!(seen.commander_casts, 1);
    }
}

#[test]
fn a_commanders_casts_survive_a_shuffle_into_the_library_and_its_counters_do_not() {
    let (mut state, mut rng) = started(2);
    let general = commander_of(&state, ALICE);
    let name = card_of(&state, general).def.name.clone();
    step(&mut state, &mut rng, ALICE, cast(general, 2));
    step(&mut state, &mut rng, ALICE, counter(general, "+1/+1", 3));
    assert_eq!(card_of(&state, general).counters.get("+1/+1"), Some(&3));

    // Into the library: the counters fall off (a zone change), the casts stay.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: general,
            zone: Zone::Library,
            placement: Some(Placement::Top),
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    assert!(card_of(&state, general).counters.is_empty());

    // The shuffle re-mints every library id (`library::remint`): the old id is gone, and the
    // commander under its fresh one keeps its cast count — commander tax is the card's, not
    // the id's — and no counter.
    let version = state.version;
    let outcome = act(&mut state, &mut rng, ALICE, Action::Shuffle);
    assert_eq!(state.version, version.wrapping_add(1));
    assert!(!state.cards.contains_key(&general), "the old id is gone");
    let fresh = id_named(&state, &name);
    assert_ne!(fresh, general);
    assert_eq!(card_of(&state, fresh).commander_casts, 2);
    assert!(card_of(&state, fresh).counters.is_empty());
    // Nobody is sent the fresh id, so nobody can pair it with the old one: the patch takes the
    // old id away from every viewer (it was public a move ago) and shows no library card.
    for viewer in [Some(ALICE), Some(BOB), None] {
        let patch = view::patch_for(&state, &outcome.changes, viewer);
        assert!(patch.cards.iter().all(|c| c.id != fresh));
    }

    // Find it (a search shows the whole library), put it on top, show it: every viewer reads
    // its two casts there — no new information, the card is readable to them all.
    act(&mut state, &mut rng, ALICE, Action::SearchLibrary);
    step(
        &mut state,
        &mut rng,
        ALICE,
        library_move(fresh, Zone::Library, Some(Placement::Top)),
    );
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 1 });
    for viewer in [Some(ALICE), Some(BOB), None] {
        let snapshot = view::snapshot_for(&state, viewer);
        let seen = snapshot
            .cards
            .iter()
            .find(|c| c.id == fresh)
            .expect("shown");
        assert_eq!(seen.commander_casts, 2);
        assert!(seen.counters.is_empty());
    }

    // Back to the command zone: two casts, no counters, and the next cast is the third.
    step(
        &mut state,
        &mut rng,
        ALICE,
        library_move(fresh, Zone::Command, None),
    );
    assert_eq!(card_of(&state, fresh).zone, Zone::Command);
    assert_eq!(card_of(&state, fresh).commander_casts, 2);
    assert!(card_of(&state, fresh).counters.is_empty());
    step(&mut state, &mut rng, ALICE, cast(fresh, 1));
    assert_eq!(
        last_log(&state),
        format!("Alice has cast {name} from the command zone 3 times (tax 6)")
    );
}

#[test]
fn every_no_look_library_move_clears_counters_and_keeps_casts() {
    // `move_from_library` (mill, exile, manifest, to hand) and a `from_top` placement all go
    // through `moves::relocate` — the zone change that clears counters.
    for (zone, face_down) in [
        (Zone::Graveyard, None),
        (Zone::Exile, None),
        (Zone::Battlefield, Some(true)),
        (Zone::Exile, Some(true)),
        (Zone::Hand, None),
    ] {
        let (mut state, mut rng) = started(2);
        let general = commander_of(&state, ALICE);
        step(&mut state, &mut rng, ALICE, cast(general, 2));
        step(&mut state, &mut rng, ALICE, counter(general, "+1/+1", 2));
        step(
            &mut state,
            &mut rng,
            ALICE,
            Action::MoveCard {
                card: general,
                zone: Zone::Library,
                placement: Some(Placement::FromTop(1)),
                x: None,
                y: None,
                face_down: None,
                face: None,
            },
        );
        assert!(card_of(&state, general).counters.is_empty());
        // A stray counter cannot exist in a library; plant one to prove the move clears it.
        state
            .cards
            .get_mut(&general)
            .unwrap()
            .counters
            .insert("x".to_string(), 1);
        let out = step(
            &mut state,
            &mut rng,
            ALICE,
            Action::MoveFromLibrary {
                n: 1,
                zone,
                from: None,
                face_down,
            },
        );
        // Face down out of the library, the card is re-minted — the whole instance, so its
        // casts come along.
        let general = landed(&out, general);
        assert_eq!(
            out.changes.reminted.len(),
            usize::from(face_down == Some(true))
        );
        let card = card_of(&state, general);
        assert_eq!(card.zone, zone);
        assert!(card.counters.is_empty(), "{zone:?}");
        assert_eq!(card.commander_casts, 2, "{zone:?}");
        if face_down == Some(true) {
            // A manifested commander is face down: its casts hidden from the other seats —
            // and, exiled face down unseen, from its owner too (nobody may look).
            let seen = view::card_view(card, Some(BOB)).expect("an id on the table");
            assert!(seen.def.is_none());
            assert_eq!(seen.commander_casts, 0);
            let own = view::card_view(card, Some(ALICE)).expect("an id on the table");
            assert_eq!(own.def.is_none(), zone == Zone::Exile, "{zone:?}");
            assert_eq!(own.commander_casts, if zone == Zone::Exile { 0 } else { 2 });
        }
    }
}

#[test]
fn knows_of_is_exactly_when_the_view_holds_the_card() {
    // The trackers' readability check (`view::knows_of`) and the view (`card_view_with`) must
    // never disagree, a shown library top and a face-down permanent included.
    let (mut state, mut rng) = started(2);
    let card = play_from_hand(&mut state, &mut rng, ALICE, 0);
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetFaceDown {
            card,
            face_down: true,
        },
    );
    step(&mut state, &mut rng, BOB, Action::RevealTop { n: 2 });
    let shown = view::shown_library_cards(&state);
    assert_eq!(shown.len(), 2);
    for viewer in [Some(ALICE), Some(BOB), None] {
        for instance in state.cards.values() {
            assert_eq!(
                view::knows_of(instance, viewer, &shown),
                view::card_view_with(instance, viewer, &shown).is_some(),
                "{viewer:?} {:?}",
                instance.zone
            );
        }
    }
}

// ---------- How many counters a card may carry ----------

/// Fill `card` with `MAX_CARD_COUNTERS` distinct names, one step each.
fn fill_card(state: &mut RoomState, rng: &mut PlayRng, card: CardId) {
    for n in 0..MAX_CARD_COUNTERS {
        step(state, rng, ALICE, counter(card, &format!("kind {n}"), 1));
    }
    assert_eq!(card_of(state, card).counters.len(), MAX_CARD_COUNTERS);
}

#[test]
fn a_card_carries_at_most_twelve_counter_names_and_existing_ones_still_move() {
    assert_eq!(MAX_CARD_COUNTERS, 12, "the cap's refusal message says 12");
    let (mut state, mut rng) = started(2);
    let card = play_from_hand(&mut state, &mut rng, ALICE, 0);
    fill_card(&mut state, &mut rng, card);
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            counter(card, "one too many", 1)
        ),
        ActionError::Invalid("a card can carry at most 12 kinds of counter")
    );
    // An existing name still moves both ways, and the no-op rule still answers first.
    step(&mut state, &mut rng, ALICE, counter(card, "kind 3", 4));
    assert_eq!(card_of(&state, card).counters.get("kind 3"), Some(&5));
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            counter(card, "one too many", -1)
        ),
        ActionError::Invalid("that card has none of that counter to remove")
    );
    // Taking one to zero frees its slot.
    step(&mut state, &mut rng, ALICE, counter(card, "kind 0", -1));
    step(
        &mut state,
        &mut rng,
        ALICE,
        counter(card, "one too many", 1),
    );
    assert_eq!(card_of(&state, card).counters.len(), MAX_CARD_COUNTERS);
    // The cap is per card: another card starts empty.
    let other = play_from_hand(&mut state, &mut rng, ALICE, 0);
    step(
        &mut state,
        &mut rng,
        ALICE,
        counter(other, "one too many", 1),
    );
}

#[test]
fn a_new_card_counter_name_is_held_to_the_player_counter_bounds() {
    let (mut state, mut rng) = started(2);
    let card = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let emoji_13 = "\u{1f600}".repeat(13);
    for name in ["poi\u{7}son", "tab\there", "new\nline", emoji_13.as_str()] {
        assert_eq!(
            refused(&mut state, &mut rng, ALICE, counter(card, name, 1)),
            ActionError::Invalid("that counter name is out of bounds"),
            "{name:?}"
        );
    }
    // Within the bounds: 12 four-byte characters (48 bytes), 24 ASCII ones; stored as typed
    // (trimmed, case kept — "+1/+1" and "Loyalty" are what a player means).
    let emoji_12 = "\u{1f600}".repeat(12);
    step(&mut state, &mut rng, ALICE, counter(card, &emoji_12, 1));
    step(&mut state, &mut rng, ALICE, counter(card, "  Loyalty ", 3));
    assert_eq!(card_of(&state, card).counters.get("Loyalty"), Some(&3));
    assert_eq!(MAX_PLAYER_COUNTER_NAME_BYTES, 48);
}

#[test]
fn a_table_saved_with_names_past_the_new_bounds_still_loads_and_its_counters_still_move() {
    let (mut state, mut rng) = started(2);
    let card = play_from_hand(&mut state, &mut rng, ALICE, 0);
    // A table persisted before the bounds: a control character in one name, more names than
    // the cap allows.
    let legacy = "old\u{7}name".to_string();
    {
        let instance = state.cards.get_mut(&card).expect("card");
        instance.counters.insert(legacy.clone(), 2);
        for n in 0..MAX_CARD_COUNTERS {
            instance.counters.insert(format!("legacy {n}"), 1);
        }
    }
    let json = serde_json::to_string(&state).expect("serialise");
    let mut state: RoomState = serde_json::from_str(&json).expect("an old table still loads");
    // Its names still move and come off…
    step(&mut state, &mut rng, ALICE, counter(card, &legacy, 1));
    assert_eq!(card_of(&state, card).counters.get(&legacy), Some(&3));
    step(&mut state, &mut rng, ALICE, counter(card, &legacy, -3));
    step(&mut state, &mut rng, ALICE, counter(card, "legacy 4", -1));
    // …and the same through a batch…
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CounterCards {
            cards: vec![card],
            name: "legacy 5".to_string(),
            delta: 2,
        },
    );
    assert_eq!(card_of(&state, card).counters.get("legacy 5"), Some(&3));
    // …while a new name waits until the card is back under the cap.
    assert_eq!(card_of(&state, card).counters.len(), MAX_CARD_COUNTERS - 1);
    step(&mut state, &mut rng, ALICE, counter(card, "fresh", 1));
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(card, "fresher", 1)),
        ActionError::Invalid("a card can carry at most 12 kinds of counter")
    );
}
