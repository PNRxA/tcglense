//! Face-down cards in exile (foretell, hideaway, Gonti, Bomat Courier): whole sequences, with
//! what **every** viewer gets — the owner, the seat that may look when it is not the owner, a
//! third seat and a spectator — checked after every step, through both the snapshot
//! (`view::snapshot_for`) and the step's own patch (`view::patch_for`), plus the log line.
//!
//! The rule under test: a face-down exiled card is seen whole by its one `visible_to` seat
//! and by nobody else (its owner included when it is not that seat) — an id with nothing
//! stale on it; it answers to its owner and to that seat; it gets a fresh id when it goes
//! face down out of a hidden zone; and no log line ever names it while it is hidden.

use super::*;
use crate::play::types::CardView;

const VIEWERS: [Option<SeatId>; 4] = [Some(ALICE), Some(BOB), Some(CARA), None];

fn exile_face_down(card: CardId) -> Action {
    Action::MoveCard {
        card,
        zone: Zone::Exile,
        placement: None,
        x: None,
        y: None,
        face_down: Some(true),
    }
}

fn let_look(card: CardId, seat: Option<SeatId>) -> Action {
    Action::LetLook { card, seat }
}

/// One accepted action: exactly one version and one log line.
fn step(
    state: &mut RoomState,
    rng: &mut PlayRng,
    actor: SeatId,
    action: Action,
) -> engine::Outcome {
    let (version, log) = (state.version, state.log.len());
    let out = act(state, rng, actor, action);
    assert_eq!(state.version, version + 1, "one version per step");
    assert_eq!(state.log.len(), log + 1, "one log line per step");
    out
}

/// One refused action: the error, and the table exactly as it was.
fn refused(state: &mut RoomState, rng: &mut PlayRng, actor: SeatId, action: Action) -> ActionError {
    let before = state.clone();
    let err = fails(state, rng, actor, action);
    assert_eq!(*state, before, "a refused action changes nothing");
    err
}

/// The card as `viewer`'s snapshot carries it.
fn in_snapshot(state: &RoomState, viewer: Option<SeatId>, id: CardId) -> Option<CardView> {
    view::snapshot_for(state, viewer)
        .cards
        .into_iter()
        .find(|c| c.id == id)
}

/// The card as `viewer`'s patch of `out` carries it (and whether the patch removes it).
fn in_patch(
    state: &RoomState,
    out: &engine::Outcome,
    viewer: Option<SeatId>,
    id: CardId,
) -> (Option<CardView>, bool) {
    let patch = view::patch_for(state, &out.changes, viewer);
    let card = patch.cards.iter().find(|c| c.id == id).cloned();
    (card, patch.removed.contains(&id))
}

/// A face-down exiled card as anyone but its `visible_to` seat must see it: an id, its
/// owner and zone, face down, who may look — nothing else, nothing stale.
fn assert_scrubbed(view: &CardView, owner: SeatId, visible_to: Option<SeatId>) {
    assert!(view.def.is_none(), "{view:?}");
    assert_eq!(view.zone, Zone::Exile);
    assert!(view.face_down);
    assert_eq!(view.owner, owner);
    assert_eq!(view.controller, owner);
    assert_eq!(view.visible_to, visible_to);
    assert_eq!(view.face_index, 0);
    assert!(view.power_toughness.is_none());
    assert!(view.counters.is_empty());
    assert_eq!((view.x, view.y), (0.0, 0.0));
    assert!(!view.tapped);
    assert!(!view.revealed);
    assert!(view.attached_to.is_none());
}

