//! The **play** engine's vocabulary: the table state the server keeps, the per-viewer views
//! it sends, and the messages that flow over the room socket. Every wire shape here is
//! ts-rs exported (`Play*` in `web/src/lib/api/generated/`) so the SPA and the server share
//! one definition — the socket has no OpenAPI, so this file *is* its contract.
//!
//! Three layers, top to bottom:
//!
//! - **State** ([`RoomState`], [`SeatState`], [`CardInstance`], [`CardDef`]) — the
//!   authoritative table, persisted whole as JSON on `play_rooms.state`. Hidden information
//!   (library order, hands, face-down cards) lives here in the clear; nothing in this layer
//!   ever reaches a client directly.
//! - **Views** ([`Snapshot`], [`Patch`], [`SeatSnapshot`], [`CardView`]) — what one viewer
//!   is allowed to see, computed by `view.rs`. A library is a count, another seat's hand is
//!   a count (plus the cards revealed to the table, or shown to this viewer's seat alone by
//!   `show_hand`), a face-down card someone else controls is an id with no `def`, and a
//!   face-down card in exile is an id with no `def` for everyone but its one `visible_to` seat.
//! - **Messages** ([`ClientMessage`], [`Action`], [`ServerMessage`]) — the socket frames.
//!
//! Ids: a [`SeatId`] is the `play_seats.id` row id (stable across restarts, and what the
//! REST side hands out); a [`CardId`] is a random `u32` unique within the room, minted by
//! the engine when a game starts or a token is made — never a catalog id, so a client
//! can't address a card it hasn't been shown. A card is **re-minted** (a fresh id, one
//! mechanism: `engine::Remint`) whenever an id the table knew could follow it somewhere it
//! must not be followed: every library randomisation (shuffle, mulligan, `bottom_random`),
//! a card going face down out of a hidden zone (a library outside its shown top, an
//! unrevealed hand, a sideboard), and a face-down card (exile or battlefield) going back into
//! a hand, library or sideboard. The old id rides `Patch::removed` only for the viewers whose
//! view could hold it; the new id never rides `removed` (a viewer that may not see the card
//! is told nothing about it).

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// A card *instance* on this table (random per room, see the module docs).
pub type CardId = u32;
/// A seat — the `play_seats.id` row id.
pub type SeatId = i32;

// ---------- Vocabularies ----------

/// Where a card is. The command zone exists in every format (it's simply empty outside
/// Commander unless a companion sits there); the stack is not modelled — a manual table
/// resolves spells by hand. The **sideboard** is the cards a seat brought that start outside
/// the game (Wishes, Lessons, "outside the game"): hidden like a hand, but never revealed —
/// its owner sees it whole, everyone else a count.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayZone"))]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    Library,
    Hand,
    Battlefield,
    Graveyard,
    Exile,
    Command,
    Sideboard,
}

impl Zone {
    pub fn as_str(self) -> &'static str {
        match self {
            Zone::Library => "library",
            Zone::Hand => "hand",
            Zone::Battlefield => "battlefield",
            Zone::Graveyard => "graveyard",
            Zone::Exile => "exile",
            Zone::Command => "command",
            Zone::Sideboard => "sideboard",
        }
    }
}

/// The turn structure the table bar walks through. Purely informational — nothing is
/// enforced by phase, it's a shared pointer to "where we are".
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayPhase"))]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Untap,
    Upkeep,
    Draw,
    Main1,
    Combat,
    Main2,
    End,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Untap => "untap",
            Phase::Upkeep => "upkeep",
            Phase::Draw => "draw",
            Phase::Main1 => "main1",
            Phase::Combat => "combat",
            Phase::Main2 => "main2",
            Phase::End => "end",
        }
    }
}

/// A room's lifecycle. Mirrors the `play_rooms.status` column (`as_str`).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayRoomStatus"))]
#[serde(rename_all = "snake_case")]
pub enum RoomStatus {
    /// Seats are joining and loading decks; no table exists yet.
    Lobby,
    /// The table is live.
    Playing,
    /// The host ended the game (or everyone but one conceded). Read-only.
    Finished,
}

impl RoomStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RoomStatus::Lobby => "lobby",
            RoomStatus::Playing => "playing",
            RoomStatus::Finished => "finished",
        }
    }

    pub fn parse(s: &str) -> Option<RoomStatus> {
        match s {
            "lobby" => Some(RoomStatus::Lobby),
            "playing" => Some(RoomStatus::Playing),
            "finished" => Some(RoomStatus::Finished),
            _ => None,
        }
    }
}

/// The format vocabulary. Stored on `play_rooms.format`; decides the default starting life
/// and whether the command zone is used when a deck is loaded.
pub const FORMAT_COMMANDER: &str = "commander";
pub const FORMAT_CONSTRUCTED: &str = "constructed";
pub const FORMATS: [&str; 2] = [FORMAT_COMMANDER, FORMAT_CONSTRUCTED];

/// Default starting life for a format (`None` for an unknown format).
pub fn default_starting_life(format: &str) -> Option<i32> {
    match format {
        FORMAT_COMMANDER => Some(40),
        FORMAT_CONSTRUCTED => Some(20),
        _ => None,
    }
}

