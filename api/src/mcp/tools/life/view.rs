//! The compact shapes the life tools answer with, built from the REST cores' DTOs. They drop
//! what only the SPA draws (the seat `layout`/`rotation`, `position`, the header timestamps
//! nobody asks an assistant about) and fold what the SPA folds client-side (non-life counters
//! per seat, names for the ids in the history), so an assistant reads one game without
//! re-implementing the replay. Pure: no I/O, unit-tested below.

use std::collections::HashMap;

use sea_orm::prelude::DateTimeUtc;
use serde::Serialize;

use crate::handlers::tools::life::counters::{
    COUNTER_COMMANDER_DAMAGE, COUNTER_ENERGY, COUNTER_EXPERIENCE, COUNTER_POISON,
};
use crate::handlers::tools::life::{
    LifeCounterResponse, LifeEventResponse, LifeLeagueRef, LifeSeatResponse, LifeSessionDetail,
    LifeSessionResponse,
};

use crate::mcp::dto::Links;

/// Most history entries one page holds, oldest of them first. Page 1 is the newest changes —
/// all every write that answers with a game ever returns; `get_life_game`'s `history_page`
/// walks back through the older ones, so every `event_id` is reachable.
pub const MAX_HISTORY: usize = 30;

/// One tracked game: its header and seats.
#[derive(Debug, Serialize)]
pub struct LifeGame {
    /// The game's id — the `game_id` every other life tool takes.
    pub id: i32,
    pub name: Option<String>,
    pub format: Option<String>,
    /// `active` (still being played; accepts changes) or `finished` (immutable).
    pub status: String,
    /// The life a new seat in this game starts on.
    pub starting_life: i32,
    /// Counters tracked beyond life (`commander_damage` / `poison` / `energy` /
    /// `experience`); life is always tracked.
    pub counters: Vec<String>,
    pub started_at: DateTimeUtc,
    pub finished_at: Option<DateTimeUtc>,
    /// An absolute link to the game's page on the site.
    pub url: String,
    /// The seats, in table order.
    pub players: Vec<LifePlayer>,
}

/// One seat.
#[derive(Debug, Serialize)]
pub struct LifePlayer {
    /// The seat's id — the `player_id` / `source_player_id` / `winner_player_id` to pass.
    pub id: i32,
    pub name: String,
    pub life: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commander_card_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commander_name: Option<String>,
    /// `none` while the game is active, then `win` / `loss` / `draw`.
    pub result: String,
    /// The seat's counters beyond life — on a single game's read, absent from the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counters: Option<PlayerCounters>,
}

/// A seat's non-life counters. A counter appears when the game tracks it or the seat has a
/// recorded value for it (a value outlives switching its counter off); absent otherwise.
#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct PlayerCounters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poison: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub experience: Option<i32>,
    /// Commander damage taken, per source seat (21 from **one** commander is lethal).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commander_damage: Vec<CommanderDamage>,
}

/// Commander damage one seat has taken from one other seat's commander.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CommanderDamage {
    pub from_player_id: i32,
    /// `null` when the source seat has since left the table.
    pub from_player_name: Option<String>,
    pub value: i32,
}

/// One game in full: header + seats with their counters + one page of the history.
#[derive(Debug, Serialize)]
pub struct LifeGameDetail {
    #[serde(flatten)]
    pub game: LifeGame,
    /// One page of changes (at most 30), oldest of them first: page 1 is the most recent.
    pub history: Vec<HistoryEntry>,
    /// Which page `history` is (1 = the newest changes; each later page is older).
    pub history_page: u32,
    /// Every change recorded in the game (exact), across all pages.
    pub history_total: usize,
    /// Whether older changes exist before `history` — ask for the next `history_page`.
    pub history_truncated: bool,
    /// The league table this game is played for (get_league); absent when none. Its result
    /// counts in that league's standings once it is finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub league: Option<LifeLeagueRef>,
}

