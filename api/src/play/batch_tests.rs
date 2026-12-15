//! The batch actions (`move_cards`, `tap_cards`, `counter_cards`) and `redraw_hand`, tested
//! as **sequences**: what a batch leaves behind is what the next action reads, so most tests
//! here act after the batch too (shuffle, draw, a peeked id …), not only inspect it.

use super::*;
use crate::play::types::MAX_BATCH_CARDS;

fn batch(cards: Vec<CardId>, zone: Zone) -> Action {
    Action::MoveCards {
        cards,
        zone,
        placement: None,
        face_down: None,
    }
}

fn batch_at(cards: Vec<CardId>, zone: Zone, placement: Placement) -> Action {
    Action::MoveCards {
        cards,
        zone,
        placement: Some(placement),
        face_down: None,
    }
}

/// Put Alice's first `n` hand cards onto her battlefield (one move each) and answer them.
fn board(state: &mut RoomState, rng: &mut PlayRng, n: usize) -> Vec<CardId> {
    (0..n)
        .map(|_| play_from_hand(state, rng, ALICE, 0))
        .collect()
}

fn token(name: &str, count: u32) -> Action {
    Action::CreateToken {
        name: name.to_string(),
        card_id: None,
        type_line: Some("Token Creature — Soldier".to_string()),
        power_toughness: Some("1/1".to_string()),
        colors: vec![],
        x: None,
        y: None,
        count,
    }
}

fn tokens_of(state: &RoomState, name: &str) -> Vec<CardId> {
    state
        .cards
        .values()
        .filter(|c| c.def.name == name)
        .map(|c| c.id)
        .collect()
}

/// A refused action left the table exactly as it was — the whole state, version and log.
fn refused_cleanly(state: &mut RoomState, rng: &mut PlayRng, action: Action, want: ActionError) {
    let before = state.clone();
    assert_eq!(fails(state, rng, ALICE, action.clone()), want, "{action:?}");
    assert_eq!(*state, before, "{action:?} changed the table");
}

// ---------- move_cards: refusals ----------

#[test]
fn a_bad_id_anywhere_refuses_the_whole_batch_and_changes_nothing() {
    let (mut state, mut rng) = started(2);
    let mine = board(&mut state, &mut rng, 3);
    let bobs = play_from_hand(&mut state, &mut rng, BOB, 0);
    let library = seat_of(&state, ALICE).library[0];
    let hand = seat_of(&state, ALICE).hand[0];

    // A foreign card last: the first two are fine, and still nothing moves.
    let mut with_foreign = mine.clone();
    with_foreign.push(bobs);
    refused_cleanly(
        &mut state,
        &mut rng,
        batch(with_foreign, Zone::Graveyard),
        ActionError::NotYourCard,
    );
    // A library card is unknown here, as for `move_card` — even the actor's own.
    refused_cleanly(
        &mut state,
        &mut rng,
        batch(vec![mine[0], library], Zone::Graveyard),
        ActionError::NoSuchCard,
    );
    // Bob's library card too (never an existence oracle).
    let bobs_library = seat_of(&state, BOB).library[0];
    refused_cleanly(
        &mut state,
        &mut rng,
        batch(vec![hand, bobs_library], Zone::Graveyard),
        ActionError::NoSuchCard,
    );
    refused_cleanly(
        &mut state,
        &mut rng,
        batch(vec![mine[0], 999_999_999], Zone::Exile),
        ActionError::NoSuchCard,
    );
    refused_cleanly(
        &mut state,
        &mut rng,
        batch(vec![mine[0], mine[1], mine[0]], Zone::Exile),
        ActionError::Invalid("those cards repeat"),
    );
    refused_cleanly(
        &mut state,
        &mut rng,
        batch(vec![], Zone::Exile),
        ActionError::Invalid("no cards given"),
    );
    let over: Vec<CardId> = (1..=(MAX_BATCH_CARDS as CardId + 1)).collect();
    refused_cleanly(
        &mut state,
        &mut rng,
        batch(over, Zone::Exile),
        ActionError::Invalid("that is too many cards at once"),
    );
}

#[test]
fn the_bound_admits_a_whole_deck() {
    // The bound is the deck cap: the list's own check passes at exactly MAX_BATCH_CARDS
    // (the ids below are unknown, so the per-card check is what refuses).
    let (mut state, mut rng) = started(2);
    let at_cap: Vec<CardId> = (1..=(MAX_BATCH_CARDS as CardId)).collect();
    let err = fails(&mut state, &mut rng, ALICE, batch(at_cap, Zone::Exile));
    assert!(
        matches!(err, ActionError::NoSuchCard | ActionError::NotYourCard),
        "{err:?}"
    );
    assert_eq!(MAX_BATCH_CARDS, crate::play::types::MAX_DECK_CARDS);
}

#[test]
fn a_batch_is_one_version_and_one_log_line() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    let version = state.version;
    let log_len = state.log.len();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        batch(hand.clone(), Zone::Graveyard),
    );
    assert_eq!(state.version, version + 1);
    assert_eq!(state.log.len(), log_len + 1);
    assert_eq!(out.changes.log_from, log_len);
    assert!(seat_of(&state, ALICE).hand.is_empty());
    assert_eq!(
        seat_of(&state, ALICE).graveyard,
        hand,
        "first listed on top"
    );
    for id in &hand {
        assert!(out.changes.cards.contains(id));
    }
}

// ---------- move_cards: what each card goes through ----------

#[test]
fn a_battlefield_batch_to_the_graveyard_resets_detaches_and_deletes_tokens() {
    let (mut state, mut rng) = started(2);
    let mine = board(&mut state, &mut rng, 3);
    act(&mut state, &mut rng, ALICE, token("Soldier", 2));
    let soldiers = tokens_of(&state, "Soldier");
    assert_eq!(soldiers.len(), 2);
    // An Aura on one of the moved cards, which itself stays.
    let aura = mine[2];
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Attach {
            card: aura,
            to: Some(mine[0]),
        },
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Tap {
            card: mine[0],
            tapped: true,
        },
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Counter {
            card: mine[1],
            name: "+1/+1".to_string(),
            delta: 2,
        },
    );

    let moving = vec![mine[0], soldiers[0], mine[1], soldiers[1]];
    let out = act(&mut state, &mut rng, ALICE, batch(moving, Zone::Graveyard));

    for soldier in &soldiers {
        assert!(
            !state.cards.contains_key(soldier),
            "a token ceased to exist"
        );
        assert!(out.changes.removed.contains(soldier));
        assert!(!seat_of(&state, ALICE).graveyard.contains(soldier));
    }
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![mine[0], mine[1]]);
    let first = card_of(&state, mine[0]);
    assert_eq!(first.zone, Zone::Graveyard);
    assert!(!first.tapped);
    let second = card_of(&state, mine[1]);
    assert!(
        second.counters.is_empty(),
        "counters clear off the battlefield"
    );
    // The Aura stayed, unattached, and is in the patch.
    let aura_card = card_of(&state, aura);
    assert_eq!(aura_card.zone, Zone::Battlefield);
    assert_eq!(aura_card.attached_to, None);
    assert!(out.changes.cards.contains(&aura));
    // Four public cards: named, tokens included, in the order listed.
    let name = |id: CardId| card_of(&state, id).def.name.clone();
    assert_eq!(
        last_log(&state),
        format!(
            "Alice moved {}, Soldier, {} and Soldier to the graveyard",
            name(mine[0]),
            name(mine[1])
        )
    );
}

