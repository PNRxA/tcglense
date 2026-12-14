//! Unit tests for the assistant's bounded wait ([`PlayRegistry::wait_for_change`]) and its two
//! conditions ([`WaitUntil`]): a real registry and room, the real engine through the sockets'
//! own choke point (`apply_action`), on tokio's paused clock — so "it kept waiting until the
//! timeout" is a 30-second virtual wait measured exactly, never a real sleep. The settle
//! (`settle_seconds`) is measured the same way.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::play::engine;
use crate::play::rng::PlayRng;
use crate::play::types::{CardDef, CardFace, Phase, Zone};

const HUMAN: SeatId = 10;
const ASSISTANT: SeatId = 11;
const THIRD: SeatId = 12;
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long a test lets pass before it acts, so the waiter has parked first.
const BEAT: Duration = Duration::from_secs(1);

fn def(name: &str) -> CardDef {
    CardDef {
        card_id: Some(format!("ext-{name}")),
        game: "mtg".to_string(),
        name: name.to_string(),
        faces: vec![CardFace {
            name: name.to_string(),
            mana_cost: None,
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

/// A started game of `seats` seats (the human, the assistant, then a third), the human active.
fn started(seats: usize) -> RoomState {
    let seat_states = [HUMAN, ASSISTANT, THIRD][..seats]
        .iter()
        .enumerate()
        .map(|(index, id)| {
            let mut seat = engine::new_seat_state(
                *id,
                index as i32,
                format!("Seat {id}"),
                *id == HUMAN,
                (0..20).map(|n| def(&format!("Card {id}-{n}"))).collect(),
                None,
                20,
            );
            seat.is_assistant = *id == ASSISTANT;
            seat
        })
        .collect();
    let mut state = engine::new_room_state("constructed", 20, seat_states);
    engine::start_game(&mut state, &mut PlayRng::seeded(3), Utc::now()).expect("start");
    state.turn.active_seat = Some(HUMAN);
    state.turn.phase = Phase::Main1;
    state
}

fn live_room(state: Option<RoomState>) -> (Arc<PlayRegistry>, Arc<Room>) {
    let registry = Arc::new(PlayRegistry::default());
    let room = Arc::new(Room::new(1, state));
    registry
        .rooms
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(1, room.clone());
    (registry, room)
}

/// The assistant's wait, in its own task; answers how long it waited (virtual time).
fn wait(
    registry: &Arc<PlayRegistry>,
    room: &Arc<Room>,
    until: WaitUntil,
) -> tokio::task::JoinHandle<Duration> {
    settling_wait(registry, room, until, Duration::ZERO)
}

/// [`wait`] with a settle (`get_play_table`'s `settle_seconds`).
fn settling_wait(
    registry: &Arc<PlayRegistry>,
    room: &Arc<Room>,
    until: WaitUntil,
    settle: Duration,
) -> tokio::task::JoinHandle<Duration> {
    let (registry, room) = (registry.clone(), room.clone());
    tokio::spawn(async move {
        let began = tokio::time::Instant::now();
        registry
            .wait_for_change(&room, ASSISTANT, until, TIMEOUT, settle)
            .await;
        began.elapsed()
    })
}

async fn act(registry: &PlayRegistry, room: &Arc<Room>, actor: SeatId, action: Action) {
    registry
        .apply_action(room, 0, actor, action)
        .await
        .expect("the move is accepted");
}

fn chat(text: &str) -> Action {
    Action::Chat {
        text: text.to_string(),
    }
}

/// A `your_turn` wait by a caller that has read the table: it names the version it saw (the
/// value is not part of this condition — naming one says "I have seen this table"), and no
/// log line, so the chat baseline is the newest line when the wait begins.
const YOUR_TURN: WaitUntil = WaitUntil::YourTurn {
    after_log_id: None,
    since: Some(1),
};

async fn version(room: &Room) -> u32 {
    room.table
        .lock()
        .await
        .state
        .as_ref()
        .expect("a table")
        .version
}

#[tokio::test(start_paused = true)]
async fn your_turn_ends_when_the_turn_passes_to_the_seat() {
    let (registry, room) = live_room(Some(started(2)));
    let waiting = wait(&registry, &room, YOUR_TURN);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, Action::PassTurn).await;
    assert_eq!(waiting.await.unwrap(), BEAT);
}

#[tokio::test(start_paused = true)]
async fn your_turn_ends_on_another_seats_chat() {
    let (registry, room) = live_room(Some(started(2)));
    let waiting = wait(&registry, &room, YOUR_TURN);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, chat("block with the bear?")).await;
    assert_eq!(waiting.await.unwrap(), BEAT);
}

#[tokio::test(start_paused = true)]
async fn your_turn_ignores_its_own_chat_and_the_opponents_ordinary_moves() {
    let (registry, room) = live_room(Some(started(2)));
    let waiting = wait(&registry, &room, YOUR_TURN);
    tokio::time::sleep(BEAT).await;
    // The assistant narrates; the user draws, plays a card and moves the phase pointer.
    act(&registry, &room, ASSISTANT, chat("I'll wait.")).await;
    act(&registry, &room, HUMAN, Action::Draw { n: 1 }).await;
    let card = room.table.lock().await.state.as_ref().unwrap().seats[0].hand[0];
    act(
        &registry,
        &room,
        HUMAN,
        Action::MoveCard {
            card,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: None,
            face: None,
        },
    )
    .await;
    act(
        &registry,
        &room,
        HUMAN,
        Action::SetPhase {
            phase: Phase::Combat,
        },
    )
    .await;
    // None of it was the assistant's to answer: it waited out the clock.
    assert_eq!(waiting.await.unwrap(), TIMEOUT);
}

#[tokio::test(start_paused = true)]
async fn your_turn_answers_at_once_when_it_already_holds() {
    // Already the assistant's turn.
    let mut state = started(2);
    state.turn.active_seat = Some(ASSISTANT);
    let (registry, room) = live_room(Some(state));
    assert_eq!(
        wait(&registry, &room, YOUR_TURN).await.unwrap(),
        Duration::ZERO
    );

    // A chat line by the user newer than the line the assistant last saw.
    let (registry, room) = live_room(Some(started(2)));
    let seen = room
        .table
        .lock()
        .await
        .state
        .as_ref()
        .unwrap()
        .log
        .last()
        .unwrap()
        .id;
    act(&registry, &room, HUMAN, chat("are you there?")).await;
    let since_seen = WaitUntil::YourTurn {
        after_log_id: Some(seen),
        since: None,
    };
    assert_eq!(
        wait(&registry, &room, since_seen).await.unwrap(),
        Duration::ZERO
    );
    // …but without a baseline, that line is old news: the wait starts after the newest line.
    assert_eq!(wait(&registry, &room, YOUR_TURN).await.unwrap(), TIMEOUT);

    // The assistant's seat is out of a three-seat game (the game goes on without it).
    let (registry, room) = live_room(Some(started(3)));
    act(&registry, &room, ASSISTANT, Action::Concede).await;
    assert_eq!(
        room.table.lock().await.state.as_ref().unwrap().status,
        RoomStatus::Playing
    );
    assert_eq!(
        wait(&registry, &room, YOUR_TURN).await.unwrap(),
        Duration::ZERO
    );
}

#[tokio::test(start_paused = true)]
async fn your_turn_ends_when_the_game_finishes() {
    let (registry, room) = live_room(Some(started(2)));
    let waiting = wait(&registry, &room, YOUR_TURN);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, Action::Concede).await;
    assert_eq!(waiting.await.unwrap(), BEAT);
    assert_eq!(
        room.table.lock().await.state.as_ref().unwrap().status,
        RoomStatus::Finished
    );
}

#[tokio::test(start_paused = true)]
async fn your_turn_in_the_lobby_ends_on_the_start_and_on_any_lobby_change() {
    // The start: the assistant must look at its opening hand, whoever goes first.
    let (registry, room) = live_room(None);
    let waiting = wait(&registry, &room, YOUR_TURN);
    tokio::time::sleep(BEAT).await;
    room.table.lock().await.state = Some(started(2));
    room.notify();
    assert_eq!(waiting.await.unwrap(), BEAT);

    // A lobby push (someone joined, readied, left).
    let (registry, room) = live_room(None);
    let waiting = wait(&registry, &room, YOUR_TURN);
    tokio::time::sleep(BEAT).await;
    room.notify();
    assert_eq!(waiting.await.unwrap(), BEAT);
}

#[tokio::test(start_paused = true)]
async fn your_turn_still_ends_when_the_room_closes_or_a_newer_wait_begins() {
    let (registry, room) = live_room(Some(started(2)));
    let waiting = wait(&registry, &room, YOUR_TURN);
    tokio::time::sleep(BEAT).await;
    registry.close_room(1, "closed");
    assert_eq!(waiting.await.unwrap(), BEAT);

    let (registry, room) = live_room(Some(started(2)));
    let older = wait(&registry, &room, YOUR_TURN);
    tokio::time::sleep(BEAT).await;
    let newer = wait(&registry, &room, YOUR_TURN);
    assert_eq!(older.await.unwrap(), BEAT);
    assert_eq!(newer.await.unwrap(), TIMEOUT);
}

#[tokio::test(start_paused = true)]
async fn change_is_unchanged_any_new_version_ends_it() {
    let (registry, room) = live_room(Some(started(2)));
    let seen = version(&room).await;
    let since = WaitUntil::Change { since: Some(seen) };

    // Nothing moves: the clock runs out.
    assert_eq!(wait(&registry, &room, since).await.unwrap(), TIMEOUT);

    // An ordinary move by the user ends it — so does the assistant's own chat (any change).
    let waiting = wait(&registry, &room, since);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, Action::Draw { n: 1 }).await;
    assert_eq!(waiting.await.unwrap(), BEAT);
    let since = WaitUntil::Change {
        since: Some(version(&room).await),
    };
    let waiting = wait(&registry, &room, since);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, ASSISTANT, chat("hm")).await;
    assert_eq!(waiting.await.unwrap(), BEAT);

    // A version the caller hasn't seen (or none given) answers at once.
    let stale = WaitUntil::Change { since: Some(seen) };
    assert_eq!(wait(&registry, &room, stale).await.unwrap(), Duration::ZERO);
    let none = WaitUntil::Change { since: None };
    assert_eq!(wait(&registry, &room, none).await.unwrap(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn your_turn_on_a_table_the_caller_never_named_answers_at_once() {
    // The host started the game between the assistant's lobby read and its wait: the wait's
    // first look finds a table, and the caller named neither a version nor a log line of it —
    // it hasn't seen the opening hand, so it reads now rather than sleeping through it.
    let (registry, room) = live_room(Some(started(2)));
    let unseen = WaitUntil::YourTurn {
        after_log_id: None,
        since: None,
    };
    assert_eq!(
        wait(&registry, &room, unseen).await.unwrap(),
        Duration::ZERO
    );
    // Naming either one says it has read the table: the wait parks.
    let newest = room
        .table
        .lock()
        .await
        .state
        .as_ref()
        .unwrap()
        .log
        .last()
        .unwrap()
        .id;
    let after = WaitUntil::YourTurn {
        after_log_id: Some(newest),
        since: None,
    };
    assert_eq!(wait(&registry, &room, after).await.unwrap(), TIMEOUT);
    let since = WaitUntil::YourTurn {
        after_log_id: None,
        since: Some(version(&room).await),
    };
    assert_eq!(wait(&registry, &room, since).await.unwrap(), TIMEOUT);
}

const SETTLE: Duration = Duration::from_secs(3);

/// A `change` wait by a caller that has read the table at its current version.
async fn change_since_now(room: &Room) -> WaitUntil {
    WaitUntil::Change {
        since: Some(version(room).await),
    }
}

/// Life lost one point at a time, the way a user taps it down in the browser.
fn tick() -> Action {
    Action::Life { delta: -1 }
}

#[tokio::test(start_paused = true)]
async fn a_settling_wait_answers_a_burst_of_changes_once_after_the_quiet() {
    let (registry, room) = live_room(Some(started(2)));
    let since = change_since_now(&room).await;
    let waiting = settling_wait(&registry, &room, since, SETTLE);
    // Three changes, each inside the settle window of the one before.
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, tick()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    act(&registry, &room, HUMAN, tick()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    act(&registry, &room, HUMAN, tick()).await;
    // One answer, a full settle after the last change.
    assert_eq!(waiting.await.unwrap(), BEAT * 5 + SETTLE);
}

#[tokio::test(start_paused = true)]
async fn settle_zero_is_the_plain_wait() {
    let (registry, room) = live_room(Some(started(2)));
    let since = change_since_now(&room).await;
    let waiting = settling_wait(&registry, &room, since, Duration::ZERO);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, tick()).await;
    act(&registry, &room, HUMAN, tick()).await;
    assert_eq!(waiting.await.unwrap(), BEAT);
}

#[tokio::test(start_paused = true)]
async fn a_settle_never_outlives_the_wait() {
    let (registry, room) = live_room(Some(started(2)));
    let since = change_since_now(&room).await;
    let waiting = settling_wait(&registry, &room, since, SETTLE);
    // The user never stops: a change every two seconds, well past the wait's deadline.
    let (mover, mover_room) = (registry.clone(), room.clone());
    let ticking = tokio::spawn(async move {
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_secs(2)).await;
            act(
                &mover,
                &mover_room,
                HUMAN,
                Action::Chat {
                    text: "hm".to_string(),
                },
            )
            .await;
        }
    });
    assert_eq!(waiting.await.unwrap(), TIMEOUT);
    ticking.abort();

    // A condition that only holds near the deadline settles only until the deadline.
    let (registry, room) = live_room(Some(started(2)));
    let since = change_since_now(&room).await;
    let waiting = settling_wait(&registry, &room, since, SETTLE);
    tokio::time::sleep(TIMEOUT - BEAT).await;
    act(&registry, &room, HUMAN, tick()).await;
    assert_eq!(waiting.await.unwrap(), TIMEOUT);
}

