//! The battlefield auto-layout ([`super::layout`]), driven through the reducer: a card that
//! arrives on a battlefield with no position is filed into its type's row, beside what is
//! there, and a face-down card never tells the table its type through where it lands.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use super::layout::{
    CARD_W, FIRST_X, NUDGE_Y, ROW_Y, Row, SLOTS, STEP_X, TAPPED_W, capacity, layers,
    row_of_type_line,
};
use crate::play::engine::{self, Outcome};
use crate::play::rng::PlayRng;
use crate::play::types::{
    Action, CardDef, CardFace, CardId, CardInstance, RoomState, SeatId, SeatState, Zone,
};

const ALICE: SeatId = 10;
const BOB: SeatId = 11;

fn now() -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(1_700_000_000, 0).expect("a valid timestamp")
}

fn def(name: &str, type_line: Option<&str>) -> CardDef {
    CardDef {
        card_id: Some(format!("ext-{name}")),
        game: "mtg".to_string(),
        name: name.to_string(),
        faces: vec![CardFace {
            name: name.to_string(),
            mana_cost: None,
            type_line: type_line.map(str::to_string),
            oracle_text: None,
            power: None,
            toughness: None,
            loyalty: None,
        }],
        back_image: false,
        has_image: true,
        colors: vec![],
        cmc: None,
        is_commander: false,
        is_token: false,
        is_companion: false,
        is_sideboard: false,
    }
}

/// A started two-seat game (a one-card deck each, drawn at once: every card a test needs it
/// puts in a hand itself).
fn started() -> (RoomState, PlayRng) {
    let seats: Vec<SeatState> = [(ALICE, "Alice"), (BOB, "Bob")]
        .into_iter()
        .enumerate()
        .map(|(i, (id, name))| {
            engine::new_seat_state(
                id,
                i as i32,
                name.to_string(),
                i == 0,
                vec![def("Filler", Some("Instant"))],
                None,
                40,
            )
        })
        .collect();
    let mut state = engine::new_room_state("commander", 40, seats);
    let mut rng = PlayRng::seeded(7);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    (state, rng)
}

/// Put a fresh card of this type into `seat`'s hand.
fn in_hand(state: &mut RoomState, seat: SeatId, name: &str, type_line: Option<&str>) -> CardId {
    let id = 1000 + state.cards.len() as CardId;
    state.cards.insert(
        id,
        CardInstance {
            id,
            def: def(name, type_line),
            owner: seat,
            controller: seat,
            zone: Zone::Hand,
            tapped: false,
            face_down: false,
            face_index: 0,
            revealed: false,
            shown_to: Vec::new(),
            counters: BTreeMap::new(),
            x: 0.5,
            y: 0.5,
            attached_to: None,
            power_toughness: None,
            visible_to: None,
            commander_casts: 0,
        },
    );
    let pos = state.seats.iter().position(|s| s.id == seat).unwrap();
    state.seats[pos].hand.push(id);
    id
}

fn act(state: &mut RoomState, rng: &mut PlayRng, actor: SeatId, action: Action) -> Outcome {
    engine::apply(state, actor, action, rng, now()).expect("action accepted")
}

fn to_battlefield(card: CardId, face_down: Option<bool>) -> Action {
    Action::MoveCard {
        card,
        zone: Zone::Battlefield,
        placement: None,
        x: None,
        y: None,
        face_down,
        face: None,
    }
}

/// Play a fresh card of this type from `seat`'s hand with no position; answer its id.
fn play(
    state: &mut RoomState,
    rng: &mut PlayRng,
    seat: SeatId,
    name: &str,
    type_line: &str,
) -> CardId {
    let id = in_hand(state, seat, name, Some(type_line));
    act(state, rng, seat, to_battlefield(id, None));
    id
}

/// The id a moved card ended under: a card that went face down out of a hand or a library is
/// re-minted (recorded in `reminted`, the new id the only changed card).
fn landed(out: &Outcome, old: CardId) -> CardId {
    out.changes
        .reminted
        .iter()
        .find(|r| r.old == old)
        .map_or(old, |r| r.new)
}