#[test]
fn a_stolen_permanent_in_a_batch_goes_to_its_owners_graveyard() {
    let (mut state, mut rng) = started(2);
    let bobs = play_from_hand(&mut state, &mut rng, BOB, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: bobs,
            x: None,
            y: None,
        },
    );
    let mine = board(&mut state, &mut rng, 1)[0];
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        batch(vec![bobs, mine], Zone::Graveyard),
    );
    assert_eq!(seat_of(&state, BOB).graveyard, vec![bobs]);
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![mine]);
    assert_eq!(card_of(&state, bobs).controller, BOB, "the loan ends there");
    assert!(out.changes.seats.contains(&ALICE));
    assert!(out.changes.seats.contains(&BOB));
}

#[test]
fn hand_to_library_logs_a_count_and_clears_the_peek() {
    let (mut state, mut rng) = started(2);
    // Peek at the top three, then put the hand on top of the library in one move.
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    let peeked = seat_of(&state, ALICE).peeked.clone();
    assert_eq!(peeked.len(), 3);
    let hand = seat_of(&state, ALICE).hand.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(hand.clone(), Zone::Library),
    );
    assert!(seat_of(&state, ALICE).peeked.is_empty());
    assert_eq!(&seat_of(&state, ALICE).library[..7], hand.as_slice());
    assert_eq!(
        last_log(&state),
        "Alice put 7 cards from their hand on top of their library"
    );
    for id in &hand {
        assert!(!last_log(&state).contains(&card_of(&state, *id).def.name));
    }
    // The id the peek showed is no longer addressable.
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            lib_move(peeked[0], Zone::Hand, None)
        ),
        ActionError::NoSuchCard
    );
}

#[test]
fn another_seat_learns_nothing_from_a_hand_to_library_batch() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        batch(hand.clone(), Zone::Library),
    );
    for viewer in [Some(BOB), None] {
        let patch = view::patch_for(&state, &out.changes, viewer);
        for id in &hand {
            assert!(patch.cards.iter().all(|c| c.id != *id), "{viewer:?}");
            assert!(patch.removed.contains(id), "{viewer:?}");
        }
        let alice = patch.seats.iter().find(|s| s.id == ALICE).expect("alice");
        assert_eq!(alice.library_count, 20);
        assert_eq!(alice.hand_count, 0);
        let snap = view::snapshot_for(&state, viewer);
        for id in &hand {
            assert!(snap.cards.iter().all(|c| c.id != *id), "{viewer:?}");
        }
    }
    // The mover itself sees the library as a count too.
    let mine = view::patch_for(&state, &out.changes, Some(ALICE));
    assert!(mine.cards.iter().all(|c| !hand.contains(&c.id)));
}

#[test]
fn a_small_public_batch_names_its_cards_in_list_order() {
    let (mut state, mut rng) = started(2);
    let mine = board(&mut state, &mut rng, 3);
    let names: Vec<String> = mine
        .iter()
        .map(|id| card_of(&state, *id).def.name.clone())
        .collect();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(mine.clone(), Zone::Graveyard),
    );
    assert_eq!(
        last_log(&state),
        format!(
            "Alice moved {}, {} and {} to the graveyard",
            names[0], names[1], names[2]
        )
    );
    // Two read "A and B".
    let back = vec![mine[0], mine[1]];
    act(&mut state, &mut rng, ALICE, batch(back, Zone::Exile));
    assert_eq!(
        last_log(&state),
        format!("Alice moved {} and {} to the exile", names[0], names[1])
    );
}

#[test]
fn one_face_down_card_makes_the_whole_line_a_count() {
    let (mut state, mut rng) = started(2);
    let shown = board(&mut state, &mut rng, 2);
    let from_hand = seat_of(&state, ALICE).hand[0];
    let hidden_name = card_of(&state, from_hand).def.name.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: from_hand,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
            face: None,
        },
    );
    // Out of a hidden hand face down: re-minted, so the id on the board is a fresh one.
    let hidden = *seat_of(&state, ALICE)
        .battlefield
        .last()
        .expect("on the board");
    assert_ne!(hidden, from_hand);
    // Face down → a hand is "a card" to `move_label` (hidden source and destination), so the
    // other two — public on the way out — may not be named beside it either.
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(vec![shown[0], hidden, shown[1]], Zone::Hand),
    );
    let line = last_log(&state);
    assert_eq!(
        line,
        "Alice moved 3 cards from their battlefield to the hand"
    );
    assert!(!line.contains(&hidden_name));
}

#[test]
fn going_face_down_in_a_batch_re_mints_each_card_and_every_patch_follows() {
    // Each card going face down out of a hidden hand is re-minted by its own move, partway
    // through the batch: the old ids are gone, the new ones land in list order in the creature
    // row, the actor's patch drops the old ids and shows the new cards, and Bob's patch never
    // sees an old id at all — only backs under the new ones.
    let (mut state, mut rng) = started(2);
    let hand: Vec<CardId> = seat_of(&state, ALICE).hand[..3].to_vec();
    let names: Vec<String> = hand
        .iter()
        .map(|id| card_of(&state, *id).def.name.clone())
        .collect();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCards {
            cards: hand.clone(),
            zone: Zone::Battlefield,
            placement: None,
            face_down: Some(true),
        },
    );
    assert_eq!(
        last_log(&state),
        "Alice moved 3 cards from their hand to the battlefield"
    );
    let olds: Vec<CardId> = out.changes.reminted.iter().map(|r| r.old).collect();
    assert_eq!(olds, hand, "each card re-minted once, in list order");
    let fresh: Vec<CardId> = out.changes.reminted.iter().map(|r| r.new).collect();
    assert_eq!(seat_of(&state, ALICE).battlefield, fresh);
    for (old, new) in hand.iter().zip(&fresh) {
        assert!(!state.cards.contains_key(old), "{old} survived");
        let card = card_of(&state, *new);
        assert!(card.face_down);
        assert!((card.y - 0.15).abs() < 1e-6, "the creature row");
        assert!(out.changes.cards.contains(new));
        assert!(!out.changes.cards.contains(old));
    }
    // The new ids are distinct slots.
    let mut spots: Vec<(u32, u32)> = fresh
        .iter()
        .map(|id| {
            (
                card_of(&state, *id).x.to_bits(),
                card_of(&state, *id).y.to_bits(),
            )
        })
        .collect();
    spots.sort();
    spots.dedup();
    assert_eq!(spots.len(), 3);

    let mine = view::patch_for(&state, &out.changes, Some(ALICE));
    for (old, new) in hand.iter().zip(&fresh) {
        assert!(mine.removed.contains(old));
        let seen = mine.cards.iter().find(|c| c.id == *new).expect("my card");
        assert!(seen.def.is_some(), "the controller sees its face-down card");
    }
    for viewer in [Some(BOB), None] {
        let theirs = view::patch_for(&state, &out.changes, viewer);
        for (old, new) in hand.iter().zip(&fresh) {
            assert!(!theirs.removed.contains(old), "{viewer:?} learns of {old}");
            assert!(theirs.cards.iter().all(|c| c.id != *old));
            let seen = theirs.cards.iter().find(|c| c.id == *new).expect("a back");
            assert!(seen.def.is_none());
        }
        for line in &theirs.log {
            for name in &names {
                assert!(!line.text.contains(name.as_str()));
            }
        }
    }
}

