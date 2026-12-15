//! Unit tests for the pure play engine: the reducer's ownership and bounds rules, the
//! log's phrasing (which must never name a card nobody was shown), and the per-viewer
//! views. Everything runs on a `RoomState` literal with a seeded [`PlayRng`] — no DB, no
//! socket, no clock.

use chrono::{DateTime, Utc};

use super::engine::{self, ActionError};
use super::rng::PlayRng;
use super::types::{
    Action, CardDef, CardFace, CardId, CardInstance, LogKind, MAX_CHAT, MAX_LOG, PeekKind, Phase,
    Placement, RoomState, RoomStatus, SeatId, SeatState, Zone,
};
use super::view;

mod face_down_exile;
mod refusal_oracle;

pub(super) const ALICE: SeatId = 10;
pub(super) const BOB: SeatId = 11;
pub(super) const CARA: SeatId = 12;
const NAMES: [&str; 6] = ["Alice", "Bob", "Cara", "Dan", "Eve", "Finn"];

pub(super) fn now() -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(1_700_000_000, 0).expect("a valid timestamp")
}

fn face(name: &str) -> CardFace {
    CardFace {
        name: name.to_string(),
        mana_cost: Some("{1}".to_string()),
        type_line: Some("Artifact".to_string()),
        oracle_text: None,
        power: None,
        toughness: None,
        loyalty: None,
    }
}

pub(super) fn card_def(name: &str) -> CardDef {
    CardDef {
        card_id: Some(format!("ext-{name}")),
        game: "mtg".to_string(),
        name: name.to_string(),
        faces: vec![face(name)],
        back_image: false,
        has_image: true,
        colors: vec!["W".to_string()],
        cmc: Some(1.0),
        is_commander: false,
        is_token: false,
        is_companion: false,
        is_sideboard: false,
    }
}

fn double_faced(name: &str) -> CardDef {
    let mut def = card_def(name);
    def.faces.push(face(&format!("{name} // back")));
    def.back_image = true;
    def
}

fn deck_for(index: usize) -> Vec<CardDef> {
    let mut deck = Vec::new();
    let mut general = card_def(&format!("General {index}"));
    general.is_commander = true;
    deck.push(general);
    for n in 0..20 {
        deck.push(card_def(&format!("Card {index}-{n}")));
    }
    deck
}

fn seats(count: usize) -> Vec<SeatState> {
    (0..count)
        .map(|i| {
            engine::new_seat_state(
                10 + i as SeatId,
                i as i32,
                NAMES[i].to_string(),
                i == 0,
                deck_for(i),
                Some(format!("Deck {i}")),
                40,
            )
        })
        .collect()
}

pub(super) fn lobby(count: usize) -> RoomState {
    engine::new_room_state("commander", 40, seats(count))
}

/// A started game with a deterministic RNG and a deterministic active seat (Alice).
pub(super) fn started(count: usize) -> (RoomState, PlayRng) {
    let mut state = lobby(count);
    let mut rng = PlayRng::seeded(7);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    state.turn.active_seat = Some(ALICE);
    (state, rng)
}

pub(super) fn seat_of(state: &RoomState, id: SeatId) -> &SeatState {
    state.seats.iter().find(|s| s.id == id).expect("seat")
}

pub(super) fn card_of(state: &RoomState, id: CardId) -> &CardInstance {
    state.cards.get(&id).expect("card")
}

/// A card's name — the identity that survives a randomisation, which re-mints ids
/// (`engine::library::remint`). Every test deck's names are unique.
pub(super) fn name_of(state: &RoomState, id: CardId) -> String {
    card_of(state, id).def.name.clone()
}

/// The names of `ids`, sorted — a multiset to compare across a re-mint.
fn names_of(state: &RoomState, ids: &[CardId]) -> Vec<String> {
    let mut names: Vec<String> = ids.iter().map(|id| name_of(state, *id)).collect();
    names.sort_unstable();
    names
}

pub(super) fn commander_of(state: &RoomState, seat: SeatId) -> CardId {
    state
        .cards
        .values()
        .find(|c| c.owner == seat && c.def.is_commander)
        .expect("a commander")
        .id
}

pub(super) fn mv(card: CardId, zone: Zone) -> Action {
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

pub(super) fn act(
    state: &mut RoomState,
    rng: &mut PlayRng,
    actor: SeatId,
    action: Action,
) -> engine::Outcome {
    engine::apply(state, actor, action, rng, now()).expect("action accepted")
}

pub(super) fn fails(
    state: &mut RoomState,
    rng: &mut PlayRng,
    actor: SeatId,
    action: Action,
) -> ActionError {
    engine::apply(state, actor, action, rng, now()).expect_err("action refused")
}

/// The id a moved card ended under: a card re-minted by the move (face down out of a hand
/// or a library, or face down back into a hand or library) is recorded in
/// `Changes::reminted`; anything else keeps its id.
pub(super) fn landed(out: &engine::Outcome, old: CardId) -> CardId {
    out.changes
        .reminted
        .iter()
        .find(|r| r.old == old)
        .map_or(old, |r| r.new)
}

pub(super) fn last_log(state: &RoomState) -> String {
    state.log.last().expect("a log entry").text.clone()
}

/// Put a card from Alice's hand onto her battlefield and answer its id.
pub(super) fn play_from_hand(
    state: &mut RoomState,
    rng: &mut PlayRng,
    seat: SeatId,
    at: usize,
) -> CardId {
    let id = seat_of(state, seat).hand[at];
    act(state, rng, seat, mv(id, Zone::Battlefield));
    id
}

// ---------- Construction ----------

#[test]
fn new_room_state_is_an_empty_lobby() {
    let state = lobby(2);
    assert_eq!(state.version, 0);
    assert_eq!(state.status, RoomStatus::Lobby);
    assert_eq!(state.turn.number, 0);
    assert_eq!(state.turn.active_seat, None);
    assert_eq!(state.turn.phase, Phase::Untap);
    assert!(state.log.is_empty());
    assert_eq!(state.next_log_id, 1);
    assert_eq!(state.winner, None);
    assert!(state.cards.is_empty());
}

#[test]
fn new_seat_state_starts_empty_at_the_starting_life() {
    let seat = engine::new_seat_state(
        4,
        1,
        "Bob".to_string(),
        false,
        deck_for(1),
        Some("Deck".to_string()),
        20,
    );
    assert_eq!(seat.life, 20);
    assert!(!seat.out);
    assert_eq!(seat.connections, 0);
    assert_eq!(seat.deck.len(), 21);
    for zone in [
        &seat.library,
        &seat.hand,
        &seat.battlefield,
        &seat.graveyard,
        &seat.exile,
        &seat.command,
    ] {
        assert!(zone.is_empty());
    }
}

// ---------- start_game ----------

#[test]
fn start_game_deals_seven_and_fills_the_library() {
    let (state, _) = started(2);
    assert_eq!(state.status, RoomStatus::Playing);
    assert_eq!(state.version, 1);
    assert_eq!(state.turn.number, 1);
    assert_eq!(state.turn.phase, Phase::Untap);
    for seat in &state.seats {
        assert_eq!(seat.hand.len(), 7, "{} hand", seat.name);
        assert_eq!(seat.library.len(), 13, "{} library", seat.name);
        assert_eq!(seat.command.len(), 1, "{} command zone", seat.name);
        for id in &seat.hand {
            assert_eq!(card_of(&state, *id).zone, Zone::Hand);
        }
        for id in &seat.library {
            assert_eq!(card_of(&state, *id).zone, Zone::Library);
        }
    }
    assert_eq!(state.cards.len(), 42);
}

#[test]
fn start_game_puts_commanders_in_the_command_zone() {
    let mut state = lobby(2);
    let mut rng = PlayRng::seeded(3);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    for seat in &state.seats {
        let id = seat.command[0];
        let card = card_of(&state, id);
        assert!(card.def.is_commander);
        assert_eq!(card.zone, Zone::Command);
        assert_eq!(card.owner, seat.id);
        assert_eq!(card.controller, seat.id);
        assert!((card.x - 0.5).abs() < f32::EPSILON);
        assert!((card.y - 0.5).abs() < f32::EPSILON);
        assert!(!card.tapped);
        assert_eq!(card.face_index, 0);
    }
}

#[test]
fn start_game_picks_a_starting_seat_among_the_seats() {
    let mut picks = std::collections::BTreeSet::new();
    for seed in 0..40u64 {
        let mut state = lobby(3);
        let mut rng = PlayRng::seeded(seed);
        let changes = engine::start_game(&mut state, &mut rng, now()).expect("start");
        let active = state.turn.active_seat.expect("an active seat");
        assert!(state.seats.iter().any(|s| s.id == active));
        assert_eq!(changes.cards.len(), state.cards.len());
        assert_eq!(changes.seats.len(), 3);
        picks.insert(active);
    }
    assert!(picks.len() > 1, "the starting seat should not be fixed");
}

#[test]
fn start_game_logs_who_goes_first_and_reports_the_new_entry() {
    let mut state = lobby(2);
    let mut rng = PlayRng::seeded(11);
    let changes = engine::start_game(&mut state, &mut rng, now()).expect("start");
    assert_eq!(changes.log_from, 0);
    assert_eq!(state.log.len(), 1);
    assert_eq!(state.log[0].kind, LogKind::System);
    assert!(state.log[0].text.starts_with("Game started — "));
}

#[test]
fn start_game_refuses_a_second_start() {
    let (mut state, mut rng) = started(2);
    let err = engine::start_game(&mut state, &mut rng, now()).expect_err("refused");
    assert_eq!(err, ActionError::NotLobby);
}

#[test]
fn start_game_refuses_too_few_seats_and_a_missing_deck() {
    let mut rng = PlayRng::seeded(1);
    let mut one = lobby(1);
    assert_eq!(
        engine::start_game(&mut one, &mut rng, now()).expect_err("refused"),
        ActionError::TooFewSeats
    );

    let mut two = lobby(2);
    two.seats[1].deck.clear();
    assert_eq!(
        engine::start_game(&mut two, &mut rng, now()).expect_err("refused"),
        ActionError::NoDeck("Bob".to_string())
    );
    assert_eq!(two.status, RoomStatus::Lobby);
    assert_eq!(two.version, 0);
}

// ---------- Library actions ----------

#[test]
fn draw_moves_the_top_card_into_the_hand() {
    let (mut state, mut rng) = started(2);
    let top = seat_of(&state, ALICE).library[0];
    let out = act(&mut state, &mut rng, ALICE, Action::Draw { n: 2 });
    let alice = seat_of(&state, ALICE);
    assert_eq!(alice.hand.len(), 9);
    assert_eq!(alice.library.len(), 11);
    assert_eq!(alice.hand[7], top);
    assert_eq!(card_of(&state, top).zone, Zone::Hand);
    assert_eq!(out.changes.cards.len(), 2);
    assert!(out.changes.seats.contains(&ALICE));
    assert_eq!(last_log(&state), "Alice drew 2 cards");
}

#[test]
fn draw_is_clamped_to_the_library_and_bounded() {
    let (mut state, mut rng) = started(2);
    let pos = state.seats.iter().position(|s| s.id == ALICE).unwrap();
    state.seats[pos].library.truncate(1);
    act(&mut state, &mut rng, ALICE, Action::Draw { n: 5 });
    assert_eq!(seat_of(&state, ALICE).library.len(), 0);
    assert_eq!(last_log(&state), "Alice drew 1 card");

    assert!(matches!(
        fails(&mut state, &mut rng, ALICE, Action::Draw { n: 0 }),
        ActionError::Invalid(_)
    ));
    assert!(matches!(
        fails(&mut state, &mut rng, ALICE, Action::Draw { n: 999 }),
        ActionError::Invalid(_)
    ));
}

#[test]
fn shuffle_keeps_the_same_cards_and_logs() {
    let (mut state, mut rng) = started(2);
    let ids = seat_of(&state, ALICE).library.clone();
    let before = names_of(&state, &ids);
    act(&mut state, &mut rng, ALICE, Action::Shuffle);
    let after_ids = seat_of(&state, ALICE).library.clone();
    // The same cards — under fresh ids (a shuffle re-mints them).
    assert_eq!(names_of(&state, &after_ids), before);
    assert!(ids.iter().all(|id| !state.cards.contains_key(id)));
    assert!(
        after_ids
            .iter()
            .all(|id| card_of(&state, *id).zone == Zone::Library)
    );
    assert_eq!(last_log(&state), "Alice shuffled their library");
}

#[test]
fn mulligan_returns_the_hand_and_redraws() {
    let (mut state, mut rng) = started(2);
    let old: Vec<CardId> = seat_of(&state, ALICE).hand.clone();
    let old_names = names_of(&state, &old);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 6 },
    );
    let alice = seat_of(&state, ALICE);
    assert_eq!(alice.hand.len(), 6);
    assert_eq!(alice.library.len(), 14);
    // The old hand is back among the hand and library, under fresh ids.
    let mut now_held: Vec<CardId> = alice.hand.clone();
    now_held.extend_from_slice(&alice.library);
    let now_names = names_of(&state, &now_held);
    for name in &old_names {
        assert!(now_names.contains(name), "{name} went missing");
    }
    for id in &old {
        assert!(!state.cards.contains_key(id), "an old hand id survived");
    }
    for id in &alice.hand {
        assert_eq!(card_of(&state, *id).zone, Zone::Hand);
    }
    assert_eq!(last_log(&state), "Alice mulliganed to 6 cards");
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::Mulligan { hand_size: 500 }
        ),
        ActionError::Invalid(_)
    ));
}

#[test]
fn reorder_top_rewrites_the_prefix() {
    let (mut state, mut rng) = started(2);
    let top: Vec<CardId> = seat_of(&state, ALICE).library[0..3].to_vec();
    // Only cards a peek showed may be rearranged.
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    let flipped = vec![top[2], top[0], top[1]];
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ReorderTop {
            cards: flipped.clone(),
        },
    );
    assert_eq!(seat_of(&state, ALICE).library[0..3], flipped[..]);
    assert_eq!(
        last_log(&state),
        "Alice rearranged the top 3 cards of their library"
    );
}

