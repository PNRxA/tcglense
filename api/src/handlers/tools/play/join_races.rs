//! Test-only: the **unique-index backstops** of the seat joins, made to fire deterministically.
//!
//! Both joins re-check the room inside their transaction, so on the test suite's single SQLite
//! connection a concurrent join is always seen by that re-check and the unique indexes never
//! get to reject anything. These scenarios run the joins' real insert steps
//! ([`insert_assistant_seat`], [`seats::insert_seat`]) and the real retry loop
//! ([`seat_with_retries`]) against a row committed *after* the re-check would have chosen —
//! exactly what a concurrent writer does — so each collision branch executes:
//!
//! - (a) the account's own assistant seat already exists (`idx_play_seats_room_assistant`)
//!   → the insert hands that seat back, `created: false`, and no second row exists;
//! - (b) the chair was taken (`idx_play_seats_room_seat_index`) once → the loop retries and
//!   the real [`try_seat`] seats the assistant at the next free chair;
//! - (c) the chair is taken on every attempt → the join's `409`, no assistant row;
//! - (d) the human REST join's insert on a taken chair → its `409`.
//!
//! Each takes the [`AppState`] to run on, so `security_tests::play_join_races` drives them on
//! SQLite and `integration_pg` on live Postgres — the two backends' unique-violation error
//! shapes both go through `db::is_unique_violation`.

use axum::http::StatusCode;
use axum::response::IntoResponse;
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set, TransactionTrait,
};

use crate::entities::prelude::{PlaySeat, User};
use crate::entities::{play_room, play_seat, user};
use crate::error::AppError;
use crate::state::AppState;

use super::assistant::{
    AssistantJoin, SEAT_ATTEMPTS, insert_assistant_seat, seat_with_retries, try_seat,
};
use super::seats;
use super::tokens::generate_seat_token;

const GAME: &str = "mtg";

/// A user row (`email` must be unique per state).
async fn account(state: &AppState, email: &str) -> user::Model {
    let id = crate::test_support::insert_user(&state.db, email).await;
    User::find_by_id(id)
        .one(&state.db)
        .await
        .expect("read user")
        .expect("user")
}

/// A lobby room hosted by `host`, with the host's own seat at chair 0.
async fn lobby(
    state: &AppState,
    host: &user::Model,
    code: &str,
    max_players: i32,
) -> play_room::Model {
    let now = Utc::now();
    let room = play_room::ActiveModel {
        code: Set(code.to_string()),
        game: Set(GAME.to_string()),
        host_user_id: Set(host.id),
        label: Set(String::new()),
        format: Set("constructed".to_string()),
        starting_life: Set(20),
        max_players: Set(max_players),
        status: Set("lobby".to_string()),
        state: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&state.db)
    .await
    .expect("room");
    seat_row(state, &room, 0, Some(host.id), None).await;
    room
}

/// A committed seat row — what a concurrent join leaves behind.
async fn seat_row(
    state: &AppState,
    room: &play_room::Model,
    seat_index: i32,
    user_id: Option<i32>,
    assistant_user_id: Option<i32>,
) -> play_seat::Model {
    let (_, token_hash) = generate_seat_token();
    play_seat::ActiveModel {
        room_id: Set(room.id),
        seat_index: Set(seat_index),
        user_id: Set(user_id),
        assistant_user_id: Set(assistant_user_id),
        display_name: Set(format!("Seat {seat_index}")),
        token_hash: Set(token_hash),
        ready: Set(false),
        created_at: Set(Utc::now()),
        ..Default::default()
    }
    .insert(&state.db)
    .await
    .expect("seat")
}

async fn assistant_rows(state: &AppState, room: &play_room::Model, user_id: i32) -> u64 {
    PlaySeat::find()
        .filter(play_seat::Column::RoomId.eq(room.id))
        .filter(play_seat::Column::AssistantUserId.eq(user_id))
        .count(&state.db)
        .await
        .expect("count")
}

/// The insert step with a chair the re-check "chose" before a concurrent writer took it.
async fn insert_at(
    state: &AppState,
    room: &play_room::Model,
    user: &user::Model,
    seat_index: i32,
) -> Result<Option<AssistantJoin>, AppError> {
    let txn = state.db.begin().await.expect("begin");
    insert_assistant_seat(
        state,
        txn,
        GAME,
        &room.code,
        room.clone(),
        user,
        "Assistant",
        seat_index,
    )
    .await
}