/// **Suggested** per-player counters beyond life — what the table offers first, never a
/// vocabulary the engine enforces: a player counter's name is bounded free text (1..=
/// [`MAX_COUNTER_NAME`] chars and at most [`MAX_PLAYER_COUNTER_NAME_BYTES`] bytes once trimmed,
/// whitespace collapsed and lowercased, no control characters), so a mechanic printed next year needs no deploy. `ring` is the Ring's
/// temptation level; commander damage is its own per-source map, and the
/// monarch / the initiative / day and night / the city's blessing are [`TableState`] and
/// [`SeatFlag`], not counters.
pub const PLAYER_COUNTERS: [&str; 8] = [
    "poison",
    "energy",
    "experience",
    "rad",
    "ticket",
    "speed",
    "storm",
    "ring",
];
/// How many distinct player counters (non-zero names) one seat may hold at once.
pub const MAX_PLAYER_COUNTERS: usize = 12;
/// How many distinct counter names one card may carry at once — the player counters' bound:
/// every patch resends a changed card's whole `counters` map, and a batch can touch 400 cards
/// in one frame, so the MCP answers' worst case is pinned at this many names per card. A new
/// name past it is refused; an existing one still moves.
pub const MAX_CARD_COUNTERS: usize = MAX_PLAYER_COUNTERS;
/// The most times a commander's casts from the command zone may be recorded
/// ([`CardInstance::commander_casts`]); the tax is twice it.
pub const MAX_COMMANDER_CASTS: i32 = 99;

/// Card counter names are free text (`+1/+1`, `loyalty`, `charge`, …), bounded here.
pub const MAX_COUNTER_NAME: usize = 24;
/// A player counter's name is also at most this many UTF-8 bytes once normalised (on top of
/// [`MAX_COUNTER_NAME`] chars): it keeps the assistant summary's worst case bounded — six seats
/// × [`MAX_PLAYER_COUNTERS`] names of 24 four-byte characters would push it past its cap, and
/// the summary can only shed log lines. A new counter name on a card is held to it too.
pub const MAX_PLAYER_COUNTER_NAME_BYTES: usize = 48;
pub const MAX_CHAT: usize = 500;
pub const MAX_LOG: usize = 300;
/// How much of the log a fresh snapshot carries (the rest is history the client never had).
pub const SNAPSHOT_LOG: usize = 100;
/// Bounds on a `look_top` / `draw` / `move_from_library` / `reveal_top` request.
pub const MAX_DRAW: u32 = 30;
pub const MIN_PLAYERS: i32 = 2;
pub const MAX_PLAYERS: i32 = 6;
pub const MAX_DECK_CARDS: usize = 400;
pub const MAX_HAND_SIZE: u32 = 30;

// ---------- Card definitions ----------

/// One face of a card as the table shows it (the image itself is fetched through the
/// catalog image proxy by `card_id` + face index — see `cardImageUrl` in the SPA).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayCardFace"))]
pub struct CardFace {
    pub name: String,
    pub mana_cost: Option<String>,
    pub type_line: Option<String>,
    pub oracle_text: Option<String>,
    pub power: Option<String>,
    pub toughness: Option<String>,
    pub loyalty: Option<String>,
}

/// What a card *is*, independent of where it sits: resolved once when a deck is loaded into
/// a seat (`handlers/tools/play/decks.rs`) and copied onto every instance. Kept lean on
/// purpose — the table renders the image, and the faces carry just enough text for the
/// hover preview / accessibility label.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayCardDef"))]
pub struct CardDef {
    /// Catalog external id (`cards.external_id`), used to build the image URL. `None` for an
    /// ad-hoc token typed in at the table (rendered as a text card).
    pub card_id: Option<String>,
    /// The catalog game slug the `card_id` belongs to (`mtg`).
    pub game: String,
    /// Display name (the front face's name for a double-faced card).
    pub name: String,
    /// Front face first; a transforming / modal DFC has two. Never empty.
    pub faces: Vec<CardFace>,
    /// Whether face index 1 has its own image (true for transform/MDFC layouts) — the SPA
    /// then requests `?face=1` when `face_index == 1`; otherwise the front image is reused.
    pub back_image: bool,
    /// Whether the catalog has any image for this printing (mirrors `Card.has_image`); a
    /// card without one renders as a text card instead of requesting a 404.
    pub has_image: bool,
    /// Colour letters (`W U B R G`) of the card, for the type-sorted battlefield grouping.
    pub colors: Vec<String>,
    pub cmc: Option<f64>,
    /// Loaded from the deck's command zone (Commander/partner) — starts in the command zone.
    pub is_commander: bool,
    /// A token: ceases to exist when it leaves the battlefield.
    pub is_token: bool,
    /// Loaded from the deck's companion section: starts in the command zone in **every**
    /// format, public, and is *not* a commander (no commander damage, not in the lobby's
    /// `commanders`). Absent in a decklist stored before companions were seated.
    #[serde(default)]
    pub is_companion: bool,
    /// Loaded from the deck's sideboard: starts in the owner's hidden `sideboard` zone instead
    /// of the library. Load-time only — read off the stored decklist when the game starts and
    /// never true on a table card (so it can't tell anyone where a card came from). Absent in
    /// a decklist stored before sideboards were seated.
    #[serde(default)]
    pub is_sideboard: bool,
}

// ---------- Authoritative state ----------