#[test]
fn reorder_top_refuses_anything_but_the_exact_top() {
    let (mut state, mut rng) = started(2);
    let library = seat_of(&state, ALICE).library.clone();
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 6 });
    let deeper = vec![library[0], library[5]];
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::ReorderTop { cards: deeper }
        ),
        ActionError::Invalid(_)
    ));
    let repeated = vec![library[0], library[0]];
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::ReorderTop { cards: repeated }
        ),
        ActionError::Invalid(_)
    ));
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::ReorderTop { cards: vec![] }
        ),
        ActionError::Invalid(_)
    ));
    assert_eq!(seat_of(&state, ALICE).library, library);
}

#[test]
fn reorder_top_refuses_cards_the_seat_was_never_shown() {
    let (mut state, mut rng) = started(2);
    let top: Vec<CardId> = seat_of(&state, ALICE).library[0..2].to_vec();
    let swap = |cards: &[CardId]| Action::ReorderTop {
        cards: cards.to_vec(),
    };
    // Guessing the ids is not the same as having looked: it reads as a bad id.
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, swap(&[top[1], top[0]])),
        ActionError::NoSuchCard
    );
    assert_eq!(seat_of(&state, ALICE).library[0..2], top[..]);

    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 2 });
    act(&mut state, &mut rng, ALICE, swap(&[top[1], top[0]]));
    assert_eq!(seat_of(&state, ALICE).library[0..2], [top[1], top[0]][..]);

    // A shuffle takes the permission away again.
    act(&mut state, &mut rng, ALICE, Action::Shuffle);
    let fresh: Vec<CardId> = seat_of(&state, ALICE).library[0..2].to_vec();
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, swap(&[fresh[1], fresh[0]])),
        ActionError::NoSuchCard
    );
}

// ---------- Moving ----------

#[test]
fn move_hand_to_battlefield_places_and_untaps() {
    let (mut state, mut rng) = started(2);
    let id = seat_of(&state, ALICE).hand[0];
    let name = card_of(&state, id).def.name.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(2.5),
            y: Some(-1.0),
            face_down: None,
            face: None,
        },
    );
    let card = card_of(&state, id);
    assert_eq!(card.zone, Zone::Battlefield);
    assert!(!card.tapped);
    assert!(!card.face_down);
    assert_eq!(card.x, 1.0, "x is clamped into the battlefield");
    assert_eq!(card.y, 0.0, "y is clamped into the battlefield");
    assert_eq!(seat_of(&state, ALICE).hand.len(), 6);
    assert_eq!(seat_of(&state, ALICE).battlefield, vec![id]);
    assert_eq!(
        last_log(&state),
        format!("Alice moved {name} to the battlefield")
    );
}

#[test]
fn move_battlefield_to_graveyard_resets_the_card_and_goes_on_top() {
    let (mut state, mut rng) = started(2);
    let first = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let second = play_from_hand(&mut state, &mut rng, ALICE, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Tap {
            card: first,
            tapped: true,
        },
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Counter {
            card: first,
            name: "+1/+1".to_string(),
            delta: 2,
        },
    );
    act(&mut state, &mut rng, ALICE, mv(first, Zone::Graveyard));
    act(&mut state, &mut rng, ALICE, mv(second, Zone::Graveyard));

    let card = card_of(&state, first);
    assert_eq!(card.zone, Zone::Graveyard);
    assert!(!card.tapped);
    assert!(card.counters.is_empty());
    assert_eq!(card.face_index, 0);
    // graveyard[0] is the top — the most recently put card.
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![second, first]);
    assert!(seat_of(&state, ALICE).battlefield.is_empty());
}

#[test]
fn move_to_the_library_honours_placement() {
    let (mut state, mut rng) = started(2);
    let id = seat_of(&state, ALICE).hand[0];
    let bottom_target = *seat_of(&state, ALICE).library.last().unwrap();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Library,
            placement: Some(Placement::Bottom),
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    let library = &seat_of(&state, ALICE).library;
    assert_eq!(*library.last().unwrap(), id);
    assert_eq!(library[library.len() - 2], bottom_target);

    let other = seat_of(&state, ALICE).hand[0];
    act(&mut state, &mut rng, ALICE, mv(other, Zone::Library));
    assert_eq!(seat_of(&state, ALICE).library[0], other, "top by default");
}

#[test]
fn a_card_reaches_every_zone_from_the_hand() {
    for zone in [
        Zone::Battlefield,
        Zone::Graveyard,
        Zone::Exile,
        Zone::Command,
    ] {
        let (mut state, mut rng) = started(2);
        let id = seat_of(&state, ALICE).hand[0];
        act(&mut state, &mut rng, ALICE, mv(id, zone));
        assert_eq!(card_of(&state, id).zone, zone);
        let alice = seat_of(&state, ALICE);
        let (list, expected) = match zone {
            Zone::Battlefield => (&alice.battlefield, vec![id]),
            Zone::Graveyard => (&alice.graveyard, vec![id]),
            Zone::Exile => (&alice.exile, vec![id]),
            // The commander is already sitting in the command zone; `top` puts this one
            // in front of it.
            _ => (&alice.command, vec![id, commander_of(&state, ALICE)]),
        };
        assert_eq!(list, &expected, "{zone:?}");
        assert_eq!(alice.hand.len(), 6);
    }
}

#[test]
fn a_token_leaving_the_battlefield_is_deleted() {
    let (mut state, mut rng) = started(2);
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::CreateToken {
            name: "Treasure".to_string(),
            card_id: None,
            type_line: Some("Token Artifact — Treasure".to_string()),
            power_toughness: None,
            colors: vec![],
            x: Some(0.4),
            y: Some(0.4),
            count: 1,
        },
    );
    let id = *out.changes.cards.iter().next().expect("a token");
    let out = act(&mut state, &mut rng, ALICE, mv(id, Zone::Graveyard));
    assert!(!state.cards.contains_key(&id));
    assert!(out.changes.removed.contains(&id));
    assert!(seat_of(&state, ALICE).graveyard.is_empty());
    assert!(seat_of(&state, ALICE).battlefield.is_empty());
}

#[test]
fn a_card_leaving_the_battlefield_detaches_what_was_on_it() {
    let (mut state, mut rng) = started(2);
    let creature = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let aura = play_from_hand(&mut state, &mut rng, ALICE, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Attach {
            card: aura,
            to: Some(creature),
        },
    );
    assert_eq!(card_of(&state, aura).attached_to, Some(creature));

    let out = act(&mut state, &mut rng, ALICE, mv(creature, Zone::Graveyard));
    assert_eq!(card_of(&state, aura).attached_to, None);
    assert_eq!(card_of(&state, aura).zone, Zone::Battlefield);
    assert!(out.changes.cards.contains(&aura));
}

#[test]
fn move_card_refuses_a_card_another_seat_controls() {
    let (mut state, mut rng) = started(2);
    let bobs = play_from_hand(&mut state, &mut rng, BOB, 0);
    let version = state.version;
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, mv(bobs, Zone::Graveyard)),
        ActionError::NotYourCard
    );
    assert_eq!(card_of(&state, bobs).zone, Zone::Battlefield);
    // A card in Bob's hand is not even in Alice's view: no such card, like a made-up id.
    let in_hand = seat_of(&state, BOB).hand[0];
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, mv(in_hand, Zone::Graveyard)),
        ActionError::NoSuchCard
    );
    assert_eq!(card_of(&state, in_hand).zone, Zone::Hand);
    assert_eq!(state.version, version, "a refusal leaves the version alone");
}

#[test]
fn move_card_treats_a_library_card_as_unknown() {
    let (mut state, mut rng) = started(2);
    let own = seat_of(&state, ALICE).library[0];
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, mv(own, Zone::Hand)),
        ActionError::NoSuchCard
    );
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, mv(4_000_000_001, Zone::Hand)),
        ActionError::NoSuchCard
    );
}

#[test]
fn move_library_card_lifts_a_card_out_of_the_middle() {
    let (mut state, mut rng) = started(2);
    let deep = seat_of(&state, ALICE).library[5];
    // A tutor is a search first: only what a peek showed is addressable.
    act(&mut state, &mut rng, ALICE, Action::SearchLibrary);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveLibraryCard {
            card: deep,
            zone: Zone::Hand,
            placement: None,
            x: None,
            y: None,
            face_down: None,
        },
    );
    let alice = seat_of(&state, ALICE);
    assert_eq!(alice.library.len(), 12);
    assert!(!alice.library.contains(&deep));
    assert_eq!(*alice.hand.last().unwrap(), deep);
    assert!(!alice.peeked.contains(&deep), "it left the library");
    assert_eq!(last_log(&state), "Alice moved a card to the hand");
}

#[test]
fn move_library_card_refuses_cards_outside_the_actors_library() {
    let (mut state, mut rng) = started(2);
    act(&mut state, &mut rng, ALICE, Action::SearchLibrary);
    let in_hand = seat_of(&state, ALICE).hand[0];
    let bobs = seat_of(&state, BOB).library[0];
    let call = |card| Action::MoveLibraryCard {
        card,
        zone: Zone::Hand,
        placement: None,
        x: None,
        y: None,
        face_down: None,
    };
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, call(in_hand)),
        ActionError::WrongZone
    );
    // Another seat's library is as unknown as an id that was never minted: answering
    // `NotYourCard` would confirm the id exists.
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, call(bobs)),
        ActionError::NoSuchCard
    );
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, call(4_000_000_002)),
        ActionError::NoSuchCard
    );
    let bobs_top = seat_of(&state, BOB).library[0];
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::ReorderTop {
                cards: vec![bobs_top]
            }
        ),
        ActionError::NoSuchCard
    );
    // A card the actor does not own reads as unknown in every zone — the answer never
    // depends on where another seat's card is (no `WrongZone` probe): Bob's hand, his
    // battlefield, his command zone and his library all answer the same.
    let bobs_hand = seat_of(&state, BOB).hand[0];
    let bobs_permanent = play_from_hand(&mut state, &mut rng, BOB, 0);
    let bobs_general = commander_of(&state, BOB);
    for card in [bobs_hand, bobs_permanent, bobs_general, bobs] {
        assert_eq!(
            fails(&mut state, &mut rng, ALICE, call(card)),
            ActionError::NoSuchCard,
            "{:?}",
            card_of(&state, card).zone
        );
    }
    // The actor's own card outside the library still says so.
    let alices_general = commander_of(&state, ALICE);
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, call(alices_general)),
        ActionError::WrongZone
    );
}

#[test]
fn move_library_card_refuses_a_card_no_peek_showed() {
    let (mut state, mut rng) = started(2);
    let deep = seat_of(&state, ALICE).library[5];
    let call = |card: CardId| Action::MoveLibraryCard {
        card,
        zone: Zone::Hand,
        placement: None,
        x: None,
        y: None,
        face_down: None,
    };
    // A remembered or guessed id answers exactly as a made-up one does.
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, call(deep)),
        ActionError::NoSuchCard
    );
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, call(4_000_000_001)),
        ActionError::NoSuchCard
    );
    assert_eq!(seat_of(&state, ALICE).library.len(), 13);

    // Looking at the top three does not make the sixth card addressable.
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, call(deep)),
        ActionError::NoSuchCard
    );
    let shown = seat_of(&state, ALICE).library[0];
    act(&mut state, &mut rng, ALICE, call(shown));
    assert_eq!(card_of(&state, shown).zone, Zone::Hand);
    assert!(!seat_of(&state, ALICE).peeked.contains(&shown));
}

#[test]
fn a_peek_is_forgotten_once_the_library_moves_on() {
    let call = |card: CardId| Action::MoveLibraryCard {
        card,
        zone: Zone::Hand,
        placement: None,
        x: None,
        y: None,
        face_down: None,
    };
    // Everything that makes the order a search showed stop holding.
    type Disturbance = (&'static str, fn(&RoomState) -> Action);
    let disturbances: [Disturbance; 4] = [
        ("a shuffle", |_| Action::Shuffle),
        ("a draw", |_| Action::Draw { n: 1 }),
        ("a mulligan", |_| Action::Mulligan { hand_size: 7 }),
        ("a card put back", |state| {
            mv(seat_of(state, ALICE).hand[0], Zone::Library)
        }),
    ];
    for (what, disturb) in disturbances {
        let (mut state, mut rng) = started(2);
        act(&mut state, &mut rng, ALICE, Action::SearchLibrary);
        assert_eq!(seat_of(&state, ALICE).peeked.len(), 13);
        let action = disturb(&state);
        act(&mut state, &mut rng, ALICE, action);
        assert!(
            seat_of(&state, ALICE).peeked.is_empty(),
            "{what} left a stale peek"
        );
        let deep = seat_of(&state, ALICE).library[3];
        assert_eq!(
            fails(&mut state, &mut rng, ALICE, call(deep)),
            ActionError::NoSuchCard
        );
    }
}

fn lib_move(card: CardId, zone: Zone, placement: Option<Placement>) -> Action {
    Action::MoveLibraryCard {
        card,
        zone,
        placement,
        x: None,
        y: None,
        face_down: None,
    }
}

#[test]
fn bottoming_a_peeked_card_keeps_the_rest_of_the_peek() {
    let (mut state, mut rng) = started(2);
    let top: Vec<CardId> = seat_of(&state, ALICE).library[0..3].to_vec();
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });

    // The dialog's per-card "Bottom": a library → library move of a card the seat was shown.
    act(
        &mut state,
        &mut rng,
        ALICE,
        lib_move(top[0], Zone::Library, Some(Placement::Bottom)),
    );
    let alice = seat_of(&state, ALICE);
    assert_eq!(alice.library.last(), Some(&top[0]));
    assert_eq!(alice.peeked, vec![top[1], top[2]]);

    // A second card bottoms too — the first one did not wipe what the seat was shown.
    act(
        &mut state,
        &mut rng,
        ALICE,
        lib_move(top[1], Zone::Library, Some(Placement::Bottom)),
    );
    let alice = seat_of(&state, ALICE);
    assert_eq!(
        alice.library[alice.library.len() - 2..],
        [top[0], top[1]][..]
    );
    assert_eq!(alice.library[0], top[2]);
    assert_eq!(alice.peeked, vec![top[2]]);

    // And "put back in this order" for what is left on top still lands.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ReorderTop {
            cards: vec![top[2]],
        },
    );
    assert_eq!(seat_of(&state, ALICE).library[0], top[2]);
}

