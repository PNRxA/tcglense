//! Whole-sequence tests for the hand visibility actions — `reveal` / `reveal_hand` (to the
//! table) and `show_hand` (to one seat) — and for the rule that a reveal or a show ends the
//! moment its card leaves the hand.
//!
//! Every step is checked from all four chairs at once: the hand's owner (Alice), the seat
//! she shows cards to (Bob), a third seat (Cara) and a spectator — in the step's full
//! `snapshot_for` **and** in the `patch_for` of that step's `Changes`, so a rule that holds
//! for one action at a time but breaks across a sequence (a flag a later move forgot to
//! clear, a patch that never told a viewer to forget a card) fails here.
//!
//! **What an uninvolved seat's patch says about a `show_hand`: nothing.** `patch_for` puts a
//! changed card a viewer may not see in its `removed` — except for a private show
//! (`Changes::private_to`), where only the named seat gets one (it was just unshown the
//! card) and every other viewer gets no id at all. A hand card keeps its id while it stays in
//! the hand, so an id Cara once saw in a public zone (a card returned from a graveyard to
//! the hand) would otherwise tell her exactly which card Alice showed Bob — the log promises
//! only how many.
//!
//! Ids are stable except through the engine's one re-mint mechanism (`Changes::reminted`):
//! a shuffle or mulligan, a hidden card going face down, a face-down card going back into
//! hiding. A privately shown hand card going face down is re-minted too, and its old id reaches
//! its owner (`Remint::held_by`) and the seats it was shown to (`private_to` under the old id)
//! — nobody else; `assert_no_leak` checks every re-mint per chair.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

use super::engine::{self, ActionError, Changes};
use super::rng::PlayRng;
use super::types::{
    Action, CardDef, CardFace, CardId, CardInstance, Designation, RandomHandOutcome, RoomState,
    SeatId, SeatState, Snapshot, Zone,
};
use super::view;

const ALICE: SeatId = 10;
const BOB: SeatId = 11;
const CARA: SeatId = 12;
const NAMES: [&str; 3] = ["Alice", "Bob", "Cara"];
/// Every chair a view is computed for: the owner, the shown-to seat, a third seat, a spectator.
const VIEWERS: [Option<SeatId>; 4] = [Some(ALICE), Some(BOB), Some(CARA), None];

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
        colors: vec!["W".to_string()],
        cmc: Some(1.0),
        is_commander: false,
        is_token: false,
        is_companion: false,
        is_sideboard: false,
    }
}

fn seats() -> Vec<SeatState> {
    (0..3)
        .map(|i| {
            let mut deck = Vec::new();
            let mut general = card_def(&format!("General {i}"));
            general.is_commander = true;
            deck.push(general);
            for n in 0..20 {
                deck.push(card_def(&format!("Card {i}-{n}")));
            }
            engine::new_seat_state(
                10 + i as SeatId,
                i as i32,
                NAMES[i].to_string(),
                i == 0,
                deck,
                Some(format!("Deck {i}")),
                40,
            )
        })
        .collect()
}

fn started() -> (RoomState, PlayRng) {
    let mut state = engine::new_room_state("commander", 40, seats());
    let mut rng = PlayRng::seeded(11);
    engine::start_game(&mut state, &mut rng, now()).expect("start");
    state.turn.active_seat = Some(ALICE);
    (state, rng)
}

fn seat_of(state: &RoomState, id: SeatId) -> &SeatState {
    state.seats.iter().find(|s| s.id == id).expect("seat")
}

fn hand(state: &RoomState, seat: SeatId) -> Vec<CardId> {
    seat_of(state, seat).hand.clone()
}

