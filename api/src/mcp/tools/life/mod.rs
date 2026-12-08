//! The life-counter tools: the user's tracked games (`list_life_games`, `get_life_game`,
//! `get_deck_records`) and the four writes that play one (`start_life_game`, `change_life`,
//! `undo_life_change`, `finish_life_game`).
//!
//! Every tool is a thin wrapper over the in-process cores the REST handlers in
//! [`crate::handlers::tools::life`] use (`list_sessions_for`, `get_session_for`,
//! `deck_records_for`, `create_session_for`, `adjust_life_for`, `undo_life_event_for`,
//! `finish_session_for`), so the life counter's invariants — ownership via `load_session`
//! (a foreign game is not-found), a finished game is immutable, `life` written in exactly two
//! places, `deck_id` xor `commander_card_id` — hold here unchanged.
//!
//! Deliberately **not** exposed: deleting a game, editing/adding/removing/reordering seats,
//! layout and rotation, and editing a game's header (see `docs/tradeoffs.md` § MCP server).
//!
//! The four writes are refused by `server.rs`'s dispatch for a read-only credential before
//! `run` is reached. `start_life_game` / `finish_life_game` require the user's explicit
//! confirmation ([`START_CONFIRMATION`], [`FINISH_CONFIRMATION`]); `change_life` /
//! `undo_life_change` are the owner-approved carve-out — the user's own stated change is the
//! instruction ([`STATED_CHANGE`]).

pub mod change;
pub mod decks;
pub mod finish;
pub mod read;
pub mod start;
pub mod view;

/// The carve-out wording `change_life` and `undo_life_change` carry (and `server::INSTRUCTIONS`
/// repeats): no second confirmation, but only for a change the user explicitly stated.
pub const STATED_CHANGE: &str = "Call this only for a change the user has explicitly stated \
     (\"I'm at 34\", \"Sam took 5 commander damage from me\", \"undo that\") — never one you \
     inferred or guessed. The user's statement is the instruction, so no second confirmation \
     is needed; if the player, counter or amount is ambiguous, ask first. Afterwards, report \
     the resulting totals.";

/// What `start_life_game` must show the user before it is called.
pub const START_CONFIRMATION: &str = "Only call this after showing the user the game you are \
     about to start — every seat with its deck or commander, the format and the starting \
     life — and getting their explicit confirmation.";

/// What `finish_life_game` must show the user before it is called.
pub const FINISH_CONFIRMATION: &str = "Only call this after telling the user the result you \
     are about to record — the winner, or a draw — and that a finished game cannot be edited \
     afterwards, and getting their explicit confirmation.";
