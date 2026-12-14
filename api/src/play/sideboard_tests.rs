//! The cards that start **outside the deck**: a companion (public, in the command zone in every
//! format) and a sideboard (a hidden zone only its owner sees). These run whole *sequences* —
//! a Wish fetching a card, casting it, losing it, putting it back — and after **every** step
//! hold the snapshot and the patch as the owner, an opponent and a spectator see them to the
//! same rule: nobody but the owner ever gets a sideboard card's view, the counts are right, a
//! card going into a sideboard is `removed` for everyone else, and the log says "a card"
//! whenever nobody saw it. Refusals leave the table byte-identical, and another seat's
//! sideboard id answers exactly like an id that never existed.

use chrono::{DateTime, Utc};

use super::engine::{self, ActionError, Changes};
use super::rng::PlayRng;
use super::types::{
    Action, CardDef, CardFace, CardId, CardView, Placement, RoomState, SeatId, SeatState, Zone,
};
use super::view;

const ALICE: SeatId = 10;
const BOB: SeatId = 11;
/// An id no card at the table has (the RNG mints random `u32`s; the tests check it is free).
const MADE_UP: CardId = 4_000_000_001;

fn now() -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(1_700_000_000, 0).expect("a valid timestamp")
}

fn def(name: &str) -> CardDef {
    CardDef {
        card_id: Some(format!("ext-{name}")),
        game: "mtg".to_string(),
        name: name.to_string(),
        faces: vec![CardFace {
            name: name.to_string(),
            mana_cost: Some("{1}".to_string()),
            type_line: Some("Creature — Test".to_string()),
            oracle_text: None,
            power: Some("1".to_string()),
            toughness: Some("1".to_string()),
            loyalty: None,
        }],
        back_image: false,
        has_image: true,
        colors: Vec::new(),
        cmc: Some(1.0),
        is_commander: false,
        is_token: false,
        is_companion: false,
        is_sideboard: false,
    }
}

/// A commander, a companion, twenty main cards and a three-card sideboard — every name
/// prefixed by the seat so a leak names its owner.
fn deck(who: &str) -> Vec<CardDef> {
    let mut deck = Vec::new();
    let mut general = def(&format!("{who} General"));
    general.is_commander = true;
    deck.push(general);
    let mut companion = def(&format!("{who} Companion"));
    companion.is_companion = true;
    deck.push(companion);
    for n in 0..20 {
        deck.push(def(&format!("{who} Main {n}")));
    }
    for n in 0..3 {
        let mut side = def(&format!("{who} Secret Side {n}"));
        side.is_sideboard = true;
        deck.push(side);
    }
    deck
}

fn started() -> (RoomState, PlayRng) {
    let seats = vec![
        engine::new_seat_state(ALICE, 0, "Alice".into(), true, deck("Alice"), None, 40),
        engine::new_seat_state(BOB, 1, "Bob".into(), false, deck("Bob"), None, 40),
    ];
    let mut state = engine::new_room_state("commander", 40, seats);
    let mut rng = PlayRng::seeded(11);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    state.turn.active_seat = Some(ALICE);
    assert!(!state.cards.contains_key(&MADE_UP));
    (state, rng)
}

fn seat(state: &RoomState, id: SeatId) -> &SeatState {
    state.seats.iter().find(|s| s.id == id).expect("seat")
}

/// The id a moved card ended under: going face down out of the hidden sideboard, and face
/// down back into it, re-mints the card (`Changes::reminted`); anything else keeps its id.
fn landed(changes: &Changes, old: CardId) -> CardId {
    changes
        .reminted
        .iter()
        .find(|r| r.old == old)
        .map_or(old, |r| r.new)
}

fn mv(card: CardId, zone: Zone) -> Action {
    Action::MoveCard {
        card,
        zone,
        placement: None,
        x: None,
        y: None,
        face_down: None,
        face: None,
    }
}

fn by_name(state: &RoomState, name: &str) -> CardId {
    state
        .cards
        .values()
        .find(|c| c.def.name == name)
        .unwrap_or_else(|| panic!("{name}"))
        .id
}

/// Every id in any seat's sideboard other than `viewer`'s own.
fn foreign_sideboard_ids(state: &RoomState, viewer: Option<SeatId>) -> Vec<CardId> {
    state
        .seats
        .iter()
        .filter(|s| Some(s.id) != viewer)
        .flat_map(|s| s.sideboard.iter().copied())
        .collect()
}