fn card_of(state: &RoomState, id: CardId) -> &CardInstance {
    state.cards.get(&id).expect("card")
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

fn show(seat: SeatId, cards: Option<Vec<CardId>>, shown: bool) -> Action {
    Action::ShowHand { seat, cards, shown }
}

fn last_log(state: &RoomState) -> String {
    state.log.last().expect("a log entry").text.clone()
}

/// Apply an action that must succeed: exactly one version and exactly one log line, and every
/// chair's snapshot and patch still obeys the visibility rules.
fn step(state: &mut RoomState, rng: &mut PlayRng, actor: SeatId, action: Action) -> Changes {
    let version = state.version;
    let next_log = state.next_log_id;
    let out = engine::apply(state, actor, action, rng, now()).expect("action accepted");
    assert_eq!(state.version, version + 1, "one version per action");
    assert_eq!(state.next_log_id, next_log + 1, "one log line per action");
    assert_eq!(out.changes.log_from, state.log.len() - 1);
    assert_no_leak(state, &out.changes);
    out.changes
}

/// Apply an action that must be refused, and prove it changed nothing at all.
fn refused(state: &mut RoomState, rng: &mut PlayRng, actor: SeatId, action: Action) -> ActionError {
    let before = state.clone();
    let err = engine::apply(state, actor, action, rng, now()).expect_err("action refused");
    assert_eq!(*state, before, "a refusal changes nothing");
    err
}

/// The visibility rules, checked against the state in the clear for every chair: a hand card
/// another chair is sent is one revealed to the table or shown to that chair's seat; its
/// `shown_to` is the whole list for the owner and at most `[me]` for anyone else; a seat's
/// `hand` list is exactly the hand cards that chair may see, in hand order; and the patch
/// sends a changed card in `cards` iff the chair may see it, else in `removed` — for a
/// private show only to the seat it names, nowhere for anyone else; a change only the card's
/// readers can see (`readers_only`), to them alone and nowhere for anyone else.
fn assert_no_leak(state: &RoomState, changes: &Changes) {
    for viewer in VIEWERS {
        let snap = view::snapshot_for(state, viewer);
        for card in &snap.cards {
            let real = card_of(state, card.id);
            if viewer == Some(real.owner) {
                assert_eq!(
                    card.shown_to, real.shown_to,
                    "the owner sees the whole list"
                );
            } else {
                assert!(
                    card.shown_to.is_empty() || viewer.is_some_and(|v| card.shown_to == [v]),
                    "{viewer:?} sees only itself in shown_to: {:?}",
                    card.shown_to
                );
            }
            if real.zone == Zone::Hand && viewer != Some(real.owner) {
                assert!(
                    real.revealed || viewer.is_some_and(|v| real.shown_to.contains(&v)),
                    "{viewer:?} was sent hand card {} it may not see",
                    card.id
                );
            }
            if real.zone != Zone::Hand {
                assert!(!real.revealed && real.shown_to.is_empty(), "{}", card.id);
                // …and no view of it carries a stale list, the scrubbed exile view included.
                assert!(card.shown_to.is_empty(), "{viewer:?} / {}", card.id);
            }
        }
        for seat in &snap.seats {
            let expected: Vec<CardId> = seat_of(state, seat.id)
                .hand
                .iter()
                .copied()
                .filter(|id| {
                    let c = card_of(state, *id);
                    viewer == Some(seat.id)
                        || c.revealed
                        || viewer.is_some_and(|v| c.shown_to.contains(&v))
                })
                .collect();
            assert_eq!(
                seat.hand.as_ref(),
                Some(&expected),
                "{viewer:?} / {}",
                seat.id
            );
            let sent: BTreeSet<CardId> = snap
                .cards
                .iter()
                .filter(|c| c.zone == Zone::Hand && c.owner == seat.id)
                .map(|c| c.id)
                .collect();
            assert_eq!(sent, expected.iter().copied().collect(), "{viewer:?}");
        }
        let shown = view::shown_library_cards(state);
        let patch = view::patch_for(state, changes, viewer);
        // A re-minted card's new id is never in `removed`; its old id is, exactly for the
        // viewers `held_by` names plus the seats a private show listed under it.
        let fresh: BTreeSet<CardId> = changes.reminted.iter().map(|r| r.new).collect();
        for remint in &changes.reminted {
            assert!(!changes.cards.contains(&remint.old));
            assert!(!state.cards.contains_key(&remint.old));
            let held = remint.held_by.includes(viewer)
                || changes
                    .private_to
                    .get(&remint.old)
                    .is_some_and(|seats| viewer.is_some_and(|v| seats.contains(&v)));
            assert_eq!(patch.removed.contains(&remint.old), held, "{viewer:?}");
            assert!(!patch.removed.contains(&remint.new), "{viewer:?}");
        }
        for id in &changes.cards {
            // A change only the card's readers can see (`readers_only`) reaches nobody else,
            // not even as an unchanged scrubbed view.
            let readers_only = changes.readers_only.contains(id);
            let visible = state.cards.get(id).is_some_and(|c| {
                view::card_view_with(c, viewer, &shown).is_some()
                    && (!readers_only || view::sees_def(c, viewer, &shown))
            });
            assert_eq!(
                patch.cards.iter().any(|c| c.id == *id),
                visible,
                "{viewer:?}"
            );
            let told_to_forget = !visible
                && !fresh.contains(id)
                && !readers_only
                && changes
                    .private_to
                    .get(id)
                    .is_none_or(|seats| viewer.is_some_and(|v| seats.contains(&v)));
            assert_eq!(patch.removed.contains(id), told_to_forget, "{viewer:?}");
        }
    }
}

/// A chair's view of one seat's hand: the `hand` id list its snapshot carries.
fn hand_list(state: &RoomState, viewer: Option<SeatId>, seat: SeatId) -> Vec<CardId> {
    seat_list(&view::snapshot_for(state, viewer), seat)
}

fn seat_list(snap: &Snapshot, seat: SeatId) -> Vec<CardId> {
    snap.seats
        .iter()
        .find(|s| s.id == seat)
        .and_then(|s| s.hand.clone())
        .expect("a hand list")
}

/// The ids a chair's patch of `changes` sends as cards / as removed.
fn patch_ids(
    state: &RoomState,
    changes: &Changes,
    viewer: Option<SeatId>,
) -> (BTreeSet<CardId>, BTreeSet<CardId>) {
    let patch = view::patch_for(state, changes, viewer);
    (
        patch.cards.iter().map(|c| c.id).collect(),
        patch.removed.iter().copied().collect(),
    )
}

fn set(ids: &[CardId]) -> BTreeSet<CardId> {
    ids.iter().copied().collect()
}

// ---------- reveal_hand ----------

#[test]
fn a_revealed_hand_is_public_until_each_card_leaves_it() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    assert_eq!(h.len(), 7);

    // Reveal the whole hand: every other chair now sees all seven, in order.
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: true },
    );
    let text = last_log(&state);
    assert!(text.starts_with("Alice revealed their hand: "), "{text}");
    for id in &h {
        assert!(text.contains(&card_of(&state, *id).def.name), "{text}");
    }
    assert_eq!(changes.cards, set(&h));
    assert_eq!(changes.seats, BTreeSet::from([ALICE]));
    for viewer in VIEWERS {
        assert_eq!(hand_list(&state, viewer, ALICE), h, "{viewer:?}");
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert_eq!(cards, set(&h), "{viewer:?}");
        assert!(removed.is_empty());
    }

    // Draw: the new card is not revealed — the reveal was of the hand as it was.
    let changes = step(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    let drawn = *hand(&state, ALICE).last().unwrap();
    assert!(!card_of(&state, drawn).revealed);
    for viewer in [Some(BOB), Some(CARA), None] {
        let snap = view::snapshot_for(&state, viewer);
        let alice = snap.seats.iter().find(|s| s.id == ALICE).unwrap();
        assert_eq!(alice.hand_count, 8);
        assert_eq!(
            alice.hand.as_ref(),
            Some(&h),
            "{viewer:?}: the list is unchanged"
        );
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert!(cards.is_empty());
        assert_eq!(removed, set(&[drawn]));
    }
    assert_eq!(patch_ids(&state, &changes, Some(ALICE)).0, set(&[drawn]));

    // Play a revealed card: on the battlefield it is public, and no longer "revealed".
    let changes = step(&mut state, &mut rng, ALICE, mv(h[0], Zone::Battlefield));
    let played = card_of(&state, h[0]);
    assert!(!played.revealed && played.shown_to.is_empty());
    for viewer in VIEWERS {
        let (cards, _) = patch_ids(&state, &changes, viewer);
        assert!(cards.contains(&h[0]));
        let seen = view::snapshot_for(&state, viewer);
        let seen = seen.cards.iter().find(|c| c.id == h[0]).unwrap();
        assert_eq!(seen.zone, Zone::Battlefield);
        assert!(!seen.revealed);
    }
    for viewer in [Some(BOB), Some(CARA), None] {
        assert_eq!(hand_list(&state, viewer, ALICE), h[1..].to_vec());
    }

    // Put another revealed card into the library: everyone (Alice too) forgets it.
    let changes = step(&mut state, &mut rng, ALICE, mv(h[1], Zone::Library));
    assert!(!card_of(&state, h[1]).revealed);
    for viewer in VIEWERS {
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert!(!cards.contains(&h[1]));
        assert!(removed.contains(&h[1]), "{viewer:?}");
    }
    for viewer in [Some(BOB), Some(CARA), None] {
        assert_eq!(hand_list(&state, viewer, ALICE), h[2..].to_vec());
    }

    // Hide the hand: everyone else forgets the rest, and the line names nothing.
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: false },
    );
    assert_eq!(last_log(&state), "Alice stopped revealing their hand");
    assert_eq!(
        changes.cards,
        set(&h[2..]),
        "only the cards whose flag changed"
    );
    for viewer in [Some(BOB), Some(CARA), None] {
        assert!(hand_list(&state, viewer, ALICE).is_empty());
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert!(cards.is_empty());
        assert_eq!(removed, set(&h[2..]));
    }
    assert!(state.cards.values().all(|c| !c.revealed));

    // Nothing is revealed now: stopping again is refused.
    assert!(matches!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::RevealHand { revealed: false }
        ),
        ActionError::Invalid(_)
    ));
}

#[test]
fn revealing_an_empty_or_a_big_hand_is_bounded_and_still_one_line() {
    let (mut state, mut rng) = started();
    // A twelve-card hand: ten names, then a count.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 12 },
    );
    let h = hand(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: true },
    );
    let text = last_log(&state);
    assert!(text.ends_with(" and 2 more"), "{text}");
    for id in &h[..engine::MAX_REVEAL_NAMES] {
        assert!(text.contains(&card_of(&state, *id).def.name), "{text}");
    }
    assert!(!text.contains(&card_of(&state, h[11]).def.name), "{text}");
    assert!(h.iter().all(|id| card_of(&state, *id).revealed));

    // An empty hand: revealing it succeeds and says so (real game information).
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 0 },
    );
    assert!(hand(&state, ALICE).is_empty());
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: true },
    );
    assert_eq!(last_log(&state), "Alice revealed their hand (no cards)");
}

// ---------- show_hand ----------

