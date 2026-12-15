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
//!   the row nor in the live table — [`PlayRegistry::seal_lifted_in_memory`]), its row still exists
//!   (closing a room deletes it and its seats), and something happened there in the last
//!   [`SEAL_IDLE_LIMIT`] (`play_rooms.updated_at`, which every REST write and every sweep of a
//!   changed table bumps);
//! - the deck is loaded (`deck_source = "deck"`, its id in `deck_ref` — or, for a draft's seat
//!   0, the draft's saved deck; below) at **any other seat** of that room — the user's own seat, and any other player's too (a public deck of theirs is
//!   readable by handle, so it is sealed the same way). `A`'s own assistant seat is the one
//!   seat that seals nothing: it is the deck the assistant is playing. The same deck at both
//!   (a mirror match) is still sealed — the other seat wins.
//!
//! Sealed from the **lobby** on, not from the start: the user picks their deck there, and an
//! assistant that could read it until the host pressed Start would just read it then.
//!
//! **What lifts it:** the game finishing (an end-game, or all but one seat conceding), `A`'s
//! assistant seat being out of the game in the live table (conceded or eliminated — in a duel
//! that finishes the game; in a bigger game the others play on, and the assistant has nothing
//! left to gain), the host closing the room, `A`'s assistant seat being removed **by a human**
//! (a host's kick, or the account's own seat leaving, which takes it along), the deck being
//! unloaded or replaced at that seat (lobby), or the room going idle for [`SEAL_IDLE_LIMIT`] — so
//! a room abandoned mid-game, which nobody can finish and a non-host cannot close, never seals
//! a deck forever. The host can always lift it at once by closing the room. "Out of the game"
//! is read from the live table only; a room not in memory keeps to its row (still sealed)
//! until a read of the table (`get_play_table`) brings it back.
//!
//! **Leaving doesn't lift it.** When the assistant gives up its seat in a lobby **through the
//! MCP leave tool**, a *tombstone* (`play_assistant_tombstones`, [`leave_tombstone`], written
//! before the seat goes) keeps that room's other decks sealed for `A` while the room is still a
//! lobby — otherwise leave, read the user's deck, join again would be a way round. It lifts by
//! the same rules (closed, idle) and once the game starts without the assistant (a started game
//! can't be joined, so nothing is left to protect); a re-join replaces it with the live seat
//! ([`clear_tombstone`]); the account's own seat leaving clears it too.
//!
//! **A draft seat 0** (`deck_source = "draft"`, `deck_ref` `"<draft id>:0"`) is the user's own
//! drafted picks, so it seals the account deck that holds them: the draft's saved deck
//! (`draft_sessions.deck_id`, while it still names one of the seat owner's decks), exactly as
//! if that deck were loaded. The draft itself no MCP tool reads, and `load_play_deck` refuses
//! its seat 0 outright. A bot's seat (≥ 1) holds none of the user's picks and seals nothing.
//!
//! **Not sealable:** a precon (public data, readable by anyone) and a pasted list (no deck to
//! seal) — only `deck_source = "deck"` names a deck of an account (and a draft's seat 0, its
//! saved deck).
//!
//! The lookup is two index seeks (`idx_play_seats_assistant_user`,
//! `idx_play_assistant_tombstones_user`) that find nothing for almost every account; only an
//! account with an assistant seat or a tombstone pays for the room and seat reads.

use std::collections::HashMap;

use chrono::{Duration, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect, Set};

use crate::entities::prelude::{Deck, DraftSession, PlayAssistantTombstone, PlayRoom, PlaySeat};
use crate::entities::{deck, draft_session, play_assistant_tombstone, play_room, play_seat};
use crate::error::AppError;
use crate::play::types::RoomStatus;
use crate::state::AppState;

/// A room with no activity for this long no longer seals anything: the honest reading of a
/// table nobody has touched for half a day is that the game was abandoned. A move made there
/// later bumps `updated_at` and seals it again.
pub(crate) const SEAL_IDLE_LIMIT: Duration = Duration::hours(12);

/// What `play_seats.deck_source` says for one of an account's own decks (`precon` and `text`
/// name no deck).
const DECK_SOURCE: &str = "deck";
/// …and for a seat of one of the account's drafts (`deck_ref` `"<draft id>:<seat>"`); seat 0
/// — the user's own picks — seals the draft's saved deck.
const DRAFT_SOURCE: &str = "draft";