#[test]
fn a_batch_into_exile_face_down_follows_the_single_move_rule() {
    // `move_card`'s one rule (`going_face_down`): into exile face down, the actor the seat that
    // may look; out of a hidden hand, each card re-minted. The line says "face down".
    let (mut state, mut rng) = started(2);
    let two: Vec<CardId> = seat_of(&state, ALICE).hand[..2].to_vec();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCards {
            cards: two.clone(),
            zone: Zone::Exile,
            placement: None,
            face_down: Some(true),
        },
    );
    assert_eq!(
        last_log(&state),
        "Alice moved 2 cards from their hand to the exile face down"
    );
    // Followed by old id: the top placement moves the list backwards, the ids still land in
    // list order.
    let new_of = |old: CardId| {
        out.changes
            .reminted
            .iter()
            .find(|r| r.old == old)
            .expect("re-minted")
            .new
    };
    let fresh: Vec<CardId> = two.iter().map(|id| new_of(*id)).collect();
    assert_eq!(out.changes.reminted.len(), 2);
    assert_eq!(seat_of(&state, ALICE).exile, fresh, "first listed on top");
    for id in &fresh {
        let card = card_of(&state, *id);
        assert!(card.face_down);
        assert_eq!(card.visible_to, Some(ALICE));
    }
    // Bob can't move or count them; Alice moves them back to her hand in one batch.
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            BOB,
            batch(fresh.clone(), Zone::Graveyard)
        ),
        ActionError::NotYourCard
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(fresh.clone(), Zone::Hand),
    );
    assert_eq!(seat_of(&state, ALICE).hand.len(), 7);
    for id in &fresh {
        assert!(
            !state.cards.contains_key(id),
            "re-minted going back into hiding"
        );
    }
}

#[test]
fn more_than_the_naming_cap_is_a_count() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    act(&mut state, &mut rng, ALICE, batch(hand, Zone::Graveyard));
    assert_eq!(
        last_log(&state),
        "Alice moved 7 cards from their hand to the graveyard"
    );
    // Mixed sources, more than the cap: a count without a source.
    let (mut state, mut rng) = started(2);
    let mine = board(&mut state, &mut rng, 3);
    let mut cards = mine;
    cards.extend(seat_of(&state, ALICE).hand.iter().copied());
    act(&mut state, &mut rng, ALICE, batch(cards, Zone::Exile));
    assert_eq!(last_log(&state), "Alice moved 7 cards to the exile");
}

#[test]
fn a_batch_of_one_logs_exactly_what_move_card_logs() {
    for zone in [
        Zone::Graveyard,
        Zone::Library,
        Zone::Battlefield,
        Zone::Exile,
    ] {
        let (mut single, mut rng) = started(2);
        let (mut batched, mut rng2) = started(2);
        let id = seat_of(&single, ALICE).hand[0];
        act(&mut single, &mut rng, ALICE, mv(id, zone));
        act(&mut batched, &mut rng2, ALICE, batch(vec![id], zone));
        assert_eq!(last_log(&batched), last_log(&single), "{zone:?}");
        assert_eq!(batched, single, "{zone:?}: the same table either way");
    }
}

#[test]
fn placement_orders_the_moved_block() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    let (a, b, c) = (hand[0], hand[1], hand[2]);
    // Top: the first listed ends on top.
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![a, b], Zone::Graveyard, Placement::Top),
    );
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![a, b]);
    act(&mut state, &mut rng, ALICE, batch(vec![c], Zone::Graveyard));
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![c, a, b]);
    // Bottom: the last listed ends at the very bottom.
    let (d, e) = (hand[3], hand[4]);
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![d, e], Zone::Graveyard, Placement::Bottom),
    );
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![c, a, b, d, e]);
    // Library, both ways.
    let (f, g) = (hand[5], hand[6]);
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![f], Zone::Library, Placement::Bottom),
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![g], Zone::Library, Placement::Top),
    );
    let library = &seat_of(&state, ALICE).library;
    assert_eq!(library.first(), Some(&g));
    assert_eq!(library.last(), Some(&f));
    // Re-ordering within the graveyard: the same zone, the block back on top in list order.
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![e, d], Zone::Graveyard, Placement::Top),
    );
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![e, d, c, a, b]);
}

#[test]
fn battlefield_arrivals_never_share_a_slot() {
    let (mut state, mut rng) = started(2);
    // Draw up so a batch overflows one row's seven slots.
    act(&mut state, &mut rng, ALICE, Action::Draw { n: 6 });
    let hand = seat_of(&state, ALICE).hand.clone();
    assert_eq!(hand.len(), 13);
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(hand.clone(), Zone::Battlefield),
    );
    let mut spots: Vec<(u32, u32)> = hand
        .iter()
        .map(|id| {
            let c = card_of(&state, *id);
            assert_eq!(c.zone, Zone::Battlefield);
            (c.x.to_bits(), c.y.to_bits())
        })
        .collect();
    spots.sort();
    spots.dedup();
    assert_eq!(spots.len(), hand.len(), "every card its own slot");
    assert_eq!(seat_of(&state, ALICE).battlefield, hand, "in list order");
}

#[test]
fn graveyard_to_library_then_shuffle() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(hand.clone(), Zone::Graveyard),
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(hand.clone(), Zone::Library),
    );
    assert!(seat_of(&state, ALICE).graveyard.is_empty());
    assert_eq!(seat_of(&state, ALICE).library.len(), 20);
    // A public source would be named, but seven is past the naming cap.
    assert_eq!(
        last_log(&state),
        "Alice put 7 cards from their graveyard on top of their library"
    );
    let version = state.version;
    act(&mut state, &mut rng, ALICE, Action::Shuffle);
    assert_eq!(state.version, version + 1);
    let mut library = seat_of(&state, ALICE).library.clone();
    library.sort();
    let mut every: Vec<CardId> = state
        .cards
        .values()
        .filter(|c| c.owner == ALICE && !c.def.is_commander)
        .map(|c| c.id)
        .collect();
    every.sort();
    assert_eq!(library, every);
    // The shuffle re-minted the library: no id the table knew from the graveyard survives.
    for id in &hand {
        assert!(!state.cards.contains_key(id), "{id} survived the shuffle");
    }
}