/// One recorded change.
#[derive(Debug, Serialize)]
pub struct HistoryEntry {
    /// The change's id — the `event_id` `undo_life_change` takes.
    pub event_id: i32,
    pub player_id: i32,
    pub player_name: Option<String>,
    /// `life` / `poison` / `energy` / `experience` / `commander_damage`.
    pub counter: String,
    /// How far the counter actually moved (after clamping).
    pub delta: i32,
    /// The counter's value after this change.
    pub value_after: i32,
    /// `adjust` (relative) or `set` (an absolute correction).
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_player_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_player_name: Option<String>,
    pub at: DateTimeUtc,
}

fn player(seat: LifeSeatResponse, counters: Option<PlayerCounters>) -> LifePlayer {
    LifePlayer {
        id: seat.id,
        name: seat.name,
        life: seat.life,
        deck_id: seat.deck_id,
        deck_name: seat.deck_name,
        commander_card_id: seat.commander_card_id,
        commander_name: seat.commander_name,
        result: seat.result,
        counters,
    }
}

/// The list shape: header + seats, no counters (the list read carries no history to fold).
pub fn game(links: &Links, session: LifeSessionResponse) -> LifeGame {
    let h = session_header(&session);
    let players = session
        .players
        .into_iter()
        .map(|seat| player(seat, None))
        .collect();
    header(links, h, players)
}

/// The header fields, split out so [`game`] and [`detail`] share them.
struct Header {
    id: i32,
    game: String,
    name: Option<String>,
    format: Option<String>,
    status: String,
    starting_life: i32,
    counters: Vec<String>,
    started_at: DateTimeUtc,
    finished_at: Option<DateTimeUtc>,
}

fn session_header(session: &LifeSessionResponse) -> Header {
    Header {
        id: session.id,
        game: session.game.clone(),
        name: session.name.clone(),
        format: session.format.clone(),
        status: session.status.clone(),
        starting_life: session.starting_life,
        counters: session.counters.clone(),
        started_at: session.started_at,
        finished_at: session.finished_at,
    }
}

fn header(links: &Links, h: Header, players: Vec<LifePlayer>) -> LifeGame {
    LifeGame {
        url: links.life_game(&h.game, h.id),
        id: h.id,
        name: h.name,
        format: h.format,
        status: h.status,
        starting_life: h.starting_life,
        counters: h.counters,
        started_at: h.started_at,
        finished_at: h.finished_at,
        players,
    }
}

/// One seat's counters, from the game's folded counter state.
fn counters_for(
    player_id: i32,
    tracked: &[String],
    folded: &[LifeCounterResponse],
    names: &HashMap<i32, String>,
) -> PlayerCounters {
    let is_tracked = |counter: &str| tracked.iter().any(|t| t == counter);
    let value_of = |counter: &str| -> Option<i32> {
        let recorded = folded
            .iter()
            .find(|c| c.player_id == player_id && c.counter == counter)
            .map(|c| c.value);
        recorded.or_else(|| is_tracked(counter).then_some(0))
    };
    let commander_damage = folded
        .iter()
        .filter(|c| c.player_id == player_id && c.counter == COUNTER_COMMANDER_DAMAGE)
        .filter_map(|c| {
            c.source_player_id.map(|source| CommanderDamage {
                from_player_id: source,
                from_player_name: names.get(&source).cloned(),
                value: c.value,
            })
        })
        .collect();
    PlayerCounters {
        poison: value_of(COUNTER_POISON),
        energy: value_of(COUNTER_ENERGY),
        experience: value_of(COUNTER_EXPERIENCE),
        commander_damage,
    }
}

fn history_entry(event: LifeEventResponse, names: &HashMap<i32, String>) -> HistoryEntry {
    HistoryEntry {
        event_id: event.id,
        player_id: event.player_id,
        player_name: names.get(&event.player_id).cloned(),
        counter: event.counter,
        delta: event.delta,
        value_after: event.life_after,
        kind: event.kind,
        source_player_name: event
            .source_player_id
            .and_then(|id| names.get(&id).cloned()),
        source_player_id: event.source_player_id,
        at: event.created_at,
    }
}

/// The single-game shape: header, seats with their counters, and the newest
/// [`MAX_HISTORY`] changes — what every write that answers with a game returns.
pub fn detail(links: &Links, detail: LifeSessionDetail) -> LifeGameDetail {
    detail_page(links, detail, 1)
}

