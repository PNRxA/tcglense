//! The library operations that need no look — `move_from_library`, `reveal_top`,
//! `keep_top_revealed` — and the `from_top` placement, tested as **sequences** and from
//! **every** viewer's side (the owner, another seat, a spectator), through the snapshot *and*
//! the patch each would receive. A single action can look right while the flow around it is
//! broken (the last bug in this area was a peek that a later step quietly invalidated), so
//! each scenario walks several steps and checks, at every step, the one-version-one-line rule
//! and that a refusal leaves the state exactly as it was.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use super::engine::{self, ActionError, Changes, Outcome};
use super::rng::PlayRng;
use super::types::{
    Action, CardDef, CardFace, CardId, CardView, LibraryEnd, Patch, Placement, RoomState, SeatId,
    SeatSnapshot, SeatState, Snapshot, Zone,
};
use super::view;

const ALICE: SeatId = 10;
const BOB: SeatId = 11;
/// The owner, another seat, a spectator.
const VIEWERS: [Option<SeatId>; 3] = [Some(ALICE), Some(BOB), None];
/// `engine::layout`'s creature row (`ROW_Y[0]`) and artifact row (`ROW_Y[2]`).
const CREATURE_ROW_Y: f32 = 0.15;
const ARTIFACT_ROW_Y: f32 = 0.61;

fn now() -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(1_700_000_000, 0).expect("a valid timestamp")
}

fn card_def(name: &str) -> CardDef {
    CardDef {
        card_id: Some(format!("ext-{name}")),
        game: "mtg".to_string(),
        name: name.to_string(),
        faces: vec![CardFace {
            name: name.to_string(),
            mana_cost: Some("{1}".to_string()),
            type_line: Some("Artifact".to_string()),
            oracle_text: None,
            power: None,
            toughness: None,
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

/// Two seats, 20 cards each: 7 in hand, 13 in the library. Alice is active.
fn started() -> (RoomState, PlayRng) {
    let seats = (0..2)
        .map(|i| {
            engine::new_seat_state(
                10 + i as SeatId,
                i as i32,
                ["Alice", "Bob"][i].to_string(),
                i == 0,
                (0..20)
                    .map(|n| card_def(&format!("Card {i}-{n}")))
                    .collect(),
                None,
                20,
            )
        })
        .collect();
    let mut state = engine::new_room_state("constructed", 20, seats);
    let mut rng = PlayRng::seeded(11);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    state.turn.active_seat = Some(ALICE);
    (state, rng)
}

fn seat(state: &RoomState, id: SeatId) -> &SeatState {
    state.seats.iter().find(|s| s.id == id).expect("seat")
}

fn library(state: &RoomState, id: SeatId) -> Vec<CardId> {
    seat(state, id).library.clone()
}

fn name(state: &RoomState, id: CardId) -> String {
    state.cards[&id].def.name.clone()
}

fn last_log(state: &RoomState) -> String {
    state.log.last().expect("a log line").text.clone()
}

/// Apply an action that must succeed, holding it to the socket's ordering contract: the
/// version bumps by exactly one, exactly one log line is appended, and `log_from` points at it.
fn step(state: &mut RoomState, rng: &mut PlayRng, actor: SeatId, action: Action) -> Outcome {
    let version = state.version;
    let next_log = state.next_log_id;
    let outcome = engine::apply(state, actor, action.clone(), rng, now())
        .unwrap_or_else(|err| panic!("{action:?} refused: {err}"));
    assert_eq!(state.version, version + 1, "{action:?}: one version");
    assert_eq!(state.next_log_id, next_log + 1, "{action:?}: one log line");
    assert_eq!(outcome.changes.log_from, state.log.len() - 1);
    outcome
}

/// Apply an action that must be refused, and prove it changed nothing at all.
fn refuse(state: &mut RoomState, rng: &mut PlayRng, actor: SeatId, action: Action) -> ActionError {
    let before = state.clone();
    let err =
        engine::apply(state, actor, action.clone(), rng, now()).expect_err("the action is refused");
    assert_eq!(before, *state, "{action:?} refused but changed the state");
    err
}

fn from_library(n: u32, zone: Zone, from: Option<LibraryEnd>, face_down: Option<bool>) -> Action {
    Action::MoveFromLibrary {
        n,
        zone,
        from,
        face_down,
    }
}

fn move_library(card: CardId, zone: Zone, placement: Option<Placement>) -> Action {
    Action::MoveLibraryCard {
        card,
        zone,
        placement,
        x: None,
        y: None,
        face_down: None,
    }
}

fn move_card(card: CardId, zone: Zone, placement: Option<Placement>) -> Action {
    Action::MoveCard {
        card,
        zone,
        placement,
        x: None,
        y: None,
        face_down: None,
        face: None,
    }
}

/// What every viewer sees of `owner`'s library through a fresh snapshot: the same
/// `library_top` for all three, and as cards exactly those — whole, `zone: library`,
/// `revealed` — and no other card of that library. Answers the (common) `library_top`.
fn shown_everywhere(state: &RoomState, owner: SeatId) -> Vec<CardId> {
    let mut common: Option<Vec<CardId>> = None;
    for viewer in VIEWERS {
        let snapshot = view::snapshot_for(state, viewer);
        let seat = snapshot.seats.iter().find(|s| s.id == owner).unwrap();
        let mut cards: Vec<&CardView> = snapshot
            .cards
            .iter()
            .filter(|c| c.zone == Zone::Library && c.owner == owner)
            .collect();
        cards.sort_by_key(|c| seat.library_top.iter().position(|id| *id == c.id));
        let ids: Vec<CardId> = cards.iter().map(|c| c.id).collect();
        assert_eq!(
            ids, seat.library_top,
            "viewer {viewer:?}: cards = library_top"
        );
        for card in cards {
            assert!(card.revealed, "viewer {viewer:?}: {} revealed", card.id);
            assert!(card.def.is_some(), "viewer {viewer:?}: {} whole", card.id);
        }
        match &common {
            None => common = Some(seat.library_top.clone()),
            Some(top) => assert_eq!(top, &seat.library_top, "viewer {viewer:?}: same top"),
        }
    }
    let top = common.unwrap();
    assert_eq!(top, view::shown_top(seat(state, owner)));
    top
}

/// The patch `changes` produces for every viewer: `owner`'s seat rides it with the current
/// `library_top`; each id in `now_shown` arrives as a whole revealed library card; each id in
/// `gone` is in `removed` (and not in `cards`). No library card outside the shown top is sent.
fn patch_says(
    state: &RoomState,
    changes: &Changes,
    owner: SeatId,
    now_shown: &[CardId],
    gone: &[CardId],
) {
    let top = view::shown_top(seat(state, owner));
    for viewer in VIEWERS {
        let patch = view::patch_for(state, changes, viewer);
        let seat = patch
            .seats
            .iter()
            .find(|s| s.id == owner)
            .unwrap_or_else(|| panic!("viewer {viewer:?}: the seat rides the patch"));
        assert_eq!(seat.library_top, top, "viewer {viewer:?}");
        for id in now_shown {
            let card = patch
                .cards
                .iter()
                .find(|c| c.id == *id)
                .unwrap_or_else(|| panic!("viewer {viewer:?}: {id} is sent"));
            assert_eq!(card.zone, Zone::Library);
            assert!(
                card.revealed && card.def.is_some(),
                "viewer {viewer:?}: {id}"
            );
        }
        for id in gone {
            assert!(
                patch.removed.contains(id),
                "viewer {viewer:?}: {id} removed"
            );
            assert!(patch.cards.iter().all(|c| c.id != *id), "viewer {viewer:?}");
        }
        for card in patch.cards.iter().filter(|c| c.zone == Zone::Library) {
            assert!(
                top.contains(&card.id),
                "viewer {viewer:?}: {} leaked",
                card.id
            );
        }
    }
}

// ---------- move_from_library ----------

#[test]
fn look_then_mill_one_then_reorder_the_rest() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    let (a, b, c) = (lib[0], lib[1], lib[2]);
    step(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });

    let milled = step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(1, Zone::Graveyard, None, None),
    );
    assert!(
        milled.peek.is_none(),
        "a no-look move answers nothing privately"
    );
    assert_eq!(seat(&state, ALICE).graveyard, vec![a]);
    assert_eq!(
        seat(&state, ALICE).peeked,
        vec![b, c],
        "the rest of the peek survives"
    );
    assert_eq!(
        last_log(&state),
        format!(
            "Alice put the top card of their library into their graveyard: {}",
            name(&state, a)
        )
    );
    // Everyone sees the milled card in the graveyard, in the patch and the snapshot alike.
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, &milled.changes, viewer);
        let card = patch.cards.iter().find(|v| v.id == a).expect("milled card");
        assert_eq!(card.zone, Zone::Graveyard);
        assert!(card.def.is_some());
        let snapshot = view::snapshot_for(&state, viewer);
        assert!(snapshot.cards.iter().any(|v| v.id == a && v.def.is_some()));
    }

    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::ReorderTop { cards: vec![c, b] },
    );
    assert_eq!(library(&state, ALICE)[..2], [c, b]);

    // The milled card is not a library card any more; a card never shown is still unknown.
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            ALICE,
            move_library(a, Zone::Hand, None)
        ),
        ActionError::WrongZone
    );
    let unseen = library(&state, ALICE)[2];
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            ALICE,
            move_library(unseen, Zone::Hand, None)
        ),
        ActionError::NoSuchCard
    );
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
}