#[test]
fn a_peeked_card_still_reaches_the_hand_after_another_was_bottomed() {
    let (mut state, mut rng) = started(2);
    let top: Vec<CardId> = seat_of(&state, ALICE).library[0..3].to_vec();
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    act(
        &mut state,
        &mut rng,
        ALICE,
        lib_move(top[2], Zone::Library, Some(Placement::Bottom)),
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        lib_move(top[1], Zone::Hand, None),
    );
    assert_eq!(card_of(&state, top[1]).zone, Zone::Hand);
    assert_eq!(seat_of(&state, ALICE).peeked, vec![top[0]]);
    // The moved-within card is no longer addressable: its new place is not what was shown.
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            lib_move(top[2], Zone::Hand, None)
        ),
        ActionError::NoSuchCard
    );
}

#[test]
fn a_peeked_card_moved_to_the_top_keeps_the_rest_addressable_but_not_on_top() {
    for placement in [None, Some(Placement::Top)] {
        let (mut state, mut rng) = started(2);
        let before = seat_of(&state, ALICE).library.clone();
        let top: Vec<CardId> = before[0..3].to_vec();
        let second = name_of(&state, top[1]);
        act(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });

        // The third card goes over the other two: they shift down a place each, but keep the
        // relative order they were shown in.
        act(
            &mut state,
            &mut rng,
            ALICE,
            lib_move(top[2], Zone::Library, placement),
        );
        let alice = seat_of(&state, ALICE);
        assert_eq!(
            alice.library[0..3],
            [top[2], top[0], top[1]][..],
            "{placement:?}"
        );
        assert_eq!(alice.library[3..], before[3..], "{placement:?}");
        assert_eq!(alice.peeked, vec![top[0], top[1]], "{placement:?}");

        // They are no longer the top two, so "put back in this order" for them is refused —
        // and refusing changes nothing.
        let snapshot = state.clone();
        assert_eq!(
            fails(
                &mut state,
                &mut rng,
                ALICE,
                Action::ReorderTop {
                    cards: vec![top[0], top[1]],
                },
            ),
            ActionError::Invalid("those aren't the cards on top of the library"),
            "{placement:?}"
        );
        assert_eq!(state, snapshot, "{placement:?}");

        // Each is still addressable on its own.
        act(
            &mut state,
            &mut rng,
            ALICE,
            lib_move(top[0], Zone::Hand, None),
        );
        assert_eq!(card_of(&state, top[0]).zone, Zone::Hand, "{placement:?}");
        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::BottomRandom {
                cards: vec![top[1]],
            },
        );
        let alice = seat_of(&state, ALICE);
        // Bottomed at random under a fresh id (`library::remint`).
        let last = *alice.library.last().expect("a library");
        assert_ne!(last, top[1], "{placement:?}");
        assert_eq!(name_of(&state, last), second, "{placement:?}");
        assert_eq!(alice.library[0], top[2], "{placement:?}");
        assert!(alice.peeked.is_empty(), "{placement:?}");
    }
}

#[test]
fn bottom_random_puts_the_cards_under_the_rest_and_keeps_the_peek() {
    let (mut state, mut rng) = started(2);
    let before = seat_of(&state, ALICE).library.clone();
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 5 });
    let moved = vec![before[1], before[3], before[4]];
    let moved_names = names_of(&state, &moved);
    let version = state.version;
    let log_len = state.log.len();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::BottomRandom {
            cards: moved.clone(),
        },
    );
    let alice = seat_of(&state, ALICE);
    assert_eq!(alice.library.len(), before.len());
    let n = alice.library.len();
    let bottom = alice.library[n - 3..].to_vec();
    // The same cards, under fresh ids (`library::remint`).
    assert_eq!(names_of(&state, &bottom), moved_names);
    assert!(bottom.iter().all(|id| !moved.contains(id)));
    // Everything else keeps its relative order — and its id.
    let rest: Vec<CardId> = before
        .iter()
        .copied()
        .filter(|id| !moved.contains(id))
        .collect();
    assert_eq!(alice.library[..n - 3], rest[..]);
    // The bottomed cards drop out of the peek; the two left on top are still addressable.
    assert_eq!(alice.peeked, vec![before[0], before[2]]);
    for id in &moved {
        assert!(!state.cards.contains_key(id), "an old id survived");
    }
    for id in &bottom {
        assert_eq!(card_of(&state, *id).zone, Zone::Library);
    }

    assert_eq!(state.version, version + 1);
    assert_eq!(state.log.len(), log_len + 1);
    let line = last_log(&state);
    assert_eq!(
        line,
        "Alice put 3 cards on the bottom of their library in a random order"
    );
    for name in &moved_names {
        assert!(!line.contains(name.as_str()));
    }

    // What is left of the peek still works.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ReorderTop {
            cards: vec![before[2], before[0]],
        },
    );
    assert_eq!(
        seat_of(&state, ALICE).library[0..2],
        [before[2], before[0]][..]
    );
}

#[test]
fn bottom_random_of_one_card_says_so() {
    let (mut state, mut rng) = started(2);
    let top = seat_of(&state, ALICE).library[0];
    let name = name_of(&state, top);
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 1 });
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::BottomRandom { cards: vec![top] },
    );
    let last = *seat_of(&state, ALICE).library.last().expect("a library");
    assert_eq!(name_of(&state, last), name);
    assert!(!state.cards.contains_key(&top), "re-minted");
    assert!(seat_of(&state, ALICE).peeked.is_empty());
    assert_eq!(
        last_log(&state),
        "Alice put 1 card on the bottom of their library"
    );
}

#[test]
fn bottom_random_draws_the_order_on_the_server() {
    let mut orders = std::collections::BTreeSet::new();
    for seed in 0..16 {
        let (mut state, _) = started(2);
        let mut rng = PlayRng::seeded(seed);
        let top: Vec<CardId> = seat_of(&state, ALICE).library[0..4].to_vec();
        let top_names: Vec<String> = top.iter().map(|id| name_of(&state, *id)).collect();
        act(&mut state, &mut rng, ALICE, Action::LookTop { n: 4 });
        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::BottomRandom { cards: top.clone() },
        );
        let library = &seat_of(&state, ALICE).library;
        let bottom = library[library.len() - 4..].to_vec();
        // Positions within the given list (by name — the ids are re-minted), so orders
        // compare across seeds.
        let order: Vec<usize> = bottom
            .iter()
            .map(|id| {
                let name = name_of(&state, *id);
                top_names
                    .iter()
                    .position(|t| *t == name)
                    .expect("a bottomed card")
            })
            .collect();
        orders.insert(order);
    }
    assert!(
        orders.len() > 1,
        "sixteen seeds all gave one order: {orders:?}"
    );
}

#[test]
fn bottom_random_refuses_and_changes_nothing() {
    let (mut state, mut rng) = started(2);
    let library = seat_of(&state, ALICE).library.clone();
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    let bobs = seat_of(&state, BOB).library[0];
    let in_hand = seat_of(&state, ALICE).hand[0];
    let snapshot = state.clone();
    let bottom = |cards: Vec<CardId>| Action::BottomRandom { cards };
    let cases: [(&str, Action, ActionError); 6] = [
        (
            "empty",
            bottom(vec![]),
            ActionError::Invalid("no cards given"),
        ),
        (
            "repeated",
            bottom(vec![library[0], library[0]]),
            ActionError::Invalid("those cards repeat"),
        ),
        // Its own card, but no peek showed it: reads exactly as a made-up id.
        (
            "unshown",
            bottom(vec![library[0], library[6]]),
            ActionError::NoSuchCard,
        ),
        (
            "another seat's library",
            bottom(vec![bobs]),
            ActionError::NoSuchCard,
        ),
        (
            "made up",
            bottom(vec![4_000_000_003]),
            ActionError::NoSuchCard,
        ),
        ("in hand", bottom(vec![in_hand]), ActionError::NoSuchCard),
    ];
    for (what, action, expected) in cases {
        assert_eq!(
            fails(&mut state, &mut rng, ALICE, action),
            expected,
            "{what}"
        );
        assert_eq!(state, snapshot, "{what} changed the table");
    }
}

#[test]
fn bottom_random_takes_any_cards_a_search_showed() {
    let (mut state, mut rng) = started(2);
    let before = seat_of(&state, ALICE).library.clone();
    act(&mut state, &mut rng, ALICE, Action::SearchLibrary);
    let moved = vec![before[2], before[7], before[10]];
    let moved_names = names_of(&state, &moved);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::BottomRandom {
            cards: moved.clone(),
        },
    );
    let alice = seat_of(&state, ALICE);
    let n = alice.library.len();
    let bottom = alice.library[n - 3..].to_vec();
    assert_eq!(names_of(&state, &bottom), moved_names);
    assert_eq!(alice.peeked.len(), before.len() - 3);
    assert!(moved.iter().all(|id| !alice.peeked.contains(id)));
}

#[test]
fn the_log_never_names_a_card_that_stayed_hidden() {
    let (mut state, mut rng) = started(2);
    let id = seat_of(&state, ALICE).hand[0];
    let name = card_of(&state, id).def.name.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Library,
            placement: Some(Placement::Top),
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    assert_eq!(last_log(&state), "Alice put a card on top of their library");
    assert!(!last_log(&state).contains(&name));

    let hidden = seat_of(&state, ALICE).hand[0];
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: hidden,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(0.2),
            y: Some(0.2),
            face_down: Some(true),
            face: None,
        },
    );
    let hidden = landed(&out, hidden);
    assert_eq!(last_log(&state), "Alice moved a card to the battlefield");
    assert!(card_of(&state, hidden).face_down);
}

// ---------- Battlefield state ----------

#[test]
fn tap_needs_the_battlefield_and_logs_by_name() {
    let (mut state, mut rng) = started(2);
    let in_hand = seat_of(&state, ALICE).hand[0];
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::Tap {
                card: in_hand,
                tapped: true
            }
        ),
        ActionError::WrongZone
    );
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let name = card_of(&state, id).def.name.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Tap {
            card: id,
            tapped: true,
        },
    );
    assert!(card_of(&state, id).tapped);
    assert_eq!(last_log(&state), format!("Alice tapped {name}"));
}

#[test]
fn untap_all_only_touches_the_actors_own_cards() {
    let (mut state, mut rng) = started(2);
    let mine = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let theirs = play_from_hand(&mut state, &mut rng, BOB, 0);
    for (seat, card) in [(ALICE, mine), (BOB, theirs)] {
        act(
            &mut state,
            &mut rng,
            seat,
            Action::Tap { card, tapped: true },
        );
    }
    let out = act(&mut state, &mut rng, ALICE, Action::UntapAll);
    assert!(!card_of(&state, mine).tapped);
    assert!(card_of(&state, theirs).tapped);
    assert_eq!(out.changes.cards, [mine].into_iter().collect());
    assert_eq!(last_log(&state), "Alice untapped everything");
}

#[test]
fn set_position_clamps_and_does_not_log() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let before = state.log.len();
    let version = state.version;
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetPosition {
            card: id,
            x: 0.25,
            y: 9.0,
        },
    );
    assert_eq!(state.log.len(), before, "set_position is silent");
    assert_eq!(out.changes.log_from, state.log.len());
    assert_eq!(state.version, version + 1);
    assert_eq!(card_of(&state, id).x, 0.25);
    assert_eq!(card_of(&state, id).y, 1.0);
}

#[test]
fn toggle_face_only_flips_a_card_with_two_faces() {
    let (mut state, mut rng) = started(2);
    let single = play_from_hand(&mut state, &mut rng, ALICE, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: single },
    );
    assert_eq!(card_of(&state, single).face_index, 0);

    let dfc = seat_of(&state, ALICE).hand[0];
    state.cards.get_mut(&dfc).unwrap().def = double_faced("Delver");
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: dfc },
    );
    assert_eq!(card_of(&state, dfc).face_index, 1);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: dfc },
    );
    assert_eq!(card_of(&state, dfc).face_index, 0);
}

#[test]
fn toggle_face_never_names_a_card_the_view_hides() {
    let (mut state, mut rng) = started(2);
    // Reading the back of an MDFC in hand is allowed — naming it in the public log is not.
    // Nor saying anything at all: "transformed a card" would tell the table that hidden card
    // is double-faced, so a card the table can't read turns without a line — the version
    // moves, and only the viewers who may read it hear the id.
    let dfc = seat_of(&state, ALICE).hand[0];
    state.cards.get_mut(&dfc).unwrap().def = double_faced("Delver");
    let lines = state.log.len();
    let version = state.version;
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: dfc },
    );
    assert_eq!(card_of(&state, dfc).face_index, 1);
    assert_eq!(state.log.len(), lines, "no line for a private turn");
    assert_eq!(state.version, version + 1, "still one version");
    assert_eq!(out.changes.log_from, state.log.len());
    let mine = view::patch_for(&state, &out.changes, Some(ALICE));
    assert_eq!(mine.cards.len(), 1);
    assert_eq!(mine.cards[0].face_index, 1);
    for viewer in [Some(BOB), None] {
        let theirs = view::patch_for(&state, &out.changes, viewer);
        assert!(
            theirs.cards.is_empty() && theirs.removed.is_empty(),
            "{viewer:?}"
        );
        assert!(theirs.log.is_empty());
    }
    // A single-faced hidden card reads the same: no line either.
    let plain = seat_of(&state, ALICE).hand[1];
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: plain },
    );
    assert_eq!(state.log.len(), lines);

    // Revealed, it is public, so it is named.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: dfc,
            revealed: true,
        },
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: dfc },
    );
    assert_eq!(last_log(&state), "Alice transformed Delver");

    // Face down on the battlefield, it is a face-down card to everyone (hand[0] is still
    // the revealed Delver, so take the next card along).
    let hidden = seat_of(&state, ALICE).hand[1];
    let name = card_of(&state, hidden).def.name.clone();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: hidden,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(0.3),
            y: Some(0.3),
            face_down: Some(true),
            face: None,
        },
    );
    let hidden = landed(&out, hidden);
    state.cards.get_mut(&hidden).unwrap().def = double_faced(&name);
    let lines = state.log.len();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: hidden },
    );
    assert_eq!(
        state.log.len(),
        lines,
        "a face-down permanent turns silently"
    );
    assert!(!last_log(&state).contains(&name));
    // Its controller reads the new face; everyone else would get the same scrubbed id as
    // before — which, sent at all, would say *which* face-down permanent was turned (and so
    // that it is double-faced). They hear nothing about it.
    let mine = view::patch_for(&state, &out.changes, Some(ALICE));
    assert_eq!(mine.cards.len(), 1);
    assert_eq!(mine.cards[0].id, hidden);
    assert_eq!(mine.cards[0].face_index, 1);
    for viewer in [Some(BOB), None] {
        let theirs = view::patch_for(&state, &out.changes, viewer);
        assert!(
            theirs.cards.is_empty() && theirs.removed.is_empty(),
            "{viewer:?}"
        );
        assert!(theirs.log.is_empty());
        // And their snapshot of the table is the one they already had.
        let snap = view::snapshot_for(&state, viewer);
        let seen = snap.cards.iter().find(|c| c.id == hidden).unwrap();
        assert!(seen.def.is_none() && seen.face_index == 0, "{viewer:?}");
    }

    // A face-up permanent is public: its line stays.
    let public = play_from_hand(&mut state, &mut rng, ALICE, 2);
    let name = card_of(&state, public).def.name.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: public },
    );
    assert_eq!(last_log(&state), format!("Alice turned {name} over"));
}