#[test]
fn a_hand_shown_to_one_seat_reaches_that_seat_alone_and_ends_with_each_card() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);

    // Show the whole hand to Bob.
    let changes = step(&mut state, &mut rng, ALICE, show(BOB, None, true));
    assert_eq!(last_log(&state), "Alice showed their hand to Bob");
    assert_eq!(changes.cards, set(&h));
    assert_eq!(changes.seats, BTreeSet::from([ALICE]));
    // Bob sees every card, marked as shown to him (not revealed to the table)…
    assert_eq!(hand_list(&state, Some(BOB), ALICE), h);
    let bob = view::snapshot_for(&state, Some(BOB));
    for id in &h {
        let card = bob
            .cards
            .iter()
            .find(|c| c.id == *id)
            .expect("shown to Bob");
        assert!(card.def.is_some());
        assert_eq!(card.shown_to, vec![BOB]);
        assert!(!card.revealed);
    }
    let (cards, removed) = patch_ids(&state, &changes, Some(BOB));
    assert_eq!((cards, removed.is_empty()), (set(&h), true));
    // …Alice sees the list on her own cards…
    let alice = view::snapshot_for(&state, Some(ALICE));
    assert!(
        alice
            .cards
            .iter()
            .filter(|c| c.zone == Zone::Hand && c.owner == ALICE)
            .all(|c| c.shown_to == [BOB])
    );
    // …and Cara and a spectator see nothing: no card, no id in the list, and no shown id
    // anywhere in their patch — not even in `removed` (module docs).
    assert!(
        changes
            .private_to
            .values()
            .all(|s| *s == BTreeSet::from([BOB]))
    );
    assert_eq!(
        changes.private_to.keys().copied().collect::<BTreeSet<_>>(),
        set(&h)
    );
    for viewer in [Some(CARA), None] {
        let snap = view::snapshot_for(&state, viewer);
        assert!(seat_list(&snap, ALICE).is_empty());
        assert!(!snap.cards.iter().any(|c| h.contains(&c.id)));
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert!(cards.is_empty(), "{viewer:?}");
        assert!(removed.is_empty(), "{viewer:?}");
    }

    // A card drawn later is not shown to Bob.
    let changes = step(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    let drawn = *hand(&state, ALICE).last().unwrap();
    assert!(card_of(&state, drawn).shown_to.is_empty());
    assert_eq!(hand_list(&state, Some(BOB), ALICE), h);
    let (cards, removed) = patch_ids(&state, &changes, Some(BOB));
    assert!(cards.is_empty());
    assert_eq!(removed, set(&[drawn]));

    // A shown card put on top of the library and drawn straight back is no longer shown.
    let changes = step(&mut state, &mut rng, ALICE, mv(h[0], Zone::Library));
    assert!(card_of(&state, h[0]).shown_to.is_empty());
    assert!(patch_ids(&state, &changes, Some(BOB)).1.contains(&h[0]));
    assert_eq!(hand_list(&state, Some(BOB), ALICE), h[1..].to_vec());
    let changes = step(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    assert_eq!(
        hand(&state, ALICE).last(),
        Some(&h[0]),
        "the same card came back"
    );
    assert!(card_of(&state, h[0]).shown_to.is_empty());
    assert!(patch_ids(&state, &changes, Some(BOB)).1.contains(&h[0]));
    assert_eq!(hand_list(&state, Some(BOB), ALICE), h[1..].to_vec());

    // A mulligan ends every show.
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 7 },
    );
    assert!(state.cards.values().all(|c| c.shown_to.is_empty()));
    assert!(hand_list(&state, Some(BOB), ALICE).is_empty());
    let (cards, removed) = patch_ids(&state, &changes, Some(BOB));
    assert!(cards.is_empty());
    assert!(set(&h[1..]).is_subset(&removed));

    // Show two chosen cards: Bob sees exactly those two.
    let h = hand(&state, ALICE);
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[3], h[1]]), true),
    );
    assert_eq!(
        last_log(&state),
        "Alice showed 2 cards from their hand to Bob"
    );
    assert_eq!(changes.cards, set(&[h[1], h[3]]));
    assert_eq!(
        hand_list(&state, Some(BOB), ALICE),
        vec![h[1], h[3]],
        "hand order"
    );
    assert_eq!(patch_ids(&state, &changes, Some(BOB)).0, set(&[h[1], h[3]]));
    assert!(hand_list(&state, Some(CARA), ALICE).is_empty());

    // Stop showing one of them by name, then the rest with the whole-hand form.
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[3]]), false),
    );
    assert_eq!(last_log(&state), "Alice stopped showing 1 card to Bob");
    let (cards, removed) = patch_ids(&state, &changes, Some(BOB));
    assert_eq!((cards.is_empty(), removed), (true, set(&[h[3]])));
    assert_eq!(hand_list(&state, Some(BOB), ALICE), vec![h[1]]);
    let changes = step(&mut state, &mut rng, ALICE, show(BOB, None, false));
    assert_eq!(last_log(&state), "Alice stopped showing their hand to Bob");
    assert_eq!(changes.cards, set(&[h[1]]), "only what was still shown");
    assert_eq!(patch_ids(&state, &changes, Some(BOB)).1, set(&[h[1]]));
    assert!(hand_list(&state, Some(BOB), ALICE).is_empty());
}

#[test]
fn a_shown_card_whose_id_the_table_knows_is_never_named_to_an_uninvolved_viewer() {
    let (mut state, mut rng) = started();
    // A card every chair has seen: played to the (public) graveyard, then back to the hand.
    let x = hand(&state, ALICE)[0];
    step(&mut state, &mut rng, ALICE, mv(x, Zone::Graveyard));
    for viewer in VIEWERS {
        assert!(
            view::snapshot_for(&state, viewer)
                .cards
                .iter()
                .any(|c| c.id == x)
        );
    }
    step(&mut state, &mut rng, ALICE, mv(x, Zone::Hand));

    // Showing exactly that card to Bob: Cara and a spectator hear nothing about `x`.
    let changes = step(&mut state, &mut rng, ALICE, show(BOB, Some(vec![x]), true));
    assert_eq!(changes.cards, set(&[x]));
    assert_eq!(changes.private_to, [(x, BTreeSet::from([BOB]))].into());
    assert_eq!(patch_ids(&state, &changes, Some(BOB)).0, set(&[x]));
    for viewer in [Some(CARA), None] {
        let patch = view::patch_for(&state, &changes, viewer);
        assert!(!patch.cards.iter().any(|c| c.id == x), "{viewer:?}");
        assert!(!patch.removed.contains(&x), "{viewer:?}");
        assert!(
            patch
                .seats
                .iter()
                .all(|s| s.hand.as_ref().is_some_and(|h| !h.contains(&x))),
            "{viewer:?}"
        );
        // The actor's seat still rides the patch (its hand count, as everyone sees it).
        assert!(patch.seats.iter().any(|s| s.id == ALICE), "{viewer:?}");
    }

    // Unshowing it: Bob — who had it — is told to forget it; nobody else hears of `x`.
    let changes = step(&mut state, &mut rng, ALICE, show(BOB, Some(vec![x]), false));
    let (cards, removed) = patch_ids(&state, &changes, Some(BOB));
    assert_eq!((cards.is_empty(), removed), (true, set(&[x])));
    for viewer in [Some(CARA), None] {
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert!(cards.is_empty() && removed.is_empty(), "{viewer:?}");
    }
    // The owner sees her card change either way.
    assert_eq!(patch_ids(&state, &changes, Some(ALICE)).0, set(&[x]));
}

#[test]
fn a_hand_to_hand_move_ends_a_reveal_and_a_show_like_any_move() {
    let (mut state, mut rng) = started();
    let id = hand(&state, ALICE)[0];
    step(&mut state, &mut rng, ALICE, show(BOB, Some(vec![id]), true));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: id,
            revealed: true,
        },
    );
    let changes = step(&mut state, &mut rng, ALICE, mv(id, Zone::Hand));
    let card = card_of(&state, id);
    assert_eq!(card.zone, Zone::Hand);
    assert!(!card.revealed && card.shown_to.is_empty());
    assert!(changes.private_to.is_empty(), "a normal move");
    // Ordinary `removed` semantics: every chair but the owner is told to forget it.
    for viewer in [Some(BOB), Some(CARA), None] {
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert!(!cards.contains(&id), "{viewer:?}");
        assert!(removed.contains(&id), "{viewer:?}");
        assert!(
            !hand_list(&state, viewer, ALICE).contains(&id),
            "{viewer:?}"
        );
    }
    assert!(patch_ids(&state, &changes, Some(ALICE)).0.contains(&id));
}