/// A card instance on the table. `owner` never changes; `controller` may (gain control).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CardInstance {
    pub id: CardId,
    pub def: CardDef,
    pub owner: SeatId,
    pub controller: SeatId,
    pub zone: Zone,
    pub tapped: bool,
    pub face_down: bool,
    /// Which of `def.faces` is up (0 front, 1 back).
    pub face_index: u8,
    /// A hand card shown to the table (public while it stays in hand).
    pub revealed: bool,
    /// The seats, other than the owner, this hand card has been shown to by `show_hand` —
    /// sorted, no repeats. Per card: it never extends to a card drawn later, and it is
    /// cleared together with `revealed` the moment the card leaves the hand. Absent in a
    /// table persisted before the field existed.
    #[serde(default)]
    pub shown_to: Vec<SeatId>,
    /// `+1/+1`, `loyalty`, `charge`, … — name → count (0 removes the key).
    pub counters: BTreeMap<String, i32>,
    /// Battlefield placement as fractions (0..=1) of the controller's battlefield.
    pub x: f32,
    pub y: f32,
    /// Aura / Equipment / Fortification: the card this one is attached to (same battlefield).
    pub attached_to: Option<CardId>,
    /// Free-text P/T override for tokens typed in at the table (`3/3`).
    pub power_toughness: Option<String>,
    /// The one seat that may look at this card while it is **face down in exile** (`None` =
    /// nobody may). Meaningful only while `zone == Exile && face_down`; the engine keeps it
    /// `None` in every other state. Absent in a table persisted before the field existed.
    #[serde(default)]
    pub visible_to: Option<SeatId>,
    /// How many times this commander has been cast from the command zone (the commander tax
    /// is twice it). **Not a counter**: it belongs to the card for the whole game and survives
    /// every zone change (counters are cleared by one). Only a `def.is_commander` card ever
    /// holds a non-zero value; absent in a table persisted before it existed.
    #[serde(default)]
    pub commander_casts: i32,
}

/// One seat's table: its zones (ordered id lists; `library[0]` is the **top**), its life and
/// counters, and its commander damage taken keyed by the *source* seat.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SeatState {
    pub id: SeatId,
    pub seat_index: i32,
    pub name: String,
    pub is_host: bool,
    /// An **assistant seat** — played by the user's AI assistant over MCP rather than from a
    /// socket (`play_seats.assistant_user_id`). Shown as such; the engine treats it like any
    /// other seat. Absent in a table persisted before the flag existed.
    #[serde(default)]
    pub is_assistant: bool,
    /// Loaded before the game starts; consumed by `start_game` into `cards` + `library`.
    pub deck: Vec<CardDef>,
    pub deck_name: Option<String>,
    pub life: i32,
    /// `poison` / `energy` / `experience` → count (absent = 0).
    pub counters: BTreeMap<String, i32>,
    /// Commander damage taken, keyed by the source seat id.
    pub commander_damage: BTreeMap<SeatId, i32>,
    /// Conceded / eliminated — still at the table, greyed out.
    pub out: bool,
    /// The seat's on/off designations (the city's blessing). Kept when the seat concedes.
    #[serde(default)]
    pub flags: BTreeSet<SeatFlag>,
    /// The library cards a `look_top` / `search_library` has shown this seat, and so the
    /// only library ids it may address (`MoveLibraryCard`, `ReorderTop`, `BottomRandom`) —
    /// without it a client that guessed or remembered an id could tutor silently or probe
    /// the top. Cleared the moment the order it was shown stops holding (shuffle, mulligan,
    /// draw, a card put into the library from another zone); an id that leaves the library,
    /// is moved within it or is bottomed at random is dropped from it alone.
    /// Never leaves the server: no view carries it.
    #[serde(default)]
    pub peeked: Vec<CardId>,
    /// A one-shot `reveal_top`: the library ids this seat showed the table, top first. Only
    /// the prefix of `library` they still form is shown (`view::shown_top`, the one
    /// definition), it is cleared or trimmed by the same helpers as `peeked`, and
    /// `engine::apply` normalises it to that prefix after every action. Never on the wire
    /// directly — the views carry `SeatSnapshot::library_top`.
    #[serde(default)]
    pub revealed_top: Vec<CardId>,
    /// The standing "play with the top card of your library revealed" (Future Sight,
    /// Courser of Kruphix): while set, `view::shown_top` always includes `library[0]`,
    /// whichever card that is now. A standing rule — no shuffle, draw or move clears it.
    #[serde(default)]
    pub keeps_top_revealed: bool,
    /// Live socket count, maintained by the registry (not persisted meaningfully).
    pub connections: u32,
    pub library: Vec<CardId>,
    /// `hand[0]` is the leftmost card.
    pub hand: Vec<CardId>,
    pub battlefield: Vec<CardId>,
    /// `graveyard[0]` is the **top** (most recently put) card.
    pub graveyard: Vec<CardId>,
    pub exile: Vec<CardId>,
    pub command: Vec<CardId>,
    /// The cards that started outside the game (the deck's sideboard), in the order they were
    /// put there. Hidden: its owner sees it, everyone else a count. Absent in a table persisted
    /// before the zone existed.
    #[serde(default)]
    pub sideboard: Vec<CardId>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayTurn"))]