fn at(state: &RoomState, id: CardId) -> (f32, f32) {
    let card = &state.cards[&id];
    (card.x, card.y)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn token(type_line: Option<&str>, count: u32, x: Option<f32>, y: Option<f32>) -> Action {
    Action::CreateToken {
        name: "Token".to_string(),
        card_id: None,
        type_line: type_line.map(str::to_string),
        power_toughness: None,
        colors: vec![],
        x,
        y,
        count,
    }
}

#[test]
fn the_type_line_picks_the_row_by_priority() {
    let cases = [
        (Some("Creature — Elf Druid"), Row::Creatures),
        (Some("Legendary Artifact Creature — Golem"), Row::Creatures),
        (Some("Land Creature — Forest Dryad"), Row::Creatures),
        (Some("Token Creature — Soldier"), Row::Creatures),
        (Some("Basic Land — Forest"), Row::Lands),
        (Some("Artifact Land"), Row::Lands),
        (Some("Land"), Row::Lands),
        (Some("Artifact — Equipment"), Row::Artifacts),
        (Some("Token Artifact - Treasure"), Row::Artifacts),
        (Some("Enchantment Artifact"), Row::Artifacts),
        (Some("Enchantment — Aura"), Row::Other),
        (Some("Legendary Planeswalker — Jace"), Row::Other),
        (Some("Battle — Siege"), Row::Other),
        (Some("Kindred Instant — Elf"), Row::Other),
        (Some("ARTIFACT"), Row::Artifacts),
        // A subtype is not a type: only the words before the dash count.
        (Some("Enchantment — Creature Land"), Row::Other),
        (
            Some("Creature — Human // Creature — Werewolf"),
            Row::Creatures,
        ),
        // Whole words only.
        (Some("Landscape Artifactory"), Row::Other),
        (Some(""), Row::Other),
        (None, Row::Other),
    ];
    for (line, row) in cases {
        assert_eq!(row_of_type_line(line), row, "{line:?}");
    }
}

#[test]
fn different_types_land_in_their_own_rows() {
    let (mut state, mut rng) = started();
    let creature = play(&mut state, &mut rng, ALICE, "Bear", "Creature — Bear");
    let other = play(&mut state, &mut rng, ALICE, "Aura", "Enchantment — Aura");
    let artifact = play(&mut state, &mut rng, ALICE, "Rock", "Artifact");
    let land = play(&mut state, &mut rng, ALICE, "Forest", "Basic Land — Forest");
    let unknown = in_hand(&mut state, ALICE, "Mystery", None);
    act(&mut state, &mut rng, ALICE, to_battlefield(unknown, None));

    assert_eq!(at(&state, creature), (FIRST_X, ROW_Y[0]));
    assert_eq!(at(&state, other), (FIRST_X, ROW_Y[1]));
    assert_eq!(at(&state, artifact), (FIRST_X, ROW_Y[2]));
    assert_eq!(at(&state, land), (FIRST_X, ROW_Y[3]));
    // No type line is the "everything else" row, beside the enchantment.
    let (x, y) = at(&state, unknown);
    assert!(close(x, FIRST_X + STEP_X) && close(y, ROW_Y[1]), "{x},{y}");
    // Rows run front (creatures, top) to back (lands, beside the hand).
    assert!(ROW_Y.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn successive_plays_of_a_type_sit_side_by_side() {
    let (mut state, mut rng) = started();
    let lands: Vec<CardId> = (0..SLOTS)
        .map(|n| play(&mut state, &mut rng, ALICE, &format!("Land {n}"), "Land"))
        .collect();
    for (n, id) in lands.iter().enumerate() {
        let (x, y) = at(&state, *id);
        assert!(close(x, FIRST_X + STEP_X * n as f32), "slot {n}: {x}");
        assert!(close(y, ROW_Y[3]));
    }
}

#[test]
fn neighbouring_tapped_cards_never_overlap_and_stay_on_the_board() {
    // The constants are pinned at compile time (`layout.rs`); here, the slots actual plays
    // get: a full row, every card tapped, is a pitch at least a tapped card wide apart and
    // keeps every tapped card's whole width on the board.
    let (mut state, mut rng) = started();
    let ids: Vec<CardId> = (0..SLOTS)
        .map(|n| play(&mut state, &mut rng, ALICE, &format!("L{n}"), "Land"))
        .collect();
    for id in &ids {
        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::Tap {
                card: *id,
                tapped: true,
            },
        );
    }
    let xs: Vec<f32> = ids.iter().map(|id| at(&state, *id).0).collect();
    for pair in xs.windows(2) {
        assert!(pair[1] - pair[0] >= TAPPED_W - 1e-4, "{xs:?}");
        assert!(pair[1] - pair[0] > CARD_W, "{xs:?}");
    }
    assert!(xs[0] - TAPPED_W / 2.0 >= 0.0, "{xs:?}");
    assert!(xs[SLOTS - 1] + TAPPED_W / 2.0 <= 1.0, "{xs:?}");
}

#[test]
fn a_slot_taken_by_a_dragged_card_is_skipped_and_a_freed_one_reused() {
    let (mut state, mut rng) = started();
    // A card dragged onto the creature row's first slot (whatever it is) takes that slot.
    let dragged = in_hand(&mut state, ALICE, "Rock", Some("Artifact"));
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: dragged,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(FIRST_X + 0.01),
            y: Some(ROW_Y[0] - 0.02),
            face_down: None,
            face: None,
        },
    );
    let first = play(&mut state, &mut rng, ALICE, "Bear", "Creature — Bear");
    assert!(close(at(&state, first).0, FIRST_X + STEP_X));
    let second = play(&mut state, &mut rng, ALICE, "Wolf", "Creature — Wolf");
    assert!(close(at(&state, second).0, FIRST_X + 2.0 * STEP_X));

    // The dragged card leaves: its slot is the first free one again.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: dragged,
            zone: Zone::Graveyard,
            placement: None,
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    let third = play(&mut state, &mut rng, ALICE, "Elk", "Creature — Elk");
    assert_eq!(at(&state, third), (FIRST_X, ROW_Y[0]));
    // And a card that left the middle of a row leaves its own gap to refill.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: first,
            zone: Zone::Hand,
            placement: None,
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    let fourth = play(&mut state, &mut rng, ALICE, "Ox", "Creature — Ox");
    assert!(close(at(&state, fourth).0, FIRST_X + STEP_X));
}

