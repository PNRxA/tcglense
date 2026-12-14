//! `play_action`: one move at the assistant's own seat — the engine's [`Action`], applied
//! through the one choke point the sockets use (`registry::apply_for_caller`), so the version
//! bumps by exactly one and every connected browser gets its own per-viewer patch.
//!
//! The input is [`PlayAction`], a tagged union that **mirrors** the engine's `Action` (same
//! `type` tags, same field names) so its JSON Schema can carry descriptions written for an
//! assistant and keep the pure engine free of the MCP SDK. It cannot drift: the conversion into
//! `Action` is an exhaustive `match` (a mirror variant with no engine twin does not compile),
//! [`offered`] is an exhaustive `match` over `Action` (an engine variant nobody decided about
//! does not compile), and a test pins every offered tag through serde both ways. Three engine
//! actions are deliberately not offered: `set_active` and `end_game` are the host's (an
//! assistant seat is never the host), and `set_position` only drags a card around the user's
//! screen.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::play::registry::CallerError;
use crate::play::types::{
    Action, CardId, DayNight, Designation, PLAYER_COUNTERS, Phase, Placement, SeatFlag, SeatId,
    Zone,
};

use super::super::{ToolContext, ToolFailure, input_schema, resolve_game, write};
use super::summary::{self, PlayDetail, PlayTableSummary};
use super::view::{self, ACTION_LOG_ENTRIES, LogWindow, MAX_TABLE_BYTES, PlayPeek, PlayTable};
use super::{PLAY_CARVE_OUT, assistant_seat, room_not_found};

pub const NAME: &str = "play_action";

/// Where a card goes (the engine's `Zone`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayZone {
    Library,
    Hand,
    Battlefield,
    Graveyard,
    Exile,
    Command,
}

impl From<PlayZone> for Zone {
    fn from(zone: PlayZone) -> Self {
        match zone {
            PlayZone::Library => Zone::Library,
            PlayZone::Hand => Zone::Hand,
            PlayZone::Battlefield => Zone::Battlefield,
            PlayZone::Graveyard => Zone::Graveyard,
            PlayZone::Exile => Zone::Exile,
            PlayZone::Command => Zone::Command,
        }
    }
}

/// Top or bottom of an ordered zone (the engine's `Placement`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayPlacement {
    Top,
    Bottom,
}

impl From<PlayPlacement> for Placement {
    fn from(placement: PlayPlacement) -> Self {
        match placement {
            PlayPlacement::Top => Placement::Top,
            PlayPlacement::Bottom => Placement::Bottom,
        }
    }
}

/// A step of the turn (the engine's `Phase`) — a shared pointer, nothing is enforced by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayPhase {
    Untap,
    Upkeep,
    Draw,
    Main1,
    Combat,
    Main2,
    End,
}

impl From<PlayPhase> for Phase {
    fn from(phase: PlayPhase) -> Self {
        match phase {
            PlayPhase::Untap => Phase::Untap,
            PlayPhase::Upkeep => Phase::Upkeep,
            PlayPhase::Draw => Phase::Draw,
            PlayPhase::Main1 => Phase::Main1,
            PlayPhase::Combat => Phase::Combat,
            PlayPhase::Main2 => Phase::Main2,
            PlayPhase::End => Phase::End,
        }
    }
}

/// A table-wide designation one seat holds at a time (the engine's `Designation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayDesignation {
    /// The monarch (draws a card at the end of their turn — do that yourself).
    Monarch,
    /// The initiative (venture into the Undercity — track the room yourself).
    Initiative,
}

impl From<PlayDesignation> for Designation {
    fn from(designation: PlayDesignation) -> Self {
        match designation {
            PlayDesignation::Monarch => Designation::Monarch,
            PlayDesignation::Initiative => Designation::Initiative,
        }
    }
}

/// Day or night (the engine's `DayNight`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayDayNight {
    Day,
    Night,
}

impl From<PlayDayNight> for DayNight {
    fn from(value: PlayDayNight) -> Self {
        match value {
            PlayDayNight::Day => DayNight::Day,
            PlayDayNight::Night => DayNight::Night,
        }
    }
}

