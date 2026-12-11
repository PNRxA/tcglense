//! The online-table tools: let the user play a game **against their AI assistant** at the
//! manual table (`handlers::tools::play`, the engine in [`crate::play`]). The user opens a room
//! in the TCGLense app and asks their assistant to join; the assistant takes **its own seat**
//! (an *assistant seat*, never the user's) and plays it through these tools while the user
//! plays theirs in the browser — every move fans out to the browser's socket as it happens.
//!
//! Five tools, one concern per file:
//!
//! - [`join`] — `join_play_room` / `leave_play_room` (over `assistant::join_as_assistant_for`
//!   and `seats::remove_seat_for`);
//! - [`deck`] — `load_play_deck` (over `seats::load_seat_deck_for` + `set_seat_ready_for`);
//! - [`table`] — `get_play_table`, the seat's view with an optional bounded wait for the next
//!   change (MCP has no push);
//! - [`action`] — `play_action`, one engine `Action` per call (a tagged union mirroring the
//!   real enum, pinned against it);
//! - [`view`] — the compact, byte-budgeted shapes both reads answer with.
//!
//! The load-bearing rules (`docs/invariants.md` § "Tools: the online table" and § "MCP
//! server"):
//!
//! - **The seat is the account's, not a token's.** A tool resolves *room code → the caller's
//!   assistant seat* (`assistant::assistant_seat_for`, which re-checks that the caller still
//!   hosts the room or holds a seat in it); an unknown code, a room the caller is not (or no
//!   longer) at and a room where the caller has no assistant seat are one not-found. No seat
//!   token ever reaches the model.
//! - **At the table, the assistant sees only what its own seat may see.** Every read is
//!   `view::snapshot_for` with the assistant seat as the viewer — never the user's seat, even
//!   though the credential is the user's — and a peek answers only the call that asked. That
//!   is the table's promise and no more: the same credential still reads the user's decks
//!   through the deck tools (the one in the user's seat included, so the *multiset* of the
//!   user's hand and library is derivable; which card is where, and the order, are not). No
//!   guard withholds those reads — the server instructions and `get_play_table`'s description
//!   say so plainly and ask the assistant not to look up an opponent's list mid-game unless
//!   the user asks.
//! - **Every move goes through the one choke point** (`registry::apply_for_caller`), so the
//!   version bumps by one and every socket gets its own patch.
//! - **The confirmation carve-out is narrow** ([`PLAY_CARVE_OUT`]): joining and loading a deck
//!   only on the user's explicit request naming the room; after that, moves at the assistant's
//!   own seat in that room are the game the user asked for.

pub mod action;
pub mod deck;
pub mod join;
pub mod table;
pub mod view;

use crate::entities::{play_room, play_seat};
use crate::handlers::tools::play::assistant::{assistant_seat_for, room_not_found as not_found};

use super::{ToolContext, ToolFailure, required};

/// The second owner-approved confirmation carve-out (the first is the life counter's
/// `life::STATED_CHANGE`): every play write tool's description ends with it, and
/// `server::INSTRUCTIONS` repeats it. Joining, loading and leaving happen only on the user's
/// explicit request naming the room; after that, moves at the assistant's own seat in that
/// room need no per-move confirmation — and nothing else does.
pub const PLAY_CARVE_OUT: &str = "Join a room, load a deck or leave only when the user has \
     explicitly asked you to play in that room (naming its code) — their request is the \
     instruction, so no further confirmation is needed; play the deck they chose, or ask which. \
     Once seated, the moves you make at your own assistant seat in that room are the game the \
     user asked for and need no per-move confirmation. This covers only your seat in that room \
     — never another seat, another room, or any other tool.";

/// Longest room code accepted (codes are six characters; a little slack for a pasted link's
/// stray characters is the core's normalisation, not a longer code).
pub const MAX_ROOM_CODE: usize = 16;

/// A `room_code` argument, trimmed and bounded (the core upper-cases it).
pub fn room_code(raw: &str) -> Result<&str, ToolFailure> {
    required("room_code", raw, MAX_ROOM_CODE)
}

/// The one not-found every play tool answers — also for a room closed mid-call.
pub fn room_not_found() -> ToolFailure {
    not_found().into()
}

/// The caller's assistant seat in `code`'s room, with the room — or the one not-found every
/// play tool answers for an unknown code, a room the caller is no longer at, and a room the
/// caller has no assistant seat in.
pub async fn assistant_seat(
    ctx: &ToolContext<'_>,
    game: &str,
    code: &str,
) -> Result<(play_room::Model, play_seat::Model), ToolFailure> {
    Ok(assistant_seat_for(ctx.state, game, room_code(code)?, ctx.principal.user.id).await?)
}