#[test]
fn milling_from_the_top_lands_deepest_first_and_names_the_cards() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(3, Zone::Graveyard, Some(LibraryEnd::Top), None),
    );
    // Milled one at a time: the third card down ends up on top of the graveyard.
    assert_eq!(seat(&state, ALICE).graveyard, vec![lib[2], lib[1], lib[0]]);
    assert_eq!(library(&state, ALICE), lib[3..].to_vec());
    assert_eq!(
        last_log(&state),
        format!(
            "Alice put the top 3 cards of their library into their graveyard: {}, {}, {}",
            name(&state, lib[0]),
            name(&state, lib[1]),
            name(&state, lib[2])
        )
    );
    assert!(out.changes.seats.contains(&ALICE));
    assert!(seat(&state, ALICE).peeked.is_empty(), "no peek is produced");
}

#[test]
fn the_bottom_end_leaves_bottom_first_into_exile_and_the_hand() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    let (last, second_last) = (lib[lib.len() - 1], lib[lib.len() - 2]);
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(2, Zone::Exile, Some(LibraryEnd::Bottom), None),
    );
    assert_eq!(seat(&state, ALICE).exile, vec![second_last, last]);
    assert_eq!(
        last_log(&state),
        format!(
            "Alice exiled the bottom 2 cards of their library: {}, {}",
            name(&state, last),
            name(&state, second_last)
        )
    );

    // Into the hand: a count only, the card hidden from everyone but its owner.
    let bottom = *library(&state, ALICE).last().unwrap();
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(1, Zone::Hand, Some(LibraryEnd::Bottom), None),
    );
    assert_eq!(seat(&state, ALICE).hand.last(), Some(&bottom));
    let line = last_log(&state);
    assert_eq!(
        line,
        "Alice put the bottom card of their library into their hand"
    );
    assert!(!line.contains(&name(&state, bottom)));
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, &out.changes, viewer);
        if viewer == Some(ALICE) {
            assert!(
                patch
                    .cards
                    .iter()
                    .any(|c| c.id == bottom && c.def.is_some())
            );
        } else {
            assert!(patch.removed.contains(&bottom), "viewer {viewer:?}");
            assert!(patch.cards.iter().all(|c| c.id != bottom));
        }
    }

    // Exile from the top names it with "exiled the top card".
    let top = library(&state, ALICE)[0];
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(1, Zone::Exile, None, None),
    );
    assert_eq!(
        last_log(&state),
        format!(
            "Alice exiled the top card of their library: {}",
            name(&state, top)
        )
    );
}

#[test]
fn onto_the_battlefield_face_up_or_face_down() {
    let (mut state, mut rng) = started();
    let top = library(&state, ALICE)[0];
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(1, Zone::Battlefield, None, Some(false)),
    );
    let card = &state.cards[&top];
    assert_eq!(
        (card.zone, card.controller, card.face_down),
        (Zone::Battlefield, ALICE, false)
    );
    assert_eq!(card.y, ARTIFACT_ROW_Y, "auto-placed in its type's row");
    assert_eq!(
        last_log(&state),
        format!(
            "Alice put the top card of their library onto the battlefield: {}",
            name(&state, top)
        )
    );

    // Manifest: face down, in the creature row whatever it is, nameless to everyone else.
    let next = library(&state, ALICE)[0];
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(1, Zone::Battlefield, None, Some(true)),
    );
    // Going face down out of the hidden library, it sheds the id it had there (the one
    // re-mint mechanism — nobody but a peek could hold that id, and no peek did).
    let old = next;
    let next = out
        .changes
        .reminted
        .iter()
        .find(|r| r.old == old)
        .map(|r| r.new)
        .expect("re-minted");
    assert!(!state.cards.contains_key(&old));
    for viewer in VIEWERS {
        assert!(
            !view::patch_for(&state, &out.changes, viewer)
                .removed
                .contains(&old)
        );
    }
    let card = &state.cards[&next];
    assert!(card.face_down);
    assert_eq!(
        card.y, CREATURE_ROW_Y,
        "a face-down card takes the creature row"
    );
    let line = last_log(&state);
    assert_eq!(
        line,
        "Alice put the top card of their library onto the battlefield face down"
    );
    assert!(!line.contains(&name(&state, next)));
    assert!(out.peek.is_none());
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, &out.changes, viewer);
        let seen = patch
            .cards
            .iter()
            .find(|c| c.id == next)
            .expect("sent as an id");
        let snapshot = view::snapshot_for(&state, viewer);
        let snapped = snapshot.cards.iter().find(|c| c.id == next).unwrap();
        if viewer == Some(ALICE) {
            assert!(seen.def.is_some() && snapped.def.is_some());
        } else {
            assert!(
                seen.def.is_none() && snapped.def.is_none(),
                "viewer {viewer:?}"
            );
        }
    }
    // From the bottom too, and several at once: each takes its own slot.
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(2, Zone::Battlefield, Some(LibraryEnd::Bottom), Some(true)),
    );
    assert_eq!(
        last_log(&state),
        "Alice put the bottom 2 cards of their library onto the battlefield face down"
    );
    let face_down: Vec<(f32, f32)> = seat(&state, ALICE)
        .battlefield
        .iter()
        .map(|id| &state.cards[id])
        .filter(|c| c.face_down)
        .map(|c| (c.x, c.y))
        .collect();
    assert_eq!(face_down.len(), 3);
    assert!(face_down.iter().all(|(_, y)| *y == CREATURE_ROW_Y));
    assert!(face_down[0].0 != face_down[1].0 && face_down[1].0 != face_down[2].0);
}