/// The visibility rule, for the owner, the opponent and a spectator, on the snapshot and on
/// the patch `changes` produced.
fn assert_views(state: &RoomState, changes: &Changes) {
    for viewer in [Some(ALICE), Some(BOB), None] {
        let snapshot = view::snapshot_for(state, viewer);
        let patch = view::patch_for(state, changes, viewer);
        let hidden = foreign_sideboard_ids(state, viewer);
        let check_cards = |cards: &[CardView], what: &str| {
            for card in cards {
                assert!(
                    !hidden.contains(&card.id),
                    "{what}: {viewer:?} got a view of another seat's sideboard card {}",
                    card.id
                );
                if card.zone == Zone::Sideboard {
                    assert_eq!(Some(card.owner), viewer, "{what}: {card:?}");
                    assert!(card.def.is_some());
                }
            }
        };
        check_cards(&snapshot.cards, "snapshot");
        check_cards(&patch.cards, "patch");
        for seats in [&snapshot.seats, &patch.seats] {
            for shown in seats {
                let real = seat(state, shown.id);
                assert_eq!(shown.sideboard_count as usize, real.sideboard.len());
                if viewer == Some(shown.id) {
                    assert_eq!(shown.sideboard, real.sideboard, "the owner sees its ids");
                } else {
                    assert!(shown.sideboard.is_empty(), "{viewer:?} got ids: {shown:?}");
                }
            }
        }
        // The owner's snapshot carries every one of its own sideboard cards in full.
        if let Some(me) = viewer {
            for id in &seat(state, me).sideboard {
                let card = snapshot
                    .cards
                    .iter()
                    .find(|c| c.id == *id)
                    .expect("own sideboard card");
                assert_eq!(card.zone, Zone::Sideboard);
            }
        }
        // A changed card now in someone else's sideboard reaches this viewer only as removed —
        // unless it is a re-minted card's new id (a face-down card gone back into the
        // sideboard), which a viewer that may not see it is never told at all.
        let fresh: Vec<CardId> = changes.reminted.iter().map(|r| r.new).collect();
        for id in &changes.cards {
            if hidden.contains(id) && fresh.contains(id) {
                assert!(!patch.removed.contains(id), "{viewer:?}: new id {id} told");
                assert!(!patch.cards.iter().any(|c| c.id == *id), "{viewer:?}: {id}");
            } else if hidden.contains(id) {
                assert!(patch.removed.contains(id), "{viewer:?}: {id} not removed");
            }
        }
        assert_eq!(snapshot.version, state.version);
    }
}

/// Apply one accepted step: the version bumps by one, at most one log line, every view holds.
fn step(state: &mut RoomState, rng: &mut PlayRng, actor: SeatId, action: Action) -> Changes {
    let version = state.version;
    let next_log = state.next_log_id;
    let outcome = engine::apply(state, actor, action, rng, now()).expect("accepted");
    assert_eq!(state.version, version + 1);
    assert!(state.next_log_id - next_log <= 1, "at most one log line");
    assert_views(state, &outcome.changes);
    outcome.changes
}

/// A refused step: the error, and the table byte-identical.
fn refused(state: &mut RoomState, rng: &mut PlayRng, actor: SeatId, action: Action) -> ActionError {
    let before = serde_json::to_string(&*state).unwrap();
    let err = engine::apply(state, actor, action, rng, now()).expect_err("refused");
    assert_eq!(serde_json::to_string(&*state).unwrap(), before, "{err:?}");
    err
}

fn last_log(state: &RoomState) -> String {
    state.log.last().expect("a log line").text.clone()
}

#[test]
fn the_game_starts_with_the_companion_public_and_the_sideboard_hidden() {
    let (state, _) = started();
    let alice = seat(&state, ALICE);
    assert_eq!(alice.sideboard.len(), 3);
    assert_eq!(alice.command.len(), 2, "the commander and the companion");
    assert_eq!(alice.library.len() + alice.hand.len(), 20);
    let companion = by_name(&state, "Alice Companion");
    let card = &state.cards[&companion];
    assert_eq!(card.zone, Zone::Command);
    assert!(card.def.is_companion && !card.def.is_commander);
    for id in &alice.sideboard {
        assert_eq!(state.cards[id].zone, Zone::Sideboard);
    }
    // The opponent and a spectator see the companion whole and the sideboard as a count.
    for viewer in [Some(BOB), None] {
        let snapshot = view::snapshot_for(&state, viewer);
        let shown = snapshot.cards.iter().find(|c| c.id == companion).unwrap();
        assert!(shown.def.as_ref().unwrap().is_companion);
        let alice = snapshot.seats.iter().find(|s| s.id == ALICE).unwrap();
        assert_eq!(alice.sideboard_count, 3);
        assert!(alice.sideboard.is_empty());
        let json = serde_json::to_string(&snapshot).unwrap();
        assert!(!json.contains("Alice Secret Side"), "{viewer:?}");
    }
    assert_views(&state, &Changes::default());
}

