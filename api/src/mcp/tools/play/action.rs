//! `play_action`: a move at the assistant's own seat — the engine's [`Action`], applied
//! through the one choke point the sockets use, so the version bumps by exactly one and every
//! connected browser gets its own per-viewer patch — or a **batch** of up to
//! [`MAX_BATCH_ACTIONS`] (`actions`), applied in order under one table lock, each move through
//! that same choke point (`registry::apply_batch_for_caller`), stopping at the first refused
//! one. A round trip is what an assistant pays for (it re-reads its whole context each call),
//! so a cast — the taps and the move — or a turn's start is one call, not five.
//!
//! The input is [`PlayAction`], a tagged union that **mirrors** the engine's `Action` (same
//! `type` tags, same field names) so its JSON Schema can carry descriptions written for an
//! assistant and keep the pure engine free of the MCP SDK. It cannot drift: the conversion into
//! `Action` is an exhaustive `match` (a mirror variant with no engine twin does not compile),
//! [`offered`] is an exhaustive `match` over `Action` (an engine variant nobody decided about
//! does not compile), and a test pins every offered tag through serde both ways (forty-six —
//! the batch moves `move_cards` / `tap_cards` / `counter_cards` and `redraw_hand` included,
//! each still **one** move: one version, one log line) and checks the offered tags against
//! the engine's own derived declaration, so an offered action with no twin fails it. A key a
//! move does not list is refused (`deny_unknown_fields`), never dropped. Three engine
//! actions are deliberately not offered: `set_active` and `end_game` are the host's (an
//! assistant seat is never the host), and `set_position` only drags a card around the user's
//! screen.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::play::registry::{CallerBatch, CallerError};
use crate::play::engine::ActionError;
use crate::play::types::{
    Action, CardId, DayNight, Designation, LibraryEnd, Phase, Placement, RandomHandOutcome,
    SeatFlag, SeatId, Zone,
};

use super::super::{ToolContext, ToolFailure, input_schema, resolve_game, write};
use super::summary::{self, PlayDetail, PlayTableSummary};
use super::view::{self, ACTION_LOG_ENTRIES, LogWindow, MAX_TABLE_BYTES, PlayPeek, PlayTable};
use super::{PLAY_CARVE_OUT, assistant_seat, room_not_found};

pub const NAME: &str = "play_action";

// Where a card goes (the engine's `Zone`).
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
    Sideboard,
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
            PlayZone::Sideboard => Zone::Sideboard,
        }
    }
}

// The engine's `Placement`.
/// Where in an ordered zone (default "top"): {"from_top": n} is n-th from the top, 1 = the
/// top (past the end = the bottom). The sideboard ignores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayPlacement {
    Top,
    Bottom,
    FromTop(u32),
}

impl From<PlayPlacement> for Placement {
    fn from(placement: PlayPlacement) -> Self {
        match placement {
            PlayPlacement::Top => Placement::Top,
            PlayPlacement::Bottom => Placement::Bottom,
            PlayPlacement::FromTop(n) => Placement::FromTop(n),
        }
    }
}

// Which end of the library (the engine's `LibraryEnd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayLibraryEnd {
    Top,
    Bottom,
}

impl From<PlayLibraryEnd> for LibraryEnd {
    fn from(end: PlayLibraryEnd) -> Self {
        match end {
            PlayLibraryEnd::Top => LibraryEnd::Top,
            PlayLibraryEnd::Bottom => LibraryEnd::Bottom,
        }
    }
}

// A public pile a card can be picked from at random (the engine's `Zone`, narrowed to the
// two `random_card` accepts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayPileZone {
    Graveyard,
    Exile,
}

impl From<PlayPileZone> for Zone {
    fn from(zone: PlayPileZone) -> Self {
        match zone {
            PlayPileZone::Graveyard => Zone::Graveyard,
            PlayPileZone::Exile => Zone::Exile,
        }
    }
}

// What happens to the cards picked at random from the hand (the engine's
// `RandomHandOutcome`) — described on `random_from_hand`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayRandomHandOutcome {
    Discard,
    Exile,
    Reveal,
}

impl From<PlayRandomHandOutcome> for RandomHandOutcome {
    fn from(outcome: PlayRandomHandOutcome) -> Self {
        match outcome {
            PlayRandomHandOutcome::Discard => RandomHandOutcome::Discard,
            PlayRandomHandOutcome::Exile => RandomHandOutcome::Exile,
            PlayRandomHandOutcome::Reveal => RandomHandOutcome::Reveal,
        }
    }
}

// A step of the turn (the engine's `Phase`) — described on `set_phase`.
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

// A table-wide designation one seat holds at a time (the engine's `Designation`) —
// described on `set_designation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlayDesignation {
    Monarch,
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

// Day or night (the engine's `DayNight`).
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

// An on/off designation of the actor's own seat (the engine's `SeatFlag`) — described on
// `set_seat_flag`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum PlaySeatFlag {
    CitysBlessing,
}

impl From<PlaySeatFlag> for SeatFlag {
    fn from(flag: PlaySeatFlag) -> Self {
        match flag {
            PlaySeatFlag::CitysBlessing => SeatFlag::CitysBlessing,
        }
    }
}

