//! The slim answer both play tools give with `detail: "summary"` — what an assistant playing a
//! whole game in one reply needs between its own full reads: whose turn, every seat's life and
//! card counts, the new log lines, and (after a move) what that move changed.
//!
//! Like [`super::view`], it is built **only** from what the view already decided the assistant
//! seat may see: the [`Snapshot`] with that seat as the viewer, and — for a move — that seat's
//! own [`Patch`] of each move (`view::patch_for` with the actor as viewer, the filter its socket
//! would have got) — a batch's patches folded into their net effect ([`fold_patches`]). Nothing here reads a `RoomState`, so nothing here can widen what the seat
//! sees: a changed card it may not see is a removed id, never a card, and another seat's hand
//! is its count plus `visible_hand_count` — how many of its cards were revealed to the table or
//! shown to this seat (the full table names them), a fixed-size number whatever the hand.
//!
//! It has hard caps of its own, well under the full table's: [`MAX_SUMMARY_BYTES`] for the
//! summary (log text is user-typed chat, so the oldest log lines go first, counted in
//! `omitted`), and [`MAX_MOVE_SUMMARY_BYTES`] for a move's summary with its changed cards (rules
//! text first, then costs/types/stats, then whole cards from the end, counted — with a note
//! to read the whole table instead), and as the very last resort the seats' revealed
//! library-top ids. Pure: no I/O, unit-tested below.

use std::collections::HashMap;

use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;

use crate::play::types::{CardId, CardView, Patch, RoomStatus, SeatFlag, SeatId, Snapshot, Zone};

use super::view::{
    LogWindow, PlayCard, PlayDesignations, PlayLogLine, PlayTurn, TextOnce, designations_of,
    log_lines, recount_missed, size_of, turn_of,
};

/// The most bytes a summary's JSON may take (a two-seat game's is a few hundred bytes before
/// its log).
pub const MAX_SUMMARY_BYTES: usize = 8 * 1024;
/// The most bytes a move's summary may take with its changed cards (an `untap_all` or a mass
/// move can change many cards).
pub const MAX_MOVE_SUMMARY_BYTES: usize = 16 * 1024;
/// Room left for the `omitted` notes a cut writes.
const NOTE_SLACK: usize = 256;

// How much an answer carries: the whole table (`table`) or the slim `summary` (turn, each
// seat's life and card counts, the new log lines, and after a move the cards it changed).
/// "full" (default): the whole table as your seat sees it; "summary": the table in brief.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum PlayDetail {
    #[default]
    Full,
    Summary,
}