#[test]
fn a_card_turned_over_in_hand_lands_on_its_front_in_every_other_zone() {
    let (mut state, mut rng) = started(2);
    let flip = |state: &mut RoomState, rng: &mut PlayRng, id: CardId| {
        state.cards.get_mut(&id).unwrap().def = double_faced(&name_of(state, id));
        act(state, rng, ALICE, Action::ToggleFace { card: id });
        assert_eq!(card_of(state, id).face_index, 1);
    };
    for zone in [Zone::Graveyard, Zone::Exile, Zone::Command, Zone::Library] {
        let id = seat_of(&state, ALICE).hand[0];
        flip(&mut state, &mut rng, id);
        act(&mut state, &mut rng, ALICE, mv(id, zone));
        assert_eq!(card_of(&state, id).face_index, 0, "{zone:?}");
    }
    // Put back on top, it is drawn on its front too.
    let top = seat_of(&state, ALICE).library[0];
    act(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    assert_eq!(card_of(&state, top).zone, Zone::Hand);
    assert_eq!(card_of(&state, top).face_index, 0);

    // A move within one zone keeps the face it shows.
    let dead = seat_of(&state, ALICE).graveyard[0];
    flip(&mut state, &mut rng, dead);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: dead,
            zone: Zone::Graveyard,
            placement: Some(Placement::Bottom),
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    assert_eq!(card_of(&state, dead).face_index, 1);

    // A mulligan puts a turned hand back on its front, and deals the new one on its front.
    let id = seat_of(&state, ALICE).hand[0];
    flip(&mut state, &mut rng, id);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 7 },
    );
    let seat = seat_of(&state, ALICE);
    for id in seat.hand.iter().chain(&seat.library) {
        assert_eq!(
            card_of(&state, *id).face_index,
            0,
            "{}",
            name_of(&state, *id)
        );
    }
    // A draw lands a card on its front even off a library a v0.28 table left turned.
    let top = seat_of(&state, ALICE).library[0];
    state.cards.get_mut(&top).unwrap().face_index = 1;
    act(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    assert_eq!(card_of(&state, top).face_index, 0);
}

#[test]
fn a_card_leaving_the_battlefield_forgets_where_it_stood() {
    let (mut state, mut rng) = started(2);
    // A morph dragged to a telling spot, bounced (re-minted so it can't be followed), then
    // discarded: nothing on it says where the face-down card stood.
    let id = seat_of(&state, ALICE).hand[0];
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(0.4137),
            y: Some(0.2219),
            face_down: Some(true),
            face: None,
        },
    );
    let morph = landed(&out, id);
    assert_eq!(card_of(&state, morph).x, 0.4137);
    let out = act(&mut state, &mut rng, ALICE, mv(morph, Zone::Hand));
    let back = landed(&out, morph);
    assert_ne!(back, morph, "re-minted on its way back into hiding");
    let card = card_of(&state, back);
    assert_eq!((card.x, card.y), (0.5, 0.5));
    act(&mut state, &mut rng, ALICE, mv(back, Zone::Graveyard));
    let seen = view::snapshot_for(&state, Some(BOB))
        .cards
        .into_iter()
        .find(|c| c.id == back)
        .expect("public in the graveyard");
    assert_eq!((seen.x, seen.y), (0.5, 0.5));

    // Every way off the battlefield, face up too; a move within it keeps the place given.
    let id = seat_of(&state, ALICE).hand[0];
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(0.9),
            y: Some(0.1),
            face_down: None,
            face: None,
        },
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetPosition {
            card: id,
            x: 0.8,
            y: 0.2,
        },
    );
    assert_eq!((card_of(&state, id).x, card_of(&state, id).y), (0.8, 0.2));
    act(&mut state, &mut rng, ALICE, mv(id, Zone::Exile));
    assert_eq!((card_of(&state, id).x, card_of(&state, id).y), (0.5, 0.5));
}

#[test]
fn set_face_down_is_battlefield_only() {
    let (mut state, mut rng) = started(2);
    let in_hand = seat_of(&state, ALICE).hand[0];
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::SetFaceDown {
                card: in_hand,
                face_down: true
            }
        ),
        ActionError::WrongZone
    );
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetFaceDown {
            card: id,
            face_down: true,
        },
    );
    assert!(card_of(&state, id).face_down);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetFaceDown {
            card: id,
            face_down: false,
        },
    );
    assert!(!card_of(&state, id).face_down);
}

#[test]
fn counters_add_and_are_removed_at_zero() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let counter = |delta| Action::Counter {
        card: id,
        name: "  +1/+1 ".to_string(),
        delta,
    };
    act(&mut state, &mut rng, ALICE, counter(3));
    assert_eq!(card_of(&state, id).counters.get("+1/+1"), Some(&3));
    act(&mut state, &mut rng, ALICE, counter(-5));
    assert!(card_of(&state, id).counters.is_empty());

    assert!(matches!(
        fails(&mut state, &mut rng, ALICE, counter(0)),
        ActionError::Invalid(_)
    ));
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::Counter {
                card: id,
                name: "x".repeat(200),
                delta: 1
            }
        ),
        ActionError::Invalid(_)
    ));
}

#[test]
fn counters_go_on_public_zone_cards_only() {
    let (mut state, mut rng) = started(2);
    let in_hand = seat_of(&state, ALICE).hand[0];
    let counter = |card: CardId| Action::Counter {
        card,
        name: "+1/+1".to_string(),
        delta: 1,
    };
    // A card in a hidden zone is not counted on, so the log never has to name one.
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, counter(in_hand)),
        ActionError::WrongZone
    );
    assert!(card_of(&state, in_hand).counters.is_empty());

    // A graveyard, exile or the command zone is public: counters go on, and the log names
    // the card the whole table can see.
    act(&mut state, &mut rng, ALICE, mv(in_hand, Zone::Graveyard));
    act(&mut state, &mut rng, ALICE, counter(in_hand));
    assert_eq!(card_of(&state, in_hand).counters.get("+1/+1"), Some(&1));
    let name = card_of(&state, in_hand).def.name.clone();
    assert_eq!(
        last_log(&state),
        format!("Alice added 1 +1/+1 counter on {name} (1)")
    );
    let commander = commander_of(&state, ALICE);
    act(&mut state, &mut rng, ALICE, counter(commander));
    assert_eq!(card_of(&state, commander).counters.get("+1/+1"), Some(&1));
    let played = play_from_hand(&mut state, &mut rng, ALICE, 0);
    act(&mut state, &mut rng, ALICE, counter(played));
    assert_eq!(card_of(&state, played).counters.get("+1/+1"), Some(&1));
}

#[test]
fn reveal_is_hand_only_and_names_the_card() {
    let (mut state, mut rng) = started(2);
    let played = play_from_hand(&mut state, &mut rng, ALICE, 0);
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::Reveal {
                card: played,
                revealed: true
            }
        ),
        ActionError::WrongZone
    );
    let id = seat_of(&state, ALICE).hand[0];
    let name = card_of(&state, id).def.name.clone();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: id,
            revealed: true,
        },
    );
    assert!(card_of(&state, id).revealed);
    assert!(out.changes.seats.contains(&ALICE));
    assert_eq!(
        last_log(&state),
        format!("Alice revealed {name} from their hand")
    );
}

#[test]
fn attach_refuses_itself_a_loop_and_a_non_battlefield_target() {
    let (mut state, mut rng) = started(2);
    let a = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let b = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let in_hand = seat_of(&state, ALICE).hand[0];

    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::Attach {
                card: a,
                to: Some(a)
            }
        ),
        ActionError::Invalid(_)
    ));
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::Attach {
                card: a,
                to: Some(in_hand)
            }
        ),
        ActionError::WrongZone
    );

    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Attach {
            card: a,
            to: Some(b),
        },
    );
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::Attach {
                card: b,
                to: Some(a)
            }
        ),
        ActionError::Invalid(_),
    ));
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Attach { card: a, to: None },
    );
    assert_eq!(card_of(&state, a).attached_to, None);
}

#[test]
fn take_control_moves_the_card_between_battlefields() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, BOB, 0);
    let name = card_of(&state, id).def.name.clone();
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            BOB,
            Action::TakeControl {
                card: id,
                x: Some(0.1),
                y: Some(0.1),
            }
        ),
        ActionError::Invalid(_)
    ));
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: id,
            x: Some(0.1),
            y: Some(0.9),
        },
    );
    let card = card_of(&state, id);
    assert_eq!(card.controller, ALICE);
    assert_eq!(card.owner, BOB);
    assert_eq!(card.x, 0.1);
    assert_eq!(seat_of(&state, ALICE).battlefield, vec![id]);
    assert!(seat_of(&state, BOB).battlefield.is_empty());
    assert!(out.changes.seats.contains(&ALICE) && out.changes.seats.contains(&BOB));
    assert_eq!(last_log(&state), format!("Alice took control of {name}"));
}

#[test]
fn a_borrowed_permanent_leaves_to_its_owners_zone() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, BOB, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: id,
            x: Some(0.5),
            y: Some(0.5),
        },
    );
    let out = act(&mut state, &mut rng, ALICE, mv(id, Zone::Graveyard));
    let card = card_of(&state, id);
    assert_eq!(card.owner, BOB);
    assert_eq!(
        card.controller, BOB,
        "the loan ends when it leaves the table"
    );
    assert_eq!(seat_of(&state, BOB).graveyard, vec![id]);
    assert!(seat_of(&state, ALICE).graveyard.is_empty());
    assert!(seat_of(&state, ALICE).battlefield.is_empty());
    assert!(out.changes.seats.contains(&ALICE) && out.changes.seats.contains(&BOB));
}

#[test]
fn create_token_mints_the_requested_count_and_is_bounded() {
    let (mut state, mut rng) = started(2);
    let token = |count| Action::CreateToken {
        name: " Soldier ".to_string(),
        card_id: None,
        type_line: Some("Token Creature — Soldier".to_string()),
        power_toughness: Some("1/1".to_string()),
        colors: vec!["W".to_string()],
        x: Some(0.5),
        y: Some(0.5),
        count,
    };
    assert!(matches!(
        fails(&mut state, &mut rng, ALICE, token(0)),
        ActionError::Invalid(_)
    ));
    assert!(matches!(
        fails(&mut state, &mut rng, ALICE, token(21)),
        ActionError::Invalid(_)
    ));
    let out = act(&mut state, &mut rng, ALICE, token(3));
    assert_eq!(out.changes.cards.len(), 3);
    assert_eq!(seat_of(&state, ALICE).battlefield.len(), 3);
    let mut xs = Vec::new();
    for id in &out.changes.cards {
        let card = card_of(&state, *id);
        assert!(card.def.is_token);
        assert_eq!(card.def.name, "Soldier");
        assert_eq!(card.def.game, "mtg");
        assert_eq!(card.zone, Zone::Battlefield);
        assert_eq!(card.controller, ALICE);
        assert_eq!(card.power_toughness.as_deref(), Some("1/1"));
        xs.push(card.x);
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert!(xs[1] > xs[0], "each extra token is nudged aside");
    assert_eq!(last_log(&state), "Alice created 3 Soldier tokens");
}

#[test]
fn clone_card_makes_a_token_copy_beside_the_original() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let name = card_of(&state, id).def.name.clone();
    let out = act(&mut state, &mut rng, ALICE, Action::CloneCard { card: id });
    let copy_id = *out.changes.cards.iter().next().expect("a copy");
    let copy = card_of(&state, copy_id);
    assert_ne!(copy_id, id);
    assert!(copy.def.is_token);
    assert_eq!(copy.def.name, name);
    assert_eq!(copy.zone, Zone::Battlefield);
    assert_eq!(seat_of(&state, ALICE).battlefield.len(), 2);
    assert_eq!(last_log(&state), format!("Alice copied {name}"));

    let in_hand = seat_of(&state, ALICE).hand[0];
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::CloneCard { card: in_hand }
        ),
        ActionError::WrongZone
    );
}

