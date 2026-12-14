//! Whole-sequence tests for the table-wide designations (the monarch, the initiative),
//! day/night and seat flags (the city's blessing): who may take, give up and set each, what a
//! concede does to a designation its seat held, that a new game starts clean, that every
//! viewer sees them in snapshots and patches, and that a table saved before they existed still
//! reads. Every step is checked against the engine's contract (one version, at most one log
//! line; a refusal changes nothing).

use super::counters_tests::{refused, step};
use super::engine::{self, ActionError};
use super::rng::PlayRng;
use super::tests::{ALICE, BOB, CARA, act, card_of, last_log, lobby, now, seat_of, started};
use super::types::{
    Action, DayNight, Designation, RoomState, RoomStatus, SeatFlag, TableState, Zone,
};
use super::view;

fn take(designation: Designation) -> Action {
    Action::SetDesignation {
        designation,
        held: true,
    }
}

fn give_up(designation: Designation) -> Action {
    Action::SetDesignation {
        designation,
        held: false,
    }
}

fn blessing(on: bool) -> Action {
    Action::SetSeatFlag {
        flag: SeatFlag::CitysBlessing,
        on,
    }
}

fn day_night(value: Option<DayNight>) -> Action {
    Action::SetDayNight { value }
}

#[test]
fn the_monarch_moves_is_given_up_and_is_left_unclaimed_by_a_concede() {
    let (mut state, mut rng) = started(3);
    use Designation::Monarch;

    step(&mut state, &mut rng, ALICE, take(Monarch));
    assert_eq!(state.table.monarch, Some(ALICE));
    assert_eq!(last_log(&state), "Alice became the monarch");
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, take(Monarch)),
        ActionError::Invalid("you already hold that")
    );

    // Bob takes it from Alice (combat damage, by hand).
    step(&mut state, &mut rng, BOB, take(Monarch));
    assert_eq!(state.table.monarch, Some(BOB));
    assert_eq!(last_log(&state), "Bob became the monarch");
    // Only the holder gives it up.
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, give_up(Monarch)),
        ActionError::Invalid("you don't hold that")
    );
    step(&mut state, &mut rng, BOB, give_up(Monarch));
    assert_eq!(state.table.monarch, None);
    assert_eq!(last_log(&state), "Bob is no longer the monarch");
    assert_eq!(
        refused(&mut state, &mut rng, BOB, give_up(Monarch)),
        ActionError::Invalid("you don't hold that")
    );

    // Alice — the active seat — takes it and concedes: one version, one log line, nobody is
    // the monarch, and the turn passes on to the next seat still in.
    step(&mut state, &mut rng, ALICE, take(Monarch));
    assert_eq!(state.turn.active_seat, Some(ALICE));
    let log_before = state.log.len();
    let version = state.version;
    step(&mut state, &mut rng, ALICE, Action::Concede);
    assert_eq!(state.version, version + 1);
    assert_eq!(state.log.len(), log_before + 1, "exactly one line");
    assert_eq!(
        last_log(&state),
        "Alice conceded — the monarch is unclaimed — Bob's turn (turn 2)"
    );
    assert_eq!(state.turn.active_seat, Some(BOB));
    assert_eq!(state.table.monarch, None);
    assert_eq!(state.status, RoomStatus::Playing, "two seats are still in");

    // An out seat can't claim it back; a seat still in can.
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, take(Monarch)),
        ActionError::SeatOut
    );
    step(&mut state, &mut rng, CARA, take(Monarch));
    assert_eq!(state.table.monarch, Some(CARA));
}

#[test]
fn the_initiative_and_the_monarch_both_go_unclaimed_on_the_last_concede() {
    let (mut state, mut rng) = started(2);
    step(&mut state, &mut rng, BOB, take(Designation::Initiative));
    assert_eq!(last_log(&state), "Bob took the initiative");
    step(&mut state, &mut rng, BOB, take(Designation::Monarch));
    // Alice holding nothing concedes: nothing is said about designations.
    let (mut other, mut other_rng) = (state.clone(), PlayRng::seeded(3));
    act(&mut other, &mut other_rng, ALICE, Action::Concede);
    assert_eq!(last_log(&other), "Alice conceded — Bob wins");
    assert_eq!(other.table.monarch, Some(BOB));

    step(&mut state, &mut rng, BOB, give_up(Designation::Initiative));
    assert_eq!(last_log(&state), "Bob gave up the initiative");
    step(&mut state, &mut rng, BOB, take(Designation::Initiative));
    let log_before = state.log.len();
    step(&mut state, &mut rng, BOB, Action::Concede);
    assert_eq!(state.log.len(), log_before + 1);
    assert_eq!(
        last_log(&state),
        "Bob conceded — the monarch and the initiative are unclaimed — Alice wins"
    );
    assert_eq!(state.table.monarch, None);
    assert_eq!(state.table.initiative, None);
    assert_eq!(state.status, RoomStatus::Finished);
    // A finished table refuses them like any other action.
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, take(Designation::Monarch)),
        ActionError::NotPlaying
    );
}