// The rules every variant shares are stated once, on the enum; a variant's own doc says only
// what is specific to it (the re-minted ids are in the tool description, beside
// `removed_card_ids`). Variants whose name and fields say it all carry no doc.
// `deny_unknown_fields`: an optional field's absence means a *different* move (no `cards` =
// the whole hand shown, no `face_down` = exiled face up), so a misspelled key must refuse the
// call, never be dropped (the schema says so: every variant is `additionalProperties: false`).
// The dispatch seam's `refuse_undeclared_arguments` checks top-level keys only; this is the
// same rule inside a move. The field-less moves are empty struct variants (`Shuffle {}`), never
// unit ones: serde's internally tagged unit variant ignores extra keys whatever
// `deny_unknown_fields` says, an empty struct variant refuses them — and both are the same
// `{"type": …}` on the wire.
/// One move at your seat, by `type`. `card` / `cards` are the table's ids from get_play_table,
/// never catalog ids; seat ids come from its seats; n is at most 30. Omit x and y: a card
/// arriving on a battlefield joins the row for its type beside what is there (give
/// both or neither — 0–1, its centre — only to place it somewhere particular). Any zone change
/// clears a card's counters; a token leaving the battlefield ceases to exist. A face-down card
/// in exile may be looked at only by its visible_to seat (not its owner, unless that seat);
/// that seat or its owner may move it (onto your battlefield; any other zone is its owner's),
/// turn it up or pass the look with let_look; it carries no counters.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlayAction {
    Draw {
        n: u32,
    },
    Shuffle {},
    /// Shuffle your hand into your library and draw hand_size.
    Mulligan {
        hand_size: u32,
    },
    /// Move a card you control. face_down: onto the battlefield face down, or with zone exile
    /// into its owner's exile face down (foretell, hideaway), visible_to you (a move within
    /// exile keeps its looker). face (battlefield, face up): 1 = a double-faced card's back;
    /// omitted = its front. From your sideboard (cards outside the game): a wish → hand, a
    /// companion-style cast → battlefield; into it only your own non-token cards.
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "u8")]
        face: Option<u8>,
    },
    /// Move a library card you were shown (look_top / search_library) or that is in your
    /// library_top — a tutor, a scry to the bottom, playing the revealed top. face_down as
    /// for move_card.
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
    /// Put top cards you were shown (peeked, or your library_top) back on top in this order,
    /// first = the new top.
    ReorderTop {
        cards: Vec<CardId>,
    },
    /// Put library cards you were shown (peeked, or your library_top; not only top ones) on
    /// the bottom in a random order the table draws. They get new ids.
    BottomRandom {
        cards: Vec<CardId>,
    },
    /// Move n cards off the top (default) or bottom of your library unseen: mill, exile,
    /// battlefield (face_down: manifest, cloak) or hand. face_down with exile: face down with
    /// no visible_to — nobody, you included, may look until let_look names a seat. Nothing is
    /// shown to you.
    MoveFromLibrary {
        n: u32,
        zone: PlayZone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "PlayLibraryEnd")]
        from: Option<PlayLibraryEnd>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "bool")]
        face_down: Option<bool>,
    },
    /// Reveal your top n to the table in place (your library_top); 0 stops. A draw, shuffle
    /// or reorder ends it; putting some on the bottom hides just those.
    RevealTop {
        n: u32,
    },
    /// Play with your library's top card revealed, whichever it is (Future Sight, Courser of
    /// Kruphix); false stops.
    KeepTopRevealed {
        on: bool,
    },
    Tap {
        card: CardId,
        tapped: bool,
    },
    UntapAll {},
    /// Transform / flip a double-faced card. On a card the table can't see (unrevealed in your
    /// hand, a face-down permanent) it turns silently, with no log line.
    ToggleFace {
        card: CardId,
    },
    /// Turn your permanent, or a card in exile, face down or up. Down in exile: your own card,
    /// then only you may look. Up: one you own or may look at; it becomes public.
    SetFaceDown {
        card: CardId,
        face_down: bool,
    },
    /// Let one seat (yourself included) look at a face-down exiled card, or nobody (seat
    /// omitted). Only its owner or its visible_to may; the log never names it. Refused for a
    /// seat out of the game or the seat that already may look.
    LetLook {
        card: CardId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "SeatId")]
        seat: Option<SeatId>,
    },
    /// Add delta (negative removes) to a named counter ("+1/+1", "loyalty", "time", …) on a
    /// card you control on the battlefield, or your own in your graveyard, exile or command
    /// zone (suspend: exile it first) — never in a hand, library or sideboard. A change that
    /// leaves the count as it was (removing at zero) is refused. A card carries at most
    /// 12 different counters; a name new on it is ≤ 24 characters, 48 bytes (one it already
    /// carries always moves).
    Counter {
        card: CardId,
        name: String,
        delta: i32,
    },
    /// Record casting your commander from the command zone (delta 1; -1 corrects): it shows
    /// as commander_casts and the commander tax is twice it — pay the tax yourself. Not a
    /// counter: it stays through zone changes.
    CommanderCast {
        card: CardId,
        delta: i32,
    },
    /// Reveal (or stop revealing) a hand card to the table.
    Reveal {
        card: CardId,
        revealed: bool,
    },
    /// Reveal (or stop revealing) your whole hand as it is now; later draws aren't revealed.
    /// Refused when every card of a non-empty hand is already revealed.
    RevealHand {
        revealed: bool,
    },
    /// Show hand cards to ONE seat only ("target opponent looks at your hand"), or stop
    /// (shown false). cards omitted = your whole hand now (stopping: all shown to that seat).
    /// A card stays shown until it leaves your hand or you stop; later draws aren't shown. The
    /// log says how many and to whom, never which.
    ShowHand {
        seat: SeatId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Vec<CardId>")]
        cards: Option<Vec<CardId>>,
        shown: bool,
    },
    /// Attach your Aura/Equipment to a battlefield card (to), or detach it (to omitted).
    Attach {
        card: CardId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "u32")]
        to: Option<CardId>,
    },
    /// Gain control of another seat's permanent, onto your battlefield.
    TakeControl {
        card: CardId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        x: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "f32")]
        y: Option<f32>,
    },
    /// Give your permanent to a seat still in the game (to); its owner never changes.
    GiveControl {
        card: CardId,
        to: SeatId,
    },
    /// Create count (1–20) identical tokens on your battlefield, side by side; optional
    /// type_line, power_toughness ("2/2"), colors (W U B R G). You may have at most 400 tokens
    /// on the table (copies included): past that it is refused whole, none made.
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
    /// Token copy, on your battlefield (beside the original if yours), of a card you can see
    /// on any seat's battlefield, graveyard, exile or command zone — never a hand, library or
    /// sideboard. No counters: add them yourself. It counts toward your 400 tokens.
    CloneCard {
        card: CardId,
    },
    /// Change your own life total by delta.
    Life {
        delta: i32,
    },
    /// Change one of your own player counters by delta: any name (≤ 24 characters, 48 bytes;
    /// stored lowercase), e.g. poison, energy, rad, speed, ring (the Ring's temptation);
    /// at most 12 at once. A change that leaves the count as it was is refused.
    PlayerCounter {
        name: String,
        delta: i32,
    },
    /// Commander damage you TOOK from from_seat's commander; record the life loss with life
    /// too.
    CommanderDamage {
        from_seat: SeatId,
        delta: i32,
    },
    /// Become the monarch / take the initiative (held true, from whoever has it) or give it
    /// up (false, only if yours). Only recorded: do the monarch's draw or the venture yourself.
    SetDesignation {
        designation: PlayDesignation,
        held: bool,
    },
    /// Your own seat's flag: citys_blessing (Ascend), kept for the game once on.
    SetSeatFlag {
        flag: PlaySeatFlag,
        on: bool,
    },
    /// value omitted clears it.
    SetDayNight {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "PlayDayNight")]
        value: Option<PlayDayNight>,
    },
    /// End your turn: the next seat still in the game becomes active.
    PassTurn {},
    /// Move the turn's phase pointer (shared, enforces nothing).
    SetPhase {
        phase: PlayPhase,
    },
    /// Roll count dice (1–20, default 1) with sides 2–1000.
    Roll {
        sides: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "u32")]
        count: Option<u32>,
    },
    FlipCoin {},
    /// The table picks count (1–20; more than your hand = all of it) cards at random from
    /// YOUR hand — every card equally, revealed, shown or not — and discards, exiles or
    /// reveals them (they stay in hand, revealed as by reveal_hand). A card leaving your hand
    /// stops being revealed or shown. reveal is refused if every hand card is already
    /// revealed. The log names the picks.
    RandomFromHand {
        count: u32,
        outcome: PlayRandomHandOutcome,
    },
    /// The table picks one card at random from seat's (any seat's) graveyard or exile and
    /// names it in the log. Only face-up cards: never a face-down exiled card, not even one
    /// you may look at (naming one in cards is refused). cards (≤ 100 ids in that zone)
    /// limits the pick, e.g. to the creatures. Nothing moves: its owner moves it with
    /// move_card.
    RandomCard {
        seat: SeatId,
        zone: PlayPileZone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Vec<CardId>")]
        cards: Option<Vec<CardId>>,
    },
    /// The table picks a seat still in the game (opponent: never yours) and logs it; it does
    /// not pass the turn.
    RandomPlayer {
        #[serde(default)]
        opponent: bool,
    },
    /// A line in the log.
    Chat {
        text: String,
    },
    /// Look at your top n, in `peek` (to you alone).
    LookTop {
        n: u32,
    },
    /// Look through your library, in `peek` (to you alone).
    SearchLibrary {},
    /// You are out of the game (the last seat standing wins).
    Concede {},
    /// Move 1–400 distinct cards you control (none from a library) to one zone in ONE move,
    /// all or nothing; battlefield arrivals enter front face up. face_down: all onto the
    /// battlefield face down, or with zone exile into
    /// exile face down with only you allowed to look. Into the library, graveyard, exile or
    /// command zone the list is the final top-to-bottom order: top (default) puts the first on
    /// top, bottom the last at the very bottom, from_top n the first n-th from the top.
    MoveCards {
        cards: Vec<CardId>,
        zone: PlayZone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "PlayPlacement")]
        placement: Option<PlayPlacement>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "bool")]
        face_down: Option<bool>,
    },
    /// Tap or untap 1–400 distinct permanents of yours as one move, all or nothing.
    TapCards {
        cards: Vec<CardId>,
        tapped: bool,
    },
    /// Add delta to a named counter on 1–400 distinct cards as one move, each one counter
    /// takes. A card counter would refuse refuses the whole move; one the step would not
    /// change (removing one it lacks) is skipped, and the move is refused only when none
    /// would change. A new name on a card already at 12 counters refuses the whole move.
    CounterCards {
        cards: Vec<CardId>,
        name: String,
        delta: i32,
    },
    /// Shuffle your hand into your library and draw n (0–30; omitted = the hand's size) — a
    /// wheel, not a mulligan.
    RedrawHand {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "u32")]
        n: Option<u32>,
    },
}

