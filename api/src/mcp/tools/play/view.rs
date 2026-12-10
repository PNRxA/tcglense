//! The compact shapes the play tools answer with, built **only** from what `view.rs` already
//! decided the assistant seat may see — a [`Snapshot`] with that seat as the viewer, a [`Peek`]
//! answered to that seat, or the lobby's [`RoomSummary`]. Nothing here reads a `RoomState`, so
//! nothing here can widen what the seat sees: a library is a count, another seat's hand is a
//! count plus what it revealed, and a face-down card someone else controls has no name.
//!
//! What a viewer may see is the view's call; how much of it fits is this file's: the table is
//! answered within [`MAX_TABLE_BYTES`], shedding detail in a fixed order (rules text first,
//! then the older log, then the graveyard and exile lists, which become counts) and naming
//! every cut in `omitted`. Pure: no I/O, unit-tested below.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::play::types::{
    CardId, CardView, LogEntry, Peek, PeekKind, RoomStatus, RoomSummary, SeatId, SeatSnapshot,
    SeatView, Snapshot, Zone,
};

/// The most bytes a table read's JSON may take (the whole answer stays a little above it).
pub const MAX_TABLE_BYTES: usize = 48 * 1024;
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
    #[serde(skip_serializing_if = "is_false")]
    pub token: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub commander: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub counters: BTreeMap<String, i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attached_to: Option<CardId>,
    /// The seat controlling it, when that is not its owner (gained control).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller: Option<SeatId>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

