//! The wire shape of the play-stats read: three sections, kept apart because they answer
//! different questions with different honesty.
//!
//! - [`LifeTrackedGames`] — every finished game the caller tracked. No seat is "you" here.
//! - [`LifeDeckSeatStats`] — the seats that played one of the caller's decks: exactly the seat
//!   set the per-deck record counts, so its summary sums to that record.
//! - [`LifeCombatStats`] — commander damage and how those seats went out, read from the events.

use sea_orm::prelude::DateTimeUtc;
use serde::Serialize;

use crate::handlers::decks::DeckCommanderResponse;

/// Personal play statistics over the caller's finished life-counter games for one game.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifePlayStats {
    /// Every finished game the caller tracked, whoever sat at it.
    pub tracked: LifeTrackedGames,
    /// The seats that played one of the caller's decks — the per-deck record's seat set.
    pub your_decks: LifeDeckSeatStats,
    /// Commander damage and knockouts, as far as the recorded counters show them.
    pub combat: LifeCombatStats,
}

/// Every finished game the caller tracked for the game.
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeTrackedGames {
    pub games: i64,
    /// Games with a usable tracked time (`finished_at − started_at`, never negative) — the
    /// denominator of the three duration figures below.
    pub timed_games: i64,
    /// Seconds from creating the game to recording its result, averaged (rounded).
    pub average_seconds: Option<i64>,
    pub median_seconds: Option<i64>,
    pub longest_seconds: Option<i64>,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub first_played_at: Option<DateTimeUtc>,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_played_at: Option<DateTimeUtc>,
    /// Games started per UTC month (`YYYY-MM`), oldest first, contiguous from the first month
    /// to the last — a month with no games is a `0`, not a gap.
    pub by_month: Vec<LifeMonthCount>,
    /// Games by how many seats were at the table, smallest pod first.
    pub by_pod_size: Vec<LifePodSizeCount>,
    /// Games by format label, most-played first; `null` is a game with no format.
    pub by_format: Vec<LifeFormatCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeMonthCount {
    /// `YYYY-MM`, UTC.
    pub month: String,
    pub games: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifePodSizeCount {
    pub players: i32,
    pub games: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeFormatCount {
    /// The format label (case-insensitively merged, the most recent spelling), or null.
    pub format: Option<String>,
    pub games: i64,
}

/// A win/loss/draw tally. `games` counts every seat with a result; `win_rate` is
/// `wins / games`, or null with no games — never a misleading `0`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeWinRecord {
    pub games: i64,
    pub wins: i64,
    pub losses: i64,
    pub draws: i64,
    pub win_rate: Option<f64>,
}

/// The seats that played one of the caller's decks (a finished game, a recorded result, a
/// `deck_id` that is still one of the caller's decks for this game). Not strictly "you": a seat
/// is a typed name, so a deck lent to a friend counts too.
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeDeckSeatStats {
    /// Over every such seat — equal to the sum of the per-deck records.
    pub summary: LifeWinRecord,
    /// Distinct games with at least one such seat.
    pub tables: i64,
    /// Games with two or more such seats (both count, as in the per-deck record).
    pub shared_table_games: i64,
    /// By the deck's **current** command zone, decks sharing one merged; most-played first.
    pub by_commander: Vec<LifeCommanderRecord>,
    /// By seat order at the table (0-based `position`), not turn order.
    pub by_seat: Vec<LifeSeatPositionRecord>,
    /// By how many seats were at the table.
    pub by_pod_size: Vec<LifePodSizeRecord>,
    /// By the game's format label (null = no format); most-played first.
    pub by_format: Vec<LifeFormatRecord>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeCommanderRecord {
    /// The command zone's cards (partners together); empty = decks with no commander.
    pub commanders: Vec<DeckCommanderResponse>,
    /// How many of the caller's decks merged into this row.
    pub decks: i64,
    pub record: LifeWinRecord,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeSeatPositionRecord {
    /// 0-based seat order.
    pub position: i32,
    pub record: LifeWinRecord,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifePodSizeRecord {
    pub players: i32,
    pub record: LifeWinRecord,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeFormatRecord {
    pub format: Option<String>,
    pub record: LifeWinRecord,
}

/// Commander damage and knockouts for the seats playing the caller's decks. Only what the
/// recorded counters show: a game that didn't track a counter contributes nothing to it.
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeCombatStats {
    /// Games with a seat playing one of the caller's decks that tracked commander damage
    /// (switched on, or any recorded) — the per-game averages' denominator.
    pub games: i64,
    /// Commander damage those seats' commanders dealt (net, as the counters ended).
    pub damage_dealt: i64,
    /// Commander damage those seats took.
    pub damage_taken: i64,
    pub dealt_per_game: Option<f64>,
    pub taken_per_game: Option<f64>,
    /// Losing seats that took lethal commander damage from one of those seats.
    pub knockouts: i64,
    /// How those seats went out when they lost, one cause each.
    pub losses: LifeLossCauses,
    /// Who dealt lethal commander damage to those seats, most knockouts first (capped).
    pub lethal_sources: Vec<LifeLethalSource>,
    /// How many distinct sources there were in all, however many are listed.
    pub lethal_sources_total: i64,
}

/// One cause per losing seat, in this precedence: lethal commander damage from one source,
/// then lethal poison, then life at or below zero, else not recorded (a concession, or a game
/// that didn't track it).
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeLossCauses {
    pub commander_damage: i64,
    pub poison: i64,
    pub life: i64,
    pub not_recorded: i64,
}

/// A seat whose commander dealt lethal damage to one of the caller's decks' seats, grouped by
/// the typed name and what it was playing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeLethalSource {
    /// The seat's name (most recent spelling), or null for a seat that has left the table.
    pub name: Option<String>,
    /// Its commander's card name, or its deck's name when it played one of the caller's
    /// decks; null when neither resolves.
    pub playing: Option<String>,
    pub knockouts: i64,
}