/// After `out`, `id` is face down in `owner`'s exile, `looker` alone sees it (by name), and
/// every other viewer — in its snapshot and in its patch — gets the scrubbed id.
fn assert_face_down_in_exile(
    state: &RoomState,
    out: &engine::Outcome,
    id: CardId,
    owner: SeatId,
    looker: Option<SeatId>,
    name: &str,
) {
    let card = card_of(state, id);
    assert_eq!(card.zone, Zone::Exile);
    assert!(card.face_down);
    assert_eq!(card.visible_to, looker);
    assert_eq!(card.face_index, 0);
    assert!(seat_of(state, owner).exile.contains(&id));
    for viewer in VIEWERS {
        let snap = in_snapshot(state, viewer, id).expect("an exiled card is always listed");
        let (patched, removed) = in_patch(state, out, viewer, id);
        let patched = patched.expect("the changed card rides every patch");
        assert!(!removed, "{viewer:?}");
        assert_eq!(snap, patched, "snapshot and patch agree for {viewer:?}");
        if viewer.is_some() && viewer == looker {
            assert_eq!(snap.def.as_ref().map(|d| d.name.as_str()), Some(name));
            assert_eq!(snap.visible_to, looker);
        } else {
            assert_scrubbed(&snap, owner, looker);
        }
        let seat = view::snapshot_for(state, viewer)
            .seats
            .into_iter()
            .find(|s| s.id == owner)
            .expect("owner seat");
        assert!(seat.exile.contains(&id), "the exile list carries the id");
    }
}

/// After `out`, every viewer sees `id` whole, by name, with nobody's look on it.
fn assert_public(state: &RoomState, out: &engine::Outcome, id: CardId, name: &str) {
    let card = card_of(state, id);
    assert!(!card.face_down);
    assert_eq!(card.visible_to, None);
    for viewer in VIEWERS {
        let snap = in_snapshot(state, viewer, id).expect("public");
        let (patched, _) = in_patch(state, out, viewer, id);
        assert_eq!(Some(&snap), patched.as_ref(), "{viewer:?}");
        assert_eq!(snap.def.as_ref().map(|d| d.name.as_str()), Some(name));
        assert!(!snap.face_down);
        assert_eq!(snap.visible_to, None);
    }
}

/// No log line from index `from` on names `name`.
fn assert_log_silent(state: &RoomState, from: usize, name: &str) {
    for entry in &state.log[from..] {
        assert!(!entry.text.contains(name), "{:?} names {name}", entry.text);
    }
}

fn name_of(state: &RoomState, id: CardId) -> String {
    card_of(state, id).def.name.clone()
}

// ---------- (a) foretell ----------

/// Foretell from an unrevealed hand: re-minted, the old id in everyone's `removed`.
fn foretell(state: &mut RoomState, rng: &mut PlayRng, seat: SeatId) -> (CardId, String) {
    let old = seat_of(state, seat).hand[0];
    let name = name_of(state, old);
    let out = step(state, rng, seat, exile_face_down(old));
    let id = landed(&out, old);
    assert_ne!(id, old, "a hidden card going face down gets a fresh id");
    assert!(!state.cards.contains_key(&old));
    assert!(!seat_of(state, seat).hand.contains(&old));
    for viewer in VIEWERS {
        let (_, removed) = in_patch(state, &out, viewer, old);
        assert!(removed, "the old id is removed for {viewer:?}");
    }
    assert_eq!(seat_of(state, seat).exile[0], id, "on top of the exile");
    assert_face_down_in_exile(state, &out, id, seat, Some(seat), &name);
    let who = NAMES[(seat - ALICE) as usize];
    assert_eq!(
        last_log(state),
        format!("{who} moved a card to the exile face down")
    );
    (id, name)
}

#[test]
fn foretell_then_cast_names_it_only_when_it_lands() {
    let (mut state, mut rng) = started(3);
    let from = state.log.len();
    let (id, name) = foretell(&mut state, &mut rng, ALICE);
    assert_log_silent(&state, from, &name);
    // Cast: onto the battlefield face up — public from here on, under the same id.
    let out = step(&mut state, &mut rng, ALICE, mv(id, Zone::Battlefield));
    assert_public(&state, &out, id, &name);
    assert_eq!(card_of(&state, id).zone, Zone::Battlefield);
    assert!(!seat_of(&state, ALICE).exile.contains(&id));
    assert_eq!(
        last_log(&state),
        format!("Alice moved {name} to the battlefield")
    );
}