#[test]
fn hand_to_graveyard_then_draw_seven() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(hand.clone(), Zone::Graveyard),
    );
    let top: Vec<CardId> = seat_of(&state, ALICE).library[..7].to_vec();
    act(&mut state, &mut rng, ALICE, Action::Draw { n: 7 });
    assert_eq!(seat_of(&state, ALICE).hand, top);
    assert_eq!(seat_of(&state, ALICE).graveyard.len(), 7);
    assert_eq!(seat_of(&state, ALICE).library.len(), 6);
    for id in &top {
        assert_eq!(card_of(&state, *id).zone, Zone::Hand);
    }
}

// ---------- tap_cards ----------

#[test]
fn tap_cards_is_all_or_nothing_and_logs_one_line() {
    let (mut state, mut rng) = started(2);
    let mine = board(&mut state, &mut rng, 3);
    let bobs = play_from_hand(&mut state, &mut rng, BOB, 0);
    let in_hand = seat_of(&state, ALICE).hand[0];
    let tap = |cards: Vec<CardId>| Action::TapCards {
        cards,
        tapped: true,
    };
    refused_cleanly(
        &mut state,
        &mut rng,
        tap(vec![mine[0], bobs]),
        ActionError::NotYourCard,
    );
    refused_cleanly(
        &mut state,
        &mut rng,
        tap(vec![mine[0], in_hand]),
        ActionError::WrongZone,
    );
    refused_cleanly(
        &mut state,
        &mut rng,
        tap(vec![mine[0], mine[0]]),
        ActionError::Invalid("those cards repeat"),
    );
    refused_cleanly(
        &mut state,
        &mut rng,
        tap(vec![]),
        ActionError::Invalid("no cards given"),
    );

    // One already tapped is fine.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Tap {
            card: mine[1],
            tapped: true,
        },
    );
    let version = state.version;
    let log_len = state.log.len();
    act(&mut state, &mut rng, ALICE, tap(mine.clone()));
    assert_eq!((state.version, state.log.len()), (version + 1, log_len + 1));
    for id in &mine {
        assert!(card_of(&state, *id).tapped);
    }
    let names: Vec<String> = mine
        .iter()
        .map(|id| card_of(&state, *id).def.name.clone())
        .collect();
    assert_eq!(
        last_log(&state),
        format!("Alice tapped {}, {} and {}", names[0], names[1], names[2])
    );
    // A batch of one is exactly `tap`'s line.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TapCards {
            cards: vec![mine[0]],
            tapped: false,
        },
    );
    assert_eq!(last_log(&state), format!("Alice untapped {}", names[0]));
}

#[test]
fn tap_cards_counts_past_the_cap_or_with_a_face_down_card() {
    let (mut state, mut rng) = started(2);
    act(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    let hand = seat_of(&state, ALICE).hand.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(hand.clone(), Zone::Battlefield),
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TapCards {
            cards: hand.clone(),
            tapped: true,
        },
    );
    assert_eq!(last_log(&state), "Alice tapped 8 cards");

    let hidden = hand[0];
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetFaceDown {
            card: hidden,
            face_down: true,
        },
    );
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TapCards {
            cards: vec![hand[1], hidden],
            tapped: false,
        },
    );
    assert_eq!(last_log(&state), "Alice untapped 2 cards");
}

// ---------- counter_cards ----------

#[test]
fn counter_cards_is_all_or_nothing_and_logs_one_line() {
    let (mut state, mut rng) = started(2);
    let mine = board(&mut state, &mut rng, 2);
    let bobs = play_from_hand(&mut state, &mut rng, BOB, 0);
    let counter = |cards: Vec<CardId>, name: &str, delta: i32| Action::CounterCards {
        cards,
        name: name.to_string(),
        delta,
    };
    refused_cleanly(
        &mut state,
        &mut rng,
        counter(vec![mine[0], bobs], "+1/+1", 1),
        ActionError::NotYourCard,
    );
    refused_cleanly(
        &mut state,
        &mut rng,
        counter(mine.clone(), "  ", 1),
        ActionError::Invalid("that counter name is out of bounds"),
    );
    refused_cleanly(
        &mut state,
        &mut rng,
        counter(mine.clone(), "+1/+1", i32::MIN),
        ActionError::Invalid("that counter change is out of bounds"),
    );
    refused_cleanly(
        &mut state,
        &mut rng,
        counter(vec![mine[0], mine[0]], "+1/+1", 1),
        ActionError::Invalid("those cards repeat"),
    );

    let names: Vec<String> = mine
        .iter()
        .map(|id| card_of(&state, *id).def.name.clone())
        .collect();
    let version = state.version;
    act(
        &mut state,
        &mut rng,
        ALICE,
        counter(mine.clone(), " +1/+1 ", 2),
    );
    assert_eq!(state.version, version + 1);
    for id in &mine {
        assert_eq!(card_of(&state, *id).counters.get("+1/+1"), Some(&2));
    }
    assert_eq!(
        last_log(&state),
        format!(
            "Alice added 2 +1/+1 counters on each of {} and {}",
            names[0], names[1]
        )
    );
    // Down past zero removes, as for one card.
    act(
        &mut state,
        &mut rng,
        ALICE,
        counter(mine.clone(), "+1/+1", -5),
    );
    for id in &mine {
        assert!(card_of(&state, *id).counters.is_empty());
    }
    // A batch of one is exactly `counter`'s line, total included.
    let (mut single, mut rng1) = (state.clone(), PlayRng::seeded(1));
    act(
        &mut state,
        &mut rng,
        ALICE,
        counter(vec![mine[0]], "charge", 3),
    );
    act(
        &mut single,
        &mut rng1,
        ALICE,
        Action::Counter {
            card: mine[0],
            name: "charge".to_string(),
            delta: 3,
        },
    );
    assert_eq!(last_log(&state), last_log(&single));
    assert_eq!(
        last_log(&state),
        format!("Alice added 3 charge counters on {} (3)", names[0])
    );
}

// ---------- redraw_hand ----------

