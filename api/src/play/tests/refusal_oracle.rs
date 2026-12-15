//! A refusal is no oracle over what the actor's view hides. Every card-addressing action
//! answers `no_such_card` — the code **and** the message a made-up id gets — for any card the
//! actor's view does not hold (`view::knows_of`): another seat's unrevealed hand card whose id
//! the actor learned earlier (a draw puts every drawn id in everyone else's `removed`), the old
//! id of a hand card re-minted on its way face down, an unshown library card, another seat's
//! sideboard card. Otherwise "`not_your_card` = still in that hand, `no_such_card` = that was
//! the one turned face down" would undo the face-down re-mint. A card the actor *may* read
//! (revealed to the table, shown to it) keeps the answer it always had.

use super::{ALICE, BOB, act, card_of, fails, mv, play_from_hand, seat_of, started};
use crate::play::engine::ActionError;
use crate::play::types::{Action, CardId, Placement, RoomState, Zone};

/// Every card-addressing action, aimed at `probe`. `own` is a permanent Alice controls (the
/// other half of a batch, or the card an `attach` target probe is attached from).
fn probes(probe: CardId, own: CardId) -> Vec<Action> {
    vec![
        Action::Tap {
            card: probe,
            tapped: true,
        },
        mv(probe, Zone::Graveyard),
        Action::SetPosition {
            card: probe,
            x: 0.3,
            y: 0.3,
        },
        Action::GiveControl {
            card: probe,
            to: BOB,
        },
        Action::TakeControl {
            card: probe,
            x: None,
            y: None,
        },
        Action::Attach {
            card: probe,
            to: None,
        },
        Action::Attach {
            card: own,
            to: Some(probe),
        },
        Action::ToggleFace { card: probe },
        Action::SetFaceDown {
            card: probe,
            face_down: true,
        },
        Action::Reveal {
            card: probe,
            revealed: true,
        },
        Action::LetLook {
            card: probe,
            seat: Some(ALICE),
        },
        Action::Counter {
            card: probe,
            name: "charge".to_string(),
            delta: 1,
        },
        Action::CommanderCast {
            card: probe,
            delta: 1,
        },
        Action::CloneCard { card: probe },
        Action::ShowHand {
            seat: BOB,
            cards: Some(vec![probe]),
            shown: true,
        },
        Action::MoveCards {
            cards: vec![own, probe],
            zone: Zone::Graveyard,
            placement: Some(Placement::Top),
            face_down: None,
        },
        Action::MoveCards {
            cards: vec![probe],
            zone: Zone::Exile,
            placement: None,
            face_down: Some(true),
        },
        Action::TapCards {
            cards: vec![own, probe],
            tapped: true,
        },
        Action::CounterCards {
            cards: vec![own, probe],
            name: "charge".to_string(),
            delta: 1,
        },
        // `random_card`'s `cards` (`knows_of`), and the peek-driven library doors
        // (`was_peeked`; `move_library_card` refuses a card the actor does not own first).
        Action::RandomCard {
            seat: BOB,
            zone: Zone::Graveyard,
            cards: Some(vec![probe]),
        },
        Action::MoveLibraryCard {
            card: probe,
            zone: Zone::Graveyard,
            placement: None,
            x: None,
            y: None,
            face_down: None,
        },
        Action::ReorderTop { cards: vec![probe] },
        Action::BottomRandom { cards: vec![probe] },
    ]
}