#[test]
fn a_card_shown_to_two_seats_tells_each_only_about_itself() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[0]]), true),
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(CARA, Some(vec![h[0]]), true),
    );
    assert_eq!(card_of(&state, h[0]).shown_to, vec![BOB, CARA], "sorted");
    let shown_to = |state: &RoomState, viewer| {
        view::card_view(card_of(state, h[0]), viewer).map(|c| c.shown_to)
    };
    assert_eq!(shown_to(&state, Some(ALICE)), Some(vec![BOB, CARA]));
    assert_eq!(shown_to(&state, Some(BOB)), Some(vec![BOB]));
    assert_eq!(shown_to(&state, Some(CARA)), Some(vec![CARA]));
    assert_eq!(shown_to(&state, None), None);
    // Showing it to Bob again changes nothing, so it is refused.
    assert!(matches!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            show(BOB, Some(vec![h[0]]), true)
        ),
        ActionError::Invalid(_)
    ));
    // Played face up, it is public — and its list is gone for everyone.
    step(&mut state, &mut rng, ALICE, mv(h[0], Zone::Battlefield));
    for viewer in VIEWERS {
        assert_eq!(shown_to(&state, viewer), Some(Vec::new()));
    }
}

#[test]
fn a_card_both_shown_and_revealed_stays_with_the_shown_seat_when_the_reveal_ends() {
    let (mut state, mut rng) = started();
    let id = hand(&state, ALICE)[0];
    step(&mut state, &mut rng, ALICE, show(BOB, Some(vec![id]), true));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: id,
            revealed: true,
        },
    );
    for viewer in VIEWERS {
        assert!(hand_list(&state, viewer, ALICE).contains(&id), "{viewer:?}");
    }
    let cara = view::card_view(card_of(&state, id), Some(CARA)).unwrap();
    assert!(
        cara.revealed && cara.shown_to.is_empty(),
        "Cara learns nothing of Bob"
    );
    let bob = view::card_view(card_of(&state, id), Some(BOB)).unwrap();
    assert!(bob.revealed && bob.shown_to == [BOB]);

    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: id,
            revealed: false,
        },
    );
    assert_eq!(
        hand_list(&state, Some(BOB), ALICE),
        vec![id],
        "still shown to Bob"
    );
    assert_eq!(patch_ids(&state, &changes, Some(BOB)).0, set(&[id]));
    for viewer in [Some(CARA), None] {
        assert!(hand_list(&state, viewer, ALICE).is_empty());
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert_eq!(
            (cards.is_empty(), removed),
            (true, set(&[id])),
            "{viewer:?}"
        );
    }

    // The whole-hand reveal and its end leave Bob's private show alone too.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: true },
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: false },
    );
    assert_eq!(hand_list(&state, Some(BOB), ALICE), vec![id]);
    assert!(hand_list(&state, Some(CARA), ALICE).is_empty());
}

#[test]
fn show_hand_refusals_change_nothing() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    let bobs = hand(&state, BOB)[0];
    let commander = seat_of(&state, ALICE).command[0];
    let in_library = seat_of(&state, ALICE).library[0];
    step(&mut state, &mut rng, ALICE, mv(h[6], Zone::Battlefield));
    let on_battlefield = h[6];
    let h = hand(&state, ALICE);

    let cases: Vec<(Action, ActionError)> = vec![
        // Bob's unrevealed hand card is not in Alice's view: a made-up id's answer.
        (show(BOB, Some(vec![bobs]), true), ActionError::NoSuchCard),
        (
            show(BOB, Some(vec![commander]), true),
            ActionError::WrongZone,
        ),
        (
            show(BOB, Some(vec![on_battlefield]), true),
            ActionError::WrongZone,
        ),
        (
            show(BOB, Some(vec![in_library]), true),
            ActionError::NoSuchCard,
        ),
        (
            show(BOB, Some(vec![999_999]), true),
            ActionError::NoSuchCard,
        ),
        (
            show(ALICE, None, true),
            ActionError::Invalid("you can't show your hand to yourself"),
        ),
        (show(999, None, true), ActionError::NoSuchSeat),
        (
            show(BOB, Some(Vec::new()), true),
            ActionError::Invalid("no cards given"),
        ),
        (
            show(BOB, Some(vec![h[0], h[0]]), true),
            ActionError::Invalid("those cards repeat"),
        ),
        (
            show(
                BOB,
                Some(vec![h[0], h[1], h[2], h[3], h[4], h[5], bobs]),
                true,
            ),
            ActionError::Invalid("that is more cards than your hand has"),
        ),
        // A good card beside a bad one: nothing at all is shown.
        (
            show(BOB, Some(vec![h[0], bobs]), true),
            ActionError::NoSuchCard,
        ),
        (
            show(BOB, None, false),
            ActionError::Invalid("nothing in your hand is shown to that seat"),
        ),
        (
            show(BOB, Some(vec![h[0]]), false),
            ActionError::Invalid("nothing in your hand is shown to that seat"),
        ),
    ];
    for (action, expected) in cases {
        assert_eq!(
            refused(&mut state, &mut rng, ALICE, action.clone()),
            expected,
            "{action:?}"
        );
    }
    assert!(state.cards.values().all(|c| c.shown_to.is_empty()));

    // Already shown: showing again is a no-op, refused.
    step(&mut state, &mut rng, ALICE, show(BOB, None, true));
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, show(BOB, None, true)),
        ActionError::Invalid("those cards are already shown to that seat")
    );
    // An empty hand has nothing to show.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 0 },
    );
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, show(BOB, None, true)),
        ActionError::Invalid("your hand is empty")
    );
    // An out seat may still be shown a hand (it still watches).
    let (mut state, mut rng) = started();
    step(&mut state, &mut rng, CARA, Action::Concede);
    step(&mut state, &mut rng, ALICE, show(CARA, None, true));
    assert_eq!(hand_list(&state, Some(CARA), ALICE), hand(&state, ALICE));
}

#[test]
fn show_hand_never_names_a_card_and_the_log_keeps_shown_cards_hidden() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    let mut lines = Vec::new();
    step(&mut state, &mut rng, ALICE, show(BOB, None, true));
    lines.push(last_log(&state));
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(CARA, Some(vec![h[2]]), true),
    );
    lines.push(last_log(&state));
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(CARA, Some(vec![h[2]]), false),
    );
    lines.push(last_log(&state));
    // A card shown to one seat is still hidden from the table (the log is public): turning
    // it over is a private read — no line at all, one version — and the seat it is shown to
    // follows it while everyone else hears nothing.
    let version = state.version;
    let log_len = state.log.len();
    let out = engine::apply(
        &mut state,
        ALICE,
        Action::ToggleFace { card: h[0] },
        &mut rng,
        now(),
    )
    .expect("a private turn");
    assert_eq!(state.version, version + 1);
    assert_eq!(state.log.len(), log_len);
    assert_no_leak(&state, &out.changes);
    // A hand → library move of a shown card is "a card" too (`move_label`).
    step(&mut state, &mut rng, ALICE, mv(h[1], Zone::Library));
    assert_eq!(last_log(&state), "Alice put a card on top of their library");
    step(&mut state, &mut rng, ALICE, show(BOB, None, false));
    lines.push(last_log(&state));
    for line in &lines {
        assert!(!line.contains("Card "), "{line}");
        assert!(!line.contains("General"), "{line}");
    }
    assert_eq!(lines[1], "Alice showed 1 card from their hand to Cara");
    assert_eq!(lines[2], "Alice stopped showing 1 card to Cara");

    // Only a public reveal names it.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: h[0],
            revealed: true,
        },
    );
    let name = card_of(&state, h[0]).def.name.clone();
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::ToggleFace { card: h[0] },
    );
    assert_eq!(last_log(&state), format!("Alice turned {name} over"));
}

#[test]
fn a_table_saved_before_shown_to_existed_still_loads() {
    let (state, _) = started();
    let mut json = serde_json::to_value(&state).expect("serialize");
    for card in json["cards"].as_object_mut().expect("cards").values_mut() {
        card.as_object_mut().expect("a card").remove("shown_to");
    }
    let back: RoomState = serde_json::from_value(json).expect("an old table loads");
    assert!(back.cards.values().all(|c| c.shown_to.is_empty()));
    assert_eq!(back, state);
}

// ---------- Beside the library, the sideboard, copies and the end of a seat's game ----------