#[tokio::test(start_paused = true)]
async fn a_settle_ends_at_once_when_the_game_ends_or_the_seat_is_out() {
    // The user concedes a duel mid-settle: the game is over, there is nothing to settle.
    let (registry, room) = live_room(Some(started(2)));
    let since = change_since_now(&room).await;
    let waiting = settling_wait(&registry, &room, since, SETTLE);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, tick()).await;
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, Action::Concede).await;
    assert_eq!(waiting.await.unwrap(), BEAT * 2);

    // A finished table never settles at all.
    assert_eq!(
        settling_wait(&registry, &room, WaitUntil::Change { since: None }, SETTLE)
            .await
            .unwrap(),
        Duration::ZERO
    );

    // The assistant's seat is out of a three-seat game that goes on: no settle either.
    let (registry, room) = live_room(Some(started(3)));
    act(&registry, &room, ASSISTANT, Action::Concede).await;
    assert_eq!(
        settling_wait(&registry, &room, YOUR_TURN, SETTLE)
            .await
            .unwrap(),
        Duration::ZERO
    );
}

#[tokio::test(start_paused = true)]
async fn a_settle_ends_at_once_when_the_room_closes_or_a_newer_wait_begins() {
    let (registry, room) = live_room(Some(started(2)));
    let since = change_since_now(&room).await;
    let waiting = settling_wait(&registry, &room, since, SETTLE);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, tick()).await;
    tokio::time::sleep(BEAT).await;
    registry.close_room(1, "closed");
    assert_eq!(waiting.await.unwrap(), BEAT * 2);

    let (registry, room) = live_room(Some(started(2)));
    let since = change_since_now(&room).await;
    let older = settling_wait(&registry, &room, since, SETTLE);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, tick()).await;
    tokio::time::sleep(BEAT).await;
    let newer = wait(&registry, &room, change_since_now(&room).await);
    assert_eq!(older.await.unwrap(), BEAT * 2);
    assert_eq!(newer.await.unwrap(), TIMEOUT);

    // Evicted from memory mid-settle: the re-read answers the live table at once.
    let (registry, room) = live_room(Some(started(2)));
    let since = change_since_now(&room).await;
    let waiting = settling_wait(&registry, &room, since, SETTLE);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, tick()).await;
    tokio::time::sleep(BEAT).await;
    registry.forget(1);
    assert_eq!(waiting.await.unwrap(), BEAT * 2);
}