#[test]
fn move_from_library_refuses_bad_shapes_and_changes_nothing() {
    let (mut state, mut rng) = started();
    for action in [
        from_library(0, Zone::Graveyard, None, None),
        from_library(31, Zone::Graveyard, None, None),
        from_library(1, Zone::Library, None, None),
        from_library(1, Zone::Command, None, None),
        from_library(1, Zone::Graveyard, None, Some(true)),
        // Exile takes cards face down (nobody may look — `face_down_exile.rs`); a library, a
        // hand and a graveyard never.
        from_library(1, Zone::Library, None, Some(true)),
        from_library(1, Zone::Hand, Some(LibraryEnd::Bottom), Some(true)),
    ] {
        assert!(matches!(
            refuse(&mut state, &mut rng, ALICE, action),
            ActionError::Invalid(_)
        ));
    }
}

#[test]
fn move_from_library_clamps_to_a_short_library_and_tolerates_an_empty_one() {
    let (mut state, mut rng) = started();
    step(&mut state, &mut rng, ALICE, Action::Draw { n: 11 });
    let lib = library(&state, ALICE);
    assert_eq!(lib.len(), 2);
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(5, Zone::Graveyard, None, None),
    );
    assert_eq!(seat(&state, ALICE).graveyard, vec![lib[1], lib[0]]);
    assert!(last_log(&state).starts_with("Alice put the top 2 cards of their library"));

    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(3, Zone::Graveyard, None, None),
    );
    assert_eq!(
        last_log(&state),
        "Alice tried to put 3 cards from an empty library into their graveyard"
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(1, Zone::Exile, None, None),
    );
    assert_eq!(
        last_log(&state),
        "Alice tried to exile 1 card from an empty library"
    );
}

#[test]
fn a_long_mill_names_ten_cards_and_counts_the_rest() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(12, Zone::Graveyard, None, None),
    );
    let names: Vec<String> = lib[..10].iter().map(|id| name(&state, *id)).collect();
    assert_eq!(
        last_log(&state),
        format!(
            "Alice put the top 12 cards of their library into their graveyard: {} and 2 more",
            names.join(", ")
        )
    );
    assert!(!last_log(&state).contains(&name(&state, lib[10])));
}

#[test]
fn a_bottom_move_leaves_a_top_peek_alone() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(1, Zone::Graveyard, Some(LibraryEnd::Bottom), None),
    );
    assert!(out.peek.is_none());
    assert_eq!(seat(&state, ALICE).peeked, lib[..3].to_vec());
    // …and the peeked cards are still the top three, so a reorder still works.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::ReorderTop {
            cards: vec![lib[2], lib[1], lib[0]],
        },
    );
}

// ---------- reveal_top ----------

#[test]
fn a_reveal_shows_the_same_top_to_every_viewer_and_nothing_below() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    let out = step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 3 });
    assert!(out.peek.is_none());
    assert_eq!(shown_everywhere(&state, ALICE), lib[..3].to_vec());
    assert_eq!(shown_everywhere(&state, BOB), Vec::<CardId>::new());
    patch_says(&state, &out.changes, ALICE, &lib[..3], &[]);
    assert_eq!(
        last_log(&state),
        format!(
            "Alice revealed the top 3 cards of their library: {}, {}, {}",
            name(&state, lib[0]),
            name(&state, lib[1]),
            name(&state, lib[2])
        )
    );
    // Another seat still cannot address them.
    for id in &lib[..3] {
        assert_eq!(
            refuse(
                &mut state,
                &mut rng,
                BOB,
                move_library(*id, Zone::Hand, None)
            ),
            ActionError::NoSuchCard
        );
        assert_eq!(
            refuse(&mut state, &mut rng, BOB, move_card(*id, Zone::Hand, None)),
            ActionError::NoSuchCard
        );
    }
    // A bigger reveal replaces it; a one-card one too.
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 5 });
    assert_eq!(shown_everywhere(&state, ALICE), lib[..5].to_vec());
    let out = step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 1 });
    assert_eq!(shown_everywhere(&state, ALICE), vec![lib[0]]);
    patch_says(&state, &out.changes, ALICE, &[], &lib[1..5]);
    assert_eq!(
        last_log(&state),
        format!(
            "Alice revealed the top card of their library: {}",
            name(&state, lib[0])
        )
    );
}

#[test]
fn a_draw_ends_a_one_shot_reveal_for_everyone() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 3 });
    let out = step(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    assert!(seat(&state, ALICE).revealed_top.is_empty());
    // The two left behind are taken away from everyone; the drawn one is the owner's alone.
    patch_says(&state, &out.changes, ALICE, &[], &lib[1..3]);
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, &out.changes, viewer);
        let sent = patch.cards.iter().find(|c| c.id == lib[0]);
        if viewer == Some(ALICE) {
            assert_eq!(sent.expect("in my hand").zone, Zone::Hand);
        } else {
            assert!(
                sent.is_none() && patch.removed.contains(&lib[0]),
                "{viewer:?}"
            );
        }
    }
}

