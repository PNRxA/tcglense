//! `get_play_table`: the table as the assistant's own seat sees it — `view::snapshot_for` with
//! that seat as the viewer, never the user's seat and never the raw state — or, before the
//! game starts, the lobby. `detail: "summary"` answers the slim [`PlayTableSummary`] instead of
//! the whole table, and `after_log_id` only the log lines after the one the assistant last saw.
//!
//! MCP has no push, so the read takes an optional **bounded wait** (`wait_seconds`, at most
//! [`MAX_WAIT_SECONDS`]) with one of two ends (`wait_until`): `change` — as soon as the table
//! moves past `since_version` (the opponent's move) — or `your_turn` — as soon as the
//! assistant has something to do: its turn, the game over, its seat out, another seat chatting
//! (the user's way to get its attention mid-turn), or the lobby changing or starting. The wait
//! is the registry's change notifier (`registry::wait_for_change`): no database connection is
//! held while waiting (the seat is resolved before, the room re-read after) and the table lock
//! is never held across it. One wait per assistant seat: a newer one supersedes (ends) an
//! older one still in flight, and a wait ends early when the room is closed or evicted, or (in
//! the lobby) the seat is removed — the re-read then answers what is true. `settle_seconds`
//! (≤ [`MAX_SETTLE_SECONDS`]) makes a wait whose end has come keep going until the table has
//! been quiet that long — inside the same bounded wait, never past it — so a burst of the
//! user's small changes is one answer.

use std::time::Duration;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::play::registry::WaitUntil;
use crate::handlers::tools::play::summary_for_viewer;

use super::super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};
use super::summary::{self, PlayDetail, PlayTableSummary};
use super::view::{self, DEFAULT_LOG_ENTRIES, LogWindow, MAX_LOG_ENTRIES, PlayLobby, PlayTable};
use super::{assistant_seat, room_not_found};

pub const NAME: &str = "get_play_table";
/// The longest one read may wait. Under the 60-second request timeouts common on the way
/// (the MCP TypeScript SDK's default, nginx's `proxy_read_timeout`, an AWS ALB's idle
/// timeout) with room to spare: the transport is JSON-only and sends nothing while it waits.
pub const MAX_WAIT_SECONDS: u32 = 45;
/// The longest quiet a wait may settle for (`settle_seconds`) — always inside the wait itself,
/// never past `wait_seconds`, so [`MAX_WAIT_SECONDS`] stays the bound on one call.
pub const MAX_SETTLE_SECONDS: u32 = 15;