#[test]
fn a_wish_card_goes_round_the_table_and_back_to_the_sideboard() {
    let (mut state, mut rng) = started();
    let wish = seat(&state, ALICE).sideboard[0];
    let name = state.cards[&wish].def.name.clone();

    // Sideboard → hand: hidden to hidden, so "a card"; everyone else gets it as removed.
    let changes = step(&mut state, &mut rng, ALICE, mv(wish, Zone::Hand));
    assert_eq!(last_log(&state), "Alice moved a card to the hand");
    assert!(
        view::patch_for(&state, &changes, Some(BOB))
            .removed
            .contains(&wish)
    );
    assert_eq!(seat(&state, ALICE).sideboard.len(), 2);
    assert!(seat(&state, ALICE).hand.contains(&wish));

    // Cast: hand → battlefield names it (everyone is about to see it).
    step(&mut state, &mut rng, ALICE, mv(wish, Zone::Battlefield));
    assert_eq!(
        last_log(&state),
        format!("Alice moved {name} to the battlefield")
    );
    assert!(
        view::snapshot_for(&state, Some(BOB))
            .cards
            .iter()
            .any(|c| c.id == wish && c.def.is_some())
    );

    // Dies.
    step(&mut state, &mut rng, ALICE, mv(wish, Zone::Graveyard));
    assert_eq!(
        last_log(&state),
        format!("Alice moved {name} to the graveyard")
    );

    // Graveyard → sideboard: it came from somewhere public, so it is named — and it leaves
    // every other viewer's map.
    let changes = step(&mut state, &mut rng, ALICE, mv(wish, Zone::Sideboard));
    assert_eq!(
        last_log(&state),
        format!("Alice moved {name} to the sideboard")
    );
    for viewer in [Some(BOB), None] {
        let patch = view::patch_for(&state, &changes, viewer);
        assert!(patch.removed.contains(&wish), "{viewer:?}");
        assert!(patch.cards.iter().all(|c| c.id != wish));
    }
    let own = view::patch_for(&state, &changes, Some(ALICE));
    assert!(
        own.cards
            .iter()
            .any(|c| c.id == wish && c.zone == Zone::Sideboard)
    );
    let alice = seat(&state, ALICE);
    assert_eq!(alice.sideboard.len(), 3);
    assert_eq!(
        *alice.sideboard.last().unwrap(),
        wish,
        "a sideboard keeps arrival order"
    );
    let card = &state.cards[&wish];
    assert!(!card.tapped && !card.face_down && !card.revealed && card.counters.is_empty());
}

#[test]
fn a_sideboard_card_to_the_library_bottom_is_a_card_and_forgets_the_peek() {
    let (mut state, mut rng) = started();
    let side = seat(&state, ALICE).sideboard[1];
    let library_before = seat(&state, ALICE).library.len();
    step(&mut state, &mut rng, ALICE, Action::LookTop { n: 2 });
    assert_eq!(seat(&state, ALICE).peeked.len(), 2);

    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: side,
            zone: Zone::Library,
            placement: Some(Placement::Bottom),
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    assert_eq!(
        last_log(&state),
        "Alice put a card on the bottom of their library"
    );
    let alice = seat(&state, ALICE);
    assert_eq!(*alice.library.last().unwrap(), side);
    assert_eq!(alice.library.len(), library_before + 1);
    assert!(
        alice.peeked.is_empty(),
        "a card put into the library clears the peek"
    );
    assert_eq!(alice.sideboard.len(), 2);
    // A library is a count to everyone — the owner too.
    assert!(
        view::snapshot_for(&state, Some(ALICE))
            .cards
            .iter()
            .all(|c| c.id != side)
    );
}

#[test]
fn a_hand_card_and_a_sideboard_card_swap_unseen() {
    let (mut state, mut rng) = started();
    let from_hand = seat(&state, ALICE).hand[0];
    let from_side = seat(&state, ALICE).sideboard[2];

    // Reveal it first: a revealed hand card that goes into the sideboard is hidden again.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: from_hand,
            revealed: true,
        },
    );
    let changes = step(&mut state, &mut rng, ALICE, mv(from_hand, Zone::Sideboard));
    assert_eq!(last_log(&state), "Alice moved a card to the sideboard");
    assert!(!state.cards[&from_hand].revealed);
    assert!(
        view::patch_for(&state, &changes, Some(BOB))
            .removed
            .contains(&from_hand)
    );
    assert!(
        view::patch_for(&state, &changes, None)
            .removed
            .contains(&from_hand)
    );

    step(&mut state, &mut rng, ALICE, mv(from_side, Zone::Hand));
    assert_eq!(last_log(&state), "Alice moved a card to the hand");
    let alice = seat(&state, ALICE);
    assert_eq!(alice.hand.len(), 7);
    assert_eq!(alice.sideboard.len(), 3);
    assert!(alice.sideboard.contains(&from_hand) && alice.hand.contains(&from_side));
}