#[test]
fn milling_under_a_reveal_keeps_the_rest_shown() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 3 });
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(1, Zone::Graveyard, None, None),
    );
    assert_eq!(shown_everywhere(&state, ALICE), lib[1..3].to_vec());
    patch_says(&state, &out.changes, ALICE, &[], &[]);
    // The milled card went to a public zone: everyone gets it there.
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, &out.changes, viewer);
        assert!(
            patch
                .cards
                .iter()
                .any(|c| c.id == lib[0] && c.zone == Zone::Graveyard)
        );
    }
    // Milling the rest of the reveal empties it.
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(2, Zone::Exile, None, None),
    );
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    assert!(seat(&state, ALICE).revealed_top.is_empty());
}

#[test]
fn a_shuffle_a_card_put_on_top_or_a_reorder_ends_a_reveal() {
    // Shuffle.
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 3 });
    let out = step(&mut state, &mut rng, ALICE, Action::Shuffle);
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    patch_says(&state, &out.changes, ALICE, &[], &lib[..3]);

    // A card put on top from the hand (and anywhere else in the library from the hand).
    for placement in [Placement::Top, Placement::FromTop(5), Placement::Bottom] {
        let (mut state, mut rng) = started();
        let lib = library(&state, ALICE);
        step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 3 });
        let from_hand = seat(&state, ALICE).hand[0];
        let out = step(
            &mut state,
            &mut rng,
            ALICE,
            move_card(from_hand, Zone::Library, Some(placement)),
        );
        assert_eq!(
            shown_everywhere(&state, ALICE),
            Vec::<CardId>::new(),
            "{placement:?}"
        );
        patch_says(&state, &out.changes, ALICE, &[], &lib[..3]);
    }

    // A reorder of the revealed cards — the owner may, having seen them as the table has —
    // makes the order private again.
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 3 });
    assert!(
        seat(&state, ALICE).peeked.is_empty(),
        "no peek: only the reveal"
    );
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::ReorderTop {
            cards: vec![lib[2], lib[0], lib[1]],
        },
    );
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    patch_says(&state, &out.changes, ALICE, &[], &lib[..3]);
}

#[test]
fn bottoming_a_fully_revealed_short_library_does_not_leak_the_order() {
    let (mut state, mut rng) = started();
    step(&mut state, &mut rng, ALICE, Action::Draw { n: 10 });
    let lib = library(&state, ALICE);
    assert_eq!(lib.len(), 3);
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 3 });
    assert_eq!(shown_everywhere(&state, ALICE), lib);
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::BottomRandom {
            cards: vec![lib[0], lib[1]],
        },
    );
    // The card left on top is still where the table saw it; the two the engine put under it
    // in a random order are hidden from everyone, owner included.
    assert_eq!(library(&state, ALICE)[0], lib[2]);
    assert_eq!(shown_everywhere(&state, ALICE), vec![lib[2]]);
    patch_says(&state, &out.changes, ALICE, &[], &lib[..2]);
}

#[test]
fn reveal_top_zero_stops_and_the_bounds_are_refused() {
    let (mut state, mut rng) = started();
    assert_eq!(
        refuse(&mut state, &mut rng, ALICE, Action::RevealTop { n: 0 }),
        ActionError::Invalid("nothing is revealed")
    );
    assert!(matches!(
        refuse(&mut state, &mut rng, ALICE, Action::RevealTop { n: 31 }),
        ActionError::Invalid(_)
    ));
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 2 });
    let out = step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 0 });
    assert_eq!(
        last_log(&state),
        "Alice stopped revealing the top of their library"
    );
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    patch_says(&state, &out.changes, ALICE, &[], &lib[..2]);

    // An empty library has nothing to reveal.
    step(&mut state, &mut rng, ALICE, Action::Draw { n: 13 });
    assert_eq!(
        refuse(&mut state, &mut rng, ALICE, Action::RevealTop { n: 1 }),
        ActionError::Invalid("the library is empty")
    );
}

#[test]
fn the_owner_plays_a_revealed_card_without_a_peek_and_only_while_it_shows() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 2 });
    // Courser of Kruphix: play the revealed top card.
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        move_library(lib[0], Zone::Battlefield, None),
    );
    assert_eq!(state.cards[&lib[0]].zone, Zone::Battlefield);
    assert_eq!(shown_everywhere(&state, ALICE), vec![lib[1]]);
    patch_says(&state, &out.changes, ALICE, &[], &[]);
    // Another seat still can't.
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            BOB,
            move_library(lib[1], Zone::Hand, None)
        ),
        ActionError::NoSuchCard
    );
    // Once the reveal ends, the card it showed is as unaddressable as any other.
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 0 });
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            ALICE,
            move_library(lib[1], Zone::Hand, None)
        ),
        ActionError::NoSuchCard
    );
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            ALICE,
            Action::ReorderTop {
                cards: vec![lib[1]]
            }
        ),
        ActionError::NoSuchCard
    );
}

#[test]
fn a_stale_reveal_is_never_shown_and_the_next_action_normalises_it() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    let gone = seat(&state, ALICE).hand[0];
    // Simulate a future action that forgot to clear: the second card down (not a prefix) and a
    // card no longer in the library.
    state.seats[0].revealed_top = vec![lib[1], gone];
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    for viewer in VIEWERS {
        let snapshot = view::snapshot_for(&state, viewer);
        assert!(snapshot.cards.iter().all(|c| c.id != lib[1]), "{viewer:?}");
    }
    step(
        &mut state,
        &mut rng,
        BOB,
        Action::Chat {
            text: "hi".to_string(),
        },
    );
    assert!(
        seat(&state, ALICE).revealed_top.is_empty(),
        "normalised away"
    );

    // A stale tail behind a real prefix: the prefix shows, the tail is trimmed.
    state.seats[0].revealed_top = vec![lib[0], gone, lib[5]];
    assert_eq!(shown_everywhere(&state, ALICE), vec![lib[0]]);
    step(
        &mut state,
        &mut rng,
        BOB,
        Action::Chat {
            text: "again".to_string(),
        },
    );
    assert_eq!(seat(&state, ALICE).revealed_top, vec![lib[0]]);
}

// ---------- keep_top_revealed ----------

