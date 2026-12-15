//! The compact shapes the play tools answer with, built **only** from what `view.rs` already
//! decided the assistant seat may see — a [`Snapshot`] with that seat as the viewer, a [`Peek`]
//! answered to that seat, or the lobby's [`RoomSummary`]. Nothing here reads a `RoomState`, so
//! nothing here can widen what the seat sees: a library is a count (plus the top cards its seat
//! shows the whole table, `library_top`), another seat's hand is a count plus what it revealed
//! to the table or showed to this seat alone (`shown_to`), another seat's sideboard is only a
//! count, and a face-down card someone else controls — or one in exile this seat is not the
//! `visible_to` seat of — has no name.
//!
//! What a viewer may see is the view's call; how much of it fits is this file's: the table is
//! answered within [`MAX_TABLE_BYTES`] — a hard cap, whatever the board — with a card's rules text
//! once per distinct face (never a basic land's), shedding detail in a fixed order (rules text
//! first, then the older log, then the graveyard and exile lists, which become counts, then every
//! card's cost, type line and stats, and as a last resort whole cards from the longest lists — your
//! own sideboard among them — each cut counted) and naming every cut in `omitted`. A peek has its
//! own cap ([`MAX_PEEK_BYTES`]), and a `play_action` answer fits table and peek together within
//! [`MAX_TABLE_BYTES`]. Pure: no I/O, unit-tested below.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

use crate::handlers::decks::is_basic_land_type_line;
use crate::play::types::{
    CardId, CardView, DayNight, LogEntry, Peek, PeekKind, RoomStatus, RoomSummary, SeatFlag,
    SeatId, SeatSnapshot, SeatView, Snapshot, Zone,
};

/// The most bytes a table read's JSON may take — `play_action`'s table and peek together too.
pub const MAX_TABLE_BYTES: usize = 48 * 1024;
/// The most bytes a peek's JSON may take (a whole-library search can be 400 cards).
pub const MAX_PEEK_BYTES: usize = 24 * 1024;
/// Default / most log lines a table read carries, newest last.
pub const DEFAULT_LOG_ENTRIES: usize = 15;
pub const MAX_LOG_ENTRIES: usize = 50;
/// Log lines a `play_action` answer carries (what the move just said, and a little before).
pub const ACTION_LOG_ENTRIES: usize = 5;
/// The longest rules text one card carries before it is cut (the card's `card_id` reads the
/// rest through get_card).
const MAX_CARD_TEXT: usize = 600;

/// The name a card goes by when this seat may know it is there but not what it is.
const HIDDEN_CARD: &str = "face-down card";

/// One card as the assistant seat sees it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PlayCard {
    /// The card's id **at this table** — what every `play_action` takes. Never a catalog id.
    pub id: CardId,
    /// The face that is up's name, or "face-down card" when this seat may not know it.
    pub name: String,
    /// The catalog id (for get_card's full text, rulings and legality); absent for a typed-in
    /// token and for a card this seat may not identify.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mana_cost: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_line: Option<String>,
    /// Power/toughness (a token's typed P/T, else the face's), or loyalty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<String>,
    /// The face's rules text (shed first when the table is over budget).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub tapped: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub face_down: bool,
    /// 1 when a double-faced card shows its back.
    #[serde(skip_serializing_if = "is_zero")]
    pub face: u8,
    /// A hand card its owner has shown the table.
    #[serde(skip_serializing_if = "is_false")]
    pub revealed: bool,
    /// A hand card its owner has shown to particular seats only (show_hand): on your own card,
    /// every seat you showed it to; on another seat's card, just your seat id — it was shown
    /// to you privately, not revealed to the table.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shown_to: Vec<SeatId>,
    #[serde(skip_serializing_if = "is_false")]
    pub token: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub commander: bool,
    /// A companion: it starts in the command zone (public), and is not a commander.
    #[serde(skip_serializing_if = "is_false")]
    pub companion: bool,
    /// Counters on the card — on the battlefield, or in a graveyard, exile or the command zone
    /// (they fall off whenever the card changes zones).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub counters: BTreeMap<String, i32>,
    /// A commander: how many times it was cast from the command zone (the tax is twice it).
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub commander_casts: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attached_to: Option<CardId>,
    /// The seat controlling it, when that is not its owner (gained control).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller: Option<SeatId>,
    /// A face-down card in exile: the one seat that may look at it (and move it, turn it face
    /// up or let_look another seat); absent on such a card = nobody may. When it is your seat
    /// you see the card; otherwise it is a "face-down card" with no name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_to: Option<SeatId>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// Which copies of a card one answer has already given the rules text of: the catalog id and
/// the face that is up, or — for a card with no catalog id (a typed-in token) — its name.
#[derive(Default)]
pub struct TextOnce(HashSet<(Option<String>, u8, Option<String>)>);

impl TextOnce {
    /// Drop `card`'s rules text when an earlier card of this answer already carried the same
    /// face's: the reader has it a few lines up.
    pub fn apply(&mut self, card: &mut PlayCard) {
        if card.text.is_none() {
            return;
        }
        let key = match &card.card_id {
            Some(id) => (Some(id.clone()), card.face, None),
            None => (None, card.face, Some(card.name.clone())),
        };
        if !self.0.insert(key) {
            card.text = None;
        }
    }
}

impl PlayCard {
    /// Down to the id, name, catalog id and the card's state at the table.
    fn compact(&mut self) {
        self.text = None;
        self.mana_cost = None;
        self.type_line = None;
        self.stats = None;
    }

    /// `view` as the seat was shown it. A view with no `def` is a card this seat may not
    /// identify (a face-down permanent someone else controls, a face-down card in exile it may
    /// not look at): an id and its public state only. `with_text` asks for the face's rules
    /// text — never for a basic land, whose only text is the reminder of the mana it makes.
    pub fn from_view(view: &CardView, with_text: bool) -> Self {
        let mut card = PlayCard {
            id: view.id,
            name: HIDDEN_CARD.to_string(),
            card_id: None,
            mana_cost: None,
            type_line: None,
            stats: None,
            text: None,
            tapped: view.tapped,
            face_down: view.face_down,
            face: view.face_index,
            revealed: view.revealed && view.zone == Zone::Hand,
            shown_to: if view.zone == Zone::Hand {
                view.shown_to.clone()
            } else {
                Vec::new()
            },
            token: false,
            commander: false,
            companion: false,
            counters: view.counters.clone(),
            commander_casts: view.commander_casts,
            attached_to: view.attached_to,
            controller: (view.controller != view.owner).then_some(view.controller),
            visible_to: view.visible_to,
        };
        let Some(def) = view.def.as_ref() else {
            return card;
        };
        let face = def
            .faces
            .get(usize::from(view.face_index))
            .or_else(|| def.faces.first());
        card.name = face.map_or_else(|| def.name.clone(), |f| f.name.clone());
        card.card_id = def.card_id.clone();
        card.token = def.is_token;
        card.commander = def.is_commander;
        card.companion = def.is_companion;
        if let Some(face) = face {
            card.mana_cost = face.mana_cost.clone().filter(|c| !c.is_empty());
            card.type_line = face.type_line.clone();
            card.stats = match (&face.power, &face.toughness, &face.loyalty) {
                (Some(p), Some(t), _) => Some(format!("{p}/{t}")),
                (_, _, Some(loyalty)) => Some(format!("loyalty {loyalty}")),
                _ => None,
            };
            // A basic land's text is its reminder ("({T}: Add {G}.)"): its name says it all.
            if with_text && !is_basic_land_type_line(face.type_line.as_deref()) {
                card.text = face
                    .oracle_text
                    .as_deref()
                    .filter(|t| !t.is_empty())
                    .map(|t| crate::mcp::dto::truncate_chars(t, MAX_CARD_TEXT));
            }
        }
        if let Some(pt) = view.power_toughness.clone() {
            card.stats = Some(pt);
        }
        if card.type_line.is_none() && def.is_token {
            card.type_line = Some("Token".to_string());
        }
        card
    }
}

/// One seat at the table, as the assistant seat sees it.
#[derive(Debug, Serialize)]
pub struct PlaySeat {
    pub seat_id: SeatId,
    pub name: String,
    /// Your own (assistant) seat.
    #[serde(skip_serializing_if = "is_false")]
    pub is_you: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub is_host: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub is_assistant: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_name: Option<String>,
    pub life: i32,
    /// Player counters by name (poison, energy, rad, ring, …).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub counters: BTreeMap<String, i32>,
    /// Commander damage this seat has taken, by the seat id whose commander dealt it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub commander_damage: BTreeMap<SeatId, i32>,
    /// The seat's flags (`citys_blessing`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<SeatFlag>,
    /// Conceded or out of the game.
    #[serde(skip_serializing_if = "is_false")]
    pub out: bool,
    /// The number of cards in the library — its order and contents are hidden from everyone,
    /// except the top cards this seat shows the table (`library_top`).
    pub library_count: u32,
    /// The top cards of this seat's library that it shows the whole table (a reveal_top, or the
    /// top card while it plays with it revealed), top first — everyone sees the same. Absent
    /// when none are.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub library_top: Vec<PlayCard>,
    /// This seat plays with the top card of its library revealed (a standing rule: whichever
    /// card is on top is in `library_top`). Absent when it does not.
    #[serde(skip_serializing_if = "is_false")]
    pub keeps_top_revealed: bool,
    pub hand_count: u32,
    /// Your whole hand, in order; for another seat only the cards it has revealed to the table
    /// (`revealed`) or shown to your seat alone (`shown_to`).
    pub hand: Vec<PlayCard>,
    pub battlefield: Vec<PlayCard>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub command: Vec<PlayCard>,
    /// Top first. Absent (with `graveyard_count`) once the table is cut to fit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graveyard: Option<Vec<PlayCard>>,
    pub graveyard_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exile: Option<Vec<PlayCard>>,
    pub exile_count: u32,
    /// How many cards are in this seat's sideboard (outside the game) — public; absent at 0.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub sideboard_count: u32,
    /// Your own sideboard, with the ids move_card takes (to bring one into the game); another
    /// seat's is never listed — only its count.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sideboard: Vec<PlayCard>,
}

