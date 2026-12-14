//! The randomness at the table: dice (several at once), a coin, cards at random from the
//! actor's hand, a card at random from a public pile, a player at random. Every outcome is
//! drawn by the engine from the seeded [`PlayRng`] and announced in one `random` log line;
//! these tests pin the bounds, the wording, that nothing the brief says stays put moves,
//! that a pick never leaks a hidden card, and — over fixed seeds — that the draws vary and
//! favour no position.

use std::collections::{BTreeMap, BTreeSet};

use super::{ALICE, BOB, CARA, act, card_of, fails, last_log, lobby, mv, seat_of, started};
use crate::play::engine::{self, ActionError};
use crate::play::rng::PlayRng;
use crate::play::types::{Action, CardId, LogKind, RandomHandOutcome, RoomState, SeatId, Zone};
use crate::play::view;

fn roll(sides: u32, count: Option<u32>) -> Action {
    Action::Roll { sides, count }
}

fn from_hand(count: u32, outcome: RandomHandOutcome) -> Action {
    Action::RandomFromHand { count, outcome }
}

fn pick_card(seat: SeatId, zone: Zone, cards: Option<Vec<CardId>>) -> Action {
    Action::RandomCard { seat, zone, cards }
}

fn last_kind(state: &RoomState) -> LogKind {
    state.log.last().expect("a log entry").kind
}

/// The entries the last accepted action appended.
fn new_lines(state: &RoomState, out: &engine::Outcome) -> Vec<String> {
    state.log[out.changes.log_from..]
        .iter()
        .map(|e| e.text.clone())
        .collect()
}

/// Put the first `n` cards of `seat`'s hand into its graveyard (the last one ends on top).
fn bin_from_hand(state: &mut RoomState, rng: &mut PlayRng, seat: SeatId, n: usize) -> Vec<CardId> {
    let ids: Vec<CardId> = seat_of(state, seat).hand[0..n].to_vec();
    for id in &ids {
        act(state, rng, seat, mv(*id, Zone::Graveyard));
    }
    ids
}

/// The table minus what any accepted action changes (version and log), to show that an
/// announcement moved nothing.
fn without_log(state: &RoomState) -> RoomState {
    let mut copy = state.clone();
    copy.version = 0;
    copy.log.clear();
    copy.next_log_id = 0;
    copy
}

// ---------- roll ----------

#[test]
fn a_roll_without_a_count_is_one_die_in_the_old_wording() {
    let parsed: Action =
        serde_json::from_value(serde_json::json!({ "type": "roll", "sides": 6 })).unwrap();
    assert_eq!(parsed, roll(6, None));
    // …and a single die never grows a `count` on the way out.
    assert_eq!(
        serde_json::to_value(&parsed).unwrap(),
        serde_json::json!({ "type": "roll", "sides": 6 })
    );

    let (mut state, mut rng) = started(2);
    let version = state.version;
    let out = act(&mut state, &mut rng, ALICE, parsed);
    let lines = new_lines(&state, &out);
    assert_eq!(lines.len(), 1);
    let value: u32 = lines[0]
        .strip_prefix("Alice rolled a d6: ")
        .and_then(|v| v.parse().ok())
        .expect("the old wording");
    assert!((1..=6).contains(&value));
    assert_eq!(last_kind(&state), LogKind::Random);
    assert_eq!(state.version, version + 1);

    act(&mut state, &mut rng, ALICE, roll(6, Some(1)));
    assert!(last_log(&state).starts_with("Alice rolled a d6: "));
}

#[test]
fn several_dice_are_one_line_with_each_result_and_the_total() {
    let (mut state, mut rng) = started(2);
    for _ in 0..20 {
        let version = state.version;
        let out = act(&mut state, &mut rng, ALICE, roll(6, Some(3)));
        let lines = new_lines(&state, &out);
        assert_eq!(lines.len(), 1, "one action, one line");
        assert_eq!(state.version, version + 1);
        let rest = lines[0]
            .strip_prefix("Alice rolled 3d6: ")
            .expect("the dice wording");
        let (each, total) = rest.split_once(" (total ").expect("a total");
        let values: Vec<u32> = each.split(", ").map(|v| v.parse().unwrap()).collect();
        assert_eq!(values.len(), 3);
        assert!(values.iter().all(|v| (1..=6).contains(v)), "{rest}");
        let total: u32 = total.trim_end_matches(')').parse().unwrap();
        assert_eq!(total, values.iter().sum::<u32>(), "{rest}");
        assert_eq!(last_kind(&state), LogKind::Random);
    }
}

#[test]
fn roll_bounds_are_refused_before_anything_is_drawn() {
    let (mut state, mut rng) = started(2);
    let snapshot = state.clone();
    let cases = [
        roll(6, Some(0)),
        roll(6, Some(engine::MAX_DICE + 1)),
        roll(1, Some(2)),
        roll(1001, Some(2)),
        roll(1, None),
    ];
    for action in cases {
        assert!(
            matches!(
                fails(&mut state, &mut rng, ALICE, action.clone()),
                ActionError::Invalid(_)
            ),
            "{action:?}"
        );
        assert_eq!(state, snapshot, "{action:?} changed the table");
    }
    act(
        &mut state,
        &mut rng,
        ALICE,
        roll(1000, Some(engine::MAX_DICE)),
    );
    assert!(last_log(&state).starts_with("Alice rolled 20d1000: "));
}