#[test]
fn create_token_bounds_every_field_it_is_given() {
    let (mut state, mut rng) = started(2);
    let token = |name: &str,
                 card_id: Option<String>,
                 power_toughness: Option<String>,
                 colors: Vec<String>| Action::CreateToken {
        name: name.to_string(),
        card_id,
        type_line: None,
        power_toughness,
        colors,
        x: Some(0.5),
        y: Some(0.5),
        count: 1,
    };
    for action in [
        token("   ", None, None, vec![]),
        token(&"x".repeat(500), None, None, vec![]),
        token("Soldier", Some("e".repeat(200)), None, vec![]),
        token("Soldier", None, Some("9".repeat(40)), vec![]),
        token("Soldier", None, None, vec!["purple".to_string()]),
        token("Soldier", None, None, vec!["W".to_string(), "".to_string()]),
    ] {
        assert!(matches!(
            fails(&mut state, &mut rng, ALICE, action),
            ActionError::Invalid(_)
        ));
    }
    assert!(seat_of(&state, ALICE).battlefield.is_empty());

    // Colour letters are normalised and deduplicated.
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        token(
            " Soldier ",
            None,
            Some("1/1".to_string()),
            vec!["w".to_string(), "W".to_string(), "G".to_string()],
        ),
    );
    let id = *out.changes.cards.iter().next().expect("a token");
    assert_eq!(
        card_of(&state, id).def.colors,
        vec!["W".to_string(), "G".to_string()]
    );
}

#[test]
fn cloning_a_face_down_card_copies_it_face_down_and_unnamed() {
    let (mut state, mut rng) = started(2);
    let id = seat_of(&state, ALICE).hand[0];
    let name = card_of(&state, id).def.name.clone();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(0.3),
            y: Some(0.3),
            face_down: Some(true),
            face: None,
        },
    );
    let id = landed(&out, id);
    let out = act(&mut state, &mut rng, ALICE, Action::CloneCard { card: id });
    let copy_id = *out
        .changes
        .cards
        .iter()
        .find(|c| **c != id)
        .expect("a copy");
    let copy = card_of(&state, copy_id);
    assert!(copy.face_down, "the copy is face down too");
    assert_eq!(copy.face_index, 0);
    assert!(copy.def.is_token);
    assert_eq!(last_log(&state), "Alice copied a face-down card");
    assert!(!last_log(&state).contains(&name));
    for viewer in [Some(BOB), None] {
        let theirs = view::card_view(card_of(&state, copy_id), viewer).expect("visible as an id");
        assert!(theirs.def.is_none(), "the copy hides what the original hid");
    }
}

// ---------- Copies of what you can see, handing over control, back faces ----------

/// The battlefield rows' centres (`engine::layout::ROW_Y`): creatures, other, artifacts, lands.
const CREATURE_ROW: f32 = 0.15;
const ARTIFACT_ROW: f32 = 0.61;
const LAND_ROW: f32 = 0.84;

/// Apply an accepted action and check the engine's contract on the way: one version, one log
/// line (these tables stay well under `MAX_LOG`), and `log_from` pointing at that line.
fn step(
    state: &mut RoomState,
    rng: &mut PlayRng,
    actor: SeatId,
    action: Action,
) -> engine::Outcome {
    let (version, log_len) = (state.version, state.log.len());
    let out = act(state, rng, actor, action);
    assert_eq!(state.version, version + 1, "one version per action");
    assert_eq!(state.log.len(), log_len + 1, "one log line per action");
    assert_eq!(out.changes.log_from, log_len);
    out
}

/// Refuse an action and prove it changed nothing at all (version, log, cards, seats).
fn refused(state: &mut RoomState, rng: &mut PlayRng, actor: SeatId, action: Action) -> ActionError {
    let before = state.clone();
    let err = fails(state, rng, actor, action);
    assert_eq!(
        *state, before,
        "a refused action leaves the table untouched"
    );
    err
}

/// The one card this action created (the copy).
fn created(state: &RoomState, out: &engine::Outcome) -> CardId {
    *out.changes
        .cards
        .iter()
        .find(|id| state.cards.get(id).is_some_and(|c| c.def.is_token))
        .expect("a new token")
}

fn give(card: CardId, to: SeatId) -> Action {
    Action::GiveControl { card, to }
}

fn play_as(card: CardId, face: Option<u8>) -> Action {
    Action::MoveCard {
        card,
        zone: Zone::Battlefield,
        placement: None,
        x: None,
        y: None,
        face_down: None,
        face,
    }
}

#[test]
fn copying_an_opponents_permanent_makes_my_token_which_dies_when_it_leaves() {
    let (mut state, mut rng) = started(2);
    let theirs = play_from_hand(&mut state, &mut rng, BOB, 0);
    let name = card_of(&state, theirs).def.name.clone();
    step(
        &mut state,
        &mut rng,
        BOB,
        Action::Tap {
            card: theirs,
            tapped: true,
        },
    );
    step(
        &mut state,
        &mut rng,
        BOB,
        Action::Counter {
            card: theirs,
            name: "+1/+1".to_string(),
            delta: 2,
        },
    );
    let bob_before = seat_of(&state, BOB).clone();
    let original = card_of(&state, theirs).clone();

    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CloneCard { card: theirs },
    );
    let copy_id = created(&state, &out);
    let copy = card_of(&state, copy_id);
    assert_ne!(copy_id, theirs);
    assert_eq!((copy.owner, copy.controller), (ALICE, ALICE));
    assert_eq!(copy.zone, Zone::Battlefield);
    assert!(copy.def.is_token && !copy.def.is_commander);
    assert_eq!(copy.def.name, name);
    assert!(!copy.tapped, "tapped state is not copied");
    assert!(copy.counters.is_empty(), "counters are not copied");
    assert_eq!(copy.attached_to, None);
    // Not beside the original (that is Bob's board): the auto-layout's first artifact slot.
    assert!((copy.y - ARTIFACT_ROW).abs() < 1e-6, "{}", copy.y);
    assert_eq!(seat_of(&state, ALICE).battlefield, vec![copy_id]);
    assert_eq!(*seat_of(&state, BOB), bob_before, "Bob's side is untouched");
    assert_eq!(
        *card_of(&state, theirs),
        original,
        "the original is untouched"
    );
    assert_eq!(last_log(&state), format!("Alice copied Bob's {name}"));
    // Every viewer sees the copy (it is a face-up permanent).
    for viewer in [Some(ALICE), Some(BOB), None] {
        let snap = view::snapshot_for(&state, viewer);
        let seen = snap
            .cards
            .iter()
            .find(|c| c.id == copy_id)
            .expect("the copy");
        assert!(seen.def.is_some());
    }

    // The copy is a token: leaving the battlefield deletes it.
    let out = step(&mut state, &mut rng, ALICE, mv(copy_id, Zone::Graveyard));
    assert!(out.changes.removed.contains(&copy_id));
    assert!(!state.cards.contains_key(&copy_id));
    assert!(seat_of(&state, ALICE).graveyard.is_empty());
    assert!(seat_of(&state, ALICE).battlefield.is_empty());
    assert_eq!(*card_of(&state, theirs), original);
}

#[test]
fn copying_from_any_seats_graveyard_exile_or_command_zone() {
    let (mut state, mut rng) = started(2);
    // Bob's graveyard.
    let binned = seat_of(&state, BOB).hand[0];
    step(&mut state, &mut rng, BOB, mv(binned, Zone::Graveyard));
    let name = card_of(&state, binned).def.name.clone();
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CloneCard { card: binned },
    );
    let copy = card_of(&state, created(&state, &out)).clone();
    assert_eq!(
        (copy.owner, copy.controller, copy.zone),
        (ALICE, ALICE, Zone::Battlefield)
    );
    assert_eq!((copy.face_index, copy.face_down), (0, false));
    assert_eq!(
        last_log(&state),
        format!("Alice copied {name} from Bob's graveyard")
    );
    assert_eq!(
        card_of(&state, binned).zone,
        Zone::Graveyard,
        "the source stays"
    );

    // Bob's exile.
    let exiled = seat_of(&state, BOB).hand[0];
    step(&mut state, &mut rng, BOB, mv(exiled, Zone::Exile));
    let name = card_of(&state, exiled).def.name.clone();
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CloneCard { card: exiled },
    );
    assert_eq!(
        last_log(&state),
        format!("Alice copied {name} from Bob's exile")
    );

    // Bob's command zone: the copy is a token, never a commander.
    let general = commander_of(&state, BOB);
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CloneCard { card: general },
    );
    let copy = card_of(&state, created(&state, &out));
    assert!(copy.def.is_token && !copy.def.is_commander);
    assert_eq!(copy.controller, ALICE);
    assert_eq!(
        last_log(&state),
        "Alice copied General 1 from Bob's command zone"
    );

    // My own graveyard.
    let mine = seat_of(&state, ALICE).hand[0];
    step(&mut state, &mut rng, ALICE, mv(mine, Zone::Graveyard));
    let name = card_of(&state, mine).def.name.clone();
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CloneCard { card: mine },
    );
    assert_eq!(
        last_log(&state),
        format!("Alice copied {name} from their graveyard")
    );

    // Four copies, all Alice's, all on her battlefield, none stacked on another.
    let board = &seat_of(&state, ALICE).battlefield;
    assert_eq!(board.len(), 4);
    let mut spots: Vec<(u32, u32)> = board
        .iter()
        .map(|id| card_of(&state, *id))
        .map(|c| ((c.x * 1000.0) as u32, (c.y * 1000.0) as u32))
        .collect();
    spots.sort_unstable();
    spots.dedup();
    assert_eq!(spots.len(), 4, "each copy takes its own slot");
}

#[test]
fn a_card_i_may_not_see_is_refused_exactly_like_an_unknown_id() {
    let (mut state, mut rng) = started(2);
    let hidden = seat_of(&state, BOB).hand[0];
    step(
        &mut state,
        &mut rng,
        BOB,
        Action::MoveCard {
            card: hidden,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
            face: None,
        },
    );
    let unknown = refused(
        &mut state,
        &mut rng,
        ALICE,
        Action::CloneCard { card: 0xDEAD_BEEF },
    );
    assert_eq!(unknown, ActionError::NoSuchCard);
    // Bob's face-down permanent, Bob's unrevealed hand card, Bob's library card and my own
    // library card: none of them may I read, so none of them may I copy — and the refusal is
    // the very value a made-up id gets.
    let candidates = [
        hidden,
        seat_of(&state, BOB).hand[0],
        seat_of(&state, BOB).library[0],
        seat_of(&state, ALICE).library[0],
    ];
    for card in candidates {
        assert_eq!(
            refused(&mut state, &mut rng, ALICE, Action::CloneCard { card }),
            unknown,
            "{card}"
        );
    }
}

#[test]
fn hand_cards_are_never_copied_even_when_i_can_see_them() {
    let (mut state, mut rng) = started(2);
    let mine = seat_of(&state, ALICE).hand[0];
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::CloneCard { card: mine }
        ),
        ActionError::WrongZone
    );
    let shown = seat_of(&state, BOB).hand[0];
    step(
        &mut state,
        &mut rng,
        BOB,
        Action::Reveal {
            card: shown,
            revealed: true,
        },
    );
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::CloneCard { card: shown }
        ),
        ActionError::WrongZone
    );
}

#[test]
fn my_own_face_down_permanent_still_copies_face_down_beside_it() {
    let (mut state, mut rng) = started(2);
    let id = seat_of(&state, ALICE).hand[0];
    let name = card_of(&state, id).def.name.clone();
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(0.3),
            y: Some(0.3),
            face_down: Some(true),
            face: None,
        },
    );
    let id = landed(&out, id);
    let out = step(&mut state, &mut rng, ALICE, Action::CloneCard { card: id });
    let copy_id = created(&state, &out);
    let copy = card_of(&state, copy_id);
    assert!(copy.face_down);
    assert!(
        (copy.x - 0.32).abs() < 1e-6 && (copy.y - 0.3).abs() < 1e-6,
        "beside it"
    );
    assert_eq!(last_log(&state), "Alice copied a face-down card");
    assert!(!last_log(&state).contains(&name));
    for viewer in [Some(BOB), None] {
        let snap = view::snapshot_for(&state, viewer);
        let seen = snap.cards.iter().find(|c| c.id == copy_id).expect("an id");
        assert!(seen.def.is_none(), "the copy hides what the original hid");
        assert_eq!(seen.face_index, 0);
    }
    let mine = view::snapshot_for(&state, Some(ALICE));
    let seen = mine.cards.iter().find(|c| c.id == copy_id).expect("mine");
    assert_eq!(
        seen.def.as_ref().map(|d| d.name.as_str()),
        Some(name.as_str())
    );
}

#[test]
fn giving_control_hands_the_card_over_and_its_owner_still_gets_it_back() {
    let (mut state, mut rng) = started(3);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let name = card_of(&state, id).def.name.clone();
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Tap {
            card: id,
            tapped: true,
        },
    );

    let out = step(&mut state, &mut rng, ALICE, give(id, BOB));
    let card = card_of(&state, id);
    assert_eq!((card.owner, card.controller), (ALICE, BOB));
    assert!(
        card.tapped,
        "a change of control leaves the card as it was, like take_control"
    );
    assert!(
        (card.y - ARTIFACT_ROW).abs() < 1e-6,
        "auto-laid-out on Bob's board"
    );
    assert_eq!(seat_of(&state, BOB).battlefield, vec![id]);
    assert!(seat_of(&state, ALICE).battlefield.is_empty());
    assert!(out.changes.seats.contains(&ALICE) && out.changes.seats.contains(&BOB));
    assert_eq!(
        last_log(&state),
        format!("Alice gave control of {name} to Bob")
    );
    // Bob now acts on it, and Alice no longer can.
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::Tap {
                card: id,
                tapped: false
            }
        ),
        ActionError::NotYourCard
    );
    step(
        &mut state,
        &mut rng,
        BOB,
        Action::Tap {
            card: id,
            tapped: false,
        },
    );

    // Off the battlefield it goes to its owner's graveyard, and the loan ends.
    step(&mut state, &mut rng, BOB, mv(id, Zone::Graveyard));
    let card = card_of(&state, id);
    assert_eq!(
        (card.owner, card.controller, card.zone),
        (ALICE, ALICE, Zone::Graveyard)
    );
    assert_eq!(seat_of(&state, ALICE).graveyard[0], id);
    assert!(seat_of(&state, BOB).graveyard.is_empty());
    assert!(seat_of(&state, BOB).battlefield.is_empty());
}