#[test]
fn redraw_hand_draws_the_old_hands_size_and_says_what_it_did() {
    let (mut state, mut rng) = started(2);
    act(&mut state, &mut rng, ALICE, Action::Draw { n: 2 });
    act(&mut state, &mut rng, ALICE, Action::LookTop { n: 3 });
    assert!(!seat_of(&state, ALICE).peeked.is_empty());
    let version = state.version;
    let log_len = state.log.len();
    act(&mut state, &mut rng, ALICE, Action::RedrawHand { n: None });
    assert_eq!((state.version, state.log.len()), (version + 1, log_len + 1));
    assert_eq!(seat_of(&state, ALICE).hand.len(), 9);
    assert_eq!(seat_of(&state, ALICE).library.len(), 11);
    assert!(seat_of(&state, ALICE).peeked.is_empty());
    assert_eq!(
        last_log(&state),
        "Alice shuffled their hand into their library and drew 9 cards"
    );
    // An explicit n, clamped to the library.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::RedrawHand { n: Some(3) },
    );
    assert_eq!(seat_of(&state, ALICE).hand.len(), 3);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::RedrawHand { n: Some(30) },
    );
    assert_eq!(seat_of(&state, ALICE).hand.len(), 20);
    assert!(seat_of(&state, ALICE).library.is_empty());
    refused_cleanly(
        &mut state,
        &mut rng,
        Action::RedrawHand { n: Some(31) },
        ActionError::Invalid("that hand is too big"),
    );
}

#[test]
fn redraw_hand_with_an_empty_hand_is_a_shuffle() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    act(&mut state, &mut rng, ALICE, batch(hand, Zone::Graveyard));
    act(&mut state, &mut rng, ALICE, Action::RedrawHand { n: None });
    assert!(seat_of(&state, ALICE).hand.is_empty());
    assert_eq!(seat_of(&state, ALICE).library.len(), 13);
    assert_eq!(
        last_log(&state),
        "Alice shuffled their hand into their library and drew 0 cards"
    );
}

#[test]
fn mulligan_still_logs_as_a_mulligan() {
    let (mut state, mut rng) = started(2);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 6 },
    );
    assert_eq!(last_log(&state), "Alice mulliganed to 6 cards");
    assert_eq!(seat_of(&state, ALICE).hand.len(), 6);
}

#[test]
fn the_mirror_shape_of_the_batch_actions_on_the_wire() {
    let json = serde_json::to_value(Action::MoveCards {
        cards: vec![1, 2],
        zone: Zone::Graveyard,
        placement: Some(Placement::Bottom),
        face_down: Some(false),
    })
    .unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "type": "move_cards", "cards": [1, 2], "zone": "graveyard",
            "placement": "bottom", "face_down": false
        })
    );
    let parsed: Action =
        serde_json::from_value(serde_json::json!({ "type": "redraw_hand", "n": null })).unwrap();
    assert_eq!(parsed, Action::RedrawHand { n: None });
    let parsed: Action = serde_json::from_value(
        serde_json::json!({ "type": "tap_cards", "cards": [3], "tapped": true }),
    )
    .unwrap();
    assert_eq!(
        parsed,
        Action::TapCards {
            cards: vec![3],
            tapped: true
        }
    );
    let parsed: Action = serde_json::from_value(serde_json::json!({
        "type": "counter_cards", "cards": [3, 4], "name": "+1/+1", "delta": 1
    }))
    .unwrap();
    assert_eq!(
        parsed,
        Action::CounterCards {
            cards: vec![3, 4],
            name: "+1/+1".to_string(),
            delta: 1
        }
    );
}

// ---------- Reconciled with the sideboard, `from_top`, re-minting and no-op counters ----------

#[test]
fn a_batch_checks_the_sideboard_rules_of_every_card_before_moving_any() {
    let (mut state, mut rng) = started(2);
    // Bob's sideboard card, and a permanent of Bob's that Alice has taken.
    let bobs_side = seat_of(&state, BOB).hand[0];
    act(&mut state, &mut rng, BOB, mv(bobs_side, Zone::Sideboard));
    let borrowed = play_from_hand(&mut state, &mut rng, BOB, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: borrowed,
            x: None,
            y: None,
        },
    );
    act(&mut state, &mut rng, ALICE, token("Soldier", 1));
    let soldier = tokens_of(&state, "Soldier")[0];
    let mine = seat_of(&state, ALICE).hand[0];

    // A token, last: nothing moves.
    let err = fails(
        &mut state.clone(),
        &mut rng,
        ALICE,
        batch(vec![mine, soldier], Zone::Sideboard),
    );
    assert!(matches!(err, ActionError::NotSideboardable(_)), "{err:?}");
    let before = state.clone();
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            batch(vec![mine, soldier], Zone::Sideboard)
        ),
        ActionError::NotSideboardable(_)
    ));
    assert!(matches!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            batch(vec![mine, borrowed], Zone::Sideboard)
        ),
        ActionError::NotSideboardable(_)
    ));
    // Another seat's sideboard id reads exactly like a made-up one, wherever it is going.
    for zone in [Zone::Graveyard, Zone::Sideboard] {
        assert_eq!(
            fails(
                &mut state,
                &mut rng,
                ALICE,
                batch(vec![mine, bobs_side], zone)
            ),
            ActionError::NoSuchCard
        );
        assert_eq!(
            fails(
                &mut state,
                &mut rng,
                ALICE,
                batch(vec![mine, 4_000_000_001], zone)
            ),
            ActionError::NoSuchCard
        );
    }
    assert_eq!(state, before, "every refusal left the table as it was");

    // Two of Alice's own hand cards go in, as a count, and vanish from Bob's view.
    let two: Vec<CardId> = seat_of(&state, ALICE).hand[..2].to_vec();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        batch(two.clone(), Zone::Sideboard),
    );
    assert_eq!(seat_of(&state, ALICE).sideboard, two);
    assert_eq!(
        last_log(&state),
        "Alice moved 2 cards from their hand to the sideboard"
    );
    let bobs = view::patch_for(&state, &out.changes, Some(BOB));
    for id in &two {
        assert!(bobs.removed.contains(id));
        assert!(bobs.cards.iter().all(|c| c.id != *id));
    }
}

#[test]
fn from_top_puts_the_block_in_at_that_depth_in_list_order() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    let library = seat_of(&state, ALICE).library.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![hand[0], hand[1]], Zone::Library, Placement::FromTop(3)),
    );
    let now_library = &seat_of(&state, ALICE).library;
    assert_eq!(&now_library[..2], &library[..2]);
    assert_eq!(&now_library[2..4], &[hand[0], hand[1]]);
    assert_eq!(&now_library[4..], &library[2..]);
    assert_eq!(
        last_log(&state),
        "Alice put 2 cards from their hand 3rd from the top of their library"
    );
    // Deeper than the library: the block lands at the bottom, still in list order.
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(
            vec![hand[2], hand[3]],
            Zone::Library,
            Placement::FromTop(300),
        ),
    );
    let now_library = &seat_of(&state, ALICE).library;
    assert_eq!(&now_library[now_library.len() - 2..], &[hand[2], hand[3]]);
    // Into a graveyard by name.
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(vec![hand[4], hand[5]], Zone::Graveyard),
    );
    let six = hand[6];
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![six], Zone::Graveyard, Placement::FromTop(2)),
    );
    assert_eq!(
        seat_of(&state, ALICE).graveyard,
        vec![hand[4], six, hand[5]]
    );
    // A depth of 0 is refused like a single move's.
    let back = vec![hand[4], hand[5]];
    refused_cleanly(
        &mut state,
        &mut rng,
        batch_at(back, Zone::Exile, Placement::FromTop(0)),
        ActionError::Invalid("a position from the top is between 1 and 400"),
    );
}