pub struct TurnState {
    /// 1-based; 0 before the first turn (never happens once `playing`).
    pub number: u32,
    pub active_seat: Option<SeatId>,
    pub phase: Phase,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayLogKind"))]
#[serde(rename_all = "snake_case")]
pub enum LogKind {
    /// Something a seat did (drew, tapped, moved …), phrased by the engine.
    Action,
    /// A chat line typed by a seat.
    Chat,
    /// Table events not attributed to a seat (game started, seat connected …).
    System,
    /// The outcome of something the **server** drew for a seat — a roll, a coin flip, cards
    /// at random from its hand, a card at random from a graveyard / exile, a player at
    /// random. Its own kind so every client can surface it to the whole table: nobody chose
    /// it, and nobody can dispute it. (A shuffle or `bottom_random` has no outcome to
    /// announce and stays `Action`.)
    Random,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayLogEntry"))]
pub struct LogEntry {
    /// Monotonic within the room.
    pub id: u32,
    pub at: DateTime<Utc>,
    pub kind: LogKind,
    pub seat: Option<SeatId>,
    pub text: String,
}

/// A table-wide designation one seat holds at a time (CR 724 the monarch, CR 725 the
/// initiative). Recorded only: taking one draws nothing and ventures nowhere.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayDesignation"))]
#[serde(rename_all = "snake_case")]
pub enum Designation {
    Monarch,
    Initiative,
}

/// Day or night (CR 726) — once it has become one, the game stays one or the other.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayDayNight"))]
#[serde(rename_all = "snake_case")]
pub enum DayNight {
    Day,
    Night,
}

/// An on/off designation a seat holds by itself (CR 702.131 the city's blessing). A seat
/// sets only its own.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlaySeatFlag"))]
#[serde(rename_all = "snake_case")]
pub enum SeatFlag {
    CitysBlessing,
}

/// The table-wide state no single seat owns: who is the monarch, who has the initiative,
/// and whether it is day or night. Public, carried whole by every snapshot and patch.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayTableState"))]
#[serde(default)]
pub struct TableState {
    pub monarch: Option<SeatId>,
    pub initiative: Option<SeatId>,
    pub day_night: Option<DayNight>,
}

impl TableState {
    /// The seat holding `designation`, if any.
    pub fn holder(&self, designation: Designation) -> Option<SeatId> {
        match designation {
            Designation::Monarch => self.monarch,
            Designation::Initiative => self.initiative,
        }
    }

    pub fn holder_mut(&mut self, designation: Designation) -> &mut Option<SeatId> {
        match designation {
            Designation::Monarch => &mut self.monarch,
            Designation::Initiative => &mut self.initiative,
        }
    }
}

/// The whole table. Persisted as JSON; `version` bumps by exactly one per applied action
/// (the socket's patch ordering contract).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RoomState {
    pub version: u32,
    pub status: RoomStatus,
    pub format: String,
    pub starting_life: i32,
    pub seats: Vec<SeatState>,
    pub cards: BTreeMap<CardId, CardInstance>,
    pub turn: TurnState,
    /// The monarch, the initiative, day/night. Absent in a table persisted before it existed.
    #[serde(default)]
    pub table: TableState,
    pub log: Vec<LogEntry>,
    pub next_log_id: u32,
    pub winner: Option<SeatId>,
}

// ---------- Views ----------

/// A card as one viewer sees it. `def: None` means the viewer may know the card exists (a
/// face-down permanent someone else controls, or a face-down card in exile the viewer is not
/// the `visible_to` seat of) but not what it is.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayCardView"))]
pub struct CardView {
    pub id: CardId,
    pub def: Option<CardDef>,
    pub owner: SeatId,
    pub controller: SeatId,
    pub zone: Zone,
    pub tapped: bool,
    pub face_down: bool,
    pub face_index: u8,
    pub revealed: bool,
    /// A hand card shown to particular seats (`show_hand`): its **owner** sees every seat it
    /// is shown to; any other viewer sees only its own seat id here (`[me]`, "shown to you
    /// privately") or nothing. Always empty outside a hand.
    pub shown_to: Vec<SeatId>,
    pub counters: BTreeMap<String, i32>,
    pub x: f32,
    pub y: f32,
    pub attached_to: Option<CardId>,
    pub power_toughness: Option<String>,
    /// For a face-down card in exile: the one seat that may look at it (`None` = nobody may).
    /// Sent to every viewer — *who* may look is public, *what* the card is is not. `None` in
    /// every other state.
    pub visible_to: Option<SeatId>,
    /// Times this commander was cast from the command zone (tax = 2 × it); `0` for every
    /// other card, for a face-down card someone else controls, and for a face-down card in
    /// exile to every viewer but its `visible_to` seat.
    #[serde(default)]
    pub commander_casts: i32,
}

/// One seat as a viewer sees it: public zones as id lists, the library as a count, the hand
/// as ids for the seat's own viewer and a count for everyone else (plus the ids of the cards
/// that viewer may see: revealed to the table, or shown to its seat).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlaySeatSnapshot"))]
pub struct SeatSnapshot {
    pub id: SeatId,
    pub seat_index: i32,
    pub name: String,
    pub is_host: bool,
    /// Played by the user's AI assistant over MCP (see `SeatState::is_assistant`).
    pub is_assistant: bool,
    pub deck_name: Option<String>,
    pub life: i32,
    pub counters: BTreeMap<String, i32>,
    pub commander_damage: BTreeMap<SeatId, i32>,
    pub out: bool,
    /// The seat's on/off designations (`citys_blessing`), in a fixed order.
    #[serde(default)]
    pub flags: Vec<SeatFlag>,
    pub connected: bool,
    pub library_count: u32,
    /// The library cards this seat shows the table, top first (`view::shown_top`: a
    /// `reveal_top`, or the top card while it plays with it revealed) — the same for every
    /// viewer, the owner and spectators included. Each is in `cards` with `zone: library`
    /// and `revealed: true`; every other library card stays a count.
    pub library_top: Vec<CardId>,
    /// The seat plays with the top card of its library revealed (`SeatState::
    /// keeps_top_revealed`, a standing rule the log announces) — public, the same for every
    /// viewer.
    pub keeps_top_revealed: bool,
    pub hand_count: u32,
    /// The viewer's own seat: the full hand, in order. Another seat: just the hand cards this
    /// viewer may see — revealed to the table, or shown to the viewer's seat by `show_hand` —
    /// in hand order (a spectator gets only the revealed ones).
    pub hand: Option<Vec<CardId>>,
    pub battlefield: Vec<CardId>,
    pub graveyard: Vec<CardId>,
    pub exile: Vec<CardId>,
    pub command: Vec<CardId>,
    /// How many cards are in the seat's sideboard — public, as in paper.
    pub sideboard_count: u32,
    /// The sideboard's ids, in order — for the viewer's own seat only; empty for everyone else
    /// (nothing in a sideboard is ever revealed).
    pub sideboard: Vec<CardId>,
}

/// The full view for one connection, sent on hello and on resync.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlaySnapshot"))]
pub struct Snapshot {
    pub version: u32,
    pub status: RoomStatus,
    pub format: String,
    pub starting_life: i32,
    /// The seat this connection holds (`None` = spectator).
    pub viewer_seat: Option<SeatId>,
    pub seats: Vec<SeatSnapshot>,
    pub cards: Vec<CardView>,
    pub turn: TurnState,
    /// The monarch, the initiative and day/night.
    #[serde(default)]
    pub table: TableState,
    /// The most recent `SNAPSHOT_LOG` entries, oldest first.
    pub log: Vec<LogEntry>,
    pub winner: Option<SeatId>,
}

/// The delta one applied action produced, as one viewer sees it. `seats` carries every
/// changed seat in full (they're small); `cards` every changed card the viewer may see;
/// `removed` every changed card the viewer may no longer see (left the table, or went
/// somewhere hidden) — and a re-minted card's old id only for a viewer whose view held it,
/// never its new id. `turn`/`status`/`winner`/`table` ride every patch — they're a few words.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayPatch"))]
pub struct Patch {
    pub version: u32,
    pub status: RoomStatus,
    pub seats: Vec<SeatSnapshot>,
    pub cards: Vec<CardView>,
    pub removed: Vec<CardId>,
    pub turn: TurnState,
    /// The monarch, the initiative and day/night — always in full, like `turn`.
    #[serde(default)]
    pub table: TableState,
    pub log: Vec<LogEntry>,
    pub winner: Option<SeatId>,
}

// ---------- Actions (client → server) ----------

/// Where in an ordered zone a card goes: `"top"`, `"bottom"`, or `{ "from_top": n }` —
/// 1-based (1 = the top, 7 = six cards above it), clamped to the bottom of a shorter zone;
/// 0 or more than `MAX_DECK_CARDS` is refused.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayPlacement"))]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Top,
    Bottom,
    FromTop(u32),
}