#[test]
fn a_given_token_is_deleted_when_its_new_controller_bins_it() {
    let (mut state, mut rng) = started(2);
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CreateToken {
            name: "Treasure".to_string(),
            card_id: None,
            type_line: Some("Token Artifact — Treasure".to_string()),
            power_toughness: None,
            colors: vec![],
            x: None,
            y: None,
            count: 1,
        },
    );
    let token = created(&state, &out);
    step(&mut state, &mut rng, ALICE, give(token, BOB));
    let card = card_of(&state, token);
    assert!(card.def.is_token, "a token stays a token");
    assert_eq!((card.owner, card.controller), (ALICE, BOB));
    let out = step(&mut state, &mut rng, BOB, mv(token, Zone::Graveyard));
    assert!(out.changes.removed.contains(&token));
    assert!(!state.cards.contains_key(&token));
    assert!(seat_of(&state, ALICE).graveyard.is_empty());
    assert!(seat_of(&state, BOB).graveyard.is_empty());
}

#[test]
fn give_control_refuses_and_changes_nothing() {
    let (mut state, mut rng) = started(3);
    let mine = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let theirs = play_from_hand(&mut state, &mut rng, BOB, 0);
    step(&mut state, &mut rng, CARA, Action::Concede);
    assert_eq!(state.status, RoomStatus::Playing);

    assert!(matches!(
        refused(&mut state, &mut rng, ALICE, give(mine, ALICE)),
        ActionError::Invalid(_)
    ));
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, give(mine, 404)),
        ActionError::NoSuchSeat
    );
    assert!(matches!(
        refused(&mut state, &mut rng, ALICE, give(mine, CARA)),
        ActionError::Invalid(_)
    ));
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, give(theirs, CARA)),
        ActionError::NotYourCard
    );
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, give(theirs, BOB)),
        ActionError::NotYourCard
    );
    let in_hand = seat_of(&state, ALICE).hand[0];
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, give(in_hand, BOB)),
        ActionError::WrongZone
    );
    let in_library = seat_of(&state, ALICE).library[0];
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, give(in_library, BOB)),
        ActionError::NoSuchCard
    );
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, give(0xDEAD_BEEF, BOB)),
        ActionError::NoSuchCard
    );
    // An out seat can't give anything either (the engine's `seat_out` gate).
    assert_eq!(
        refused(&mut state, &mut rng, CARA, give(mine, BOB)),
        ActionError::SeatOut
    );
}

#[test]
fn a_face_down_card_given_away_is_seen_whole_by_its_new_controller_only() {
    let (mut state, mut rng) = started(3);
    let id = seat_of(&state, ALICE).hand[0];
    let name = card_of(&state, id).def.name.clone();
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
            face: None,
        },
    );
    let id = landed(&out, id);
    step(&mut state, &mut rng, ALICE, give(id, BOB));
    assert!(card_of(&state, id).face_down, "it stays face down");
    assert!(
        (card_of(&state, id).y - CREATURE_ROW).abs() < 1e-6,
        "a face-down card is a creature"
    );
    assert_eq!(
        last_log(&state),
        "Alice gave control of a face-down card to Bob"
    );
    assert!(!last_log(&state).contains(&name));
    let def_for = |viewer| {
        view::snapshot_for(&state, viewer)
            .cards
            .into_iter()
            .find(|c| c.id == id)
            .expect("on the table")
            .def
    };
    assert_eq!(def_for(Some(BOB)).map(|d| d.name), Some(name));
    for viewer in [Some(CARA), Some(ALICE), None] {
        assert!(def_for(viewer).is_none(), "{viewer:?}");
    }
}

#[test]
fn give_control_treats_attachments_exactly_as_take_control_does() {
    let (mut base, mut base_rng) = started(2);
    let host = play_from_hand(&mut base, &mut base_rng, ALICE, 0);
    let aura = play_from_hand(&mut base, &mut base_rng, ALICE, 0);
    step(
        &mut base,
        &mut base_rng,
        ALICE,
        Action::Attach {
            card: aura,
            to: Some(host),
        },
    );

    for moved in [host, aura] {
        // Neither draws from the RNG, so a fresh one each is the same table.
        let (mut taken, mut taken_rng) = (base.clone(), PlayRng::seeded(1));
        step(
            &mut taken,
            &mut taken_rng,
            BOB,
            Action::TakeControl {
                card: moved,
                x: None,
                y: None,
            },
        );
        let (mut given, mut given_rng) = (base.clone(), PlayRng::seeded(1));
        step(&mut given, &mut given_rng, ALICE, give(moved, BOB));
        // Every card ends up exactly the same either way — only the log line differs.
        assert_eq!(taken.cards, given.cards, "moving {moved}");
        assert_eq!(taken.seats, given.seats, "moving {moved}");
        // …which is: nothing is detached by a change of control.
        assert_eq!(card_of(&given, aura).attached_to, Some(host));
    }
}

#[test]
fn give_control_reads_off_the_wire() {
    let action: Action =
        serde_json::from_value(serde_json::json!({ "type": "give_control", "card": 5, "to": 11 }))
            .expect("parses");
    assert_eq!(action, Action::GiveControl { card: 5, to: 11 });
}

/// A modal double-faced card: a creature on the front, a land on the back.
fn put_mdfc_in_hand(state: &mut RoomState, seat: SeatId) -> (CardId, String) {
    let id = seat_of(state, seat).hand[0];
    let mut def = double_faced("Bala Ged Recovery");
    def.faces[0].type_line = Some("Creature — Elf".to_string());
    def.faces[1].type_line = Some("Land".to_string());
    let back = def.faces[1].name.clone();
    state.cards.get_mut(&id).expect("the card").def = def;
    (id, back)
}

#[test]
fn a_double_faced_card_can_be_played_as_its_back_face() {
    let (mut state, mut rng) = started(2);
    let (id, back) = put_mdfc_in_hand(&mut state, ALICE);

    let out = step(&mut state, &mut rng, ALICE, play_as(id, Some(1)));
    let card = card_of(&state, id);
    assert_eq!(
        (card.zone, card.face_index, card.face_down),
        (Zone::Battlefield, 1, false)
    );
    assert!(
        (card.y - LAND_ROW).abs() < 1e-6,
        "filed by the face it shows: {}",
        card.y
    );
    assert!(out.changes.cards.contains(&id));
    assert_eq!(
        last_log(&state),
        format!("Alice moved Bala Ged Recovery to the battlefield as {back}")
    );

    // Off and back on without a face: the front, in the front's row.
    step(&mut state, &mut rng, ALICE, mv(id, Zone::Hand));
    assert_eq!(card_of(&state, id).face_index, 0);
    step(&mut state, &mut rng, ALICE, play_as(id, None));
    let card = card_of(&state, id);
    assert_eq!(card.face_index, 0);
    assert!((card.y - CREATURE_ROW).abs() < 1e-6);
    assert_eq!(
        last_log(&state),
        "Alice moved Bala Ged Recovery to the battlefield"
    );
    // Face 0 named explicitly is the front too, and logs as a plain move.
    step(&mut state, &mut rng, ALICE, mv(id, Zone::Hand));
    step(&mut state, &mut rng, ALICE, play_as(id, Some(0)));
    assert_eq!(card_of(&state, id).face_index, 0);
    assert_eq!(
        last_log(&state),
        "Alice moved Bala Ged Recovery to the battlefield"
    );
}

#[test]
fn a_face_the_card_does_not_have_is_refused() {
    let (mut state, mut rng) = started(2);
    let (mdfc, _) = put_mdfc_in_hand(&mut state, ALICE);
    assert!(matches!(
        refused(&mut state, &mut rng, ALICE, play_as(mdfc, Some(2))),
        ActionError::Invalid(_)
    ));
    // A single-faced card has no back (the same test `toggle_face` uses: `faces.len() > 1`).
    let plain = seat_of(&state, ALICE).hand[1];
    assert_eq!(card_of(&state, plain).def.faces.len(), 1);
    assert!(matches!(
        refused(&mut state, &mut rng, ALICE, play_as(plain, Some(1))),
        ActionError::Invalid(_)
    ));
}

#[test]
fn face_is_ignored_off_the_battlefield_and_face_down() {
    let (mut state, mut rng) = started(2);
    let (mdfc, _) = put_mdfc_in_hand(&mut state, ALICE);
    // Face down: a face-down card shows no face at all.
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: mdfc,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
            face: Some(1),
        },
    );
    let mdfc = landed(&out, mdfc);
    let card = card_of(&state, mdfc);
    assert_eq!((card.face_down, card.face_index), (true, 0));
    assert_eq!(last_log(&state), "Alice moved a card to the battlefield");
    // Any other destination: ignored, even a face the card does not have.
    let plain = seat_of(&state, ALICE).hand[0];
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: plain,
            zone: Zone::Graveyard,
            placement: None,
            x: None,
            y: None,
            face_down: None,
            face: Some(7),
        },
    );
    assert_eq!(card_of(&state, plain).zone, Zone::Graveyard);
    assert_eq!(card_of(&state, plain).face_index, 0);
}

#[test]
fn a_move_without_a_face_still_reads_off_the_wire() {
    // The field is new: a client that never sends it plays the front, as before.
    for json in [
        serde_json::json!({ "type": "move_card", "card": 4, "zone": "battlefield" }),
        serde_json::json!({
            "type": "move_card", "card": 4, "zone": "battlefield",
            "placement": null, "x": null, "y": null, "face_down": null
        }),
    ] {
        let action: Action = serde_json::from_value(json).expect("parses");
        assert_eq!(action, play_as(4, None));
    }
    let action: Action = serde_json::from_value(serde_json::json!({
        "type": "move_card", "card": 4, "zone": "battlefield", "face": 1
    }))
    .expect("parses");
    assert_eq!(action, play_as(4, Some(1)));
}

#[test]
fn a_token_may_claim_any_catalog_card_but_a_blank_id_is_no_id() {
    let (mut state, mut rng) = started(2);
    let token = |card_id: &str| Action::CreateToken {
        name: "Grizzly Bears".to_string(),
        card_id: Some(card_id.to_string()),
        type_line: Some("Creature — Bear".to_string()),
        power_toughness: None,
        colors: vec![],
        x: None,
        y: None,
        count: 1,
    };
    // A non-token printing is just an id to the engine: it can't (and needn't) check the
    // catalog — the image proxy answers a 404 for an id it doesn't know.
    let out = step(&mut state, &mut rng, ALICE, token("ext-grizzly-bears"));
    let card = card_of(&state, created(&state, &out));
    assert_eq!(card.def.card_id.as_deref(), Some("ext-grizzly-bears"));
    assert!(card.def.has_image);
    let out = step(&mut state, &mut rng, ALICE, token("   "));
    let card = card_of(&state, created(&state, &out));
    assert_eq!(card.def.card_id, None);
    assert!(!card.def.has_image, "a blank id claims no image");
}

// ---------- Seat state ----------

#[test]
fn life_moves_and_clamps() {
    let (mut state, mut rng) = started(2);
    act(&mut state, &mut rng, ALICE, Action::Life { delta: -3 });
    assert_eq!(seat_of(&state, ALICE).life, 37);
    assert_eq!(last_log(&state), "Alice lost 3 life (37)");
    // 37 → -963 → -999 (clamped), then a further loss changes nothing and is refused.
    for _ in 0..2 {
        act(&mut state, &mut rng, ALICE, Action::Life { delta: -1000 });
    }
    assert_eq!(seat_of(&state, ALICE).life, -999);
    assert_eq!(
        last_log(&state),
        "Alice lost 36 life (-999)",
        "the real step"
    );
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, Action::Life { delta: -1000 }),
        ActionError::Invalid("life is already at its minimum")
    );
    // At the floor, a step the clamp swallows whole is refused rather than logged.
    let version = state.version;
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, Action::Life { delta: -1 }),
        ActionError::Invalid("life is already at its minimum")
    );
    assert_eq!(state.version, version);
    for _ in 0..11 {
        act(&mut state, &mut rng, ALICE, Action::Life { delta: 1000 });
    }
    assert_eq!(seat_of(&state, ALICE).life, 9999);
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, Action::Life { delta: 1 }),
        ActionError::Invalid("life is already at its maximum")
    );
    assert_eq!(seat_of(&state, ALICE).life, 9999);
    assert!(matches!(
        fails(&mut state, &mut rng, ALICE, Action::Life { delta: 0 }),
        ActionError::Invalid(_)
    ));
    assert!(matches!(
        fails(&mut state, &mut rng, ALICE, Action::Life { delta: 5000 }),
        ActionError::Invalid(_)
    ));
}

#[test]
fn an_extreme_delta_is_refused_before_any_arithmetic() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    for delta in [i32::MIN, i32::MAX, -1001, 1001, 0] {
        for action in [
            Action::Life { delta },
            Action::PlayerCounter {
                name: "poison".to_string(),
                delta,
            },
            Action::CommanderDamage {
                from_seat: BOB,
                delta,
            },
            Action::Counter {
                card: id,
                name: "+1/+1".to_string(),
                delta,
            },
        ] {
            assert!(
                matches!(
                    fails(&mut state, &mut rng, ALICE, action),
                    ActionError::Invalid(_)
                ),
                "delta {delta}"
            );
        }
    }
    assert_eq!(seat_of(&state, ALICE).life, 40);
    assert!(seat_of(&state, ALICE).counters.is_empty());
    assert!(seat_of(&state, ALICE).commander_damage.is_empty());
    assert!(card_of(&state, id).counters.is_empty());
}