/// One log line.
#[derive(Debug, Clone, Serialize)]
pub struct PlayLogLine {
    pub id: u32,
    /// `action`, `chat`, `system` or `random` (a result the table drew: a roll, a coin, a
    /// card or player picked at random).
    pub kind: crate::play::types::LogKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seat_id: Option<SeatId>,
    pub text: String,
}

impl From<&LogEntry> for PlayLogLine {
    fn from(entry: &LogEntry) -> Self {
        PlayLogLine {
            id: entry.id,
            kind: entry.kind,
            seat_id: entry.seat,
            text: entry.text.clone(),
        }
    }
}

/// Whose turn it is and where.
#[derive(Debug, Serialize)]
pub struct PlayTurn {
    pub number: u32,
    pub active_seat_id: Option<SeatId>,
    /// Whether it is your turn.
    pub yours: bool,
    /// untap, upkeep, draw, main1, combat, main2 or end.
    pub phase: crate::play::types::Phase,
}

/// The table-wide designations, each absent while nobody holds it (or it is neither day nor
/// night). Flattened into the table and the summary.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct PlayDesignations {
    /// The seat id of the monarch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monarch: Option<SeatId>,
    /// The seat id that has the initiative.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initiative: Option<SeatId>,
    /// `day` or `night`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day_night: Option<DayNight>,
}

/// The table-wide designations of `snapshot`.
pub fn designations_of(snapshot: &Snapshot) -> PlayDesignations {
    PlayDesignations {
        monarch: snapshot.table.monarch,
        initiative: snapshot.table.initiative,
        day_night: snapshot.table.day_night,
    }
}

/// The table, as the assistant seat sees it.
#[derive(Debug, Serialize)]
pub struct PlayTable {
    /// Bumps by exactly one per change at the table; pass it back as `since_version` to wait
    /// for the next one.
    pub version: u32,
    /// `playing` or `finished`.
    pub status: RoomStatus,
    pub format: String,
    pub your_seat_id: SeatId,
    pub turn: PlayTurn,
    /// The monarch, the initiative and day/night (each absent when unset).
    #[serde(flatten)]
    pub designations: PlayDesignations,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub winner: Option<SeatId>,
    /// Every seat in table order, yours included (`is_you`).
    pub seats: Vec<PlaySeat>,
    /// The newest log lines, oldest first.
    pub log: Vec<PlayLogLine>,
    /// What was cut to fit the answer's size budget (absent when nothing was).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub omitted: Vec<String>,
}

/// Which log lines an answer carries: the newest `entries` of those with an id greater than
/// `after` (every line the snapshot carries when `after` is absent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogWindow {
    pub entries: usize,
    pub after: Option<u32>,
}

impl LogWindow {
    /// The newest `entries` lines, whatever the caller saw before (the tests' window; the
    /// tools always pass the caller's `after_log_id`).
    #[cfg(test)]
    pub fn newest(entries: usize) -> Self {
        LogWindow {
            entries,
            after: None,
        }
    }
}

/// The log lines `window` selects from `snapshot` (oldest first), and — when the caller named
/// the line it last saw and some lines newer than it are not among them (cut by `entries`, or
/// already gone from the table's stored log) — a counted note saying so ([`missed_note`]).
pub fn log_lines(snapshot: &Snapshot, window: LogWindow) -> (Vec<PlayLogLine>, Option<String>) {
    let newer: Vec<&LogEntry> = snapshot
        .log
        .iter()
        .filter(|entry| window.after.is_none_or(|after| entry.id > after))
        .collect();
    let from = newer.len().saturating_sub(window.entries);
    let lines: Vec<PlayLogLine> = newer[from..]
        .iter()
        .map(|e| PlayLogLine::from(*e))
        .collect();
    let note = missed_note(snapshot, window.after, lines.len());
    (lines, note)
}

/// How every "lines after id N" note starts — what [`recount_missed`] finds it by.
const MISSED_PREFIX: &str = "log lines after id ";

/// The counted note for a caller who last saw log line `after` and is shown `shown` of the
/// lines after it. Log ids are consecutive within a room (the engine mints them one by one and
/// trims only the oldest), so how many lines came after `after` is exact. `None` when nothing
/// newer was left out (or the caller named no line).
pub fn missed_note(snapshot: &Snapshot, after: Option<u32>, shown: usize) -> Option<String> {
    let after = after?;
    let newest = snapshot.log.last()?.id;
    let total = newest.saturating_sub(after) as usize;
    (total > shown).then(|| {
        format!(
            "{MISSED_PREFIX}{after}: {shown} of {total} shown (the older ones were cut; read \
             more with a larger log_entries — lines the table no longer keeps are gone)"
        )
    })
}

/// Make `omitted`'s "lines after id N" note match the log an answer finally carries: called
/// once after the last cut that can drop log lines, it replaces the note the selection wrote
/// (or adds one a later cut made necessary, or drops one that no longer applies), first in
/// the list where the selection put it.
pub fn recount_missed(
    omitted: &mut Vec<String>,
    snapshot: &Snapshot,
    after: Option<u32>,
    shown: usize,
) {
    omitted.retain(|note| !note.starts_with(MISSED_PREFIX));
    if let Some(note) = missed_note(snapshot, after, shown) {
        omitted.insert(0, note);
    }
}

/// Whose turn it is, for `viewer`.
pub fn turn_of(snapshot: &Snapshot, viewer: SeatId) -> PlayTurn {
    PlayTurn {
        number: snapshot.turn.number,
        active_seat_id: snapshot.turn.active_seat,
        yours: snapshot.turn.active_seat == Some(viewer),
        phase: snapshot.turn.phase,
    }
}

/// The table for `snapshot`'s viewer (the assistant seat), within [`MAX_TABLE_BYTES`], with
/// the log lines `log` selects — with rules text unless `card_text` is false (an assistant
/// that already knows the cards re-reads the board without it).
pub fn table(snapshot: &Snapshot, log: LogWindow, card_text: bool) -> PlayTable {
    table_within(snapshot, log, MAX_TABLE_BYTES, card_text)
}

/// [`table`] within `budget` bytes (what is left of [`MAX_TABLE_BYTES`] beside a peek).
///
/// Rules text is given **once per distinct card face** per table ([`TextOnce`], in the
/// answer's reading order — seat by seat, revealed library top, hand, battlefield, command
/// zone): the second Forest or the fourth copy of a creature carries none, its first copy a
/// few lines up already did.
/// `card_text: false` is no text at all — the caller's choice, not a cut, so no `omitted` note.
pub fn table_within(
    snapshot: &Snapshot,
    log: LogWindow,
    budget: usize,
    card_text: bool,
) -> PlayTable {
    let viewer = snapshot.viewer_seat.unwrap_or_default();
    let mut table = build(snapshot, viewer, log, card_text);
    fit(&mut table, snapshot, viewer, log, budget, card_text);
    table
}

fn build(snapshot: &Snapshot, viewer: SeatId, log: LogWindow, with_text: bool) -> PlayTable {
    let cards: HashMap<CardId, &CardView> = snapshot.cards.iter().map(|c| (c.id, c)).collect();
    let mut seats: Vec<PlaySeat> = snapshot
        .seats
        .iter()
        .map(|seat| play_seat(seat, viewer, &cards, with_text))
        .collect();
    if with_text {
        // In the order the answer reads (graveyard and exile never carry text).
        let mut once = TextOnce::default();
        for seat in &mut seats {
            for card in seat
                .library_top
                .iter_mut()
                .chain(seat.hand.iter_mut())
                .chain(seat.battlefield.iter_mut())
                .chain(seat.command.iter_mut())
            {
                once.apply(card);
            }
        }
    }
    let (log, missed) = log_lines(snapshot, log);
    PlayTable {
        version: snapshot.version,
        status: snapshot.status,
        format: snapshot.format.clone(),
        your_seat_id: viewer,
        turn: turn_of(snapshot, viewer),
        designations: designations_of(snapshot),
        winner: snapshot.winner,
        seats,
        log,
        omitted: missed.into_iter().collect(),
    }
}

/// The cards of one zone list that this viewer was sent, in the list's order. An id the
/// snapshot carries no card for is one the view hid; it is left out (its zone's count says
/// it is there).
fn cards_of(ids: &[CardId], cards: &HashMap<CardId, &CardView>, with_text: bool) -> Vec<PlayCard> {
    ids.iter()
        .filter_map(|id| cards.get(id))
        .map(|view| PlayCard::from_view(view, with_text))
        .collect()
}

fn play_seat(
    seat: &SeatSnapshot,
    viewer: SeatId,
    cards: &HashMap<CardId, &CardView>,
    with_text: bool,
) -> PlaySeat {
    let hand_ids = seat.hand.as_deref().unwrap_or_default();
    PlaySeat {
        seat_id: seat.id,
        name: seat.name.clone(),
        is_you: seat.id == viewer,
        is_host: seat.is_host,
        is_assistant: seat.is_assistant,
        deck_name: seat.deck_name.clone(),
        life: seat.life,
        counters: seat.counters.clone(),
        commander_damage: seat.commander_damage.clone(),
        flags: seat.flags.clone(),
        out: seat.out,
        library_count: seat.library_count,
        library_top: cards_of(&seat.library_top, cards, with_text),
        keeps_top_revealed: seat.keeps_top_revealed,
        hand_count: seat.hand_count,
        hand: cards_of(hand_ids, cards, with_text),
        battlefield: cards_of(&seat.battlefield, cards, with_text),
        command: cards_of(&seat.command, cards, with_text),
        graveyard: Some(cards_of(&seat.graveyard, cards, false)),
        graveyard_count: u32::try_from(seat.graveyard.len()).unwrap_or(u32::MAX),
        exile: Some(cards_of(&seat.exile, cards, false)),
        exile_count: u32::try_from(seat.exile.len()).unwrap_or(u32::MAX),
        sideboard_count: seat.sideboard_count,
        // The view sends ids only for the viewer's own seat; no rules text (get_card reads it).
        sideboard: cards_of(&seat.sideboard, cards, false),
    }
}

