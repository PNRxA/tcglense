//! Roster management: add a member, edit one (name, default deck or commander, dropped), and
//! remove one. All take [`WritableUser`] and refuse a finished league (`409`).
//!
//! A member has no `user_id`, so every handler loads the league first ([`load_league`]) and
//! only then the member within it ([`load_member`]) — a member id from someone else's league
//! is a `404`.

use axum::{Json, extract::State};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};

use crate::auth::extractor::WritableUser;
use crate::entities::prelude::{LeagueMatchPlayer, LeaguePlayer};
use crate::entities::{league_match_player, league_player};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::{require_game, validate_name};
use crate::handlers::tools::life::{require_single_link, resolve_commander_ref, resolve_deck_ref};
use crate::state::AppState;

use super::load::league_detail;
use super::{
    AddLeaguePlayerRequest, LeagueDetail, MAX_PLAYER_NAME, MAX_ROSTER, UpdateLeaguePlayerRequest,
    load_league, load_member, name_key, require_open, touch_league,
};

/// Add a league player
///
/// `POST /api/tools/{game}/leagues/{league_id}/players` -> add a member to the roster,
/// optionally with a default deck (one of yours) **or** commander — what a match started from
/// the league seats them with. Names are unique per league, case-insensitively.
#[utoipa::path(
    post,
    path = "/api/tools/{game}/leagues/{league_id}/players",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
    ),
    request_body = AddLeaguePlayerRequest,
    responses(
        (status = 200, description = "The league with the new member.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the league is not the caller's, `deck_id` is not one of their decks, or `commander_card_id` is not a card in the catalog."),
        (status = 409, description = "The league is finished, or a member already has that name."),
        (status = 422, description = "A blank/oversized name, both a deck and a commander, or a full roster (64)."),
    ),
)]
pub async fn add_league_player(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<AddLeaguePlayerRequest>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        add_league_player_for(&state, user.id, &game, league_id, payload).await?,
    ))
}

/// The core behind [`add_league_player`].
pub(crate) async fn add_league_player_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
    payload: AddLeaguePlayerRequest,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let league = load_league(&state.db, user_id, game, league_id).await?;
    require_open(&league)?;

    let name = validate_name(&payload.name, "player name", MAX_PLAYER_NAME)?;
    let deck_id = resolve_deck_ref(state, user_id, game, payload.deck_id).await?;
    let commander_card_id = resolve_commander_ref(state, game, payload.commander_card_id).await?;
    require_single_link(deck_id, commander_card_id)?;

    let roster = LeaguePlayer::find()
        .filter(league_player::Column::LeagueId.eq(league.id))
        .order_by_desc(league_player::Column::Position)
        .all(&state.db)
        .await?;
    if roster.len() >= MAX_ROSTER {
        return Err(AppError::Validation(format!(
            "a league can have at most {MAX_ROSTER} players"
        )));
    }
    ensure_unique_name(&state.db, league.id, &name, None).await?;
    let position = roster.first().map_or(0, |m| m.position + 1);

    let now = Utc::now();
    let txn = state.db.begin().await?;
    league_player::ActiveModel {
        league_id: Set(league.id),
        position: Set(position),
        name_key: Set(name_key(&name)),
        name: Set(name),
        deck_id: Set(deck_id),
        commander_card_id: Set(commander_card_id),
        dropped: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&txn)
    .await?;
    touch_league(&txn, league.id, now).await?;
    txn.commit().await?;

    league_detail(&state.db, league).await
}

/// Edit a league player
///
/// `PATCH /api/tools/{game}/leagues/{league_id}/players/{player_id}` -> rename a member, change
/// their default deck or commander, or drop / reinstate them. Each field is optional (absent =
/// unchanged); `null` unlinks a default, and linking a deck clears the commander (and vice
/// versa) unless the request names both, which is a `422`. A dropped member keeps their record
/// and past matches but is skipped when the next round is drawn. A rename does not touch the
/// seat names of games already played.
#[utoipa::path(
    patch,
    path = "/api/tools/{game}/leagues/{league_id}/players/{player_id}",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
        ("player_id" = i32, Path, description = "Roster member id"),
    ),
    request_body = UpdateLeaguePlayerRequest,
    responses(
        (status = 200, description = "The league with the member updated.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the league/member is not the caller's, `deck_id` is not one of their decks, or `commander_card_id` is not a card in the catalog."),
        (status = 409, description = "The league is finished, or another member already has that name."),
        (status = 422, description = "A blank/oversized name, or both a deck and a commander."),
    ),
)]
pub async fn update_league_player(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id, player_id)): Path<(String, i32, i32)>,
    JsonBody(payload): JsonBody<UpdateLeaguePlayerRequest>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        update_league_player_for(&state, user.id, &game, league_id, player_id, payload).await?,
    ))
}