#[test]
fn day_and_night_are_set_by_anyone_in_and_refused_unchanged() {
    let (mut state, mut rng) = started(2);
    step(&mut state, &mut rng, ALICE, day_night(Some(DayNight::Day)));
    assert_eq!(state.table.day_night, Some(DayNight::Day));
    assert_eq!(last_log(&state), "Alice made it day");
    assert_eq!(
        refused(&mut state, &mut rng, BOB, day_night(Some(DayNight::Day))),
        ActionError::Invalid("it is already day")
    );
    step(&mut state, &mut rng, BOB, day_night(Some(DayNight::Night)));
    assert_eq!(last_log(&state), "Bob made it night");
    step(&mut state, &mut rng, ALICE, day_night(None));
    assert_eq!(state.table.day_night, None);
    assert_eq!(last_log(&state), "Alice cleared day/night");
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, day_night(None)),
        ActionError::Invalid("it is already neither day nor night")
    );
}

#[test]
fn the_citys_blessing_is_the_seats_own_and_survives_a_concede() {
    let (mut state, mut rng) = started(3);
    step(&mut state, &mut rng, ALICE, blessing(true));
    assert!(
        seat_of(&state, ALICE)
            .flags
            .contains(&SeatFlag::CitysBlessing)
    );
    assert!(
        seat_of(&state, BOB).flags.is_empty(),
        "only the actor's seat"
    );
    assert_eq!(last_log(&state), "Alice has the city's blessing");
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, blessing(true)),
        ActionError::Invalid("you already have the city's blessing")
    );
    step(&mut state, &mut rng, ALICE, blessing(false));
    assert_eq!(last_log(&state), "Alice no longer has the city's blessing");
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, blessing(false)),
        ActionError::Invalid("you don't have the city's blessing")
    );

    // The patch of a flag change carries the seat, flags and all, to every viewer.
    let out = act(&mut state, &mut rng, ALICE, blessing(true));
    for viewer in [Some(ALICE), Some(BOB), None] {
        let patch = view::patch_for(&state, &out.changes, viewer);
        let seat = patch
            .seats
            .iter()
            .find(|s| s.id == ALICE)
            .expect("the changed seat");
        assert_eq!(seat.flags, vec![SeatFlag::CitysBlessing]);
    }
    // A concede keeps it (the seat is greyed out, harmlessly).
    step(&mut state, &mut rng, ALICE, Action::Concede);
    assert!(
        seat_of(&state, ALICE)
            .flags
            .contains(&SeatFlag::CitysBlessing)
    );
}

#[test]
fn a_designation_change_reaches_every_viewer_in_a_patch_and_a_snapshot() {
    let (mut state, mut rng) = started(2);
    let version = state.version;
    let out = act(&mut state, &mut rng, BOB, take(Designation::Monarch));
    assert_eq!(state.version, version + 1);
    assert!(out.changes.cards.is_empty() && out.changes.seats.is_empty());
    for viewer in [Some(ALICE), Some(BOB), None] {
        let patch = view::patch_for(&state, &out.changes, viewer);
        assert_eq!(patch.version, state.version);
        assert_eq!(patch.table.monarch, Some(BOB));
        assert_eq!(patch.log.len(), 1);
    }

    // A spectator's snapshot: the table state, the seat flags, and counters on an exiled card.
    let card = seat_of(&state, ALICE).hand[0];
    act(
        &mut state,
        &mut rng,
        ALICE,
        super::tests::mv(card, Zone::Exile),
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Counter {
            card,
            name: "time".to_string(),
            delta: 4,
        },
    );
    act(&mut state, &mut rng, ALICE, blessing(true));
    act(
        &mut state,
        &mut rng,
        ALICE,
        day_night(Some(DayNight::Night)),
    );
    let snapshot = view::snapshot_for(&state, None);
    assert_eq!(snapshot.table.monarch, Some(BOB));
    assert_eq!(snapshot.table.day_night, Some(DayNight::Night));
    let alice = snapshot.seats.iter().find(|s| s.id == ALICE).unwrap();
    assert_eq!(alice.flags, vec![SeatFlag::CitysBlessing]);
    let exiled = snapshot.cards.iter().find(|c| c.id == card).unwrap();
    assert_eq!(exiled.zone, Zone::Exile);
    assert_eq!(exiled.counters.get("time"), Some(&4));
    assert_eq!(card_of(&state, card).counters.get("time"), Some(&4));
}