#[test]
fn from_top_counts_in_the_zone_without_the_batchs_own_cards_one_run_per_owner() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    let [a, b, c, d] = [hand[0], hand[1], hand[2], hand[3]];
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(vec![a, b, c, d], Zone::Graveyard),
    );
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![a, b, c, d]);
    // Cards already in the destination: the block lands contiguous, in list order, the first
    // listed 3rd from the top of the pile as it stands without them — [C, D] + [A, B].
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![a, b], Zone::Graveyard, Placement::FromTop(3)),
    );
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![c, d, a, b]);
    // Listed in the other order, from deeper in the pile, beside a card from elsewhere.
    let e = hand[4];
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![b, e, c], Zone::Graveyard, Placement::FromTop(2)),
    );
    assert_eq!(seat_of(&state, ALICE).graveyard, vec![d, b, e, c, a]);

    // Different owners' libraries: each owner's cards are their own run from depth n.
    let a1 = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let a2 = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let b1 = play_from_hand(&mut state, &mut rng, BOB, 0);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TakeControl {
            card: b1,
            x: None,
            y: None,
        },
    );
    let alice_before = seat_of(&state, ALICE).library.clone();
    let bob_before = seat_of(&state, BOB).library.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch_at(vec![a1, b1, a2], Zone::Library, Placement::FromTop(2)),
    );
    let alice = &seat_of(&state, ALICE).library;
    assert_eq!(alice[0], alice_before[0]);
    assert_eq!(&alice[1..3], &[a1, a2]);
    assert_eq!(&alice[3..], &alice_before[1..]);
    let bob = &seat_of(&state, BOB).library;
    assert_eq!(bob[0], bob_before[0]);
    assert_eq!(bob[1], b1);
    assert_eq!(&bob[2..], &bob_before[1..]);
    assert_eq!(
        last_log(&state),
        format!(
            "Alice put {}, {} and {} 2nd from the top of their owners' library",
            name_of(&state, a1),
            name_of(&state, b1),
            name_of(&state, a2)
        )
    );
}

#[test]
fn a_batch_of_one_from_top_logs_exactly_what_move_card_logs() {
    let (mut single, mut rng) = started(2);
    let (mut batched, mut rng2) = started(2);
    let id = seat_of(&single, ALICE).hand[0];
    act(
        &mut single,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: id,
            zone: Zone::Library,
            placement: Some(Placement::FromTop(4)),
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    );
    act(
        &mut batched,
        &mut rng2,
        ALICE,
        batch_at(vec![id], Zone::Library, Placement::FromTop(4)),
    );
    assert_eq!(last_log(&batched), last_log(&single));
    assert_eq!(batched, single);
}

#[test]
fn redraw_hand_re_mints_every_id_like_a_mulligan() {
    let (mut state, mut rng) = started(2);
    let old_hand = seat_of(&state, ALICE).hand.clone();
    let old_library = seat_of(&state, ALICE).library.clone();
    let out = act(&mut state, &mut rng, ALICE, Action::RedrawHand { n: None });
    let seat = seat_of(&state, ALICE);
    assert_eq!(seat.hand.len(), 7);
    for id in old_hand.iter().chain(old_library.iter()) {
        assert!(!state.cards.contains_key(id), "{id} survived the redraw");
        assert!(!seat.hand.contains(id) && !seat.library.contains(id));
    }
    // Bob is told the old hand left (its ids are gone), never what the new one is.
    let bobs = view::patch_for(&state, &out.changes, Some(BOB));
    for id in &old_hand {
        assert!(bobs.removed.contains(id));
    }
    for id in &seat_of(&state, ALICE).hand {
        assert!(bobs.cards.iter().all(|c| c.id != *id));
    }
}

#[test]
fn counter_cards_skips_a_card_it_would_not_change_and_refuses_only_when_none_change() {
    let (mut state, mut rng) = started(2);
    let mine = board(&mut state, &mut rng, 3);
    let minus = |cards: Vec<CardId>| Action::CounterCards {
        cards,
        name: "+1/+1".to_string(),
        delta: -1,
    };
    // None has the counter: refused with the single `counter`'s own message.
    refused_cleanly(
        &mut state,
        &mut rng,
        minus(mine.clone()),
        ActionError::Invalid("that card has none of that counter to remove"),
    );
    let single = fails(
        &mut state,
        &mut rng,
        ALICE,
        Action::Counter {
            card: mine[0],
            name: "+1/+1".to_string(),
            delta: -1,
        },
    );
    assert_eq!(
        single,
        ActionError::Invalid("that card has none of that counter to remove")
    );
    // One of the three has two: only it changes, and the line is `counter`'s own.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Counter {
            card: mine[1],
            name: "+1/+1".to_string(),
            delta: 2,
        },
    );
    let version = state.version;
    let out = act(&mut state, &mut rng, ALICE, minus(mine.clone()));
    assert_eq!(state.version, version + 1);
    assert_eq!(card_of(&state, mine[1]).counters.get("+1/+1"), Some(&1));
    assert!(card_of(&state, mine[0]).counters.is_empty());
    assert_eq!(
        out.changes.cards.iter().copied().collect::<Vec<_>>(),
        vec![mine[1]]
    );
    let name = card_of(&state, mine[1]).def.name.clone();
    assert_eq!(
        last_log(&state),
        format!("Alice removed 1 +1/+1 counter on {name} (1)")
    );
}

#[test]
fn tap_cards_like_tap_does_not_refuse_a_card_already_tapped() {
    let (mut state, mut rng) = started(2);
    let mine = board(&mut state, &mut rng, 1);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Tap {
            card: mine[0],
            tapped: true,
        },
    );
    let single = last_log(&state);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::TapCards {
            cards: mine.clone(),
            tapped: true,
        },
    );
    assert_eq!(last_log(&state), single);
}