#[test]
fn roll_results_vary_across_seeds() {
    let mut seen = BTreeSet::new();
    for seed in 0..16 {
        let (mut state, _) = started(2);
        let mut rng = PlayRng::seeded(seed);
        act(&mut state, &mut rng, ALICE, roll(20, Some(2)));
        seen.insert(last_log(&state));
    }
    assert!(seen.len() > 1, "sixteen seeds all rolled {seen:?}");
}

#[test]
fn a_coin_flip_is_a_random_line_too() {
    let (mut state, mut rng) = started(2);
    act(&mut state, &mut rng, ALICE, Action::FlipCoin);
    assert_eq!(last_kind(&state), LogKind::Random);
}

// ---------- random_from_hand ----------

#[test]
fn a_random_discard_moves_exactly_n_distinct_cards_in_one_line() {
    let (mut state, mut rng) = started(2);
    let hand: Vec<CardId> = seat_of(&state, ALICE).hand.clone();
    let version = state.version;
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        from_hand(2, RandomHandOutcome::Discard),
    );
    let alice = seat_of(&state, ALICE);
    assert_eq!(alice.hand.len(), 5);
    assert_eq!(alice.graveyard.len(), 2);
    let binned: BTreeSet<CardId> = alice.graveyard.iter().copied().collect();
    assert_eq!(binned.len(), 2, "two distinct cards");
    assert!(binned.iter().all(|id| hand.contains(id)), "from the hand");
    assert!(alice.hand.iter().all(|id| !binned.contains(id)));
    for id in &binned {
        assert_eq!(card_of(&state, *id).zone, Zone::Graveyard);
    }
    assert_eq!(state.version, version + 1);
    let lines = new_lines(&state, &out);
    assert_eq!(lines.len(), 1, "one action, one line");
    // Named in the order drawn — the first drawn went down first, so it is under the second.
    let names: Vec<String> = alice
        .graveyard
        .iter()
        .rev()
        .map(|id| card_of(&state, *id).def.name.clone())
        .collect();
    assert_eq!(
        lines[0],
        format!("Alice discarded 2 cards at random: {}", names.join(", "))
    );
    assert_eq!(last_kind(&state), LogKind::Random);
    assert!(out.changes.seats.contains(&ALICE));
    assert!(binned.iter().all(|id| out.changes.cards.contains(id)));
}

#[test]
fn one_random_discard_says_a_card() {
    let (mut state, mut rng) = started(2);
    act(
        &mut state,
        &mut rng,
        ALICE,
        from_hand(1, RandomHandOutcome::Discard),
    );
    let top = seat_of(&state, ALICE).graveyard[0];
    assert_eq!(
        last_log(&state),
        format!(
            "Alice discarded a card at random: {}",
            card_of(&state, top).def.name
        )
    );
}

#[test]
fn random_discards_vary_across_seeds() {
    let mut picks = BTreeSet::new();
    for seed in 0..16 {
        let (mut state, _) = started(2);
        let mut rng = PlayRng::seeded(seed);
        let hand = seat_of(&state, ALICE).hand.clone();
        act(
            &mut state,
            &mut rng,
            ALICE,
            from_hand(2, RandomHandOutcome::Discard),
        );
        let mut at: Vec<usize> = seat_of(&state, ALICE)
            .graveyard
            .iter()
            .map(|id| hand.iter().position(|h| h == id).unwrap())
            .collect();
        at.sort_unstable();
        picks.insert(at);
    }
    assert!(picks.len() > 1, "sixteen seeds all picked {picks:?}");
}

#[test]
fn a_random_discard_favours_no_position_in_the_hand() {
    // 700 seeded draws of one card from the same seven-card hand: every position turns up,
    // each within a loose ±50% of the expected 100 — no lean toward the first card.
    let mut counts = [0u32; 7];
    for seed in 0..700 {
        let (mut state, _) = started(2);
        let mut rng = PlayRng::seeded(seed);
        let hand = seat_of(&state, ALICE).hand.clone();
        assert_eq!(hand.len(), 7);
        act(
            &mut state,
            &mut rng,
            ALICE,
            from_hand(1, RandomHandOutcome::Discard),
        );
        let gone = seat_of(&state, ALICE).graveyard[0];
        counts[hand.iter().position(|id| *id == gone).unwrap()] += 1;
    }
    assert!(counts.iter().all(|c| (50..=150).contains(c)), "{counts:?}");
}

#[test]
fn more_than_the_hand_takes_the_whole_hand_and_says_how_many_moved() {
    let (mut state, mut rng) = started(2);
    act(
        &mut state,
        &mut rng,
        ALICE,
        from_hand(engine::MAX_RANDOM_CARDS, RandomHandOutcome::Discard),
    );
    let alice = seat_of(&state, ALICE);
    assert!(alice.hand.is_empty());
    assert_eq!(alice.graveyard.len(), 7);
    assert!(last_log(&state).starts_with("Alice discarded 7 cards at random: "));
}

