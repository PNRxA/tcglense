//! League lifecycle: create one (optionally with an initial roster), edit its header or
//! finish / reopen it, and delete it. All take [`WritableUser`] (a read-only API key is `403`).

use std::collections::HashSet;

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set, TransactionTrait,
};

use crate::auth::extractor::WritableUser;
use crate::entities::prelude::{League, LeaguePlayer, LifeSessionPlayer};
use crate::entities::{league, league_player, life_session_player};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::{require_game, validate_name, validate_optional};
use crate::handlers::tools::life::validate_starting_life;
use crate::state::AppState;

use super::load::league_detail;
use super::{
    CreateLeagueRequest, DEFAULT_DRAW_POINTS, DEFAULT_LOSS_POINTS, DEFAULT_POD_SIZE,
    DEFAULT_STARTING_LIFE, DEFAULT_WIN_POINTS, LEAGUE_ACTIVE, LEAGUE_FINISHED, LeagueDetail,
    MAX_FORMAT, MAX_LEAGUE_NAME, MAX_LEAGUES_PER_GAME, MAX_PLAYER_NAME, MAX_ROSTER,
    UpdateLeagueRequest, begin_league_write, name_key, validate_pod_size, validate_points,
};

/// Create a league
///
/// `POST /api/tools/{game}/leagues` -> start a league and return it in full. Only `name` is
/// required: the pod size defaults to 4, starting life to 40, and scoring to 3 / 1 / 0 points
/// for a win / draw / loss (a bye scores a win). `players` seeds the roster by name.
#[utoipa::path(
    post,
    path = "/api/tools/{game}/leagues",
    tag = "Tools",
    security(("api_key" = [])),
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    request_body = CreateLeagueRequest,
    responses(
        (status = 200, description = "The new league.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "A blank/oversized name, a bad pod size/starting life/points value, a repeated or oversized player name, over 64 players, or over the per-game league cap."),
    ),
)]
pub async fn create_league(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path(game): Path<String>,
    JsonBody(payload): JsonBody<CreateLeagueRequest>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        create_league_for(&state, user.id, &game, payload).await?,
    ))
}

/// The core behind [`create_league`].
pub(crate) async fn create_league_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    payload: CreateLeagueRequest,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let name = validate_name(&payload.name, "name", MAX_LEAGUE_NAME)?;
    let format = validate_optional(payload.format, "format", MAX_FORMAT)?;
    let pod_size = validate_pod_size(payload.pod_size.unwrap_or(DEFAULT_POD_SIZE))?;
    let starting_life =
        validate_starting_life(payload.starting_life.unwrap_or(DEFAULT_STARTING_LIFE))?;
    let win_points = validate_points(
        payload.win_points.unwrap_or(DEFAULT_WIN_POINTS),
        "win_points",
    )?;
    let draw_points = validate_points(
        payload.draw_points.unwrap_or(DEFAULT_DRAW_POINTS),
        "draw_points",
    )?;
    let loss_points = validate_points(
        payload.loss_points.unwrap_or(DEFAULT_LOSS_POINTS),
        "loss_points",
    )?;

    if payload.players.len() > MAX_ROSTER {
        return Err(AppError::Validation(format!(
            "a league can have at most {MAX_ROSTER} players"
        )));
    }
    let mut roster = Vec::with_capacity(payload.players.len());
    let mut keys = HashSet::new();
    for raw in &payload.players {
        let player = validate_name(raw, "player name", MAX_PLAYER_NAME)?;
        // A repeat inside one request is a malformed request rather than a clash with state.
        if !keys.insert(name_key(&player)) {
            return Err(AppError::Validation(format!(
                "\"{player}\" is listed twice"
            )));
        }
        roster.push(player);
    }

    let count = League::find()
        .filter(league::Column::UserId.eq(user_id))
        .filter(league::Column::Game.eq(game))
        .count(&state.db)
        .await?;
    if count >= MAX_LEAGUES_PER_GAME {
        return Err(AppError::Validation(format!(
            "you can have at most {MAX_LEAGUES_PER_GAME} leagues per game"
        )));
    }

    let now = Utc::now();
    let txn = state.db.begin().await?;
    let league = league::ActiveModel {
        user_id: Set(user_id),
        game: Set(game.to_string()),
        name: Set(name),
        format: Set(format),
        pod_size: Set(pod_size),
        starting_life: Set(starting_life),
        win_points: Set(win_points),
        draw_points: Set(draw_points),
        loss_points: Set(loss_points),
        status: Set(LEAGUE_ACTIVE.to_string()),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&txn)
    .await?;
    let rows: Vec<league_player::ActiveModel> = roster
        .into_iter()
        .enumerate()
        .map(|(position, name)| league_player::ActiveModel {
            league_id: Set(league.id),
            position: Set(position as i32),
            name_key: Set(name_key(&name)),
            name: Set(name),
            deck_id: Set(None),
            commander_card_id: Set(None),
            dropped: Set(false),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        })
        .collect();
    if !rows.is_empty() {
        LeaguePlayer::insert_many(rows).exec(&txn).await?;
    }
    txn.commit().await?;

    league_detail(&state.db, league).await
}

