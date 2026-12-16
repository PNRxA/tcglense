//! The pure play-stats fold: bounded rows in, the three wire sections out. No I/O.
//!
//! The one rule worth stating twice: a seat is **"yours"** exactly when the per-deck record
//! would count it — a recorded result and a `deck_id` that is one of the caller's decks for the
//! game (the loader only hands over finished games, and only the caller's decks in
//! [`Inputs::decks`]). There is no "this seat is me" marker, so nothing else may widen it.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::Datelike;
use sea_orm::prelude::DateTimeUtc;

use crate::handlers::decks::DeckCommanderResponse;

use super::super::{RESULT_DRAW, RESULT_LOSS, RESULT_NONE, RESULT_WIN};
use super::combat;
use super::dto::{
    LifeCommanderRecord, LifeDeckSeatStats, LifeFormatCount, LifeFormatRecord, LifeMonthCount,
    LifePlayStats, LifePodSizeCount, LifePodSizeRecord, LifeSeatPositionRecord, LifeTrackedGames,
    LifeWinRecord,
};

/// The longest month series returned — far beyond any real history (fifty years), only there
/// so a garbage timestamp can't make the series unbounded.
const MAX_MONTHS: usize = 600;

/// One finished game.
#[derive(Debug, Clone)]
pub(super) struct GameRow {
    pub id: i32,
    pub format: Option<String>,
    /// Whether the game has commander damage switched on (`life_sessions.counters`).
    pub tracks_commander_damage: bool,
    pub started_at: DateTimeUtc,
    pub finished_at: Option<DateTimeUtc>,
}

/// One seat of a finished game.
#[derive(Debug, Clone)]
pub(super) struct SeatRow {
    pub id: i32,
    pub session_id: i32,
    pub position: i32,
    pub name: String,
    pub deck_id: Option<i32>,
    pub commander_card_id: Option<i32>,
    pub life: i32,
    pub result: String,
}

/// One of the caller's decks a seat played: its name and its command zone now.
#[derive(Debug, Clone)]
pub(super) struct OwnedDeck {
    pub name: String,
    pub commanders: Vec<DeckCommanderResponse>,
}

/// Where one `(seat, counter, source)` chain ended — `SUM(delta)` of its events, which is the
/// folded value because every stored delta is the movement that actually happened.
#[derive(Debug, Clone)]
pub(super) struct ChainTotal {
    pub player_id: i32,
    pub source_player_id: Option<i32>,
    pub counter: String,
    pub total: i64,
}

#[derive(Debug, Default)]
pub(super) struct Inputs {
    pub games: Vec<GameRow>,
    pub seats: Vec<SeatRow>,
    /// The caller's decks for this game, keyed by id — only those, ever.
    pub decks: HashMap<i32, OwnedDeck>,
    /// Commander card names by `cards.id`, for the seats that dealt lethal damage.
    pub commander_names: HashMap<i32, String>,
    pub chains: Vec<ChainTotal>,
}

/// Fold everything.
pub(super) fn fold(inputs: &Inputs) -> LifePlayStats {
    let mine: HashSet<i32> = inputs
        .seats
        .iter()
        .filter(|s| is_yours(s, &inputs.decks))
        .map(|s| s.id)
        .collect();
    LifePlayStats {
        tracked: tracked_games(inputs),
        your_decks: deck_seats(inputs, &mine),
        combat: combat::combat(inputs, &mine),
    }
}

/// The per-deck record's seat set: a result, and a deck that is the caller's.
fn is_yours(seat: &SeatRow, decks: &HashMap<i32, OwnedDeck>) -> bool {
    seat.result != RESULT_NONE && seat.deck_id.is_some_and(|id| decks.contains_key(&id))
}

fn pod_sizes(seats: &[SeatRow]) -> HashMap<i32, i32> {
    let mut sizes: HashMap<i32, i32> = HashMap::new();
    for seat in seats {
        *sizes.entry(seat.session_id).or_default() += 1;
    }
    sizes
}

/// A format label's grouping key: trimmed and case-folded, blank = none.
fn format_key(format: Option<&str>) -> Option<String> {
    format
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(str::to_lowercase)
}

/// Format labels grouped case-insensitively, each displayed in its most recent spelling.
struct FormatLabels(HashMap<Option<String>, (DateTimeUtc, Option<String>)>);

impl FormatLabels {
    fn new(games: &[GameRow]) -> Self {
        let mut labels: HashMap<Option<String>, (DateTimeUtc, Option<String>)> = HashMap::new();
        for game in games {
            let key = format_key(game.format.as_deref());
            let spelling = game.format.as_deref().map(|f| f.trim().to_string());
            let entry = labels
                .entry(key)
                .or_insert((game.started_at, spelling.clone()));
            if game.started_at > entry.0 {
                *entry = (game.started_at, spelling);
            }
        }
        Self(labels)
    }