#[test]
fn the_companion_is_played_from_the_command_zone_in_public() {
    let (mut state, mut rng) = started();
    let companion = by_name(&state, "Alice Companion");
    step(&mut state, &mut rng, ALICE, mv(companion, Zone::Hand));
    assert_eq!(last_log(&state), "Alice moved Alice Companion to the hand");
    step(
        &mut state,
        &mut rng,
        ALICE,
        mv(companion, Zone::Battlefield),
    );
    assert_eq!(
        last_log(&state),
        "Alice moved Alice Companion to the battlefield"
    );
    let card = &state.cards[&companion];
    assert!(card.def.is_companion && !card.def.is_commander);
}

#[test]
fn face_down_from_the_sideboard_stays_a_card() {
    let (mut state, mut rng) = started();
    let side = seat(&state, ALICE).sideboard[0];
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: side,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
            face: None,
        },
    );
    assert_eq!(last_log(&state), "Alice moved a card to the battlefield");
    // Face down out of the hidden sideboard: a new id, the old one told to its owner alone.
    let old = side;
    let side = landed(&changes, side);
    assert_ne!(side, old);
    assert!(
        view::patch_for(&state, &changes, Some(ALICE))
            .removed
            .contains(&old)
    );
    for viewer in [Some(BOB), None] {
        assert!(
            !view::patch_for(&state, &changes, viewer)
                .removed
                .contains(&old)
        );
    }
    let theirs = view::snapshot_for(&state, Some(BOB));
    let shown = theirs.cards.iter().find(|c| c.id == side).unwrap();
    assert!(shown.def.is_none() && shown.face_down);
    // Back into the sideboard from face down: still never named, and re-minted again (every
    // viewer held the face-down id; nobody but its owner learns the new one).
    let changes = step(&mut state, &mut rng, ALICE, mv(side, Zone::Sideboard));
    assert_eq!(last_log(&state), "Alice moved a card to the sideboard");
    let back = landed(&changes, side);
    assert_ne!(back, side);
    for viewer in [Some(ALICE), Some(BOB), None] {
        let patch = view::patch_for(&state, &changes, viewer);
        assert!(patch.removed.contains(&side), "{viewer:?}");
        assert!(!patch.removed.contains(&back), "{viewer:?}");
    }
    assert!(!state.cards[&back].face_down);
}

#[test]
fn only_your_own_non_token_cards_go_into_your_sideboard() {
    let (mut state, mut rng) = started();
    // A token: refused, not deleted.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CreateToken {
            name: "Clue".into(),
            card_id: None,
            type_line: Some("Token Artifact — Clue".into()),
            power_toughness: None,
            colors: Vec::new(),
            x: None,
            y: None,
            count: 1,
        },
    );
    let token = *seat(&state, ALICE).battlefield.last().unwrap();
    let err = refused(&mut state, &mut rng, ALICE, mv(token, Zone::Sideboard));
    assert_eq!(err.code(), "not_sideboardable");

    // A card Alice controls but Bob owns: refused (it goes home to Bob's zones, never into
    // anyone's sideboard by a borrower).
    let bobs = seat(&state, BOB).hand[0];
    step(&mut state, &mut rng, BOB, mv(bobs, Zone::Battlefield));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: bobs,
            x: None,
            y: None,
        },
    );
    let err = refused(&mut state, &mut rng, ALICE, mv(bobs, Zone::Sideboard));
    assert_eq!(err.code(), "not_sideboardable");
    // …and Bob, who owns it but does not control it, can't move it at all.
    let err = refused(&mut state, &mut rng, BOB, mv(bobs, Zone::Sideboard));
    assert_eq!(err, ActionError::NotYourCard);
}

#[test]
fn another_seats_sideboard_id_answers_exactly_like_a_made_up_one() {
    let (mut state, mut rng) = started();
    let theirs = seat(&state, ALICE).sideboard[0];
    // Bob needs a permanent of his own for the attach cases.
    let bobs = seat(&state, BOB).hand[0];
    step(&mut state, &mut rng, BOB, mv(bobs, Zone::Battlefield));

    let every_action = |card: CardId| -> Vec<Action> {
        vec![
            mv(card, Zone::Hand),
            mv(card, Zone::Battlefield),
            mv(card, Zone::Sideboard),
            Action::MoveLibraryCard {
                card,
                zone: Zone::Hand,
                placement: None,
                x: None,
                y: None,
                face_down: None,
            },
            Action::ReorderTop { cards: vec![card] },
            Action::BottomRandom { cards: vec![card] },
            Action::SetPosition {
                card,
                x: 0.5,
                y: 0.5,
            },
            Action::Tap { card, tapped: true },
            Action::ToggleFace { card },
            Action::SetFaceDown {
                card,
                face_down: true,
            },
            Action::Counter {
                card,
                name: "+1/+1".into(),
                delta: 1,
            },
            Action::CommanderCast { card, delta: 1 },
            Action::Reveal {
                card,
                revealed: true,
            },
            Action::Attach { card, to: None },
            Action::Attach {
                card: bobs,
                to: Some(card),
            },
            Action::TakeControl {
                card,
                x: None,
                y: None,
            },
            Action::CloneCard { card },
            Action::GiveControl { card, to: ALICE },
            Action::GiveControl { card, to: BOB },
            Action::MoveCard {
                card,
                zone: Zone::Battlefield,
                placement: None,
                x: None,
                y: None,
                face_down: None,
                face: Some(1),
            },
        ]
    };
    for (real, fake) in every_action(theirs).into_iter().zip(every_action(MADE_UP)) {
        let on_real = refused(&mut state, &mut rng, BOB, real.clone());
        let on_fake = refused(&mut state, &mut rng, BOB, fake);
        assert_eq!(on_real, on_fake, "{real:?}");
        assert_eq!(on_real, ActionError::NoSuchCard, "{real:?}");
    }
}

