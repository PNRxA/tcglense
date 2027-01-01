//! **Assistant seats** — a seat at the table played by the user's AI assistant over MCP
//! (`mcp/tools/play/`), so a user can play a game against their assistant.
//!
//! Everything else at the table is authorized by a seat token, because a seat may belong to
//! nobody. An assistant seat is the one exception, and it is shaped so it cannot collide with
//! that model:
//!
//! - **It is owned by an account, not a token.** `play_seats.assistant_user_id` names the
//!   account whose MCP credential seated it; `user_id` stays NULL, so no existing account
//!   lookup — the join's re-take-and-rotate, the room list, `viewer_seat`, the host check —
//!   can ever resolve to it and disturb the human's own seat. Its token is minted and thrown
//!   away (the column is NOT NULL), so no socket can ever say `hello` as it, and no token ever
//!   reaches the model's context: a tool resolves *room code → the caller's assistant seat*.
//! - **Only a player at the table can bring one — and keep it.** The caller's account must
//!   host the room or hold a seat in it ([`at_the_table`]); anyone else gets the same not-found
//!   an unknown code gets, so a code is never an existence oracle and an assistant can't be
//!   dropped into a stranger's room. The same predicate is re-checked on **every** later call
//!   ([`assistant_seat_for`]), and removing the account's own seat removes its assistant seat
//!   with it (`seats::remove_seat_for`), so an account kicked from (or leaving) the table
//!   keeps no seat there.
//! - **One per account per room** (`idx_play_seats_room_assistant`, re-checked in the
//!   transaction), and it is an ordinary chair otherwise: it counts towards `max_players`,
//!   joining and loading a deck are lobby-only, and the host may remove it like any seat.

use chrono::Utc;
use sea_orm::{ActiveModelTrait, DatabaseTransaction, Set, TransactionTrait};

use crate::auth::refresh::require_live_account;
use crate::db::is_unique_violation;
use crate::entities::{play_room, play_seat, user};
use crate::error::AppError;
use crate::state::AppState;

use super::registry::touch_room;
use super::seats::chair_taken;
use super::tokens::generate_seat_token;
use super::{load_room, load_room_on, push_lobby, require_lobby, seats_of, validate_display_name};

/// The table name an assistant seat gets when the caller gives none.
pub(crate) const DEFAULT_ASSISTANT_NAME: &str = "Assistant";

/// The one answer for "no such room **for you**": an unknown code, a room the caller has no
/// assistant seat in, and a room the caller may not bring an assistant to (or is no longer
/// at) all read the same.
pub(crate) fn room_not_found() -> AppError {
    AppError::NotFound("room not found".to_string())
}

/// [`load_room`], with its not-found folded into [`room_not_found`].
async fn room_by_code(
    state: &AppState,
    game: &str,
    code: &str,
) -> Result<play_room::Model, AppError> {
    load_room(state, game, code).await.map_err(|err| match err {
        AppError::NotFound(_) => room_not_found(),
        other => other,
    })
}

/// Whether `user_id` is at this table: it hosts the room or holds a (human) seat in it. The
/// one predicate for bringing an assistant **and** for keeping one.
pub(crate) fn at_the_table(
    room: &play_room::Model,
    seats: &[play_seat::Model],
    user_id: i32,
) -> bool {
    room.host_user_id == user_id || seats.iter().any(|seat| seat.user_id == Some(user_id))
}

/// The caller's assistant seat in the room `code` names, with the room — or one not-found
/// whether the code is unknown, the caller is not (or no longer) at the table, or it has no
/// assistant seat there.
pub(crate) async fn assistant_seat_for(
    state: &AppState,
    game: &str,
    code: &str,
    user_id: i32,
) -> Result<(play_room::Model, play_seat::Model), AppError> {
    let room = room_by_code(state, game, code).await?;
    let seats = seats_of(&state.db, room.id).await?;
    if !at_the_table(&room, &seats, user_id) {
        return Err(room_not_found());
    }
    let seat = seats
        .into_iter()
        .find(|seat| seat.assistant_user_id == Some(user_id))
        .ok_or_else(room_not_found)?;
    Ok((room, seat))
}

/// What [`join_as_assistant_for`] answers: the room, the assistant seat, and whether this
/// call created it (a repeat join hands the existing seat back untouched).
pub(crate) struct AssistantJoin {
    pub room: play_room::Model,
    pub seat: play_seat::Model,
    pub created: bool,
}

/// Seat the caller's assistant at the table `code` names, or hand back the one it already has.
///
/// The caller must host the room or hold a (human) seat in it — anyone else is the unknown
/// code's not-found. A new seat needs a lobby (`409` once the game started) and a free chair
/// (`409` when full), exactly like a human join; it never touches the caller's own seat.
pub(crate) async fn join_as_assistant_for(
    state: &AppState,
    game: &str,
    code: &str,
    user: &user::Model,
    name: Option<&str>,
) -> Result<AssistantJoin, AppError> {
    let room = room_by_code(state, game, code).await?;
    let seats = seats_of(&state.db, room.id).await?;
    if !at_the_table(&room, &seats, user.id) {
        return Err(room_not_found());
    }
    if let Some(seat) = seats
        .into_iter()
        .find(|seat| seat.assistant_user_id == Some(user.id))
    {
        return Ok(AssistantJoin {
            room,
            seat,
            created: false,
        });
    }

    let name = validate_display_name(name.unwrap_or(DEFAULT_ASSISTANT_NAME))?;
    let join = seat_with_retries(|| try_seat(state, game, code, user, &name)).await?;
    if join.created {
        push_lobby(state, &join.room).await?;
    }
    Ok(join)
}

