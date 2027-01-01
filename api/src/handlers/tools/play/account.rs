//! What happens at the online tables when an account is deleted (`handlers::account`).
//!
//! None of the play tables has a foreign key to `users` — a seat may belong to nobody — so
//! nothing here would go by itself. Two halves, either side of the deletion's commit:
//!
//! - [`remove_account_on`], on its transaction: the rooms the account **hosts** are deleted
//!   with their seats (a table with no host can't be started, managed or closed by anyone),
//!   and its seats at **other people's** tables — its own and its assistant's — are deleted
//!   along with any deck-seal tombstone. A seat row carries the account's id, its seat token
//!   and the deck it loaded, so it goes whatever state the game is in.
//! - [`announce_departure`], after it: a closed room says goodbye exactly as when its host
//!   closes it, a lobby is re-pushed without the seat, and in a game already being played the
//!   seat **concedes** — through the engine, like any player giving up — so the others play on
//!   and a turn never waits for somebody who can't come back.
//!
//! What stays is the *other host's* game: its table state still names the conceded seat by the
//! display name it sat down with and holds the cards it played, as it does for a guest, with no
//! link to an account, until that host closes the table.

use sea_orm::{ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::entities::prelude::{PlayAssistantTombstone, PlayRoom, PlaySeat};
use crate::entities::{play_assistant_tombstone, play_room, play_seat};
use crate::error::AppError;
use crate::play::types::{Action, RoomStatus, SeatId};
use crate::state::AppState;

use super::push_lobby;
use super::registry::touch_room;

/// The tables a deleted account was at.
#[derive(Debug, Default)]
pub(crate) struct Departure {
    /// Rooms it hosted: deleted.
    closed: Vec<i32>,
    /// `(room, seat)` for each seat it (or its assistant) held at somebody else's table.
    left: Vec<(i32, SeatId)>,
}

/// Delete `user_id`'s rooms, seats and tombstones on the deletion's transaction, which holds
/// the account lock every writer of those rows takes — so none can appear afterwards.
pub(crate) async fn remove_account_on<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
) -> Result<Departure, AppError> {
    let closed: Vec<i32> = PlayRoom::find()
        .select_only()
        .column(play_room::Column::Id)
        .filter(play_room::Column::HostUserId.eq(user_id))
        .into_tuple()
        .all(db)
        .await?;
    let held = || {
        Condition::any()
            .add(play_seat::Column::UserId.eq(user_id))
            .add(play_seat::Column::AssistantUserId.eq(user_id))
    };
    let mut left: Vec<(i32, SeatId)> = PlaySeat::find()
        .select_only()
        .column(play_seat::Column::RoomId)
        .column(play_seat::Column::Id)
        .filter(held())
        .into_tuple()
        .all(db)
        .await?;
    left.retain(|(room, _)| !closed.contains(room));
    left.sort_unstable();

    PlaySeat::delete_many().filter(held()).exec(db).await?;
    PlayAssistantTombstone::delete_many()
        .filter(play_assistant_tombstone::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    // The hosted rooms with everyone else's seats and tombstones in them.
    PlaySeat::delete_many()
        .filter(play_seat::Column::RoomId.is_in(closed.iter().copied()))
        .exec(db)
        .await?;
    PlayAssistantTombstone::delete_many()
        .filter(play_assistant_tombstone::Column::RoomId.is_in(closed.iter().copied()))
        .exec(db)
        .await?;
    PlayRoom::delete_many()
        .filter(play_room::Column::HostUserId.eq(user_id))
        .exec(db)
        .await?;
    let mut touched = None;
    for (room, _) in &left {
        if touched != Some(*room) {
            touch_room(db, *room).await?;
            touched = Some(*room);
        }
    }
    Ok(Departure { closed, left })
}

/// Tell the live tables, once the deletion has committed. Best effort: the rows are already
/// gone, so a failure here is logged and never answered.
pub(crate) async fn announce_departure(state: &AppState, departure: Departure) {
    for room_id in departure.closed {
        state.play.close_room(room_id, "the host closed this table");
    }
    for (room_id, seat) in departure.left {
        if let Err(err) = leave(state, room_id, seat).await {
            tracing::warn!(room = room_id, seat, error = %err, "could not announce a seat leaving");
        }
    }
}

async fn leave(state: &AppState, room_id: i32, seat: SeatId) -> Result<(), AppError> {
    let Some(room) = PlayRoom::find_by_id(room_id).one(&state.db).await? else {
        return Ok(());
    };
    if room.status == RoomStatus::Playing.as_str() {
        let live = state.play.room_for(&room);
        // Refused when the seat is already out or the game just ended: nothing left to do.
        if let Err(err) = state
            .play
            .apply_for_caller(&live, seat, Action::Concede)
            .await
        {
            tracing::debug!(
                room = room_id,
                seat,
                ?err,
                "a departed seat did not concede"
            );
        }
    }
    // Its sockets hold a seat that no longer exists.
    state
        .play
        .close_seat(room_id, seat, "you were removed from this table");
    if room.status == RoomStatus::Lobby.as_str() {
        push_lobby(state, &room).await?;
    }
    Ok(())
}
