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
//! - [`table`] — `get_play_table`, the seat's view with an optional bounded wait (≤ 45 s) for
//!   the next change or for the seat's turn (MCP has no push);
//! - [`action`] — `play_action`, one engine `Action` per call (a tagged union mirroring the
//!   real enum, pinned against it), or a batch of up to twenty in order (`actions`), stopping
//!   at the first the engine refuses;
//! - [`view`] — the compact, byte-budgeted shapes both reads answer with;
//! - [`summary`] — the slim `detail: "summary"` answer of both (turn, seat headers, the new
//!   log lines, and after a move the cards it changed, from the seat's own patch), with its
//!   own hard caps — what lets an assistant play a whole game in one reply.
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
//!   though the credential is the user's — and a peek answers only the call that asked.
//! - **Away from the table, the decks in play are sealed** (`mcp::seal`, the rule in
//!   `handlers::tools::play::seal`). The assistant runs on the user's own credential, which
//!   could otherwise read the list in the user's seat and derive the *multiset* of their hand
//!   and library. So from the moment the assistant is seated until the game finishes (or the
//!   room is closed, or goes idle for 12 hours), every deck loaded at another seat of that room
//!   is refused to every tool call and resource read that names it, shown header-only by the
//!   listings and kept out of the cross-deck folds — the dispatch enforces it, not these tools.
//!   A precon or pasted list names no account deck and is not sealed (a precon is public
//!   anyway); `join_play_room`'s and `get_play_table`'s descriptions ask the assistant not to
//!   look one up mid-game.
//! - **Every move goes through the one choke point** (`registry::apply_for_caller`, or once
//!   per move of a batch under one lock, `apply_batch_for_caller`), so the version bumps by one
//!   per move and every socket gets its own patch of each — and the assistant's own patches
//!   (the same per-viewer filter), folded, are what a summary's `changed_cards` is built from.
//! - **The confirmation carve-out is narrow** ([`PLAY_CARVE_OUT`]): joining and loading a deck
//!   only on the user's explicit request naming the room; after that, moves at the assistant's
//!   own seat in that room are the game the user asked for.

pub mod action;
pub mod deck;
pub mod join;
pub mod summary;
pub mod table;
pub mod view;

use crate::entities::{play_room, play_seat};
use crate::handlers::tools::play::assistant::{assistant_seat_for, room_not_found as not_found};

use super::{ToolContext, ToolFailure, required};

/// The second owner-approved confirmation carve-out (the first is the life counter's
/// `life::STATED_CHANGE`): every play write tool's description ends with it, and
/// `server::INSTRUCTIONS` restates its scope. Joining, loading and leaving happen only on the user's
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