/// A value's JSON size in bytes.
pub fn size_of<T: Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
}

/// Shed detail until the table fits `budget`, naming each cut. Steps 1–4 keep every card;
/// step 5 is the board-size-independent last resort that makes the budget a hard cap.
fn fit(
    table: &mut PlayTable,
    snapshot: &Snapshot,
    viewer: SeatId,
    window: LogWindow,
    budget: usize,
    with_text: bool,
) {
    if size_of(table) <= budget {
        return;
    }
    let log = table.log.len();
    // 1. Rules text: every card keeps its card_id, so get_card reads it back. (A table asked
    //    for without text has none to shed, and says nothing about it.)
    if with_text {
        *table = build(snapshot, viewer, window, false);
        table
            .omitted
            .push("rules text (read a card's with get_card and its card_id)".to_string());
        if size_of(table) <= budget {
            return;
        }
    }
    // 2. The older log.
    let keep = log.min(ACTION_LOG_ENTRIES);
    if table.log.len() > keep {
        table.log.drain(..table.log.len() - keep);
        table.omitted.push("older log lines".to_string());
        // The selection's "lines after id N" count is stale now: recount on what is left,
        // before the size is checked, so the cap still holds with the note.
        let shown = table.log.len();
        recount_missed(&mut table.omitted, snapshot, window.after, shown);
        if size_of(table) <= budget {
            return;
        }
    }
    // 3. Graveyard and exile contents become their counts.
    for seat in &mut table.seats {
        seat.graveyard = None;
        seat.exile = None;
    }
    table
        .omitted
        .push("graveyard and exile contents (their counts remain)".to_string());
    if size_of(table) <= budget {
        return;
    }
    // 4. Every card down to its id, name, catalog id and state.
    for seat in &mut table.seats {
        for card in seat
            .battlefield
            .iter_mut()
            .chain(seat.hand.iter_mut())
            .chain(seat.command.iter_mut())
            .chain(seat.library_top.iter_mut())
            .chain(seat.sideboard.iter_mut())
        {
            card.compact();
        }
    }
    table.omitted.push(
        "mana costs, type lines and stats (read a card's with get_card and its card_id)"
            .to_string(),
    );
    if size_of(table) <= budget {
        return;
    }
    // 5. Last resort: whole cards from the end of the longest list, in priority order.
    cut_cards(table, viewer, budget);
    // The last resort may have dropped the log too: recount the "lines after id N" note.
    let shown = table.log.len();
    recount_missed(&mut table.omitted, snapshot, window.after, shown);
}

/// The lists step 5 may cut, in the order it cuts them: the other seats' battlefields, then
/// yours, then the command zones, the revealed library tops, the other seats' revealed cards and
/// your own sideboard, then your own hand. A library top is cut from its bottom, so its top card
/// stays.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CutZone {
    Battlefield,
    Command,
    LibraryTop,
    Hand,
    Sideboard,
}

impl CutZone {
    fn label(self) -> &'static str {
        match self {
            CutZone::Battlefield => "battlefield",
            CutZone::Command => "command zone",
            CutZone::LibraryTop => "revealed library top",
            CutZone::Hand => "hand",
            CutZone::Sideboard => "sideboard",
        }
    }

    fn len(self, seat: &PlaySeat) -> usize {
        match self {
            CutZone::Battlefield => seat.battlefield.len(),
            CutZone::Command => seat.command.len(),
            CutZone::LibraryTop => seat.library_top.len(),
            CutZone::Hand => seat.hand.len(),
            CutZone::Sideboard => seat.sideboard.len(),
        }
    }

    fn list(self, seat: &mut PlaySeat) -> &mut Vec<PlayCard> {
        match self {
            CutZone::Battlefield => &mut seat.battlefield,
            CutZone::Command => &mut seat.command,
            CutZone::LibraryTop => &mut seat.library_top,
            CutZone::Hand => &mut seat.hand,
            CutZone::Sideboard => &mut seat.sideboard,
        }
    }
}

/// Room left for the `omitted` notes a cut writes, per cut list (a note is ~70 bytes).
const CUT_NOTE_SLACK: usize = 128;

/// Drop whole cards until the table fits, longest list first within each priority group, and
/// name every cut list with how many of its cards are shown. If even every card is gone (a
/// budget smaller than the seats themselves), the log goes too.
fn cut_cards(table: &mut PlayTable, viewer: SeatId, budget: usize) {
    let groups: [&[(bool, CutZone)]; 4] = [
        &[(false, CutZone::Battlefield)],
        &[(true, CutZone::Battlefield)],
        &[
            (false, CutZone::Command),
            (true, CutZone::Command),
            (false, CutZone::LibraryTop),
            (true, CutZone::LibraryTop),
            (false, CutZone::Hand),
            (true, CutZone::Sideboard),
        ],
        &[(true, CutZone::Hand)],
    ];
    // (seat index, zone) -> cards the list had before any cut.
    let mut totals: BTreeMap<(usize, CutZone), usize> = BTreeMap::new();
    let base_notes = table.omitted.len();
    for group in groups {
        loop {
            let size = size_of(table);
            if size <= budget {
                return;
            }
            let mut excess = size - budget + CUT_NOTE_SLACK;
            // The longest non-empty list in this group (the earliest seat on a tie).
            let mut longest: Option<(usize, usize, CutZone)> = None;
            for (index, seat) in table.seats.iter().enumerate() {
                let yours = seat.seat_id == viewer;
                for (mine, zone) in group {
                    let len = zone.len(seat);
                    if *mine == yours && len > 0 && longest.is_none_or(|(most, _, _)| len > most) {
                        longest = Some((len, index, *zone));
                    }
                }
            }
            let Some((len, index, zone)) = longest else {
                break;
            };
            totals.entry((index, zone)).or_insert(len);
            let list = zone.list(&mut table.seats[index]);
            // Pop until the bytes dropped cover the excess (each card costs its JSON + a comma).
            while excess > 0
                && let Some(card) = list.pop()
            {
                excess = excess.saturating_sub(size_of(&card) + 1);
            }
            table.omitted.truncate(base_notes);
            for ((index, zone), total) in &totals {
                let seat = &table.seats[*index];
                let shown = zone.len(seat);
                table.omitted.push(format!(
                    "seat {}'s {}: {shown} of {total} cards shown",
                    seat.seat_id,
                    zone.label()
                ));
            }
        }
    }
    if size_of(table) > budget && !table.log.is_empty() {
        table.log.clear();
        table.omitted.push("the log".to_string());
    }
    // The very last resort, for a budget barely above the seats themselves: the per-list cut
    // notes (one per seat and zone) become one note with the same counts summed — still every
    // cut counted, never a silent drop.
    if size_of(table) > budget && totals.len() > 1 {
        let log_note = table.omitted.last().filter(|o| *o == "the log").cloned();
        let total: usize = totals.values().sum();
        let shown: usize = totals
            .keys()
            .map(|(index, zone)| zone.len(&table.seats[*index]))
            .sum();
        table.omitted.truncate(base_notes);
        table.omitted.push(format!(
            "{shown} of {total} cards shown across {} cut lists of the seats' cards",
            totals.len()
        ));
        table.omitted.extend(log_note);
    }
}

/// A private look at library cards — answered only to the call that asked for it.
#[derive(Debug, Serialize)]
pub struct PlayPeek {
    /// `look_top` (top first) or `search_library` (the whole library, in order).
    pub kind: PeekKind,
    /// Shown only to you; move one with move_library_card, put the top ones back in a chosen
    /// order with reorder_top, or put some on the bottom in a random order with
    /// bottom_random. Shuffling, drawing, a mulligan or a card put into the library from
    /// another zone forgets them.
    pub cards: Vec<PlayCard>,
    /// How many cards the look showed (more than `cards` when the answer was cut to fit).
    pub total: u32,
    /// What was cut to fit the peek's size budget (absent when nothing was).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub omitted: Vec<String>,
}

impl From<&Peek> for PlayPeek {
    fn from(peek: &Peek) -> Self {
        PlayPeek::within(peek, MAX_PEEK_BYTES)
    }
}

impl PlayPeek {
    /// The peek within `budget` bytes: text first (a whole-library search never carries it),
    /// then costs, type lines and stats, then catalog ids, and last the cards past the ones
    /// that fit — the top of the library is kept, and the cut is counted.
    pub fn within(peek: &Peek, budget: usize) -> Self {
        // A whole-library search can be four hundred cards: names, costs and types, no text.
        let with_text = peek.kind == PeekKind::LookTop;
        let mut out = PlayPeek {
            kind: peek.kind,
            cards: peek
                .cards
                .iter()
                .map(|view| PlayCard::from_view(view, with_text))
                .collect(),
            total: u32::try_from(peek.cards.len()).unwrap_or(u32::MAX),
            omitted: Vec::new(),
        };
        if size_of(&out) <= budget {
            return out;
        }
        if with_text {
            out.cards.iter_mut().for_each(|card| card.text = None);
            out.omitted
                .push("rules text (read a card's with get_card and its card_id)".to_string());
            if size_of(&out) <= budget {
                return out;
            }
        }
        out.cards.iter_mut().for_each(PlayCard::compact);
        out.omitted
            .push("mana costs, type lines and stats".to_string());
        if size_of(&out) <= budget {
            return out;
        }
        out.cards.iter_mut().for_each(|card| card.card_id = None);
        out.omitted.push("catalog ids".to_string());
        let mut excess = size_of(&out).saturating_sub(budget);
        if excess > 0 {
            excess += CUT_NOTE_SLACK;
            while excess > 0
                && let Some(card) = out.cards.pop()
            {
                excess = excess.saturating_sub(size_of(&card) + 1);
            }
            out.omitted.push(format!(
                "the cards after the first {} (of {})",
                out.cards.len(),
                out.total
            ));
        }
        out
    }
}