#[test]
fn a_foretold_card_back_to_hand_stays_a_card() {
    let (mut state, mut rng) = started(3);
    let from = state.log.len();
    let (id, name) = foretell(&mut state, &mut rng, ALICE);
    let out = step(&mut state, &mut rng, ALICE, mv(id, Zone::Hand));
    assert_eq!(last_log(&state), "Alice moved a card to the hand");
    assert_log_silent(&state, from, &name);
    let card = card_of(&state, id);
    assert_eq!(
        (card.zone, card.face_down, card.visible_to),
        (Zone::Hand, false, None)
    );
    let (mine, _) = in_patch(&state, &out, Some(ALICE), id);
    let mine = mine.expect("my hand");
    assert_eq!(mine.visible_to, None);
    assert!(!mine.face_down);
    for viewer in [Some(BOB), Some(CARA), None] {
        assert!(in_snapshot(&state, viewer, id).is_none());
        let (card, removed) = in_patch(&state, &out, viewer, id);
        assert!(card.is_none() && removed, "{viewer:?}");
    }
}

// ---------- (b) hideaway ----------

#[test]
fn hideaway_from_a_look_is_reminted_and_later_played() {
    let (mut state, mut rng) = started(3);
    let from = state.log.len();
    let peek = step(&mut state, &mut rng, ALICE, Action::LookTop { n: 4 })
        .peek
        .expect("a peek");
    let old = peek.cards[1].id;
    let name = name_of(&state, old);
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveLibraryCard {
            card: old,
            zone: Zone::Exile,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
        },
    );
    let id = landed(&out, old);
    assert_ne!(id, old);
    assert!(!seat_of(&state, ALICE).peeked.contains(&old));
    assert!(!seat_of(&state, ALICE).peeked.contains(&id));
    assert_eq!(
        seat_of(&state, ALICE).peeked.len(),
        3,
        "the rest of the look holds"
    );
    assert_face_down_in_exile(&state, &out, id, ALICE, Some(ALICE), &name);
    assert_eq!(
        last_log(&state),
        "Alice moved a card to the exile face down"
    );
    assert_log_silent(&state, from, &name);
    // The old id is gone for good: addressing it is an unknown card.
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, mv(old, Zone::Hand)),
        ActionError::NoSuchCard
    );
    // Later: play it.
    let out = step(&mut state, &mut rng, ALICE, mv(id, Zone::Battlefield));
    assert_public(&state, &out, id, &name);
    assert_eq!(
        last_log(&state),
        format!("Alice moved {name} to the battlefield")
    );
}

// ---------- (c) Gonti ----------

#[test]
fn a_look_handed_to_another_seat_lets_it_play_the_card_onto_its_own_battlefield() {
    let (mut state, mut rng) = started(3);
    let from = state.log.len();
    // Bob's own card, exiled face down by Bob, then the look handed to Alice.
    let (id, name) = foretell(&mut state, &mut rng, BOB);
    let out = step(&mut state, &mut rng, BOB, let_look(id, Some(ALICE)));
    assert_eq!(
        last_log(&state),
        "Bob let Alice look at a face-down card in exile"
    );
    assert_face_down_in_exile(&state, &out, id, BOB, Some(ALICE), &name);
    // Bob's own patch loses the def; Alice's gains it.
    let (bobs, _) = in_patch(&state, &out, Some(BOB), id);
    assert!(bobs.expect("listed").def.is_none());
    let (alices, _) = in_patch(&state, &out, Some(ALICE), id);
    assert!(alices.expect("listed").def.is_some());
    assert_log_silent(&state, from, &name);

    // Alice plays it: onto *her* battlefield, owner unchanged, public.
    let out = step(&mut state, &mut rng, ALICE, mv(id, Zone::Battlefield));
    assert_public(&state, &out, id, &name);
    let card = card_of(&state, id);
    assert_eq!((card.owner, card.controller), (BOB, ALICE));
    assert!(seat_of(&state, ALICE).battlefield.contains(&id));
    assert!(!seat_of(&state, BOB).exile.contains(&id));
    assert_eq!(
        last_log(&state),
        format!("Alice moved {name} to the battlefield")
    );
}