/// An on/off designation of your own seat (the engine's `SeatFlag`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlaySeatFlag {
    /// The city's blessing (Ascend) — once you have it, you keep it for the game.
    CitysBlessing,
}

impl From<PlaySeatFlag> for SeatFlag {
    fn from(flag: PlaySeatFlag) -> Self {
        match flag {
            PlaySeatFlag::CitysBlessing => SeatFlag::CitysBlessing,
        }
    }
}

/// One move at your seat. `card` is always a card id from get_play_table (the table's own id,
/// never a catalog id); a seat id comes from its seats.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlayAction {
    /// Draw n cards (1–30) from the top of your library.
    Draw {
        n: u32,
    },
    /// Shuffle your library.
    Shuffle,
    /// Shuffle your hand into your library and draw hand_size.
    Mulligan {
        hand_size: u32,
    },
    /// Move a card you control to one of your zones: cast or play it (battlefield), discard
    /// (graveyard), exile, bounce (hand), put it on top/bottom of your library (placement).
    /// face_down puts it onto the battlefield face down. Omit x and y: the table files the
    /// card into the row for its type (creatures, other permanents, artifacts, lands) beside
    /// what is already there. Give x/y (0–1, the card's centre on your battlefield) only to
    /// put a card somewhere particular — both or neither: one alone puts the other at the
    /// middle. A token that leaves the battlefield ceases to exist.
    MoveCard {
        card: CardId,
        zone: PlayZone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "PlayPlacement")]
        placement: Option<PlayPlacement>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        x: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        y: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "bool")]
        face_down: Option<bool>,
    },
    /// Move a library card you were just shown by look_top / search_library (a tutor, or a
    /// scry to the bottom). Onto the battlefield, omit x and y as for move_card.
    MoveLibraryCard {
        card: CardId,
        zone: PlayZone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "PlayPlacement")]
        placement: Option<PlayPlacement>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        x: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        y: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "bool")]
        face_down: Option<bool>,
    },
    /// Put the top cards you were shown back on top in this order (first = new top).
    ReorderTop {
        cards: Vec<CardId>,
    },
    /// Put library cards you were shown by look_top / search_library on the bottom of your
    /// library in a random order the table draws ("the rest on the bottom in a random
    /// order"); they need not be the top ones.
    BottomRandom {
        cards: Vec<CardId>,
    },
    /// Tap (tapped true) or untap one of your permanents.
    Tap {
        card: CardId,
        tapped: bool,
    },
    /// Untap everything you control.
    UntapAll,
    /// Transform / flip a double-faced card to its other face.
    ToggleFace {
        card: CardId,
    },
    /// Turn one of your permanents face down or face up.
    SetFaceDown {
        card: CardId,
        face_down: bool,
    },
    /// Add delta (negative removes) to a named counter ("+1/+1", "loyalty", "charge", "time",
    /// …) on a card you control on the battlefield, or one of your own in your graveyard,
    /// exile or command zone (a suspended card's time counters go on after it is exiled).
    /// Counters fall off whenever a card changes zones. A change that leaves the count where
    /// it was (removing one at zero) is refused.
    Counter {
        card: CardId,
        name: String,
        delta: i32,
    },
    /// Record that you cast your own commander from the command zone (delta 1; -1 corrects a
    /// mistake): its count shows as commander_casts, and the commander tax is twice it. It is
    /// not a counter — it stays with the card through every zone. Record it when you cast the
    /// commander, and pay the tax yourself.
    CommanderCast {
        card: CardId,
        delta: i32,
    },
    /// Reveal (or stop revealing) a card in your hand to the table.
    Reveal {
        card: CardId,
        revealed: bool,
    },
    /// Attach your Aura/Equipment to a battlefield card (to), or detach it (to omitted).
    Attach {
        card: CardId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "u32")]
        to: Option<CardId>,
    },
    /// Gain control of another seat's permanent. Omit x and y: it joins the row for its
    /// type on your battlefield (give both or neither — one alone puts the other at the
    /// middle).
    TakeControl {
        card: CardId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        x: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        y: Option<f32>,
    },
    /// Create count (1–20) identical tokens on your battlefield: a name, and optionally a type
    /// line, power/toughness ("2/2") and colours (W U B R G). Omit x and y: each token takes
    /// the next free place in the row for its type line, side by side (give both or neither —
    /// one alone puts the other at the middle).
    CreateToken {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        card_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        type_line: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "String")]
        power_toughness: Option<String>,
        #[serde(default)]
        colors: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        x: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        y: Option<f32>,
        #[serde(default = "one")]
        count: u32,
    },
    /// Make a token copy of a permanent you control.
    CloneCard {
        card: CardId,
    },
    /// Change your own life total by delta (negative = lose life).
    Life {
        delta: i32,
    },
    /// Change one of your own player counters by delta. Any name (1–24 characters and at
    /// most 48 bytes, stored lowercase) — e.g. poison, energy, experience, rad, ticket, speed, storm, or
    /// ring (the Ring's temptation level); at most 12 different ones at once. A change that
    /// leaves the count where it was (removing one at zero) is refused.
    PlayerCounter {
        name: String,
        delta: i32,
    },
    /// Commander damage you TOOK from from_seat's commander (it does not change life — record
    /// that with life too).
    CommanderDamage {
        from_seat: SeatId,
        delta: i32,
    },
    /// Become the monarch or take the initiative (held true — from whoever has it), or give
    /// it up (held false — only if you hold it). Only the designation is recorded: do its
    /// draw or venture yourself.
    SetDesignation {
        designation: PlayDesignation,
        held: bool,
    },
    /// Turn one of your own seat's flags on or off (the city's blessing).
    SetSeatFlag {
        flag: PlaySeatFlag,
        on: bool,
    },
    /// Make it day or night; omit value to clear it.
    SetDayNight {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "PlayDayNight")]
        value: Option<PlayDayNight>,
    },
    /// End your turn: the next seat still in the game becomes active.
    PassTurn,
    /// Move the turn's pointer to a phase.
    SetPhase {
        phase: PlayPhase,
    },
    /// Roll a die with this many sides.
    Roll {
        sides: u32,
    },
    FlipCoin,
    /// Say something to the table (shown in the log) — narrate what you cast and why.
    Chat {
        text: String,
    },
    /// Look at the top n cards of your library (answered to you alone, in `peek`).
    LookTop {
        n: u32,
    },
    /// Look through your whole library (answered to you alone, in `peek`).
    SearchLibrary,
    /// Concede: you are out of the game (the last seat standing wins).
    Concede,
}