/// Which end of the library a no-look `move_from_library` takes from (default the top).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayLibraryEnd"))]
#[serde(rename_all = "snake_case")]
pub enum LibraryEnd {
    #[default]
    Top,
    Bottom,
}

/// What `random_from_hand` does with the cards the engine picks.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayRandomHandOutcome"))]
#[serde(rename_all = "snake_case")]
pub enum RandomHandOutcome {
    /// To the owner's graveyard (on top).
    Discard,
    /// To the owner's exile.
    Exile,
    /// They stay in the hand, revealed to the table.
    Reveal,
}

/// Everything a seat can do at the table. Validated by `engine::apply` against the actor:
/// a seat may only move/tap/counter cards it **controls** (hand + library + graveyard +
/// exile + command + sideboard are owner-controlled zones), only change its **own** life/counters, and
/// only the host may `start`, `set_active` and `end_game`. The one widening: a **face-down
/// card in exile** answers to its owner *and* to its `visible_to` seat (move it, turn it face
/// up, `let_look`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayAction"))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Draw `n` from the top of the library into the hand (clamped to what's there).
    Draw {
        n: u32,
    },
    /// Shuffle the library.
    Shuffle,
    /// Hand → library, shuffle, draw `hand_size`.
    Mulligan {
        hand_size: u32,
    },
    /// Move a visible card the actor controls to another zone of the **actor's** table.
    /// Battlefield placement uses `x`/`y` (with neither, the first free slot of the row for
    /// the card's type — a face-down card the creature row); ordered zones use `placement`
    /// (default top). Into the `sideboard` only a card the actor **owns** that is not a token
    /// (`not_sideboardable` otherwise); out of it, any card of the actor's own sideboard.
    /// A token leaving the battlefield is deleted. `face_down: true` is honoured onto the
    /// battlefield and into **exile** (the card lands in its owner's exile face down, and the
    /// actor becomes its `visible_to` seat); anywhere else it is ignored (and so is `face`).
    /// A card going face down out of a hidden zone (a library outside its shown top, an
    /// unrevealed hand, a sideboard) gets a **new id**, and so does a face-down card (exile or
    /// battlefield) going to a hand, library or sideboard (the old id is `removed` for the
    /// viewers who held it; the new one is never in `removed`). An exile → exile move of a
    /// face-down card keeps it face down and keeps its `visible_to` unless `face_down: false`.
    MoveCard {
        card: CardId,
        zone: Zone,
        placement: Option<Placement>,
        x: Option<f32>,
        y: Option<f32>,
        face_down: Option<bool>,
        /// Onto the battlefield face up: which of `def.faces` it enters showing (a modal
        /// double-faced card played as its back face). Absent = face 0, as before; out of
        /// range = `invalid`; ignored for any other destination and when going face down.
        #[serde(default)]
        #[cfg_attr(test, ts(optional = nullable))]
        face: Option<u8>,
    },
    /// A card the actor was shown by `look_top` / `search_library` (still in the library).
    MoveLibraryCard {
        card: CardId,
        zone: Zone,
        placement: Option<Placement>,
        x: Option<f32>,
        y: Option<f32>,
        face_down: Option<bool>,
    },
    /// Put these (all currently the top-most cards of the library, in any order) back on top
    /// in the given order — the tail of a `look_top` / scry.
    ReorderTop {
        cards: Vec<CardId>,
    },
    /// Put these (all shown to the actor by `look_top` / `search_library` and still in their
    /// library, anywhere in it) on the bottom of the library in a random order the engine
    /// draws — "the rest on the bottom in a random order".
    BottomRandom {
        cards: Vec<CardId>,
    },
    /// Move `n` cards (1..=`MAX_DRAW`, clamped to what is there) straight off the top
    /// (default) or bottom of the actor's own library into `zone` (graveyard, exile,
    /// battlefield or hand) without looking — mill, "exile the top card", manifest. Nothing is
    /// answered privately. `face_down: true` only with the battlefield (each card arrives face
    /// down, in the creature row) or exile (each card lands in the actor's exile face down
    /// with **nobody** allowed to look — `visible_to: None`: the actor did not see it either;
    /// `let_look` decides later); battlefield arrivals are auto-placed. Every card going face
    /// down that the table was not shown gets a new id, as for `move_card`.
    MoveFromLibrary {
        n: u32,
        zone: Zone,
        from: Option<LibraryEnd>,
        face_down: Option<bool>,
    },
    /// Reveal the top `n` cards of the actor's library to the table, in place (1..=`MAX_DRAW`,
    /// replacing an earlier reveal); `n: 0` stops revealing. The reveal lasts while those
    /// cards stay on top, in that order — a draw, shuffle or reorder ends it.
    RevealTop {
        n: u32,
    },
    /// Turn the standing "play with the top card of your library revealed" on or off.
    KeepTopRevealed {
        on: bool,
    },
    /// Battlefield only; not logged.
    SetPosition {
        card: CardId,
        x: f32,
        y: f32,
    },
    Tap {
        card: CardId,
        tapped: bool,
    },
    /// Untap everything the actor controls.
    UntapAll,
    /// Transform / flip to the other face (DFCs; a single-faced card is unchanged). On a card
    /// the table can't read (an unrevealed hand card, a face-down permanent) it is a private
    /// read: one version, no log line.
    ToggleFace {
        card: CardId,
    },
    /// Battlefield, or exile: turning an exiled card face down makes the actor (its owner)
    /// its `visible_to` seat; turning a face-down exiled card face up (its owner or its
    /// `visible_to` seat) makes it public. The ownership check runs first: a card the actor
    /// neither holds nor may look at is `NotYourCard`, a library id `NoSuchCard`, and
    /// `WrongZone` only a card the actor holds in another zone.
    SetFaceDown {
        card: CardId,
        face_down: bool,
    },
    /// Hand the look at a face-down card in exile to `seat` (or to nobody, `None`). Its owner
    /// or its current `visible_to` seat only. The ownership check runs first: a card not in
    /// the actor's view (a library card, another seat's unrevealed hand or sideboard card) is
    /// `NoSuchCard`, one it sees but neither holds nor may look at `NotYourCard`; `WrongZone`
    /// is only a card the actor holds that is not face down in exile; an unknown seat is
    /// `NoSuchSeat`, a seat out of the game `Invalid` (like `give_control`), and handing the
    /// look to whoever already has it (`None` to nobody included) `Invalid` ("already …").
    LetLook {
        card: CardId,
        seat: Option<SeatId>,
    },
    /// Add `delta` to a named counter on a card the actor controls in a **public** zone —
    /// battlefield, graveyard, exile, command (a suspended card's time counters) — result ≤ 0
    /// removes it. Counters are cleared whenever the card changes zones. Never on a face-down
    /// card in exile (`wrong_zone` to its owner and its `visible_to` seat, `not_your_card` to
    /// anyone else). A card carries at most `MAX_CARD_COUNTERS` names; a name new on the card
    /// holds no control character and is at most 48 bytes (a name it already carries always
    /// moves).
    Counter {
        card: CardId,
        name: String,
        delta: i32,
    },
    /// Record a cast of the actor's own commander from the command zone (`delta` +1, or −1 to
    /// correct a mis-tap): `commander_casts` moves, floored at 0 and capped at
    /// [`MAX_COMMANDER_CASTS`]. The card must be a commander in a public zone, face up (a
    /// face-down card in exile is refused like `Counter`, before anything about the card).
    CommanderCast {
        card: CardId,
        delta: i32,
    },
    /// Show / hide a hand card to the table.
    Reveal {
        card: CardId,
        revealed: bool,
    },
    /// Reveal the actor's whole hand to the table (`revealed: true`) or stop revealing it
    /// (`false`) in one action — one version, one log line. It reveals the hand **as it is
    /// now**: the flag is per card, so a card drawn later is not revealed. Revealing a
    /// non-empty hand that is already all revealed is a no-op and refused (`Invalid`); an empty
    /// hand's reveal always succeeds ("no cards" is information).
    RevealHand {
        revealed: bool,
    },
    /// Show hand cards to **one** other seat only (`shown: true`), or stop (`false`). `cards:
    /// None` = the whole hand as it is now (stopping: every hand card shown to that seat);
    /// `Some` = exactly those cards. Per card, until it leaves the hand or the owner stops —
    /// never extended to a card drawn later. The log says how many, never which.
    ShowHand {
        seat: SeatId,
        cards: Option<Vec<CardId>>,
        shown: bool,
    },
    /// Attach to another battlefield card (any controller) or detach (`to: None`).
    Attach {
        card: CardId,
        to: Option<CardId>,
    },
    /// Take control of a battlefield card another seat controls (it moves to the actor's
    /// battlefield at `x`/`y`; with neither, the first free slot of its type's row).
    TakeControl {
        card: CardId,
        x: Option<f32>,
        y: Option<f32>,
    },
    /// Hand a battlefield card the actor controls to seat `to` (still in the game): it moves
    /// to `to`'s battlefield at the first free slot of its type's row. The giving direction
    /// of `take_control`, sharing its body — ownership never moves.
    GiveControl {
        card: CardId,
        to: SeatId,
    },
    /// Make a token under the actor's control. `card_id` = a catalog token printing when
    /// picked from the search; otherwise a typed text card.
    CreateToken {
        name: String,
        card_id: Option<String>,
        type_line: Option<String>,
        power_toughness: Option<String>,
        colors: Vec<String>,
        /// Where on the actor's battlefield; with neither `x` nor `y`, each token takes the
        /// next free slot of its type's row (a missing field reads as no position).
        x: Option<f32>,
        y: Option<f32>,
        /// How many identical tokens (1..=20; a seat owns at most 400 live tokens, copies
        /// included — a request past that is refused whole).
        count: u32,
    },
    /// Copy, as a token under the actor's control, any card the actor can see in a public
    /// zone — any seat's battlefield, graveyard, exile or command zone (never a hand, a
    /// library or a sideboard). A face-down card in exile is copyable only by its `visible_to`
    /// seat (`view::sees_def`; anyone else `no_such_card`), and the copy, a public token, shows
    /// the table what it is. A copy of the actor's own permanent lands beside it; anything
    /// else takes the first free slot of its type's row on the actor's battlefield.
    CloneCard {
        card: CardId,
    },
    Life {
        delta: i32,
    },
    /// Add `delta` to one of the actor's own player counters — any name, bounded free text
    /// (see [`PLAYER_COUNTERS`] for the suggestions), at most [`MAX_PLAYER_COUNTERS`] at once.
    PlayerCounter {
        name: String,
        delta: i32,
    },
    /// Commander damage the actor **took** from `from_seat`'s commander.
    CommanderDamage {
        from_seat: SeatId,
        delta: i32,
    },
    /// Take (`held: true`) or give up (`held: false`) the monarch / the initiative. Any seat
    /// still in the game may take one (from whoever has it); only its holder may give it up.
    SetDesignation {
        designation: Designation,
        held: bool,
    },
    /// Turn one of the actor's own seat flags on or off.
    SetSeatFlag {
        flag: SeatFlag,
        on: bool,
    },
    /// Make it day, night, or neither (`value: null`).
    SetDayNight {
        value: Option<DayNight>,
    },
    /// Move to the next seat that is still in the game; phase resets to `untap`.
    PassTurn,
    SetPhase {
        phase: Phase,
    },
    /// Host only.
    SetActive {
        seat: SeatId,
    },
    /// Roll `count` dice (1..=20, missing = 1) of `sides` sides; the engine draws every result.
    Roll {
        sides: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        count: Option<u32>,
    },
    FlipCoin,
    /// `count` (1..=20, clamped to the hand) cards the engine picks at random from the
    /// **actor's own** hand, then discarded, exiled or revealed (`outcome`).
    RandomFromHand {
        count: u32,
        outcome: RandomHandOutcome,
    },
    /// Announce a card the engine picks at random from `seat`'s graveyard or exile (any
    /// seat's) — among `cards` (ids in that zone) when given, else the whole zone. Nothing
    /// moves: the owner moves the named card the ordinary way.
    RandomCard {
        seat: SeatId,
        zone: Zone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        cards: Option<Vec<CardId>>,
    },
    /// Announce a seat still in the game the engine picks at random (`opponent`: never the
    /// actor). Nothing else changes.
    RandomPlayer {
        #[serde(default)]
        opponent: bool,
    },
    Chat {
        text: String,
    },
    /// Answered with a private `peek` (the top `n` cards, top first). Not logged in detail
    /// (the log says "looked at the top N").
    LookTop {
        n: u32,
    },
    /// Answered with a private `peek` of the whole library in order.
    SearchLibrary,
    /// The actor drops out (still watches). If one seat remains, the game finishes.
    Concede,
    /// Host only: finish the game, optionally naming a winner.
    EndGame {
        winner: Option<SeatId>,
    },
    /// `move_card` for many cards at once, as **one** action (one version, one log line):
    /// every id is checked exactly as `move_card` checks one (a library card is unknown) and
    /// one bad id refuses the whole batch. No `x`/`y`: battlefield arrivals take the
    /// auto-layout one after another. For an ordered zone the list is the moved block's final
    /// top-to-bottom order (`placement` top — the default — puts the first listed on top;
    /// bottom puts the last listed at the very bottom; `from_top: n` puts the block in with
    /// the first listed n-th from the top). No `face`: every card enters on its front face.
    /// 1..=`MAX_BATCH_CARDS` distinct ids.
    MoveCards {
        cards: Vec<CardId>,
        zone: Zone,
        placement: Option<Placement>,
        face_down: Option<bool>,
    },
    /// `tap` for many battlefield cards at once (all or nothing, one log line). A card already
    /// in the requested state is left as it is.
    TapCards {
        cards: Vec<CardId>,
        tapped: bool,
    },
    /// `counter` for many cards at once (all or nothing, one log line): each a card `counter`
    /// accepts — any public-zone card the actor may count on (the battlefield by its
    /// controller, a graveyard, face-up exile or the command zone by its owner). A card the
    /// step would not change is skipped; refused (as `counter` is) only when none would change,
    /// or whole when any card refuses (a card at `MAX_CARD_COUNTERS` names given a new one
    /// included).
    CounterCards {
        cards: Vec<CardId>,
        name: String,
        delta: i32,
    },
    /// Shuffle the hand into the library, then draw `n` (default: as many as the hand held;
    /// ≤ `MAX_HAND_SIZE`, clamped to the library). An empty hand is allowed (a shuffle).
    RedrawHand {
        n: Option<u32>,
    },
}