#[test]
fn only_this_seats_cards_take_its_slots() {
    let (mut state, mut rng) = started();
    // Bob's land sits at the very spot Alice's first land slot is — on his own board.
    play(&mut state, &mut rng, BOB, "Bob's Forest", "Land");
    let mine = play(&mut state, &mut rng, ALICE, "Forest", "Land");
    assert_eq!(at(&state, mine), (FIRST_X, ROW_Y[3]));
}

const ROWS: [(Row, &str); 4] = [
    (Row::Creatures, "Creature"),
    (Row::Other, "Enchantment"),
    (Row::Artifacts, "Artifact"),
    (Row::Lands, "Land"),
];

/// Two spots a card would visibly sit on top of each other at: same column (well under a
/// quarter step across) and less than one nudge apart vertically.
fn nearly_coincide(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < STEP_X / 4.0 && (a.1 - b.1).abs() < NUDGE_Y * 0.75
}

#[test]
fn every_full_row_overflows_deterministically_toward_the_middle_and_in_bounds() {
    for (row, type_line) in ROWS {
        let cap = capacity(row);
        let run = || {
            let (mut state, mut rng) = started();
            let ids: Vec<CardId> = (0..cap + 5)
                .map(|n| play(&mut state, &mut rng, ALICE, &format!("C{n}"), type_line))
                .collect();
            ids.iter().map(|id| at(&state, *id)).collect::<Vec<_>>()
        };
        let spots = run();
        assert_eq!(spots, run(), "{row:?}: the same plays lay out the same way");
        let base = ROW_Y[row as usize];
        let toward_middle = if base < 0.5 { 1.0 } else { -1.0 };
        for (x, y) in &spots {
            // Centres stay where a tapped card's half-width fits across…
            assert!(
                *x - TAPPED_W / 2.0 >= 0.0 && *x + TAPPED_W / 2.0 <= 1.0,
                "{row:?} x {x}"
            );
            // …and within the row's own cascade, on the middle's side of it.
            let off = (y - base) * toward_middle;
            assert!(
                (-1e-4..=NUDGE_Y * (layers(row) - 1) as f32 + 1e-4).contains(&off),
                "{row:?} y {y}"
            );
        }
        // Until every layer is taken, no two cards nearly coincide.
        for (i, a) in spots[..cap].iter().enumerate() {
            for b in &spots[..i] {
                assert!(!nearly_coincide(*a, *b), "{row:?}: {a:?} on {b:?}");
            }
        }
        // The first overflow is half a step across, one nudge toward the middle.
        let overflow = spots[SLOTS];
        assert!(
            close(overflow.0, FIRST_X + STEP_X / 2.0),
            "{row:?} {overflow:?}"
        );
        assert!(
            close(overflow.1, base + toward_middle * NUDGE_Y),
            "{row:?} {overflow:?}"
        );
        // Past that, cards still land on the layout's own candidates, spread over them.
        assert!(spots[cap..].iter().all(|s| spots[..cap].contains(s)));
        let extra: std::collections::BTreeSet<(u32, u32)> = spots[cap..]
            .iter()
            .map(|(x, y)| (x.to_bits(), y.to_bits()))
            .collect();
        assert_eq!(
            extra.len(),
            5,
            "{row:?}: the exhausted fallback spreads, not piles"
        );
    }
}