fn mv_face(card: CardId, zone: Zone, face: u8) -> Action {
    Action::MoveCard {
        card,
        zone,
        placement: None,
        x: None,
        y: None,
        face_down: None,
        face: Some(face),
    }
}

/// Give a hand card a second face, so a `move_card.face` of 1 names a real face.
fn make_two_faced(state: &mut RoomState, id: CardId) {
    let card = state.cards.get_mut(&id).expect("card");
    let mut back = card.def.faces[0].clone();
    back.name = format!("{} (back)", back.name);
    card.def.faces.push(back);
}

#[test]
fn seeing_a_hand_card_never_makes_it_copyable_or_addressable() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    // h[0] is shown to Bob alone; h[1] is revealed to the whole table.
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[0]]), true),
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: h[1],
            revealed: true,
        },
    );
    let shown = view::shown_library_cards(&state);
    assert!(view::sees_def(card_of(&state, h[0]), Some(BOB), &shown));
    assert!(!view::sees_def(card_of(&state, h[0]), Some(CARA), &shown));
    assert!(!view::sees_def(card_of(&state, h[0]), None, &shown));
    assert!(view::sees_def(card_of(&state, h[1]), None, &shown));

    // Bob can read h[0] — and copying it is still `wrong_zone` (the hand is out), changing
    // nothing; Cara, who can't read it, gets the made-up-id answer.
    assert_eq!(
        refused(&mut state, &mut rng, BOB, Action::CloneCard { card: h[0] }),
        ActionError::WrongZone
    );
    assert_eq!(
        refused(&mut state, &mut rng, CARA, Action::CloneCard { card: h[0] }),
        ActionError::NoSuchCard
    );
    // A card revealed to the table is readable by all, and copyable by none.
    for seat in [BOB, CARA] {
        assert_eq!(
            refused(&mut state, &mut rng, seat, Action::CloneCard { card: h[1] }),
            ActionError::WrongZone
        );
    }
    // Nor does seeing it let Bob move, tap, reveal, take or give it.
    for card in [h[0], h[1]] {
        for action in [
            mv(card, Zone::Battlefield),
            Action::Tap { card, tapped: true },
            Action::Reveal {
                card,
                revealed: false,
            },
            Action::GiveControl { card, to: CARA },
        ] {
            assert_eq!(
                refused(&mut state, &mut rng, BOB, action),
                ActionError::NotYourCard
            );
        }
        assert_eq!(
            refused(
                &mut state,
                &mut rng,
                BOB,
                Action::TakeControl {
                    card,
                    x: None,
                    y: None
                }
            ),
            ActionError::WrongZone
        );
        assert!(matches!(
            refused(
                &mut state,
                &mut rng,
                BOB,
                show(CARA, Some(vec![card]), true)
            ),
            ActionError::NotYourCard
        ));
    }
}

#[test]
fn a_hand_card_put_into_the_sideboard_or_onto_the_battlefield_by_face_is_concealed() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    step(&mut state, &mut rng, ALICE, show(BOB, None, true));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: true },
    );
    assert!(
        h.iter()
            .all(|id| card_of(&state, *id).revealed && card_of(&state, *id).shown_to == [BOB])
    );

    // Into the sideboard: hidden from everyone but Alice, both flags gone, and every other
    // chair told to forget it (it was public a moment ago).
    let changes = step(&mut state, &mut rng, ALICE, mv(h[0], Zone::Sideboard));
    let card = card_of(&state, h[0]);
    assert_eq!(card.zone, Zone::Sideboard);
    assert!(!card.revealed && card.shown_to.is_empty());
    assert_eq!(last_log(&state), "Alice moved a card to the sideboard");
    for viewer in [Some(BOB), Some(CARA), None] {
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert!(
            !cards.contains(&h[0]) && removed.contains(&h[0]),
            "{viewer:?}"
        );
        assert!(!hand_list(&state, viewer, ALICE).contains(&h[0]));
    }
    let (cards, _) = patch_ids(&state, &changes, Some(ALICE));
    assert!(cards.contains(&h[0]));
    // Back out of the sideboard into the hand: it comes back unshown.
    step(&mut state, &mut rng, ALICE, mv(h[0], Zone::Hand));
    let card = card_of(&state, h[0]);
    assert!(!card.revealed && card.shown_to.is_empty());
    assert!(!hand_list(&state, Some(BOB), ALICE).contains(&h[0]));

    // Onto the battlefield on its back face: public, on that face, and no longer "revealed"
    // or "shown" — for every chair.
    make_two_faced(&mut state, h[1]);
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        mv_face(h[1], Zone::Battlefield, 1),
    );
    let card = card_of(&state, h[1]);
    assert_eq!((card.zone, card.face_index), (Zone::Battlefield, 1));
    assert!(!card.revealed && card.shown_to.is_empty());
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, &changes, viewer);
        let seen = patch.cards.iter().find(|c| c.id == h[1]).expect("public");
        assert!(!seen.revealed && seen.shown_to.is_empty(), "{viewer:?}");
    }
}

#[test]
fn a_mulligan_after_a_show_leaves_no_old_id_and_no_shown_card() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    step(&mut state, &mut rng, ALICE, show(BOB, None, true));
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: h[0],
            revealed: true,
        },
    );
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 7 },
    );
    // Every old hand id is gone from the table (re-minted) and in every chair's `removed`.
    for id in &h {
        assert!(!state.cards.contains_key(id));
        for viewer in VIEWERS {
            assert!(
                patch_ids(&state, &changes, viewer).1.contains(id),
                "{viewer:?}"
            );
        }
    }
    // Nothing on the table is revealed or shown any more, and the new hand is Alice's alone.
    assert!(
        state
            .cards
            .values()
            .all(|c| !c.revealed && c.shown_to.is_empty())
    );
    for viewer in [Some(BOB), Some(CARA), None] {
        assert!(hand_list(&state, viewer, ALICE).is_empty(), "{viewer:?}");
    }
}

#[test]
fn a_revealed_hand_and_a_revealed_library_top_are_independent() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: true },
    );
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 2 });
    let top: Vec<CardId> = seat_of(&state, ALICE).library[..2].to_vec();
    // The library top's `revealed` is the view's alone: the instances never carry it.
    assert!(top.iter().all(|id| !card_of(&state, *id).revealed));
    let bob = view::snapshot_for(&state, Some(BOB));
    let alice_seat = bob.seats.iter().find(|s| s.id == ALICE).unwrap();
    assert_eq!(alice_seat.library_top, top);
    assert_eq!(alice_seat.hand.as_ref(), Some(&h));
    for id in &top {
        let seen = bob.cards.iter().find(|c| c.id == *id).unwrap();
        assert_eq!((seen.zone, seen.revealed), (Zone::Library, true));
    }

    // Hiding the hand touches only the hand: the library top stays shown.
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: false },
    );
    assert_eq!(changes.cards, set(&h));
    for viewer in [Some(BOB), Some(CARA), None] {
        let snap = view::snapshot_for(&state, viewer);
        let alice_seat = snap.seats.iter().find(|s| s.id == ALICE).unwrap();
        assert_eq!(alice_seat.library_top, top, "{viewer:?}");
        assert!(alice_seat.hand.as_ref().unwrap().is_empty());
    }

    // …and the other way round: revealing the hand again, then ending the library reveal
    // (`reveal_top` 0) leaves the hand revealed.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: true },
    );
    step(&mut state, &mut rng, ALICE, Action::RevealTop { n: 0 });
    for viewer in [Some(BOB), Some(CARA), None] {
        let snap = view::snapshot_for(&state, viewer);
        let alice_seat = snap.seats.iter().find(|s| s.id == ALICE).unwrap();
        assert!(alice_seat.library_top.is_empty());
        assert_eq!(alice_seat.hand.as_ref(), Some(&h), "{viewer:?}");
    }
    // Stopping a hand reveal with nothing revealed in the hand is refused even while a
    // library top is shown: the top is not a hand card.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: false },
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::KeepTopRevealed { on: true },
    );
    assert!(matches!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::RevealHand { revealed: false }
        ),
        ActionError::Invalid(_)
    ));
}