/// The most cards one batch action (`move_cards`, `tap_cards`, `counter_cards`) may name:
/// the deck cap, so any one zone of a seat's own deck moves in a single atomic action. A
/// battlefield swollen past it by tokens is chunked by the client.
pub const MAX_BATCH_CARDS: usize = MAX_DECK_CARDS;

/// What one viewer is privately shown after `look_top` / `search_library`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayPeek"))]
pub struct Peek {
    /// Top first for a `look_top`; library order for a search.
    pub cards: Vec<CardView>,
    /// `look_top` or `search_library`.
    pub kind: PeekKind,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayPeekKind"))]
#[serde(rename_all = "snake_case")]
pub enum PeekKind {
    LookTop,
    SearchLibrary,
}

// ---------- Socket frames ----------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayClientMessage"))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// Must be the first frame. No token = spectator.
    Hello {
        seat_token: Option<String>,
    },
    /// `id` is echoed on the matching `error` so the client can attribute a rejection.
    Action {
        id: Option<u32>,
        action: Action,
    },
    /// Host only, lobby only: build the table from the seats' loaded decks.
    Start,
    /// The client noticed a version gap; answered with a fresh `snapshot`.
    Resync,
    Ping,
}

/// A seat as the lobby (REST `PlayRoomSummary` and the socket's `lobby` frame) shows it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlaySeatView"))]
pub struct SeatView {
    pub id: SeatId,
    pub seat_index: i32,
    pub display_name: String,
    pub is_host: bool,
    /// Backed by an account (a guest seat is not — nor is an assistant seat).
    pub is_user: bool,
    /// An assistant seat: the AI assistant of the account that seated it, playing over MCP.
    /// It holds no socket, so `connected` says nothing about it.
    pub is_assistant: bool,
    pub ready: bool,
    /// Has at least one live socket.
    pub connected: bool,
    /// `deck` / `precon` / `text`, or `None` while nothing is loaded.
    pub deck_source: Option<String>,
    pub deck_name: Option<String>,
    pub deck_card_count: Option<u32>,
    /// Names of the cards loaded into the command zone (empty outside Commander).
    pub commanders: Vec<String>,
    /// How many cards the loaded list brings in its sideboard (not in `deck_card_count`; 0
    /// while nothing is loaded).
    pub sideboard_count: u32,
    /// Names of the loaded list's companions (public; they start in the command zone in every
    /// format and are not in `deck_card_count` or `commanders`).
    pub companions: Vec<String>,
}