#[test]
fn neighbouring_rows_overflowing_together_never_stack_two_cards() {
    // All four rows filled to capacity, interleaved: the two middle rows cascade toward each
    // other, and no card of one may land (almost) on a card of the other.
    let (mut state, mut rng) = started();
    let most = ROWS.iter().map(|(row, _)| capacity(*row)).max().unwrap();
    let mut placed: Vec<(Row, (f32, f32))> = Vec::new();
    for n in 0..most {
        for (row, type_line) in ROWS {
            if n < capacity(row) {
                let id = play(
                    &mut state,
                    &mut rng,
                    ALICE,
                    &format!("{type_line} {n}"),
                    type_line,
                );
                placed.push((row, at(&state, id)));
            }
        }
    }
    for (i, (row_a, a)) in placed.iter().enumerate() {
        for (row_b, b) in &placed[..i] {
            assert!(
                !nearly_coincide(*a, *b),
                "{row_a:?} {a:?} on {row_b:?} {b:?}"
            );
        }
    }
    // And each row still holds its own cards on its own side of the gap.
    for (row, (_, y)) in &placed {
        let base = ROW_Y[*row as usize];
        assert!((y - base).abs() <= NUDGE_Y * 3.0 + 1e-4, "{row:?} {y}");
    }
}

#[test]
fn a_freed_front_row_slot_is_refilled_after_the_row_overflowed() {
    // Into layer 2 (the grid again, two nudges off the row): those cards share the front
    // slots' columns but must not block them.
    let (mut state, mut rng) = started();
    let ids: Vec<CardId> = (0..SLOTS + (SLOTS - 1) + 2)
        .map(|n| play(&mut state, &mut rng, ALICE, &format!("C{n}"), "Creature"))
        .collect();
    assert!(close(
        at(&state, ids[SLOTS * 2 - 1]).1,
        ROW_Y[0] + 2.0 * NUDGE_Y
    ));
    // Slot 3 of the row leaves; the next creature takes exactly it.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: ids[3],
            zone: Zone::Graveyard,
            placement: None,
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    let next = play(&mut state, &mut rng, ALICE, "Refill", "Creature");
    let (x, y) = at(&state, next);
    assert!(
        close(x, FIRST_X + 3.0 * STEP_X) && close(y, ROW_Y[0]),
        "{x},{y}"
    );
}