/// (a) The account's own concurrent join won `idx_play_seats_room_assistant`: the loser gets
/// the winner's seat back, `created: false`, and there is still exactly one assistant seat.
pub(crate) async fn assistant_index_collision(state: &AppState, tag: &str) {
    let host = account(state, &format!("race-a-{tag}@example.com")).await;
    let room = lobby(state, &host, &format!("RA{tag}"), 4).await;
    // The winner: our own assistant seat, committed after the loser's re-check.
    let winner = seat_row(state, &room, 1, None, Some(host.id)).await;

    // The loser inserts at the chair its re-check chose (free: 2) — the assistant index fires.
    let join = insert_at(state, &room, &host, 2)
        .await
        .expect("the loser answers, not errors")
        .expect("the winner's seat, not a retry");
    assert!(!join.created, "the loser created nothing");
    assert_eq!(join.seat.id, winner.id, "the loser gets the winner's seat");
    assert_eq!(join.seat.seat_index, 1);
    assert_eq!(assistant_rows(state, &room, host.id).await, 1);
}

/// (b) Someone took the chair once: the loop retries, and the real [`try_seat`] seats the
/// assistant at the next free chair.
pub(crate) async fn seat_index_collision_then_retry(state: &AppState, tag: &str) {
    let host = account(state, &format!("race-b-{tag}@example.com")).await;
    let room = lobby(state, &host, &format!("RB{tag}"), 4).await;
    // A guest took chair 1 after our re-check chose it.
    seat_row(state, &room, 1, None, None).await;

    let mut attempts = 0;
    let join = seat_with_retries(|| {
        attempts += 1;
        let first = attempts == 1;
        let (room, host) = (room.clone(), host.clone());
        Box::pin(async move {
            if first {
                // The lost race: the chair the re-check chose is gone.
                let lost = insert_at(state, &room, &host, 1).await;
                assert!(
                    matches!(lost, Ok(None)),
                    "a taken chair is a retry, not an error"
                );
                lost
            } else {
                try_seat(state, GAME, &room.code, &host, "Assistant").await
            }
        }) as std::pin::Pin<Box<dyn std::future::Future<Output = _> + Send + '_>>
    })
    .await
    .expect("the retry seats the assistant");
    assert_eq!(attempts, 2, "one lost chair, one retry");
    assert!(join.created);
    assert_eq!(join.seat.seat_index, 2, "the next free chair");
    assert_eq!(join.seat.assistant_user_id, Some(host.id));
    assert_eq!(assistant_rows(state, &room, host.id).await, 1);
}

/// (c) The chair is taken on every attempt: after [`SEAT_ATTEMPTS`] the join answers the
/// human join's own `409` — the MCP tool's error — and no assistant seat exists.
pub(crate) async fn seat_index_collision_exhausted(state: &AppState, tag: &str) {
    let host = account(state, &format!("race-c-{tag}@example.com")).await;
    let room = lobby(state, &host, &format!("RC{tag}"), 4).await;
    seat_row(state, &room, 1, None, None).await;

    let mut attempts = 0;
    let outcome = seat_with_retries(|| {
        attempts += 1;
        let (room, host) = (room.clone(), host.clone());
        async move { insert_at(state, &room, &host, 1).await }
    })
    .await;
    assert_eq!(attempts, SEAT_ATTEMPTS);
    let Err(err) = outcome else {
        panic!("every attempt lost its chair, so the join must fail");
    };
    assert!(matches!(err, AppError::Conflict(_)), "{err:?}");
    let message = crate::mcp::tools::ToolFailure::from(err).0;
    assert_eq!(message, "that chair was just taken; try joining again");
    assert_eq!(assistant_rows(state, &room, host.id).await, 0);
}

/// (d) The human REST join's insert on a chair taken since its re-check: a `409`, not a raw
/// database error (a 500).
pub(crate) async fn human_join_collision(state: &AppState, tag: &str) {
    let host = account(state, &format!("race-d-{tag}@example.com")).await;
    let room = lobby(state, &host, &format!("RD{tag}"), 4).await;
    seat_row(state, &room, 1, None, None).await;

    let txn = state.db.begin().await.expect("begin");
    let (_, token_hash) = generate_seat_token();
    let outcome = seats::insert_seat(
        &txn,
        play_seat::ActiveModel {
            room_id: Set(room.id),
            seat_index: Set(1),
            user_id: Set(None),
            display_name: Set("Guest".to_string()),
            token_hash: Set(token_hash),
            ready: Set(false),
            created_at: Set(Utc::now()),
            ..Default::default()
        },
    )
    .await;
    let _ = txn.rollback().await;
    let Err(err) = outcome else {
        panic!("a taken chair must not insert");
    };
    assert!(matches!(err, AppError::Conflict(_)), "{err:?}");
    assert_eq!(err.into_response().status(), StatusCode::CONFLICT);
    let seats = PlaySeat::find()
        .filter(play_seat::Column::RoomId.eq(room.id))
        .count(&state.db)
        .await
        .expect("count");
    assert_eq!(seats, 2, "the host and the guest who won the chair");
}