#[test]
fn running_totals_clamp_instead_of_overflowing() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let steps = |delta: i32| {
        [
            Action::PlayerCounter {
                name: "energy".to_string(),
                delta,
            },
            Action::CommanderDamage {
                from_seat: BOB,
                delta,
            },
            Action::Counter {
                card: id,
                name: "charge".to_string(),
                delta,
            },
        ]
    };
    // Ten steps of 1000 reach the ceiling (the tenth clamped short); one more changes
    // nothing, so it is refused.
    for _ in 0..10 {
        for action in steps(1000) {
            act(&mut state, &mut rng, ALICE, action);
        }
    }
    let at_the_ceiling = [
        "that counter is already at its maximum",
        "that commander damage is already at its maximum",
        "that counter is already at its maximum",
    ];
    for (action, message) in steps(1000).into_iter().zip(at_the_ceiling) {
        assert_eq!(
            fails(&mut state, &mut rng, ALICE, action),
            ActionError::Invalid(message)
        );
    }
    assert_eq!(
        seat_of(&state, ALICE).counters.get("energy"),
        Some(&engine::MAX_TOTAL)
    );
    assert_eq!(
        seat_of(&state, ALICE).commander_damage.get(&BOB),
        Some(&engine::MAX_TOTAL)
    );
    assert_eq!(
        card_of(&state, id).counters.get("charge"),
        Some(&engine::MAX_TOTAL)
    );

    for _ in 0..10 {
        for action in steps(-1000) {
            act(&mut state, &mut rng, ALICE, action);
        }
    }
    for action in steps(-1000) {
        assert!(matches!(
            fails(&mut state, &mut rng, ALICE, action),
            ActionError::Invalid(_)
        ));
    }
    assert!(seat_of(&state, ALICE).counters.is_empty());
    assert!(seat_of(&state, ALICE).commander_damage.is_empty());
    assert!(card_of(&state, id).counters.is_empty());
}

#[test]
fn player_counters_take_any_bounded_name_and_floor_at_zero() {
    let (mut state, mut rng) = started(2);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::PlayerCounter {
            name: "poison".to_string(),
            delta: 3,
        },
    );
    assert_eq!(seat_of(&state, ALICE).counters.get("poison"), Some(&3));
    assert_eq!(last_log(&state), "Alice's poison is now 3");
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::PlayerCounter {
            name: "poison".to_string(),
            delta: -9,
        },
    );
    assert!(seat_of(&state, ALICE).counters.is_empty());
}

#[test]
fn commander_damage_needs_a_real_source_and_floors_at_zero() {
    let (mut state, mut rng) = started(2);
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::CommanderDamage {
                from_seat: 999,
                delta: 3
            }
        ),
        ActionError::NoSuchSeat
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::CommanderDamage {
            from_seat: BOB,
            delta: 7,
        },
    );
    assert_eq!(seat_of(&state, ALICE).commander_damage.get(&BOB), Some(&7));
    assert_eq!(
        last_log(&state),
        "Alice has taken 7 commander damage from Bob"
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::CommanderDamage {
            from_seat: BOB,
            delta: -50,
        },
    );
    assert!(seat_of(&state, ALICE).commander_damage.is_empty());
}

#[test]
fn a_step_that_changes_nothing_is_refused_and_leaves_the_table_alone() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let steps = |delta: i32| {
        [
            Action::PlayerCounter {
                name: "poison".to_string(),
                delta,
            },
            Action::CommanderDamage {
                from_seat: BOB,
                delta,
            },
            Action::Counter {
                card: id,
                name: "+1/+1".to_string(),
                delta,
            },
        ]
    };

    // "−" at zero: refused, and nothing moves — no version, no log line, no key.
    for action in steps(-1) {
        let version = state.version;
        let log = state.log.clone();
        assert!(matches!(
            fails(&mut state, &mut rng, ALICE, action),
            ActionError::Invalid(_)
        ));
        assert_eq!(state.version, version);
        assert_eq!(state.log, log);
    }
    assert!(seat_of(&state, ALICE).counters.is_empty());
    assert!(seat_of(&state, ALICE).commander_damage.is_empty());
    assert!(card_of(&state, id).counters.is_empty());

    // 1 → 0 still works, and is logged as it always was.
    for action in steps(1) {
        act(&mut state, &mut rng, ALICE, action);
    }
    for action in steps(-1) {
        let version = state.version;
        act(&mut state, &mut rng, ALICE, action);
        assert_eq!(state.version, version + 1);
    }
    assert_eq!(
        last_log(&state),
        format!(
            "Alice removed 1 +1/+1 counter on {} (0)",
            card_of(&state, id).def.name
        )
    );
    assert!(seat_of(&state, ALICE).counters.is_empty());
    assert!(seat_of(&state, ALICE).commander_damage.is_empty());
    assert!(card_of(&state, id).counters.is_empty());

    // A step bigger than the total that still changes it (2 → 0 with −5) works, and a card's
    // log line names the step that really happened (2), not the one asked for.
    for action in steps(2) {
        act(&mut state, &mut rng, ALICE, action);
    }
    for action in steps(-5) {
        act(&mut state, &mut rng, ALICE, action);
    }
    assert_eq!(
        last_log(&state),
        format!(
            "Alice removed 2 +1/+1 counters on {} (0)",
            card_of(&state, id).def.name
        )
    );
    assert!(seat_of(&state, ALICE).counters.is_empty());
    assert!(seat_of(&state, ALICE).commander_damage.is_empty());
    assert!(card_of(&state, id).counters.is_empty());
}

// ---------- Turns, host powers and the end ----------

#[test]
fn pass_turn_skips_seats_that_are_out_and_wraps() {
    let (mut state, mut rng) = started(3);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetActive { seat: ALICE },
    );
    act(&mut state, &mut rng, BOB, Action::Concede);
    assert_eq!(state.status, RoomStatus::Playing);

    act(&mut state, &mut rng, ALICE, Action::PassTurn);
    assert_eq!(state.turn.active_seat, Some(CARA));
    assert_eq!(state.turn.number, 2);
    assert_eq!(state.turn.phase, Phase::Untap);
    assert_eq!(last_log(&state), "Alice passed the turn to Cara (turn 2)");

    act(&mut state, &mut rng, CARA, Action::PassTurn);
    assert_eq!(state.turn.active_seat, Some(ALICE), "and wraps around");
    assert_eq!(state.turn.number, 3);
}

#[test]
fn set_phase_is_free_and_set_active_is_host_only() {
    let (mut state, mut rng) = started(2);
    act(
        &mut state,
        &mut rng,
        BOB,
        Action::SetPhase {
            phase: Phase::Combat,
        },
    );
    assert_eq!(state.turn.phase, Phase::Combat);
    assert_eq!(last_log(&state), "Bob moved to combat");

    assert_eq!(
        fails(&mut state, &mut rng, BOB, Action::SetActive { seat: BOB }),
        ActionError::HostOnly
    );
    act(&mut state, &mut rng, ALICE, Action::SetActive { seat: BOB });
    assert_eq!(state.turn.active_seat, Some(BOB));
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, Action::SetActive { seat: 404 }),
        ActionError::NoSuchSeat
    );
}

#[test]
fn conceding_down_to_one_seat_finishes_the_game() {
    let (mut state, mut rng) = started(2);
    act(&mut state, &mut rng, ALICE, Action::Concede);
    assert!(seat_of(&state, ALICE).out);
    assert_eq!(state.status, RoomStatus::Finished);
    assert_eq!(state.winner, Some(BOB));
    assert_eq!(last_log(&state), "Alice conceded — Bob wins");
    assert_eq!(
        fails(&mut state, &mut rng, BOB, Action::Draw { n: 1 }),
        ActionError::NotPlaying
    );
}

#[test]
fn an_out_seat_can_still_chat_but_nothing_else() {
    let (mut state, mut rng) = started(3);
    act(&mut state, &mut rng, BOB, Action::Concede);
    assert_eq!(state.status, RoomStatus::Playing);
    assert_eq!(
        fails(&mut state, &mut rng, BOB, Action::Draw { n: 1 }),
        ActionError::SeatOut
    );
    act(
        &mut state,
        &mut rng,
        BOB,
        Action::Chat {
            text: "  gg  ".to_string(),
        },
    );
    let entry = state.log.last().unwrap();
    assert_eq!(entry.kind, LogKind::Chat);
    assert_eq!(entry.text, "gg");
    assert_eq!(entry.seat, Some(BOB));
}

#[test]
fn the_active_seat_conceding_hands_the_turn_on() {
    let (mut state, mut rng) = started(3);
    act(&mut state, &mut rng, ALICE, Action::SetActive { seat: BOB });
    let number = state.turn.number;
    act(
        &mut state,
        &mut rng,
        BOB,
        Action::SetPhase {
            phase: Phase::Combat,
        },
    );
    let version = state.version;
    let log_len = state.log.len();

    let outcome = act(&mut state, &mut rng, BOB, Action::Concede);
    assert_eq!(state.status, RoomStatus::Playing);
    assert!(seat_of(&state, BOB).out);
    assert_eq!(state.turn.active_seat, Some(CARA), "the next seat still in");
    assert_eq!(state.turn.number, number + 1, "counted like a pass");
    assert_eq!(state.turn.phase, Phase::Untap);
    assert_eq!(state.version, version + 1, "one version bump");
    assert_eq!(state.log.len(), log_len + 1, "one log line");
    assert_eq!(last_log(&state), "Bob conceded — Cara's turn (turn 2)");
    assert_eq!(outcome.changes.log_from, log_len);
    assert!(outcome.changes.seats.contains(&BOB));
    // The turn rides every patch, so the viewers see the new active seat.
    assert_eq!(
        view::patch_for(&state, &outcome.changes, Some(ALICE)).turn,
        state.turn
    );

    // Cara can play her turn and pass it; the walk skips Bob on the way round.
    act(&mut state, &mut rng, CARA, Action::Draw { n: 1 });
    act(&mut state, &mut rng, CARA, Action::PassTurn);
    assert_eq!(state.turn.active_seat, Some(ALICE));
    act(&mut state, &mut rng, ALICE, Action::PassTurn);
    assert_eq!(state.turn.active_seat, Some(CARA), "Bob is skipped");
    assert_eq!(state.turn.number, number + 3);
}

#[test]
fn the_last_seat_in_table_order_conceding_wraps_the_turn() {
    let (mut state, mut rng) = started(3);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetActive { seat: CARA },
    );
    act(&mut state, &mut rng, CARA, Action::Concede);
    assert_eq!(state.turn.active_seat, Some(ALICE));
    assert_eq!(last_log(&state), "Cara conceded — Alice's turn (turn 2)");
}

#[test]
fn an_out_host_keeps_set_active_and_end_game_and_nothing_else() {
    let (mut state, mut rng) = started(3);
    // Alice hosts and holds the turn.
    assert_eq!(state.turn.active_seat, Some(ALICE));
    act(&mut state, &mut rng, ALICE, Action::Concede);
    assert!(seat_of(&state, ALICE).out);
    assert_eq!(state.status, RoomStatus::Playing);
    assert_eq!(state.turn.active_seat, Some(BOB));
    assert_eq!(last_log(&state), "Alice conceded — Bob's turn (turn 2)");

    // Everything else is still refused.
    for action in [
        Action::Draw { n: 1 },
        Action::PassTurn,
        Action::Life { delta: -1 },
        Action::Concede,
    ] {
        assert_eq!(
            fails(&mut state, &mut rng, ALICE, action),
            ActionError::SeatOut
        );
    }
    // The turn can't be handed to a seat that is out (the host's own)…
    let version = state.version;
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::SetActive { seat: ALICE }
        ),
        ActionError::Invalid(_)
    ));
    assert_eq!(state.version, version);
    assert_eq!(state.turn.active_seat, Some(BOB));
    // …but to one still in, it can.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetActive { seat: CARA },
    );
    assert_eq!(state.turn.active_seat, Some(CARA));
    assert_eq!(last_log(&state), "Alice made it Cara's turn");

    // Cara passes; the walk skips the out host on the way round.
    act(&mut state, &mut rng, CARA, Action::PassTurn);
    assert_eq!(state.turn.active_seat, Some(BOB));

    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::EndGame { winner: Some(CARA) },
    );
    assert_eq!(state.status, RoomStatus::Finished);
    assert_eq!(state.winner, Some(CARA));
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, Action::SetActive { seat: BOB }),
        ActionError::NotPlaying,
        "still Playing only"
    );

    // An out seat that isn't the host gets no host powers.
    let (mut state, mut rng) = started(3);
    act(&mut state, &mut rng, BOB, Action::Concede);
    for action in [
        Action::SetActive { seat: CARA },
        Action::EndGame { winner: None },
    ] {
        assert_eq!(
            fails(&mut state, &mut rng, BOB, action),
            ActionError::SeatOut
        );
    }
    // And a host still in can't give the turn to Bob now.
    assert!(matches!(
        fails(&mut state, &mut rng, ALICE, Action::SetActive { seat: BOB }),
        ActionError::Invalid(_)
    ));
}

#[test]
fn a_seat_conceding_out_of_turn_leaves_the_turn_alone() {
    let (mut state, mut rng) = started(3);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetPhase {
            phase: Phase::Main1,
        },
    );
    let turn = state.turn;
    let version = state.version;
    act(&mut state, &mut rng, CARA, Action::Concede);
    assert_eq!(state.turn, turn);
    assert_eq!(state.version, version + 1);
    assert_eq!(last_log(&state), "Cara conceded");
}

#[test]
fn the_active_seat_conceding_down_to_one_finishes_without_a_pass() {
    let (mut state, mut rng) = started(2);
    let turn = state.turn;
    act(&mut state, &mut rng, ALICE, Action::Concede);
    assert_eq!(state.status, RoomStatus::Finished);
    assert_eq!(state.winner, Some(BOB));
    assert_eq!(state.turn, turn, "a finished game doesn't move the turn");
    assert_eq!(last_log(&state), "Alice conceded — Bob wins");
}

#[test]
fn chat_works_in_the_lobby_and_after_the_end_and_is_bounded() {
    let mut state = lobby(2);
    let mut rng = PlayRng::seeded(2);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Chat {
            text: "hi".to_string(),
        },
    );
    assert_eq!(state.version, 1);
    assert_eq!(last_log(&state), "hi");

    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::Chat {
                text: "   ".to_string()
            }
        ),
        ActionError::Invalid(_)
    ));
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::Chat {
                text: "x".repeat(MAX_CHAT + 1)
            }
        ),
        ActionError::Invalid(_)
    ));
    assert_eq!(
        fails(&mut state, &mut rng, 999, Action::Chat { text: "?".into() }),
        ActionError::NoSuchSeat
    );
}

#[test]
fn end_game_is_host_only_and_names_a_winner() {
    let (mut state, mut rng) = started(2);
    assert_eq!(
        fails(&mut state, &mut rng, BOB, Action::EndGame { winner: None }),
        ActionError::HostOnly
    );
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::EndGame { winner: Some(77) }
        ),
        ActionError::NoSuchSeat
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::EndGame { winner: Some(BOB) },
    );
    assert_eq!(state.status, RoomStatus::Finished);
    assert_eq!(state.winner, Some(BOB));
    assert_eq!(last_log(&state), "Alice ended the game — Bob wins");
}