/// How many times a join retries a chair someone else took in the same instant.
pub(crate) const SEAT_ATTEMPTS: usize = 3;

/// The join's retry loop: a lost race for the lowest free chair (a human joining at the same
/// moment) is a `seat_index` unique collision, so `attempt` (one [`try_seat`]) runs again on
/// the chairs that are left, up to [`SEAT_ATTEMPTS`] times, and then the join answers the
/// human join's own `409` rather than a raw database error. Generic over the attempt so a test
/// can make one lose its chair deterministically.
pub(crate) async fn seat_with_retries<F, Fut>(mut attempt: F) -> Result<AssistantJoin, AppError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Option<AssistantJoin>, AppError>>,
{
    for _ in 0..SEAT_ATTEMPTS {
        // `None`: the insert lost a `seat_index` race and nothing of ours exists — try again.
        if let Some(join) = attempt().await? {
            return Ok(join);
        }
    }
    Err(chair_taken())
}

/// One transaction: re-read, then insert the assistant seat at the lowest free chair — `None`
/// when someone else took that chair in the same instant.
pub(crate) async fn try_seat(
    state: &AppState,
    game: &str,
    code: &str,
    user: &user::Model,
    name: &str,
) -> Result<Option<AssistantJoin>, AppError> {
    let txn = state.db.begin().await?;
    // No foreign key to `users` here either: the account lock, as in the human join.
    require_live_account(&txn, user.id).await?;
    // Re-read inside the transaction, as the human join does: the lobby gate, the chair count,
    // "still at the table" and "already seated" are decided against the state this insert
    // lands in.
    let room = load_room_on(&txn, game, code)
        .await
        .map_err(|err| match err {
            AppError::NotFound(_) => room_not_found(),
            other => other,
        })?;
    let seats = seats_of(&txn, room.id).await?;
    if !at_the_table(&room, &seats, user.id) {
        let _ = txn.rollback().await;
        return Err(room_not_found());
    }
    if let Some(seat) = seats
        .iter()
        .find(|seat| seat.assistant_user_id == Some(user.id))
    {
        let seat = seat.clone();
        let _ = txn.rollback().await;
        return Ok(Some(AssistantJoin {
            room,
            seat,
            created: false,
        }));
    }
    if let Err(err) = require_lobby(&room) {
        let _ = txn.rollback().await;
        return Err(err);
    }
    let taken: Vec<i32> = seats.iter().map(|seat| seat.seat_index).collect();
    let free = (0..room.max_players).find(|index| !taken.contains(index));
    let Some(seat_index) =
        free.filter(|_| i32::try_from(seats.len()).unwrap_or(i32::MAX) < room.max_players)
    else {
        let _ = txn.rollback().await;
        return Err(AppError::Conflict("this table is full".to_string()));
    };
    insert_assistant_seat(state, txn, game, code, room, user, name, seat_index).await
}

/// The insert step of [`try_seat`], on the transaction its re-check ran in, with the chair that
/// re-check chose — and the backstop for when a concurrent writer got in between anyway:
///
/// - the account's own concurrent join won `idx_play_seats_room_assistant` → that join's seat,
///   `created: false` (one assistant seat per account per room, and both callers get it);
/// - someone else took the chair (`idx_play_seats_room_seat_index`) → `None`, for
///   [`seat_with_retries`] to try the chairs that are left.
///
/// Which index fired is told apart by re-reading (is there now an assistant seat of ours?),
/// never by parsing the backend's error text. Split out of [`try_seat`] so a test can run it
/// against a row inserted since the re-check — on one SQLite connection the re-check always
/// sees it first, so these branches are otherwise unreachable in a test.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn insert_assistant_seat(
    state: &AppState,
    txn: DatabaseTransaction,
    game: &str,
    code: &str,
    room: play_room::Model,
    user: &user::Model,
    name: &str,
    seat_index: i32,
) -> Result<Option<AssistantJoin>, AppError> {
    // The column is NOT NULL and a seat token is what every other seat is held by; this one's
    // plaintext is dropped on the floor, so nothing can ever present it.
    let (_discarded, token_hash) = generate_seat_token();
    let inserted = play_seat::ActiveModel {
        room_id: Set(room.id),
        seat_index: Set(seat_index),
        user_id: Set(None),
        assistant_user_id: Set(Some(user.id)),
        display_name: Set(name.to_string()),
        token_hash: Set(token_hash),
        ready: Set(false),
        created_at: Set(Utc::now()),
        ..Default::default()
    }
    .insert(&txn)
    .await;
    let seat = match inserted {
        Ok(seat) => seat,
        Err(err) => {
            let _ = txn.rollback().await;
            // A concurrent join of ours won `idx_play_seats_room_assistant`: answer with the
            // seat it made.
            if let Ok((room, seat)) = assistant_seat_for(state, game, code, user.id).await {
                return Ok(Some(AssistantJoin {
                    room,
                    seat,
                    created: false,
                }));
            }
            // Someone else took the chair (`idx_play_seats_room_seat_index`).
            if is_unique_violation(&err) {
                return Ok(None);
            }
            return Err(err.into());
        }
    };
    // A re-join after the MCP leave: the live seat replaces the deck-seal tombstone, in the
    // same transaction, so the seal never has a gap.
    super::seal::clear_tombstone(&txn, room.id, user.id).await?;
    touch_room(&txn, room.id).await?;
    txn.commit().await?;
    Ok(Some(AssistantJoin {
        room,
        seat,
        created: true,
    }))
}