#[test]
fn a_slot_freed_mid_row_is_taken_after_an_overflow_too() {
    // SLOTS + 3 lands (three into the first overflow layer), free slot 3, play one more.
    let (mut state, mut rng) = started();
    let ids: Vec<CardId> = (0..SLOTS + 3)
        .map(|n| play(&mut state, &mut rng, ALICE, &format!("L{n}"), "Land"))
        .collect();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: ids[3],
            zone: Zone::Hand,
            placement: None,
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    let next = play(&mut state, &mut rng, ALICE, "Refill", "Land");
    assert_eq!(at(&state, next), at_slot(3, ROW_Y[3]));
}

fn at_slot(n: usize, y: f32) -> (f32, f32) {
    (FIRST_X + STEP_X * n as f32, y)
}

#[test]
fn face_down_takes_the_creature_row_whatever_the_card_is() {
    // Filing a face-down card by its real type would tell every viewer what it is.
    let (mut state, mut rng) = started();
    for (name, type_line) in [
        ("Forest", "Basic Land — Forest"),
        ("Rock", "Artifact"),
        ("Aura", "Enchantment — Aura"),
        ("Morph", "Creature — Beast"),
    ] {
        let id = in_hand(&mut state, ALICE, name, Some(type_line));
        let out = act(&mut state, &mut rng, ALICE, to_battlefield(id, Some(true)));
        let id = landed(&out, id);
        assert!(state.cards[&id].face_down);
        assert!(
            close(at(&state, id).1, ROW_Y[0]),
            "{name} left the creature row"
        );
    }
    // And they line up there side by side, like any creature.
    let xs: Vec<f32> = state.seats[0]
        .battlefield
        .iter()
        .map(|id| state.cards[id].x)
        .collect();
    for (n, x) in xs.iter().enumerate() {
        assert!(close(*x, FIRST_X + STEP_X * n as f32), "{xs:?}");
    }
}

#[test]
fn face_down_from_the_library_takes_the_creature_row_too() {
    let (mut state, mut rng) = started();
    let id = in_hand(&mut state, ALICE, "Forest", Some("Land"));
    // Into the library, then shown by a look, then out face down.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Library,
            placement: None,
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 1 });
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveLibraryCard {
            card: id,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
        },
    );
    let id = landed(&out, id);
    assert_eq!(at(&state, id), (FIRST_X, ROW_Y[0]));
}

#[test]
fn an_explicit_position_is_honoured_unchanged() {
    let (mut state, mut rng) = started();
    let id = in_hand(&mut state, ALICE, "Forest", Some("Land"));
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(0.33),
            y: Some(0.44),
            face_down: None,
            face: None,
        },
    );
    assert_eq!(at(&state, id), (0.33, 0.44));
    // One coordinate given keeps today's centre for the other.
    let other = in_hand(&mut state, ALICE, "Island", Some("Land"));
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: other,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(0.2),
            y: None,
            face_down: None,
            face: None,
        },
    );
    assert_eq!(at(&state, other), (0.2, 0.5));
    // Tokens at a position keep the small cascade from it.
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        token(Some("Land"), 2, Some(0.6), Some(0.3)),
    );
    let mut xs: Vec<f32> = out
        .changes
        .cards
        .iter()
        .map(|id| state.cards[id].x)
        .collect();
    xs.sort_by(f32::total_cmp);
    assert!(close(xs[0], 0.6) && close(xs[1], 0.62), "{xs:?}");
}