#[test]
fn an_empty_hand_or_a_count_out_of_bounds_is_refused_and_changes_nothing() {
    let (mut state, mut rng) = started(2);
    let snapshot = state.clone();
    for count in [0, engine::MAX_RANDOM_CARDS + 1] {
        assert_eq!(
            fails(
                &mut state,
                &mut rng,
                ALICE,
                from_hand(count, RandomHandOutcome::Reveal)
            ),
            ActionError::Invalid("pick between 1 and 20 cards at random")
        );
        assert_eq!(state, snapshot);
    }
    act(
        &mut state,
        &mut rng,
        ALICE,
        from_hand(7, RandomHandOutcome::Exile),
    );
    let snapshot = state.clone();
    for outcome in [
        RandomHandOutcome::Discard,
        RandomHandOutcome::Exile,
        RandomHandOutcome::Reveal,
    ] {
        assert_eq!(
            fails(&mut state, &mut rng, ALICE, from_hand(1, outcome)),
            ActionError::Invalid("your hand is empty")
        );
        assert_eq!(state, snapshot);
    }
}

#[test]
fn a_revealed_card_discarded_at_random_is_no_longer_revealed() {
    for seed in 0..8 {
        let (mut state, _) = started(2);
        let mut rng = PlayRng::seeded(seed);
        let shown = seat_of(&state, ALICE).hand[0];
        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::Reveal {
                card: shown,
                revealed: true,
            },
        );
        act(
            &mut state,
            &mut rng,
            ALICE,
            from_hand(3, RandomHandOutcome::Discard),
        );
        let alice = seat_of(&state, ALICE);
        for id in &alice.graveyard {
            assert!(!card_of(&state, *id).revealed, "seed {seed}");
        }
        // Still in the hand: still revealed, and the only one.
        let revealed: Vec<CardId> = alice
            .hand
            .iter()
            .copied()
            .filter(|id| card_of(&state, *id).revealed)
            .collect();
        if alice.hand.contains(&shown) {
            assert_eq!(revealed, vec![shown], "seed {seed}");
        } else {
            assert!(revealed.is_empty(), "seed {seed}");
        }
    }
}

#[test]
fn a_random_reveal_shows_exactly_the_picked_cards_and_names_only_them() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    let out = act(
        &mut state,
        &mut rng,
        ALICE,
        from_hand(2, RandomHandOutcome::Reveal),
    );
    let alice = seat_of(&state, ALICE);
    assert_eq!(alice.hand, hand, "the cards stay in the hand, in place");
    let revealed: Vec<CardId> = hand
        .iter()
        .copied()
        .filter(|id| card_of(&state, *id).revealed)
        .collect();
    assert_eq!(revealed.len(), 2);

    // Bob sees those two and nothing else of Alice's hand.
    let theirs = view::snapshot_for(&state, Some(BOB));
    let seen = theirs.seats.iter().find(|s| s.id == ALICE).unwrap();
    let mut shown = seen.hand.clone().unwrap();
    shown.sort_unstable();
    let mut expected = revealed.clone();
    expected.sort_unstable();
    assert_eq!(shown, expected);
    for id in &hand {
        let visible = theirs.cards.iter().any(|c| c.id == *id && c.def.is_some());
        assert_eq!(visible, revealed.contains(id), "card {id}");
    }
    // The patch hands Bob the two revealed cards.
    let patch = view::patch_for(&state, &out.changes, Some(BOB));
    let mut patched: Vec<CardId> = patch.cards.iter().map(|c| c.id).collect();
    patched.sort_unstable();
    assert_eq!(patched, expected);

    let line = last_log(&state);
    assert!(
        line.starts_with("Alice revealed 2 cards at random from their hand: "),
        "{line}"
    );
    for id in &hand {
        let name = &card_of(&state, *id).def.name;
        assert_eq!(
            line.contains(name.as_str()),
            revealed.contains(id),
            "{line}"
        );
    }
    assert_eq!(last_kind(&state), LogKind::Random);
}

#[test]
fn a_random_exile_lands_in_the_owners_exile_and_the_rest_stays_hidden() {
    let (mut state, mut rng) = started(2);
    let hand = seat_of(&state, ALICE).hand.clone();
    act(
        &mut state,
        &mut rng,
        ALICE,
        from_hand(1, RandomHandOutcome::Exile),
    );
    let alice = seat_of(&state, ALICE);
    assert_eq!(alice.exile.len(), 1);
    assert_eq!(alice.hand.len(), 6);
    let gone = alice.exile[0];
    let line = last_log(&state);
    assert_eq!(
        line,
        format!(
            "Alice exiled a card at random from their hand: {}",
            card_of(&state, gone).def.name
        )
    );
    // The cards left in the hand are neither named nor shown to anyone else.
    let theirs = view::snapshot_for(&state, Some(BOB));
    for id in hand.iter().filter(|id| **id != gone) {
        assert!(!line.contains(card_of(&state, *id).def.name.as_str()));
        assert!(!theirs.cards.iter().any(|c| c.id == *id));
    }
    assert!(theirs.cards.iter().any(|c| c.id == gone && c.def.is_some()));
}