    fn display(&self, key: &Option<String>) -> Option<String> {
        key.as_ref()?;
        self.0.get(key).and_then(|(_, label)| label.clone())
    }
}

fn tracked_games(inputs: &Inputs) -> LifeTrackedGames {
    let games = &inputs.games;
    if games.is_empty() {
        return LifeTrackedGames::default();
    }

    // Tracked time: skip a game with no finish stamp or a clock that ran backwards.
    let mut durations: Vec<i64> = games
        .iter()
        .filter_map(|g| g.finished_at.map(|f| (f - g.started_at).num_seconds()))
        .filter(|seconds| *seconds >= 0)
        .collect();
    durations.sort_unstable();
    let timed = durations.len() as i64;
    let (average, median, longest) = if durations.is_empty() {
        (None, None, None)
    } else {
        let sum: i128 = durations.iter().map(|d| i128::from(*d)).sum();
        let average = ((sum as f64) / (durations.len() as f64)).round() as i64;
        let mid = durations.len() / 2;
        let median = if durations.len().is_multiple_of(2) {
            ((i128::from(durations[mid - 1]) + i128::from(durations[mid])) / 2) as i64
        } else {
            durations[mid]
        };
        (Some(average), Some(median), durations.last().copied())
    };

    let sizes = pod_sizes(&inputs.seats);
    let mut by_pod: BTreeMap<i32, i64> = BTreeMap::new();
    for game in games {
        *by_pod
            .entry(sizes.get(&game.id).copied().unwrap_or(0))
            .or_default() += 1;
    }

    let labels = FormatLabels::new(games);
    let mut by_format: HashMap<Option<String>, i64> = HashMap::new();
    for game in games {
        *by_format
            .entry(format_key(game.format.as_deref()))
            .or_default() += 1;
    }
    let mut by_format: Vec<LifeFormatCount> = by_format
        .into_iter()
        .map(|(key, games)| LifeFormatCount {
            format: labels.display(&key),
            games,
        })
        .collect();
    by_format.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then_with(|| a.format.is_none().cmp(&b.format.is_none()))
            .then_with(|| a.format.cmp(&b.format))
    });

    LifeTrackedGames {
        games: games.len() as i64,
        timed_games: timed,
        average_seconds: average,
        median_seconds: median,
        longest_seconds: longest,
        first_played_at: games.iter().map(|g| g.started_at).min(),
        last_played_at: games.iter().map(|g| g.started_at).max(),
        by_month: month_series(games.iter().map(|g| g.started_at)),
        by_pod_size: by_pod
            .into_iter()
            .map(|(players, games)| LifePodSizeCount { players, games })
            .collect(),
        by_format,
    }
}

/// Games per UTC month, contiguous from the first month to the last (zero months included),
/// capped to the latest [`MAX_MONTHS`].
pub(super) fn month_series(dates: impl Iterator<Item = DateTimeUtc>) -> Vec<LifeMonthCount> {
    let mut counts: BTreeMap<i64, i64> = BTreeMap::new();
    for date in dates {
        *counts.entry(month_index(date)).or_default() += 1;
    }
    let (Some(&first), Some(&last)) = (counts.keys().next(), counts.keys().next_back()) else {
        return Vec::new();
    };
    let first = first.max(last - (MAX_MONTHS as i64 - 1));
    (first..=last)
        .map(|index| LifeMonthCount {
            month: format!(
                "{:04}-{:02}",
                index.div_euclid(12),
                index.rem_euclid(12) + 1
            ),
            games: counts.get(&index).copied().unwrap_or(0),
        })
        .collect()
}

fn month_index(date: DateTimeUtc) -> i64 {
    i64::from(date.year()) * 12 + i64::from(date.month0())
}

impl LifeWinRecord {
    pub(super) fn add(&mut self, result: &str) {
        self.games += 1;
        match result {
            RESULT_WIN => self.wins += 1,
            RESULT_LOSS => self.losses += 1,
            RESULT_DRAW => self.draws += 1,
            // An outcome this build doesn't know is still a game played — the deck record's rule.
            _ => {}
        }
    }

    pub(super) fn finish(mut self) -> Self {
        self.win_rate = (self.games > 0).then(|| self.wins as f64 / self.games as f64);
        self
    }
}