#[test]
fn keeping_the_top_revealed_follows_whichever_card_is_on_top() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::KeepTopRevealed { on: true },
    );
    assert_eq!(
        last_log(&state),
        "Alice is playing with the top card of their library revealed"
    );
    assert_eq!(shown_everywhere(&state, ALICE), vec![lib[0]]);
    patch_says(&state, &out.changes, ALICE, &[lib[0]], &[]);
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            ALICE,
            Action::KeepTopRevealed { on: true }
        ),
        ActionError::Invalid("the top card of your library is already revealed")
    );

    // A draw: the new top shows to everyone, the drawn card is the owner's alone — in the
    // patch each viewer receives.
    let out = step(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    assert_eq!(shown_everywhere(&state, ALICE), vec![lib[1]]);
    patch_says(&state, &out.changes, ALICE, &[lib[1]], &[]);
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, &out.changes, viewer);
        if viewer == Some(ALICE) {
            let drawn = patch.cards.iter().find(|c| c.id == lib[0]).unwrap();
            assert_eq!(drawn.zone, Zone::Hand);
        } else {
            assert!(patch.removed.contains(&lib[0]), "{viewer:?}");
            assert!(patch.cards.iter().all(|c| c.id != lib[0]), "{viewer:?}");
        }
    }

    // A shuffle: whatever is on top now shows — under a fresh id, even if it is the same
    // card (a shuffle re-mints every id), so the old top always leaves every screen.
    let out = step(&mut state, &mut rng, ALICE, Action::Shuffle);
    let top = library(&state, ALICE)[0];
    assert!(!lib.contains(&top), "re-minted");
    assert_eq!(shown_everywhere(&state, ALICE), vec![top]);
    patch_says(&state, &out.changes, ALICE, &[top], &[lib[1]]);

    // A one-shot reveal on top of the standing rule, then a draw: back to just the new top.
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 3 });
    assert_eq!(shown_everywhere(&state, ALICE), lib[..3].to_vec());
    let out = step(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    assert_eq!(shown_everywhere(&state, ALICE), vec![lib[1]]);
    // lib[1] was already on every screen (the reveal), so only lib[2] changes.
    patch_says(&state, &out.changes, ALICE, &[], &[lib[2]]);

    // An empty library shows nothing.
    let left = library(&state, ALICE).len() as u32;
    step(&mut state, &mut rng, ALICE, Action::Draw { n: left });
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    assert!(
        seat(&state, ALICE).keeps_top_revealed,
        "a standing rule outlives it"
    );
    // A card put back on top shows at once.
    let back = seat(&state, ALICE).hand[0];
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        move_card(back, Zone::Library, Some(Placement::Top)),
    );
    assert_eq!(shown_everywhere(&state, ALICE), vec![back]);
    patch_says(&state, &out.changes, ALICE, &[back], &[]);

    // Off: hidden again.
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::KeepTopRevealed { on: false },
    );
    assert_eq!(
        last_log(&state),
        "Alice is no longer playing with the top card of their library revealed"
    );
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    patch_says(&state, &out.changes, ALICE, &[], &[back]);
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            ALICE,
            Action::KeepTopRevealed { on: false }
        ),
        ActionError::Invalid("the top card of your library isn't being revealed")
    );
}

// ---------- Placement::FromTop ----------

#[test]
fn placement_keeps_its_old_wire_and_adds_from_top() {
    assert_eq!(
        serde_json::from_str::<Placement>("\"top\"").unwrap(),
        Placement::Top
    );
    assert_eq!(
        serde_json::from_str::<Placement>("\"bottom\"").unwrap(),
        Placement::Bottom
    );
    assert_eq!(
        serde_json::from_str::<Placement>("{\"from_top\":7}").unwrap(),
        Placement::FromTop(7)
    );
    for placement in [Placement::Top, Placement::Bottom, Placement::FromTop(3)] {
        let json = serde_json::to_string(&placement).unwrap();
        assert_eq!(serde_json::from_str::<Placement>(&json).unwrap(), placement);
    }
    assert_eq!(serde_json::to_string(&Placement::Top).unwrap(), "\"top\"");
    assert_eq!(
        serde_json::to_string(&Placement::FromTop(7)).unwrap(),
        "{\"from_top\":7}"
    );
    // And the new action's wire.
    let action: Action = serde_json::from_str(
        r#"{"type":"move_from_library","n":3,"zone":"graveyard","from":"top","face_down":false}"#,
    )
    .unwrap();
    assert_eq!(
        action,
        from_library(3, Zone::Graveyard, Some(LibraryEnd::Top), Some(false))
    );
    let action: Action =
        serde_json::from_str(r#"{"type":"move_from_library","n":1,"zone":"exile"}"#).unwrap();
    assert_eq!(action, from_library(1, Zone::Exile, None, None));
    assert_eq!(
        serde_json::from_str::<Action>(r#"{"type":"reveal_top","n":3}"#).unwrap(),
        Action::RevealTop { n: 3 }
    );
    assert_eq!(
        serde_json::from_str::<Action>(r#"{"type":"keep_top_revealed","on":true}"#).unwrap(),
        Action::KeepTopRevealed { on: true }
    );
}

#[test]
fn from_top_puts_a_card_at_that_position_and_logs_where_it_landed() {
    let (mut state, mut rng) = started();
    let hand = seat(&state, ALICE).hand.clone();

    // 7th from the top of a 13-card library.
    step(
        &mut state,
        &mut rng,
        ALICE,
        move_card(hand[0], Zone::Library, Some(Placement::FromTop(7))),
    );
    assert_eq!(library(&state, ALICE)[6], hand[0]);
    assert_eq!(
        last_log(&state),
        "Alice put a card 7th from the top of their library"
    );
    // 1 is the top.
    step(
        &mut state,
        &mut rng,
        ALICE,
        move_card(hand[1], Zone::Library, Some(Placement::FromTop(1))),
    );
    assert_eq!(library(&state, ALICE)[0], hand[1]);
    assert_eq!(last_log(&state), "Alice put a card on top of their library");
    // Past the end clamps to the bottom, and says so.
    step(
        &mut state,
        &mut rng,
        ALICE,
        move_card(hand[2], Zone::Library, Some(Placement::FromTop(400))),
    );
    assert_eq!(library(&state, ALICE).last(), Some(&hand[2]));
    assert_eq!(
        last_log(&state),
        "Alice put a card on the bottom of their library"
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        move_card(hand[3], Zone::Library, Some(Placement::Bottom)),
    );
    assert_eq!(
        last_log(&state),
        "Alice put a card on the bottom of their library"
    );
    for (n, ordinal) in [(2, "2nd"), (3, "3rd"), (12, "12th")] {
        let card = seat(&state, ALICE).hand[0];
        step(
            &mut state,
            &mut rng,
            ALICE,
            move_card(card, Zone::Library, Some(Placement::FromTop(n))),
        );
        assert_eq!(library(&state, ALICE)[n as usize - 1], card);
        assert_eq!(
            last_log(&state),
            format!("Alice put a card {ordinal} from the top of their library")
        );
    }

    // A public card says which: graveyard → library names it.
    let milled = library(&state, ALICE)[0];
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(1, Zone::Graveyard, None, None),
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        move_card(milled, Zone::Library, Some(Placement::FromTop(2))),
    );
    assert_eq!(library(&state, ALICE)[1], milled);
    assert_eq!(
        last_log(&state),
        format!(
            "Alice put {} 2nd from the top of their library",
            name(&state, milled)
        )
    );

    // The other ordered zones take it too: the graveyard.
    step(&mut state, &mut rng, ALICE, Action::Draw { n: 2 });
    let (first, second) = (library(&state, ALICE)[0], library(&state, ALICE)[1]);
    step(
        &mut state,
        &mut rng,
        ALICE,
        from_library(2, Zone::Graveyard, None, None),
    );
    assert_eq!(seat(&state, ALICE).graveyard[..2], [second, first]);
    let card = seat(&state, ALICE).hand[0];
    step(
        &mut state,
        &mut rng,
        ALICE,
        move_card(card, Zone::Graveyard, Some(Placement::FromTop(2))),
    );
    assert_eq!(seat(&state, ALICE).graveyard[1], card);
}

#[test]
fn from_top_out_of_bounds_is_refused_by_both_doors() {
    let (mut state, mut rng) = started();
    let card = seat(&state, ALICE).hand[0];
    step(&mut state, &mut rng, ALICE, Action::LookTop { n: 2 });
    let top = library(&state, ALICE)[0];
    for placement in [Placement::FromTop(0), Placement::FromTop(401)] {
        assert!(matches!(
            refuse(
                &mut state,
                &mut rng,
                ALICE,
                move_card(card, Zone::Library, Some(placement))
            ),
            ActionError::Invalid(_)
        ));
        assert!(matches!(
            refuse(
                &mut state,
                &mut rng,
                ALICE,
                move_library(top, Zone::Library, Some(placement))
            ),
            ActionError::Invalid(_)
        ));
    }
    // 400 itself is fine (clamped).
    step(
        &mut state,
        &mut rng,
        ALICE,
        move_card(card, Zone::Library, Some(Placement::FromTop(400))),
    );
}

#[test]
fn from_top_keeps_the_peek_rules() {
    // Entering the library from another zone clears the peek and a one-shot reveal, wherever
    // it lands.
    let (mut state, mut rng) = started();
    step(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 2 });
    let card = seat(&state, ALICE).hand[0];
    step(
        &mut state,
        &mut rng,
        ALICE,
        move_card(card, Zone::Library, Some(Placement::FromTop(5))),
    );
    assert!(seat(&state, ALICE).peeked.is_empty());
    assert!(seat(&state, ALICE).revealed_top.is_empty());

    // Moved within the library, a peeked card drops out alone; still "a card" in the log.
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    step(
        &mut state,
        &mut rng,
        ALICE,
        move_library(lib[0], Zone::Library, Some(Placement::FromTop(3))),
    );
    assert_eq!(library(&state, ALICE)[..3], [lib[1], lib[2], lib[0]]);
    assert_eq!(seat(&state, ALICE).peeked, vec![lib[1], lib[2]]);
    let line = last_log(&state);
    assert_eq!(line, "Alice put a card 3rd from the top of their library");
    assert!(!line.contains(&name(&state, lib[0])));
    // The rest of the peek is still the top two, in the order shown.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::ReorderTop {
            cards: vec![lib[2], lib[1]],
        },
    );
    // The moved one is no longer addressable.
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            ALICE,
            move_library(lib[0], Zone::Hand, None)
        ),
        ActionError::NoSuchCard
    );
}