#[test]
fn counter_cards_answers_each_card_exactly_as_counter_does() {
    // #794's tracker rule, per card: public zones off the battlefield count; a hand card is
    // `wrong_zone`, another seat's unrevealed hand card `no_such_card`, a face-down exiled card
    // `wrong_zone` to its owner and `not_your_card` to anyone else — the batch answers the very
    // error the single `counter` answers for that card, and changes nothing.
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(vec![hand[0], hand[1]], Zone::Graveyard),
    );
    let graveyard = seat_of(&state, ALICE).graveyard.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: hand[2],
            zone: Zone::Exile,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
            face: None,
        },
    );
    let exiled = seat_of(&state, ALICE).exile[0];
    let bobs_hand = seat_of(&state, BOB).hand[0];
    let counter = |card: CardId| Action::Counter {
        card,
        name: "time".to_string(),
        delta: 1,
    };
    let counters = |cards: Vec<CardId>| Action::CounterCards {
        cards,
        name: "time".to_string(),
        delta: 1,
    };
    for (actor, odd) in [
        (ALICE, hand[3]),
        (ALICE, bobs_hand),
        (ALICE, exiled),
        (BOB, exiled),
    ] {
        let single = fails(&mut state.clone(), &mut rng, actor, counter(odd));
        let before = state.clone();
        let mut cards = if actor == ALICE {
            graveyard.clone()
        } else {
            vec![]
        };
        cards.push(odd);
        assert_eq!(fails(&mut state, &mut rng, actor, counters(cards)), single);
        assert_eq!(state, before);
    }
    // Two graveyard cards (a public zone off the battlefield) take a time counter each.
    act(&mut state, &mut rng, ALICE, counters(graveyard.clone()));
    for id in &graveyard {
        assert_eq!(card_of(&state, *id).counters.get("time"), Some(&1));
    }
    assert!(last_log(&state).starts_with("Alice added 1 time counter on each of "));
}

// ---------- Hands shown and revealed (#791): a batch is N single moves, per viewer ----------

const VIEWERS: [Option<SeatId>; 4] = [Some(ALICE), Some(BOB), Some(CARA), None];

/// Three seats; Alice's hand: [0] revealed to the table, [1] shown to Bob alone, [2] shown to
/// Cara alone, [3] unshown. Answers the table and those four ids.
fn shown_hand() -> (RoomState, PlayRng, Vec<CardId>) {
    let (mut state, mut rng) = started(3);
    let hand: Vec<CardId> = seat_of(&state, ALICE).hand[..4].to_vec();
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: hand[0],
            revealed: true,
        },
    );
    for (card, seat) in [(hand[1], BOB), (hand[2], CARA)] {
        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::ShowHand {
                seat,
                cards: Some(vec![card]),
                shown: true,
            },
        );
    }
    (state, rng, hand)
}

/// A snapshot with what legitimately differs between one action and N (the version, the log)
/// blanked.
fn comparable(state: &RoomState, viewer: Option<SeatId>) -> crate::play::types::Snapshot {
    let mut snap = view::snapshot_for(state, viewer);
    snap.version = 0;
    snap.log.clear();
    snap
}

#[test]
fn a_batch_of_shown_and_revealed_hand_cards_is_n_single_moves_to_every_viewer() {
    // For each destination: the batch on one table, the same cards moved one at a time on an
    // identical one (in the order the batch itself moves them, so the RNG — and so every
    // re-minted id — matches). Every viewer, a spectator included, ends with the same view,
    // and the batch's one patch per viewer carries exactly the ids the N patches carried
    // together — each card's own conceal, re-mint and private `held_by` widening, never one
    // card's to another card's viewers.
    for (zone, face_down) in [
        (Zone::Graveyard, None),
        (Zone::Library, None),
        (Zone::Exile, Some(true)),
    ] {
        let (mut batched, mut rng_b, hand) = shown_hand();
        let (mut single, mut rng_s, _) = shown_hand();

        let out = act(
            &mut batched,
            &mut rng_b,
            ALICE,
            Action::MoveCards {
                cards: hand.clone(),
                zone,
                placement: None,
                face_down,
            },
        );
        // A top placement into an ordered zone moves the list last-first.
        let mut singles = Vec::new();
        for id in hand.iter().rev() {
            singles.push(act(
                &mut single,
                &mut rng_s,
                ALICE,
                Action::MoveCard {
                    card: *id,
                    zone,
                    placement: None,
                    x: None,
                    y: None,
                    face_down,
                    face: None,
                },
            ));
        }

        for viewer in VIEWERS.iter() {
            assert_eq!(
                comparable(&batched, *viewer),
                comparable(&single, *viewer),
                "{zone:?} as {viewer:?}"
            );
            let patch = view::patch_for(&batched, &out.changes, *viewer);
            let mut want_cards = std::collections::BTreeSet::new();
            let mut want_removed = std::collections::BTreeSet::new();
            // Replay the singles' patches against the single table's final state: each card
            // moved once and nothing else changed, so its final view is what its patch showed.
            for one in &singles {
                let p = view::patch_for(&single, &one.changes, *viewer);
                want_cards.extend(p.cards.iter().map(|c| c.id));
                want_removed.extend(p.removed.iter().copied());
            }
            let got_cards: std::collections::BTreeSet<CardId> =
                patch.cards.iter().map(|c| c.id).collect();
            let got_removed: std::collections::BTreeSet<CardId> =
                patch.removed.iter().copied().collect();
            assert_eq!(got_cards, want_cards, "{zone:?} cards as {viewer:?}");
            assert_eq!(got_removed, want_removed, "{zone:?} removed as {viewer:?}");
            // (`removed` may name an id this viewer never saw — a changed card it can't see is
            // `removed` to it, indistinguishable from one leaving the table: `patch_for`'s rule
            // for a single move too, and the equality above pins the batch to exactly that.)
            // Everything shown is in its view now.
            let now: std::collections::BTreeSet<CardId> = comparable(&batched, *viewer)
                .cards
                .iter()
                .map(|c| c.id)
                .collect();
            for id in &got_cards {
                assert!(now.contains(id), "{zone:?}: {viewer:?} shown {id}");
            }
        }

        // The private shows specifically: into exile face down, the card shown to Bob is
        // re-minted and its old id goes to Bob (and Alice), never to Cara or a spectator —
        // and the card shown to Cara the other way round.
        if zone == Zone::Exile {
            for (old, told, untold) in [(hand[1], BOB, CARA), (hand[2], CARA, BOB)] {
                assert!(out.changes.reminted.iter().any(|r| r.old == old));
                let told_patch = view::patch_for(&batched, &out.changes, Some(told));
                assert!(told_patch.removed.contains(&old), "{told} holds {old}");
                for viewer in [Some(untold), None] {
                    let p = view::patch_for(&batched, &out.changes, viewer);
                    assert!(!p.removed.contains(&old), "{viewer:?} learns of {old}");
                }
            }
            // The revealed card was watched going down: it keeps its id.
            assert!(out.changes.reminted.iter().all(|r| r.old != hand[0]));
        }
        // Every moved card is concealed wherever it went.
        for card in batched.cards.values() {
            assert!(card.shown_to.is_empty() && !card.revealed, "{zone:?}");
        }
    }
}