#[test]
fn nothing_but_a_move_applies_to_your_own_sideboard_card() {
    let (mut state, mut rng) = started();
    let mine = seat(&state, ALICE).sideboard[0];
    let target = seat(&state, ALICE).hand[0];
    step(&mut state, &mut rng, ALICE, mv(target, Zone::Battlefield));
    for (action, expected) in [
        (
            Action::Tap {
                card: mine,
                tapped: true,
            },
            ActionError::WrongZone,
        ),
        (Action::ToggleFace { card: mine }, ActionError::WrongZone),
        (
            Action::SetFaceDown {
                card: mine,
                face_down: true,
            },
            ActionError::WrongZone,
        ),
        (
            Action::Counter {
                card: mine,
                name: "+1/+1".into(),
                delta: 1,
            },
            ActionError::WrongZone,
        ),
        (
            Action::CommanderCast {
                card: mine,
                delta: 1,
            },
            ActionError::WrongZone,
        ),
        (
            Action::Reveal {
                card: mine,
                revealed: true,
            },
            ActionError::WrongZone,
        ),
        (
            Action::Attach {
                card: mine,
                to: Some(target),
            },
            ActionError::WrongZone,
        ),
        (
            Action::Attach {
                card: target,
                to: Some(mine),
            },
            ActionError::WrongZone,
        ),
        (
            Action::SetPosition {
                card: mine,
                x: 0.1,
                y: 0.1,
            },
            ActionError::WrongZone,
        ),
        (Action::CloneCard { card: mine }, ActionError::WrongZone),
        (
            Action::GiveControl {
                card: mine,
                to: BOB,
            },
            ActionError::WrongZone,
        ),
        (
            Action::TakeControl {
                card: mine,
                x: None,
                y: None,
            },
            ActionError::WrongZone,
        ),
        (
            Action::MoveLibraryCard {
                card: mine,
                zone: Zone::Hand,
                placement: None,
                x: None,
                y: None,
                face_down: None,
            },
            ActionError::WrongZone,
        ),
        (
            Action::ReorderTop { cards: vec![mine] },
            ActionError::NoSuchCard,
        ),
        (
            Action::BottomRandom { cards: vec![mine] },
            ActionError::NoSuchCard,
        ),
    ] {
        assert_eq!(
            refused(&mut state, &mut rng, ALICE, action.clone()),
            expected,
            "{action:?}"
        );
    }
}

#[test]
fn draws_shuffles_mulligans_and_library_reads_never_touch_the_sideboard() {
    let (mut state, mut rng) = started();
    let sideboard = seat(&state, ALICE).sideboard.clone();
    let untouched = |state: &RoomState| {
        assert_eq!(seat(state, ALICE).sideboard, sideboard);
        for id in &sideboard {
            assert_eq!(state.cards[id].zone, Zone::Sideboard);
        }
    };
    step(&mut state, &mut rng, ALICE, Action::Draw { n: 30 });
    untouched(&state);
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 7 },
    );
    untouched(&state);
    step(&mut state, &mut rng, ALICE, Action::Shuffle);
    untouched(&state);
    let peek = engine::apply(&mut state, ALICE, Action::SearchLibrary, &mut rng, now())
        .unwrap()
        .peek
        .unwrap();
    assert!(peek.cards.iter().all(|c| !sideboard.contains(&c.id)));
    let peek = engine::apply(
        &mut state,
        ALICE,
        Action::LookTop { n: 30 },
        &mut rng,
        now(),
    )
    .unwrap()
    .peek
    .unwrap();
    assert!(peek.cards.iter().all(|c| !sideboard.contains(&c.id)));
    untouched(&state);
}