// ---------- random_card ----------

#[test]
fn a_random_card_from_a_graveyard_is_announced_and_nothing_moves() {
    let (mut state, mut rng) = started(2);
    let mine = bin_from_hand(&mut state, &mut rng, ALICE, 3);
    let theirs = bin_from_hand(&mut state, &mut rng, BOB, 2);

    for (seat, pile, whose) in [(ALICE, &mine, "their"), (BOB, &theirs, "Bob's")] {
        let before = without_log(&state);
        let version = state.version;
        let out = act(
            &mut state,
            &mut rng,
            ALICE,
            pick_card(seat, Zone::Graveyard, None),
        );
        assert_eq!(without_log(&state), before, "a pick moves nothing");
        assert_eq!(state.version, version + 1);
        assert!(out.changes.cards.is_empty() && out.changes.seats.is_empty());
        let lines = new_lines(&state, &out);
        assert_eq!(lines.len(), 1);
        let name = lines[0]
            .strip_prefix(&format!(
                "Alice picked a card at random from {whose} graveyard: "
            ))
            .expect("the wording")
            .to_string();
        assert!(
            pile.iter().any(|id| card_of(&state, *id).def.name == name),
            "{name}"
        );
        assert_eq!(last_kind(&state), LogKind::Random);
    }

    // Exile, and an out seat's pile, are fair game too.
    let exiled = seat_of(&state, BOB).hand[0];
    act(&mut state, &mut rng, BOB, mv(exiled, Zone::Exile));
    state.seats.iter_mut().find(|s| s.id == BOB).unwrap().out = true;
    act(
        &mut state,
        &mut rng,
        ALICE,
        pick_card(BOB, Zone::Exile, None),
    );
    assert_eq!(
        last_log(&state),
        format!(
            "Alice picked a card at random from Bob's exile: {}",
            card_of(&state, exiled).def.name
        )
    );
}

#[test]
fn a_proposed_subset_is_honoured_and_counted() {
    let mut picked = BTreeMap::<usize, u32>::new();
    for seed in 0..64 {
        let (mut state, _) = started(2);
        let mut rng = PlayRng::seeded(seed);
        let pile = bin_from_hand(&mut state, &mut rng, BOB, 4);
        let subset = vec![pile[3], pile[1]];
        act(
            &mut state,
            &mut rng,
            ALICE,
            pick_card(BOB, Zone::Graveyard, Some(subset.clone())),
        );
        let line = last_log(&state);
        let name = line
            .strip_prefix(
                "Alice picked a card at random from 2 of the 4 cards in Bob's graveyard: ",
            )
            .unwrap_or_else(|| panic!("{line}"));
        let id = *pile
            .iter()
            .find(|id| card_of(&state, **id).def.name == name)
            .unwrap();
        assert!(subset.contains(&id), "{line}");
        *picked
            .entry(pile.iter().position(|p| *p == id).unwrap())
            .or_default() += 1;
    }
    assert_eq!(picked.len(), 2, "both members turn up: {picked:?}");
}

#[test]
fn a_random_card_favours_no_position_in_the_pile() {
    let mut counts = [0u32; 4];
    for seed in 0..400 {
        let (mut state, _) = started(2);
        let mut rng = PlayRng::seeded(seed);
        let pile = bin_from_hand(&mut state, &mut rng, ALICE, 4);
        act(
            &mut state,
            &mut rng,
            ALICE,
            pick_card(ALICE, Zone::Graveyard, None),
        );
        let line = last_log(&state);
        let at = pile
            .iter()
            .position(|id| line.ends_with(&format!(": {}", card_of(&state, *id).def.name)))
            .unwrap();
        counts[at] += 1;
    }
    assert!(counts.iter().all(|c| (50..=150).contains(c)), "{counts:?}");
}