#[test]
fn a_looker_moving_the_card_anywhere_else_puts_it_in_the_owners_zone() {
    let (mut state, mut rng) = started(3);
    let from = state.log.len();
    let (id, name) = foretell(&mut state, &mut rng, BOB);
    step(&mut state, &mut rng, BOB, let_look(id, Some(ALICE)));
    // "To hand" is the owner's hand: Alice loses sight of it, Bob gets it.
    let out = step(&mut state, &mut rng, ALICE, mv(id, Zone::Hand));
    assert_eq!(last_log(&state), "Alice moved a card to the hand");
    assert_log_silent(&state, from, &name);
    assert!(seat_of(&state, BOB).hand.contains(&id));
    assert!(!seat_of(&state, ALICE).hand.contains(&id));
    let card = card_of(&state, id);
    assert_eq!(
        (card.zone, card.controller, card.visible_to),
        (Zone::Hand, BOB, None)
    );
    let (bobs, _) = in_patch(&state, &out, Some(BOB), id);
    assert_eq!(
        bobs.expect("Bob's hand").def.map(|d| d.name),
        Some(name.clone())
    );
    for viewer in [Some(ALICE), Some(CARA), None] {
        let (card, removed) = in_patch(&state, &out, viewer, id);
        assert!(card.is_none() && removed, "{viewer:?}");
    }

    // "Cast" another to the graveyard: the owner's graveyard, named.
    let (other, other_name) = foretell(&mut state, &mut rng, BOB);
    step(&mut state, &mut rng, BOB, let_look(other, Some(ALICE)));
    let out = step(&mut state, &mut rng, ALICE, mv(other, Zone::Graveyard));
    assert_public(&state, &out, other, &other_name);
    assert!(seat_of(&state, BOB).graveyard.contains(&other));
    assert_eq!(
        last_log(&state),
        format!("Alice moved {other_name} to the graveyard")
    );
}

// ---------- (d) nobody may look ----------

#[test]
fn a_look_handed_to_nobody_hides_it_from_its_owner_until_taken_back() {
    let (mut state, mut rng) = started(3);
    let from = state.log.len();
    let (id, name) = foretell(&mut state, &mut rng, ALICE);
    let out = step(&mut state, &mut rng, ALICE, let_look(id, None));
    assert_eq!(
        last_log(&state),
        "Alice let nobody look at a face-down card in exile"
    );
    assert_face_down_in_exile(&state, &out, id, ALICE, None, &name);
    // Nobody may look, and a non-owner still may not act on it.
    assert_eq!(
        refused(&mut state, &mut rng, BOB, let_look(id, Some(BOB))),
        ActionError::NotYourCard
    );
    // The owner takes the look back (logged, never silent).
    let out = step(&mut state, &mut rng, ALICE, let_look(id, Some(ALICE)));
    assert_eq!(
        last_log(&state),
        "Alice may now look at a face-down card in exile"
    );
    assert_face_down_in_exile(&state, &out, id, ALICE, Some(ALICE), &name);
    // Setting what it already is is still one step.
    let out = step(&mut state, &mut rng, ALICE, let_look(id, Some(ALICE)));
    assert_face_down_in_exile(&state, &out, id, ALICE, Some(ALICE), &name);
    assert_log_silent(&state, from, &name);
}

// ---------- (e) face up / face down in place ----------

#[test]
fn the_owner_turns_a_face_down_exiled_card_face_up_in_place() {
    let (mut state, mut rng) = started(3);
    let (id, name) = foretell(&mut state, &mut rng, ALICE);
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetFaceDown {
            card: id,
            face_down: false,
        },
    );
    assert_public(&state, &out, id, &name);
    assert_eq!(card_of(&state, id).zone, Zone::Exile);
    assert_eq!(last_log(&state), format!("Alice turned {name} face up"));
}

#[test]
fn the_looker_turns_it_face_up_in_its_owners_exile() {
    let (mut state, mut rng) = started(3);
    let (id, name) = foretell(&mut state, &mut rng, BOB);
    step(&mut state, &mut rng, BOB, let_look(id, Some(ALICE)));
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetFaceDown {
            card: id,
            face_down: false,
        },
    );
    assert_public(&state, &out, id, &name);
    assert!(seat_of(&state, BOB).exile.contains(&id));
    assert_eq!(last_log(&state), format!("Alice turned {name} face up"));
    // Face up, it answers to its owner alone again.
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, mv(id, Zone::Hand)),
        ActionError::NotYourCard
    );
}