impl PlayCard {
    /// `view` as the seat was shown it. A view with no `def` is a card this seat may not
    /// identify (a face-down permanent someone else controls): an id and its public state only.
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
            token: false,
            commander: false,
            counters: view.counters.clone(),
            attached_to: view.attached_to,
            controller: (view.controller != view.owner).then_some(view.controller),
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
        if let Some(face) = face {
            card.mana_cost = face.mana_cost.clone().filter(|c| !c.is_empty());
            card.type_line = face.type_line.clone();
            card.stats = match (&face.power, &face.toughness, &face.loyalty) {
                (Some(p), Some(t), _) => Some(format!("{p}/{t}")),
                (_, _, Some(loyalty)) => Some(format!("loyalty {loyalty}")),
                _ => None,
            };
            if with_text {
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
    /// poison / energy / experience.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub counters: BTreeMap<String, i32>,
    /// Commander damage this seat has taken, by the seat id whose commander dealt it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub commander_damage: BTreeMap<SeatId, i32>,
    /// Conceded or out of the game.
    #[serde(skip_serializing_if = "is_false")]
    pub out: bool,
    /// The number of cards in the library — its order and contents are hidden from everyone.
    pub library_count: u32,
    pub hand_count: u32,
    /// Your whole hand, in order; for another seat only the cards it has revealed.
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
}

/// One log line.
#[derive(Debug, Serialize)]
pub struct PlayLogLine {
    pub id: u32,
    /// `action`, `chat` or `system`.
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

/// The table for `snapshot`'s viewer (the assistant seat), within [`MAX_TABLE_BYTES`], with
/// the newest `log_entries` log lines.
pub fn table(snapshot: &Snapshot, log_entries: usize) -> PlayTable {
    let viewer = snapshot.viewer_seat.unwrap_or_default();
    let mut table = build(snapshot, viewer, log_entries, true);
    fit(&mut table, snapshot, viewer);
    table
}

fn build(snapshot: &Snapshot, viewer: SeatId, log_entries: usize, with_text: bool) -> PlayTable {
    let cards: HashMap<CardId, &CardView> = snapshot.cards.iter().map(|c| (c.id, c)).collect();
    let seats = snapshot
        .seats
        .iter()
        .map(|seat| play_seat(seat, viewer, &cards, with_text))
        .collect();
    let from = snapshot.log.len().saturating_sub(log_entries);
    PlayTable {
        version: snapshot.version,
        status: snapshot.status,
        format: snapshot.format.clone(),
        your_seat_id: viewer,
        turn: PlayTurn {
            number: snapshot.turn.number,
            active_seat_id: snapshot.turn.active_seat,
            yours: snapshot.turn.active_seat == Some(viewer),
            phase: snapshot.turn.phase,
        },
        winner: snapshot.winner,
        seats,
        log: snapshot.log[from..].iter().map(PlayLogLine::from).collect(),
        omitted: Vec::new(),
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
        out: seat.out,
        library_count: seat.library_count,
        hand_count: seat.hand_count,
        hand: cards_of(hand_ids, cards, with_text),
        battlefield: cards_of(&seat.battlefield, cards, with_text),
        command: cards_of(&seat.command, cards, with_text),
        graveyard: Some(cards_of(&seat.graveyard, cards, false)),
        graveyard_count: u32::try_from(seat.graveyard.len()).unwrap_or(u32::MAX),
        exile: Some(cards_of(&seat.exile, cards, false)),
        exile_count: u32::try_from(seat.exile.len()).unwrap_or(u32::MAX),
    }
}

fn size_of<T: Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
}

/// Shed detail until the table fits [`MAX_TABLE_BYTES`], naming each cut.
fn fit(table: &mut PlayTable, snapshot: &Snapshot, viewer: SeatId) {
    if size_of(table) <= MAX_TABLE_BYTES {
        return;
    }
    // 1. Rules text: every card keeps its card_id, so get_card reads it back.
    let log = table.log.len();
    *table = build(snapshot, viewer, log, false);
    table
        .omitted
        .push("rules text (read a card's with get_card and its card_id)".to_string());
    if size_of(table) <= MAX_TABLE_BYTES {
        return;
    }
    // 2. The older log.
    let keep = log.min(ACTION_LOG_ENTRIES);
    if table.log.len() > keep {
        table.log.drain(..table.log.len() - keep);
        table.omitted.push("older log lines".to_string());
        if size_of(table) <= MAX_TABLE_BYTES {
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
}

/// A private look at library cards — answered only to the call that asked for it.
#[derive(Debug, Serialize)]
pub struct PlayPeek {
    /// `look_top` (top first) or `search_library` (the whole library, in order).
    pub kind: PeekKind,
    /// Shown only to you; move one with move_library_card, put the top ones back in a chosen
    /// order with reorder_top. Shuffling, drawing or a mulligan forgets them.
    pub cards: Vec<PlayCard>,
}

impl From<&Peek> for PlayPeek {
    fn from(peek: &Peek) -> Self {
        // A whole-library search can be a hundred cards: names, costs and types, no text.
        let with_text = peek.kind == PeekKind::LookTop;
        PlayPeek {
            kind: peek.kind,
            cards: peek
                .cards
                .iter()
                .map(|view| PlayCard::from_view(view, with_text))
                .collect(),
        }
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
mod tests {
    use super::*;
    use crate::play::types::{CardDef, CardFace, LogKind, Phase, TurnState};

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
            counters: BTreeMap::new(),
            x: 0.5,
            y: 0.5,
            attached_to: None,
            power_toughness: None,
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
            connected: true,
            library_count: 50,
            hand_count: 3,
            hand,
            battlefield,
            graveyard: Vec::new(),
            exile: Vec::new(),
            command: Vec::new(),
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
        let table = table(&snapshot(cards, seats, 3), DEFAULT_LOG_ENTRIES);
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

    #[test]
    fn an_oversized_table_sheds_text_then_log_then_piles_and_says_so() {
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
        let seats = vec![one, seat(2, Some(vec![]), vec![])];
        let table = table(&snapshot(cards, seats, 50), MAX_LOG_ENTRIES);
        assert!(size_of(&table) <= MAX_TABLE_BYTES, "{}", size_of(&table));
        assert!(table.omitted.iter().any(|o| o.starts_with("rules text")));
        assert!(table.seats[0].battlefield.iter().all(|c| c.text.is_none()));
        assert_eq!(table.seats[0].graveyard_count, 400);
        // Every battlefield card is still there, by name and id.
        assert_eq!(table.seats[0].battlefield.len(), 120);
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
}