#[test]
fn a_table_and_a_decklist_stored_before_the_sideboard_still_load() {
    let (state, _) = started();
    // Strip every new field, as a row written before this change would have it.
    let mut json = serde_json::to_value(&state).unwrap();
    for seat in json["seats"].as_array_mut().unwrap() {
        let seat = seat.as_object_mut().unwrap();
        seat.remove("sideboard");
        for def in seat["deck"].as_array_mut().unwrap() {
            let def = def.as_object_mut().unwrap();
            def.remove("is_companion");
            def.remove("is_sideboard");
        }
    }
    for card in json["cards"].as_object_mut().unwrap().values_mut() {
        let def = card["def"].as_object_mut().unwrap();
        def.remove("is_companion");
        def.remove("is_sideboard");
    }
    let text = json.to_string();
    for key in ["\"sideboard\":", "\"is_companion\":", "\"is_sideboard\":"] {
        assert!(!text.contains(key), "{key}");
    }
    let old: RoomState = serde_json::from_str(&text).expect("an old table loads");
    assert!(old.seats.iter().all(|s| s.sideboard.is_empty()));
    assert!(
        old.cards
            .values()
            .all(|c| !c.def.is_companion && !c.def.is_sideboard)
    );
    // A seat's stored decklist (`play_seats.deck_json`) from before reads as all deck.
    let deck: Vec<CardDef> = serde_json::from_value(json["seats"][0]["deck"].clone()).unwrap();
    assert!(deck.iter().all(|d| !d.is_companion && !d.is_sideboard));
}

#[test]
fn a_card_from_the_sideboard_looks_exactly_like_a_main_deck_copy() {
    // The same card in the main deck and (twice) in the sideboard.
    let mut alice = deck("Alice");
    alice.push(def("Shared Card"));
    for _ in 0..2 {
        let mut side = def("Shared Card");
        side.is_sideboard = true;
        alice.push(side);
    }
    let seats = vec![
        engine::new_seat_state(ALICE, 0, "Alice".into(), true, alice, None, 40),
        engine::new_seat_state(BOB, 1, "Bob".into(), false, deck("Bob"), None, 40),
    ];
    let mut state = engine::new_room_state("commander", 40, seats);
    let mut rng = PlayRng::seeded(11);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    state.turn.active_seat = Some(ALICE);

    // Provenance is load-time only: the stored decklist keeps it, no table card carries it.
    assert_eq!(
        seat(&state, ALICE)
            .deck
            .iter()
            .filter(|d| d.is_sideboard)
            .count(),
        5
    );
    assert!(state.cards.values().all(|c| !c.def.is_sideboard));
    let sides: Vec<CardId> = seat(&state, ALICE)
        .sideboard
        .iter()
        .copied()
        .filter(|id| state.cards[id].def.name == "Shared Card")
        .collect();
    assert_eq!(sides.len(), 2);
    let main = state
        .cards
        .values()
        .find(|c| c.def.name == "Shared Card" && c.zone != Zone::Sideboard)
        .expect("the main-deck copy")
        .id;
    let main_def = state.cards[&main].def.clone();
    assert!(!main_def.is_sideboard);

    // The owner's own view of a sideboard card says nothing about where it came from.
    let own = view::snapshot_for(&state, Some(ALICE));
    for id in &sides {
        let shown = own.cards.iter().find(|c| c.id == *id).expect("own card");
        assert_eq!(shown.zone, Zone::Sideboard);
        assert_eq!(shown.def.as_ref(), Some(&main_def));
    }

    // Every viewer that receives the card gets the main-deck copy's def, in the snapshot and
    // the patch alike.
    let same_everywhere = |state: &RoomState, changes: &Changes, id: CardId| {
        for viewer in [Some(ALICE), Some(BOB), None] {
            let snapshot = view::snapshot_for(state, viewer);
            let shown = snapshot.cards.iter().find(|c| c.id == id).expect("shown");
            assert_eq!(shown.def.as_ref(), Some(&main_def), "snapshot {viewer:?}");
            let patch = view::patch_for(state, changes, viewer);
            let shown = patch.cards.iter().find(|c| c.id == id).expect("patched");
            assert_eq!(shown.def.as_ref(), Some(&main_def), "patch {viewer:?}");
        }
    };

    // Sideboard → hand → reveal.
    step(&mut state, &mut rng, ALICE, mv(sides[0], Zone::Hand));
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: sides[0],
            revealed: true,
        },
    );
    same_everywhere(&state, &changes, sides[0]);

    // Sideboard → hand → battlefield.
    step(&mut state, &mut rng, ALICE, mv(sides[1], Zone::Hand));
    let changes = step(&mut state, &mut rng, ALICE, mv(sides[1], Zone::Battlefield));
    same_everywhere(&state, &changes, sides[1]);
}