/// One seat in the lobby.
#[derive(Debug, Serialize)]
pub struct LobbySeat {
    pub seat_id: SeatId,
    pub name: String,
    #[serde(skip_serializing_if = "is_false")]
    pub is_you: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub is_host: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub is_assistant: bool,
    pub ready: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_card_count: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commanders: Vec<String>,
    /// Cards the loaded list brings in its sideboard (not in deck_card_count; absent at 0).
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub sideboard_count: u32,
    /// The loaded list's companions (they start in the command zone; not in deck_card_count).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub companions: Vec<String>,
}

impl LobbySeat {
    pub fn from_view(seat: &SeatView, you: SeatId) -> Self {
        LobbySeat {
            seat_id: seat.id,
            name: seat.display_name.clone(),
            is_you: seat.id == you,
            is_host: seat.is_host,
            is_assistant: seat.is_assistant,
            ready: seat.ready,
            deck_name: seat.deck_name.clone(),
            deck_card_count: seat.deck_card_count,
            commanders: seat.commanders.clone(),
            sideboard_count: seat.sideboard_count,
            companions: seat.companions.clone(),
        }
    }
}

/// A room before (or around) its game, from the lobby summary everyone else reads.
#[derive(Debug, Serialize)]
pub struct PlayLobby {
    pub room_code: String,
    pub label: String,
    pub format: String,
    /// `lobby` until the host starts the game in the TCGLense app.
    pub status: RoomStatus,
    pub starting_life: i32,
    pub max_players: i32,
    pub your_seat_id: SeatId,
    pub seats: Vec<LobbySeat>,
    /// The room's page in the TCGLense app.
    pub url: String,
}