/// The `[start, end)` slice of a `total`-long, oldest-first history that `page` (1-based,
/// counted back from the newest) covers. A page past the oldest change is empty.
fn history_window(total: usize, page: u32) -> (usize, usize) {
    let newer = (page.saturating_sub(1) as usize).saturating_mul(MAX_HISTORY);
    let end = total.saturating_sub(newer);
    (end.saturating_sub(MAX_HISTORY), end)
}

/// [`detail`] with history page `page` (1 = the newest [`MAX_HISTORY`] changes, 2 the ones
/// before those, …) — `get_life_game`'s shape.
pub fn detail_page(links: &Links, detail: LifeSessionDetail, page: u32) -> LifeGameDetail {
    let LifeSessionDetail {
        session,
        events,
        counters,
        league,
    } = detail;
    let names: HashMap<i32, String> = session
        .players
        .iter()
        .map(|seat| (seat.id, seat.name.clone()))
        .collect();
    let h = session_header(&session);
    let players = session
        .players
        .into_iter()
        .map(|seat| {
            let folded = counters_for(seat.id, &h.counters, &counters, &names);
            player(seat, Some(folded))
        })
        .collect();

    let history_total = events.len();
    let (start, end) = history_window(history_total, page);
    let history = events
        .into_iter()
        .skip(start)
        .take(end - start)
        .map(|event| history_entry(event, &names))
        .collect();
    LifeGameDetail {
        game: header(links, h, players),
        history,
        history_page: page,
        history_total,
        history_truncated: start > 0,
        league,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> DateTimeUtc {
        "2026-01-01T00:00:00Z".parse().unwrap()
    }

    fn seat(id: i32, name: &str) -> LifeSeatResponse {
        LifeSeatResponse {
            id,
            position: id,
            name: name.to_string(),
            deck_id: None,
            deck_name: None,
            commander_card_id: None,
            commander_name: None,
            starting_life: 40,
            life: 40,
            rotation: 0,
            result: "none".to_string(),
        }
    }

    fn session(counters: &[&str], players: Vec<LifeSeatResponse>) -> LifeSessionResponse {
        LifeSessionResponse {
            id: 7,
            game: "mtg".to_string(),
            name: None,
            format: Some("commander".to_string()),
            starting_life: 40,
            layout: "facing".to_string(),
            counters: counters.iter().map(|c| c.to_string()).collect(),
            status: "active".to_string(),
            players,
            started_at: at(),
            finished_at: None,
            created_at: at(),
            updated_at: at(),
        }
    }

    fn event(id: i32, player_id: i32) -> LifeEventResponse {
        LifeEventResponse {
            id,
            player_id,
            delta: -1,
            life_after: 40 - id,
            kind: "adjust".to_string(),
            counter: "life".to_string(),
            source_player_id: None,
            created_at: at(),
        }
    }

    #[test]
    fn the_history_keeps_the_newest_thirty_oldest_first() {
        let links = Links::new("https://cards.example");
        let events: Vec<LifeEventResponse> = (1..=45).map(|id| event(id, 1)).collect();
        let out = detail(
            &links,
            LifeSessionDetail {
                session: session(&[], vec![seat(1, "Ann"), seat(2, "Bo")]),
                events,
                counters: Vec::new(),
                league: None,
            },
        );
        assert!(out.history_truncated);
        assert_eq!(out.history.len(), MAX_HISTORY);
        assert_eq!(out.history.first().unwrap().event_id, 16);
        assert_eq!(out.history.last().unwrap().event_id, 45);
        assert_eq!(out.history[0].player_name.as_deref(), Some("Ann"));
        assert_eq!(out.game.url, "https://cards.example/tools/mtg/life/7");

        let short = detail(
            &links,
            LifeSessionDetail {
                session: session(&[], vec![seat(1, "Ann")]),
                events: vec![event(1, 1)],
                counters: Vec::new(),
                league: None,
            },
        );
        assert!(!short.history_truncated);
        assert_eq!(short.history.len(), 1);
        assert_eq!(short.history_total, 1);
        assert_eq!(short.history_page, 1);
    }

    fn paged(events: i32, page: u32) -> LifeGameDetail {
        detail_page(
            &Links::new("https://cards.example"),
            LifeSessionDetail {
                session: session(&[], vec![seat(1, "Ann")]),
                events: (1..=events).map(|id| event(id, 1)).collect(),
                counters: Vec::new(),
                league: None,
            },
            page,
        )
    }

    fn ids(out: &LifeGameDetail) -> Vec<i32> {
        out.history.iter().map(|e| e.event_id).collect()
    }

    #[test]
    fn history_pages_walk_back_to_the_first_change_with_an_exact_total() {
        // 75 changes: page 1 = 46..=75, page 2 = 16..=45, page 3 = 1..=15 (the short last page).
        let first = paged(75, 1);
        assert_eq!(ids(&first), (46..=75).collect::<Vec<_>>());
        assert_eq!(first.history_total, 75);
        assert!(first.history_truncated);

        let second = paged(75, 2);
        assert_eq!(ids(&second), (16..=45).collect::<Vec<_>>());
        assert_eq!(second.history_page, 2);
        assert_eq!(second.history_total, 75);
        assert!(second.history_truncated, "page 3 still holds older changes");

        let last = paged(75, 3);
        assert_eq!(ids(&last), (1..=15).collect::<Vec<_>>());
        assert!(!last.history_truncated, "the first change is on this page");

        // Past the oldest change: empty, nothing older, the total still exact.
        let past = paged(75, 4);
        assert!(past.history.is_empty());
        assert!(!past.history_truncated);
        assert_eq!(past.history_total, 75);

        // An exact multiple of the page size ends cleanly.
        assert!(!paged(60, 2).history_truncated);
        assert_eq!(ids(&paged(60, 2)), (1..=30).collect::<Vec<_>>());
        assert!(paged(60, 3).history.is_empty());

        // No history at all, and a huge page never overflows.
        assert!(paged(0, 1).history.is_empty());
        assert!(paged(5, u32::MAX).history.is_empty());
        // The write tools' `detail` is page 1.
        assert_eq!(history_window(75, 1), (45, 75));
    }

    #[test]
    fn counters_fold_per_seat_with_commander_damage_named_by_source() {
        let links = Links::new("https://cards.example");
        let folded = vec![
            LifeCounterResponse {
                player_id: 1,
                counter: "commander_damage".to_string(),
                source_player_id: Some(2),
                value: 7,
            },
            LifeCounterResponse {
                player_id: 1,
                counter: "commander_damage".to_string(),
                // A seat that has left the table: its damage stays, nameless.
                source_player_id: Some(9),
                value: 3,
            },
            // Recorded against a counter the game no longer tracks: still shown.
            LifeCounterResponse {
                player_id: 2,
                counter: "energy".to_string(),
                source_player_id: None,
                value: 4,
            },
        ];
        let out = detail(
            &links,
            LifeSessionDetail {
                session: session(
                    &["commander_damage", "poison"],
                    vec![seat(1, "Ann"), seat(2, "Bo")],
                ),
                events: Vec::new(),
                counters: folded,
                league: None,
            },
        );
        let ann = out.game.players[0].counters.as_ref().unwrap();
        assert_eq!(ann.poison, Some(0), "tracked but untouched reads as 0");
        assert_eq!(ann.energy, None, "untracked and untouched is absent");
        assert_eq!(
            ann.commander_damage,
            vec![
                CommanderDamage {
                    from_player_id: 2,
                    from_player_name: Some("Bo".to_string()),
                    value: 7
                },
                CommanderDamage {
                    from_player_id: 9,
                    from_player_name: None,
                    value: 3
                },
            ]
        );
        let bo = out.game.players[1].counters.as_ref().unwrap();
        assert_eq!(bo.energy, Some(4));
        assert!(bo.commander_damage.is_empty());

        // The list shape carries no counters at all.
        let listed = game(&links, session(&["poison"], vec![seat(1, "Ann")]));
        assert!(listed.players[0].counters.is_none());
        let json = serde_json::to_value(&listed).unwrap();
        assert!(json["players"][0].get("counters").is_none());
        assert!(json["players"][0].get("rotation").is_none());
        assert!(json.get("layout").is_none());
    }
}