/// The draft id of a draft seat's `deck_ref` when it names the **user's** seat (0), else
/// `None` (a bot's seat, or a malformed ref).
fn users_draft_seat(deck_ref: Option<&str>) -> Option<i32> {
    let (draft, seat) = deck_ref?.split_once(':')?;
    (seat.trim() == "0").then_some(())?;
    draft.trim().parse().ok()
}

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
    // The probes every MCP call pays: the account's assistant seats and its tombstones, each by
    // an index on the account.
    let own_seats: Vec<(i32, i32)> = PlaySeat::find()
        .select_only()
        .column(play_seat::Column::Id)
        .column(play_seat::Column::RoomId)
        .filter(play_seat::Column::AssistantUserId.eq(user_id))
        .into_tuple()
        .all(&state.db)
        .await?;
    let tombstones: Vec<i32> = PlayAssistantTombstone::find()
        .select_only()
        .column(play_assistant_tombstone::Column::RoomId)
        .filter(play_assistant_tombstone::Column::UserId.eq(user_id))
        .into_tuple()
        .all(&state.db)
        .await?;
    if own_seats.is_empty() && tombstones.is_empty() {
        return Ok(Vec::new());
    }
    // Room → the account's assistant seat there (`None`: only a tombstone).
    let mut watched: HashMap<i32, Option<i32>> =
        tombstones.into_iter().map(|room| (room, None)).collect();
    for (seat, room) in own_seats {
        watched.insert(room, Some(seat));
    }

    let cutoff = Utc::now() - SEAL_IDLE_LIMIT;
    let rooms = PlayRoom::find()
        .filter(play_room::Column::Id.is_in(watched.keys().copied()))
        .filter(play_room::Column::Status.ne(RoomStatus::Finished.as_str()))
        .filter(play_room::Column::UpdatedAt.gt(cutoff))
        .all(&state.db)
        .await?;
    let mut codes: HashMap<i32, String> = HashMap::new();
    for room in rooms {
        let sealing = match watched.get(&room.id).copied().flatten() {
            // A live assistant seat: until the game is over or the seat is out of it.
            Some(seat) => !state.play.seal_lifted_in_memory(room.id, seat).await,
            // A tombstone: only while the room is still a lobby — a game started without the
            // assistant can't be joined, so nothing is left to protect.
            None => room.status == RoomStatus::Lobby.as_str(),
        };
        if sealing {
            codes.insert(room.id, room.code);
        }
    }
    if codes.is_empty() {
        return Ok(Vec::new());
    }

    let seats = PlaySeat::find()
        .filter(play_seat::Column::RoomId.is_in(codes.keys().copied()))
        .filter(play_seat::Column::DeckSource.is_in([DECK_SOURCE, DRAFT_SOURCE]))
        .all(&state.db)
        .await?;
    // The assistant's own seat: the deck it is playing, never sealed by itself.
    let others: Vec<play_seat::Model> = seats
        .into_iter()
        .filter(|seat| seat.assistant_user_id != Some(user_id))
        .collect();
    let mut sealed: Vec<SealedDeck> = others
        .iter()
        .filter(|seat| seat.deck_source.as_deref() == Some(DECK_SOURCE))
        .filter_map(|seat| {
            let deck_id = seat.deck_ref.as_deref()?.parse::<i32>().ok()?;
            Some(SealedDeck {
                deck_id,
                owner_id: seat.user_id.or(seat.assistant_user_id),
                room_code: codes.get(&seat.room_id)?.clone(),
            })
        })
        .collect();
    sealed.extend(drafts_saved_decks(state, &others, &codes).await?);
    sealed.sort_by(|a, b| (a.deck_id, &a.room_code).cmp(&(b.deck_id, &b.room_code)));
    sealed.dedup_by_key(|deck| deck.deck_id);
    Ok(sealed)
}