impl PlayLobby {
    pub fn from_summary(summary: &RoomSummary, you: SeatId, url: String) -> Self {
        PlayLobby {
            room_code: summary.code.clone(),
            label: summary.label.clone(),
            format: summary.format.clone(),
            status: summary.status,
            starting_life: summary.starting_life,
            max_players: summary.max_players,
            your_seat_id: you,
            seats: summary
                .seats
                .iter()
                .map(|seat| LobbySeat::from_view(seat, you))
                .collect(),
            url,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::play::types::{CardDef, CardFace, LogKind, Phase, TableState, TurnState};
    use crate::play::types::{DayNight, SeatFlag};

    fn def(name: &str, text: &str) -> CardDef {
        CardDef {
            card_id: Some(format!("id-{name}")),
            game: "mtg".to_string(),
            name: name.to_string(),
            faces: vec![CardFace {
                name: name.to_string(),
                mana_cost: Some("{1}{G}".to_string()),
                type_line: Some("Creature — Bear".to_string()),
                oracle_text: Some(text.to_string()),
                power: Some("2".to_string()),
                toughness: Some("2".to_string()),
                loyalty: None,
            }],
            back_image: false,
            has_image: true,
            colors: vec!["G".to_string()],
            cmc: Some(2.0),
            is_commander: false,
            is_token: false,
            is_companion: false,
            is_sideboard: false,
        }
    }

    fn view(id: CardId, owner: SeatId, zone: Zone, def: Option<CardDef>) -> CardView {
        CardView {
            id,
            def,
            owner,
            controller: owner,
            zone,
            tapped: false,
            face_down: false,
            face_index: 0,
            revealed: false,
            shown_to: Vec::new(),
            counters: BTreeMap::new(),
            x: 0.5,
            y: 0.5,
            attached_to: None,
            power_toughness: None,
            visible_to: None,
            commander_casts: 0,
        }
    }

    fn seat(id: SeatId, hand: Option<Vec<CardId>>, battlefield: Vec<CardId>) -> SeatSnapshot {
        SeatSnapshot {
            id,
            seat_index: id,
            name: format!("Seat {id}"),
            is_host: id == 1,
            is_assistant: id == 2,
            deck_name: None,
            life: 20,
            counters: BTreeMap::new(),
            commander_damage: BTreeMap::new(),
            out: false,
            flags: Vec::new(),
            connected: true,
            library_count: 50,
            library_top: Vec::new(),
            keeps_top_revealed: false,
            hand_count: 3,
            hand,
            battlefield,
            graveyard: Vec::new(),
            exile: Vec::new(),
            command: Vec::new(),
            sideboard_count: 0,
            sideboard: Vec::new(),
        }
    }

    fn snapshot(cards: Vec<CardView>, seats: Vec<SeatSnapshot>, log: usize) -> Snapshot {
        Snapshot {
            version: 7,
            status: RoomStatus::Playing,
            format: "constructed".to_string(),
            starting_life: 20,
            viewer_seat: Some(2),
            seats,
            cards,
            turn: TurnState {
                number: 3,
                active_seat: Some(2),
                phase: Phase::Main1,
            },
            table: TableState::default(),
            log: (0..log)
                .map(|i| LogEntry {
                    id: i as u32,
                    at: chrono::Utc::now(),
                    kind: LogKind::Action,
                    seat: Some(1),
                    text: format!("line {i}"),
                })
                .collect(),
            winner: None,
        }
    }

    #[test]
    fn a_card_without_a_def_is_an_id_and_public_state_only() {
        let mut hidden = view(9, 1, Zone::Battlefield, None);
        hidden.face_down = true;
        hidden.tapped = true;
        let card = PlayCard::from_view(&hidden, true);
        assert_eq!(card.name, HIDDEN_CARD);
        assert!(card.card_id.is_none() && card.text.is_none() && card.type_line.is_none());
        assert!(card.tapped && card.face_down);
    }

    #[test]
    fn the_table_lists_only_the_cards_the_view_sent() {
        // Seat 1's hand is a count to seat 2 (`hand: Some([])`, nothing revealed), and the
        // snapshot carries no card for it — so nothing can name it.
        let cards = vec![
            view(1, 2, Zone::Hand, Some(def("Mine", "my text"))),
            view(2, 1, Zone::Battlefield, Some(def("Theirs", "their text"))),
        ];
        let seats = vec![
            seat(1, Some(vec![]), vec![2]),
            seat(2, Some(vec![1]), vec![]),
        ];
        let table = table(
            &snapshot(cards, seats, 3),
            LogWindow::newest(DEFAULT_LOG_ENTRIES),
            true,
        );
        let json = serde_json::to_string(&table).unwrap();
        assert_eq!(table.your_seat_id, 2);
        assert!(table.turn.yours);
        assert_eq!(table.seats[0].hand.len(), 0);
        assert_eq!(table.seats[0].hand_count, 3);
        assert_eq!(table.seats[1].hand[0].name, "Mine");
        assert_eq!(table.seats[1].hand[0].text.as_deref(), Some("my text"));
        assert_eq!(table.seats[0].battlefield[0].name, "Theirs");
        assert!(table.seats[1].is_you && !table.seats[0].is_you);
        assert!(table.omitted.is_empty());
        assert_eq!(table.log.len(), 3);
        assert!(!json.contains("\"x\""), "no layout coordinates");
    }

    /// Seat 1 with 120 permanents and a 400-card graveyard, every card with long rules text.
    fn oversized_board() -> (Vec<CardView>, Vec<SeatSnapshot>) {
        let long = "x".repeat(MAX_CARD_TEXT);
        let mut cards = Vec::new();
        let mut battlefield = Vec::new();
        let mut graveyard = Vec::new();
        for id in 0..120u32 {
            cards.push(view(
                id,
                1,
                Zone::Battlefield,
                Some(def(&format!("B{id}"), &long)),
            ));
            battlefield.push(id);
        }
        for id in 1000..1400u32 {
            cards.push(view(
                id,
                1,
                Zone::Graveyard,
                Some(def(&format!("G{id}"), &long)),
            ));
            graveyard.push(id);
        }
        let mut one = seat(1, Some(vec![]), battlefield);
        one.graveyard = graveyard;
        (cards, vec![one, seat(2, Some(vec![]), vec![])])
    }

    #[test]
    fn an_oversized_table_sheds_text_then_log_then_piles_and_says_so() {
        let (cards, seats) = oversized_board();
        let table = table(
            &snapshot(cards, seats, 50),
            LogWindow::newest(MAX_LOG_ENTRIES),
            true,
        );
        assert!(size_of(&table) <= MAX_TABLE_BYTES, "{}", size_of(&table));
        assert!(table.omitted.iter().any(|o| o.starts_with("rules text")));
        assert!(table.seats[0].battlefield.iter().all(|c| c.text.is_none()));
        assert_eq!(table.seats[0].graveyard_count, 400);
        // Every battlefield card is still there, by name and id.
        assert_eq!(table.seats[0].battlefield.len(), 120);
        assert!(table.omitted.iter().any(|o| o.starts_with("older log")));

        // The "lines after id N" count follows the log the fit leaves, not the selection's:
        // all nineteen lines after id 30 were selected (no note), the fit kept five — the note
        // appears with the final count…
        let (cards, seats) = oversized_board();
        let snap = snapshot(cards, seats, 50);
        let after = |after, entries| LogWindow {
            entries,
            after: Some(after),
        };
        let cut = table_within(&snap, after(30, 50), MAX_TABLE_BYTES, true);
        assert_eq!(cut.log.len(), ACTION_LOG_ENTRIES);
        let notes: Vec<&String> = cut
            .omitted
            .iter()
            .filter(|o| o.starts_with("log lines after id"))
            .collect();
        assert_eq!(notes.len(), 1, "{:?}", cut.omitted);
        assert!(notes[0].contains("5 of 19 shown"), "{}", notes[0]);
        // …and a note the selection wrote (20 of the 39 after id 10) is recounted, never kept
        // stale beside the new one.
        let cut = table_within(&snap, after(10, 20), MAX_TABLE_BYTES, true);
        let notes: Vec<&String> = cut
            .omitted
            .iter()
            .filter(|o| o.starts_with("log lines after id"))
            .collect();
        assert_eq!(notes.len(), 1, "{:?}", cut.omitted);
        assert!(notes[0].contains("5 of 39 shown"), "{}", notes[0]);
        assert!(size_of(&cut) <= MAX_TABLE_BYTES);
    }

    /// The costliest legal player counters a seat may hold: `MAX_PLAYER_COUNTERS` distinct
    /// names, each within both of the engine's bounds (`MAX_COUNTER_NAME` characters and
    /// `MAX_PLAYER_COUNTER_NAME_BYTES` bytes, already normalised), at the highest total — the
    /// most expensive in JSON of every candidate shape. A `"` costs JSON two bytes for one, a
    /// multi-byte character only its own bytes, so the worst is as many `"` as the character
    /// bound leaves beside four-byte characters filling the byte bound (16 + 8: 64 bytes
    /// escaped), ahead of 24 `"`, 12 four-byte or 24 two-byte characters (48 each).
    pub(in crate::mcp::tools::play) fn worst_player_counters() -> BTreeMap<String, i32> {
        use crate::play::engine::MAX_TOTAL;
        use crate::play::types::{
            MAX_COUNTER_NAME, MAX_PLAYER_COUNTER_NAME_BYTES, MAX_PLAYER_COUNTERS,
        };
        // A distinct trailing character per counter, of the same width as the rest.
        let smiley = |n: usize| char::from_u32(0x1f600 + n as u32).unwrap();
        let latin = |n: usize| char::from_u32(0xe0 + n as u32).unwrap();
        let candidates: Vec<Box<dyn Fn(usize) -> String>> = vec![
            // 24 `"`-ish: 23 `"` and one two-byte character.
            Box::new(move |n| format!("{}{}", "\"".repeat(MAX_COUNTER_NAME - 1), latin(n))),
            // 12 four-byte characters.
            Box::new(move |n| format!("{}{}", "\u{1f600}".repeat(11), smiley(n))),
            // 24 two-byte characters.
            Box::new(move |n| format!("{}{}", "\u{e9}".repeat(MAX_COUNTER_NAME - 1), latin(n))),
            // 16 `"` and 8 four-byte characters.
            Box::new(move |n| format!("{}{}{}", "\"".repeat(16), "\u{1f600}".repeat(7), smiley(n))),
        ];
        let escaped = |name: &String| serde_json::to_string(name).unwrap().len();
        let worst = candidates
            .iter()
            .map(|make| {
                let names: Vec<String> = (0..MAX_PLAYER_COUNTERS).map(make).collect();
                for name in &names {
                    assert!(name.chars().count() <= MAX_COUNTER_NAME, "{name}");
                    assert!(name.len() <= MAX_PLAYER_COUNTER_NAME_BYTES, "{name}");
                    assert!(!name.chars().any(char::is_control), "{name}");
                    assert_eq!(&name.to_lowercase(), name, "already normalised");
                }
                names
            })
            .max_by_key(|names| names.iter().map(escaped).sum::<usize>())
            .unwrap();
        // The worst escapes to 64 bytes a name (66 with its quotes).
        assert!(worst.iter().all(|name| escaped(name) == 66), "{worst:?}");
        let counters: BTreeMap<String, i32> =
            worst.into_iter().map(|name| (name, MAX_TOTAL)).collect();
        assert_eq!(counters.len(), MAX_PLAYER_COUNTERS, "distinct names");
        counters
    }

    /// The costliest legal counters a card may carry: `MAX_CARD_COUNTERS` distinct names at the
    /// highest total. A name new on a card is held to a player counter's bounds
    /// (`players::counter_name_fits`: `MAX_COUNTER_NAME` characters and
    /// `MAX_PLAYER_COUNTER_NAME_BYTES` bytes), so the costliest names are
    /// [`worst_player_counters`]' — a card's keeps its case, which costs JSON nothing.
    pub(in crate::mcp::tools::play) fn worst_counters() -> BTreeMap<String, i32> {
        use crate::play::types::{MAX_CARD_COUNTERS, MAX_PLAYER_COUNTERS};
        assert_eq!(
            MAX_CARD_COUNTERS, MAX_PLAYER_COUNTERS,
            "one shape serves both bounds"
        );
        let counters = worst_player_counters();
        assert_eq!(counters.len(), MAX_CARD_COUNTERS, "distinct names");
        counters
    }

    #[test]
    fn the_table_shows_designations_flags_casts_and_counters_off_the_battlefield() {
        let mut exiled = view(5, 2, Zone::Exile, Some(def("Suspended", "t")));
        exiled.counters.insert("time".to_string(), 3);
        let mut general = view(6, 1, Zone::Command, Some(def("General", "t")));
        general.commander_casts = 2;
        let mut theirs = seat(1, Some(vec![]), vec![]);
        theirs.command = vec![6];
        theirs.counters.insert("rad".to_string(), 4);
        let mut mine = seat(2, Some(vec![]), vec![]);
        mine.exile = vec![5];
        mine.flags = vec![SeatFlag::CitysBlessing];
        let mut snap = snapshot(vec![exiled, general], vec![theirs, mine], 1);
        snap.table = TableState {
            monarch: Some(1),
            initiative: None,
            day_night: Some(DayNight::Day),
        };
        let json = serde_json::to_value(table(&snap, LogWindow::newest(5), true)).unwrap();
        assert_eq!(json["monarch"], 1);
        assert!(json.get("initiative").is_none());
        assert_eq!(json["day_night"], "day");
        assert_eq!(json["seats"][0]["counters"]["rad"], 4);
        assert_eq!(json["seats"][0]["command"][0]["commander_casts"], 2);
        assert_eq!(
            json["seats"][1]["flags"],
            serde_json::json!(["citys_blessing"])
        );
        assert_eq!(json["seats"][1]["exile"][0]["counters"]["time"], 3);
        // Unset, they are simply absent.
        assert!(json["seats"][0].get("flags").is_none());
        assert!(
            json["seats"][1]["exile"][0]
                .get("commander_casts")
                .is_none()
        );
    }

    #[test]
    fn a_huge_board_is_cut_to_the_cap_and_every_cut_is_counted() {
        // Six seats with hundreds of permanents each — far past what steps 1–4 can save.
        let long = "x".repeat(MAX_CARD_TEXT);
        let mut cards = Vec::new();
        let mut seats = Vec::new();
        for seat_id in 1..=6 {
            let mut battlefield = Vec::new();
            let mut hand = Vec::new();
            for n in 0..350u32 {
                let id = seat_id as u32 * 10_000 + n;
                let name = format!("Token Creature Number {n} Of Seat {seat_id}");
                let mut card = view(id, seat_id, Zone::Battlefield, Some(def(&name, &long)));
                // Counters on every card, and a commander's cast count.
                card.counters = worst_counters();
                card.commander_casts = 99;
                cards.push(card);
                battlefield.push(id);
            }
            if seat_id == 2 {
                for n in 0..7u32 {
                    let id = 90_000 + n;
                    cards.push(view(id, 2, Zone::Hand, Some(def(&format!("H{n}"), &long))));
                    hand.push(id);
                }
            }
            // #793's worst case beside ours: a companion in every command zone (counters on it
            // — it is a public zone), and a full sideboard — listed card by card for your own
            // seat (a commander parked there keeps its casts), a count for everyone else's.
            let companion_id = seat_id as u32 * 10_000 + 9_000;
            let mut companion_def = def(&format!("Companion Of Seat {seat_id}"), &long);
            companion_def.is_companion = true;
            let mut companion = view(companion_id, seat_id, Zone::Command, Some(companion_def));
            companion.counters = worst_counters();
            cards.push(companion);
            let mut sideboard = Vec::new();
            if seat_id == 2 {
                for n in 0..15u32 {
                    let id = 95_000 + n;
                    let mut card = view(id, 2, Zone::Sideboard, Some(def(&format!("S{n}"), &long)));
                    card.commander_casts = 99;
                    cards.push(card);
                    sideboard.push(id);
                }
            }
            // #795's worst case beside both: a whole 30-card library top shown, under the
            // standing reveal — a commander shuffled in keeps (and shows) its casts there; a
            // library card carries no counters.
            let mut library_top = Vec::new();
            for n in 0..30u32 {
                let id = seat_id as u32 * 10_000 + 5_000 + n;
                let name = format!("A Revealed Card With A Rather Long Name {n} Of Seat {seat_id}");
                let mut card = view(id, seat_id, Zone::Library, Some(def(&name, &long)));
                card.revealed = true;
                card.commander_casts = 99;
                cards.push(card);
                library_top.push(id);
            }
            let mut one = seat(seat_id, Some(hand), battlefield);
            one.command = vec![companion_id];
            one.sideboard_count = if seat_id == 2 { 15 } else { 60 };
            one.sideboard = sideboard;
            one.library_top = library_top;
            one.keeps_top_revealed = true;
            // The most player counters a seat may hold, each the costliest legal name, and
            // every flag.
            one.counters = worst_player_counters();
            one.flags = vec![SeatFlag::CitysBlessing];
            one.commander_damage = (1..=6).map(|from| (from, 9999)).collect();
            seats.push(one);
        }
        let mut snapshot = snapshot(cards, seats, 50);
        snapshot.table = TableState {
            monarch: Some(1),
            initiative: Some(2),
            day_night: Some(DayNight::Night),
        };
        let table = table(&snapshot, LogWindow::newest(MAX_LOG_ENTRIES), true);
        let size = size_of(&table);
        assert!(size <= MAX_TABLE_BYTES, "{size}");
        // Every shedding step ran, and the last one named its counts.
        for step in ["rules text", "older log", "graveyard", "mana costs"] {
            assert!(
                table.omitted.iter().any(|o| o.starts_with(step)),
                "{step}: {:?}",
                table.omitted
            );
        }
        let cuts: Vec<&String> = table
            .omitted
            .iter()
            .filter(|o| o.contains("cards shown"))
            .collect();
        assert!(!cuts.is_empty());
        for cut in &cuts {
            assert!(cut.contains(" of 350 cards shown"), "{cut}");
        }
        // The other seats' battlefields go first: your own hand is untouched.
        let you = table.seats.iter().find(|s| s.is_you).unwrap();
        assert_eq!(you.hand.len(), 7);
        assert!(!cuts.iter().any(|c| c.contains("hand")));

        // A library top cut to fit is counted too, its top card kept.
        for seat in &table.seats {
            if let Some(top) = seat.library_top.first() {
                assert_eq!(top.id, seat.seat_id as u32 * 10_000 + 5_000);
            }
            if seat.library_top.len() < 30 {
                let note = format!("seat {}'s revealed library top: ", seat.seat_id);
                assert!(
                    table.omitted.iter().any(|o| o.starts_with(&note)),
                    "{:?}",
                    table.omitted
                );
            }
        }

        // And a smaller budget (beside a peek) is a hard cap too.
        for budget in [MAX_TABLE_BYTES - MAX_PEEK_BYTES, 8 * 1024] {
            let squeezed =
                table_within(&snapshot, LogWindow::newest(MAX_LOG_ENTRIES), budget, true);
            assert!(
                size_of(&squeezed) <= budget,
                "{budget}: {}",
                size_of(&squeezed)
            );
        }
    }

    /// Six seats, each showing a whole 30-card revealed library top (long names and rules text)
    /// beside a crowded battlefield, and a log of the longest library-move lines.
    fn revealed_board(battlefield_per_seat: u32) -> Snapshot {
        let long = "x".repeat(MAX_CARD_TEXT);
        let mut cards = Vec::new();
        let mut seats = Vec::new();
        for seat_id in 1..=6 {
            let mut top = Vec::new();
            for n in 0..30u32 {
                let id = seat_id as u32 * 10_000 + n;
                let name = format!("A Revealed Card With A Rather Long Name {n} Of Seat {seat_id}");
                let mut card = view(id, seat_id, Zone::Library, Some(def(&name, &long)));
                card.revealed = true;
                cards.push(card);
                top.push(id);
            }
            let mut battlefield = Vec::new();
            for n in 0..battlefield_per_seat {
                let id = seat_id as u32 * 10_000 + 1_000 + n;
                cards.push(view(
                    id,
                    seat_id,
                    Zone::Battlefield,
                    Some(def(&format!("Permanent {n}"), &long)),
                ));
                battlefield.push(id);
            }
            let mut one = seat(seat_id, Some(Vec::new()), battlefield);
            one.library_top = top;
            seats.push(one);
        }
        let mut snap = snapshot(cards, seats, 50);
        // The longest line a library move can write: ten long names and a count.
        let names: Vec<String> = (0..10).map(|n| format!("{n}{}", "N".repeat(140))).collect();
        for line in &mut snap.log {
            line.text = format!(
                "Seat 1 put the top 30 cards of their library into their graveyard: {} and 20 more",
                names.join(", ")
            );
        }
        snap
    }

    #[test]
    fn revealed_library_tops_are_listed_and_held_to_the_cap() {
        // A small board: every revealed card is there, top first, by name.
        let snap = revealed_board(2);
        let table = table(&snap, LogWindow::newest(DEFAULT_LOG_ENTRIES), true);
        assert!(size_of(&table) <= MAX_TABLE_BYTES, "{}", size_of(&table));
        let first = &table.seats[0];
        assert!(!first.library_top.is_empty());
        assert_eq!(first.library_top[0].id, 10_000, "the top card first");
        assert!(first.library_top[0].name.starts_with("A Revealed Card"));
        assert_eq!(first.library_count, 50);

        // A crowded one, at full size and squeezed beside a peek: a hard cap either way, every
        // cut counted, and a cut library top keeps its top card.
        let snap = revealed_board(300);
        for budget in [MAX_TABLE_BYTES, MAX_TABLE_BYTES - MAX_PEEK_BYTES, 8 * 1024] {
            let table = table_within(&snap, LogWindow::newest(MAX_LOG_ENTRIES), budget, true);
            assert!(size_of(&table) <= budget, "{budget}: {}", size_of(&table));
            for seat in &table.seats {
                if let Some(top) = seat.library_top.first() {
                    assert_eq!(top.id, seat.seat_id as u32 * 10_000);
                }
                if seat.library_top.len() < 30 {
                    let note = format!("seat {}'s revealed library top: ", seat.seat_id);
                    assert!(
                        table.omitted.iter().any(|o| o.starts_with(&note)),
                        "{budget}: {:?}",
                        table.omitted
                    );
                }
            }
        }
    }

    #[test]
    fn visible_hand_cards_beside_revealed_tops_and_sideboards_stay_within_the_cap() {
        // The revealed board, plus every other seat's whole 30-card hand visible to the viewer
        // (seat 2) — half revealed to the table, half shown to it alone — and a sideboard each.
        let long = "x".repeat(MAX_CARD_TEXT);
        let mut snap = revealed_board(300);
        for seat in snap.seats.iter_mut() {
            seat.sideboard_count = 15;
            if seat.id == 2 {
                continue;
            }
            let mut hand = Vec::new();
            for n in 0..30u32 {
                let id = seat.id as u32 * 10_000 + 5_000 + n;
                let name = format!("A Shown Hand Card With A Long Name {n} Of Seat {}", seat.id);
                let mut card = view(id, seat.id, Zone::Hand, Some(def(&name, &long)));
                if n % 2 == 0 {
                    card.revealed = true;
                } else {
                    card.shown_to = vec![2];
                }
                snap.cards.push(card);
                hand.push(id);
            }
            seat.hand_count = 30;
            seat.hand = Some(hand);
        }
        for budget in [MAX_TABLE_BYTES, MAX_TABLE_BYTES - MAX_PEEK_BYTES, 8 * 1024] {
            let table = table_within(&snap, LogWindow::newest(MAX_LOG_ENTRIES), budget, true);
            assert!(size_of(&table) <= budget, "{budget}: {}", size_of(&table));
            for seat in table.seats.iter().filter(|s| s.seat_id != 2) {
                assert_eq!((seat.hand_count, seat.sideboard_count), (30, 15));
                // Whatever survives keeps its marker: revealed, or shown to this seat alone.
                for card in &seat.hand {
                    assert!(
                        card.revealed != (card.shown_to == [2]),
                        "{budget}: {card:?}"
                    );
                }
                if seat.hand.len() < 30 {
                    let note = format!("seat {}'s hand: ", seat.seat_id);
                    assert!(
                        table.omitted.iter().any(|o| o.starts_with(&note)),
                        "{budget}: {:?}",
                        table.omitted
                    );
                }
            }
        }
        // The summary carries only the count of them, a fixed-size number.
        let brief = super::super::summary::summary(&snap, LogWindow::newest(MAX_LOG_ENTRIES));
        assert!(
            brief
                .seats
                .iter()
                .all(|s| s.visible_hand_count == if s.is_you { 0 } else { 30 })
        );
    }

    #[test]
    fn a_whole_library_search_is_cut_to_its_cap_keeping_the_top() {
        let long_name = "An Extraordinarily Long Card Name That Goes On And On, the Unending";
        let cards: Vec<CardView> = (0..400u32)
            .map(|id| {
                view(
                    id,
                    2,
                    Zone::Library,
                    Some(def(&format!("{long_name} {id}"), "t")),
                )
            })
            .collect();
        let peek = PlayPeek::from(&Peek {
            cards,
            kind: PeekKind::SearchLibrary,
        });
        assert!(size_of(&peek) <= MAX_PEEK_BYTES, "{}", size_of(&peek));
        assert_eq!(peek.total, 400);
        assert!(peek.cards.len() < 400 && !peek.cards.is_empty());
        assert_eq!(peek.cards[0].id, 0, "the top of the library is kept");
        let note = peek.omitted.last().unwrap();
        assert!(
            note.contains(&format!("first {} (of 400)", peek.cards.len())),
            "{note}"
        );
    }

    /// A three-seat game through the real engine: seat 10 (the user) shows its hand to seat 11
    /// and reveals one card to the table; seat 12 is an assistant that was shown nothing.
    fn shown_and_revealed() -> (crate::play::types::RoomState, Vec<CardId>) {
        use crate::play::engine;
        use crate::play::rng::PlayRng;
        use crate::play::types::Action;

        let seats = (0..3)
            .map(|i| {
                let deck = (0..10).map(|n| def(&format!("C{i}-{n}"), "text")).collect();
                engine::new_seat_state(10 + i, i, format!("S{i}"), i == 0, deck, None, 20)
            })
            .collect();
        let mut state = engine::new_room_state("constructed", 20, seats);
        let mut rng = PlayRng::seeded(3);
        let at = chrono::Utc::now();
        engine::start_game(&mut state, &mut rng, at).unwrap();
        let hand = state.seats[0].hand.clone();
        let show = Action::ShowHand {
            seat: 11,
            cards: None,
            shown: true,
        };
        engine::apply(&mut state, 10, show, &mut rng, at).unwrap();
        let reveal = Action::Reveal {
            card: hand[0],
            revealed: true,
        };
        engine::apply(&mut state, 10, reveal, &mut rng, at).unwrap();
        (state, hand)
    }

    #[test]
    fn the_assistant_sees_only_what_was_revealed_or_shown_to_its_own_seat() {
        use crate::play::view::snapshot_for;

        let (state, hand) = shown_and_revealed();
        let full = LogWindow::newest(DEFAULT_LOG_ENTRIES);

        // An assistant at seat 12 was shown nothing: only the card revealed to the table, and
        // nothing about who else saw it — no more than `snapshot_for(state, Some(12))` gives.
        let at_twelve = table(&snapshot_for(&state, Some(12)), full, true);
        let user = &at_twelve.seats[0];
        assert_eq!(user.hand_count, 7);
        assert_eq!(user.hand.len(), 1);
        assert_eq!(user.hand[0].id, hand[0]);
        assert!(user.hand[0].revealed && user.hand[0].shown_to.is_empty());
        let json = serde_json::to_string(&at_twelve).unwrap();
        for id in &hand[1..] {
            let name = &state.cards[id].def.name;
            assert!(
                !json.contains(&format!("\"{name}\"")),
                "{name} leaked to seat 12"
            );
        }
        assert!(!json.contains("\"shown_to\""), "{json}");
        let brief = super::super::summary::summary(&snapshot_for(&state, Some(12)), full);
        assert_eq!(brief.seats[0].visible_hand_count, 1);

        // An assistant at seat 11 was shown the whole hand: every card, marked shown to it.
        let at_eleven = table(&snapshot_for(&state, Some(11)), full, true);
        let user = &at_eleven.seats[0];
        assert_eq!(user.hand.len(), 7);
        assert!(user.hand.iter().all(|c| c.shown_to == [11]));
        assert!(user.hand[0].revealed && !user.hand[1].revealed);
        let brief = super::super::summary::summary(&snapshot_for(&state, Some(11)), full);
        assert_eq!(brief.seats[0].visible_hand_count, 7);
        assert_eq!(brief.seats[1].visible_hand_count, 0, "its own seat");

        // The owner's own cards carry the whole list.
        let at_ten = table(&snapshot_for(&state, Some(10)), full, true);
        assert!(at_ten.seats[0].hand.iter().all(|c| c.shown_to == [11]));
    }

    #[test]
    fn a_look_at_the_top_keeps_text_and_a_search_does_not() {
        let cards = vec![view(5, 2, Zone::Library, Some(def("Top", "top text")))];
        let look = PlayPeek::from(&Peek {
            cards: cards.clone(),
            kind: PeekKind::LookTop,
        });
        assert_eq!(look.cards[0].text.as_deref(), Some("top text"));
        let search = PlayPeek::from(&Peek {
            cards,
            kind: PeekKind::SearchLibrary,
        });
        assert!(search.cards[0].text.is_none());
        assert_eq!(search.cards[0].name, "Top");
    }

    /// A face-down card in exile, as the assistant seat is shown it through the real engine
    /// and view: a "face-down card" with no name, catalog id or text unless the assistant is
    /// its `visible_to` seat — and who may look rides along either way.
    #[test]
    fn a_face_down_exiled_card_shows_only_to_the_seat_that_may_look() {
        use crate::play::engine;
        use crate::play::rng::PlayRng;
        use crate::play::types::Action;
        use crate::play::view as play_view;

        const USER: SeatId = 1;
        const ASSISTANT: SeatId = 2;
        let deck = |seat: SeatId| -> Vec<CardDef> {
            (0..10)
                .map(|n| def(&format!("Secret{seat}x{n}"), "hidden text"))
                .collect()
        };
        let seats = vec![
            engine::new_seat_state(USER, 0, "User".into(), true, deck(USER), None, 20),
            engine::new_seat_state(ASSISTANT, 1, "Bot".into(), false, deck(ASSISTANT), None, 20),
        ];
        let mut state = engine::new_room_state("constructed", 20, seats);
        let mut rng = PlayRng::seeded(3);
        engine::start_game(&mut state, &mut rng, chrono::Utc::now()).expect("start");
        let mut apply = |state: &mut crate::play::types::RoomState, actor, action| {
            engine::apply(state, actor, action, &mut rng, chrono::Utc::now()).expect("accepted")
        };

        // The user foretells a card: the assistant sees an id, never the card.
        let old = state.seats[0].hand[0];
        let name = state.cards[&old].def.name.clone();
        let out = apply(
            &mut state,
            USER,
            Action::MoveCard {
                card: old,
                zone: Zone::Exile,
                placement: None,
                x: None,
                y: None,
                face_down: Some(true),
                face: None,
            },
        );
        let id = state.seats[0].exile[0];
        assert_ne!(id, old);
        // Say it is a commander cast three times (the count survives the re-mint and every
        // move): a cast count would say "this is a commander", so it is hidden too.
        state.cards.get_mut(&id).expect("exiled").commander_casts = 3;
        let snapshot = play_view::snapshot_for(&state, Some(ASSISTANT));
        let table = super::table(&snapshot, LogWindow::newest(5), true);
        let user = &table.seats[0];
        let exiled = &user.exile.as_ref().expect("exile listed")[0];
        assert_eq!(exiled.id, id);
        assert_eq!(exiled.name, HIDDEN_CARD);
        assert!(exiled.face_down && exiled.card_id.is_none() && exiled.text.is_none());
        assert_eq!(exiled.visible_to, Some(USER));
        let json = serde_json::to_string(&table).expect("json");
        assert!(
            !json.contains(&name) && !json.contains(&format!("id-{name}")),
            "{json}"
        );
        assert!(json.contains("\"visible_to\":1"), "{json}");
        assert_eq!(exiled.commander_casts, 0);
        assert!(!json.contains("commander_casts"), "{json}");
        // Its own patch of that move, in brief: the card as an id — and never the old hand id,
        // which the assistant's view never held (telling it would link the two).
        let patch = play_view::patch_for(&state, &out.changes, Some(ASSISTANT));
        let brief = super::super::summary::move_summary(
            &snapshot,
            std::slice::from_ref(&patch),
            LogWindow::newest(5),
            MAX_TABLE_BYTES,
        );
        assert!(!brief.removed_card_ids.as_ref().expect("ids").contains(&old));
        let changed = brief.changed_cards.as_ref().expect("cards");
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].card.name, HIDDEN_CARD);
        assert!(!serde_json::to_string(&brief).expect("json").contains(&name));

        // The user lets the assistant look: now it sees the card, by name and catalog id.
        let out = apply(
            &mut state,
            USER,
            Action::LetLook {
                card: id,
                seat: Some(ASSISTANT),
            },
        );
        let snapshot = play_view::snapshot_for(&state, Some(ASSISTANT));
        let table = super::table(&snapshot, LogWindow::newest(5), true);
        let exiled = &table.seats[0].exile.as_ref().expect("exile listed")[0];
        assert_eq!(exiled.name, name);
        assert_eq!(
            exiled.card_id.as_deref(),
            Some(format!("id-{name}").as_str())
        );
        assert_eq!(exiled.visible_to, Some(ASSISTANT));
        assert_eq!(exiled.commander_casts, 3, "the looker sees the whole card");
        let patch = play_view::patch_for(&state, &out.changes, Some(ASSISTANT));
        let brief = super::super::summary::move_summary(
            &snapshot,
            std::slice::from_ref(&patch),
            LogWindow::newest(5),
            MAX_TABLE_BYTES,
        );
        let changed = brief.changed_cards.as_ref().expect("cards");
        assert_eq!(changed[0].card.name, name);
        assert_eq!(changed[0].seat_id, USER, "still in its owner's exile");
        // The user's own view of its card is now the id alone.
        let users = play_view::snapshot_for(&state, Some(USER));
        let theirs = users.cards.iter().find(|c| c.id == id).expect("listed");
        assert!(theirs.def.is_none());

        // The assistant hands the look on to nobody: it is a face-down card again.
        apply(
            &mut state,
            ASSISTANT,
            Action::LetLook {
                card: id,
                seat: None,
            },
        );
        let snapshot = play_view::snapshot_for(&state, Some(ASSISTANT));
        let table = super::table(&snapshot, LogWindow::newest(5), true);
        let exiled = &table.seats[0].exile.as_ref().expect("exile listed")[0];
        assert_eq!(exiled.name, HIDDEN_CARD);
        assert_eq!(exiled.visible_to, None);
        let json = serde_json::to_string(&table).expect("json");
        assert!(!json.contains(&name), "{json}");
        assert!(!json.contains("commander_casts"), "{json}");
    }

