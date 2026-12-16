//! Personal **play stats** over finished life-counter games — `GET /api/tools/{game}/life/stats`.
//!
//! A seat is a typed name, with no "this seat is me" marker, so the read keeps two scopes apart
//! and never blurs them:
//!
//! 1. **Games you tracked** — every finished game the caller owns. No seat attribution at all:
//!    counts, tracked time, months, pod sizes, formats.
//! 2. **Seats playing your decks** — exactly the seat set the per-deck record
//!    ([`deck_records_for`](super::deck_records_for)) counts: a finished game, a recorded
//!    result, and a `deck_id` that is one of the caller's decks for the game (the FK-less link is
//!    ownership-scoped here as there). Every win rate is over these seats, and their summary is
//!    pinned equal to the per-deck records' sum. A lent deck makes two such seats at one table;
//!    both count, as they do in the deck record, and `shared_table_games` says how often.
//!
//! Commander damage and knockouts come from the events, aggregated **in grouped SQL** —
//! `SUM(delta)` per `(seat, counter, source)` chain, never an event row in memory. That sum is
//! the folded value: every stored delta is the movement that actually happened (the tap
//! records it post-clamp, a `set` records how far it moved, an undo re-folds the chain and
//! rewrites them), and every non-life chain starts at 0. Only commander damage carries a
//! source, so "who knocks you out" is honestly "who dealt lethal commander damage"; a life or
//! poison loss has no source to name.
//!
//! Bounded: at most 2,000 finished sessions per game, twelve seats each, so the sessions and
//! seats load whole; the event aggregate is at most one row per chain. Analytics rate class.

mod combat;
mod dto;
mod fold;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use axum::{Json, extract::State};
use sea_orm::prelude::DateTimeUtc;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect, QueryTrait};

use crate::auth::extractor::AuthUser;
use crate::entities::prelude::{Deck, LifeEvent, LifeSession, LifeSessionPlayer};
use crate::entities::{deck, life_event, life_session, life_session_player};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::decks::deck_facets_by_deck;
use crate::handlers::shared::require_game;
use crate::state::AppState;

pub use dto::LifePlayStats;

use super::counters::{COUNTER_COMMANDER_DAMAGE, COUNTER_POISON, parse_counters};
use super::{RESULT_NONE, STATUS_FINISHED, commanders_by_id};
use fold::{ChainTotal, GameRow, Inputs, OwnedDeck, SeatRow};

/// Personal play stats
///
/// `GET /api/tools/{game}/life/stats` -> the caller's play statistics over their finished
/// tracked games, in three sections kept deliberately apart:
///
/// - `tracked` — every finished game the caller tracked (no seat is "you" here): game count,
///   tracked time (created → result recorded), games per month, pod sizes and formats;
/// - `your_decks` — the seats that played one of the caller's decks, the same seats the
///   per-deck record counts (its summary equals their sum): win rates overall and by commander
///   (the deck's command zone **now**), seat order (not turn order), pod size and format;
/// - `combat` — commander damage dealt/taken by those seats, how they went out when they lost
///   (commander damage → poison → life → not recorded), knockouts they dealt, and who dealt
///   them lethal commander damage (the only counter with a source).
///
/// Every `win_rate` is `null` (never `0`) with no games.
#[utoipa::path(
    get,
    path = "/api/tools/{game}/life/stats",
    tag = "Tools",
    security(("api_key" = [])),
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    responses(
        (status = 200, description = "The caller's play stats.", body = LifePlayStats),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
        (status = 429, description = "Rate limited (the per-user analytics class)."),
    ),
)]
pub async fn play_stats(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
) -> Result<Json<LifePlayStats>, AppError> {
    Ok(Json(play_stats_for(&state, user.id, &game).await?))
}

/// One finished session as selected: `(id, format, counters CSV, started_at, finished_at)`.
type GameTuple = (
    i32,
    Option<String>,
    String,
    DateTimeUtc,
    Option<DateTimeUtc>,
);
/// One seat as selected.
type SeatTuple = (i32, i32, i32, String, Option<i32>, Option<i32>, i32, String);

