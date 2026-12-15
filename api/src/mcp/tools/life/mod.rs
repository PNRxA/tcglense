//! The life-counter tools: the user's tracked games (`list_life_games`, `get_life_game`,
//! `get_deck_records`), the four writes that play one (`start_life_game`, `change_life`,
//! `undo_life_change`, `finish_life_game`), and the six that manage one once it has started
//! (`update_life_game`, `delete_life_game`, `add_life_player`, `update_life_player`,
//! `remove_life_player`, `reorder_life_players`).
//!
//! Every tool is a thin wrapper over the in-process cores the REST handlers in
//! [`crate::handlers::tools::life`] use (`list_sessions_for` + `count_sessions_for`,
//! `get_session_for`, `deck_records_for`, `create_session_for`, `adjust_life_for`, `undo_life_event_for`,
//! `finish_session_for`, `update_session_for`, `delete_session_for`, `add_player_for`,
//! `update_player_for`, `remove_player_for`, `reorder_players_for`), so the life counter's
//! invariants — ownership via `load_session` (a foreign game is not-found), a finished game's
//! seats are immutable, `life` written in exactly two places, `deck_id` xor
//! `commander_card_id` — hold here unchanged.
//!
//! Deliberately **not** exposed: layout and rotation (see `docs/tradeoffs.md` § MCP server).
//! No tool takes either, so a seat keeps its stored rotation through every edit and a game
//! keeps the layout it was started with.
//!
//! The writes are refused by `server.rs`'s dispatch for a read-only credential before `run` is
//! reached. Every write but two requires the user's explicit confirmation
//! ([`START_CONFIRMATION`], [`FINISH_CONFIRMATION`], [`GAME_EDIT_CONFIRMATION`],
//! [`GAME_DELETE_CONFIRMATION`], [`PLAYER_CONFIRMATION`], [`PLAYER_REMOVE_CONFIRMATION`]);
//! `change_life` / `undo_life_change` are the owner-approved carve-out — the user's own stated
//! change is the instruction ([`STATED_CHANGE`]). The six management tools are structural
//! edits, never a stated life change, so they are not part of it.

pub mod change;
pub mod finish;
pub mod manage;
pub mod players;
pub mod read;
pub mod start;
pub mod view;

/// The carve-out wording `change_life` and `undo_life_change` carry (and `server::INSTRUCTIONS`
/// restates): no second confirmation, but only for a change the user explicitly stated.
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
     are about to record — the winner, or a draw — and that once it is finished the game's \
     result, life totals, players and history can no longer be changed (only its name, format \
     and tracked counters can, or the whole game deleted), and getting their explicit \
     confirmation.";

/// What `update_life_game` must show the user before it is called.
pub const GAME_EDIT_CONFIRMATION: &str = "Only call this after showing the user which game you \
     are about to change and each setting's new value — its name, format or tracked counters, \
     including any you are clearing — and getting their explicit confirmation.";

/// What `delete_life_game` must show the user before it is called.
pub const GAME_DELETE_CONFIRMATION: &str = "Only call this after telling the user which game \
     you are about to delete — its name or players, and whether it is finished — that it \
     cannot be undone, and that a finished game's result leaves its decks' records, and \
     getting their explicit confirmation.";

/// What `add_life_player`, `update_life_player` and `reorder_life_players` must show the user
/// before they are called.
pub const PLAYER_CONFIRMATION: &str = "Only call this after showing the user which game and \
     which player you are about to change and what changes — the player's name, deck or \
     commander, or the new seat order — and getting their explicit confirmation.";

/// What `remove_life_player` must show the user before it is called.
pub const PLAYER_REMOVE_CONFIRMATION: &str = "Only call this after telling the user which \
     player you are about to remove from which game, that their recorded changes are deleted \
     with them and it cannot be undone, and getting their explicit confirmation.";