#[test]
fn a_face_up_exiled_card_turned_face_down_keeps_its_id_and_is_named() {
    let (mut state, mut rng) = started(3);
    let card = seat_of(&state, ALICE).hand[0];
    let name = name_of(&state, card);
    let out = step(&mut state, &mut rng, ALICE, mv(card, Zone::Exile));
    assert_public(&state, &out, card, &name);
    assert_eq!(last_log(&state), format!("Alice moved {name} to the exile"));
    // Only its owner may turn it down.
    assert_eq!(
        refused(
            &mut state,
            &mut rng,
            BOB,
            Action::SetFaceDown {
                card,
                face_down: true
            }
        ),
        ActionError::NotYourCard
    );
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetFaceDown {
            card,
            face_down: true,
        },
    );
    assert!(
        out.changes.removed.is_empty(),
        "the table watched it go down"
    );
    assert_face_down_in_exile(&state, &out, card, ALICE, Some(ALICE), &name);
    assert_eq!(last_log(&state), format!("Alice turned {name} face down"));
}

// ---------- (f) refusals ----------

#[test]
fn only_the_owner_and_the_looker_may_act_and_every_refusal_changes_nothing() {
    let (mut state, mut rng) = started(3);
    let (id, _) = foretell(&mut state, &mut rng, ALICE);
    step(&mut state, &mut rng, ALICE, let_look(id, Some(BOB)));
    // A third seat: not its card, whatever it tries.
    for action in [
        mv(id, Zone::Battlefield),
        exile_face_down(id),
        Action::SetFaceDown {
            card: id,
            face_down: false,
        },
        let_look(id, Some(CARA)),
        Action::ToggleFace { card: id },
    ] {
        assert_eq!(
            refused(&mut state, &mut rng, CARA, action),
            ActionError::NotYourCard
        );
    }
    // The owner and the looker: never a face to flip, and nothing battlefield-only.
    for actor in [ALICE, BOB] {
        for action in [
            Action::ToggleFace { card: id },
            Action::Tap {
                card: id,
                tapped: true,
            },
            Action::Counter {
                card: id,
                name: "+1/+1".to_string(),
                delta: 1,
            },
            Action::Attach { card: id, to: None },
            Action::CloneCard { card: id },
            Action::SetPosition {
                card: id,
                x: 0.1,
                y: 0.1,
            },
            Action::Reveal {
                card: id,
                revealed: true,
            },
        ] {
            assert_eq!(
                refused(&mut state, &mut rng, actor, action),
                ActionError::WrongZone,
                "{actor}"
            );
        }
        assert_eq!(
            refused(&mut state, &mut rng, actor, let_look(id, Some(999))),
            ActionError::NoSuchSeat
        );
    }
    // `let_look` needs a face-down exiled card.
    let in_hand = seat_of(&state, ALICE).hand[0];
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, let_look(in_hand, Some(BOB))),
        ActionError::WrongZone
    );
    let face_up = seat_of(&state, ALICE).hand[1];
    step(&mut state, &mut rng, ALICE, mv(face_up, Zone::Exile));
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, let_look(face_up, Some(BOB))),
        ActionError::WrongZone
    );
    let on_board = play_from_hand(&mut state, &mut rng, ALICE, 1);
    assert_eq!(
        refused(&mut state, &mut rng, ALICE, let_look(on_board, Some(BOB))),
        ActionError::WrongZone
    );
    // A look handed on does not lend the card's other zones: Bob can't touch Alice's hand.
    assert_eq!(
        refused(&mut state, &mut rng, BOB, mv(in_hand, Zone::Graveyard)),
        ActionError::NotYourCard
    );
}

// ---------- (g) off the battlefield ----------