#[tokio::test(start_paused = true)]
async fn a_your_turn_wait_settles_after_the_turn_passes() {
    // The user passes, then keeps fiddling (a chat a beat later): one answer after the quiet.
    let (registry, room) = live_room(Some(started(2)));
    let waiting = settling_wait(&registry, &room, YOUR_TURN, SETTLE);
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, Action::PassTurn).await;
    tokio::time::sleep(BEAT).await;
    act(&registry, &room, HUMAN, chat("your go")).await;
    assert_eq!(waiting.await.unwrap(), BEAT * 2 + SETTLE);
}

#[tokio::test(start_paused = true)]
async fn a_wait_begun_in_the_lobby_ends_at_the_start_without_settling() {
    let settle = Duration::from_secs(5);
    for until in [WaitUntil::Change { since: None }, YOUR_TURN] {
        let (registry, room) = live_room(None);
        let waiting = settling_wait(&registry, &room, until, settle);
        tokio::time::sleep(BEAT).await;
        // The host starts the game…
        room.table.lock().await.state = Some(started(2));
        room.notify();
        // …and the user starts playing at once, inside the settle window.
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            act(&registry, &room, HUMAN, tick()).await;
        }
        assert_eq!(waiting.await.unwrap(), BEAT, "{until:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_your_turn_wait_on_an_unseen_table_never_settles() {
    let (registry, room) = live_room(Some(started(2)));
    let unseen = WaitUntil::YourTurn {
        after_log_id: None,
        since: None,
    };
    assert_eq!(
        settling_wait(&registry, &room, unseen, Duration::from_secs(5))
            .await
            .unwrap(),
        Duration::ZERO
    );
    // A stale `since` on a change wait does settle: that is the burst it is for.
    let stale = WaitUntil::Change { since: Some(0) };
    assert_eq!(
        settling_wait(&registry, &room, stale, SETTLE)
            .await
            .unwrap(),
        SETTLE
    );
}