// ---------- Fresh ids on every randomisation ----------

/// What one client holds: a snapshot, then every patch applied the way the web client does
/// (seats replaced, cards upserted, `removed` dropped). Compared against a fresh snapshot
/// after each step — a patch stream that leaves a client holding a card it may no longer
/// see, or missing one it may, fails here.
struct Client {
    viewer: Option<SeatId>,
    seats: BTreeMap<SeatId, SeatSnapshot>,
    cards: BTreeMap<CardId, CardView>,
}

impl Client {
    fn from(snapshot: &Snapshot) -> Self {
        Client {
            viewer: snapshot.viewer_seat,
            seats: snapshot.seats.iter().map(|s| (s.id, s.clone())).collect(),
            cards: snapshot.cards.iter().map(|c| (c.id, c.clone())).collect(),
        }
    }

    fn apply(&mut self, patch: &Patch) {
        for seat in &patch.seats {
            self.seats.insert(seat.id, seat.clone());
        }
        for card in &patch.cards {
            self.cards.insert(card.id, card.clone());
        }
        for id in &patch.removed {
            self.cards.remove(id);
        }
    }

    fn agrees_with(&self, state: &RoomState, what: &str) {
        let fresh = Client::from(&view::snapshot_for(state, self.viewer));
        assert_eq!(
            self.seats, fresh.seats,
            "viewer {:?} after {what}: seats",
            self.viewer
        );
        assert_eq!(
            self.cards.keys().collect::<Vec<_>>(),
            fresh.cards.keys().collect::<Vec<_>>(),
            "viewer {:?} after {what}: card ids",
            self.viewer
        );
        assert_eq!(
            self.cards, fresh.cards,
            "viewer {:?} after {what}: cards",
            self.viewer
        );
    }
}

/// One client per viewer, stepped through `actions` (each must succeed); after every step
/// each client's patched model must equal a fresh snapshot. Answers every step's outcome.
fn play_watched(
    state: &mut RoomState,
    rng: &mut PlayRng,
    actions: &[(SeatId, Action)],
) -> Vec<Outcome> {
    let mut clients: Vec<Client> = VIEWERS
        .iter()
        .map(|viewer| Client::from(&view::snapshot_for(state, *viewer)))
        .collect();
    let mut outcomes = Vec::new();
    for (actor, action) in actions {
        let out = step(state, rng, *actor, action.clone());
        for client in &mut clients {
            client.apply(&view::patch_for(state, &out.changes, client.viewer));
            client.agrees_with(state, &format!("{action:?}"));
        }
        outcomes.push(out);
    }
    outcomes
}

/// The id the card named `card` goes by now.
fn id_named(state: &RoomState, card: &str) -> CardId {
    state
        .cards
        .values()
        .find(|c| c.def.name == card)
        .unwrap_or_else(|| panic!("{card} is on the table"))
        .id
}

/// Every id `patch` mentions for `viewer` — sent or removed.
fn mentions(state: &RoomState, changes: &Changes, viewer: Option<SeatId>) -> Vec<CardId> {
    let patch = view::patch_for(state, changes, viewer);
    let mut ids: Vec<CardId> = patch.cards.iter().map(|c| c.id).collect();
    ids.extend_from_slice(&patch.removed);
    for seat in &patch.seats {
        ids.extend_from_slice(&seat.library_top);
        ids.extend(seat.hand.iter().flatten().copied());
        ids.extend_from_slice(&seat.battlefield);
    }
    ids
}