    #[test]
    fn your_sideboard_is_listed_another_seats_is_a_count_and_a_companion_is_flagged() {
        // What the view sends seat 2: its own sideboard's ids and cards; seat 1's sideboard as
        // a count only (no ids, no cards); seat 1's companion in the command zone.
        let mut companion = def("Lurrus", "companion text");
        companion.is_companion = true;
        let cards = vec![
            view(50, 2, Zone::Sideboard, Some(def("Wish Target", "w"))),
            view(51, 2, Zone::Sideboard, Some(def("Lesson", "l"))),
            view(60, 1, Zone::Command, Some(companion)),
        ];
        let mut theirs = seat(1, Some(vec![]), vec![]);
        theirs.command = vec![60];
        theirs.sideboard_count = 15;
        let mut mine = seat(2, Some(vec![]), vec![]);
        mine.sideboard = vec![50, 51];
        mine.sideboard_count = 2;
        let table = table(
            &snapshot(cards, vec![theirs, mine], 0),
            LogWindow::newest(DEFAULT_LOG_ENTRIES),
            true,
        );
        let json = serde_json::to_value(&table).unwrap();
        let (theirs, mine) = (&json["seats"][0], &json["seats"][1]);
        assert_eq!(theirs["sideboard_count"], 15);
        assert!(theirs.get("sideboard").is_none(), "{theirs}");
        assert_eq!(theirs["command"][0]["name"], "Lurrus");
        assert_eq!(theirs["command"][0]["companion"], true);
        assert!(theirs["command"][0].get("commander").is_none());
        assert_eq!(mine["sideboard_count"], 2);
        let listed: Vec<u64> = mine["sideboard"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_u64().unwrap())
            .collect();
        assert_eq!(listed, [50, 51]);
        assert_eq!(mine["sideboard"][0]["name"], "Wish Target");
        assert!(mine["sideboard"][0].get("text").is_none(), "no rules text");

        // A seat with no sideboard says nothing about one.
        let bare = table_within(
            &snapshot(Vec::new(), vec![seat(1, Some(vec![]), vec![])], 0),
            LogWindow::newest(0),
            MAX_TABLE_BYTES,
            true,
        );
        let json = serde_json::to_value(&bare).unwrap();
        assert!(json["seats"][0].get("sideboard_count").is_none());
    }