/// The core behind [`update_league_player`].
pub(crate) async fn update_league_player_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
    player_id: i32,
    payload: UpdateLeaguePlayerRequest,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let league = load_league(&state.db, user_id, game, league_id).await?;
    require_open(&league)?;
    let member = load_member(&state.db, league.id, player_id).await?;

    let name = match payload.name {
        Some(name) => {
            let name = validate_name(&name, "player name", MAX_PLAYER_NAME)?;
            ensure_unique_name(&state.db, league.id, &name, Some(member.id)).await?;
            Some(name)
        }
        None => None,
    };

    // Resolve whichever link the request names; the one it doesn't name is kept — unless the
    // other was just linked, since a member's default is a deck *or* a commander.
    let deck_change = payload.deck_id.into_change();
    let commander_change = payload.commander_card_id.into_change();
    let deck_named = deck_change.is_some();
    let commander_named = commander_change.is_some();
    let new_deck = match deck_change {
        Some(deck) => resolve_deck_ref(state, user_id, game, deck).await?,
        None => member.deck_id,
    };
    let new_commander = match commander_change {
        Some(card) => resolve_commander_ref(state, game, card).await?,
        None => member.commander_card_id,
    };
    let (deck_id, commander_card_id) = match (deck_named, commander_named) {
        (true, false) if new_deck.is_some() => (new_deck, None),
        (false, true) if new_commander.is_some() => (None, new_commander),
        _ => (new_deck, new_commander),
    };
    require_single_link(deck_id, commander_card_id)?;

    let now = Utc::now();
    let mut active: league_player::ActiveModel = member.into();
    if let Some(name) = name {
        active.name_key = Set(name_key(&name));
        active.name = Set(name);
    }
    active.deck_id = Set(deck_id);
    active.commander_card_id = Set(commander_card_id);
    if let Some(dropped) = payload.dropped {
        active.dropped = Set(dropped);
    }
    active.updated_at = Set(now);
    let txn = state.db.begin().await?;
    active.update(&txn).await?;
    touch_league(&txn, league.id, now).await?;
    txn.commit().await?;

    league_detail(&state.db, league).await
}

/// Remove a league player
///
/// `DELETE /api/tools/{game}/leagues/{league_id}/players/{player_id}` -> take a member off the
/// roster. Only a member who has never been paired can be removed — one in any match (a bye
/// included) is a `409`, because their results are part of other members' standings: **drop**
/// them instead (`PATCH` with `dropped: true`).
#[utoipa::path(
    delete,
    path = "/api/tools/{game}/leagues/{league_id}/players/{player_id}",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
        ("player_id" = i32, Path, description = "Roster member id"),
    ),
    responses(
        (status = 200, description = "The league with the member removed.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the league/member is not the caller's."),
        (status = 409, description = "The league is finished, or the member is in a match (drop them instead)."),
    ),
)]
pub async fn remove_league_player(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id, player_id)): Path<(String, i32, i32)>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        remove_league_player_for(&state, user.id, &game, league_id, player_id).await?,
    ))
}

/// The core behind [`remove_league_player`].
pub(crate) async fn remove_league_player_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
    player_id: i32,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let league = load_league(&state.db, user_id, game, league_id).await?;
    require_open(&league)?;
    let member = load_member(&state.db, league.id, player_id).await?;

    let paired = LeagueMatchPlayer::find()
        .filter(league_match_player::Column::LeaguePlayerId.eq(member.id))
        .count(&state.db)
        .await?;
    if paired > 0 {
        return Err(AppError::Conflict(
            "this player is in a match; drop them instead".to_string(),
        ));
    }

    let now = Utc::now();
    let txn = state.db.begin().await?;
    LeaguePlayer::delete_by_id(member.id).exec(&txn).await?;
    renumber(&txn, league.id, now).await?;
    touch_league(&txn, league.id, now).await?;
    txn.commit().await?;

    league_detail(&state.db, league).await
}

/// Rewrite the roster's `position` 0-based and gap-free (only rows that move are written).
async fn renumber<C: ConnectionTrait>(
    db: &C,
    league_id: i32,
    now: chrono::DateTime<Utc>,
) -> Result<(), AppError> {
    let roster = LeaguePlayer::find()
        .filter(league_player::Column::LeagueId.eq(league_id))
        .order_by_asc(league_player::Column::Position)
        .order_by_asc(league_player::Column::Id)
        .all(db)
        .await?;
    for (position, member) in roster.into_iter().enumerate() {
        let position = position as i32;
        if member.position == position {
            continue;
        }
        let mut active: league_player::ActiveModel = member.into();
        active.position = Set(position);
        active.updated_at = Set(now);
        active.update(db).await?;
    }
    Ok(())
}

/// 409 if another member of the league already answers to `name` case-insensitively
/// (excluding `exclude_id` on a rename). A belt in front of the unique `(league_id, name_key)`
/// index, so an ordinary clash is a clean 409 rather than the index violation.
pub(super) async fn ensure_unique_name<C: ConnectionTrait>(
    db: &C,
    league_id: i32,
    name: &str,
    exclude_id: Option<i32>,
) -> Result<(), AppError> {
    let existing = LeaguePlayer::find()
        .filter(league_player::Column::LeagueId.eq(league_id))
        .filter(league_player::Column::NameKey.eq(name_key(name)))
        .one(db)
        .await?;
    if let Some(m) = existing
        && Some(m.id) != exclude_id
    {
        return Err(AppError::Conflict(format!(
            "a player named \"{name}\" is already in this league"
        )));
    }
    Ok(())
}