/// A room as the REST reads and the socket's `lobby` frame describe it — one shape for both
/// so the lobby page renders the same thing whether it polled or was pushed.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayRoomSummary"))]
pub struct RoomSummary {
    pub id: i32,
    pub code: String,
    pub game: String,
    pub label: String,
    pub format: String,
    pub starting_life: i32,
    pub max_players: i32,
    pub status: RoomStatus,
    pub seats: Vec<SeatView>,
    /// The seat held by whoever this summary was built for (`None` when built for nobody in
    /// particular — a public read by a stranger, or a spectator's lobby frame).
    pub viewer_seat: Option<SeatId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// What `POST rooms` and `POST rooms/{code}/join` answer: the room, the caller's seat and the
/// seat token the socket's `hello` needs (shown once — only its hash is stored).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayJoinResponse"))]
pub struct JoinResponse {
    pub room: RoomSummary,
    pub seat: SeatView,
    pub seat_token: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "PlayServerMessage"))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Sent right after a successful hello, and whenever the room is still in its lobby and
    /// something about it changed (a seat joined / left / loaded a deck / readied).
    Lobby {
        room: RoomSummary,
        viewer_seat: Option<SeatId>,
    },
    /// The full table for this viewer (after hello once playing, on `resync`, on start).
    Snapshot {
        snapshot: Snapshot,
    },
    Patch {
        patch: Patch,
    },
    /// Private answer to `look_top` / `search_library`.
    Peek {
        peek: Peek,
    },
    /// A rejected action (or protocol error). `id` echoes the client's action id.
    Error {
        id: Option<u32>,
        code: String,
        message: String,
    },
    Pong,
    /// Sent just before a server-initiated close (room deleted, seat removed).
    Closed {
        reason: String,
    },
}