    /// A table that is all your own hand and sideboard (long names, no text or stats, so
    /// steps 1–4 shed nothing from them) beside two short opponent permanents.
    fn hand_and_sideboard_table() -> Snapshot {
        let bare = |name: &str| {
            let mut card = def(name, "");
            card.faces[0] = CardFace {
                name: name.to_string(),
                mana_cost: None,
                type_line: None,
                oracle_text: None,
                power: None,
                toughness: None,
                loyalty: None,
            };
            card
        };
        let mut cards = vec![
            view(1, 1, Zone::Battlefield, Some(bare("B0"))),
            view(2, 1, Zone::Battlefield, Some(bare("B1"))),
        ];
        let theirs = seat(1, Some(Vec::new()), vec![1, 2]);
        let mut mine = seat(2, Some(Vec::new()), Vec::new());
        for n in 0..20u32 {
            let id = 90_000 + n;
            let name = format!("A Hand Card With A Rather Long Name To Weigh It Down {n}");
            cards.push(view(id, 2, Zone::Hand, Some(bare(&name))));
            mine.hand.as_mut().unwrap().push(id);
        }
        mine.hand_count = 20;
        for n in 0..30u32 {
            let id = 95_000 + n;
            let name = format!("A Sideboard Card With A Rather Long Name To Weigh It {n}");
            cards.push(view(id, 2, Zone::Sideboard, Some(bare(&name))));
            mine.sideboard.push(id);
        }
        mine.sideboard_count = 30;
        snapshot(cards, vec![theirs, mine], 0)
    }