#[test]
fn a_conceding_seat_hides_its_hand_again_in_the_same_action() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    // h[0] revealed to the table, h[1..3] shown to Bob only, the rest hidden.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: h[0],
            revealed: true,
        },
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[1], h[2]]), true),
    );
    // Cara shows Alice a card too: Alice conceding takes nothing away from Alice.
    let caras = hand(&state, CARA)[0];
    step(
        &mut state,
        &mut rng,
        CARA,
        show(ALICE, Some(vec![caras]), true),
    );

    let version = state.version;
    let changes = step(&mut state, &mut rng, ALICE, Action::Concede);
    assert_eq!(state.version, version + 1);
    // The line is the concede's own ("— Bob's turn": Alice held the turn); the hand going
    // hidden again adds nothing to it.
    assert_eq!(last_log(&state), "Alice conceded — Bob's turn (turn 2)");
    // Only the cards that were visible change; the two shown to Bob alone stay private to him.
    assert_eq!(changes.cards, set(&h[..3]));
    assert_eq!(
        changes.private_to,
        [(h[1], BTreeSet::from([BOB])), (h[2], BTreeSet::from([BOB]))].into()
    );
    assert!(
        h.iter()
            .all(|id| !card_of(&state, *id).revealed && card_of(&state, *id).shown_to.is_empty())
    );
    assert_eq!(hand(&state, ALICE), h, "the hand stays where it is");

    // Alice still sees her own hand whole; Bob forgets all three; Cara and a spectator forget
    // the revealed one and hear nothing about the two only Bob saw (which two they were is
    // exactly what the show kept from them).
    let (cards, removed) = patch_ids(&state, &changes, Some(ALICE));
    assert_eq!((cards, removed.is_empty()), (set(&h[..3]), true));
    assert_eq!(hand_list(&state, Some(ALICE), ALICE), h);
    let (cards, removed) = patch_ids(&state, &changes, Some(BOB));
    assert_eq!((cards.is_empty(), removed), (true, set(&h[..3])));
    for viewer in [Some(BOB), Some(CARA), None] {
        assert!(hand_list(&state, viewer, ALICE).is_empty(), "{viewer:?}");
    }
    for viewer in [Some(CARA), None] {
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert!(cards.is_empty(), "{viewer:?}");
        assert_eq!(removed, set(&h[..1]), "{viewer:?}");
    }
    // What was shown *to* Alice stays: she still watches the table.
    assert_eq!(hand_list(&state, Some(ALICE), CARA), vec![caras]);

    // An out seat can no longer show or reveal anything…
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, show(BOB, None, true)),
        ActionError::SeatOut
    );
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::RevealHand { revealed: true }
        ),
        ActionError::SeatOut
    );
    // …but a hand may still be shown *to* it.
    let bobs = hand(&state, BOB)[0];
    step(
        &mut state,
        &mut rng,
        BOB,
        show(ALICE, Some(vec![bobs]), true),
    );
    assert_eq!(hand_list(&state, Some(ALICE), BOB), vec![bobs]);
}

#[test]
fn conceding_with_nothing_shown_touches_no_card() {
    let (mut state, mut rng) = started();
    let changes = step(&mut state, &mut rng, BOB, Action::Concede);
    assert!(changes.cards.is_empty());
}

// ---------- against the face-down exile, counters, designations and no-op rules ----------

fn mv_face_down(card: CardId, zone: Zone) -> Action {
    Action::MoveCard {
        card,
        zone,
        placement: None,
        x: None,
        y: None,
        face_down: Some(true),
        face: None,
    }
}

/// The one re-mint `changes` recorded for `old`.
fn remint_of(changes: &Changes, old: CardId) -> engine::Remint {
    *changes
        .reminted
        .iter()
        .find(|r| r.old == old)
        .expect("a re-mint of that id")
}

#[test]
fn a_shown_hand_card_exiled_face_down_loses_the_show_and_only_its_looker_reads_it() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[0], h[1]]), true),
    );

    // Exiled face down out of the hand: a hidden source, so a fresh id. Alice moved it (she
    // looked), so she is the one `visible_to` seat; the show is over.
    let changes = step(&mut state, &mut rng, ALICE, mv_face_down(h[0], Zone::Exile));
    assert!(!state.cards.contains_key(&h[0]));
    let remint = remint_of(&changes, h[0]);
    let new = remint.new;
    assert_eq!(remint.held_by, engine::HeldBy::Seat(ALICE));
    // Bob held the old id too (it was shown to him) — and he alone besides Alice hears it.
    assert_eq!(changes.private_to.get(&h[0]), Some(&BTreeSet::from([BOB])));
    let card = card_of(&state, new);
    assert_eq!((card.zone, card.face_down), (Zone::Exile, true));
    assert_eq!(card.visible_to, Some(ALICE));
    assert!(!card.revealed && card.shown_to.is_empty());
    for (viewer, hears_old) in [
        (Some(ALICE), true),
        (Some(BOB), true),
        (Some(CARA), false),
        (None, false),
    ] {
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert_eq!(removed.contains(&h[0]), hears_old, "{viewer:?}");
        assert!(!removed.contains(&new), "{viewer:?}");
        assert!(cards.contains(&new), "{viewer:?}: a public zone");
        let snap = view::snapshot_for(&state, viewer);
        let seen = snap.cards.iter().find(|c| c.id == new).expect("listed");
        // Only the looker reads it; the seat it was shown to in hand does not.
        assert_eq!(seen.def.is_some(), viewer == Some(ALICE), "{viewer:?}");
        assert!(seen.shown_to.is_empty() && !seen.revealed, "{viewer:?}");
    }
    // Bob's view of Alice's hand is down to the one card still shown to him.
    assert_eq!(hand_list(&state, Some(BOB), ALICE), vec![h[1]]);

    // Handing the look to Cara: now Cara reads it, Bob still doesn't, and no `shown_to`
    // comes back with it.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::LetLook {
            card: new,
            seat: Some(CARA),
        },
    );
    let shown = view::shown_library_cards(&state);
    for viewer in VIEWERS {
        assert_eq!(
            view::sees_def(card_of(&state, new), viewer, &shown),
            viewer == Some(CARA),
            "{viewer:?}"
        );
    }
    assert!(card_of(&state, new).shown_to.is_empty());

    // Back to the hand: a face-down card going into hiding sheds the id everyone held. It
    // arrives unshown — the old show is not restored — and `visible_to` is gone, so Cara's
    // look ends with the exile and Bob never regains it.
    let changes = step(&mut state, &mut rng, ALICE, mv(new, Zone::Hand));
    let back = remint_of(&changes, new);
    assert_eq!(back.held_by, engine::HeldBy::Everyone);
    let card = card_of(&state, back.new);
    assert_eq!(card.zone, Zone::Hand);
    assert!(card.shown_to.is_empty() && !card.revealed && card.visible_to.is_none());
    for viewer in [Some(BOB), Some(CARA), None] {
        assert!(
            !hand_list(&state, viewer, ALICE).contains(&back.new),
            "{viewer:?}"
        );
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert!(removed.contains(&new) && !removed.contains(&back.new));
        assert!(!cards.contains(&back.new));
    }
    assert_eq!(hand_list(&state, Some(BOB), ALICE), vec![h[1]]);
}

#[test]
fn a_shown_hand_card_exiled_face_down_with_no_look_is_read_by_nobody() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[0]]), true),
    );
    step(&mut state, &mut rng, ALICE, mv_face_down(h[0], Zone::Exile));
    let new = *seat_of(&state, ALICE).exile.first().expect("exiled");
    // Alice hands the look away to nobody: no seat reads it — Bob, who saw it in hand,
    // included.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::LetLook {
            card: new,
            seat: None,
        },
    );
    let shown = view::shown_library_cards(&state);
    for viewer in VIEWERS {
        assert!(!view::sees_def(card_of(&state, new), viewer, &shown));
    }
}