/// One seat's header.
#[derive(Debug, Serialize)]
pub struct PlaySeatHeader {
    pub seat_id: SeatId,
    pub name: String,
    #[serde(skip_serializing_if = "is_false")]
    pub is_you: bool,
    pub life: i32,
    pub hand_count: u32,
    /// Another seat's hand cards you may see — revealed to the table, or shown to your seat
    /// alone — read them with get_play_table (absent when none).
    #[serde(skip_serializing_if = "is_zero")]
    pub visible_hand_count: u32,
    pub library_count: u32,
    /// Player counters by name (poison, energy, rad, ring, …).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub counters: BTreeMap<String, i32>,
    /// The seat's flags (`citys_blessing`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<SeatFlag>,
    /// The ids of the top cards of this seat's library that it shows the whole table, top
    /// first (absent when none are) — read them with get_play_table.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub library_top: Vec<CardId>,
    /// This seat plays with the top card of its library revealed (a standing rule). Absent
    /// when it does not.
    #[serde(skip_serializing_if = "is_false")]
    pub keeps_top_revealed: bool,
    /// Cards in the seat's sideboard (outside the game; absent at 0) — only a count, yours
    /// included: read the whole table for your own sideboard's cards.
    #[serde(skip_serializing_if = "is_zero")]
    pub sideboard_count: u32,
    /// Conceded or out of the game.
    #[serde(skip_serializing_if = "is_false")]
    pub out: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// A card a move changed, as your seat sees it now, and where it is.
#[derive(Debug, Serialize)]
pub struct PlayChangedCard {
    #[serde(flatten)]
    pub card: PlayCard,
    /// The zone it is in now.
    pub zone: Zone,
    /// Whose zone that is: the controller's on the battlefield, the owner's anywhere else.
    pub seat_id: SeatId,
}

impl PlayChangedCard {
    /// Rules text only for a card now in your own hand (one you may play next); the others
    /// keep their name, cost, type line and stats.
    fn from_view(view: &CardView, viewer: SeatId) -> Self {
        let with_text = view.zone == Zone::Hand && view.owner == viewer;
        PlayChangedCard {
            card: PlayCard::from_view(view, with_text),
            zone: view.zone,
            seat_id: if view.zone == Zone::Battlefield {
                view.controller
            } else {
                view.owner
            },
        }
    }
}

/// The table in brief, as the assistant seat sees it.
#[derive(Debug, Serialize)]
pub struct PlayTableSummary {
    /// Bumps by exactly one per change at the table.
    pub version: u32,
    /// `playing` or `finished`.
    pub status: RoomStatus,
    pub your_seat_id: SeatId,
    pub turn: PlayTurn,
    /// The monarch, the initiative and day/night (each absent when unset).
    #[serde(flatten)]
    pub designations: PlayDesignations,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub winner: Option<SeatId>,
    /// Every seat in table order, yours included (`is_you`).
    pub seats: Vec<PlaySeatHeader>,
    /// The log lines asked for (after `after_log_id`, the newest `log_entries`), oldest first.
    pub log: Vec<PlayLogLine>,
    /// After a move (or a batch of moves, net): every card it changed that your seat may see,
    /// as it is now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_cards: Option<Vec<PlayChangedCard>>,
    /// After a move (or a batch, net): the ids of cards it changed that your seat can no
    /// longer see (into a library or another seat's hand), that left the table (a token), or
    /// the old id of a card given a new one — a shuffle or mulligan, going face down from a
    /// library, an unrevealed hand or a sideboard, or a face-down card returning to a hand,
    /// library or sideboard — when your seat knew the old id (the new one is in
    /// `changed_cards` when your seat may see the card).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_card_ids: Option<Vec<CardId>>,
    /// What was cut (absent when nothing was).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub omitted: Vec<String>,
}

/// The summary of `snapshot` for its viewer (the assistant seat), within [`MAX_SUMMARY_BYTES`].
pub fn summary(snapshot: &Snapshot, log: LogWindow) -> PlayTableSummary {
    let viewer = snapshot.viewer_seat.unwrap_or_default();
    let (lines, missed) = log_lines(snapshot, log);
    let mut out = PlayTableSummary {
        version: snapshot.version,
        status: snapshot.status,
        your_seat_id: viewer,
        turn: turn_of(snapshot, viewer),
        designations: designations_of(snapshot),
        winner: snapshot.winner,
        seats: snapshot
            .seats
            .iter()
            .map(|seat| PlaySeatHeader {
                seat_id: seat.id,
                name: seat.name.clone(),
                is_you: seat.id == viewer,
                life: seat.life,
                hand_count: seat.hand_count,
                // Your own hand is yours whole; another seat's lists only what you may see.
                visible_hand_count: if seat.id == viewer {
                    0
                } else {
                    seat.hand
                        .as_ref()
                        .map_or(0, |ids| u32::try_from(ids.len()).unwrap_or(u32::MAX))
                },
                library_count: seat.library_count,
                counters: seat.counters.clone(),
                flags: seat.flags.clone(),
                library_top: seat.library_top.clone(),
                keeps_top_revealed: seat.keeps_top_revealed,
                sideboard_count: seat.sideboard_count,
                out: seat.out,
            })
            .collect(),
        log: lines,
        changed_cards: None,
        removed_card_ids: None,
        omitted: missed.into_iter().collect(),
    };
    shed_log(&mut out, MAX_SUMMARY_BYTES, snapshot, log.after);
    shed_library_tops(&mut out, MAX_SUMMARY_BYTES);
    out
}

/// The last resort once the log is gone: the seats' revealed library-top ids (six seats of
/// thirty are a couple of KiB a budget beside a peek may not have), counted in `omitted`.
fn shed_library_tops(out: &mut PlayTableSummary, budget: usize) {
    if size_of(out) <= budget || out.seats.iter().all(|s| s.library_top.is_empty()) {
        return;
    }
    for seat in &mut out.seats {
        seat.library_top.clear();
    }
    out.omitted
        .push("the seats' revealed library tops (read them with get_play_table)".to_string());
}

/// Drop the oldest log lines until the summary fits `budget`, counting them — and keep the
/// "lines after id N" note ([`recount_missed`]) true to the log that is left, re-checking the
/// size with both notes in place.
fn shed_log(out: &mut PlayTableSummary, budget: usize, snapshot: &Snapshot, after: Option<u32>) {
    if size_of(out) <= budget {
        return;
    }
    let total = out.log.len();
    let mut dropped = 0;
    // A first guess from the bytes over, then one line at a time until it fits.
    let mut excess = size_of(out).saturating_sub(budget) + NOTE_SLACK;
    while excess > 0 && dropped < total {
        excess = excess.saturating_sub(size_of(&out.log[dropped]) + 1);
        dropped += 1;
    }
    let all = std::mem::take(&mut out.log);
    let notes = std::mem::take(&mut out.omitted);
    loop {
        out.log = all[dropped..].to_vec();
        out.omitted = notes.clone();
        out.omitted.push(format!(
            "the {dropped} oldest of the {total} log lines asked for (cut to fit; read them \
             with get_play_table and a smaller log_entries)"
        ));
        let shown = out.log.len();
        recount_missed(&mut out.omitted, snapshot, after, shown);
        if size_of(out) <= budget || dropped >= total {
            return;
        }
        dropped += 1;
    }
}

/// The summary after a move — or a batch of moves: [`summary`] (the log lines `log` selects)
/// plus the cards the moves changed as `patches` — the actor's own patch of each applied move,
/// in order — show them, folded into their **net** effect ([`fold_patches`]), within `budget`
/// bytes (at most [`MAX_MOVE_SUMMARY_BYTES`]; less when a peek shares the answer).
pub fn move_summary(
    snapshot: &Snapshot,
    patches: &[Patch],
    log: LogWindow,
    budget: usize,
) -> PlayTableSummary {
    let budget = budget.min(MAX_MOVE_SUMMARY_BYTES);
    let viewer = snapshot.viewer_seat.unwrap_or_default();
    let mut out = summary(snapshot, log);
    let (changed, removed) = fold_patches(patches);
    let mut once = TextOnce::default();
    out.changed_cards = Some(
        changed
            .into_iter()
            .map(|view| {
                let mut card = PlayChangedCard::from_view(view, viewer);
                once.apply(&mut card.card);
                card
            })
            .collect(),
    );
    out.removed_card_ids = Some(removed);
    fit_changes(&mut out, budget, snapshot, log.after);
    out
}

/// What a run of moves changed, net, as the seat sees it after the last one: the patches
/// folded in order — a card in a later patch's `cards` replaces its earlier view (and is no
/// longer removed), an id in a later patch's `removed` leaves the changed cards (and is
/// removed). So five taps and a cast are six changed cards; a draw put back on top of the
/// library is one removed id; a token made and destroyed is a removed id. A changed card is
/// listed where the run first touched it, each as its **last** patch showed it — its state
/// after the last move that changed it, which is its state now. Built from the patches alone,
/// never a `RoomState`.
pub fn fold_patches(patches: &[Patch]) -> (Vec<&CardView>, Vec<CardId>) {
    let mut order: Vec<CardId> = Vec::new();
    let mut changed: HashMap<CardId, &CardView> = HashMap::new();
    let mut removed: Vec<CardId> = Vec::new();
    for patch in patches {
        for view in &patch.cards {
            removed.retain(|id| *id != view.id);
            if changed.insert(view.id, view).is_none() && !order.contains(&view.id) {
                order.push(view.id);
            }
        }
        for id in &patch.removed {
            changed.remove(id);
            if !removed.contains(id) {
                removed.push(*id);
            }
        }
    }
    let cards = order
        .iter()
        .filter_map(|id| changed.get(id).copied())
        .collect();
    (cards, removed)
}

/// Shed the changed cards' detail, then whole cards from the end, until the move's summary
/// fits; then, if it still doesn't (a budget smaller than the summary itself), the log.
fn fit_changes(out: &mut PlayTableSummary, budget: usize, snapshot: &Snapshot, after: Option<u32>) {
    if size_of(out) <= budget {
        return;
    }
    let cards = out.changed_cards.get_or_insert_with(Vec::new);
    cards.iter_mut().for_each(|c| c.card.text = None);
    out.omitted
        .push("the changed cards' rules text (read a card's with get_card)".to_string());
    if size_of(out) <= budget {
        return;
    }
    let cards = out.changed_cards.get_or_insert_with(Vec::new);
    for changed in cards.iter_mut() {
        let card = &mut changed.card;
        card.mana_cost = None;
        card.type_line = None;
        card.stats = None;
    }
    out.omitted
        .push("the changed cards' mana costs, type lines and stats".to_string());
    if size_of(out) <= budget {
        return;
    }
    let mut excess = size_of(out).saturating_sub(budget) + NOTE_SLACK;
    let cards = out.changed_cards.get_or_insert_with(Vec::new);
    let total = cards.len();
    while excess > 0
        && let Some(card) = cards.pop()
    {
        excess = excess.saturating_sub(size_of(&card) + 1);
    }
    let shown = cards.len();
    out.omitted.push(format!(
        "changed cards: {shown} of {total} shown — read the whole table with get_play_table"
    ));
    if size_of(out) > budget {
        // Only a budget smaller than the summary itself gets here.
        shed_log(out, budget, snapshot, after);
        shed_library_tops(out, budget);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::types::{
        CardDef, CardFace, LogEntry, LogKind, MAX_PLAYER_COUNTERS, Phase, SeatSnapshot, TableState,
        TurnState,
    };

    fn def(name: &str) -> CardDef {
        CardDef {
            card_id: Some(format!("id-{name}")),
            game: "mtg".to_string(),
            name: name.to_string(),
            faces: vec![CardFace {
                name: name.to_string(),
                mana_cost: Some("{2}{U}".to_string()),
                type_line: Some("Creature — Wizard".to_string()),
                oracle_text: Some("x".repeat(600)),
                power: Some("1".to_string()),
                toughness: Some("3".to_string()),
                loyalty: None,
            }],
            back_image: false,
            has_image: true,
            colors: vec!["U".to_string()],
            cmc: Some(3.0),
            is_commander: false,
            is_token: false,
            is_companion: false,
            is_sideboard: false,
        }
    }

    fn view(id: CardId, owner: SeatId, zone: Zone) -> CardView {
        CardView {
            id,
            def: Some(def(&format!("Card {id}"))),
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

    fn seat(id: SeatId, name: String) -> SeatSnapshot {
        SeatSnapshot {
            id,
            seat_index: id,
            name,
            is_host: id == 1,
            is_assistant: id == 2,
            deck_name: None,
            life: 20,
            counters: BTreeMap::new(),
            commander_damage: BTreeMap::new(),
            out: false,
            flags: Vec::new(),
            connected: true,
            library_count: 53,
            library_top: Vec::new(),
            keeps_top_revealed: false,
            hand_count: 7,
            hand: Some(Vec::new()),
            battlefield: Vec::new(),
            graveyard: Vec::new(),
            exile: Vec::new(),
            command: Vec::new(),
            sideboard_count: 0,
            sideboard: Vec::new(),
        }
    }

    fn line(id: u32, kind: LogKind, seat: SeatId, text: String) -> LogEntry {
        LogEntry {
            id,
            at: chrono::Utc::now(),
            kind,
            seat: Some(seat),
            text,
        }
    }

    /// `seats` seats (the assistant is seat 2), and log lines `first..=last`.
    fn snapshot(seats: Vec<SeatSnapshot>, log: Vec<LogEntry>) -> Snapshot {
        Snapshot {
            version: 41,
            status: RoomStatus::Playing,
            format: "constructed".to_string(),
            starting_life: 20,
            viewer_seat: Some(2),
            seats,
            cards: Vec::new(),
            turn: TurnState {
                number: 4,
                active_seat: Some(1),
                phase: Phase::Combat,
            },
            table: TableState::default(),
            log,
            winner: None,
        }
    }

    fn duel(log: Vec<LogEntry>) -> Snapshot {
        snapshot(
            vec![seat(1, "Sam".to_string()), seat(2, "Assistant".to_string())],
            log,
        )
    }

    fn patch(cards: Vec<CardView>, removed: Vec<CardId>) -> Patch {
        Patch {
            version: 41,
            status: RoomStatus::Playing,
            seats: Vec::new(),
            cards,
            removed,
            turn: TurnState {
                number: 4,
                active_seat: Some(1),
                phase: Phase::Combat,
            },
            table: TableState::default(),
            log: Vec::new(),
            winner: None,
        }
    }

    #[test]
    fn the_summary_shows_designations_flags_and_player_counters() {
        let mut snap = duel(Vec::new());
        snap.seats[0].counters.insert("poison".to_string(), 3);
        snap.seats[1].flags = vec![SeatFlag::CitysBlessing];
        snap.table = TableState {
            monarch: None,
            initiative: Some(2),
            day_night: Some(crate::play::types::DayNight::Night),
        };
        let json = serde_json::to_value(summary(&snap, LogWindow::newest(5))).unwrap();
        assert_eq!(json["initiative"], 2);
        assert_eq!(json["day_night"], "night");
        assert!(json.get("monarch").is_none());
        assert_eq!(json["seats"][0]["counters"]["poison"], 3);
        assert_eq!(
            json["seats"][1]["flags"],
            serde_json::json!(["citys_blessing"])
        );
        assert!(json["seats"][1].get("counters").is_none());
    }

    #[test]
    fn a_two_seat_summary_is_a_few_hundred_bytes() {
        let lines = (1..=3)
            .map(|id| line(id, LogKind::Action, 1, format!("Sam drew {id} card")))
            .collect();
        let out = summary(&duel(lines), LogWindow::newest(15));
        let json = serde_json::to_value(&out).unwrap();
        assert!(size_of(&out) < 700, "{}", size_of(&out));
        assert_eq!(json["your_seat_id"], 2);
        assert_eq!(json["turn"]["yours"], false);
        assert_eq!(json["seats"][1]["is_you"], true);
        assert!(json["seats"][0].get("is_you").is_none());
        assert_eq!(json["seats"][0]["hand_count"], 7);
        assert_eq!(json["log"].as_array().unwrap().len(), 3);
        assert!(json.get("changed_cards").is_none() && json.get("omitted").is_none());
    }

    #[test]
    fn after_log_id_answers_only_newer_lines_and_counts_what_it_missed() {
        let lines: Vec<LogEntry> = (101..=130)
            .map(|id| line(id, LogKind::Action, 1, format!("line {id}")))
            .collect();
        let snap = duel(lines);
        // Everything after 125 fits: no note.
        let out = summary(
            &snap,
            LogWindow {
                entries: 15,
                after: Some(125),
            },
        );
        let ids: Vec<u32> = out.log.iter().map(|l| l.id).collect();
        assert_eq!(ids, [126, 127, 128, 129, 130]);
        assert!(out.omitted.is_empty());
        // Ten newer than 120, five asked for: the five newest, and the cut counted.
        let out = summary(
            &snap,
            LogWindow {
                entries: 5,
                after: Some(120),
            },
        );
        assert_eq!(out.log.first().unwrap().id, 126);
        assert!(
            out.omitted[0].contains("5 of 10 shown"),
            "{:?}",
            out.omitted
        );
        // Lines the snapshot no longer carries (before 101) are counted too.
        let out = summary(
            &snap,
            LogWindow {
                entries: 50,
                after: Some(90),
            },
        );
        assert_eq!(out.log.len(), 30);
        assert!(
            out.omitted[0].contains("30 of 40 shown"),
            "{:?}",
            out.omitted
        );
    }

    #[test]
    fn a_cut_to_fit_recounts_the_lines_after_id_note() {
        // Forty long chat lines (ids 1–40): every one after id 20 is selected, so the
        // selection writes no note — then the cap cuts the oldest, and the note appears with
        // the count of what is finally shown.
        let lines = (1..=40)
            .map(|id| line(id, LogKind::Chat, 1, "y".repeat(500)))
            .collect();
        let snap = duel(lines);
        let notes = |out: &PlayTableSummary| -> Vec<String> {
            out.omitted
                .iter()
                .filter(|o| o.starts_with("log lines after id"))
                .cloned()
                .collect()
        };
        let out = summary(
            &snap,
            LogWindow {
                entries: 50,
                after: Some(20),
            },
        );
        assert!(size_of(&out) <= MAX_SUMMARY_BYTES, "{}", size_of(&out));
        let shown = out.log.len();
        assert!(shown < 20);
        let found = notes(&out);
        assert_eq!(found.len(), 1, "{:?}", out.omitted);
        assert!(
            found[0].contains(&format!("{shown} of 20 shown")),
            "{}",
            found[0]
        );
        // A note the selection wrote (15 of the 30 after id 10) is recounted, not left stale.
        let out = summary(
            &snap,
            LogWindow {
                entries: 15,
                after: Some(10),
            },
        );
        let shown = out.log.len();
        assert!(shown < 15);
        let found = notes(&out);
        assert_eq!(found.len(), 1, "{:?}", out.omitted);
        assert!(
            found[0].contains(&format!("{shown} of 30 shown")),
            "{}",
            found[0]
        );
        assert!(size_of(&out) <= MAX_SUMMARY_BYTES);
    }

    #[test]
    fn the_summary_never_exceeds_its_cap_whatever_the_chat() {
        // Six seats with the longest names, fifty of the longest chat lines in the most
        // expensive characters JSON has to escape.
        let name: String = "\u{1}".repeat(32);
        // Every seat showing a whole 30-card library top, by the longest ids.
        let seats = (1..=6)
            .map(|id| {
                let mut seat = seat(id, name.clone());
                seat.library_top = (0..30).map(|n| u32::MAX - n).collect();
                seat
            })
            .collect();
        let lines = (1..=50)
            .map(|id| line(id, LogKind::Chat, 1, "\u{1f}".repeat(500)))
            .collect();
        let snap = snapshot(seats, lines);
        let out = summary(&snap, LogWindow::newest(50));
        assert!(size_of(&out) <= MAX_SUMMARY_BYTES, "{}", size_of(&out));
        assert!(out.seats.iter().all(|s| s.library_top.len() == 30));
        assert!(!out.log.is_empty(), "the newest lines are kept");
        assert_eq!(out.log.last().unwrap().id, 50);
        let note = out.omitted.last().unwrap();
        assert!(
            note.contains(&format!("{} oldest of the 50", 50 - out.log.len())),
            "{note}"
        );
        // And a move's summary beside the largest peek stays within its own budget too.
        // Each changed card as costly as it may be: a companion (#793's flag) in the command
        // zone with the most counters it may carry and a commander's cast count beside them.
        let cards = (0..300)
            .map(|id| {
                let mut card = view(id, 2, Zone::Command);
                if let Some(def) = card.def.as_mut() {
                    def.is_companion = true;
                }
                card.counters = super::super::view::tests::worst_counters();
                card.commander_casts = 99;
                card
            })
            .collect();
        let moved = move_summary(
            &snap,
            &[patch(cards, Vec::new())],
            LogWindow::newest(5),
            4 * 1024,
        );
        assert!(size_of(&moved) <= 4 * 1024, "{}", size_of(&moved));
    }

    #[test]
    fn the_summary_holds_its_cap_with_every_seat_at_the_player_counter_limit() {
        // Six seats with the longest names, each holding the most player counters it may,
        // every name the costliest legal one in JSON (within both the character and the byte
        // bound — `worst_player_counters`), every flag, every designation set — and fifty of
        // the longest chat lines.
        let name: String = "\u{1}".repeat(32);
        let counters = super::super::view::tests::worst_player_counters();
        let seats = (1..=6)
            .map(|id| {
                let mut one = seat(id, name.clone());
                one.counters = counters.clone();
                one.flags = vec![SeatFlag::CitysBlessing];
                // #793's per-seat addition: a sideboard count (a whole 400-card list's worth).
                one.sideboard_count = 400;
                // #795's: a whole 30-card library top shown by the longest ids, under the
                // standing reveal.
                one.library_top = (0..30).map(|n| u32::MAX - n).collect();
                one.keeps_top_revealed = true;
                one
            })
            .collect();
        let lines = (1..=50)
            .map(|id| line(id, LogKind::Chat, 1, "\u{1f}".repeat(500)))
            .collect();
        let mut snap = snapshot(seats, lines);
        snap.table = TableState {
            monarch: Some(6),
            initiative: Some(5),
            day_night: Some(crate::play::types::DayNight::Night),
        };
        let out = summary(&snap, LogWindow::newest(50));
        assert!(size_of(&out) <= MAX_SUMMARY_BYTES, "{}", size_of(&out));
        // With every log line shed, the seats alone still leave room under the cap.
        let bare = summary(
            &snapshot(snap.seats.clone(), Vec::new()),
            LogWindow::newest(50),
        );
        assert!(
            size_of(&bare) + NOTE_SLACK <= MAX_SUMMARY_BYTES,
            "{}",
            size_of(&bare)
        );
        assert!(
            out.seats
                .iter()
                .all(|s| s.counters.len() == MAX_PLAYER_COUNTERS)
        );
        // Whatever log the seats left room for is counted, never silently dropped.
        assert!(out.omitted.iter().any(|o| o.contains("oldest of the 50")));
        // A move's summary within the smallest budget a play_action answer can give it
        // (beside the largest peek, the full 16 KiB remains).
        // Each changed card as costly as it may be: a companion (#793's flag) in the command
        // zone with the most counters it may carry and a commander's cast count beside them.
        let cards = (0..300)
            .map(|id| {
                let mut card = view(id, 2, Zone::Command);
                if let Some(def) = card.def.as_mut() {
                    def.is_companion = true;
                }
                card.counters = super::super::view::tests::worst_counters();
                card.commander_casts = 99;
                card
            })
            .collect();
        let moved = move_summary(
            &snap,
            &[patch(cards, Vec::new())],
            LogWindow::newest(5),
            super::super::view::MAX_TABLE_BYTES - super::super::view::MAX_PEEK_BYTES,
        );
        assert!(
            size_of(&moved) <= MAX_MOVE_SUMMARY_BYTES,
            "{}",
            size_of(&moved)
        );
        assert!(!moved.changed_cards.as_ref().unwrap().is_empty());
    }

    #[test]
    fn a_move_reports_the_cards_it_changed_and_where_they_are() {
        // A draw: the drawn card is in the viewer's own hand, with its text.
        let drawn = view(77, 2, Zone::Hand);
        // A card the viewer took control of: on the battlefield, the controller's.
        let mut taken = view(78, 1, Zone::Battlefield);
        taken.controller = 2;
        let out = move_summary(
            &duel(Vec::new()),
            &[patch(vec![drawn, taken], vec![9])],
            LogWindow::newest(5),
            1 << 20,
        );
        let json = serde_json::to_value(&out).unwrap();
        let cards = json["changed_cards"].as_array().unwrap();
        assert_eq!(cards[0]["id"], 77);
        assert_eq!(cards[0]["name"], "Card 77");
        assert_eq!(cards[0]["zone"], "hand");
        assert_eq!(cards[0]["seat_id"], 2);
        assert!(
            cards[0]["text"].is_string(),
            "a card in your hand has its text"
        );
        assert_eq!(cards[1]["zone"], "battlefield");
        assert_eq!(cards[1]["seat_id"], 2);
        assert_eq!(cards[1]["controller"], 2);
        assert!(cards[1].get("text").is_none());
        assert_eq!(json["removed_card_ids"], serde_json::json!([9]));
        assert!(json.get("omitted").is_none());
    }

    #[test]
    fn a_mass_change_is_cut_from_the_end_and_counted() {
        let cards = (0..400).map(|id| view(id, 2, Zone::Battlefield)).collect();
        let out = move_summary(
            &duel(Vec::new()),
            &[patch(cards, Vec::new())],
            LogWindow::newest(5),
            1 << 20,
        );
        assert!(size_of(&out) <= MAX_MOVE_SUMMARY_BYTES, "{}", size_of(&out));
        let shown = out.changed_cards.as_ref().unwrap().len();
        assert!(shown > 0 && shown < 400);
        assert_eq!(out.changed_cards.as_ref().unwrap()[0].card.id, 0);
        let note = out.omitted.last().unwrap();
        assert!(note.contains(&format!("{shown} of 400 shown")), "{note}");
        assert!(note.contains("get_play_table"), "{note}");
    }

    #[test]
    fn a_batch_move_of_a_whole_zone_fits_the_cap() {
        // `move_cards` takes up to MAX_BATCH_CARDS ids in one move: a 100- and a 400-card batch
        // (ids as long as a u32 gets), some landing where this seat sees them and the rest gone
        // into a library. The changed cards are cut and counted; the removed ids — 400 of the
        // longest at most ~4.4 KB — always fit whole.
        use crate::play::types::MAX_BATCH_CARDS;
        for moved in [100_u32, MAX_BATCH_CARDS as u32] {
            let base = u32::MAX - moved;
            let seen = moved / 2;
            let cards = (0..seen)
                .map(|i| view(base + i, 2, Zone::Graveyard))
                .collect();
            let removed: Vec<CardId> = (seen..moved).map(|i| base + i).collect();
            let out = move_summary(
                &duel(Vec::new()),
                &[patch(cards, removed.clone())],
                LogWindow::newest(5),
                1 << 20,
            );
            assert!(
                size_of(&out) <= MAX_MOVE_SUMMARY_BYTES,
                "{moved}: {}",
                size_of(&out)
            );
            assert_eq!(out.removed_card_ids.as_ref().unwrap(), &removed);
            let shown = out.changed_cards.as_ref().unwrap().len() as u32;
            assert!(shown > 0, "{moved}");
            if shown < seen {
                let note = out.omitted.last().unwrap();
                assert!(note.contains(&format!("{shown} of {seen} shown")), "{note}");
            }
        }
    }

    fn ids(views: &[&CardView]) -> Vec<CardId> {
        views.iter().map(|v| v.id).collect()
    }

    #[test]
    fn a_batch_folds_to_its_net_changes() {
        // Tap five lands, then cast a spell from hand: six changed cards, in the order the
        // batch touched them, the spell as it is now (on the battlefield).
        let mut patches: Vec<Patch> = (1..=5)
            .map(|id| {
                let mut land = view(id, 2, Zone::Battlefield);
                land.tapped = true;
                patch(vec![land], Vec::new())
            })
            .collect();
        patches.push(patch(vec![view(6, 2, Zone::Battlefield)], Vec::new()));
        let (changed, removed) = fold_patches(&patches);
        assert_eq!(ids(&changed), [1, 2, 3, 4, 5, 6]);
        assert!(changed[..5].iter().all(|c| c.tapped));
        assert!(removed.is_empty());

        // A card touched twice is reported once, as its last patch showed it.
        let first = view(7, 2, Zone::Hand);
        let mut then = view(7, 2, Zone::Battlefield);
        then.tapped = true;
        let twice = [
            patch(vec![first], Vec::new()),
            patch(vec![view(8, 2, Zone::Battlefield)], Vec::new()),
            patch(vec![then], Vec::new()),
        ];
        let (changed, _) = fold_patches(&twice);
        assert_eq!(ids(&changed), [7, 8]);
        assert_eq!(changed[0].zone, Zone::Battlefield);
        assert!(changed[0].tapped);

        // Draw a card, then put it back on top of the library: it ends removed.
        let put_back = [
            patch(vec![view(9, 2, Zone::Hand)], Vec::new()),
            patch(Vec::new(), vec![9]),
        ];
        let (changed, removed) = fold_patches(&put_back);
        assert!(changed.is_empty());
        assert_eq!(removed, [9]);

        // A token made, then destroyed (it ceases to exist): removed, never a card.
        let token = [
            patch(vec![view(10, 2, Zone::Battlefield)], Vec::new()),
            patch(Vec::new(), vec![10]),
        ];
        let (changed, removed) = fold_patches(&token);
        assert!(changed.is_empty());
        assert_eq!(removed, [10]);

        // Gone, then back where the seat can see it (a library card tutored to hand): changed,
        // and no longer removed.
        let tutored = [
            patch(Vec::new(), vec![11]),
            patch(vec![view(11, 2, Zone::Hand)], Vec::new()),
        ];
        let (changed, removed) = fold_patches(&tutored);
        assert_eq!(ids(&changed), [11]);
        assert!(removed.is_empty());
    }

    #[test]
    fn a_batch_summary_reports_the_net_changes_with_text_once() {
        // Draw two copies of one card into hand (two moves): both are changed cards, the
        // first carries the rules text and the second doesn't.
        let mut a = view(20, 2, Zone::Hand);
        let mut b = view(21, 2, Zone::Hand);
        a.def = Some(def("Twin"));
        b.def = Some(def("Twin"));
        let out = move_summary(
            &duel(Vec::new()),
            &[patch(vec![a], Vec::new()), patch(vec![b], Vec::new())],
            LogWindow::newest(5),
            1 << 20,
        );
        let cards = out.changed_cards.as_ref().unwrap();
        assert_eq!(cards.len(), 2);
        assert!(cards[0].card.text.is_some());
        assert!(cards[1].card.text.is_none());
        assert_eq!(out.removed_card_ids.as_deref(), Some(&[][..]));
    }
}