/// The saved decks of the drafts whose **seat 0** (the user's own picks) is loaded at one of
/// `seats`: each draft's `deck_id`, while it still names one of that seat owner's decks. Two
/// bounded queries (the drafts, then the decks), and none when no seat holds a draft's seat 0.
async fn drafts_saved_decks(
    state: &AppState,
    seats: &[play_seat::Model],
    codes: &HashMap<i32, String>,
) -> Result<Vec<SealedDeck>, AppError> {
    // Draft id → (seat owner, room code), for every user's-seat draft load.
    let mut wanted: Vec<(i32, i32, String)> = Vec::new();
    for seat in seats {
        if seat.deck_source.as_deref() != Some(DRAFT_SOURCE) {
            continue;
        }
        let (Some(draft_id), Some(owner), Some(code)) = (
            users_draft_seat(seat.deck_ref.as_deref()),
            seat.user_id.or(seat.assistant_user_id),
            codes.get(&seat.room_id),
        ) else {
            continue;
        };
        wanted.push((draft_id, owner, code.clone()));
    }
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    // A draft counts only as its seat owner's (the loader proved that; this keeps it so).
    let drafts: Vec<(i32, i32, Option<i32>)> = DraftSession::find()
        .select_only()
        .column(draft_session::Column::Id)
        .column(draft_session::Column::UserId)
        .column(draft_session::Column::DeckId)
        .filter(draft_session::Column::Id.is_in(wanted.iter().map(|(id, _, _)| *id)))
        .into_tuple()
        .all(&state.db)
        .await?;
    let saved: HashMap<i32, (i32, i32)> = drafts
        .into_iter()
        .filter_map(|(id, owner, deck_id)| Some((id, (owner, deck_id?))))
        .collect();
    let candidates: Vec<(i32, i32, String)> = wanted
        .into_iter()
        .filter_map(|(draft_id, owner, code)| {
            let (draft_owner, deck_id) = saved.get(&draft_id).copied()?;
            (draft_owner == owner).then_some((deck_id, owner, code))
        })
        .collect();
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    // A deck deleted since the save names nothing (the draft's `deck_id` is FK-less).
    let live: Vec<(i32, i32)> = Deck::find()
        .select_only()
        .column(deck::Column::Id)
        .column(deck::Column::UserId)
        .filter(deck::Column::Id.is_in(candidates.iter().map(|(id, _, _)| *id)))
        .into_tuple()
        .all(&state.db)
        .await?;
    Ok(candidates
        .into_iter()
        .filter(|(deck_id, owner, _)| live.contains(&(*deck_id, *owner)))
        .map(|(deck_id, owner, room_code)| SealedDeck {
            deck_id,
            owner_id: Some(owner),
            room_code,
        })
        .collect())
}

/// Record that `user_id`'s assistant is leaving `room_id`'s lobby through the MCP leave tool,
/// **before** its seat is removed, so the seal never has a gap: the room's other decks stay
/// sealed for the account while the room is a lobby. A repeat refreshes the row (one per
/// room and account). Only the MCP leave writes one — a human removing the assistant seat
/// (a host's kick, or the account's own seat leaving) is a human decision and leaves none.
pub(crate) async fn leave_tombstone(
    state: &AppState,
    room_id: i32,
    user_id: i32,
) -> Result<(), AppError> {
    PlayAssistantTombstone::insert(play_assistant_tombstone::ActiveModel {
        room_id: Set(room_id),
        user_id: Set(user_id),
        created_at: Set(Utc::now()),
        ..Default::default()
    })
    .on_conflict(
        OnConflict::columns([
            play_assistant_tombstone::Column::RoomId,
            play_assistant_tombstone::Column::UserId,
        ])
        .update_column(play_assistant_tombstone::Column::CreatedAt)
        .to_owned(),
    )
    .exec(&state.db)
    .await?;
    Ok(())
}

/// Delete `user_id`'s tombstone in `room_id`, if any — on a re-join (the live seat replaces it,
/// in the join's own transaction) and when the account's own seat leaves the room.
pub(crate) async fn clear_tombstone<C: ConnectionTrait>(
    db: &C,
    room_id: i32,
    user_id: i32,
) -> Result<(), AppError> {
    PlayAssistantTombstone::delete_many()
        .filter(play_assistant_tombstone::Column::RoomId.eq(room_id))
        .filter(play_assistant_tombstone::Column::UserId.eq(user_id))
        .exec(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_drafts_seat_zero_names_the_users_picks() {
        assert_eq!(users_draft_seat(Some("12:0")), Some(12));
        for other in [
            Some("12:1"),
            Some("12:7"),
            Some("12"),
            Some("x:0"),
            Some(""),
            None,
        ] {
            assert_eq!(users_draft_seat(other), None, "{other:?}");
        }
    }
}