#[test]
fn dice_and_coins_land_in_range_and_are_bounded() {
    let (mut state, mut rng) = started(2);
    for _ in 0..30 {
        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::Roll {
                sides: 20,
                count: None,
            },
        );
        let text = last_log(&state);
        let value: u32 = text
            .rsplit(' ')
            .next()
            .and_then(|v| v.parse().ok())
            .expect("a rolled value");
        assert!((1..=20).contains(&value), "{text}");
        assert!(text.starts_with("Alice rolled a d20: "));
    }
    for _ in 0..10 {
        act(&mut state, &mut rng, ALICE, Action::FlipCoin);
        let text = last_log(&state);
        assert!(text == "Alice flipped a coin: heads" || text == "Alice flipped a coin: tails");
    }
    for sides in [0, 1, 1001] {
        assert!(matches!(
            fails(
                &mut state,
                &mut rng,
                ALICE,
                Action::Roll { sides, count: None }
            ),
            ActionError::Invalid(_)
        ));
    }
}

// ---------- Peeks ----------

#[test]
fn look_top_answers_privately_without_leaking_into_the_log() {
    let (mut state, mut rng) = started(2);
    let top: Vec<CardId> = seat_of(&state, ALICE).library[0..3].to_vec();
    let names: Vec<String> = top
        .iter()
        .map(|id| card_of(&state, *id).def.name.clone())
        .collect();
    let out = act(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    let peek = out.peek.expect("a peek");
    assert_eq!(peek.kind, PeekKind::LookTop);
    assert_eq!(
        peek.cards.iter().map(|c| c.id).collect::<Vec<_>>(),
        top,
        "top first"
    );
    assert!(peek.cards.iter().all(|c| c.def.is_some()));
    assert_eq!(
        last_log(&state),
        "Alice looked at the top 3 cards of their library"
    );
    for name in names {
        assert!(!last_log(&state).contains(&name), "the log leaked {name}");
    }
    // The cards stayed put and nobody's view changed.
    assert_eq!(seat_of(&state, ALICE).library[0..3], top[..]);
    assert!(out.changes.cards.is_empty());
    assert!(matches!(
        fails(&mut state, &mut rng, ALICE, Action::LookTop { n: 0 }),
        ActionError::Invalid(_)
    ));
}

#[test]
fn search_library_peeks_the_whole_library_in_order() {
    let (mut state, mut rng) = started(2);
    let library = seat_of(&state, ALICE).library.clone();
    let out = act(&mut state, &mut rng, ALICE, Action::SearchLibrary);
    let peek = out.peek.expect("a peek");
    assert_eq!(peek.kind, PeekKind::SearchLibrary);
    assert_eq!(peek.cards.iter().map(|c| c.id).collect::<Vec<_>>(), library);
    assert_eq!(last_log(&state), "Alice searched their library");
}

// ---------- Views ----------

#[test]
fn a_snapshot_hides_libraries_and_other_hands() {
    let (state, _) = started(2);
    let mine = view::snapshot_for(&state, Some(ALICE));
    let alice = mine.seats.iter().find(|s| s.id == ALICE).unwrap();
    let bob = mine.seats.iter().find(|s| s.id == BOB).unwrap();

    assert_eq!(alice.hand.as_ref().unwrap().len(), 7, "my own hand is open");
    assert_eq!(alice.library_count, 13);
    assert_eq!(bob.hand.as_ref().unwrap().len(), 0, "their hand is closed");
    assert_eq!(bob.hand_count, 7);
    assert_eq!(bob.library_count, 13);

    // No library card, and none of Bob's hand, reaches me.
    for card in &mine.cards {
        assert_ne!(card.zone, Zone::Library);
        assert!(card.zone != Zone::Hand || card.owner == ALICE);
    }
    assert_eq!(mine.viewer_seat, Some(ALICE));
    assert_eq!(mine.cards.len(), 7 + 1 + 1, "my hand plus both commanders");

    let spectator = view::snapshot_for(&state, None);
    assert_eq!(spectator.viewer_seat, None);
    assert_eq!(
        spectator.cards.len(),
        2,
        "only the command zones are public"
    );
    for seat in &spectator.seats {
        assert!(seat.hand.as_ref().unwrap().is_empty());
    }
}

#[test]
fn a_revealed_hand_card_becomes_public() {
    let (mut state, mut rng) = started(2);
    let id = seat_of(&state, ALICE).hand[0];
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: id,
            revealed: true,
        },
    );
    let theirs = view::snapshot_for(&state, Some(BOB));
    let alice = theirs.seats.iter().find(|s| s.id == ALICE).unwrap();
    assert_eq!(alice.hand, Some(vec![id]));
    let seen = theirs.cards.iter().find(|c| c.id == id).expect("the card");
    assert!(seen.def.is_some());
    assert!(seen.revealed);
}

#[test]
fn a_face_down_permanent_hides_its_definition_from_everyone_else() {
    let (mut state, mut rng) = started(2);
    let id = seat_of(&state, ALICE).hand[0];
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(0.3),
            y: Some(0.3),
            face_down: Some(true),
            face: None,
        },
    );
    let id = landed(&out, id);
    let mine = view::card_view(card_of(&state, id), Some(ALICE)).expect("visible to me");
    assert!(mine.def.is_some());
    for viewer in [Some(BOB), None] {
        let theirs = view::card_view(card_of(&state, id), viewer).expect("visible as an id");
        assert!(theirs.def.is_none());
        assert!(theirs.face_down);
        assert_eq!(theirs.id, id);
    }
}

#[test]
fn a_face_down_permanent_blanks_its_face_and_stats_but_keeps_its_counters() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Counter {
            card: id,
            name: "+1/+1".to_string(),
            delta: 2,
        },
    );
    {
        let card = state.cards.get_mut(&id).expect("the card");
        card.def = double_faced("Delver");
        card.face_down = true;
        card.face_index = 1;
        card.power_toughness = Some("3/3".to_string());
    }

    let mine = view::card_view(card_of(&state, id), Some(ALICE)).expect("visible to me");
    assert_eq!(mine.face_index, 1);
    assert_eq!(mine.power_toughness.as_deref(), Some("3/3"));

    for viewer in [Some(BOB), None] {
        let theirs = view::card_view(card_of(&state, id), viewer).expect("visible as an id");
        assert!(theirs.def.is_none());
        assert!(theirs.face_down);
        assert_eq!(
            theirs.face_index, 0,
            "which face is up is part of what it is"
        );
        assert_eq!(theirs.power_toughness, None, "a printed 3/3 is a tell");
        assert_eq!(
            theirs.counters.get("+1/+1"),
            Some(&2),
            "counters sit on top of the card in paper"
        );
    }
}

#[test]
fn a_patch_sends_a_card_that_went_hidden_as_removed() {
    let (mut state, mut rng) = started(2);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    // Everyone can see it on the battlefield…
    let out = act(&mut state, &mut rng, ALICE, mv(id, Zone::Hand));
    let mine = view::patch_for(&state, &out.changes, Some(ALICE));
    let theirs = view::patch_for(&state, &out.changes, Some(BOB));
    assert!(mine.cards.iter().any(|c| c.id == id));
    assert!(!mine.removed.contains(&id));
    // …but once it is back in a hand, other seats must forget it.
    assert!(!theirs.cards.iter().any(|c| c.id == id));
    assert!(theirs.removed.contains(&id));
    assert_eq!(theirs.version, state.version);
    assert_eq!(theirs.status, state.status);
    assert_eq!(theirs.turn, state.turn);
}

#[test]
fn a_patch_carries_only_the_changed_seats_and_the_new_log() {
    let (mut state, mut rng) = started(3);
    let out = act(&mut state, &mut rng, BOB, Action::Life { delta: -2 });
    let patch = view::patch_for(&state, &out.changes, Some(ALICE));
    assert_eq!(patch.seats.len(), 1);
    assert_eq!(patch.seats[0].id, BOB);
    assert_eq!(patch.seats[0].life, 38);
    assert_eq!(patch.log.len(), 1);
    assert_eq!(patch.log[0].text, "Bob lost 2 life (38)");
    assert!(patch.cards.is_empty());
}

#[test]
fn a_removed_token_reaches_every_viewer_as_removed() {
    let (mut state, mut rng) = started(2);
    let made = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::CreateToken {
            name: "Beast".to_string(),
            card_id: None,
            type_line: None,
            power_toughness: Some("3/3".to_string()),
            colors: vec!["G".to_string()],
            x: Some(0.5),
            y: Some(0.5),
            count: 1,
        },
    );
    let id = *made.changes.cards.iter().next().unwrap();
    let out = act(&mut state, &mut rng, ALICE, mv(id, Zone::Exile));
    for viewer in [Some(ALICE), Some(BOB), None] {
        let patch = view::patch_for(&state, &out.changes, viewer);
        assert!(patch.removed.contains(&id));
        assert!(!patch.cards.iter().any(|c| c.id == id));
    }
}

#[test]
fn seat_snapshots_report_connection_from_the_socket_count() {
    let (mut state, _) = started(2);
    let changes = engine::set_connected(&mut state, ALICE, true, now()).expect("connect");
    assert_eq!(seat_of(&state, ALICE).connections, 1);
    assert_eq!(last_log(&state), "Alice connected");
    assert_eq!(state.log[changes.log_from..].len(), 1);
    let snap = view::snapshot_for(&state, Some(ALICE));
    assert!(snap.seats.iter().find(|s| s.id == ALICE).unwrap().connected);
    assert!(!snap.seats.iter().find(|s| s.id == BOB).unwrap().connected);

    // A second socket is not a second arrival, and the first to leave is not a departure.
    let logged = state.log.len();
    engine::set_connected(&mut state, ALICE, true, now()).expect("connect");
    engine::set_connected(&mut state, ALICE, false, now()).expect("disconnect");
    assert_eq!(state.log.len(), logged);
    engine::set_connected(&mut state, ALICE, false, now()).expect("disconnect");
    assert_eq!(last_log(&state), "Alice disconnected");
    assert_eq!(seat_of(&state, ALICE).connections, 0);
    // Saturating: one more close does not underflow.
    engine::set_connected(&mut state, ALICE, false, now()).expect("disconnect");
    assert_eq!(seat_of(&state, ALICE).connections, 0);
    assert_eq!(
        engine::set_connected(&mut state, 404, true, now()).expect_err("refused"),
        ActionError::NoSuchSeat
    );
}

// ---------- Version, log and serde ----------

#[test]
fn every_accepted_action_bumps_the_version_by_exactly_one() {
    let (mut state, mut rng) = started(2);
    let mut version = state.version;
    let id = seat_of(&state, ALICE).hand[0];
    let actions = vec![
        Action::Draw { n: 1 },
        Action::Shuffle,
        mv(id, Zone::Battlefield),
        Action::Tap {
            card: id,
            tapped: true,
        },
        Action::SetPosition {
            card: id,
            x: 0.2,
            y: 0.2,
        },
        Action::UntapAll,
        Action::Life { delta: -1 },
        Action::SetPhase { phase: Phase::End },
        Action::PassTurn,
        Action::FlipCoin,
        Action::Chat {
            text: "hello".to_string(),
        },
        Action::SearchLibrary,
    ];
    for action in actions {
        act(&mut state, &mut rng, ALICE, action);
        assert_eq!(state.version, version + 1);
        version = state.version;
    }
    // A refusal changes nothing.
    let _ = fails(&mut state, &mut rng, ALICE, Action::Draw { n: 0 });
    assert_eq!(state.version, version);
}

#[test]
fn the_log_is_capped_and_log_from_still_points_at_the_new_entry() {
    let (mut state, mut rng) = started(2);
    for i in 0..(MAX_LOG + 40) {
        let out = act(
            &mut state,
            &mut rng,
            ALICE,
            Action::Chat {
                text: format!("line {i}"),
            },
        );
        let fresh = &state.log[out.changes.log_from..];
        assert_eq!(fresh.len(), 1, "exactly the entry this action appended");
        assert_eq!(fresh[0].text, format!("line {i}"));
        assert!(state.log.len() <= MAX_LOG);
    }
    assert_eq!(state.log.len(), MAX_LOG);
    assert_eq!(
        state.log.last().unwrap().text,
        format!("line {}", MAX_LOG + 39)
    );
    // Log ids stay monotonic across the trim.
    let ids: Vec<u32> = state.log.iter().map(|e| e.id).collect();
    assert!(ids.windows(2).all(|w| w[1] > w[0]));
}

#[test]
fn a_snapshot_carries_only_the_tail_of_a_long_log() {
    let (mut state, mut rng) = started(2);
    for i in 0..150 {
        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::Chat {
                text: format!("line {i}"),
            },
        );
    }
    let snap = view::snapshot_for(&state, Some(ALICE));
    assert_eq!(snap.log.len(), super::types::SNAPSHOT_LOG);
    assert_eq!(snap.log.last().unwrap().text, "line 149");
}

#[test]
fn room_state_round_trips_through_serde() {
    let (mut state, mut rng) = started(3);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Counter {
            card: id,
            name: "+1/+1".to_string(),
            delta: 2,
        },
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::CommanderDamage {
            from_seat: CARA,
            delta: 5,
        },
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Chat {
            text: "glhf".to_string(),
        },
    );
    let json = serde_json::to_string(&state).expect("serialize");
    let back: RoomState = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(state, back);
}

#[test]
fn actions_are_refused_before_the_game_starts() {
    let mut state = lobby(2);
    let mut rng = PlayRng::seeded(5);
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, Action::Draw { n: 1 }),
        ActionError::NotPlaying
    );
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, Action::PassTurn),
        ActionError::NotPlaying
    );
    assert_eq!(state.version, 0);
    assert!(state.log.is_empty());
}

mod random;

// The batch actions and `redraw_hand` live beside this file (it is long enough), sharing its
// helpers as a child module.
#[path = "batch_tests.rs"]
mod batch_tests;