fn one() -> u32 {
    1
}

impl From<PlayAction> for Action {
    fn from(action: PlayAction) -> Self {
        match action {
            PlayAction::Draw { n } => Action::Draw { n },
            PlayAction::Shuffle => Action::Shuffle,
            PlayAction::Mulligan { hand_size } => Action::Mulligan { hand_size },
            PlayAction::MoveCard {
                card,
                zone,
                placement,
                x,
                y,
                face_down,
            } => Action::MoveCard {
                card,
                zone: zone.into(),
                placement: placement.map(Into::into),
                x,
                y,
                face_down,
            },
            PlayAction::MoveLibraryCard {
                card,
                zone,
                placement,
                x,
                y,
                face_down,
            } => Action::MoveLibraryCard {
                card,
                zone: zone.into(),
                placement: placement.map(Into::into),
                x,
                y,
                face_down,
            },
            PlayAction::ReorderTop { cards } => Action::ReorderTop { cards },
            PlayAction::BottomRandom { cards } => Action::BottomRandom { cards },
            PlayAction::Tap { card, tapped } => Action::Tap { card, tapped },
            PlayAction::UntapAll => Action::UntapAll,
            PlayAction::ToggleFace { card } => Action::ToggleFace { card },
            PlayAction::SetFaceDown { card, face_down } => Action::SetFaceDown { card, face_down },
            PlayAction::Counter { card, name, delta } => Action::Counter { card, name, delta },
            PlayAction::CommanderCast { card, delta } => Action::CommanderCast { card, delta },
            PlayAction::Reveal { card, revealed } => Action::Reveal { card, revealed },
            PlayAction::Attach { card, to } => Action::Attach { card, to },
            PlayAction::TakeControl { card, x, y } => Action::TakeControl { card, x, y },
            PlayAction::CreateToken {
                name,
                card_id,
                type_line,
                power_toughness,
                colors,
                x,
                y,
                count,
            } => Action::CreateToken {
                name,
                card_id,
                type_line,
                power_toughness,
                colors,
                x,
                y,
                count,
            },
            PlayAction::CloneCard { card } => Action::CloneCard { card },
            PlayAction::Life { delta } => Action::Life { delta },
            PlayAction::PlayerCounter { name, delta } => Action::PlayerCounter { name, delta },
            PlayAction::CommanderDamage { from_seat, delta } => {
                Action::CommanderDamage { from_seat, delta }
            }
            PlayAction::SetDesignation { designation, held } => Action::SetDesignation {
                designation: designation.into(),
                held,
            },
            PlayAction::SetSeatFlag { flag, on } => Action::SetSeatFlag {
                flag: flag.into(),
                on,
            },
            PlayAction::SetDayNight { value } => Action::SetDayNight {
                value: value.map(Into::into),
            },
            PlayAction::PassTurn => Action::PassTurn,
            PlayAction::SetPhase { phase } => Action::SetPhase {
                phase: phase.into(),
            },
            PlayAction::Roll { sides } => Action::Roll { sides },
            PlayAction::FlipCoin => Action::FlipCoin,
            PlayAction::Chat { text } => Action::Chat { text },
            PlayAction::LookTop { n } => Action::LookTop { n },
            PlayAction::SearchLibrary => Action::SearchLibrary,
            PlayAction::Concede => Action::Concede,
        }
    }
}