#[test]
fn a_revealed_card_cannot_be_followed_through_a_shuffle() {
    let (mut state, mut rng) = started();
    let shown = library(&state, ALICE)[0];
    let shown_name = name(&state, shown);
    let outs = play_watched(
        &mut state,
        &mut rng,
        &[
            (ALICE, Action::RevealTop { n: 1 }),
            (ALICE, Action::Shuffle),
        ],
    );
    // The card is still in the library, under a different id; the old id is gone from the
    // table and from every viewer's map.
    let now = id_named(&state, &shown_name);
    assert_ne!(now, shown);
    assert_eq!(state.cards[&now].zone, Zone::Library);
    assert!(!state.cards.contains_key(&shown));
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    patch_says(&state, &outs[1].changes, ALICE, &[], &[shown]);
    // No id survived the shuffle at all.
    let before: Vec<CardId> = outs[0]
        .changes
        .cards
        .iter()
        .copied()
        .chain([shown])
        .collect();
    assert!(library(&state, ALICE).iter().all(|id| !before.contains(id)));

    // Drawing the whole library never mentions the old id to anyone — a non-owner sees the
    // drawn cards only as fresh ids leaving.
    let left = library(&state, ALICE).len() as u32;
    let outs = play_watched(&mut state, &mut rng, &[(ALICE, Action::Draw { n: left })]);
    for viewer in VIEWERS {
        assert!(
            !mentions(&state, &outs[0].changes, viewer).contains(&shown),
            "viewer {viewer:?}"
        );
    }
    assert_eq!(state.cards[&now].zone, Zone::Hand);
}

#[test]
fn bottoming_revealed_cards_at_random_gives_them_fresh_ids() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    let names: Vec<String> = lib[..3].iter().map(|id| name(&state, *id)).collect();
    let outs = play_watched(
        &mut state,
        &mut rng,
        &[
            (ALICE, Action::RevealTop { n: 3 }),
            (
                ALICE,
                Action::BottomRandom {
                    cards: lib[..3].to_vec(),
                },
            ),
        ],
    );
    let now = library(&state, ALICE);
    let bottom = &now[now.len() - 3..];
    let mut bottom_names: Vec<String> = bottom.iter().map(|id| name(&state, *id)).collect();
    bottom_names.sort_unstable();
    let mut expected = names.clone();
    expected.sort_unstable();
    assert_eq!(bottom_names, expected);
    for id in &lib[..3] {
        assert!(!state.cards.contains_key(id), "{id} survived");
        assert!(!bottom.contains(id));
    }
    // The rest keep their ids (nothing randomised them).
    assert_eq!(now[..now.len() - 3], lib[3..]);
    assert_eq!(shown_everywhere(&state, ALICE), Vec::<CardId>::new());
    patch_says(&state, &outs[1].changes, ALICE, &[], &lib[..3]);
    // The old ids are as unknown as made-up ones.
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            ALICE,
            move_library(lib[0], Zone::Hand, None)
        ),
        ActionError::NoSuchCard
    );
}

#[test]
fn a_public_card_shuffled_into_the_library_loses_its_public_id() {
    let (mut state, mut rng) = started();
    // A card goes to the graveyard (its id is public), then onto the library, then the
    // library is shuffled.
    let card = seat(&state, ALICE).hand[0];
    let card_name = name(&state, card);
    play_watched(
        &mut state,
        &mut rng,
        &[
            (ALICE, move_card(card, Zone::Graveyard, None)),
            (ALICE, move_card(card, Zone::Library, Some(Placement::Top))),
            (ALICE, Action::Shuffle),
        ],
    );
    let now = id_named(&state, &card_name);
    assert_ne!(now, card, "the shuffle re-minted it");
    assert!(!state.cards.contains_key(&card));
    assert_eq!(state.cards[&now].zone, Zone::Library);

    // Mill the whole library face down: the face-down permanents carry no id the table knew.
    let left = library(&state, ALICE).len() as u32;
    play_watched(
        &mut state,
        &mut rng,
        &[(
            ALICE,
            from_library(left.min(30), Zone::Battlefield, None, Some(true)),
        )],
    );
    assert!(seat(&state, ALICE).battlefield.iter().all(|id| *id != card));
}

#[test]
fn a_mulligan_leaves_no_hand_or_library_id_behind() {
    let (mut state, mut rng) = started();
    let mut before: Vec<CardId> = seat(&state, ALICE).hand.clone();
    let old_hand = before.clone();
    before.extend(library(&state, ALICE));
    // Bob reveals his top too — only Alice's ids are re-minted.
    let bob_top = library(&state, BOB)[0];
    let outs = play_watched(
        &mut state,
        &mut rng,
        &[
            (BOB, Action::RevealTop { n: 1 }),
            (ALICE, Action::RevealTop { n: 2 }),
            (ALICE, Action::Mulligan { hand_size: 6 }),
        ],
    );
    let alice = seat(&state, ALICE);
    assert_eq!(alice.hand.len(), 6);
    for id in alice.hand.iter().chain(&alice.library) {
        assert!(!before.contains(id), "{id} survived the mulligan");
    }
    for id in &before {
        assert!(!state.cards.contains_key(id));
    }
    assert_eq!(shown_everywhere(&state, BOB), vec![bob_top]);
    let changes = &outs[2].changes;
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, changes, viewer);
        // Every old hand id leaves every map (a no-op for a viewer who never held it).
        for id in &old_hand {
            assert!(patch.removed.contains(id), "viewer {viewer:?}: {id}");
        }
        // The new hand reaches its owner whole, and nobody else.
        for id in &alice.hand {
            let sent = patch.cards.iter().find(|c| c.id == *id);
            if viewer == Some(ALICE) {
                let card = sent.unwrap_or_else(|| panic!("{id} sent to the owner"));
                assert_eq!(card.zone, Zone::Hand);
                assert!(card.def.is_some());
            } else {
                assert!(sent.is_none(), "viewer {viewer:?}: {id} leaked");
            }
        }
    }
    // The two revealed ids are gone for everyone.
    patch_says(&state, changes, ALICE, &[], &before[7..9]);
}

#[test]
fn a_shuffle_under_the_standing_reveal_sends_the_new_top_by_its_new_id() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    let outs = play_watched(
        &mut state,
        &mut rng,
        &[
            (ALICE, Action::KeepTopRevealed { on: true }),
            (ALICE, Action::Shuffle),
            (ALICE, Action::Shuffle),
        ],
    );
    let top = library(&state, ALICE)[0];
    assert!(!lib.contains(&top));
    assert_eq!(shown_everywhere(&state, ALICE), vec![top]);
    patch_says(&state, &outs[2].changes, ALICE, &[top], &[]);
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, &outs[2].changes, viewer);
        let seat = patch.seats.iter().find(|s| s.id == ALICE).unwrap();
        assert!(seat.keeps_top_revealed, "viewer {viewer:?}");
        // Only the old shown top is removed — the patch does not list the whole library.
        assert_eq!(
            patch.removed.len(),
            1,
            "viewer {viewer:?}: {:?}",
            patch.removed
        );
    }
}