#[test]
fn a_random_card_refuses_and_changes_nothing() {
    let (mut state, mut rng) = started(3);
    let pile = bin_from_hand(&mut state, &mut rng, ALICE, 2);
    let my_hand = seat_of(&state, ALICE).hand[0];
    let bobs_hand = seat_of(&state, BOB).hand[0];
    let library = seat_of(&state, ALICE).library[0];
    let snapshot = state.clone();
    let not_a_pile = ActionError::Invalid("pick at random from a graveyard or exile");
    let cases: Vec<(&str, Action, ActionError)> = vec![
        (
            "library",
            pick_card(ALICE, Zone::Library, None),
            not_a_pile.clone(),
        ),
        (
            "hand",
            pick_card(ALICE, Zone::Hand, None),
            not_a_pile.clone(),
        ),
        (
            "battlefield",
            pick_card(ALICE, Zone::Battlefield, None),
            not_a_pile.clone(),
        ),
        ("command", pick_card(ALICE, Zone::Command, None), not_a_pile),
        (
            "empty pile",
            pick_card(CARA, Zone::Graveyard, None),
            ActionError::Invalid("there is no card there to pick"),
        ),
        (
            "empty exile",
            pick_card(ALICE, Zone::Exile, None),
            ActionError::Invalid("there is no card there to pick"),
        ),
        (
            "unknown seat",
            pick_card(404, Zone::Graveyard, None),
            ActionError::NoSuchSeat,
        ),
        (
            "no ids",
            pick_card(ALICE, Zone::Graveyard, Some(vec![])),
            ActionError::Invalid("no cards given"),
        ),
        (
            "repeated",
            pick_card(ALICE, Zone::Graveyard, Some(vec![pile[0], pile[0]])),
            ActionError::Invalid("those cards repeat"),
        ),
        (
            "too many",
            pick_card(
                ALICE,
                Zone::Graveyard,
                Some((1..=(engine::MAX_RANDOM_CANDIDATES as CardId + 1)).collect()),
            ),
            ActionError::Invalid("pick among at most 100 cards"),
        ),
        (
            "a card I can see elsewhere",
            pick_card(ALICE, Zone::Graveyard, Some(vec![pile[0], my_hand])),
            ActionError::WrongZone,
        ),
        (
            "in that zone, but another seat's",
            pick_card(BOB, Zone::Graveyard, Some(vec![pile[0]])),
            ActionError::WrongZone,
        ),
        (
            "another seat's hand",
            pick_card(ALICE, Zone::Graveyard, Some(vec![bobs_hand])),
            ActionError::NoSuchCard,
        ),
        (
            "a library card",
            pick_card(ALICE, Zone::Graveyard, Some(vec![library])),
            ActionError::NoSuchCard,
        ),
        (
            "made up",
            pick_card(ALICE, Zone::Graveyard, Some(vec![4_000_000_003])),
            ActionError::NoSuchCard,
        ),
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
fn a_random_card_skips_a_card_the_table_cannot_see() {
    // A graveyard never holds a face-down or unrevealed card today, but the candidates are
    // judged by the log seam's own predicate, so a pile with a hidden id — forced here —
    // never names it, and naming it as a candidate is refused.
    let (mut state, mut rng) = started(2);
    let pile = bin_from_hand(&mut state, &mut rng, ALICE, 2);
    let hidden = pile[0];
    state.cards.get_mut(&hidden).unwrap().zone = Zone::Library;
    for seed in 0..16 {
        let mut rng = PlayRng::seeded(seed);
        act(
            &mut state,
            &mut rng,
            ALICE,
            pick_card(ALICE, Zone::Graveyard, None),
        );
        assert!(
            !last_log(&state).contains(card_of(&state, hidden).def.name.as_str()),
            "{}",
            last_log(&state)
        );
    }
    let snapshot = state.clone();
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            pick_card(ALICE, Zone::Graveyard, Some(vec![hidden, pile[1]]))
        ),
        ActionError::Invalid("the table can't see that card")
    );
    assert_eq!(state, snapshot);
}

// ---------- random_card and face-down exile ----------

/// `seat` exiles `up` hand cards face up and `down` face down (the latter re-minted, as a
/// hidden hand card going face down is); answers (face-up ids, face-down ids).
fn exile_mixed(
    state: &mut RoomState,
    rng: &mut PlayRng,
    seat: SeatId,
    up: usize,
    down: usize,
) -> (Vec<CardId>, Vec<CardId>) {
    let ids: Vec<CardId> = seat_of(state, seat).hand[0..up + down].to_vec();
    for (i, id) in ids.iter().enumerate() {
        act(
            state,
            rng,
            seat,
            Action::MoveCard {
                card: *id,
                zone: Zone::Exile,
                placement: None,
                x: None,
                y: None,
                face_down: Some(i >= up),
                face: None,
            },
        );
    }
    let exile = &seat_of(state, seat).exile;
    let face_up: Vec<CardId> = ids[..up].to_vec();
    let face_down: Vec<CardId> = exile
        .iter()
        .copied()
        .filter(|id| card_of(state, *id).face_down)
        .collect();
    assert_eq!(face_down.len(), down);
    assert!(face_up.iter().all(|id| exile.contains(id)));
    (face_up, face_down)
}

/// Whether `line` names `id`'s card (by its full name at the end of the line — the dummy
/// names nest, "Card 1-1" inside "Card 1-10").
fn names(state: &RoomState, line: &str, id: CardId) -> bool {
    line.ends_with(&format!(": {}", card_of(state, id).def.name))
}

#[test]
fn a_face_down_exiled_card_is_never_picked_whoever_asks() {
    // Bob owns the pile and may look at his face-down card; Alice may not. Neither ever
    // draws it: eligibility is what the public may read, not what the actor may.
    let mut seen = BTreeSet::new();
    for seed in 0..64 {
        let (mut state, _) = started(2);
        let mut rng = PlayRng::seeded(seed);
        let (up, down) = exile_mixed(&mut state, &mut rng, BOB, 2, 2);
        for id in &down {
            assert_eq!(card_of(&state, *id).visible_to, Some(BOB), "Bob looked");
        }
        for actor in [ALICE, BOB] {
            act(
                &mut state,
                &mut rng,
                actor,
                pick_card(BOB, Zone::Exile, None),
            );
            let line = last_log(&state);
            assert!(!line.contains("face-down"), "{line}");
            for id in &down {
                assert!(!names(&state, &line, *id), "{line}");
            }
            let at = up
                .iter()
                .position(|id| names(&state, &line, *id))
                .unwrap_or_else(|| panic!("names a face-up card: {line}"));
            seen.insert(at);
        }
    }
    assert_eq!(seen.len(), 2, "both face-up cards turn up");
}