#[test]
fn tokens_without_a_position_each_take_their_own_slot() {
    let (mut state, mut rng) = started();
    let land = play(&mut state, &mut rng, ALICE, "Forest", "Land");
    let before = state.version;
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        token(Some("Token Artifact — Treasure"), 5, None, None),
    );
    assert_eq!(state.version, before + 1, "one action, one version");
    assert_eq!(out.changes.cards.len(), 5);
    let mut spots: Vec<(f32, f32)> = out.changes.cards.iter().map(|id| at(&state, *id)).collect();
    spots.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (n, (x, y)) in spots.iter().enumerate() {
        assert!(close(*x, FIRST_X + STEP_X * n as f32), "{spots:?}");
        assert!(close(*y, ROW_Y[2]), "treasures are artifacts: {spots:?}");
    }
    assert_eq!(at(&state, land), (FIRST_X, ROW_Y[3]));
    // An untyped token is "everything else".
    let out = act(&mut state, &mut rng, ALICE, token(None, 1, None, None));
    let id = *out.changes.cards.iter().next().unwrap();
    assert_eq!(at(&state, id), (FIRST_X, ROW_Y[1]));
}

#[test]
fn take_control_without_a_position_joins_its_row() {
    let (mut state, mut rng) = started();
    play(&mut state, &mut rng, ALICE, "My Bear", "Creature — Bear");
    // Bob's creature sits in *his* first slot; taken, it goes to Alice's next free one.
    let theirs = play(&mut state, &mut rng, BOB, "Their Bear", "Creature — Bear");
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: theirs,
            x: None,
            y: None,
        },
    );
    let (x, y) = at(&state, theirs);
    assert!(close(x, FIRST_X + STEP_X) && close(y, ROW_Y[0]), "{x},{y}");
    assert_eq!(state.cards[&theirs].controller, ALICE);
    // A position given is honoured.
    let land = play(&mut state, &mut rng, BOB, "Their Land", "Land");
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: land,
            x: Some(0.9),
            y: Some(0.1),
        },
    );
    assert_eq!(at(&state, land), (0.9, 0.1));
}

#[test]
fn take_control_of_a_face_down_card_takes_the_creature_row() {
    let (mut state, mut rng) = started();
    let hidden = in_hand(&mut state, BOB, "Forest", Some("Land"));
    let out = act(
        &mut state,
        &mut rng,
        BOB,
        to_battlefield(hidden, Some(true)),
    );
    let hidden = landed(&out, hidden);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: hidden,
            x: None,
            y: None,
        },
    );
    assert_eq!(at(&state, hidden), (FIRST_X, ROW_Y[0]));
}

#[test]
fn attached_cards_take_no_slot() {
    let (mut state, mut rng) = started();
    let bear = play(&mut state, &mut rng, ALICE, "Bear", "Creature — Bear");
    // An aura dragged onto the creature row's second slot, then attached to the bear: it
    // renders at the bear now, so the spot it was dropped on is free.
    let aura = in_hand(&mut state, ALICE, "Aura", Some("Enchantment — Aura"));
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: aura,
            zone: Zone::Battlefield,
            placement: None,
            x: Some(FIRST_X + STEP_X),
            y: Some(ROW_Y[0]),
            face_down: None,
            face: None,
        },
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Attach {
            card: aura,
            to: Some(bear),
        },
    );
    let next = play(&mut state, &mut rng, ALICE, "Wolf", "Creature — Wolf");
    assert!(close(at(&state, next).0, FIRST_X + STEP_X));
}

#[test]
fn an_auto_placed_play_is_still_one_version_and_one_log_line() {
    let (mut state, mut rng) = started();
    let id = in_hand(&mut state, ALICE, "Forest", Some("Land"));
    let (version, log) = (state.version, state.log.len());
    let out = act(&mut state, &mut rng, ALICE, to_battlefield(id, None));
    assert_eq!(state.version, version + 1);
    assert_eq!(state.log.len(), log + 1);
    assert_eq!(
        state.log.last().unwrap().text,
        "Alice moved Forest to the battlefield"
    );
    assert!(out.changes.cards.contains(&id));
}