#[test]
fn every_viewers_patched_model_matches_a_fresh_snapshot_through_a_long_sequence() {
    let (mut state, mut rng) = started();
    let hand = seat(&state, ALICE).hand.clone();
    let lib = library(&state, ALICE);
    play_watched(
        &mut state,
        &mut rng,
        &[
            (ALICE, Action::KeepTopRevealed { on: true }),
            (ALICE, Action::RevealTop { n: 4 }),
            (ALICE, move_library(lib[0], Zone::Battlefield, None)),
            (
                ALICE,
                Action::BottomRandom {
                    cards: vec![lib[1]],
                },
            ),
            (
                ALICE,
                Action::Reveal {
                    card: hand[0],
                    revealed: true,
                },
            ),
            (
                ALICE,
                move_card(hand[0], Zone::Library, Some(Placement::FromTop(2))),
            ),
            (ALICE, Action::Shuffle),
            (ALICE, from_library(2, Zone::Graveyard, None, None)),
            (ALICE, Action::Mulligan { hand_size: 5 }),
            (BOB, Action::KeepTopRevealed { on: true }),
            (BOB, Action::Draw { n: 2 }),
            (BOB, Action::Shuffle),
            (ALICE, Action::KeepTopRevealed { on: false }),
            (ALICE, Action::Shuffle),
        ],
    );
}

// ---------- Persistence ----------

#[test]
fn a_table_persisted_before_the_reveal_fields_still_loads() {
    let (state, _) = started();
    let mut json = serde_json::to_value(&state).unwrap();
    for seat in json["seats"].as_array_mut().unwrap() {
        let seat = seat.as_object_mut().unwrap();
        assert!(seat.remove("revealed_top").is_some());
        assert!(seat.remove("keeps_top_revealed").is_some());
    }
    let back: RoomState = serde_json::from_value(json).unwrap();
    assert_eq!(back, state);
    for seat in &back.seats {
        assert!(seat.revealed_top.is_empty() && !seat.keeps_top_revealed);
    }
}

// ---------- Against the sideboard (#793) and copying (#796) ----------

#[test]
fn move_from_library_never_fills_the_sideboard_or_the_command_zone() {
    let (mut state, mut rng) = started();
    // Deliberately not a destination of the no-look move, from either end, revealed or not —
    // refused before anything moves.
    for zone in [Zone::Sideboard, Zone::Library, Zone::Command] {
        for from in [None, Some(LibraryEnd::Top), Some(LibraryEnd::Bottom)] {
            assert!(matches!(
                refuse(
                    &mut state,
                    &mut rng,
                    ALICE,
                    from_library(1, zone, from, None)
                ),
                ActionError::Invalid(_)
            ));
        }
    }
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::KeepTopRevealed { on: true },
    );
    assert!(matches!(
        refuse(
            &mut state,
            &mut rng,
            ALICE,
            from_library(3, Zone::Sideboard, None, None)
        ),
        ActionError::Invalid(_)
    ));
    assert!(seat(&state, ALICE).sideboard.is_empty());
}

#[test]
fn a_shown_top_card_goes_to_its_owners_sideboard_through_the_peek_door() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 2 });
    // Another seat can't put Alice's shown card anywhere, her sideboard included.
    assert_eq!(
        refuse(
            &mut state,
            &mut rng,
            BOB,
            move_library(lib[0], Zone::Sideboard, None)
        ),
        ActionError::NoSuchCard
    );
    // Alice can (the sideboard is unordered: a `from_top` is ignored there, not refused).
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        move_library(lib[0], Zone::Sideboard, Some(Placement::FromTop(3))),
    );
    assert_eq!(seat(&state, ALICE).sideboard, vec![lib[0]]);
    assert_eq!(state.cards[&lib[0]].zone, Zone::Sideboard);
    assert_eq!(state.cards[&lib[0]].face_index, 0);
    assert_eq!(last_log(&state), "Alice moved a card to the sideboard");
    // It left the shown top for everyone; only its owner still sees it, in the sideboard.
    assert_eq!(shown_everywhere(&state, ALICE), vec![lib[1]]);
    for viewer in [Some(BOB), None] {
        let patch = view::patch_for(&state, &out.changes, viewer);
        assert!(patch.removed.contains(&lib[0]), "viewer {viewer:?}");
        assert!(
            patch.cards.iter().all(|c| c.id != lib[0]),
            "viewer {viewer:?}"
        );
    }
    let mine = view::patch_for(&state, &out.changes, Some(ALICE));
    let card = mine.cards.iter().find(|c| c.id == lib[0]).expect("sent");
    assert_eq!((card.zone, card.revealed), (Zone::Sideboard, false));
}

#[test]
fn a_shown_top_card_is_readable_by_everyone_but_never_copied() {
    let (mut state, mut rng) = started();
    let lib = library(&state, ALICE);
    // Unshown, a library id is indistinguishable from a made-up one — for its owner too.
    for actor in [ALICE, BOB] {
        assert_eq!(
            refuse(
                &mut state,
                &mut rng,
                actor,
                Action::CloneCard { card: lib[0] }
            ),
            ActionError::NoSuchCard
        );
    }
    for (reveal, below) in [
        (Action::RevealTop { n: 1 }, lib[1]),
        (Action::KeepTopRevealed { on: true }, lib[1]),
    ] {
        step(&mut state, &mut rng, ALICE, reveal);
        // The one predicate agrees with the view: every viewer reads the shown card...
        let shown = view::shown_library_cards(&state);
        let card = state.cards[&lib[0]].clone();
        for viewer in VIEWERS {
            assert!(view::sees_def(&card, viewer, &shown), "viewer {viewer:?}");
            let seen = view::card_view_with(&card, viewer, &shown).expect("shown");
            assert!(seen.def.is_some() && seen.revealed, "viewer {viewer:?}");
            let under = state.cards[&below].clone();
            assert!(!view::sees_def(&under, viewer, &shown), "viewer {viewer:?}");
            assert!(view::card_view_with(&under, viewer, &shown).is_none());
        }
        // ...but a library is not a zone a copy comes out of: readable, so `wrong_zone` (no
        // oracle — everyone already sees it), while the card below stays `no_such_card`.
        for actor in [ALICE, BOB] {
            assert_eq!(
                refuse(
                    &mut state,
                    &mut rng,
                    actor,
                    Action::CloneCard { card: lib[0] }
                ),
                ActionError::WrongZone
            );
            assert_eq!(
                refuse(
                    &mut state,
                    &mut rng,
                    actor,
                    Action::CloneCard { card: below }
                ),
                ActionError::NoSuchCard
            );
        }
        if !seat(&state, ALICE).revealed_top.is_empty() {
            step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 0 });
        }
    }
    // Stopped, it is unreadable again.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::KeepTopRevealed { on: false },
    );
    for actor in [ALICE, BOB] {
        assert_eq!(
            refuse(
                &mut state,
                &mut rng,
                actor,
                Action::CloneCard { card: lib[0] }
            ),
            ActionError::NoSuchCard
        );
    }
}