    #[test]
    fn a_huge_board_cuts_your_sideboard_before_your_hand_and_counts_it() {
        let snapshot = hand_and_sideboard_table();
        let window = LogWindow::newest(0);
        let whole = table_within(&snapshot, window, usize::MAX, true);
        let you = whole.seats.iter().find(|s| s.is_you).unwrap();
        assert_eq!((you.hand.len(), you.sideboard.len()), (20, 30));
        assert!(whole.omitted.is_empty());
        let (full, sideboard, hand) =
            (size_of(&whole), size_of(&you.sideboard), size_of(&you.hand));

        // A budget a third of the sideboard under the table: the sideboard is cut (and named,
        // with its count), the hand is whole.
        let budget = full - sideboard / 3;
        let squeezed = table_within(&snapshot, window, budget, true);
        assert!(size_of(&squeezed) <= budget, "{}", size_of(&squeezed));
        let you = squeezed.seats.iter().find(|s| s.is_you).unwrap();
        let shown = you.sideboard.len();
        assert!(0 < shown && shown < 30, "{shown}");
        assert!(
            squeezed
                .omitted
                .contains(&format!("seat 2's sideboard: {shown} of 30 cards shown")),
            "{:?}",
            squeezed.omitted
        );
        assert_eq!(you.sideboard_count, 30, "the count survives every cut");
        assert_eq!(
            you.hand.len(),
            20,
            "the hand is whole while the sideboard lasts"
        );
        assert!(!squeezed.omitted.iter().any(|o| o.contains("hand")));
        assert!(squeezed.seats[0].battlefield.is_empty(), "cut before yours");

        // Tighter — past the whole sideboard and into half the hand: the hand is cut only once
        // the sideboard list is empty.
        let budget = full - sideboard - hand / 2;
        let tighter = table_within(&snapshot, window, budget, true);
        assert!(size_of(&tighter) <= budget, "{}", size_of(&tighter));
        let you = tighter.seats.iter().find(|s| s.is_you).unwrap();
        assert!(you.sideboard.is_empty());
        assert_eq!(you.sideboard_count, 30);
        let held = you.hand.len();
        assert!(0 < held && held < 20, "{held}");
        for note in [
            "seat 2's sideboard: 0 of 30 cards shown".to_string(),
            format!("seat 2's hand: {held} of 20 cards shown"),
        ] {
            assert!(tighter.omitted.contains(&note), "{:?}", tighter.omitted);
        }

        // A 48 KiB answer keeps both whole.
        let roomy = table(&snapshot, LogWindow::newest(MAX_LOG_ENTRIES), true);
        let you = roomy.seats.iter().find(|s| s.is_you).unwrap();
        assert_eq!((you.hand.len(), you.sideboard.len()), (20, 30));
    }

    fn basic(name: &str) -> CardDef {
        let mut land = def(name, &format!("({{T}}: Add {{{}}}.)", &name[..1]));
        land.faces[0].type_line = Some(format!("Basic Land — {name}"));
        land.faces[0].mana_cost = None;
        land.faces[0].power = None;
        land.faces[0].toughness = None;
        land
    }

    #[test]
    fn a_basic_land_never_carries_text() {
        let forest = view(1, 2, Zone::Battlefield, Some(basic("Forest")));
        assert!(PlayCard::from_view(&forest, true).text.is_none());
        // A snow basic too; a nonbasic land keeps its text.
        let mut snow = basic("Island");
        snow.faces[0].type_line = Some("Basic Snow Land — Island".to_string());
        assert!(
            PlayCard::from_view(&view(2, 2, Zone::Hand, Some(snow)), true)
                .text
                .is_none()
        );
        let mut dual = def("Grove", "({T}: Add {G} or {W}.)");
        dual.faces[0].type_line = Some("Land — Forest Plains".to_string());
        assert!(
            PlayCard::from_view(&view(3, 2, Zone::Hand, Some(dual)), true)
                .text
                .is_some()
        );
        // And a look at the top of the library follows the same rule.
        let look = PlayPeek::from(&Peek {
            cards: vec![view(4, 2, Zone::Library, Some(basic("Forest")))],
            kind: PeekKind::LookTop,
        });
        assert!(look.cards[0].text.is_none());
    }

    #[test]
    fn rules_text_is_given_once_per_distinct_card_face() {
        // The assistant's hand: two Bears; its battlefield: a third Bear and an Elf; the
        // user's battlefield: a fourth Bear (another seat, same card) and a flipped Bear.
        let mut flipped = view(6, 1, Zone::Battlefield, Some(def("Bear", "bear text")));
        flipped.def.as_mut().unwrap().faces.push(CardFace {
            name: "Bear, Flipped".to_string(),
            mana_cost: None,
            type_line: Some("Creature — Bear".to_string()),
            oracle_text: Some("back text".to_string()),
            power: None,
            toughness: None,
            loyalty: None,
        });
        flipped.face_index = 1;
        let cards = vec![
            view(1, 2, Zone::Hand, Some(def("Bear", "bear text"))),
            view(2, 2, Zone::Hand, Some(def("Bear", "bear text"))),
            view(3, 2, Zone::Battlefield, Some(def("Bear", "bear text"))),
            view(4, 2, Zone::Battlefield, Some(def("Elf", "elf text"))),
            view(5, 1, Zone::Battlefield, Some(def("Bear", "bear text"))),
            flipped,
        ];
        let seats = vec![
            seat(1, Some(vec![]), vec![5, 6]),
            seat(2, Some(vec![1, 2]), vec![3, 4]),
        ];
        let snap = snapshot(cards, seats, 0);
        let table = table(&snap, LogWindow::newest(0), true);
        let texts: Vec<(CardId, Option<&str>)> = table
            .seats
            .iter()
            .flat_map(|s| s.hand.iter().chain(s.battlefield.iter()))
            .map(|c| (c.id, c.text.as_deref()))
            .collect();
        // Reading order: seat 1 (battlefield 5, 6), then seat 2 (hand 1, 2, battlefield 3, 4).
        assert_eq!(
            texts,
            [
                (5, Some("bear text")),
                (6, Some("back text")),
                (1, None),
                (2, None),
                (3, None),
                (4, Some("elf text")),
            ]
        );
        assert!(table.omitted.is_empty());

        // card_text false: no text at all, every other detail kept, and no note about it.
        let bare = table_within(&snap, LogWindow::newest(0), MAX_TABLE_BYTES, false);
        let all: Vec<&PlayCard> = bare
            .seats
            .iter()
            .flat_map(|s| s.hand.iter().chain(s.battlefield.iter()))
            .collect();
        assert_eq!(all.len(), 6);
        assert!(all.iter().all(|c| c.text.is_none()));
        assert!(all.iter().all(|c| c.type_line.is_some()));
        assert!(
            all.iter()
                .filter(|c| c.id != 6)
                .all(|c| c.mana_cost.is_some())
        );
        assert!(bare.omitted.is_empty(), "{:?}", bare.omitted);
    }

    #[test]
    fn a_table_without_text_still_sheds_to_its_cap_and_never_claims_a_text_cut() {
        let (cards, seats) = oversized_board();
        let snap = snapshot(cards, seats, 50);
        let bare = table_within(&snap, LogWindow::newest(MAX_LOG_ENTRIES), 8 * 1024, false);
        assert!(size_of(&bare) <= 8 * 1024, "{}", size_of(&bare));
        assert!(!bare.omitted.iter().any(|o| o.starts_with("rules text")));
        assert!(bare.omitted.iter().any(|o| o.starts_with("graveyard")));
    }
}