#[test]
fn a_revealed_hand_card_going_face_down_keeps_its_id_the_table_watched() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: h[0],
            revealed: true,
        },
    );
    // Revealed (and shown to Bob as well): not a hidden source — no re-mint, and the move
    // ends both flags.
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[0]]), true),
    );
    let changes = step(&mut state, &mut rng, ALICE, mv_face_down(h[0], Zone::Exile));
    assert!(changes.reminted.is_empty());
    assert!(changes.private_to.is_empty());
    let card = card_of(&state, h[0]);
    assert!(card.face_down && !card.revealed && card.shown_to.is_empty());
}

#[test]
fn a_formerly_shown_card_shuffled_away_carries_nothing_to_its_new_id() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[0]]), true),
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: h[0],
            revealed: true,
        },
    );
    // Into the library under the same id (everyone is told to forget it)…
    step(&mut state, &mut rng, ALICE, mv(h[0], Zone::Library));
    // …then a shuffle re-mints the whole library: nobody held a library id, so nobody hears
    // the old one again, and the new one carries no flag.
    let changes = step(&mut state, &mut rng, ALICE, Action::Shuffle);
    let remint = remint_of(&changes, h[0]);
    assert_eq!(remint.held_by, engine::HeldBy::Nobody);
    let card = card_of(&state, remint.new);
    assert!(!card.revealed && card.shown_to.is_empty());
    for viewer in VIEWERS {
        assert!(!patch_ids(&state, &changes, viewer).1.contains(&h[0]));
    }
}

#[test]
fn a_mulligan_of_a_privately_shown_hand_tells_everyone_the_same_thing() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    // Two cards shown to Bob, the rest never shown: after the mulligan no chair can tell which.
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[0], h[1]]), true),
    );
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 7 },
    );
    // Every old hand id was in every chair's patch of its draw, so every chair forgets it —
    // shown or not, the same rule (`HeldBy::Everyone`); a private show adds nothing here.
    for id in &h {
        assert_eq!(remint_of(&changes, *id).held_by, engine::HeldBy::Everyone);
        assert!(!changes.private_to.contains_key(id));
    }
    let new_hand = hand(&state, ALICE);
    for viewer in VIEWERS {
        let (cards, removed) = patch_ids(&state, &changes, viewer);
        assert_eq!(
            removed.intersection(&set(&h)).count(),
            h.len(),
            "{viewer:?}"
        );
        // The new hand is Alice's alone, and no new id is ever in `removed`.
        for id in &new_hand {
            assert!(!removed.contains(id), "{viewer:?}");
            assert_eq!(cards.contains(id), viewer == Some(ALICE), "{viewer:?}");
            let card = card_of(&state, *id);
            assert!(!card.revealed && card.shown_to.is_empty());
        }
    }
}

#[test]
fn trackers_aimed_at_a_seen_hand_card_answer_wrong_zone_and_change_nothing() {
    let (mut state, mut rng) = started();
    // Alice's commander goes to her hand (h_cmd), and is shown to Bob; h[0] is revealed.
    let general = *seat_of(&state, ALICE).command.first().expect("a commander");
    step(&mut state, &mut rng, ALICE, mv(general, Zone::Hand));
    let h = hand(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![general]), true),
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: h[0],
            revealed: true,
        },
    );
    let counter = |card| Action::Counter {
        card,
        name: "+1/+1".to_string(),
        delta: 1,
    };
    let cast = |card| Action::CommanderCast { card, delta: 1 };
    // Bob may read the shown card: it is a card in the wrong zone, never a made-up id. Cara
    // may not: the made-up-id answer, so the error does not say it exists.
    for action in [counter(general), cast(general)] {
        assert_eq!(
            refused(&mut state, &mut rng, BOB, action.clone()),
            ActionError::WrongZone
        );
        assert_eq!(
            refused(&mut state, &mut rng, CARA, action),
            ActionError::NoSuchCard
        );
    }
    // A card revealed to the table is readable by every seat — `wrong_zone` to both.
    for seat in [BOB, CARA] {
        for action in [counter(h[0]), cast(h[0])] {
            assert_eq!(
                refused(&mut state, &mut rng, seat, action),
                ActionError::WrongZone
            );
        }
    }
    // An unshown, unrevealed hand card: unknown to both.
    let hidden = *h.iter().find(|id| **id != h[0] && **id != general).unwrap();
    for seat in [BOB, CARA] {
        assert_eq!(
            refused(&mut state, &mut rng, seat, counter(hidden)),
            ActionError::NoSuchCard
        );
    }
    // Its owner is told the zone is wrong too (her own hand).
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, counter(general)),
        ActionError::WrongZone
    );
}

#[test]
fn a_concede_with_a_designation_and_a_seen_hand_is_one_action() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetDesignation {
            designation: Designation::Monarch,
            held: true,
        },
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: h[0],
            revealed: true,
        },
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[1]]), true),
    );
    assert_eq!(state.table.monarch, Some(ALICE));
    assert_eq!(state.turn.active_seat, Some(ALICE));

    // `step` asserts one version and one log line.
    let changes = step(&mut state, &mut rng, ALICE, Action::Concede);
    assert_eq!(
        last_log(&state),
        "Alice conceded — the monarch is unclaimed — Bob's turn (turn 2)"
    );
    assert_eq!(state.table.monarch, None);
    assert_eq!(state.turn.active_seat, Some(BOB));
    assert!(
        h.iter()
            .all(|id| !card_of(&state, *id).revealed && card_of(&state, *id).shown_to.is_empty())
    );
    assert_eq!(changes.private_to, [(h[1], BTreeSet::from([BOB]))].into());
    for viewer in VIEWERS {
        let patch = view::patch_for(&state, &changes, viewer);
        assert_eq!(patch.table.monarch, None, "{viewer:?}");
        assert_eq!(patch.turn.active_seat, Some(BOB), "{viewer:?}");
        assert_eq!(patch.log.len(), 1, "{viewer:?}");
        let removed: BTreeSet<CardId> = patch.removed.iter().copied().collect();
        let expected = match viewer {
            Some(ALICE) => BTreeSet::new(),
            Some(BOB) => set(&h[..2]),
            _ => set(&h[..1]),
        };
        assert_eq!(removed, expected, "{viewer:?}");
    }
}

#[test]
fn revealing_an_already_revealed_hand_is_a_refused_no_op_but_an_empty_hand_is_not() {
    let (mut state, mut rng) = started();
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: true },
    );
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            ALICE,
            Action::RevealHand { revealed: true }
        ),
        ActionError::Invalid("your hand is already revealed")
    );
    // A card drawn since is not revealed: revealing the hand again is a change, and allowed.
    step(&mut state, &mut rng, ALICE, Action::Draw { n: 1 });
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: true },
    );
    // An empty hand says "no cards" every time: real information, never a no-op.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Mulligan { hand_size: 0 },
    );
    for _ in 0..2 {
        step(
            &mut state,
            &mut rng,
            ALICE,
            Action::RevealHand { revealed: true },
        );
        assert_eq!(last_log(&state), "Alice revealed their hand (no cards)");
    }
}

// ---------- the at-random hand picks (`random_from_hand`) against reveals and shows ----------

fn at_random(count: u32, outcome: RandomHandOutcome) -> Action {
    Action::RandomFromHand { count, outcome }
}

/// Put every card of `seat`'s hand but the first `keep` on top of its library.
fn trim_hand(state: &mut RoomState, rng: &mut PlayRng, seat: SeatId, keep: usize) {
    for id in hand(state, seat).into_iter().skip(keep) {
        step(state, rng, seat, mv(id, Zone::Library));
    }
}