#[test]
fn a_conceded_seat_keeps_its_sideboard_hidden_and_moves_nothing_in_or_out() {
    // Three seats, so Alice's concede is not the last word: the turn passes on and the game
    // goes on around her sideboard.
    const CY: SeatId = 12;
    let seats = vec![
        engine::new_seat_state(ALICE, 0, "Alice".into(), true, deck("Alice"), None, 40),
        engine::new_seat_state(BOB, 1, "Bob".into(), false, deck("Bob"), None, 40),
        engine::new_seat_state(CY, 2, "Cy".into(), false, deck("Cy"), None, 40),
    ];
    let mut state = engine::new_room_state("commander", 40, seats);
    let mut rng = PlayRng::seeded(12);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    state.turn.active_seat = Some(ALICE);
    assert!(!state.cards.contains_key(&MADE_UP));

    let sideboard_before = seat(&state, ALICE).sideboard.clone();
    assert_eq!(sideboard_before.len(), 3);
    let in_hand = seat(&state, ALICE).hand[0];
    let bobs_side = seat(&state, BOB).sideboard[0];

    // The active seat concedes: the turn moves on, the sideboard stays put and hidden.
    step(&mut state, &mut rng, ALICE, Action::Concede);
    assert!(seat(&state, ALICE).out);
    assert_eq!(state.turn.active_seat, Some(BOB));
    assert_eq!(seat(&state, ALICE).sideboard, sideboard_before);

    // Out of the game, nothing goes in or out of it — and the answer is `seat_out` whatever
    // the id names (her own card, another seat's sideboard card, an id that never existed), so
    // the refusal tells her nothing about anyone's sideboard.
    for action in [
        mv(sideboard_before[0], Zone::Hand),
        mv(sideboard_before[0], Zone::Battlefield),
        mv(in_hand, Zone::Sideboard),
        mv(bobs_side, Zone::Hand),
        mv(MADE_UP, Zone::Sideboard),
    ] {
        let err = refused(&mut state, &mut rng, ALICE, action.clone());
        assert_eq!(err, ActionError::SeatOut, "{action:?}");
    }

    // The others play on, and a card into a sideboard still reaches nobody else.
    let bobs_hand = seat(&state, BOB).hand[0];
    step(&mut state, &mut rng, BOB, mv(bobs_hand, Zone::Sideboard));
    step(&mut state, &mut rng, BOB, mv(bobs_side, Zone::Hand));
}

/// Give a sideboard card a real back face (a modal double-faced card), in place.
fn make_mdfc(state: &mut RoomState, id: CardId, back: &str) {
    let card = state.cards.get_mut(&id).expect("card");
    let mut back_face = card.def.faces[0].clone();
    back_face.name = back.to_string();
    back_face.type_line = Some("Land".to_string());
    card.def.faces.push(back_face);
    card.def.back_image = true;
}

fn mv_face(card: CardId, zone: Zone, face_down: Option<bool>, face: Option<u8>) -> Action {
    Action::MoveCard {
        card,
        zone,
        placement: None,
        x: None,
        y: None,
        face_down,
        face,
    }
}

#[test]
fn a_sideboard_card_plays_its_back_face_like_a_hand_card() {
    let (mut state, mut rng) = started();
    let side = seat(&state, ALICE).sideboard[0];
    make_mdfc(&mut state, side, "Alice Secret Back");

    // A face the card doesn't have: refused before anything moves.
    let err = refused(
        &mut state,
        &mut rng,
        ALICE,
        mv_face(side, Zone::Battlefield, None, Some(2)),
    );
    assert_eq!(err.code(), "invalid");

    // Face up on its back: public on arrival, so the log names it and the face it shows.
    step(
        &mut state,
        &mut rng,
        ALICE,
        mv_face(side, Zone::Battlefield, None, Some(1)),
    );
    assert_eq!(state.cards[&side].face_index, 1);
    assert_eq!(
        last_log(&state),
        "Alice moved Alice Secret Side 0 to the battlefield as Alice Secret Back"
    );

    // Back into the sideboard: `face` is ignored there and the card waits on its front.
    step(
        &mut state,
        &mut rng,
        ALICE,
        mv_face(side, Zone::Sideboard, None, Some(1)),
    );
    assert_eq!(state.cards[&side].face_index, 0);

    // Face down with a `face`: the face is ignored, and nobody is told what it was.
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        mv_face(side, Zone::Battlefield, Some(true), Some(1)),
    );
    let side = landed(&changes, side);
    assert_eq!(last_log(&state), "Alice moved a card to the battlefield");
    let card = &state.cards[&side];
    assert!(card.face_down && card.face_index == 0);
    let changes = step(&mut state, &mut rng, ALICE, mv(side, Zone::Sideboard));
    let side = landed(&changes, side);

    // Turned over in hand, then sideboarded: it doesn't wait stuck on its back (nothing can
    // turn it over in there), and the hand → sideboard trip is still "a card".
    step(&mut state, &mut rng, ALICE, mv(side, Zone::Hand));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: side },
    );
    assert_eq!(state.cards[&side].face_index, 1);
    step(&mut state, &mut rng, ALICE, mv(side, Zone::Sideboard));
    assert_eq!(last_log(&state), "Alice moved a card to the sideboard");
    assert_eq!(state.cards[&side].face_index, 0);
}