/// Whether `play_action` offers this engine action. Exhaustive on purpose — no wildcard — so a
/// new `Action` variant fails to compile here until someone decides whether an assistant may
/// make it (and, if so, mirrors it in [`PlayAction`]).
pub fn offered(action: &Action) -> bool {
    match action {
        Action::Draw { .. }
        | Action::Shuffle
        | Action::Mulligan { .. }
        | Action::MoveCard { .. }
        | Action::MoveLibraryCard { .. }
        | Action::ReorderTop { .. }
        | Action::BottomRandom { .. }
        | Action::Tap { .. }
        | Action::UntapAll
        | Action::ToggleFace { .. }
        | Action::SetFaceDown { .. }
        | Action::Counter { .. }
        | Action::CommanderCast { .. }
        | Action::Reveal { .. }
        | Action::Attach { .. }
        | Action::TakeControl { .. }
        | Action::CreateToken { .. }
        | Action::CloneCard { .. }
        | Action::Life { .. }
        | Action::PlayerCounter { .. }
        | Action::CommanderDamage { .. }
        | Action::SetDesignation { .. }
        | Action::SetSeatFlag { .. }
        | Action::SetDayNight { .. }
        | Action::PassTurn
        | Action::SetPhase { .. }
        | Action::Roll { .. }
        | Action::FlipCoin
        | Action::Chat { .. }
        | Action::LookTop { .. }
        | Action::SearchLibrary
        | Action::Concede => true,
        // The host's (an assistant seat never is), and a screen-only drag.
        Action::SetActive { .. } | Action::EndGame { .. } | Action::SetPosition { .. } => false,
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct PlayActionInput {
    /// The table's invite code (you must have joined it with join_play_room).
    pub room_code: String,
    /// The move, by its `type`.
    pub action: PlayAction,
    /// "full" (default — the whole table after your move) or "summary" (whose turn, each
    /// seat's life and card counts, the newest log lines, and the cards this move changed as
    /// your seat sees them: a fraction of the size).
    #[serde(default)]
    #[schemars(with = "PlayDetail")]
    pub detail: Option<PlayDetail>,
    /// The newest log id you have seen: the answer's log lines (at most 5) are then only those
    /// after it, and when more came after it than fit, `omitted` counts the ones left out —
    /// so pass it on your moves too, or chat between your moves can go unseen.
    #[serde(default)]
    #[schemars(with = "u32")]
    pub after_log_id: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// The table after the move (whole or in brief), and for look_top / search_library the peek.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PlayActionOutput {
    Table {
        /// The table after your move, as your seat sees it (with the newest log lines).
        table: PlayTable,
        /// Only for look_top / search_library: the library cards shown to you alone.
        #[serde(skip_serializing_if = "Option::is_none")]
        peek: Option<PlayPeek>,
    },
    Summary {
        /// The table in brief after your move, with the cards it changed.
        summary: PlayTableSummary,
        #[serde(skip_serializing_if = "Option::is_none")]
        peek: Option<PlayPeek>,
    },
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Make one move at your own assistant seat in a play table's game (after the host \
             has started it): draw, play or move a card, tap, add counters, change your life, \
             make tokens, record a commander cast, take the monarch or the initiative, set \
             day or night, pass the turn, chat, look at the top of your library, concede, … — \
             `action` is one move, chosen by its `type`; card ids come from get_play_table. \
             You can only act for your own seat: cards you control, your own life and \
             counters (a player counter takes any name — the usual ones are {suggested}). \
             The table enforces ownership, not the rules of Magic — play by the \
             rules honestly yourself, and narrate your moves with a chat action. Answers the \
             table as your seat now sees it, and for look_top / search_library a `peek` shown \
             only to you. With detail \"summary\" it answers the table in brief instead — whose \
             turn, each seat's life and card counts, the newest log lines — plus \
             `changed_cards` (each card this move changed that you may see, with its table id, \
             name, zone and seat: after a draw, the cards you drew) and `removed_card_ids` \
             (cards it put where you can't see them or off the table): use it for your moves, \
             and read the full table with get_play_table when you need the whole board. Pass \
             after_log_id (the newest log id you have seen) on your moves too: the log is then \
             only the lines since, and `omitted` counts any it had to leave out. \
             {PLAY_CARVE_OUT}",
            suggested = PLAYER_COUNTERS.join(", ")
        ),
        input_schema::<PlayActionInput>(),
    )
    .with_title("Make a move at a play table")
    .with_annotations(write("Make a move at a play table", true))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: PlayActionInput,
) -> Result<PlayActionOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let action: Action = input.action.into();
    // Unreachable through the mirror, and kept so: the one gate between an assistant and the
    // engine's host-only verbs is this predicate, not the absence of a variant alone.
    if !offered(&action) {
        return Err(ToolFailure::new(
            "that move isn't available to an assistant seat",
        ));
    }
    let (room, seat) = assistant_seat(ctx, &game, &input.room_code).await?;
    let live = ctx.state.play.room_for(&room);
    let moved = ctx
        .state
        .play
        .apply_for_caller(&live, seat.id, action)
        .await
        .map_err(|err| match err {
            CallerError::Gone => room_not_found(),
            CallerError::Action(err) => ToolFailure::new(format!("{} ({})", err, err.code())),
        })?;
    // The peek first (its own cap), then the table — or the summary and the move's changes,
    // from the seat's own patch — in what is left of the answer's budget, so the two together
    // stay within MAX_TABLE_BYTES.
    let peek = moved.peek.as_ref().map(PlayPeek::from);
    let room_left = MAX_TABLE_BYTES.saturating_sub(peek.as_ref().map_or(0, view::size_of));
    let log = LogWindow {
        entries: ACTION_LOG_ENTRIES,
        after: input.after_log_id,
    };
    Ok(match input.detail.unwrap_or_default() {
        PlayDetail::Full => PlayActionOutput::Table {
            table: view::table_within(&moved.snapshot, log, room_left),
            peek,
        },
        PlayDetail::Summary => PlayActionOutput::Summary {
            summary: summary::move_summary(&moved.snapshot, &moved.patch, log, room_left),
            peek,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One of every offered move, every optional field filled.
    fn every_offered_move() -> Vec<PlayAction> {
        vec![
            PlayAction::Draw { n: 1 },
            PlayAction::Shuffle,
            PlayAction::Mulligan { hand_size: 6 },
            PlayAction::MoveCard {
                card: 1,
                zone: PlayZone::Battlefield,
                placement: Some(PlayPlacement::Bottom),
                x: Some(0.25),
                y: Some(0.75),
                face_down: Some(true),
            },
            PlayAction::MoveLibraryCard {
                card: 2,
                zone: PlayZone::Hand,
                placement: Some(PlayPlacement::Top),
                x: Some(0.5),
                y: Some(0.5),
                face_down: Some(false),
            },
            PlayAction::ReorderTop { cards: vec![3, 4] },
            PlayAction::BottomRandom { cards: vec![5, 6] },
            PlayAction::Tap {
                card: 1,
                tapped: true,
            },
            PlayAction::UntapAll,
            PlayAction::ToggleFace { card: 1 },
            PlayAction::SetFaceDown {
                card: 1,
                face_down: true,
            },
            PlayAction::Counter {
                card: 1,
                name: "+1/+1".to_string(),
                delta: 2,
            },
            PlayAction::CommanderCast { card: 1, delta: 1 },
            PlayAction::Reveal {
                card: 1,
                revealed: true,
            },
            PlayAction::Attach {
                card: 1,
                to: Some(2),
            },
            PlayAction::TakeControl {
                card: 1,
                x: Some(0.5),
                y: Some(0.5),
            },
            PlayAction::CreateToken {
                name: "Soldier".to_string(),
                card_id: Some("tok".to_string()),
                type_line: Some("Token Creature — Soldier".to_string()),
                power_toughness: Some("1/1".to_string()),
                colors: vec!["W".to_string()],
                x: Some(0.5),
                y: Some(0.5),
                count: 2,
            },
            PlayAction::CloneCard { card: 1 },
            PlayAction::Life { delta: -3 },
            PlayAction::PlayerCounter {
                name: "poison".to_string(),
                delta: 1,
            },
            PlayAction::CommanderDamage {
                from_seat: 7,
                delta: 5,
            },
            PlayAction::SetDesignation {
                designation: PlayDesignation::Initiative,
                held: true,
            },
            PlayAction::SetSeatFlag {
                flag: PlaySeatFlag::CitysBlessing,
                on: true,
            },
            PlayAction::SetDayNight {
                value: Some(PlayDayNight::Night),
            },
            PlayAction::PassTurn,
            PlayAction::SetPhase {
                phase: PlayPhase::Combat,
            },
            PlayAction::Roll { sides: 20 },
            PlayAction::FlipCoin,
            PlayAction::Chat {
                text: "hi".to_string(),
            },
            PlayAction::LookTop { n: 3 },
            PlayAction::SearchLibrary,
            PlayAction::Concede,
        ]
    }

    fn tag(value: &serde_json::Value) -> String {
        value["type"].as_str().expect("a type tag").to_string()
    }

    #[test]
    fn the_mirror_is_the_engines_action_on_the_wire() {
        // Every offered move, converted into the engine's `Action`, serialises to the very JSON
        // the mirror does and reads back as the same move — same tags, same field names.
        for mirrored in every_offered_move() {
            let action: Action = mirrored.clone().into();
            assert!(offered(&action), "{mirrored:?}");
            let engine_json = serde_json::to_value(&action).unwrap();
            let mirror_json = serde_json::to_value(&mirrored).unwrap();
            assert_eq!(engine_json, mirror_json, "{mirrored:?}");
            let back: PlayAction = serde_json::from_value(engine_json).unwrap();
            assert_eq!(back, mirrored);
        }
    }

    #[test]
    fn the_schema_offers_exactly_the_engines_actions_but_the_host_ones_and_the_drag() {
        let schema = serde_json::Value::Object((*input_schema::<PlayActionInput>()).clone());
        let text = schema.to_string();
        let mut offered_tags: Vec<String> = every_offered_move()
            .iter()
            .map(|m| tag(&serde_json::to_value(m).unwrap()))
            .collect();
        offered_tags.sort();
        offered_tags.dedup();
        // Each offered tag appears in the schema as a `const`/enum value…
        for tag in &offered_tags {
            assert!(
                text.contains(&format!("\"{tag}\"")),
                "{tag} missing from the schema"
            );
        }
        // …the samples cover every mirror variant (32), and the three left out are not offered.
        assert_eq!(offered_tags.len(), 32);
        for withheld in ["set_active", "end_game", "set_position"] {
            assert!(!text.contains(&format!("\"{withheld}\"")), "{withheld}");
        }
        assert!(!offered(&Action::SetActive { seat: 1 }));
        assert!(!offered(&Action::EndGame { winner: None }));
        assert!(!offered(&Action::SetPosition {
            card: 1,
            x: 0.5,
            y: 0.5
        }));
    }

    #[test]
    fn omitted_coordinates_pass_through_for_the_table_to_place() {
        // No position is `None` all the way to the engine — the table's auto-layout files the
        // card into its type's row — never a made-up centre that piles every card on one spot.
        let parsed: PlayAction = serde_json::from_value(
            serde_json::json!({ "type": "create_token", "name": "Treasure" }),
        )
        .unwrap();
        match Action::from(parsed) {
            Action::CreateToken { x, y, count, .. } => {
                assert_eq!((x, y, count), (None, None, 1));
            }
            other => panic!("{other:?}"),
        }
        let parsed: PlayAction =
            serde_json::from_value(serde_json::json!({ "type": "take_control", "card": 9 }))
                .unwrap();
        assert_eq!(
            Action::from(parsed),
            Action::TakeControl {
                card: 9,
                x: None,
                y: None
            }
        );
        let parsed: PlayAction = serde_json::from_value(
            serde_json::json!({ "type": "move_card", "card": 4, "zone": "battlefield" }),
        )
        .unwrap();
        match Action::from(parsed) {
            Action::MoveCard { x, y, .. } => assert_eq!((x, y), (None, None)),
            other => panic!("{other:?}"),
        }
        // A position given still rides through untouched.
        let parsed: PlayAction = serde_json::from_value(
            serde_json::json!({ "type": "take_control", "card": 9, "x": 0.25, "y": 0.75 }),
        )
        .unwrap();
        assert_eq!(
            Action::from(parsed),
            Action::TakeControl {
                card: 9,
                x: Some(0.25),
                y: Some(0.75)
            }
        );
    }

    #[test]
    fn the_designation_moves_read_as_the_engine_reads_them() {
        // Every designation and flag value the mirror offers is the engine's own on the wire.
        for (mirrored, engine) in [
            (PlayDesignation::Monarch, Designation::Monarch),
            (PlayDesignation::Initiative, Designation::Initiative),
        ] {
            assert_eq!(
                serde_json::to_value(mirrored).unwrap(),
                serde_json::to_value(engine).unwrap()
            );
        }
        assert_eq!(
            serde_json::to_value(PlaySeatFlag::CitysBlessing).unwrap(),
            serde_json::json!("citys_blessing")
        );
        // Omitting day/night's value clears it — in the mirror and in the engine alike.
        let cleared = serde_json::json!({ "type": "set_day_night" });
        let parsed: PlayAction = serde_json::from_value(cleared.clone()).unwrap();
        assert_eq!(Action::from(parsed), Action::SetDayNight { value: None });
        let engine: Action = serde_json::from_value(cleared).unwrap();
        assert_eq!(engine, Action::SetDayNight { value: None });
        let parsed: PlayAction =
            serde_json::from_value(serde_json::json!({ "type": "set_day_night", "value": "day" }))
                .unwrap();
        assert_eq!(
            Action::from(parsed),
            Action::SetDayNight {
                value: Some(DayNight::Day)
            }
        );
    }

    #[test]
    fn the_schema_describes_free_text_player_counters_and_public_zone_counters() {
        let text =
            serde_json::Value::Object((*input_schema::<PlayActionInput>()).clone()).to_string();
        for needle in [
            "ring",
            "at most 12",
            "exile",
            "commander tax",
            "citys_blessing",
        ] {
            assert!(text.contains(needle), "{needle}: {text}");
        }
    }

    #[test]
    fn the_schema_tells_the_assistant_to_omit_positions() {
        let text =
            serde_json::Value::Object((*input_schema::<PlayActionInput>()).clone()).to_string();
        assert!(text.contains("Omit x and y"), "{text}");
        assert!(text.contains("row for its type"), "{text}");
        assert!(text.contains("both or neither"), "{text}");
    }
}
