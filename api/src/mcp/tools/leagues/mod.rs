//! The league tools: the user's pods and leagues over the life counter — two reads
//! (`list_leagues`, `get_league`) and ten writes: the league itself (`create_league`,
//! `update_league` — finishing and reopening included — `delete_league`), its roster
//! (`add_league_player`, `update_league_player`, `remove_league_player`) and its tables
//! (`pair_league_round`, `add_league_match` — by hand or by attaching a tracked game —
//! `delete_league_match`, `start_league_match`).
//!
//! Every tool is a thin wrapper over the in-process cores the REST handlers in
//! [`crate::handlers::tools::leagues`] use (`list_leagues_for`, `get_league_for`,
//! `create_league_for`, `update_league_for`, `delete_league_for`, `add_league_player_for`,
//! `update_league_player_for`, `remove_league_player_for`, `create_round_for`,
//! `create_match_for`, `attach_match_for`, `delete_match_for`, `start_match_for`), so the
//! leagues' invariants hold here unchanged: ownership via `load_league` / `begin_league_write`
//! (a foreign league, member or match is the one not-found), every write locks the league row
//! first, a finished league refuses roster / round / match writes (409), standings are derived,
//! never stored, and a league never deletes a life-counter game. Every route is the General
//! rate class on REST, so no tool charges a stricter one.
//!
//! The writes are refused by `server.rs`'s dispatch for a read-only credential before `run` is
//! reached, and every one requires the user's explicit confirmation (no carve-out). None takes
//! `preview`: the cores open their own transaction on the pool (`begin_league_write`), so a
//! rolled-back run would be a second copy of them.

pub mod matches;
pub mod players;
pub mod read;
pub mod view;
pub mod write;

/// What `create_league` and `update_league` must show the user before they are called.
pub const LEAGUE_CONFIRMATION: &str = "Only call this after showing the user which league and \
     each setting's new value (name, format, pod size, starting life, points, status, players) \
     and getting their explicit confirmation.";

/// What `delete_league` must show the user before it is called.
pub const LEAGUE_DELETE_CONFIRMATION: &str = "Only call this after telling the user which \
     league you will delete, that its players, rounds and standings go with it and it cannot be \
     undone, and getting their explicit confirmation.";

/// What the three roster tools must show the user before they are called.
pub const LEAGUE_PLAYER_CONFIRMATION: &str = "Only call this after showing the user which \
     league and player, and what changes (name, default deck or commander, dropped, or removal), \
     and getting their explicit confirmation.";

/// What the four table tools must show the user before they are called.
pub const LEAGUE_MATCH_CONFIRMATION: &str = "Only call this after showing the user which \
     league and what you will do (the round's method and pod size; a table's players or game \
     and round; which table you delete or start) and getting their explicit confirmation.";