#[test]
fn nobody_sees_or_copies_a_sideboard_card_but_its_owner_sees_it() {
    let (mut state, mut rng) = started();
    let side = seat(&state, ALICE).sideboard[0];
    let card = state.cards[&side].clone();
    // The one visibility predicate: the owner alone, never another seat or a spectator.
    let shown = view::shown_library_cards(&state);
    assert!(view::sees_def(&card, Some(ALICE), &shown));
    assert!(!view::sees_def(&card, Some(BOB), &shown));
    assert!(!view::sees_def(&card, None, &shown));
    // Seeing it is not copying it: the owner's copy is `wrong_zone`, Bob's is a made-up id.
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::CloneCard { card: side }
        ),
        ActionError::WrongZone
    );
    assert_eq!(
        refused(&mut state, &mut rng, BOB, Action::CloneCard { card: side }),
        refused(
            &mut state,
            &mut rng,
            BOB,
            Action::CloneCard { card: MADE_UP }
        ),
    );
}

#[test]
fn nothing_the_token_dialog_or_a_copy_makes_goes_into_a_sideboard() {
    let (mut state, mut rng) = started();
    let token = |name: &str, card_id: Option<&str>, type_line: &str| Action::CreateToken {
        name: name.into(),
        card_id: card_id.map(str::to_string),
        type_line: Some(type_line.into()),
        power_toughness: None,
        colors: Vec::new(),
        x: None,
        y: None,
        count: 1,
    };
    // An emblem, a dungeon, a helper card, a token copy of "any card" from the catalog…
    for action in [
        token("Emblem — Ajani", Some("emblem-ajani"), "Emblem — Ajani"),
        token("Tomb of Annihilation", Some("dungeon-tomb"), "Dungeon"),
        token("The Monarch", Some("helper-monarch"), "Card"),
        token("Lightning Bolt", Some("ext-bolt"), "Instant"),
    ] {
        step(&mut state, &mut rng, ALICE, action);
        let made = *seat(&state, ALICE).battlefield.last().unwrap();
        let err = refused(&mut state, &mut rng, ALICE, mv(made, Zone::Sideboard));
        assert_eq!(
            err.code(),
            "not_sideboardable",
            "{}",
            state.cards[&made].def.name
        );
    }
    // …and a `clone_card` copy, of her own permanent and of a card in Bob's graveyard.
    let mine = seat(&state, ALICE).hand[0];
    step(&mut state, &mut rng, ALICE, mv(mine, Zone::Battlefield));
    let bobs = seat(&state, BOB).hand[0];
    step(&mut state, &mut rng, BOB, mv(bobs, Zone::Graveyard));
    for source in [mine, bobs] {
        step(
            &mut state,
            &mut rng,
            ALICE,
            Action::CloneCard { card: source },
        );
        let copy = *seat(&state, ALICE).battlefield.last().unwrap();
        assert!(state.cards[&copy].def.is_token);
        let err = refused(&mut state, &mut rng, ALICE, mv(copy, Zone::Sideboard));
        assert_eq!(err.code(), "not_sideboardable");
    }
}

#[test]
fn a_permanent_given_away_goes_into_nobodys_sideboard_until_it_comes_home() {
    let (mut state, mut rng) = started();
    let mine = seat(&state, ALICE).hand[0];
    step(&mut state, &mut rng, ALICE, mv(mine, Zone::Battlefield));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::GiveControl {
            card: mine,
            to: BOB,
        },
    );
    // Bob controls it but doesn't own it: never his sideboard (nor Alice's, by him).
    let err = refused(&mut state, &mut rng, BOB, mv(mine, Zone::Sideboard));
    assert_eq!(err.code(), "not_sideboardable");
    // Alice owns it but doesn't control it: she can't move it at all while it's lent.
    let err = refused(&mut state, &mut rng, ALICE, mv(mine, Zone::Sideboard));
    assert_eq!(err, ActionError::NotYourCard);
    // Once it is home — Bob puts it in a graveyard, which is Alice's — she may sideboard it.
    step(&mut state, &mut rng, BOB, mv(mine, Zone::Graveyard));
    assert_eq!(state.cards[&mine].owner, ALICE);
    step(&mut state, &mut rng, ALICE, mv(mine, Zone::Sideboard));
    let name = state.cards[&mine].def.name.clone();
    assert_eq!(
        last_log(&state),
        format!("Alice moved {name} to the sideboard")
    );
}
