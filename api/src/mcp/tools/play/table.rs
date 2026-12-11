//! `get_play_table`: the table as the assistant's own seat sees it — `view::snapshot_for` with
//! that seat as the viewer, never the user's seat and never the raw state — or, before the
//! game starts, the lobby.
//!
//! MCP has no push, so the read takes an optional **bounded wait**: with `since_version` (the
//! version the assistant last saw) and `wait_seconds` (at most [`MAX_WAIT_SECONDS`]) it returns
//! as soon as the table moves past that version — the opponent's move — or the time is up. The
//! wait is the registry's change notifier (`registry::wait_for_change`): no database
//! connection is held while waiting (the seat is resolved before, the room re-read after) and
//! the table lock is never held across it. One wait per assistant seat: a newer one supersedes
//! (ends) an older one still in flight, and a wait ends early when the room is closed or
//! evicted, or (in the lobby) the seat is removed — the re-read then answers what is true.

use std::time::Duration;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::play::summary_for_viewer;

use super::super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};
use super::view::{self, DEFAULT_LOG_ENTRIES, MAX_LOG_ENTRIES, PlayLobby, PlayTable};
use super::{assistant_seat, room_not_found};

pub const NAME: &str = "get_play_table";
/// The longest one read may wait for the table to change.
pub const MAX_WAIT_SECONDS: u32 = 20;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetPlayTableInput {
    /// The table's invite code (you must have joined it with join_play_room).
    pub room_code: String,
    /// The `version` you last saw. With wait_seconds, the call returns as soon as the table
    /// has moved past it.
    #[serde(default)]
    #[schemars(with = "u32")]
    pub since_version: Option<u32>,
    /// Wait up to this many seconds (0–20, default 0) for a change before answering — the
    /// table moving past since_version, or, before the game starts, any change in the lobby.
    #[serde(default)]
    #[schemars(range(min = 0, max = 20))]
    #[schemars(with = "u32")]
    pub wait_seconds: Option<u32>,
    /// How many of the newest log lines to include (0–50, default 15).
    #[serde(default)]
    #[schemars(range(min = 0, max = 50))]
    #[schemars(with = "u32")]
    pub log_entries: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// Either the lobby (no table yet) or the table.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum GetPlayTableOutput {
    Lobby { lobby: PlayLobby },
    Table { table: PlayTable },
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Read a play table you have joined, as your own assistant seat sees it: every seat's \
         life, counters, library and hand counts, battlefield, command zone, graveyard and \
         exile; your own hand; whose turn and which phase; and the newest log lines. Other \
         players' hands and every library stay hidden — a library is only a count, even yours \
         — and a face-down card you don't control has no name. While you sit at a table that \
         has not finished, the decks loaded at the other seats are sealed too: the deck tools \
         refuse them as in play against you (list_decks shows only their header) until the \
         game ends or the table is closed, while the user's other decks and your own stay \
         readable; a precon an opponent plays is public, so don't look it up unless the user \
         asks. Card ids here are the table's \
         own (what play_action takes); a card's card_id reads its full text with get_card. \
         Before the host starts the game this answers the lobby instead. To wait for the \
         other player, pass the version you last saw as since_version with wait_seconds (up \
         to 20): it answers as soon as the table changes. Only one wait per seat is held at a time — \
         a new one ends the older one at once. A table that doesn't fit the size \
         budget names what it left out in `omitted`.",
        input_schema::<GetPlayTableInput>(),
    )
    .with_title("Read a play table")
    .with_annotations(read_only("Read a play table"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetPlayTableInput,
) -> Result<GetPlayTableOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let wait = input.wait_seconds.unwrap_or(0);
    if wait > MAX_WAIT_SECONDS {
        return Err(ToolFailure::new(format!(
            "wait_seconds must be between 0 and {MAX_WAIT_SECONDS}"
        )));
    }
    let log_entries = input
        .log_entries
        .map_or(DEFAULT_LOG_ENTRIES, |n| n as usize);
    if log_entries > MAX_LOG_ENTRIES {
        return Err(ToolFailure::new(format!(
            "log_entries must be between 0 and {MAX_LOG_ENTRIES}"
        )));
    }

    let (room, seat) = assistant_seat(ctx, &game, &input.room_code).await?;
    if wait > 0 {
        let live = ctx.state.play.room_for(&room);
        ctx.state
            .play
            .wait_for_change(
                &live,
                seat.id,
                input.since_version,
                Duration::from_secs(u64::from(wait)),
            )
            .await;
    }
    read(ctx, &game, &input.room_code, log_entries).await
}

/// Resolve the seat afresh (it may have been removed, or the room closed, while waiting) and
/// answer the table — or the lobby while there is none.
async fn read(
    ctx: &ToolContext<'_>,
    game: &str,
    code: &str,
    log_entries: usize,
) -> Result<GetPlayTableOutput, ToolFailure> {
    let (room, seat) = assistant_seat(ctx, game, code).await?;
    let live = ctx.state.play.room_for(&room);
    // Reading the table is the assistant arriving at it (it has no socket to say so), but
    // only a connection that may write marks the seat present — a read-only one changes
    // nothing at all.
    let mark_present = ctx.principal.can_write;
    let read = ctx
        .state
        .play
        .read_for(&live, seat.id, mark_present)
        .await
        .map_err(|_| room_not_found())?;
    match read {
        Some(snapshot) => Ok(GetPlayTableOutput::Table {
            table: view::table(&snapshot, log_entries),
        }),
        None => {
            let summary = summary_for_viewer(ctx.state, &room, None).await?;
            Ok(GetPlayTableOutput::Lobby {
                lobby: PlayLobby::from_summary(
                    &summary,
                    seat.id,
                    ctx.links.play_room(game, &room.code),
                ),
            })
        }
    }
}