/// What ends a wait.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum WaitMode {
    /// Any change at the table past since_version (or, in the lobby, any lobby change).
    #[default]
    Change,
    /// Something for you to do: your turn, the game over, you out of it, another player
    /// chatting, or (in the lobby) any lobby change and the start. Answers at once if one
    /// already holds — and on a table when you named neither after_log_id nor since_version
    /// (you haven't read it yet).
    YourTurn,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetPlayTableInput {
    /// The table's invite code (you must have joined it with join_play_room).
    pub room_code: String,
    /// The `version` you last saw. With wait_seconds and wait_until "change", the call
    /// returns as soon as the table has moved past it.
    #[serde(default)]
    #[schemars(with = "u32")]
    pub since_version: Option<u32>,
    /// Wait up to this many seconds (0–45, default 0) before answering, until wait_until
    /// holds.
    #[serde(default)]
    #[schemars(range(min = 0, max = 45))]
    #[schemars(with = "u32")]
    pub wait_seconds: Option<u32>,
    /// Inside a wait: once it would answer, keep waiting until the table has not changed for
    /// this many seconds (0–15, default 0), each change restarting the count — never past
    /// wait_seconds. On your own turn, waiting for the user to respond (blocks, a life total
    /// changed in several taps), pass 3–5 with wait_until "change" and since_version (the
    /// version you last saw): a burst of small changes is then one answer. It answers at once
    /// as usual when the game ends or your seat is out, and never settles a wait begun in the
    /// lobby (the start answers at once) or a your_turn wait on a table you haven't read.
    #[serde(default)]
    #[schemars(range(min = 0, max = 15))]
    #[schemars(with = "u32")]
    pub settle_seconds: Option<u32>,
    /// What ends the wait: "change" (default — the table moving past since_version) or
    /// "your_turn" (your turn, the game over, you out, another player chatting, or a lobby
    /// change; at once if that already holds, or on a table when neither after_log_id nor
    /// since_version is given).
    #[serde(default)]
    #[schemars(with = "WaitMode")]
    pub wait_until: Option<WaitMode>,
    /// "full" (default — the whole table) or "summary" (whose turn, each seat's life and card
    /// counts, and the log lines: a fraction of the size, for waiting).
    #[serde(default)]
    #[schemars(with = "PlayDetail")]
    pub detail: Option<PlayDetail>,
    /// false: the full table without any rules text (names, costs, type lines, stats and
    /// state stay) — for a re-read once you know the cards. Default true. Each card face's text
    /// is given once per table anyway (later copies carry none), a basic land's never.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub card_text: Option<bool>,
    /// Only log lines after this id (the newest log id you have seen); with wait_until
    /// "your_turn", also the baseline for "another player chatted".
    #[serde(default)]
    #[schemars(with = "u32")]
    pub after_log_id: Option<u32>,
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

/// The lobby (no table yet), the table, or the table in brief.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum GetPlayTableOutput {
    Lobby { lobby: PlayLobby },
    Table { table: PlayTable },
    Summary { summary: PlayTableSummary },
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Read a play table you have joined, as your own assistant seat sees it: every seat's \
         life, counters, library, hand and sideboard counts, battlefield, command zone (with \
         any companion, flagged), graveyard and exile (with the counters on each card and a \
         commander's casts); your own hand and sideboard (cards outside the game, with the ids \
         move_card takes); whose turn and which phase; who is the monarch or has the \
         initiative, day or night; and the newest log lines. Other players' hands stay hidden \
         but for the cards they reveal to the table (revealed) or show to your seat alone \
         (shown_to: read them, but they are not public — don't repeat them in chat); their \
         sideboards and every library stay hidden — a library is only a count, even yours, \
         except the top cards a seat reveals to the whole table (its library_top, yours \
         included), which are public and may be used — \
         and a face-down card you don't control has no name, nor does a face-down card in \
         exile unless its visible_to is your seat (it shows no counters or casts either). \
         The table enforces who may touch what, not the rules of Magic: play by the rules \
         honestly, and never claim to see what your seat cannot. From the moment you are \
         seated until the table's game ends (or it is closed, or your own seat is out — \
         conceded or eliminated), the decks loaded at the other seats are sealed too: the deck \
         tools refuse them as in play against you, and so does a deck resource read; list_decks \
         and get_public_profile show only their header, find_decks_with_card leaves them out, \
         and get_needed_cards, get_buy_list from the decks and get_shared_cards over every deck \
         or a folder wait for the game to end. The user's other decks and your own stay \
         readable; a precon an opponent plays is public, so don't look it up unless the user \
         asks. Card ids here are the table's \
         own (what play_action takes); a card's card_id reads its full text with get_card. \
         Rules text comes once per distinct card face per table (later copies, and basic \
         lands, carry none); card_text false leaves it all out — for a re-read once you know the cards. \
         Before the host starts the game this answers the lobby instead; when the game \
         starts, read the full table once and decide any mulligan before waiting for your \
         turn. Keep calls few: detail \"summary\" \
         answers only whose turn it is, each seat's life and card counts and the log lines — \
         read the full table when you need the board (at the start of your turn). To wait for \
         the other player, pass wait_seconds (up to 45) with wait_until \"your_turn\", \
         detail \"summary\" and after_log_id (the newest log id you have seen): it answers as \
         soon as it is your turn, the game ends, or another player chats (the user gets your \
         attention mid-turn that way — to block or respond; tell the user a chat message at \
         the table gets your attention during their turn), with the log lines since; repeat \
         it until then, and keep doing this in the same reply for the whole game instead of \
         ending your reply to wait. Pass after_log_id (or since_version), or a your_turn wait on a table \
         you haven't read answers at once. Stop waiting once the game has finished or your \
         seat is out — the wait then answers at once; use wait_until \"change\" if the user \
         wants you to keep watching. wait_until \"change\" with since_version instead answers \
         on any change — use it on your own turn when you wait for the user to respond, where \
         \"your_turn\" would answer at once, with since_version (the version you last saw) and \
         settle_seconds 3–5 so a burst of small \
         changes (blocks, a life total tapped down) is one answer instead of one each. Only one wait per seat is held at a time — a new \
         one ends the older one at once. A table that doesn't fit the size budget names what it left out in `omitted`, \
         and so does a log cut short after after_log_id.",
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
    let settle = input.settle_seconds.unwrap_or(0);
    if settle > MAX_SETTLE_SECONDS {
        return Err(ToolFailure::new(format!(
            "settle_seconds must be between 0 and {MAX_SETTLE_SECONDS}"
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
    let log = LogWindow {
        entries: log_entries,
        after: input.after_log_id,
    };
    let until = match input.wait_until.unwrap_or_default() {
        WaitMode::Change => WaitUntil::Change {
            since: input.since_version,
        },
        WaitMode::YourTurn => WaitUntil::YourTurn {
            after_log_id: input.after_log_id,
            since: input.since_version,
        },
    };

    let (room, seat) = assistant_seat(ctx, &game, &input.room_code).await?;
    if wait > 0 {
        let live = ctx.state.play.room_for(&room);
        ctx.state
            .play
            .wait_for_change(
                &live,
                seat.id,
                until,
                Duration::from_secs(u64::from(wait)),
                Duration::from_secs(u64::from(settle)),
            )
            .await;
    }
    read(
        ctx,
        &game,
        &input.room_code,
        log,
        input.detail.unwrap_or_default(),
        input.card_text.unwrap_or(true),
    )
    .await
}

/// Resolve the seat afresh (it may have been removed, or the room closed, while waiting) and
/// answer the table (whole or in brief) — or the lobby while there is none.
async fn read(
    ctx: &ToolContext<'_>,
    game: &str,
    code: &str,
    log: LogWindow,
    detail: PlayDetail,
    card_text: bool,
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
        Some(snapshot) => Ok(match detail {
            PlayDetail::Full => GetPlayTableOutput::Table {
                table: view::table(&snapshot, log, card_text),
            },
            PlayDetail::Summary => GetPlayTableOutput::Summary {
                summary: summary::summary(&snapshot, log),
            },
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