#[test]
fn redraw_hand_with_shown_and_revealed_cards_is_a_mulligan_to_every_viewer() {
    let (mut redrawn, mut rng_r, _) = shown_hand();
    let (mut mulled, mut rng_m, _) = shown_hand();
    let a = act(
        &mut redrawn,
        &mut rng_r,
        ALICE,
        Action::RedrawHand { n: Some(7) },
    );
    let b = act(
        &mut mulled,
        &mut rng_m,
        ALICE,
        Action::Mulligan { hand_size: 7 },
    );
    for viewer in VIEWERS {
        assert_eq!(comparable(&redrawn, viewer), comparable(&mulled, viewer));
        assert_eq!(
            view::patch_for(&redrawn, &a.changes, viewer).removed,
            view::patch_for(&mulled, &b.changes, viewer).removed
        );
    }
    for card in redrawn.cards.values() {
        assert!(card.shown_to.is_empty() && !card.revealed);
    }
}

#[test]
fn a_revealed_hand_card_is_named_like_move_card_names_it() {
    // Revealed or not, a hand card going somewhere public is named and one going somewhere
    // hidden is "a card" — `move_label`'s rule (`log::move_name`, which the batch asks too): so a batch of a
    // revealed and an unrevealed card to the graveyard names both, and to the library counts.
    let (mut state, mut rng, hand) = shown_hand();
    let names: Vec<String> = hand
        .iter()
        .map(|id| card_of(&state, *id).def.name.clone())
        .collect();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(vec![hand[0], hand[3]], Zone::Graveyard),
    );
    assert_eq!(
        last_log(&state),
        format!("Alice moved {} and {} to the graveyard", names[0], names[3])
    );
    let (mut state, mut rng, hand) = shown_hand();
    act(
        &mut state,
        &mut rng,
        ALICE,
        batch(vec![hand[0], hand[1]], Zone::Library),
    );
    assert_eq!(
        last_log(&state),
        "Alice put 2 cards from their hand on top of their library"
    );
}

#[test]
fn counter_cards_refuses_whole_when_one_card_is_at_its_cap_of_names() {
    use crate::play::types::MAX_CARD_COUNTERS;
    let (mut state, mut rng) = started(2);
    let cards = board(&mut state, &mut rng, 2);
    for n in 0..MAX_CARD_COUNTERS {
        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::Counter {
                card: cards[0],
                name: format!("kind {n}"),
                delta: 1,
            },
        );
    }
    let counter_both = |name: &str| Action::CounterCards {
        cards: cards.clone(),
        name: name.to_string(),
        delta: 1,
    };
    // A new name: the full card would change, so it is a refusal, never a skip — nothing at
    // all is written, the other card included.
    refused_cleanly(
        &mut state,
        &mut rng,
        counter_both("one too many"),
        ActionError::Invalid("a card can carry at most 12 kinds of counter"),
    );
    // A new name out of bounds refuses whole too.
    refused_cleanly(
        &mut state,
        &mut rng,
        counter_both("poi\u{7}son"),
        ActionError::Invalid("that counter name is out of bounds"),
    );
    // A name the full card already carries moves on both.
    act(&mut state, &mut rng, ALICE, counter_both("kind 2"));
    assert_eq!(card_of(&state, cards[0]).counters.get("kind 2"), Some(&2));
    assert_eq!(card_of(&state, cards[1]).counters.get("kind 2"), Some(&1));
}

// ---------- How many tokens a seat may own ----------

fn live_tokens(state: &RoomState, seat: SeatId) -> usize {
    state
        .cards
        .values()
        .filter(|c| c.def.is_token && c.owner == seat && c.zone == Zone::Battlefield)
        .count()
}

#[test]
fn a_seat_owns_at_most_four_hundred_live_tokens_copies_included() {
    use crate::play::engine::MAX_SEAT_TOKENS;
    assert_eq!(MAX_SEAT_TOKENS, 400, "the cap's refusal message says 400");
    let (mut state, mut rng) = started(2);
    let own = play_from_hand(&mut state, &mut rng, ALICE, 0);
    // 19 × 20 = 380, then a copy, then 19 more: 400 exactly.
    for _ in 0..19 {
        act(&mut state, &mut rng, ALICE, token("Soldier", 20));
    }
    act(&mut state, &mut rng, ALICE, Action::CloneCard { card: own });
    act(&mut state, &mut rng, ALICE, token("Soldier", 19));
    assert_eq!(live_tokens(&state, ALICE), MAX_SEAT_TOKENS);
    let full = ActionError::Invalid("a seat can have at most 400 tokens on the table");
    refused_cleanly(&mut state, &mut rng, token("Soldier", 1), full.clone());
    refused_cleanly(
        &mut state,
        &mut rng,
        Action::CloneCard { card: own },
        full.clone(),
    );
    // A token handed to another seat is still its owner's.
    let soldier = tokens_of(&state, "Soldier")[0];
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::GiveControl {
            card: soldier,
            to: BOB,
        },
    );
    refused_cleanly(&mut state, &mut rng, token("Soldier", 1), full);
    // The cap is per seat: Bob makes his own.
    act(&mut state, &mut rng, BOB, token("Spirit", 20));
    // A token leaving the battlefield ceases to exist, which frees its room (Bob controls
    // the borrowed one now: he sends it home — to nowhere).
    act(&mut state, &mut rng, BOB, mv(soldier, Zone::Graveyard));
    assert_eq!(live_tokens(&state, ALICE), MAX_SEAT_TOKENS - 1);
    act(&mut state, &mut rng, ALICE, token("Soldier", 1));
    // A request that would cross the cap is refused whole, never cut short.
    let three = tokens_of(&state, "Soldier")[..3].to_vec();
    act(&mut state, &mut rng, ALICE, batch(three, Zone::Exile));
    refused_cleanly(
        &mut state,
        &mut rng,
        token("Soldier", 4),
        ActionError::Invalid("a seat can have at most 400 tokens on the table"),
    );
    act(&mut state, &mut rng, ALICE, token("Soldier", 3));
    assert_eq!(live_tokens(&state, ALICE), MAX_SEAT_TOKENS);
}

#[test]
fn a_looker_moving_another_seats_face_down_exile_says_whose_exile() {
    let (mut state, mut rng) = started(2);
    // Two of Bob's permanents, taken and exiled face down by Alice: they wait in Bob's exile,
    // Alice the one seat that may look.
    let mut exiled = Vec::new();
    for _ in 0..2 {
        let id = play_from_hand(&mut state, &mut rng, BOB, 0);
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
        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::MoveCard {
                card: id,
                zone: Zone::Exile,
                placement: None,
                x: None,
                y: None,
                face_down: Some(true),
                face: None,
            },
        );
        let card = card_of(&state, id);
        assert!(card.face_down && card.visible_to == Some(ALICE) && card.owner == BOB);
        exiled.push(id);
    }
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCards {
            cards: exiled,
            zone: Zone::Battlefield,
            placement: None,
            face_down: Some(true),
        },
    );
    assert_eq!(
        last_log(&state),
        "Alice moved 2 cards from Bob's exile to the battlefield"
    );
}