#[test]
fn take_control_and_create_token_read_without_a_position() {
    // The wire stays backward compatible: a number still reads, and no field at all is None.
    let taken: Action =
        serde_json::from_value(serde_json::json!({ "type": "take_control", "card": 5 }))
            .expect("take_control without x/y");
    assert_eq!(
        taken,
        Action::TakeControl {
            card: 5,
            x: None,
            y: None
        }
    );
    let taken: Action = serde_json::from_value(
        serde_json::json!({ "type": "take_control", "card": 5, "x": 0.25, "y": 0.5 }),
    )
    .expect("take_control with x/y");
    assert_eq!(
        taken,
        Action::TakeControl {
            card: 5,
            x: Some(0.25),
            y: Some(0.5)
        }
    );
    let made: Action = serde_json::from_value(serde_json::json!({
        "type": "create_token", "name": "Treasure", "card_id": null, "type_line": null,
        "power_toughness": null, "colors": [], "count": 2
    }))
    .expect("create_token without x/y");
    assert!(matches!(
        made,
        Action::CreateToken {
            x: None,
            y: None,
            count: 2,
            ..
        }
    ));
    let made: Action = serde_json::from_value(serde_json::json!({
        "type": "create_token", "name": "Treasure", "card_id": null, "type_line": null,
        "power_toughness": null, "colors": [], "x": 0.5, "y": 0.65, "count": 1
    }))
    .expect("create_token with x/y");
    assert!(matches!(
        made,
        Action::CreateToken {
            x: Some(_),
            y: Some(_),
            ..
        }
    ));
}

#[test]
fn one_coordinate_alone_keeps_the_middle_for_the_other_and_never_auto_places() {
    let (mut state, mut rng) = started();
    let theirs = play(&mut state, &mut rng, BOB, "Their Bear", "Creature — Bear");
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: theirs,
            x: Some(0.3),
            y: None,
        },
    );
    assert_eq!(at(&state, theirs), (0.3, 0.5));
    let other = play(&mut state, &mut rng, BOB, "Their Wolf", "Creature — Wolf");
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: other,
            x: None,
            y: Some(0.2),
        },
    );
    assert_eq!(at(&state, other), (0.5, 0.2));
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        token(Some("Land"), 1, None, Some(0.7)),
    );
    let id = *out.changes.cards.iter().next().unwrap();
    assert_eq!(at(&state, id), (0.5, 0.7));
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        token(Some("Land"), 1, Some(0.4), None),
    );
    let id = *out.changes.cards.iter().next().unwrap();
    assert_eq!(at(&state, id), (0.4, 0.5));
}

#[test]
fn take_control_files_by_the_face_the_table_sees() {
    // An enchantment that transformed into a creature (face 1 up) is taken as a creature.
    let (mut state, mut rng) = started();
    let id = in_hand(&mut state, BOB, "Saga", Some("Enchantment — Saga"));
    if let Some(card) = state.cards.get_mut(&id) {
        card.def.faces.push(CardFace {
            name: "Saga Beast".to_string(),
            mana_cost: None,
            type_line: Some("Enchantment Creature — Beast".to_string()),
            oracle_text: None,
            power: None,
            toughness: None,
            loyalty: None,
        });
        card.def.back_image = true;
    }
    act(&mut state, &mut rng, BOB, to_battlefield(id, None));
    assert!(
        close(at(&state, id).1, ROW_Y[1]),
        "the front is an enchantment"
    );
    act(&mut state, &mut rng, BOB, Action::ToggleFace { card: id });
    assert_eq!(state.cards[&id].face_index, 1);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: id,
            x: None,
            y: None,
        },
    );
    assert_eq!(at(&state, id), (FIRST_X, ROW_Y[0]));
}

#[test]
fn a_position_less_move_within_the_battlefield_face_down_goes_to_the_creature_row() {
    let (mut state, mut rng) = started();
    let land = play(&mut state, &mut rng, ALICE, "Forest", "Land");
    assert_eq!(at(&state, land), (FIRST_X, ROW_Y[3]));
    act(
        &mut state,
        &mut rng,
        ALICE,
        to_battlefield(land, Some(true)),
    );
    assert!(state.cards[&land].face_down);
    assert_eq!(at(&state, land), (FIRST_X, ROW_Y[0]));
}