/// The core behind [`play_stats`].
pub(crate) async fn play_stats_for(
    state: &AppState,
    user_id: i32,
    game: &str,
) -> Result<LifePlayStats, AppError> {
    require_game(game)?;
    let db = &state.db;

    // The caller's finished games for this game — every other read is scoped to these through a
    // subquery (one statement each, never an id list or a per-session loop).
    let finished = || {
        LifeSession::find()
            .filter(life_session::Column::UserId.eq(user_id))
            .filter(life_session::Column::Game.eq(game))
            .filter(life_session::Column::Status.eq(STATUS_FINISHED))
    };
    let finished_ids = || {
        finished()
            .select_only()
            .column(life_session::Column::Id)
            .into_query()
    };

    let games: Vec<GameTuple> = finished()
        .select_only()
        .column(life_session::Column::Id)
        .column(life_session::Column::Format)
        .column(life_session::Column::Counters)
        .column(life_session::Column::StartedAt)
        .column(life_session::Column::FinishedAt)
        .into_tuple()
        .all(db)
        .await?;
    if games.is_empty() {
        return Ok(fold::fold(&Inputs::default()));
    }

    let seats: Vec<SeatTuple> = LifeSessionPlayer::find()
        .select_only()
        .column(life_session_player::Column::Id)
        .column(life_session_player::Column::SessionId)
        .column(life_session_player::Column::Position)
        .column(life_session_player::Column::Name)
        .column(life_session_player::Column::DeckId)
        .column(life_session_player::Column::CommanderCardId)
        .column(life_session_player::Column::Life)
        .column(life_session_player::Column::Result)
        .filter(life_session_player::Column::SessionId.in_subquery(finished_ids()))
        .into_tuple()
        .all(db)
        .await?;

    // The caller's decks that a counted seat played — the deck record's ownership-scoped
    // inner join, as a subquery: a `deck_id` that is gone or someone else's resolves to nothing.
    let played_decks = LifeSessionPlayer::find()
        .select_only()
        .column(life_session_player::Column::DeckId)
        .filter(life_session_player::Column::SessionId.in_subquery(finished_ids()))
        .filter(life_session_player::Column::Result.ne(RESULT_NONE))
        .filter(life_session_player::Column::DeckId.is_not_null())
        .into_query();
    let decks: Vec<deck::Model> = Deck::find()
        .filter(deck::Column::UserId.eq(user_id))
        .filter(deck::Column::Game.eq(game))
        .filter(deck::Column::Id.in_subquery(played_decks))
        .all(db)
        .await?;
    let mut facets = deck_facets_by_deck(db, &decks).await?;
    let decks: HashMap<i32, OwnedDeck> = decks
        .into_iter()
        .map(|d| {
            let commanders = facets.remove(&d.id).unwrap_or_default().commanders;
            (
                d.id,
                OwnedDeck {
                    name: d.name,
                    commanders,
                },
            )
        })
        .collect();

    // Commander damage and poison per chain, summed in SQL.
    let chains: Vec<(i32, Option<i32>, String, Option<i64>)> = LifeEvent::find()
        .select_only()
        .column(life_event::Column::PlayerId)
        .column(life_event::Column::SourcePlayerId)
        .column(life_event::Column::Counter)
        .column_as(life_event::Column::Delta.sum(), "total")
        .filter(life_event::Column::SessionId.in_subquery(finished_ids()))
        .filter(life_event::Column::Counter.is_in([COUNTER_COMMANDER_DAMAGE, COUNTER_POISON]))
        .group_by(life_event::Column::PlayerId)
        .group_by(life_event::Column::SourcePlayerId)
        .group_by(life_event::Column::Counter)
        .into_tuple()
        .all(db)
        .await?;
    let chains: Vec<ChainTotal> = chains
        .into_iter()
        .map(|(player_id, source_player_id, counter, total)| ChainTotal {
            player_id,
            source_player_id,
            counter,
            total: total.unwrap_or(0),
        })
        .collect();

    let seats: Vec<SeatRow> = seats
        .into_iter()
        .map(
            |(id, session_id, position, name, deck_id, commander_card_id, life, result)| SeatRow {
                id,
                session_id,
                position,
                name,
                deck_id,
                commander_card_id,
                life,
                result,
            },
        )
        .collect();

    // Commander names only for the seats that dealt lethal damage — the one place a name is
    // shown — through the life counter's own orphan-tolerant lookup.
    let lethal: Vec<i32> = combat::lethal_source_ids(&chains);
    let card_ids: Vec<i32> = seats
        .iter()
        .filter(|s| lethal.binary_search(&s.id).is_ok())
        .filter_map(|s| s.commander_card_id)
        .collect();
    let commander_names: HashMap<i32, String> = commanders_by_id(db, game, card_ids)
        .await?
        .into_iter()
        .map(|(id, (_, name))| (id, name))
        .collect();

    let games: Vec<GameRow> = games
        .into_iter()
        .map(|(id, format, counters, started_at, finished_at)| GameRow {
            id,
            format,
            tracks_commander_damage: parse_counters(&counters)
                .iter()
                .any(|c| c == COUNTER_COMMANDER_DAMAGE),
            started_at,
            finished_at,
        })
        .collect();

    Ok(fold::fold(&Inputs {
        games,
        seats,
        decks,
        commander_names,
        chains,
    }))
}