/// Edit a league
///
/// `PATCH /api/tools/{game}/leagues/{league_id}` -> change the league's name, format, pod size,
/// starting life or scoring, or finish / reopen it (`status`). Each field is optional (absent =
/// unchanged); a blank `format` clears it. Works on a finished league — that is how one is
/// reopened. A scoring change re-scores every result already recorded (the standings are
/// derived, never stored).
#[utoipa::path(
    patch,
    path = "/api/tools/{game}/leagues/{league_id}",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
    ),
    request_body = UpdateLeagueRequest,
    responses(
        (status = 200, description = "The updated league.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the league is not the caller's."),
        (status = 422, description = "A blank/oversized name, an oversized format, a bad pod size/starting life/points value, or an unknown status."),
    ),
)]
pub async fn update_league(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<UpdateLeagueRequest>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        update_league_for(&state, user.id, &game, league_id, payload).await?,
    ))
}

/// The core behind [`update_league`].
pub(crate) async fn update_league_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
    payload: UpdateLeagueRequest,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let now = Utc::now();
    let (txn, league) = begin_league_write(&state.db, user_id, game, league_id, now).await?;

    let mut active: league::ActiveModel = league.into();
    if let Some(name) = payload.name {
        active.name = Set(validate_name(&name, "name", MAX_LEAGUE_NAME)?);
    }
    if let Some(format) = payload.format {
        active.format = Set(validate_optional(Some(format), "format", MAX_FORMAT)?);
    }
    if let Some(size) = payload.pod_size {
        active.pod_size = Set(validate_pod_size(size)?);
    }
    if let Some(life) = payload.starting_life {
        active.starting_life = Set(validate_starting_life(life)?);
    }
    if let Some(points) = payload.win_points {
        active.win_points = Set(validate_points(points, "win_points")?);
    }
    if let Some(points) = payload.draw_points {
        active.draw_points = Set(validate_points(points, "draw_points")?);
    }
    if let Some(points) = payload.loss_points {
        active.loss_points = Set(validate_points(points, "loss_points")?);
    }
    if let Some(status) = payload.status {
        let status = status.trim();
        if status != LEAGUE_ACTIVE && status != LEAGUE_FINISHED {
            return Err(AppError::Validation(format!(
                "status must be {LEAGUE_ACTIVE} or {LEAGUE_FINISHED}"
            )));
        }
        active.status = Set(status.to_string());
    }
    active.updated_at = Set(now);
    let league = active.update(&txn).await?;
    txn.commit().await?;

    league_detail(&state.db, league).await
}

/// Delete a league
///
/// `DELETE /api/tools/{game}/leagues/{league_id}` -> remove the league, its roster and its
/// pairings. The life-counter games its matches were played as are **kept** — only their seats'
/// link to the roster is cleared — so deleting a league never deletes play history (and those
/// games still count towards the per-deck life record).
#[utoipa::path(
    delete,
    path = "/api/tools/{game}/leagues/{league_id}",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
    ),
    responses(
        (status = 204, description = "Deleted."),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the league is not the caller's."),
    ),
)]
pub async fn delete_league(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id)): Path<(String, i32)>,
) -> Result<StatusCode, AppError> {
    delete_league_for(&state, user.id, &game, league_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The core behind [`delete_league`]: one transaction — clear the seat links the league made,
/// then delete the league (its roster and matches cascade). Allowed on a finished league.
pub(crate) async fn delete_league_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
) -> Result<(), AppError> {
    require_game(game)?;
    let (txn, league) = begin_league_write(&state.db, user_id, game, league_id, Utc::now()).await?;
    // Under the league's lock, so a member added concurrently is either in this list or
    // never added (its write waits, then finds no league).
    let member_ids: Vec<i32> = LeaguePlayer::find()
        .filter(league_player::Column::LeagueId.eq(league.id))
        .all(&txn)
        .await?
        .into_iter()
        .map(|m| m.id)
        .collect();

    if !member_ids.is_empty() {
        LifeSessionPlayer::update_many()
            .col_expr(
                life_session_player::Column::LeaguePlayerId,
                Expr::value(Option::<i32>::None),
            )
            .filter(life_session_player::Column::LeaguePlayerId.is_in(member_ids))
            .exec(&txn)
            .await?;
    }
    League::delete_by_id(league.id).exec(&txn).await?;
    txn.commit().await?;
    Ok(())
}