#[test]
fn a_face_down_exiled_card_named_as_a_candidate_is_refused_even_for_its_looker() {
    let (mut state, mut rng) = started(3);
    let (up, down) = exile_mixed(&mut state, &mut rng, BOB, 2, 1);
    // Bob hands the look to Cara: Bob (the owner, no longer looking), Cara (the looker) and
    // Alice (neither) all get the same refusal — the card's back and id are on the table for
    // everyone, so "the table can't see that card" tells nobody anything new.
    act(
        &mut state,
        &mut rng,
        BOB,
        Action::LetLook {
            card: down[0],
            seat: Some(CARA),
        },
    );
    assert_eq!(card_of(&state, down[0]).visible_to, Some(CARA));
    let snapshot = state.clone();
    for actor in [ALICE, BOB, CARA] {
        for cards in [vec![down[0]], vec![up[0], down[0]], vec![down[0], up[1]]] {
            assert_eq!(
                fails(
                    &mut state,
                    &mut rng,
                    actor,
                    pick_card(BOB, Zone::Exile, Some(cards.clone()))
                ),
                ActionError::Invalid("the table can't see that card"),
                "{actor} {cards:?}"
            );
            assert_eq!(state, snapshot, "a refusal changed the table");
        }
    }
}

#[test]
fn the_k_of_m_count_is_only_the_cards_everyone_can_read() {
    let (mut state, mut rng) = started(2);
    let (up, down) = exile_mixed(&mut state, &mut rng, BOB, 3, 2);
    assert_eq!(seat_of(&state, BOB).exile.len(), 5);
    act(
        &mut state,
        &mut rng,
        ALICE,
        pick_card(BOB, Zone::Exile, Some(vec![up[2], up[0]])),
    );
    let line = last_log(&state);
    assert!(
        line.starts_with("Alice picked a card at random from 2 of the 3 cards in Bob's exile: "),
        "{line}"
    );
    assert!(
        names(&state, &line, up[0]) || names(&state, &line, up[2]),
        "{line}"
    );
    for id in &down {
        assert!(!names(&state, &line, *id), "{line}");
    }
}

#[test]
fn a_pile_of_only_face_down_cards_has_nothing_to_pick() {
    let (mut state, mut rng) = started(2);
    exile_mixed(&mut state, &mut rng, BOB, 0, 2);
    let snapshot = state.clone();
    for actor in [ALICE, BOB] {
        assert_eq!(
            fails(
                &mut state,
                &mut rng,
                actor,
                pick_card(BOB, Zone::Exile, None)
            ),
            ActionError::Invalid("there is no card there to pick")
        );
        assert_eq!(state, snapshot);
    }
}

#[test]
fn a_hand_card_discarded_or_exiled_at_random_keeps_its_id_and_lands_face_up() {
    // Exactly the ordinary face-up hand → graveyard / exile move: no re-mint (the table
    // watches it land), face up, nobody's look — one version, one `random` line.
    for outcome in [RandomHandOutcome::Discard, RandomHandOutcome::Exile] {
        let (mut state, mut rng) = started(2);
        let hand: Vec<CardId> = seat_of(&state, ALICE).hand.clone();
        let (version, log) = (state.version, state.log.len());
        let out = act(&mut state, &mut rng, ALICE, from_hand(3, outcome));
        assert_eq!(state.version, version + 1);
        assert_eq!(state.log.len(), log + 1);
        assert!(out.changes.reminted.is_empty(), "{outcome:?}");
        assert!(out.changes.removed.is_empty(), "{outcome:?}");
        let alice = seat_of(&state, ALICE);
        let pile = if outcome == RandomHandOutcome::Discard {
            &alice.graveyard
        } else {
            &alice.exile
        };
        assert_eq!(pile.len(), 3);
        for id in pile {
            assert!(hand.contains(id), "the same id: {outcome:?}");
            let card = card_of(&state, *id);
            assert!(!card.face_down && card.visible_to.is_none());
            assert!(view::sees_def(card, None, &BTreeSet::new()));
            assert!(last_log(&state).contains(card.def.name.as_str()));
        }
    }
}

// ---------- random_player ----------

#[test]
fn a_random_player_skips_seats_that_are_out_and_an_opponent_skips_the_actor() {
    let mut anyone = BTreeSet::new();
    for seed in 0..48 {
        let (mut state, _) = started(4);
        let mut rng = PlayRng::seeded(seed);
        act(&mut state, &mut rng, BOB, Action::Concede);
        let before = without_log(&state);

        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::RandomPlayer { opponent: false },
        );
        let line = last_log(&state);
        let name = line
            .strip_prefix("Alice picked a player at random: ")
            .expect("the wording")
            .to_string();
        assert_ne!(name, "Bob", "an out seat is never picked");
        anyone.insert(name);
        assert_eq!(last_kind(&state), LogKind::Random);

        act(
            &mut state,
            &mut rng,
            ALICE,
            Action::RandomPlayer { opponent: true },
        );
        let line = last_log(&state);
        let name = line
            .strip_prefix("Alice picked an opponent at random: ")
            .expect("the wording");
        assert!(name == "Cara" || name == "Dan", "{line}");
        // Announces only: the turn and everything else stay as they were.
        assert_eq!(without_log(&state), before);
    }
    let expected: BTreeSet<String> = ["Alice", "Cara", "Dan"].map(String::from).into();
    assert_eq!(anyone, expected, "every seat still in turns up");
}