#[test]
fn a_new_game_starts_with_no_designations_and_no_flags() {
    let mut state = lobby(2);
    state.table = TableState {
        monarch: Some(ALICE),
        initiative: Some(BOB),
        day_night: Some(DayNight::Night),
    };
    for seat in &mut state.seats {
        seat.flags.insert(SeatFlag::CitysBlessing);
    }
    let mut rng = PlayRng::seeded(7);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    assert_eq!(state.table, TableState::default());
    assert!(state.seats.iter().all(|s| s.flags.is_empty()));
}

#[test]
fn a_table_saved_before_designations_and_cast_counts_still_reads() {
    let (mut state, mut rng) = started(2);
    let general = super::tests::commander_of(&state, ALICE);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::CommanderCast {
            card: general,
            delta: 2,
        },
    );
    act(&mut state, &mut rng, ALICE, take(Designation::Monarch));
    act(&mut state, &mut rng, ALICE, blessing(true));

    // Strip every key this feature added, as an older server would have written the row.
    let mut json = serde_json::to_value(&state).expect("serialise");
    let root = json.as_object_mut().unwrap();
    assert!(root.remove("table").is_some());
    for seat in root["seats"].as_array_mut().unwrap() {
        assert!(seat.as_object_mut().unwrap().remove("flags").is_some());
    }
    for card in root["cards"].as_object_mut().unwrap().values_mut() {
        assert!(
            card.as_object_mut()
                .unwrap()
                .remove("commander_casts")
                .is_some()
        );
    }
    let old: RoomState = serde_json::from_value(json).expect("an older table still parses");
    assert_eq!(old.table, TableState::default());
    assert!(old.seats.iter().all(|s| s.flags.is_empty()));
    assert!(old.cards.values().all(|c| c.commander_casts == 0));
    // …and the wire views it produces default the same way when read back by a client.
    let mut snap = serde_json::to_value(view::snapshot_for(&old, None)).unwrap();
    snap.as_object_mut().unwrap().remove("table");
    let back: super::types::Snapshot = serde_json::from_value(snap).unwrap();
    assert_eq!(back.table, TableState::default());
}

#[test]
fn an_out_host_keeps_its_table_powers_but_never_a_designation_or_day_night() {
    let (mut state, mut rng) = started(3);
    assert!(seat_of(&state, ALICE).is_host);
    step(&mut state, &mut rng, ALICE, take(Designation::Monarch));
    step(&mut state, &mut rng, ALICE, take(Designation::Initiative));
    step(&mut state, &mut rng, ALICE, blessing(true));
    assert_eq!(state.turn.active_seat, Some(ALICE));

    // The active host concedes holding both: one version, one log line saying both are
    // unclaimed and passing the turn (the concede's own walk).
    let log_before = state.log.len();
    let version = state.version;
    step(&mut state, &mut rng, ALICE, Action::Concede);
    assert_eq!(state.version, version + 1);
    assert_eq!(state.log.len(), log_before + 1);
    assert_eq!(
        last_log(&state),
        "Alice conceded — the monarch and the initiative are unclaimed — Bob's turn (turn 2)"
    );
    assert_eq!(state.table.monarch, None);
    assert_eq!(state.table.initiative, None);
    assert_eq!(state.turn.active_seat, Some(BOB));

    // Out, the host can take nothing back, set no day/night and touch no seat flag…
    for action in [
        take(Designation::Monarch),
        take(Designation::Initiative),
        give_up(Designation::Monarch),
        day_night(Some(DayNight::Day)),
        blessing(false),
    ] {
        assert_eq!(
            refused(&mut state, &mut rng, ALICE, action),
            ActionError::SeatOut
        );
    }
    // …while its host power still works (and passes the turn to a seat still in).
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetActive { seat: CARA },
    );
    assert_eq!(state.turn.active_seat, Some(CARA));
    // A seat still in takes the monarch that went unclaimed.
    step(&mut state, &mut rng, BOB, take(Designation::Monarch));
    assert_eq!(state.table.monarch, Some(BOB));
}