fn deck_seats(inputs: &Inputs, mine: &HashSet<i32>) -> LifeDeckSeatStats {
    let games: HashMap<i32, &GameRow> = inputs.games.iter().map(|g| (g.id, g)).collect();
    let sizes = pod_sizes(&inputs.seats);
    let labels = FormatLabels::new(&inputs.games);

    let mut summary = LifeWinRecord::default();
    let mut per_table: HashMap<i32, i64> = HashMap::new();
    // Keyed by the commanders' card identity — their sorted, lower-cased names (partners = one
    // key; the facets already list a command zone once per name) — never `card_id`, which is a
    // *printing*: two decks on the same legend in different printings are one row. `[]` is "no
    // commander". The row displays the command zone of its lowest deck id (deterministic).
    let mut by_commander: HashMap<Vec<String>, CommanderRow> = HashMap::new();
    let mut by_seat: BTreeMap<i32, LifeWinRecord> = BTreeMap::new();
    let mut by_pod: BTreeMap<i32, LifeWinRecord> = BTreeMap::new();
    let mut by_format: HashMap<Option<String>, LifeWinRecord> = HashMap::new();

    for seat in inputs.seats.iter().filter(|s| mine.contains(&s.id)) {
        let Some(deck_id) = seat.deck_id else {
            continue;
        };
        let Some(deck) = inputs.decks.get(&deck_id) else {
            continue;
        };
        summary.add(&seat.result);
        *per_table.entry(seat.session_id).or_default() += 1;

        let row = by_commander
            .entry(commander_key(&deck.commanders))
            .or_insert_with(|| CommanderRow {
                shown_deck: deck_id,
                commanders: deck.commanders.clone(),
                decks: HashSet::new(),
                record: LifeWinRecord::default(),
            });
        if deck_id < row.shown_deck {
            row.shown_deck = deck_id;
            row.commanders = deck.commanders.clone();
        }
        row.decks.insert(deck_id);
        row.record.add(&seat.result);

        by_seat.entry(seat.position).or_default().add(&seat.result);
        by_pod
            .entry(sizes.get(&seat.session_id).copied().unwrap_or(0))
            .or_default()
            .add(&seat.result);
        let format = games
            .get(&seat.session_id)
            .and_then(|g| format_key(g.format.as_deref()));
        by_format.entry(format).or_default().add(&seat.result);
    }

    let mut by_commander: Vec<(Vec<String>, LifeCommanderRecord)> = by_commander
        .into_iter()
        .map(|(key, row)| {
            (
                key,
                LifeCommanderRecord {
                    commanders: row.commanders,
                    decks: row.decks.len() as i64,
                    record: row.record.finish(),
                },
            )
        })
        .collect();
    // The key is the final tie-break, so tied rows never reorder between reads.
    by_commander.sort_by(|(ka, a), (kb, b)| {
        b.record
            .games
            .cmp(&a.record.games)
            .then_with(|| a.commanders.is_empty().cmp(&b.commanders.is_empty()))
            .then_with(|| commander_label(&a.commanders).cmp(&commander_label(&b.commanders)))
            .then_with(|| ka.cmp(kb))
    });
    let by_commander: Vec<LifeCommanderRecord> =
        by_commander.into_iter().map(|(_, row)| row).collect();

    let mut by_format: Vec<LifeFormatRecord> = by_format
        .into_iter()
        .map(|(key, record)| LifeFormatRecord {
            format: labels.display(&key),
            record: record.finish(),
        })
        .collect();
    by_format.sort_by(|a, b| {
        b.record
            .games
            .cmp(&a.record.games)
            .then_with(|| a.format.is_none().cmp(&b.format.is_none()))
            .then_with(|| a.format.cmp(&b.format))
    });

    LifeDeckSeatStats {
        summary: summary.finish(),
        tables: per_table.len() as i64,
        shared_table_games: per_table.values().filter(|n| **n > 1).count() as i64,
        by_commander,
        by_seat: by_seat
            .into_iter()
            .map(|(position, record)| LifeSeatPositionRecord {
                position,
                record: record.finish(),
            })
            .collect(),
        by_pod_size: by_pod
            .into_iter()
            .map(|(players, record)| LifePodSizeRecord {
                players,
                record: record.finish(),
            })
            .collect(),
        by_format,
    }
}

/// One "by commander" row while folding.
struct CommanderRow {
    /// The deck whose command zone the row displays: the lowest id merged into it.
    shown_deck: i32,
    commanders: Vec<DeckCommanderResponse>,
    decks: HashSet<i32>,
    record: LifeWinRecord,
}

/// A command zone's identity: its cards' names, lower-cased, sorted and deduplicated — so
/// partners in either order and any printing of the same legend are one key.
fn commander_key(commanders: &[DeckCommanderResponse]) -> Vec<String> {
    let mut key: Vec<String> = commanders.iter().map(|c| c.name.to_lowercase()).collect();
    key.sort();
    key.dedup();
    key
}

fn commander_label(commanders: &[DeckCommanderResponse]) -> String {
    commanders
        .iter()
        .map(|c| c.name.as_str())
        .collect::<Vec<_>>()
        .join(" / ")
}