#[test]
fn an_opponent_with_nobody_else_in_the_game_is_refused() {
    let (mut state, mut rng) = started(2);
    state.seats.iter_mut().find(|s| s.id == BOB).unwrap().out = true;
    let snapshot = state.clone();
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            Action::RandomPlayer { opponent: true }
        ),
        ActionError::Invalid("there is no opponent left to pick")
    );
    assert_eq!(state, snapshot);
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::RandomPlayer { opponent: false },
    );
    assert_eq!(last_log(&state), "Alice picked a player at random: Alice");
}

// ---------- gates and wire ----------

#[test]
fn the_random_actions_keep_their_neighbours_gates() {
    let mut state = lobby(2);
    let mut rng = PlayRng::seeded(5);
    for action in [
        roll(6, Some(2)),
        from_hand(1, RandomHandOutcome::Reveal),
        pick_card(ALICE, Zone::Graveyard, None),
        Action::RandomPlayer { opponent: false },
    ] {
        assert_eq!(
            fails(&mut state, &mut rng, ALICE, action.clone()),
            ActionError::NotPlaying,
            "{action:?}"
        );
    }
    let (mut state, mut rng) = started(3);
    act(&mut state, &mut rng, BOB, Action::Concede);
    for action in [
        roll(6, Some(2)),
        from_hand(1, RandomHandOutcome::Reveal),
        pick_card(ALICE, Zone::Graveyard, None),
        Action::RandomPlayer { opponent: false },
    ] {
        assert_eq!(
            fails(&mut state, &mut rng, BOB, action.clone()),
            ActionError::SeatOut,
            "{action:?}"
        );
    }
}

#[test]
fn the_random_actions_round_trip_on_the_wire() {
    let cases = [
        (
            roll(20, Some(3)),
            serde_json::json!({ "type": "roll", "sides": 20, "count": 3 }),
        ),
        (
            from_hand(2, RandomHandOutcome::Discard),
            serde_json::json!({ "type": "random_from_hand", "count": 2, "outcome": "discard" }),
        ),
        (
            from_hand(1, RandomHandOutcome::Exile),
            serde_json::json!({ "type": "random_from_hand", "count": 1, "outcome": "exile" }),
        ),
        (
            from_hand(1, RandomHandOutcome::Reveal),
            serde_json::json!({ "type": "random_from_hand", "count": 1, "outcome": "reveal" }),
        ),
        (
            pick_card(11, Zone::Graveyard, None),
            serde_json::json!({ "type": "random_card", "seat": 11, "zone": "graveyard" }),
        ),
        (
            pick_card(11, Zone::Exile, Some(vec![5, 9])),
            serde_json::json!({ "type": "random_card", "seat": 11, "zone": "exile", "cards": [5, 9] }),
        ),
        (
            Action::RandomPlayer { opponent: true },
            serde_json::json!({ "type": "random_player", "opponent": true }),
        ),
    ];
    for (action, json) in cases {
        assert_eq!(serde_json::to_value(&action).unwrap(), json, "{action:?}");
        let back: Action = serde_json::from_value(json).unwrap();
        assert_eq!(back, action);
    }
    // A missing `opponent` is false.
    let parsed: Action =
        serde_json::from_value(serde_json::json!({ "type": "random_player" })).unwrap();
    assert_eq!(parsed, Action::RandomPlayer { opponent: false });
    assert_eq!(
        serde_json::to_value(LogKind::Random).unwrap(),
        serde_json::json!("random")
    );
}

// ---------- the sideboard and the readability rule ----------

#[test]
fn a_random_hand_outcome_is_exactly_discard_exile_or_reveal() {
    // Exhaustive on purpose: a new outcome (a sideboard, a library, the battlefield…) fails to
    // compile here until someone decides it — none of those is a destination today.
    let to = |outcome: RandomHandOutcome| match outcome {
        RandomHandOutcome::Discard => Some(Zone::Graveyard),
        RandomHandOutcome::Exile => Some(Zone::Exile),
        RandomHandOutcome::Reveal => None,
    };
    let all = [
        RandomHandOutcome::Discard,
        RandomHandOutcome::Exile,
        RandomHandOutcome::Reveal,
    ];
    assert!(all.iter().all(|o| to(*o) != Some(Zone::Sideboard)));
    for name in ["sideboard", "library", "hand", "battlefield", "command"] {
        let parsed = serde_json::from_value::<Action>(
            serde_json::json!({ "type": "random_from_hand", "count": 1, "outcome": name }),
        );
        assert!(parsed.is_err(), "{name}");
    }
}