#[test]
fn a_permanent_exiled_face_down_is_scrubbed_of_everything_it_was() {
    let (mut state, mut rng) = started(3);
    let id = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let aura = play_from_hand(&mut state, &mut rng, ALICE, 0);
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Counter {
            card: id,
            name: "+1/+1".to_string(),
            delta: 2,
        },
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Attach {
            card: aura,
            to: Some(id),
        },
    );
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Tap {
            card: id,
            tapped: true,
        },
    );
    // A drag is not logged: `act`, not `step`.
    act(
        &mut state,
        &mut rng,
        ALICE,
        Action::SetPosition {
            card: id,
            x: 0.8,
            y: 0.7,
        },
    );
    {
        let card = state.cards.get_mut(&id).expect("the card");
        card.def = double_faced(&card.def.name.clone());
        card.face_index = 1;
        card.power_toughness = Some("3/3".to_string());
    }
    let name = name_of(&state, id);
    let from = state.log.len();
    let out = step(&mut state, &mut rng, ALICE, exile_face_down(id));
    assert!(
        out.changes.removed.is_empty(),
        "a public source keeps its id"
    );
    assert_face_down_in_exile(&state, &out, id, ALICE, Some(ALICE), &name);
    let card = card_of(&state, id);
    assert!(card.counters.is_empty() && !card.tapped && card.attached_to.is_none());
    // What was strapped to it stays, unattached, and rides the patch.
    assert!(out.changes.cards.contains(&aura));
    assert_eq!(card_of(&state, aura).attached_to, None);
    assert_eq!(
        last_log(&state),
        "Alice moved a card to the exile face down"
    );
    assert_log_silent(&state, from, &name);

    // A token exiled face down ceases to exist.
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::CreateToken {
            name: "Spirit".to_string(),
            card_id: None,
            type_line: None,
            power_toughness: None,
            colors: Vec::new(),
            x: None,
            y: None,
            count: 1,
        },
    );
    let token = *seat_of(&state, ALICE)
        .battlefield
        .last()
        .expect("the token");
    let out = step(&mut state, &mut rng, ALICE, exile_face_down(token));
    assert!(!state.cards.contains_key(&token));
    assert!(!seat_of(&state, ALICE).exile.contains(&token));
    for viewer in VIEWERS {
        assert!(in_patch(&state, &out, viewer, token).1);
    }
}

// ---------- (h) exile → exile ----------

#[test]
fn a_reorder_within_exile_keeps_it_face_down_and_keeps_the_look() {
    let (mut state, mut rng) = started(3);
    let from = state.log.len();
    let (first, first_name) = foretell(&mut state, &mut rng, ALICE);
    let (second, second_name) = foretell(&mut state, &mut rng, ALICE);
    step(&mut state, &mut rng, ALICE, let_look(second, Some(BOB)));
    // The owner moves it to the bottom, `face_down` absent: still down, still Bob's look.
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: second,
            zone: Zone::Exile,
            placement: Some(Placement::Bottom),
            x: None,
            y: None,
            face_down: None,
        },
    );
    assert!(out.changes.removed.is_empty());
    assert_eq!(seat_of(&state, ALICE).exile.last(), Some(&second));
    assert_face_down_in_exile(&state, &out, second, ALICE, Some(BOB), &second_name);
    assert_eq!(
        last_log(&state),
        "Alice moved a card to the exile face down"
    );
    // The looker re-orders it with `face_down: true`: the look stays Bob's.
    let out = step(&mut state, &mut rng, BOB, exile_face_down(second));
    assert_eq!(seat_of(&state, ALICE).exile[0], second);
    assert_face_down_in_exile(&state, &out, second, ALICE, Some(BOB), &second_name);
    // The other face-down card, untouched, is still Alice's alone.
    assert!(!out.changes.cards.contains(&first));
    for viewer in VIEWERS {
        let seen = in_snapshot(&state, viewer, first).expect("listed");
        if viewer == Some(ALICE) {
            assert_eq!(seen.def.map(|d| d.name), Some(first_name.clone()));
        } else {
            assert_scrubbed(&seen, ALICE, Some(ALICE));
        }
    }
    assert_log_silent(&state, from, &second_name);
    assert_log_silent(&state, from, &first_name);
    // `face_down: false` turns it up, named.
    let out = step(
        &mut state,
        &mut rng,
        BOB,
        Action::MoveCard {
            card: second,
            zone: Zone::Exile,
            placement: None,
            x: None,
            y: None,
            face_down: Some(false),
        },
    );
    assert_public(&state, &out, second, &second_name);
    assert_eq!(
        last_log(&state),
        format!("Bob moved {second_name} to the exile")
    );
}

