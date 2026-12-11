//! The **deck seal**: which decks an account's AI assistant may not read while it plays a game
//! against them at the online table (`mcp/tools/play/`).
//!
//! The table hides hands and library order from every seat (`play::view`), but an assistant
//! plays on its user's **own** MCP credential, which can otherwise read that user's decks — the
//! list in the user's seat included, so the multiset of the user's hand + library would be
//! derivable. The seal closes that: this module answers "which decks are in play against this
//! account's assistant right now?", and `mcp::seal` refuses every MCP tool call and resource
//! read that would reveal one. REST and the SPA never consult it.
//!
//! **The rule.** A deck is sealed for account `A` while **all** of these hold:
//!
//! - `A` has an assistant seat in a room (`play_seats.assistant_user_id = A`);
//! - that room is still open: its status is `lobby` or `playing` (not `finished`, neither in
//!   the row nor in the live table — [`PlayRegistry::finished_in_memory`]), its row still exists
//!   (closing a room deletes it and its seats), and something happened there in the last
//!   [`SEAL_IDLE_LIMIT`] (`play_rooms.updated_at`, which every REST write and every sweep of a
//!   changed table bumps);
//! - the deck is loaded (`deck_source = "deck"`, its id in `deck_ref`) at **any other seat** of
//!   that room — the user's own seat, and any other player's too (a public deck of theirs is
//!   readable by handle, so it is sealed the same way). `A`'s own assistant seat is the one
//!   seat that seals nothing: it is the deck the assistant is playing. The same deck at both
//!   (a mirror match) is still sealed — the other seat wins.
//!
//! Sealed from the **lobby** on, not from the start: the user picks their deck there, and an
//! assistant that could read it until the host pressed Start would just read it then.
//!
//! **What lifts it:** the game finishing (an end-game, or all but one seat conceding — the
//! assistant conceding a duel included), the host closing the room, `A`'s assistant seat
//! leaving or being removed (it leaves with the account's own seat), the deck being unloaded
//! or replaced at that seat (lobby), or the room going idle for [`SEAL_IDLE_LIMIT`] — so a room
//! abandoned mid-game, which nobody can finish and a non-host cannot close, never seals a
//! deck forever. The host can always lift it at once by closing the room.
//!
//! **Not sealable:** a precon (public data, readable by anyone) and a pasted list (no deck to
//! seal) — only `deck_source = "deck"` names a deck of an account.
//!
//! The lookup is an index seek on `idx_play_seats_assistant_user` that finds nothing for almost
//! every account; only an account with an assistant seat pays for the room and seat reads.

use std::collections::HashMap;

use chrono::{Duration, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::entities::prelude::{PlayRoom, PlaySeat};
use crate::entities::{play_room, play_seat};
use crate::error::AppError;
use crate::play::types::RoomStatus;
use crate::state::AppState;

/// A room with no activity for this long no longer seals anything: the honest reading of a
/// table nobody has touched for half a day is that the game was abandoned. A move made there
/// later bumps `updated_at` and seals it again.
pub(crate) const SEAL_IDLE_LIMIT: Duration = Duration::hours(12);

/// What `play_seats.deck_source` says for one of an account's own decks (the only sealable
/// source; `precon` and `text` name no deck).
const DECK_SOURCE: &str = "deck";

/// One deck in play against the account's assistant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SealedDeck {
    pub deck_id: i32,
    /// The account the deck belongs to: the seat's `user_id` (a human seat can only load its
    /// own account's decks) or, for another account's assistant seat, that account.
    pub owner_id: Option<i32>,
    /// The table it is in play at (its invite code), for the refusal's wording.
    pub room_code: String,
}

/// Every deck sealed for `user_id`'s assistant right now (empty for almost every account).
pub(crate) async fn sealed_decks_for(
    state: &AppState,
    user_id: i32,
) -> Result<Vec<SealedDeck>, AppError> {
    // The one probe every MCP call pays: the account's assistant seats, by the index.
    let own_seats: Vec<(i32, i32)> = PlaySeat::find()
        .select_only()
        .column(play_seat::Column::Id)
        .column(play_seat::Column::RoomId)
        .filter(play_seat::Column::AssistantUserId.eq(user_id))
        .into_tuple()
        .all(&state.db)
        .await?;
    if own_seats.is_empty() {
        return Ok(Vec::new());
    }

    let cutoff = Utc::now() - SEAL_IDLE_LIMIT;
    let rooms = PlayRoom::find()
        .filter(play_room::Column::Id.is_in(own_seats.iter().map(|(_, room)| *room)))
        .filter(play_room::Column::Status.ne(RoomStatus::Finished.as_str()))
        .filter(play_room::Column::UpdatedAt.gt(cutoff))
        .all(&state.db)
        .await?;
    let mut codes: HashMap<i32, String> = HashMap::new();
    for room in rooms {
        if !state.play.finished_in_memory(room.id).await {
            codes.insert(room.id, room.code);
        }
    }
    if codes.is_empty() {
        return Ok(Vec::new());
    }

    let seats = PlaySeat::find()
        .filter(play_seat::Column::RoomId.is_in(codes.keys().copied()))
        .filter(play_seat::Column::DeckSource.eq(DECK_SOURCE))
        .all(&state.db)
        .await?;
    let mut sealed: Vec<SealedDeck> = seats
        .into_iter()
        // The assistant's own seat: the deck it is playing, never sealed by itself.
        .filter(|seat| seat.assistant_user_id != Some(user_id))
        .filter_map(|seat| {
            let deck_id = seat.deck_ref.as_deref()?.parse::<i32>().ok()?;
            Some(SealedDeck {
                deck_id,
                owner_id: seat.user_id.or(seat.assistant_user_id),
                room_code: codes.get(&seat.room_id)?.clone(),
            })
        })
        .collect();
    sealed.sort_by(|a, b| (a.deck_id, &a.room_code).cmp(&(b.deck_id, &b.room_code)));
    sealed.dedup_by_key(|deck| deck.deck_id);
    Ok(sealed)
}