/// A table where Alice has learned a handful of ids her view no longer (or never) holds.
struct Probed {
    state: RoomState,
    rng: crate::play::rng::PlayRng,
    /// Alice's own permanent.
    own: CardId,
    /// (what it is, the id) — each one Alice's view lacks.
    unseen: Vec<(&'static str, CardId)>,
}

fn probed() -> Probed {
    let (mut state, mut rng) = started(2);
    let own = play_from_hand(&mut state, &mut rng, ALICE, 0);

    let bobs_hand = seat_of(&state, BOB).hand.clone();
    // Bob turns one hand card face down onto his battlefield (a morph): it is re-minted, so
    // its old id — which Alice saw land in her `removed` when Bob drew it — names nothing.
    let morphed = bobs_hand[1];
    act(
        &mut state,
        &mut rng,
        BOB,
        Action::MoveCard {
            card: morphed,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: Some(true),
            face: None,
        },
    );
    assert!(!state.cards.contains_key(&morphed), "re-minted face down");
    // Bob puts another hand card into his sideboard.
    let sideboarded = bobs_hand[2];
    act(&mut state, &mut rng, BOB, mv(sideboarded, Zone::Sideboard));
    assert_eq!(card_of(&state, sideboarded).zone, Zone::Sideboard);

    let unseen = vec![
        ("a made-up id", 4_000_000_000),
        ("another seat's unrevealed hand card", bobs_hand[0]),
        ("the old id of a hand card turned face down", morphed),
        (
            "another seat's unshown library card",
            seat_of(&state, BOB).library[0],
        ),
        (
            "the actor's own unshown library card",
            seat_of(&state, ALICE).library[0],
        ),
        ("another seat's sideboard card", sideboarded),
    ];
    assert!(!state.cards.contains_key(&4_000_000_000));
    Probed {
        state,
        rng,
        own,
        unseen,
    }
}

#[test]
fn every_card_addressing_action_answers_an_unseen_card_like_a_made_up_id() {
    let Probed {
        mut state,
        mut rng,
        own,
        unseen,
    } = probed();
    let version = state.version;
    let log = state.log.len();
    for (what, probe) in unseen {
        for action in probes(probe, own) {
            let err = fails(&mut state, &mut rng, ALICE, action.clone());
            assert_eq!(err, ActionError::NoSuchCard, "{what}: {action:?}");
            assert_eq!(err.code(), "no_such_card", "{what}: {action:?}");
            assert_eq!(err.to_string(), "no such card", "{what}: {action:?}");
        }
    }
    assert_eq!(state.version, version, "no refusal changed anything");
    assert_eq!(state.log.len(), log);
}

#[test]
fn a_hand_card_the_actor_may_read_keeps_its_answers() {
    let (mut state, mut rng) = started(2);
    let own = play_from_hand(&mut state, &mut rng, ALICE, 0);
    let hand = seat_of(&state, BOB).hand.clone();
    let (revealed, shown) = (hand[0], hand[1]);
    act(
        &mut state,
        &mut rng,
        BOB,
        Action::Reveal {
            card: revealed,
            revealed: true,
        },
    );
    act(
        &mut state,
        &mut rng,
        BOB,
        Action::ShowHand {
            seat: ALICE,
            cards: Some(vec![shown]),
            shown: true,
        },
    );
    for probe in [revealed, shown] {
        // Alice can see it is in Bob's hand: who may act on it, and where it is, is no secret.
        for action in [
            Action::Tap {
                card: probe,
                tapped: true,
            },
            mv(probe, Zone::Graveyard),
            Action::ToggleFace { card: probe },
            Action::Reveal {
                card: probe,
                revealed: false,
            },
            Action::TapCards {
                cards: vec![own, probe],
                tapped: true,
            },
        ] {
            assert_eq!(
                fails(&mut state, &mut rng, ALICE, action.clone()),
                ActionError::NotYourCard,
                "{action:?}"
            );
        }
        for action in [
            Action::TakeControl {
                card: probe,
                x: None,
                y: None,
            },
            Action::Attach {
                card: own,
                to: Some(probe),
            },
            Action::CloneCard { card: probe },
            Action::Counter {
                card: probe,
                name: "charge".to_string(),
                delta: 1,
            },
        ] {
            assert_eq!(
                fails(&mut state, &mut rng, ALICE, action.clone()),
                ActionError::WrongZone,
                "{action:?}"
            );
        }
    }
}

#[test]
fn a_shown_library_top_is_known_but_still_not_addressable_by_the_ordinary_doors() {
    let (mut state, mut rng) = started(2);
    let own = play_from_hand(&mut state, &mut rng, ALICE, 0);
    act(&mut state, &mut rng, BOB, Action::RevealTop { n: 1 });
    let top = seat_of(&state, BOB).library[0];
    let below = seat_of(&state, BOB).library[1];
    // The move doors never address a library card through `controlled`.
    assert_eq!(
        fails(&mut state, &mut rng, ALICE, mv(top, Zone::Graveyard)),
        ActionError::NoSuchCard
    );
    // Readable by every seat, so the zone answers — the unshown card below it does not.
    for (probe, expected) in [
        (top, ActionError::WrongZone),
        (below, ActionError::NoSuchCard),
    ] {
        for action in [
            Action::TakeControl {
                card: probe,
                x: None,
                y: None,
            },
            Action::Attach {
                card: own,
                to: Some(probe),
            },
        ] {
            assert_eq!(
                fails(&mut state, &mut rng, ALICE, action.clone()),
                expected,
                "{action:?}"
            );
        }
    }
}