#[test]
fn a_random_reveal_is_the_same_reveal_and_ends_by_the_same_paths() {
    let (mut state, mut rng) = started();
    let h = hand(&state, ALICE);
    // h[0] shown to Bob only, before the reveal.
    step(
        &mut state,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[0]]), true),
    );
    // Reveal the whole hand at random: every card is `revealed`, exactly as `reveal_hand`
    // would leave it, every chair sees all seven, and h[0] keeps its show to Bob.
    let changes = step(
        &mut state,
        &mut rng,
        ALICE,
        at_random(7, RandomHandOutcome::Reveal),
    );
    assert_eq!(changes.cards, set(&h), "every card flipped");
    assert!(changes.private_to.is_empty(), "a reveal is public");
    assert!(h.iter().all(|id| card_of(&state, *id).revealed));
    assert_eq!(card_of(&state, h[0]).shown_to, vec![BOB]);
    for viewer in VIEWERS {
        assert_eq!(hand_list(&state, viewer, ALICE), h, "{viewer:?}");
    }
    assert_eq!(
        state.log.last().unwrap().kind,
        super::types::LogKind::Random
    );

    // A fully revealed hand: a random reveal is the same refused no-op as `reveal_hand`'s.
    for action in [
        at_random(1, RandomHandOutcome::Reveal),
        Action::RevealHand { revealed: true },
    ] {
        assert_eq!(
            refused(&mut state, &mut rng, ALICE, action),
            ActionError::Invalid("your hand is already revealed")
        );
    }
    // `reveal_hand { revealed: false }` ends a random reveal; the private show outlives it.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::RevealHand { revealed: false },
    );
    assert!(h.iter().all(|id| !card_of(&state, *id).revealed));
    assert_eq!(hand_list(&state, Some(BOB), ALICE), vec![h[0]]);
    assert!(hand_list(&state, Some(CARA), ALICE).is_empty());

    // Reveal at random again, then: leaving the hand ends it (`relocate`'s conceal)…
    step(
        &mut state,
        &mut rng,
        ALICE,
        at_random(7, RandomHandOutcome::Reveal),
    );
    step(&mut state, &mut rng, ALICE, mv(h[1], Zone::Library));
    assert!(!card_of(&state, h[1]).revealed);
    // …and so does a concede, in the concede's own line.
    let changes = step(&mut state, &mut rng, ALICE, Action::Concede);
    assert!(last_log(&state).starts_with("Alice conceded"));
    assert!(
        hand(&state, ALICE)
            .iter()
            .all(|id| !card_of(&state, *id).revealed && card_of(&state, *id).shown_to.is_empty())
    );
    assert_eq!(changes.private_to, BTreeMap::new());
    for viewer in [Some(BOB), Some(CARA), None] {
        assert!(hand_list(&state, viewer, ALICE).is_empty(), "{viewer:?}");
    }
}

#[test]
fn a_random_reveal_over_a_partly_revealed_hand_draws_over_the_whole_hand() {
    // Not a no-op: something could become public. A pick already revealed stays revealed and
    // is not re-sent as a change; the line names every pick (all public now).
    let mut picked_a_revealed_one = false;
    let mut picked_a_hidden_one = false;
    for seed in 0..40 {
        let (mut state, _) = started();
        let mut rng = PlayRng::seeded(seed);
        let h = hand(&state, ALICE);
        for id in &h[..6] {
            step(
                &mut state,
                &mut rng,
                ALICE,
                Action::Reveal {
                    card: *id,
                    revealed: true,
                },
            );
        }
        let changes = step(
            &mut state,
            &mut rng,
            ALICE,
            at_random(1, RandomHandOutcome::Reveal),
        );
        let line = last_log(&state);
        let named: Vec<CardId> = h
            .iter()
            .copied()
            .filter(|id| line.ends_with(&format!(": {}", card_of(&state, *id).def.name)))
            .collect();
        assert_eq!(named.len(), 1, "{line}");
        if named[0] == h[6] {
            picked_a_hidden_one = true;
            assert_eq!(changes.cards, set(&[h[6]]));
        } else {
            picked_a_revealed_one = true;
            assert!(changes.cards.is_empty(), "nothing new flipped");
            assert!(!card_of(&state, h[6]).revealed);
        }
    }
    assert!(picked_a_revealed_one && picked_a_hidden_one);
}

#[test]
fn a_shown_card_discarded_or_exiled_at_random_loses_the_show_like_any_move() {
    // Alice holds x (shown to Bob) and y (hidden). One card at random leaves: whichever it
    // is lands public, concealed (`relocate`), and the other stays exactly as it was; Cara
    // learns only what landed, and the line names only that card.
    let mut hit = BTreeSet::new();
    for seed in 0..24 {
        for outcome in [RandomHandOutcome::Discard, RandomHandOutcome::Exile] {
            let (mut state, mut rng) = started();
            trim_hand(&mut state, &mut rng, ALICE, 2);
            let h = hand(&state, ALICE);
            let (x, y) = (h[0], h[1]);
            step(&mut state, &mut rng, ALICE, show(BOB, Some(vec![x]), true));
            let mut rng = PlayRng::seeded(seed);
            let changes = step(&mut state, &mut rng, ALICE, at_random(1, outcome));
            let to = if outcome == RandomHandOutcome::Discard {
                Zone::Graveyard
            } else {
                Zone::Exile
            };
            let (gone, kept) = if card_of(&state, x).zone == to {
                (x, y)
            } else {
                (y, x)
            };
            hit.insert((outcome == RandomHandOutcome::Discard, gone == x));
            let moved = card_of(&state, gone);
            assert_eq!(moved.zone, to);
            assert!(!moved.face_down && !moved.revealed && moved.shown_to.is_empty());
            assert!(
                changes.private_to.is_empty(),
                "a face-up move re-mints nothing"
            );
            assert!(changes.reminted.is_empty());
            assert_eq!(hand(&state, ALICE), vec![kept]);
            // Every chair sees the card that landed; the one left is as before.
            for viewer in VIEWERS {
                assert!(patch_ids(&state, &changes, viewer).0.contains(&gone));
            }
            let bob_sees_kept = kept == x;
            assert_eq!(
                hand_list(&state, Some(BOB), ALICE).contains(&kept),
                bob_sees_kept
            );
            for viewer in [Some(CARA), None] {
                assert!(hand_list(&state, viewer, ALICE).is_empty(), "{viewer:?}");
                let (cards, removed) = patch_ids(&state, &changes, viewer);
                assert!(
                    !cards.contains(&kept) && !removed.contains(&kept),
                    "{viewer:?}"
                );
            }
            let line = last_log(&state);
            assert!(line.contains(&card_of(&state, gone).def.name), "{line}");
            assert!(!line.contains(&card_of(&state, kept).def.name), "{line}");
        }
    }
    assert_eq!(hit.len(), 4, "both outcomes, both cards: {hit:?}");
}

#[test]
fn a_random_pick_is_uniform_over_a_mixed_hand_and_names_no_slot() {
    // h[0], h[1] revealed to the table; h[2], h[3] shown to Bob; h[4..7] hidden. One card
    // discarded at random 7000 times: every card ~1000 (±15%), whatever its visibility, and
    // the line is the picked card's name alone — no position in it.
    let (mut base, mut rng) = started();
    let h = hand(&base, ALICE);
    for id in &h[..2] {
        step(
            &mut base,
            &mut rng,
            ALICE,
            Action::Reveal {
                card: *id,
                revealed: true,
            },
        );
    }
    step(
        &mut base,
        &mut rng,
        ALICE,
        show(BOB, Some(vec![h[2], h[3]]), true),
    );
    let mut counts: BTreeMap<CardId, u32> = BTreeMap::new();
    for seed in 0..7000 {
        let mut state = base.clone();
        let mut rng = PlayRng::seeded(seed);
        engine::apply(
            &mut state,
            ALICE,
            at_random(1, RandomHandOutcome::Discard),
            &mut rng,
            now(),
        )
        .expect("accepted");
        let gone = *seat_of(&state, ALICE)
            .graveyard
            .last()
            .expect("one discarded");
        let name = &card_of(&state, gone).def.name;
        assert_eq!(
            last_log(&state),
            format!("Alice discarded a card at random: {name}")
        );
        *counts.entry(gone).or_default() += 1;
    }
    assert_eq!(counts.len(), 7, "{counts:?}");
    assert!(
        counts.values().all(|c| (850..=1150).contains(c)),
        "{counts:?}"
    );
}