fn one() -> u32 {
    1
}

impl From<PlayAction> for Action {
    fn from(action: PlayAction) -> Self {
        match action {
            PlayAction::Draw { n } => Action::Draw { n },
            PlayAction::Shuffle {} => Action::Shuffle,
            PlayAction::Mulligan { hand_size } => Action::Mulligan { hand_size },
            PlayAction::MoveCard {
                card,
                zone,
                placement,
                x,
                y,
                face_down,
                face,
            } => Action::MoveCard {
                card,
                zone: zone.into(),
                placement: placement.map(Into::into),
                x,
                y,
                face_down,
                face,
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
            PlayAction::MoveFromLibrary {
                n,
                zone,
                from,
                face_down,
            } => Action::MoveFromLibrary {
                n,
                zone: zone.into(),
                from: from.map(Into::into),
                face_down,
            },
            PlayAction::RevealTop { n } => Action::RevealTop { n },
            PlayAction::KeepTopRevealed { on } => Action::KeepTopRevealed { on },
            PlayAction::Tap { card, tapped } => Action::Tap { card, tapped },
            PlayAction::UntapAll {} => Action::UntapAll,
            PlayAction::ToggleFace { card } => Action::ToggleFace { card },
            PlayAction::SetFaceDown { card, face_down } => Action::SetFaceDown { card, face_down },
            PlayAction::LetLook { card, seat } => Action::LetLook { card, seat },
            PlayAction::Counter { card, name, delta } => Action::Counter { card, name, delta },
            PlayAction::CommanderCast { card, delta } => Action::CommanderCast { card, delta },
            PlayAction::Reveal { card, revealed } => Action::Reveal { card, revealed },
            PlayAction::RevealHand { revealed } => Action::RevealHand { revealed },
            PlayAction::ShowHand { seat, cards, shown } => Action::ShowHand { seat, cards, shown },
            PlayAction::Attach { card, to } => Action::Attach { card, to },
            PlayAction::TakeControl { card, x, y } => Action::TakeControl { card, x, y },
            PlayAction::GiveControl { card, to } => Action::GiveControl { card, to },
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
            PlayAction::PassTurn {} => Action::PassTurn,
            PlayAction::SetPhase { phase } => Action::SetPhase {
                phase: phase.into(),
            },
            PlayAction::Roll { sides, count } => Action::Roll { sides, count },
            PlayAction::FlipCoin {} => Action::FlipCoin,
            PlayAction::RandomFromHand { count, outcome } => Action::RandomFromHand {
                count,
                outcome: outcome.into(),
            },
            PlayAction::RandomCard { seat, zone, cards } => Action::RandomCard {
                seat,
                zone: zone.into(),
                cards,
            },
            PlayAction::RandomPlayer { opponent } => Action::RandomPlayer { opponent },
            PlayAction::Chat { text } => Action::Chat { text },
            PlayAction::LookTop { n } => Action::LookTop { n },
            PlayAction::SearchLibrary {} => Action::SearchLibrary,
            PlayAction::Concede {} => Action::Concede,
            PlayAction::MoveCards {
                cards,
                zone,
                placement,
                face_down,
            } => Action::MoveCards {
                cards,
                zone: zone.into(),
                placement: placement.map(Into::into),
                face_down,
            },
            PlayAction::TapCards { cards, tapped } => Action::TapCards { cards, tapped },
            PlayAction::CounterCards { cards, name, delta } => {
                Action::CounterCards { cards, name, delta }
            }
            PlayAction::RedrawHand { n } => Action::RedrawHand { n },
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
        | Action::MoveFromLibrary { .. }
        | Action::RevealTop { .. }
        | Action::KeepTopRevealed { .. }
        | Action::Tap { .. }
        | Action::UntapAll
        | Action::ToggleFace { .. }
        | Action::SetFaceDown { .. }
        | Action::LetLook { .. }
        | Action::Counter { .. }
        | Action::CommanderCast { .. }
        | Action::Reveal { .. }
        | Action::RevealHand { .. }
        | Action::ShowHand { .. }
        | Action::Attach { .. }
        | Action::TakeControl { .. }
        | Action::GiveControl { .. }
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
        | Action::RandomFromHand { .. }
        | Action::RandomCard { .. }
        | Action::RandomPlayer { .. }
        | Action::Chat { .. }
        | Action::LookTop { .. }
        | Action::SearchLibrary
        | Action::Concede
        | Action::MoveCards { .. }
        | Action::TapCards { .. }
        | Action::CounterCards { .. }
        | Action::RedrawHand { .. } => true,
        // The host's (an assistant seat never is), and a screen-only drag.
        Action::SetActive { .. } | Action::EndGame { .. } | Action::SetPosition { .. } => false,
    }
}

/// The most moves one `play_action` call may make (`actions`) — far more than one cast or one
/// turn's start needs. It bounds **one call**; the **rate** is bounded by the assistant seat's
/// own move meter, the socket's bucket (20 moves a second, bursts of 40; `bucket.rs`), charged
/// per move for the whole call before any is applied — so batching saves round trips, never
/// rate, and twenty is one second of that meter.
pub const MAX_BATCH_ACTIONS: usize = 20;

/// The answer when the seat's move meter can't cover a call's moves (nothing was applied).
const TOO_FAST: &str = "too many moves at once at this table — nothing was changed; wait a \
     second and send them again";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct PlayActionInput {
    /// Invite code of a table you joined.
    pub room_code: String,
    /// One move. Give this or `actions`.
    #[serde(default)]
    #[schemars(with = "PlayAction")]
    pub action: Option<PlayAction>,
    /// Several moves, in order. Give this or `action`.
    #[serde(default)]
    #[schemars(with = "Vec<PlayAction>", length(min = 1, max = 20))]
    pub actions: Option<Vec<PlayAction>>,
    // Described once, on `PlayDetail`.
    #[serde(default)]
    #[schemars(with = "PlayDetail")]
    pub detail: Option<PlayDetail>,
    /// The newest log id you have seen: the answer's log (up to 5 lines, +1 per further move
    /// of a batch) is then only the lines after it; `omitted` counts any left out.
    #[serde(default)]
    #[schemars(with = "u32")]
    pub after_log_id: Option<u32>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// Where an `actions` batch stopped: the engine refused the move at `index`, so that move and
/// every one after it were **not** made; the ones before it were (and are in the answer).
#[derive(Debug, Serialize)]
pub struct BatchRefusal {
    /// The refused move's 0-based position in `actions`.
    pub index: usize,
    /// Why, as a single move's refusal says it: the table's message and its code.
    pub error: String,
}

/// The table after the moves (whole or in brief), and for look_top / search_library the peek.
/// For the `actions` form only — so a single move's answer stays as small as it was — how
/// many moves were made, and where the batch stopped if it did.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PlayActionOutput {
    Table {
        /// The table after your moves, as your seat sees it (with the newest log lines).
        table: PlayTable,
        /// Only for look_top / search_library: the library cards shown to you alone.
        #[serde(skip_serializing_if = "Option::is_none")]
        peek: Option<PlayPeek>,
        /// `actions` only: how many of the moves were made.
        #[serde(skip_serializing_if = "Option::is_none")]
        applied: Option<usize>,
        /// `actions` only, when it stopped early: the move that was refused, and why.
        #[serde(skip_serializing_if = "Option::is_none")]
        refused: Option<BatchRefusal>,
    },
    Summary {
        /// The table in brief after your moves, with the cards they changed (net).
        summary: PlayTableSummary,
        #[serde(skip_serializing_if = "Option::is_none")]
        peek: Option<PlayPeek>,
        #[serde(skip_serializing_if = "Option::is_none")]
        applied: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        refused: Option<BatchRefusal>,
    },
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Make moves at your own assistant seat once the host has started the game. `action` is \
             one move, by its `type`. `actions` makes several moves (up to {MAX_BATCH_ACTIONS}) in \
             one call, in order, stopping at the first one the table refuses: the moves before it \
             stay made, `applied` counts them and `refused` gives its index and why (if the first \
             is refused the call is an error and nothing changed); look_top / search_library only \
             as the last. Batch whatever you would do in a row: to start your turn, untap_all, \
             draw 1 and set_phase main1; to cast a spell, tap the lands that pay for it and \
             move_card it, in one call. The table draws every random result (dice, coin, random \
             picks) and logs it — never decide one yourself; you learn it from the answer, so a \
             move that depends on it goes in your next call. Each move logs its own line the whole \
             table sees (\"Assistant tapped Mountain\"), so a chat — in the same call — is for \
             what the log can't say (targets, choices, reasons), not a restatement. You act only \
             for your own seat: cards you control (and a face-down card in exile whose visible_to \
             is you), your own life and counters. The table enforces ownership, not the rules of \
             Magic — play by the rules honestly yourself. Answers the table as your seat now sees \
             it, plus a `peek` only you see after look_top / search_library. With detail \
             \"summary\" it answers the table in brief plus `changed_cards` (each card your moves \
             changed that you may see, as it is now: after a draw, the cards you drew) and \
             `removed_card_ids` (cards now out of your sight or off the table, and the old id of a \
             card given a new one): use it for your moves, and get_play_table when you need the \
             whole board. A card gets a new id on a shuffle, mulligan or redraw_hand (library and \
             hand), on bottom_random, going face down out of a library (one on your revealed \
             library_top keeps its id), an unrevealed hand or your sideboard, and when a face-down card returns to a hand, library or sideboard: read \
             the new id from the answer; a later move in the same batch naming the old id is \
             refused as an unknown card, so end the batch there. Pass after_log_id on your moves \
             too, or chat between them can go unseen. {PLAY_CARVE_OUT}"
        ),
        input_schema::<PlayActionInput>(),
    )
    .with_title("Make a move at a play table")
    .with_annotations(write("Make a move at a play table", true))
}

/// The moves a call asks for, checked before anything is applied: exactly one of `action` and
/// `actions`, a batch of 1–[`MAX_BATCH_ACTIONS`] with a peek (look_top / search_library) only
/// last — what follows a peek depends on what it shows, and an answer carries one peek under
/// one byte cap — and every move one an assistant seat is offered. Answers the engine's moves
/// and whether this is the batch form.
fn requested_moves(
    action: Option<PlayAction>,
    actions: Option<Vec<PlayAction>>,
) -> Result<(Vec<Action>, bool), ToolFailure> {
    let (moves, batch) = match (action, actions) {
        (Some(action), None) => (vec![action], false),
        (None, Some(actions)) => (actions, true),
        (Some(_), Some(_)) => {
            return Err(ToolFailure::new(
                "give either `action` (one move) or `actions` (several), not both — nothing \
                 was changed",
            ));
        }
        (None, None) => {
            return Err(ToolFailure::new(
                "give `action` (one move) or `actions` (several) — nothing was changed",
            ));
        }
    };
    if moves.is_empty() || moves.len() > MAX_BATCH_ACTIONS {
        return Err(ToolFailure::new(format!(
            "`actions` takes 1 to {MAX_BATCH_ACTIONS} moves — nothing was changed"
        )));
    }
    let last = moves.len() - 1;
    if moves[..last]
        .iter()
        .any(|m| matches!(m, PlayAction::LookTop { .. } | PlayAction::SearchLibrary {}))
    {
        return Err(ToolFailure::new(
            "look_top and search_library can only be the last move of `actions` (what you do \
             next depends on what they show) — nothing was changed",
        ));
    }
    let moves: Vec<Action> = moves.into_iter().map(Action::from).collect();
    // Unreachable through the mirror, and kept so: the one gate between an assistant and the
    // engine's host-only verbs is this predicate, not the absence of a variant alone.
    if !moves.iter().all(offered) {
        return Err(ToolFailure::new(
            "that move isn't available to an assistant seat",
        ));
    }
    Ok((moves, batch))
}

/// A refused move as the assistant reads it: the engine's message and its code.
fn refusal(err: &ActionError) -> String {
    format!("{} ({})", err, err.code())
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: PlayActionInput,
) -> Result<PlayActionOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (moves, is_batch) = requested_moves(input.action, input.actions)?;
    let (room, seat) = assistant_seat(ctx, &game, &input.room_code).await?;
    let live = ctx.state.play.room_for(&room);
    // One move or several, the same seam (a single move is a batch of one): one table lock,
    // each move through the sockets' own choke point in order. Nothing applied (the first
    // move refused) is the error it always was; a batch stopped later answers the table after
    // the moves it made.
    let play = &ctx.state.play;
    let applied = if is_batch {
        play.apply_batch_for_caller(&live, seat.id, moves).await
    } else {
        match moves.into_iter().next() {
            Some(action) => play
                .apply_for_caller(&live, seat.id, action)
                .await
                .map(CallerBatch::from),
            None => return Err(ToolFailure::new("give `action` (one move)")),
        }
    };
    let batch = applied.map_err(|err| match err {
        CallerError::Gone => room_not_found(),
        // A single move's refusal reads as it always has; a batch's says which move it was
        // and that the rest never ran.
        CallerError::Action(err) if is_batch => ToolFailure::new(format!(
            "the first move of `actions` was refused — nothing was changed: {}",
            refusal(&err)
        )),
        CallerError::Action(err) => ToolFailure::new(refusal(&err)),
        CallerError::TooFast => ToolFailure::new(TOO_FAST),
    })?;
    let applied = batch.patches.len();
    let (applied, refused) = if is_batch {
        (
            Some(applied),
            batch.refused.as_ref().map(|(index, err)| BatchRefusal {
                index: *index,
                error: refusal(err),
            }),
        )
    } else {
        (None, None)
    };
    // The peek first (its own cap), then the table — or the summary and the moves' changes,
    // from the seat's own patches — in what is left of the answer's budget, so the two
    // together stay within MAX_TABLE_BYTES.
    let peek = batch.peek.as_ref().map(PlayPeek::from);
    let room_left = MAX_TABLE_BYTES.saturating_sub(peek.as_ref().map_or(0, view::size_of));
    // Room for the batch's own lines: one per move made beyond the first.
    let log = LogWindow {
        entries: ACTION_LOG_ENTRIES + batch.patches.len().saturating_sub(1),
        after: input.after_log_id,
    };
    Ok(match input.detail.unwrap_or_default() {
        PlayDetail::Full => PlayActionOutput::Table {
            table: view::table_within(&batch.snapshot, log, room_left, true),
            peek,
            applied,
            refused,
        },
        PlayDetail::Summary => PlayActionOutput::Summary {
            summary: summary::move_summary(&batch.snapshot, &batch.patches, log, room_left),
            peek,
            applied,
            refused,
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
            PlayAction::Shuffle {},
            PlayAction::Mulligan { hand_size: 6 },
            PlayAction::MoveCard {
                card: 1,
                zone: PlayZone::Battlefield,
                placement: Some(PlayPlacement::Bottom),
                x: Some(0.25),
                y: Some(0.75),
                face_down: Some(true),
                face: Some(1),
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
            PlayAction::MoveLibraryCard {
                card: 7,
                zone: PlayZone::Library,
                placement: Some(PlayPlacement::FromTop(7)),
                x: Some(0.5),
                y: Some(0.5),
                face_down: Some(false),
            },
            PlayAction::MoveFromLibrary {
                n: 3,
                zone: PlayZone::Battlefield,
                from: Some(PlayLibraryEnd::Bottom),
                face_down: Some(true),
            },
            PlayAction::RevealTop { n: 3 },
            PlayAction::KeepTopRevealed { on: true },
            PlayAction::Tap {
                card: 1,
                tapped: true,
            },
            PlayAction::UntapAll {},
            PlayAction::ToggleFace { card: 1 },
            PlayAction::SetFaceDown {
                card: 1,
                face_down: true,
            },
            PlayAction::LetLook {
                card: 1,
                seat: Some(7),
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
            PlayAction::RevealHand { revealed: true },
            PlayAction::ShowHand {
                seat: 7,
                cards: Some(vec![1, 2]),
                shown: true,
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
            PlayAction::GiveControl { card: 1, to: 7 },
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
            PlayAction::PassTurn {},
            PlayAction::SetPhase {
                phase: PlayPhase::Combat,
            },
            PlayAction::Roll {
                sides: 20,
                count: Some(3),
            },
            PlayAction::FlipCoin {},
            PlayAction::RandomFromHand {
                count: 2,
                outcome: PlayRandomHandOutcome::Discard,
            },
            PlayAction::RandomCard {
                seat: 7,
                zone: PlayPileZone::Graveyard,
                cards: Some(vec![1, 2]),
            },
            PlayAction::RandomPlayer { opponent: true },
            PlayAction::Chat {
                text: "hi".to_string(),
            },
            PlayAction::LookTop { n: 3 },
            PlayAction::SearchLibrary {},
            PlayAction::Concede {},
            PlayAction::MoveCards {
                cards: vec![1, 2],
                zone: PlayZone::Graveyard,
                placement: Some(PlayPlacement::Bottom),
                face_down: Some(false),
            },
            PlayAction::TapCards {
                cards: vec![1, 2],
                tapped: true,
            },
            PlayAction::CounterCards {
                cards: vec![1, 2],
                name: "+1/+1".to_string(),
                delta: 1,
            },
            PlayAction::RedrawHand { n: Some(7) },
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
        // …the samples cover every mirror variant (46, the four many-card actions
        // `move_cards` / `tap_cards` / `counter_cards` / `redraw_hand` included), and the three
        // left out are not offered.
        assert_eq!(offered_tags.len(), 46);
        // The placement's `from_top` form is in the schema too.
        assert!(text.contains("from_top"), "{text}");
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

    /// The engine's own tag for an action. Exhaustive on purpose — no wildcard — so a new
    /// `Action` variant fails to compile here too; each string is checked against serde below.
    fn engine_tag(action: &Action) -> &'static str {
        match action {
            Action::Draw { .. } => "draw",
            Action::Shuffle => "shuffle",
            Action::Mulligan { .. } => "mulligan",
            Action::MoveCard { .. } => "move_card",
            Action::MoveLibraryCard { .. } => "move_library_card",
            Action::ReorderTop { .. } => "reorder_top",
            Action::BottomRandom { .. } => "bottom_random",
            Action::MoveFromLibrary { .. } => "move_from_library",
            Action::RevealTop { .. } => "reveal_top",
            Action::KeepTopRevealed { .. } => "keep_top_revealed",
            Action::SetPosition { .. } => "set_position",
            Action::Tap { .. } => "tap",
            Action::UntapAll => "untap_all",
            Action::ToggleFace { .. } => "toggle_face",
            Action::SetFaceDown { .. } => "set_face_down",
            Action::LetLook { .. } => "let_look",
            Action::Counter { .. } => "counter",
            Action::CommanderCast { .. } => "commander_cast",
            Action::Reveal { .. } => "reveal",
            Action::RevealHand { .. } => "reveal_hand",
            Action::ShowHand { .. } => "show_hand",
            Action::Attach { .. } => "attach",
            Action::TakeControl { .. } => "take_control",
            Action::GiveControl { .. } => "give_control",
            Action::CreateToken { .. } => "create_token",
            Action::CloneCard { .. } => "clone_card",
            Action::Life { .. } => "life",
            Action::PlayerCounter { .. } => "player_counter",
            Action::CommanderDamage { .. } => "commander_damage",
            Action::SetDesignation { .. } => "set_designation",
            Action::SetSeatFlag { .. } => "set_seat_flag",
            Action::SetDayNight { .. } => "set_day_night",
            Action::PassTurn => "pass_turn",
            Action::SetPhase { .. } => "set_phase",
            Action::SetActive { .. } => "set_active",
            Action::Roll { .. } => "roll",
            Action::FlipCoin => "flip_coin",
            Action::RandomFromHand { .. } => "random_from_hand",
            Action::RandomCard { .. } => "random_card",
            Action::RandomPlayer { .. } => "random_player",
            Action::Chat { .. } => "chat",
            Action::LookTop { .. } => "look_top",
            Action::SearchLibrary => "search_library",
            Action::Concede => "concede",
            Action::EndGame { .. } => "end_game",
            Action::MoveCards { .. } => "move_cards",
            Action::TapCards { .. } => "tap_cards",
            Action::CounterCards { .. } => "counter_cards",
            Action::RedrawHand { .. } => "redraw_hand",
        }
    }

    #[test]
    fn every_offered_engine_action_has_a_twin_in_the_mirror() {
        use std::collections::BTreeSet;
        // One of every engine action: the mirror's samples plus the three never offered.
        let mut engine: Vec<Action> = every_offered_move().into_iter().map(Action::from).collect();
        engine.extend([
            Action::SetActive { seat: 1 },
            Action::EndGame { winner: None },
            Action::SetPosition {
                card: 1,
                x: 0.5,
                y: 0.5,
            },
        ]);
        for action in &engine {
            assert_eq!(
                engine_tag(action),
                tag(&serde_json::to_value(action).unwrap()),
                "{action:?}"
            );
        }
        // Every engine tag, read off the engine's own derived declaration (not a list kept by
        // hand): an engine action with no sample above — an offered one nobody mirrored — is
        // missing from `engine` and fails here.
        let decl = <Action as ts_rs::TS>::decl(&ts_rs::Config::new());
        let declared: BTreeSet<String> = decl
            .split("\"type\": \"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .map(str::to_string)
            .collect();
        let sampled: BTreeSet<String> = engine.iter().map(|a| engine_tag(a).to_string()).collect();
        assert_eq!(sampled, declared);
        // The offered ones are exactly the mirror's, each read as a `PlayAction`.
        let offered_tags: BTreeSet<String> = engine
            .iter()
            .filter(|a| offered(a))
            .map(|a| engine_tag(a).to_string())
            .collect();
        let mirrored: BTreeSet<String> = every_offered_move()
            .iter()
            .map(|m| tag(&serde_json::to_value(m).unwrap()))
            .collect();
        assert_eq!(offered_tags, mirrored);
        for action in engine.iter().filter(|a| offered(a)) {
            let json = serde_json::to_value(action).unwrap();
            serde_json::from_value::<PlayAction>(json.clone())
                .unwrap_or_else(|e| panic!("{json}: {e}"));
        }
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
            Action::MoveCard { x, y, face, .. } => assert_eq!((x, y, face), (None, None, None)),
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

    /// The schema object of the variant whose `type` is `tag` (any depth, `const` or `enum`).
    fn variant_schema<'a>(
        value: &'a serde_json::Value,
        tag: &str,
    ) -> Option<&'a serde_json::Map<String, serde_json::Value>> {
        match value {
            serde_json::Value::Object(map) => {
                let ty = map.get("properties").and_then(|p| p.get("type"));
                let names_tag = ty.is_some_and(|t| {
                    t.get("const").and_then(|c| c.as_str()) == Some(tag)
                        || t.get("enum")
                            .and_then(|e| e.as_array())
                            .is_some_and(|e| e.len() == 1 && e[0].as_str() == Some(tag))
                });
                if names_tag {
                    return Some(map);
                }
                map.values().find_map(|v| variant_schema(v, tag))
            }
            serde_json::Value::Array(items) => items.iter().find_map(|v| variant_schema(v, tag)),
            _ => None,
        }
    }

    #[test]
    fn show_hand_without_cards_is_the_whole_hand() {
        let parsed: PlayAction = serde_json::from_value(
            serde_json::json!({ "type": "show_hand", "seat": 7, "shown": true }),
        )
        .unwrap();
        assert_eq!(
            Action::from(parsed),
            Action::ShowHand {
                seat: 7,
                cards: None,
                shown: true
            }
        );
        // …and the schema lets the assistant leave `cards` out.
        let schema = serde_json::Value::Object((*input_schema::<PlayActionInput>()).clone());
        let variant = variant_schema(&schema, "show_hand").expect("show_hand in the schema");
        assert!(
            variant
                .get("properties")
                .is_some_and(|p| p.get("cards").is_some()),
            "{variant:?}"
        );
        let required: Vec<&str> = variant
            .get("required")
            .and_then(|r| r.as_array())
            .map(|r| r.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        assert!(
            required.contains(&"seat") && required.contains(&"shown"),
            "{required:?}"
        );
        assert!(!required.contains(&"cards"), "{required:?}");
    }

    #[test]
    fn the_random_moves_read_their_omitted_fields_as_the_engine_does() {
        // A roll without count is one die; a random_card without cards is the whole zone; a
        // random_player without opponent may pick anyone — the same defaults as the socket's.
        let parsed: PlayAction =
            serde_json::from_value(serde_json::json!({ "type": "roll", "sides": 6 })).unwrap();
        assert_eq!(
            Action::from(parsed),
            Action::Roll {
                sides: 6,
                count: None
            }
        );
        let parsed: PlayAction = serde_json::from_value(
            serde_json::json!({ "type": "random_card", "seat": 3, "zone": "exile" }),
        )
        .unwrap();
        assert_eq!(
            Action::from(parsed),
            Action::RandomCard {
                seat: 3,
                zone: Zone::Exile,
                cards: None
            }
        );
        let parsed: PlayAction =
            serde_json::from_value(serde_json::json!({ "type": "random_player" })).unwrap();
        assert_eq!(
            Action::from(parsed),
            Action::RandomPlayer { opponent: false }
        );
        // Only the two public piles are offered for a random card.
        for zone in ["library", "hand", "battlefield", "command", "sideboard"] {
            let refused = serde_json::from_value::<PlayAction>(
                serde_json::json!({ "type": "random_card", "seat": 3, "zone": zone }),
            );
            assert!(refused.is_err(), "{zone}");
        }
        for outcome in ["discard", "exile", "reveal"] {
            let parsed: PlayAction = serde_json::from_value(
                serde_json::json!({ "type": "random_from_hand", "count": 1, "outcome": outcome }),
            )
            .unwrap();
            let engine = serde_json::to_value(Action::from(parsed)).unwrap();
            assert_eq!(engine["outcome"], outcome);
        }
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
            "never a face-down exiled card",
            "ring",
            "at most 12",
            "exile",
            "commander tax",
            "citys_blessing",
            // The many-card moves say what the engine does: counter_cards skips a no-op card,
            // move_cards exiles face down too.
            "is skipped",
            "exile face down with only you allowed to look",
            // The engine's caps: per-card counter names, a seat's live tokens.
            "12 different counters",
            "refuses the whole move",
            "at most 400 tokens",
            "your 400 tokens",
            "turns silently",
        ] {
            assert!(text.contains(needle), "{needle}: {text}");
        }
        // The re-mint rules live in the tool description, beside `removed_card_ids`: a shown
        // top keeps its id going face down off the library.
        let description = tool().description.unwrap_or_default();
        assert!(description.contains("keeps its id"), "{description}");
        // The numbers those descriptions spell out are the engine's.
        assert_eq!(crate::play::types::MAX_CARD_COUNTERS, 12);
        assert_eq!(crate::play::types::MAX_COUNTER_NAME, 24);
        assert_eq!(crate::play::types::MAX_PLAYER_COUNTER_NAME_BYTES, 48);
        assert_eq!(crate::play::engine::MAX_SEAT_TOKENS, 400);
    }

    #[test]
    fn every_engine_zone_is_a_zone_the_mirror_takes() {
        // Exhaustive on purpose: a new engine zone fails to compile here until it is mirrored.
        let every = |zone: Zone| match zone {
            Zone::Library
            | Zone::Hand
            | Zone::Battlefield
            | Zone::Graveyard
            | Zone::Exile
            | Zone::Command
            | Zone::Sideboard => zone,
        };
        for zone in [
            Zone::Library,
            Zone::Hand,
            Zone::Battlefield,
            Zone::Graveyard,
            Zone::Exile,
            Zone::Command,
            Zone::Sideboard,
        ] {
            let mirrored: PlayZone =
                serde_json::from_value(serde_json::to_value(every(zone)).unwrap())
                    .expect("the mirror reads every engine zone");
            assert_eq!(Zone::from(mirrored), zone);
        }
        let text =
            serde_json::Value::Object((*input_schema::<PlayActionInput>()).clone()).to_string();
        assert!(text.contains("\"sideboard\""), "{text}");
    }

    #[test]
    fn the_actions_batch_carries_the_engines_many_card_actions() {
        // Two different batches: `actions` is several engine actions in a row (each its own
        // version and log line); `move_cards` / `tap_cards` / `counter_cards` are each ONE
        // engine action over many cards — and any of them may be a step of `actions`.
        let input: PlayActionInput = serde_json::from_value(serde_json::json!({
            "room_code": "ABCD",
            "actions": [
                { "type": "tap_cards", "cards": [1, 2], "tapped": true },
                { "type": "move_cards", "cards": [3, 4], "zone": "graveyard",
                  "placement": { "from_top": 2 } },
                { "type": "counter_cards", "cards": [5], "name": "+1/+1", "delta": 1 },
                { "type": "redraw_hand" },
            ],
        }))
        .unwrap();
        let (moves, batch) = requested_moves(input.action, input.actions).unwrap();
        assert!(batch);
        assert_eq!(
            moves,
            vec![
                Action::TapCards {
                    cards: vec![1, 2],
                    tapped: true
                },
                Action::MoveCards {
                    cards: vec![3, 4],
                    zone: Zone::Graveyard,
                    placement: Some(Placement::FromTop(2)),
                    face_down: None,
                },
                Action::CounterCards {
                    cards: vec![5],
                    name: "+1/+1".to_string(),
                    delta: 1
                },
                Action::RedrawHand { n: None },
            ]
        );
    }

    #[test]
    fn a_batch_takes_the_sideboard_zone_too() {
        // `actions`' items are the very `PlayAction` mirror, so its `move_card` zone enum is
        // the one with `sideboard` in it — and a batch naming it parses.
        let schema = serde_json::Value::Object((*input_schema::<PlayActionInput>()).clone());
        let items = schema["properties"]["actions"]["items"].to_string();
        assert!(items.contains("PlayAction"), "{items}");
        let defs = schema
            .get("$defs")
            .or_else(|| schema.get("definitions"))
            .expect("shared definitions");
        let zones = defs["PlayZone"].to_string();
        assert!(zones.contains("\"sideboard\""), "{zones}");
        let input: PlayActionInput = serde_json::from_value(serde_json::json!({
            "room_code": "ABCD",
            "actions": [
                { "type": "move_card", "card": 1, "zone": "sideboard" },
                { "type": "move_card", "card": 2, "zone": "hand" },
            ],
        }))
        .unwrap();
        let (moves, batch) = requested_moves(input.action, input.actions).unwrap();
        assert!(batch);
        assert!(matches!(
            &moves[0],
            Action::MoveCard {
                card: 1,
                zone: Zone::Sideboard,
                ..
            }
        ));
    }

    #[test]
    fn the_schema_tells_the_assistant_to_omit_positions() {
        let text =
            serde_json::Value::Object((*input_schema::<PlayActionInput>()).clone()).to_string();
        assert!(text.contains("Omit x and y"), "{text}");
        assert!(text.contains("row for its type"), "{text}");
        assert!(text.contains("both or neither"), "{text}");
    }

    fn refused(action: Option<PlayAction>, actions: Option<Vec<PlayAction>>) -> String {
        match requested_moves(action, actions) {
            Err(ToolFailure(message)) => message,
            Ok(moves) => panic!("accepted {moves:?}"),
        }
    }

    #[test]
    fn a_call_names_its_moves_one_way_within_the_cap_with_a_peek_only_last() {
        let draw = || PlayAction::Draw { n: 1 };
        // One move, or a batch: the batch form is flagged so only it answers `applied`.
        let (moves, batch) = requested_moves(Some(draw()), None).unwrap();
        assert_eq!((moves.len(), batch), (1, false));
        let (moves, batch) =
            requested_moves(None, Some(vec![draw(), PlayAction::UntapAll {}])).unwrap();
        assert_eq!((moves.len(), batch), (2, true));
        // Both, neither, none, too many: refused before anything is applied.
        assert!(refused(Some(draw()), Some(vec![draw()])).contains("not both"));
        assert!(refused(None, None).contains("give `action`"));
        assert!(refused(None, Some(Vec::new())).contains("1 to 20"));
        let full = vec![PlayAction::Shuffle {}; MAX_BATCH_ACTIONS];
        assert!(requested_moves(None, Some(full.clone())).is_ok());
        let mut over = full;
        over.push(PlayAction::Shuffle {});
        assert!(refused(None, Some(over)).contains("1 to 20"));
        // A peek may end a batch, never sit inside one.
        assert!(requested_moves(None, Some(vec![draw(), PlayAction::LookTop { n: 2 }])).is_ok());
        for peek in [PlayAction::LookTop { n: 2 }, PlayAction::SearchLibrary {}] {
            let message = refused(None, Some(vec![peek, draw()]));
            assert!(message.contains("only be the last move"), "{message}");
            assert!(message.contains("nothing was changed"), "{message}");
        }
    }

    #[test]
    fn a_move_with_a_key_it_does_not_take_is_refused_not_made_another_way() {
        // An optional field's absence means a different move, so a misspelled one must never
        // be dropped: each of these would otherwise be a logged, broadcast, non-undoable move
        // other than the one asked for (the whole hand shown, an exile face up, a look to
        // nobody, day/night cleared, a pick from the whole zone).
        for (stray, misspelled) in [
            (
                serde_json::json!({ "type": "show_hand", "seat": 1, "card_ids": [42], "shown": true }),
                "card_ids",
            ),
            (
                serde_json::json!({ "type": "move_card", "card": 5, "zone": "exile", "facedown": true }),
                "facedown",
            ),
            (
                serde_json::json!({ "type": "let_look", "card": 9, "to": 1 }),
                "to",
            ),
            (
                serde_json::json!({ "type": "set_day_night", "day_night": "night" }),
                "day_night",
            ),
            (
                serde_json::json!({ "type": "random_card", "seat": 1, "zone": "graveyard", "card": [3] }),
                "card",
            ),
            (
                serde_json::json!({ "type": "move_cards", "cards": [1], "zone": "exile", "facedown": true }),
                "facedown",
            ),
            // A move without fields takes no stray key either.
            (
                serde_json::json!({ "type": "untap_all", "oops": 1 }),
                "oops",
            ),
            (serde_json::json!({ "type": "concede", "seat": 2 }), "seat"),
        ] {
            let err = serde_json::from_value::<PlayAction>(stray.clone())
                .expect_err(&stray.to_string())
                .to_string();
            assert!(err.contains(&format!("`{misspelled}`")), "{stray}: {err}");
        }
        // The placement's object form takes its one key only.
        let stray = serde_json::json!({ "type": "move_card", "card": 5, "zone": "library",
            "placement": { "from_top": 2, "face_down": true } });
        assert!(serde_json::from_value::<PlayAction>(stray).is_err());
        // A stray key in any move of a batch refuses the whole call's arguments — they are
        // read before anything is applied.
        let batch = serde_json::json!({ "room_code": "ABCD", "actions": [
            { "type": "untap_all" },
            { "type": "move_card", "card": 5, "zone": "exile", "facedown": true },
        ] });
        assert!(serde_json::from_value::<PlayActionInput>(batch).is_err());
        // `null` for an optional field is still absent, and every move without fields parses
        // bare.
        let parsed: PlayAction = serde_json::from_value(
            serde_json::json!({ "type": "show_hand", "seat": 1, "cards": null, "shown": true }),
        )
        .unwrap();
        assert_eq!(
            Action::from(parsed),
            Action::ShowHand {
                seat: 1,
                cards: None,
                shown: true
            }
        );
        for bare in [
            "shuffle",
            "untap_all",
            "pass_turn",
            "flip_coin",
            "search_library",
            "concede",
            "random_player",
            "redraw_hand",
            "set_day_night",
        ] {
            serde_json::from_value::<PlayAction>(serde_json::json!({ "type": bare }))
                .unwrap_or_else(|e| panic!("{bare}: {e}"));
        }
    }

    #[test]
    fn the_schema_closes_every_move_to_the_keys_it_shows() {
        // The advertised schema says what serde enforces: no move takes a key it doesn't list.
        let schema = serde_json::Value::Object((*input_schema::<PlayActionInput>()).clone());
        for mirrored in every_offered_move() {
            let tag = tag(&serde_json::to_value(&mirrored).unwrap());
            let variant = variant_schema(&schema, &tag).expect("in the schema");
            assert_eq!(
                variant.get("additionalProperties"),
                Some(&serde_json::Value::Bool(false)),
                "{tag}: {variant:?}"
            );
        }
    }

    #[test]
    fn the_schema_offers_one_move_or_a_capped_batch() {
        let schema = serde_json::Value::Object((*input_schema::<PlayActionInput>()).clone());
        let properties = schema["properties"].as_object().unwrap();
        assert!(properties.contains_key("action") && properties.contains_key("actions"));
        let required: Vec<&str> = schema["required"]
            .as_array()
            .map(|r| r.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        assert_eq!(required, ["room_code"], "neither form is required alone");
        assert_eq!(properties["actions"]["maxItems"], MAX_BATCH_ACTIONS);
        assert_eq!(properties["actions"]["minItems"], 1);
        // The batch's items are the very same mirror as the single move.
        let actions = properties["actions"]["items"].to_string();
        let action = properties["action"].to_string();
        assert!(actions.contains("PlayAction"), "{actions}");
        assert!(action.contains("PlayAction"), "{action}");
    }
}
