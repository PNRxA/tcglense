//! `join_play_room` and `leave_play_room`: seat the user's assistant at one of the user's
//! online tables (its own **assistant seat**, never the user's) and get it up again.
//!
//! `join_play_room` = `assistant::join_as_assistant_for` — the caller must host the room or
//! hold a seat in it (anyone else is the unknown code's not-found), a repeat join hands the
//! same seat back, and a new seat needs a lobby and a free chair. `leave_play_room` =
//! `seats::remove_seat_for` on that seat, lobby only (in a game, concede with `play_action`),
//! after `seal::leave_tombstone` — leaving keeps the deck seal on the room while it is a lobby,
//! and a re-join replaces the tombstone with the live seat.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::play::assistant::join_as_assistant_for;
use crate::handlers::tools::play::seal::leave_tombstone;
use crate::handlers::tools::play::seats::remove_seat_for;
use crate::handlers::tools::play::{MAX_DISPLAY_NAME, require_lobby, summary_for_viewer};

use super::super::{
    ToolContext, ToolFailure, check_len, input_schema, resolve_game, trimmed, write,
};
use super::view::PlayLobby;
use super::{PLAY_CARVE_OUT, assistant_seat, room_code};

pub const JOIN_NAME: &str = "join_play_room";
pub const LEAVE_NAME: &str = "leave_play_room";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct JoinPlayRoomInput {
    /// The table's invite code (six characters, from the user or the room's link).
    pub room_code: String,
    /// Your seat's name at the table. Default "Assistant".
    #[serde(default)]
    #[schemars(length(min = 1, max = 32))]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct LeavePlayRoomInput {
    /// Invite code of a table you joined.
    pub room_code: String,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct JoinPlayRoomOutput {
    /// Whether this call took the seat (false: you already had it, and it is handed back).
    pub joined: bool,
    pub room: PlayLobby,
}

#[derive(Debug, Serialize)]
pub struct LeavePlayRoomOutput {
    pub left: bool,
    pub room_code: String,
}

pub fn join_tool() -> Tool {
    Tool::new(
        JOIN_NAME,
        format!(
            "Take your own seat — an assistant seat, separate from the user's — at one of the \
             user's online play tables (opened in the TCGLense app), to play Magic against \
             them: only a table the user hosts or sits at, before its game starts, with a chair \
             free. Joining again hands back your seat. Next: load_play_deck, then wait with \
             get_play_table for the start — its description says how to play and how the other \
             seats' decks are sealed from you. A precon the user plays is public data the deck \
             seal can't withhold: don't look it up during the game unless the user asks you to. \
             {PLAY_CARVE_OUT}"
        ),
        input_schema::<JoinPlayRoomInput>(),
    )
    .with_title("Join a play table")
    .with_annotations(write("Join a play table", false))
}

pub fn leave_tool() -> Tool {
    Tool::new(
        LEAVE_NAME,
        format!(
            "Give up your assistant seat at a play table before its game starts (the user's \
             seat is untouched); once it is under way, concede with play_action instead. \
             Leaving doesn't lift the deck seal: the other seats' decks stay unreadable to you \
             while the table is a lobby (until it is closed or its game starts). \
             {PLAY_CARVE_OUT}"
        ),
        input_schema::<LeavePlayRoomInput>(),
    )
    .with_title("Leave a play table")
    .with_annotations(write("Leave a play table", true))
}

pub async fn join(
    ctx: &ToolContext<'_>,
    input: JoinPlayRoomInput,
) -> Result<JoinPlayRoomOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let code = room_code(&input.room_code)?;
    let name = trimmed(input.name.as_deref());
    if let Some(name) = name {
        check_len("name", name, MAX_DISPLAY_NAME)?;
    }
    let joined = join_as_assistant_for(ctx.state, &game, code, &ctx.principal.user, name).await?;
    let summary = summary_for_viewer(ctx.state, &joined.room, None).await?;
    Ok(JoinPlayRoomOutput {
        joined: joined.created,
        room: PlayLobby::from_summary(
            &summary,
            joined.seat.id,
            ctx.links.play_room(&game, &joined.room.code),
        ),
    })
}

pub async fn leave(
    ctx: &ToolContext<'_>,
    input: LeavePlayRoomInput,
) -> Result<LeavePlayRoomOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (room, seat) = assistant_seat(ctx, &game, &input.room_code).await?;
    require_lobby(&room).map_err(|_| {
        ToolFailure::new(
            "the game has already started, so the seat can't be given up; concede with \
             play_action (type \"concede\") instead",
        )
    })?;
    // The deck seal survives the leave (a tombstone, written first so there is no gap): the
    // room's other decks stay sealed for this account while the room is a lobby, so leaving
    // is never a way to read the user's deck and join again.
    leave_tombstone(ctx.state, room.id, ctx.principal.user.id).await?;
    remove_seat_for(ctx.state, &room, &seat).await?;
    Ok(LeavePlayRoomOutput {
        left: true,
        room_code: room.code,
    })
}