#[test]
fn a_random_hand_pick_never_touches_the_sideboard() {
    for (seed, outcome) in [
        RandomHandOutcome::Discard,
        RandomHandOutcome::Exile,
        RandomHandOutcome::Reveal,
    ]
    .into_iter()
    .enumerate()
    {
        let (mut state, _) = started(2);
        let mut rng = PlayRng::seeded(seed as u64);
        // Two hand cards to the sideboard; the hand still holds five.
        let side: Vec<CardId> = seat_of(&state, ALICE).hand[0..2].to_vec();
        for id in &side {
            act(&mut state, &mut rng, ALICE, mv(*id, Zone::Sideboard));
        }
        act(&mut state, &mut rng, ALICE, from_hand(20, outcome));
        let alice = seat_of(&state, ALICE);
        assert_eq!(alice.sideboard, side, "{outcome:?}");
        for id in &side {
            let card = card_of(&state, *id);
            assert_eq!(card.zone, Zone::Sideboard);
            assert!(!card.revealed);
            assert!(!last_log(&state).contains(card.def.name.as_str()));
        }
    }
}

#[test]
fn a_random_card_never_reaches_into_a_sideboard() {
    let (mut state, mut rng) = started(2);
    let pile = bin_from_hand(&mut state, &mut rng, BOB, 2);
    let alices_side = seat_of(&state, ALICE).hand[0];
    act(
        &mut state,
        &mut rng,
        ALICE,
        mv(alices_side, Zone::Sideboard),
    );
    let bobs_side = seat_of(&state, BOB).hand[0];
    act(&mut state, &mut rng, BOB, mv(bobs_side, Zone::Sideboard));
    let snapshot = state.clone();

    // The zone itself is not a pile.
    for seat in [ALICE, BOB] {
        assert_eq!(
            fails(
                &mut state,
                &mut rng,
                ALICE,
                pick_card(seat, Zone::Sideboard, None)
            ),
            ActionError::Invalid("pick at random from a graveyard or exile")
        );
    }
    // Another seat's sideboard id answers exactly like an id that never existed — and like a
    // library card — so `cards` is no existence oracle over a hidden zone.
    let made_up = fails(
        &mut state,
        &mut rng,
        ALICE,
        pick_card(BOB, Zone::Graveyard, Some(vec![pile[0], 4_000_000_003])),
    );
    let library = seat_of(&state, BOB).library[0];
    let in_library = fails(
        &mut state,
        &mut rng,
        ALICE,
        pick_card(BOB, Zone::Graveyard, Some(vec![pile[0], library])),
    );
    let in_sideboard = fails(
        &mut state,
        &mut rng,
        ALICE,
        pick_card(BOB, Zone::Graveyard, Some(vec![pile[0], bobs_side])),
    );
    assert_eq!(made_up, ActionError::NoSuchCard);
    assert_eq!(in_library, made_up);
    assert_eq!(in_sideboard, made_up);
    // The actor's own sideboard card it knows is there: the wrong zone, like its own hand.
    assert_eq!(
        fails(
            &mut state,
            &mut rng,
            ALICE,
            pick_card(BOB, Zone::Graveyard, Some(vec![pile[0], alices_side]))
        ),
        ActionError::WrongZone
    );
    assert_eq!(state, snapshot, "a refusal changed the table");

    // And the whole-zone pick never names a sideboard card, whatever the draw.
    for seed in 0..16 {
        let mut rng = PlayRng::seeded(seed);
        act(
            &mut state,
            &mut rng,
            ALICE,
            pick_card(BOB, Zone::Graveyard, None),
        );
        let line = last_log(&state);
        for id in [alices_side, bobs_side] {
            assert!(
                !line.contains(card_of(&state, id).def.name.as_str()),
                "{line}"
            );
        }
    }
}

#[test]
fn a_random_card_candidate_is_exactly_what_a_spectator_may_read() {
    // The candidates are the view's own rule (`view::sees_def` for nobody in particular): a
    // pile card forced unreadable is never a candidate, while every readable one is. (The
    // real unreadable pile card — a face-down exiled one — is pinned in the section below.)
    let (mut state, mut rng) = started(2);
    let pile = bin_from_hand(&mut state, &mut rng, ALICE, 3);
    let hidden = pile[1];
    state.cards.get_mut(&hidden).unwrap().zone = Zone::Sideboard;
    let shown = view::shown_library_cards(&state);
    for id in &pile {
        let readable = view::sees_def(card_of(&state, *id), None, &shown);
        assert_eq!(readable, *id != hidden);
    }
    let mut named = BTreeSet::new();
    for seed in 0..48 {
        let mut rng = PlayRng::seeded(seed);
        act(
            &mut state,
            &mut rng,
            BOB,
            pick_card(ALICE, Zone::Graveyard, None),
        );
        named.insert(last_log(&state));
    }
    assert_eq!(named.len(), 2, "{named:?}");
    let hidden_name = card_of(&state, hidden).def.name.clone();
    assert!(
        named
            .iter()
            .all(|line| !line.contains(hidden_name.as_str()))
    );
}