// ---------- (i) the graveyard has no face-down state ----------

#[test]
fn face_down_into_the_graveyard_is_ignored() {
    let (mut state, mut rng) = started(3);
    let card = seat_of(&state, ALICE).hand[0];
    let name = name_of(&state, card);
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card,
            zone: Zone::Graveyard,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
        },
    );
    assert!(out.changes.removed.is_empty(), "nothing went face down");
    assert_public(&state, &out, card, &name);
    assert_eq!(
        last_log(&state),
        format!("Alice moved {name} to the graveyard")
    );
    // And from the public graveyard into exile face down keeps its id too.
    let out = step(&mut state, &mut rng, ALICE, exile_face_down(card));
    assert!(out.changes.removed.is_empty());
    assert_face_down_in_exile(&state, &out, card, ALICE, Some(ALICE), &name);
    assert_eq!(
        last_log(&state),
        "Alice moved a card to the exile face down"
    );
}

// ---------- (j) the re-mint ----------

#[test]
fn only_a_hidden_source_is_reminted() {
    let (mut state, mut rng) = started(3);
    // A revealed hand card: the table saw it, it keeps its id.
    let shown = seat_of(&state, ALICE).hand[0];
    step(
        &mut state,
        &mut rng,
        ALICE,
        Action::Reveal {
            card: shown,
            revealed: true,
        },
    );
    let out = step(&mut state, &mut rng, ALICE, exile_face_down(shown));
    assert!(out.changes.removed.is_empty());
    assert_eq!(landed(&out, shown), shown);
    // An unrevealed hand card onto the battlefield face down: a fresh id there too, and the
    // fresh one is what its controller then acts on.
    let hidden = seat_of(&state, ALICE).hand[0];
    let out = step(
        &mut state,
        &mut rng,
        ALICE,
        Action::MoveCard {
            card: hidden,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
        },
    );
    let fresh = landed(&out, hidden);
    assert_ne!(fresh, hidden);
    assert_eq!(out.changes.cards.len(), 1);
    assert!(seat_of(&state, ALICE).battlefield.contains(&fresh));
    // A battlefield source keeps its id.
    let out = step(&mut state, &mut rng, ALICE, exile_face_down(fresh));
    assert!(out.changes.removed.is_empty());
    assert!(seat_of(&state, ALICE).exile.contains(&fresh));
    // A card bounced to hand and foretold is not recognisable by the id it had on the
    // battlefield.
    let public = play_from_hand(&mut state, &mut rng, ALICE, 0);
    step(&mut state, &mut rng, ALICE, mv(public, Zone::Hand));
    let out = step(&mut state, &mut rng, ALICE, exile_face_down(public));
    let id = landed(&out, public);
    assert_ne!(id, public);
    for viewer in [Some(BOB), Some(CARA), None] {
        let (_, removed) = in_patch(&state, &out, viewer, public);
        assert!(removed);
        let seen = in_snapshot(&state, viewer, id).expect("listed");
        assert_scrubbed(&seen, ALICE, Some(ALICE));
    }
}

// ---------- persistence ----------

#[test]
fn a_table_saved_before_visible_to_existed_still_loads() {
    let (mut state, mut rng) = started(2);
    play_from_hand(&mut state, &mut rng, ALICE, 0);
    let mut json = serde_json::to_value(&state).expect("serialize");
    for card in json["cards"].as_object_mut().expect("cards").values_mut() {
        card.as_object_mut()
            .expect("a card")
            .remove("visible_to")
            .expect("the field was there");
    }
    let back: RoomState = serde_json::from_value(json).expect("an old table loads");
    assert_eq!(state, back);
    assert!(back.cards.values().all(|c| c.visible_to.is_none()));
}
