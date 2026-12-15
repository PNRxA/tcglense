//! League reads: the caller's leagues, and one league in full. Both take [`AuthUser`] — a
//! read-only API key can look at a league, it just can't change it.

use std::collections::HashMap;

use axum::{Json, extract::State};
use sea_orm::sea_query::JoinType;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, RelationTrait};

use crate::auth::extractor::AuthUser;
use crate::entities::prelude::{League, LeagueMatch, LeaguePlayer};
use crate::entities::{league, league_match, league_player, life_session};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::{DataBody, require_game};
use crate::handlers::tools::life::STATUS_FINISHED;
use crate::state::AppState;

use super::load::{Counts, league_detail, league_response};
use super::{LeagueDetail, LeagueResponse, load_league};

/// List leagues
///
/// `GET /api/tools/{game}/leagues` -> the caller's leagues for the game, newest first, each
/// with its size (roster, rounds, matches, finished matches). At most 200 per game exist, so
/// the list is returned whole.
#[utoipa::path(
    get,
    path = "/api/tools/{game}/leagues",
    tag = "Tools",
    security(("api_key" = [])),
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    responses(
        (status = 200, description = "The caller's leagues, newest first.", body = DataBody<Vec<LeagueResponse>>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn list_leagues(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
) -> Result<Json<DataBody<Vec<LeagueResponse>>>, AppError> {
    let data = list_leagues_for(&state, user.id, &game).await?;
    Ok(Json(DataBody { data }))
}

/// One grouped count row: `(league_id, count)`.
type CountRow = (i32, i64);

/// The core behind [`list_leagues`]: the user's leagues for `game`, newest first, with their
/// counts — four queries whatever the number of leagues.
pub(crate) async fn list_leagues_for(
    state: &AppState,
    user_id: i32,
    game: &str,
) -> Result<Vec<LeagueResponse>, AppError> {
    require_game(game)?;
    let leagues = League::find()
        .filter(league::Column::UserId.eq(user_id))
        .filter(league::Column::Game.eq(game))
        .order_by_desc(league::Column::CreatedAt)
        .order_by_desc(league::Column::Id)
        .all(&state.db)
        .await?;
    if leagues.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i32> = leagues.iter().map(|l| l.id).collect();

    let players: Vec<CountRow> = LeaguePlayer::find()
        .select_only()
        .column(league_player::Column::LeagueId)
        .column_as(league_player::Column::Id.count(), "n")
        .filter(league_player::Column::LeagueId.is_in(ids.clone()))
        .group_by(league_player::Column::LeagueId)
        .into_tuple()
        .all(&state.db)
        .await?;
    let matches: Vec<(i32, i64, Option<i32>)> = LeagueMatch::find()
        .select_only()
        .column(league_match::Column::LeagueId)
        .column_as(league_match::Column::Id.count(), "n")
        .column_as(league_match::Column::Round.max(), "rounds")
        .filter(league_match::Column::LeagueId.is_in(ids.clone()))
        .group_by(league_match::Column::LeagueId)
        .into_tuple()
        .all(&state.db)
        .await?;
    // A finished match is one whose linked game exists and is finished — the same derivation
    // as the detail's `state`. (A bye has no game, so it never counts here.)
    let finished: Vec<CountRow> = LeagueMatch::find()
        .select_only()
        .column(league_match::Column::LeagueId)
        .column_as(league_match::Column::Id.count(), "n")
        .join(JoinType::InnerJoin, league_match::Relation::Session.def())
        .filter(league_match::Column::LeagueId.is_in(ids))
        .filter(life_session::Column::UserId.eq(user_id))
        .filter(life_session::Column::Status.eq(STATUS_FINISHED))
        .group_by(league_match::Column::LeagueId)
        .into_tuple()
        .all(&state.db)
        .await?;

    let mut counts: HashMap<i32, Counts> = HashMap::new();
    for (id, n) in players {
        counts.entry(id).or_default().players = n;
    }
    for (id, n, rounds) in matches {
        let c = counts.entry(id).or_default();
        c.matches = n;
        c.rounds = i64::from(rounds.unwrap_or(0));
    }
    for (id, n) in finished {
        counts.entry(id).or_default().finished_matches = n;
    }

    Ok(leagues
        .iter()
        .map(|l| league_response(l, counts.get(&l.id).copied().unwrap_or_default()))
        .collect())
}

/// Get a league
///
/// `GET /api/tools/{game}/leagues/{league_id}` -> one league in full: its header, roster,
/// standings, every round's matches (each with its derived state and, once played, every
/// member's result) and the per-deck records. A league that isn't the caller's is a `404`.
#[utoipa::path(
    get,
    path = "/api/tools/{game}/leagues/{league_id}",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
    ),
    responses(
        (status = 200, description = "The league in full.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, or the league is not the caller's."),
    ),
)]
pub async fn get_league(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, league_id)): Path<(String, i32)>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        get_league_for(&state, user.id, &game, league_id).await?,
    ))
}

/// The core behind [`get_league`].
pub(crate) async fn get_league_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let league = load_league(&state.db, user_id, game, league_id).await?;
    league_detail(&state.db, league).await
}
