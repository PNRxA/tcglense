//! Rounds and matches: draw the next round, pair members by hand, attach an existing
//! life-counter game, start a match as a new game, and delete a match. All take
//! [`WritableUser`] and refuse a finished league (`409`), and every one opens with
//! [`begin_league_write`] — the league row locked first, then every gate (the latest round's
//! state, the next round and table number, the caps) read through that transaction.
//!
//! The only writes this module makes outside the league's own tables are to a tracked game's
//! seats — `life_session_players.league_player_id`, the roster member sitting there — and to
//! the game a match's start creates through the life counter's own insert core. A life
//! session is **never deleted** from here: deleting a match only clears its seats' links.

use std::collections::{HashMap, HashSet};

use axum::{Json, extract::State};
use chrono::Utc;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, Set,
};

use crate::auth::extractor::WritableUser;
use crate::db::is_unique_violation;
use crate::entities::prelude::{
    LeagueMatch, LeagueMatchPlayer, LeaguePlayer, LifeSession, LifeSessionPlayer,
};
use crate::entities::{
    league_match, league_match_player, league_player, life_session, life_session_player,
};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::require_game;
use crate::handlers::tools::life::counters::default_counters_for;
use crate::handlers::tools::life::{
    MAX_SESSION_NAME, NewSession, ResolvedSeat, commanders_by_id, deck_names_by_id,
    default_layout_for, default_rotation_for, insert_session_on, load_session_on,
    require_session_capacity, seats_of, session_detail,
};
use crate::play::rng::PlayRng;
use crate::state::AppState;

use super::load::{LeagueData, league_detail};
use super::pairing::{self, Entrant, Method, PairingError};
use super::standings::{self, Scoring};
use super::{
    AttachLeagueMatchRequest, CreateLeagueMatchRequest, CreateLeagueRoundRequest, LeagueDetail,
    LeagueMatchStarted, MATCH_ACTIVE, MATCH_PENDING, MAX_MATCHES, MAX_POD_SIZE, MAX_ROSTER,
    MAX_ROUNDS, begin_league_write, load_match, name_key, require_open, validate_pod_size,
    validate_round,
};

/// Draw the next round
///
/// `POST /api/tools/{game}/leagues/{league_id}/rounds` -> pair every active (not dropped) member
/// into pods for the next round and return the league. The server draws the pairing — `swiss`
/// (the default) shuffles and then orders by points, so like scores meet and ties fall at
/// random (round one is fully random); `random` is a uniform shuffle. At pod size 2 an odd
/// member out gets a **bye** (the lowest-placed member without one yet) and rematches are
/// avoided while a fresh opponent remains; at pod size 3+ everyone plays, in balanced pods.
/// `pod_size` overrides the league's for this round only.
///
/// The previous round must be complete first: any pending or active match in the latest round
/// is a `409` (finish or delete it).
#[utoipa::path(
    post,
    path = "/api/tools/{game}/leagues/{league_id}/rounds",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
    ),
    request_body = CreateLeagueRoundRequest,
    responses(
        (status = 200, description = "The league with the new round.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the league is not the caller's."),
        (status = 409, description = "The league is finished, or the latest round still has a pending or active match."),
        (status = 422, description = "An unknown method, a bad pod size, fewer than two active players, or over the round (100) / match (1000) cap."),
    ),
)]
pub async fn create_round(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<CreateLeagueRoundRequest>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        create_round_for(&state, user.id, &game, league_id, payload).await?,
    ))
}

/// The core behind [`create_round`].
pub(crate) async fn create_round_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
    payload: CreateLeagueRoundRequest,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let now = Utc::now();
    let (txn, league) = begin_league_write(&state.db, user_id, game, league_id, now).await?;
    require_open(&league)?;
    let method = Method::parse(payload.method.as_deref())
        .ok_or_else(|| AppError::Validation("method must be swiss or random".to_string()))?;
    let pod_size = match payload.pod_size {
        Some(size) => validate_pod_size(size)?,
        None => league.pod_size,
    };

    // Read under the league's lock: a concurrent draw has either committed its round (and this
    // one sees it unfinished — a 409) or waits for this one to commit.
    let data = LeagueData::load(&txn, league).await?;
    let latest = data.latest_round();
    let unfinished = data
        .matches
        .iter()
        .any(|m| m.round == latest && matches!(data.state_of(m), MATCH_PENDING | MATCH_ACTIVE));
    if unfinished {
        return Err(AppError::Conflict(format!(
            "round {latest} still has a match to play; finish or delete it first"
        )));
    }
    let round = latest + 1;
    if round > MAX_ROUNDS {
        return Err(AppError::Validation(format!(
            "a league can have at most {MAX_ROUNDS} rounds"
        )));
    }

    // Points as the standings fold scores them right now — the same derivation the detail
    // shows, so swiss pairs exactly the table the organiser is looking at.
    let refs = data.refs(&txn).await?;
    let members = data.fold_members();
    let scoring = Scoring {
        win: i64::from(data.league.win_points),
        draw: i64::from(data.league.draw_points),
        loss: i64::from(data.league.loss_points),
    };
    let byes = data.byes();
    let points: HashMap<i32, i64> =
        standings::standings(&members, scoring, &data.outcomes(&refs), &byes)
            .into_iter()
            .map(|row| (row.league_player_id, row.points))
            .collect();
    let mut opponents = data.opponents();
    let entrants: Vec<Entrant> = data
        .members
        .iter()
        .filter(|m| !m.dropped)
        .map(|m| Entrant {
            id: m.id,
            points: points.get(&m.id).copied().unwrap_or(0),
            opponents: opponents.remove(&m.id).unwrap_or_default(),
            had_bye: byes.contains_key(&m.id),
        })
        .collect();

    let pods = pairing::pair(
        entrants,
        pod_size as usize,
        method,
        &mut PlayRng::from_entropy(),
    )
    .map_err(|PairingError::TooFewPlayers| {
        AppError::Validation("a round needs at least two active players".to_string())
    })?;
    if data.matches.len() + pods.len() > MAX_MATCHES {
        return Err(AppError::Validation(format!(
            "a league can have at most {MAX_MATCHES} matches"
        )));
    }

    for (index, pod) in pods.iter().enumerate() {
        insert_match(
            &txn,
            data.league.id,
            round,
            index as i32 + 1,
            None,
            pod,
            now,
        )
        .await?;
    }
    txn.commit().await?;

    league_detail(&state.db, data.league).await
}

/// Pair a match by hand
///
/// `POST /api/tools/{game}/leagues/{league_id}/matches` -> add one pod of 1 (a **bye**) to 12
/// distinct members, in seat order, to a round (`round`, else the latest, else round 1) as its
/// next table. Dropped members may be paired by hand.
#[utoipa::path(
    post,
    path = "/api/tools/{game}/leagues/{league_id}/matches",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
    ),
    request_body = CreateLeagueMatchRequest,
    responses(
        (status = 200, description = "The league with the new match.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the league is not the caller's."),
        (status = 409, description = "The league is finished."),
        (status = 422, description = "No players, over 12, a repeated id, an id that is not a member of this league, a bad round, or over the match cap (1000)."),
    ),
)]
pub async fn create_match(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<CreateLeagueMatchRequest>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        create_match_for(&state, user.id, &game, league_id, payload).await?,
    ))
}

/// The core behind [`create_match`].
pub(crate) async fn create_match_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
    payload: CreateLeagueMatchRequest,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let now = Utc::now();
    let (txn, league) = begin_league_write(&state.db, user_id, game, league_id, now).await?;
    require_open(&league)?;

    let ids = payload.player_ids;
    if ids.is_empty() || ids.len() > MAX_POD_SIZE {
        return Err(AppError::Validation(format!(
            "a match has 1 (a bye) to {MAX_POD_SIZE} players"
        )));
    }
    let distinct: HashSet<i32> = ids.iter().copied().collect();
    if distinct.len() != ids.len() {
        return Err(AppError::Validation(
            "a player can sit at a match only once".to_string(),
        ));
    }

    let data = LeagueData::load(&txn, league).await?;
    let roster: HashSet<i32> = data.members.iter().map(|m| m.id).collect();
    // A foreign or unknown id is a bad request body, not a missing resource — the league itself
    // was found — so it is a 422 like any other invalid list entry.
    if !ids.iter().all(|id| roster.contains(id)) {
        return Err(AppError::Validation(
            "every player must be a member of this league".to_string(),
        ));
    }
    let round = target_round(&data, payload.round)?;
    require_match_capacity(&data)?;

    insert_match(
        &txn,
        data.league.id,
        round,
        next_table(&data, round),
        None,
        &ids,
        now,
    )
    .await?;
    txn.commit().await?;

    league_detail(&state.db, data.league).await
}

/// Attach a tracked game
///
/// `POST /api/tools/{game}/leagues/{league_id}/matches/attach` -> turn one of your life-counter
/// games (active or already finished) into a match of this league. Its seats are matched to
/// roster members by name (trimmed, case-insensitively); a seat whose name matches nobody adds a
/// new member, carrying the seat's deck or commander as their default. The match is filed under
/// `round` (else the latest round, else round 1) as its next table, and a finished game counts
/// towards the standings at once.
///
/// This writes each seat's roster link — the one change ever made to a finished game's seats,
/// and only that metadata: never a life total or a result.
#[utoipa::path(
    post,
    path = "/api/tools/{game}/leagues/{league_id}/matches/attach",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
    ),
    request_body = AttachLeagueMatchRequest,
    responses(
        (status = 200, description = "The league with the attached match.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the league is not the caller's, or the session is not one of their games for this game."),
        (status = 409, description = "The league is finished, or the game is already a league match."),
        (status = 422, description = "A game of fewer than two seats, two seats answering to the same member, a full roster (64), a bad round, or over the match cap (1000)."),
    ),
)]
pub async fn attach_match(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<AttachLeagueMatchRequest>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        attach_match_for(&state, user.id, &game, league_id, payload).await?,
    ))
}

/// A roster member a seat maps to: one that exists, or one attaching will create.
enum SeatMember {
    Existing(i32),
    /// Index into the new members list.
    New(usize),
}

/// The core behind [`attach_match`].
pub(crate) async fn attach_match_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
    payload: AttachLeagueMatchRequest,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let now = Utc::now();
    let (txn, league) = begin_league_write(&state.db, user_id, game, league_id, now).await?;
    require_open(&league)?;
    let session = load_session_on(&txn, user_id, game, payload.session_id).await?;
    // Under this league's lock a second attach of the same game *here* waits and then sees the
    // first's match. One racing it into a **different** league holds another lock; the unique
    // `session_id` index decides that race, and `insert_match` answers its loser with this
    // same 409.
    if session_in_a_match(&txn, session.id).await? {
        return Err(already_a_match());
    }
    let seats = seats_of(&txn, session.id).await?;
    if seats.len() < 2 {
        return Err(AppError::Validation(
            "a league match needs at least two players".to_string(),
        ));
    }

    let data = LeagueData::load(&txn, league).await?;
    let round = target_round(&data, payload.round)?;
    require_match_capacity(&data)?;

    // Map every seat to a member by its name key; an unknown name becomes a new member.
    let by_key: HashMap<String, i32> = data
        .members
        .iter()
        .map(|m| (m.name_key.clone(), m.id))
        .collect();
    let mut seen = HashSet::new();
    let mut new_members: Vec<&life_session_player::Model> = Vec::new();
    let mut mapping: Vec<SeatMember> = Vec::with_capacity(seats.len());
    for seat in &seats {
        let key = name_key(&seat.name);
        if !seen.insert(key.clone()) {
            return Err(AppError::Validation(format!(
                "two seats answer to \"{}\"; rename one first",
                seat.name.trim()
            )));
        }
        mapping.push(match by_key.get(&key) {
            Some(id) => SeatMember::Existing(*id),
            None => {
                new_members.push(seat);
                SeatMember::New(new_members.len() - 1)
            }
        });
    }
    if data.members.len() + new_members.len() > MAX_ROSTER {
        return Err(AppError::Validation(format!(
            "a league can have at most {MAX_ROSTER} players"
        )));
    }

    // A new member carries the seat's deck or commander as their default — only if it still
    // resolves (scoped to the caller's decks / this game's catalog), never a dangling id.
    let decks = deck_names_by_id(
        &txn,
        user_id,
        game,
        new_members.iter().filter_map(|s| s.deck_id).collect(),
    )
    .await?;
    let commanders = commanders_by_id(
        &txn,
        game,
        new_members
            .iter()
            .filter_map(|s| s.commander_card_id)
            .collect(),
    )
    .await?;

    let first_position = data
        .members
        .iter()
        .map(|m| m.position + 1)
        .max()
        .unwrap_or(0);
    let mut created = Vec::with_capacity(new_members.len());
    for (next_position, seat) in (first_position..).zip(&new_members) {
        let name = seat.name.trim().to_string();
        let member = league_player::ActiveModel {
            league_id: Set(data.league.id),
            position: Set(next_position),
            name_key: Set(name_key(&name)),
            name: Set(name),
            deck_id: Set(seat.deck_id.filter(|id| decks.contains_key(id))),
            commander_card_id: Set(seat
                .commander_card_id
                .filter(|id| commanders.contains_key(id))),
            dropped: Set(false),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(&txn)
        .await
        .map_err(|err| {
            // The roster's unique `(league_id, name_key)`: unreachable under the league's
            // lock (the names were read through it), but a clash is a 409, never a 500.
            if is_unique_violation(&err) {
                AppError::Conflict(format!(
                    "a player named \"{}\" is already in this league",
                    seat.name.trim()
                ))
            } else {
                err.into()
            }
        })?;
        created.push(member.id);
    }

    let mut member_ids = Vec::with_capacity(seats.len());
    for (seat, member) in seats.iter().zip(&mapping) {
        let member_id = match member {
            SeatMember::Existing(id) => *id,
            SeatMember::New(index) => created[*index],
        };
        // The metadata-only seat write — see the handler doc. Deliberately not through a
        // life-seat core: those refuse a finished game, and this must not touch life or result.
        LifeSessionPlayer::update_many()
            .col_expr(
                life_session_player::Column::LeaguePlayerId,
                Expr::value(Some(member_id)),
            )
            .filter(life_session_player::Column::Id.eq(seat.id))
            .exec(&txn)
            .await?;
        member_ids.push(member_id);
    }
    insert_match(
        &txn,
        data.league.id,
        round,
        next_table(&data, round),
        Some(session.id),
        &member_ids,
        now,
    )
    .await?;
    txn.commit().await?;

    league_detail(&state.db, data.league).await
}

/// Delete a match
///
/// `DELETE /api/tools/{game}/leagues/{league_id}/matches/{match_id}` -> remove a match (or a
/// bye) from its round. Its life-counter game, if any, is **kept** — only its seats' link to
/// the roster is cleared, so it stops counting towards the standings but stays in your play
/// history.
#[utoipa::path(
    delete,
    path = "/api/tools/{game}/leagues/{league_id}/matches/{match_id}",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
        ("match_id" = i32, Path, description = "Match id"),
    ),
    responses(
        (status = 200, description = "The league without the match.", body = LeagueDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the league/match is not the caller's."),
        (status = 409, description = "The league is finished."),
    ),
)]
pub async fn delete_match(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id, match_id)): Path<(String, i32, i32)>,
) -> Result<Json<LeagueDetail>, AppError> {
    Ok(Json(
        delete_match_for(&state, user.id, &game, league_id, match_id).await?,
    ))
}

/// The core behind [`delete_match`].
pub(crate) async fn delete_match_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
    match_id: i32,
) -> Result<LeagueDetail, AppError> {
    require_game(game)?;
    let (txn, league) = begin_league_write(&state.db, user_id, game, league_id, Utc::now()).await?;
    require_open(&league)?;
    let found = load_match(&txn, league.id, match_id).await?;

    if let Some(session_id) = found.session_id {
        // A game is in at most one match, so every link in it is this match's.
        LifeSessionPlayer::update_many()
            .col_expr(
                life_session_player::Column::LeaguePlayerId,
                Expr::value(Option::<i32>::None),
            )
            .filter(life_session_player::Column::SessionId.eq(session_id))
            .exec(&txn)
            .await?;
    }
    LeagueMatch::delete_by_id(found.id).exec(&txn).await?;
    txn.commit().await?;

    league_detail(&state.db, league).await
}

/// Start a match
///
/// `POST /api/tools/{game}/leagues/{league_id}/matches/{match_id}/start` -> open a life-counter
/// game for a pending match and link it: named "{league} — Round {r}, Table {t}", the league's
/// format and starting life, the usual layout for the table size, one seat per paired member
/// in seat order (with their default deck or commander if it still resolves). Returns the new
/// game — to navigate to — and the league. Record its result on the life counter as usual; the
/// standings pick it up when it finishes.
///
/// Only a pending match starts: a bye, or a match whose game still exists, is a `409`. A match
/// whose game was deleted is pending again and starts afresh.
#[utoipa::path(
    post,
    path = "/api/tools/{game}/leagues/{league_id}/matches/{match_id}/start",
    tag = "Tools",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("league_id" = i32, Path, description = "League id"),
        ("match_id" = i32, Path, description = "Match id"),
    ),
    responses(
        (status = 200, description = "The new game and the league.", body = LeagueMatchStarted),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the league/match is not the caller's."),
        (status = 409, description = "The league is finished, the match is a bye, or it already has a game."),
        (status = 422, description = "Over the per-game tracked-game cap."),
    ),
)]
pub async fn start_match(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, league_id, match_id)): Path<(String, i32, i32)>,
) -> Result<Json<LeagueMatchStarted>, AppError> {
    Ok(Json(
        start_match_for(&state, user.id, &game, league_id, match_id).await?,
    ))
}

/// The core behind [`start_match`].
pub(crate) async fn start_match_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    league_id: i32,
    match_id: i32,
) -> Result<LeagueMatchStarted, AppError> {
    require_game(game)?;
    let now = Utc::now();
    let (txn, league) = begin_league_write(&state.db, user_id, game, league_id, now).await?;
    require_open(&league)?;
    let found = load_match(&txn, league.id, match_id).await?;

    let paired = LeagueMatchPlayer::find()
        .filter(league_match_player::Column::MatchId.eq(found.id))
        .order_by_asc(league_match_player::Column::Position)
        .order_by_asc(league_match_player::Column::Id)
        .all(&txn)
        .await?;
    if paired.len() < 2 {
        return Err(AppError::Conflict("a bye has no game to start".to_string()));
    }
    if let Some(session_id) = found.session_id
        && session_exists(&txn, user_id, session_id).await?
    {
        return Err(AppError::Conflict(
            "this match already has a game".to_string(),
        ));
    }

    let member_ids: Vec<i32> = paired.iter().map(|p| p.league_player_id).collect();
    let members: HashMap<i32, league_player::Model> = LeaguePlayer::find()
        .filter(league_player::Column::Id.is_in(member_ids.clone()))
        .filter(league_player::Column::LeagueId.eq(league.id))
        .all(&txn)
        .await?
        .into_iter()
        .map(|m| (m.id, m))
        .collect();
    let decks = deck_names_by_id(
        &txn,
        user_id,
        game,
        members.values().filter_map(|m| m.deck_id).collect(),
    )
    .await?;
    let commanders = commanders_by_id(
        &txn,
        game,
        members
            .values()
            .filter_map(|m| m.commander_card_id)
            .collect(),
    )
    .await?;

    let count = member_ids.len();
    let layout = default_layout_for(count).to_string();
    let mut seats = Vec::with_capacity(count);
    for (position, id) in member_ids.iter().enumerate() {
        let Some(member) = members.get(id) else {
            continue;
        };
        // A default that no longer resolves is dropped, as a rematch drops a copied one.
        let deck_id = member.deck_id.filter(|d| decks.contains_key(d));
        let commander_card_id = member
            .commander_card_id
            .filter(|c| deck_id.is_none() && commanders.contains_key(c));
        seats.push(ResolvedSeat {
            name: member.name.clone(),
            deck_id,
            commander_card_id,
            starting_life: league.starting_life,
            rotation: default_rotation_for(&layout, position, count),
            league_player_id: Some(member.id),
        });
    }
    let header = NewSession {
        name: Some(
            format!(
                "{} — Round {}, Table {}",
                league.name, found.round, found.table_number
            )
            .chars()
            .take(MAX_SESSION_NAME)
            .collect(),
        ),
        format: league.format.clone(),
        starting_life: league.starting_life,
        layout,
        counters: default_counters_for(league.format.as_deref()),
    };
    require_session_capacity(&txn, user_id, game).await?;

    // The game and the match's link to it are one unit, decided under the league's lock (a
    // second start waits, then finds the first's game). The link stays a compare-and-set on
    // the `session_id` read above as a belt, so two starts can never both open a game.
    let session = insert_session_on(&txn, user_id, game, header, seats, now).await?;
    let mut link = LeagueMatch::update_many()
        .col_expr(
            league_match::Column::SessionId,
            Expr::value(Some(session.id)),
        )
        .filter(league_match::Column::Id.eq(found.id));
    link = match found.session_id {
        Some(stale) => link.filter(league_match::Column::SessionId.eq(stale)),
        None => link.filter(league_match::Column::SessionId.is_null()),
    };
    if link.exec(&txn).await?.rows_affected == 0 {
        return Err(AppError::Conflict(
            "this match already has a game".to_string(),
        ));
    }
    txn.commit().await?;

    Ok(LeagueMatchStarted {
        session: session_detail(state, user_id, &session).await?,
        league: league_detail(&state.db, league).await?,
    })
}

/// Insert one match and its players (in seat order).
async fn insert_match<C: ConnectionTrait>(
    db: &C,
    league_id: i32,
    round: i32,
    table_number: i32,
    session_id: Option<i32>,
    member_ids: &[i32],
    now: chrono::DateTime<Utc>,
) -> Result<league_match::Model, AppError> {
    let created = league_match::ActiveModel {
        league_id: Set(league_id),
        round: Set(round),
        table_number: Set(table_number),
        session_id: Set(session_id),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .map_err(match_insert_error)?;
    let rows: Vec<league_match_player::ActiveModel> = member_ids
        .iter()
        .enumerate()
        .map(|(position, id)| league_match_player::ActiveModel {
            match_id: Set(created.id),
            league_player_id: Set(*id),
            position: Set(position as i32),
            ..Default::default()
        })
        .collect();
    if !rows.is_empty() {
        LeagueMatchPlayer::insert_many(rows).exec(db).await?;
    }
    Ok(created)
}

/// The round a hand-made or attached match is filed under: the requested one, else the latest,
/// else round 1.
fn target_round(data: &LeagueData, requested: Option<i32>) -> Result<i32, AppError> {
    match requested {
        Some(round) => validate_round(round),
        None => Ok(data.latest_round().max(1)),
    }
}

/// The next free table number in `round`.
fn next_table(data: &LeagueData, round: i32) -> i32 {
    data.matches
        .iter()
        .filter(|m| m.round == round)
        .map(|m| m.table_number)
        .max()
        .unwrap_or(0)
        + 1
}

/// Refuse one more match past [`MAX_MATCHES`].
fn require_match_capacity(data: &LeagueData) -> Result<(), AppError> {
    if data.matches.len() >= MAX_MATCHES {
        return Err(AppError::Validation(format!(
            "a league can have at most {MAX_MATCHES} matches"
        )));
    }
    Ok(())
}

/// The answer to attaching a game that is already a match (of any league).
fn already_a_match() -> AppError {
    AppError::Conflict("this game is already a league match".to_string())
}

/// Map a failed match insert. The only unique index on `league_matches` is `session_id`, so a
/// unique violation is a game attached concurrently into another league (the in-transaction
/// check above can't see an uncommitted match of a league whose lock it doesn't hold) — the
/// same `409` as the ordinary already-attached case, never a `500`.
fn match_insert_error(err: sea_orm::DbErr) -> AppError {
    if is_unique_violation(&err) {
        already_a_match()
    } else {
        err.into()
    }
}

/// Whether a tracked game is already linked to a match (of any league).
async fn session_in_a_match<C: ConnectionTrait>(db: &C, session_id: i32) -> Result<bool, AppError> {
    Ok(LeagueMatch::find()
        .filter(league_match::Column::SessionId.eq(session_id))
        .one(db)
        .await?
        .is_some())
}

/// Whether a match's linked game still exists (and is the owner's).
async fn session_exists<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    session_id: i32,
) -> Result<bool, AppError> {
    Ok(LifeSession::find_by_id(session_id)
        .filter(life_session::Column::UserId.eq(user_id))
        .one(db)
        .await?
        .is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::league;

    /// The race the in-transaction check can't see — the same game attached concurrently into
    /// two different leagues, each under its own league's lock — ends at the unique
    /// `session_id` index; its loser must be the documented 409, never a 500. Driven
    /// deterministically by inserting the second match over the first.
    #[tokio::test]
    async fn a_session_already_matched_elsewhere_is_a_conflict_not_a_500() {
        let db = crate::test_support::migrated_memory_db().await;
        let user_id = crate::test_support::insert_user(&db, "attach-race@example.com").await;
        let now = Utc::now();
        let mut leagues = Vec::new();
        for name in ["One", "Two"] {
            let row = league::ActiveModel {
                user_id: Set(user_id),
                game: Set("mtg".to_string()),
                name: Set(name.to_string()),
                format: Set(None),
                pod_size: Set(2),
                starting_life: Set(20),
                win_points: Set(3),
                draw_points: Set(1),
                loss_points: Set(0),
                status: Set(super::super::LEAGUE_ACTIVE.to_string()),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(&db)
            .await
            .expect("league");
            leagues.push(row.id);
        }

        insert_match(&db, leagues[0], 1, 1, Some(42), &[], now)
            .await
            .expect("first match");
        let err = insert_match(&db, leagues[1], 1, 1, Some(42), &[], now)
            .await
            .expect_err("a game is in at most one match");
        assert!(
            matches!(&err, AppError::Conflict(msg) if msg == "this game is already a league match"),
            "{err:?}"
        );
        // Any other failure is passed through untouched.
        assert!(!matches!(
            match_insert_error(sea_orm::DbErr::Custom("boom".to_string())),
            AppError::Conflict(_)
        ));
    }
}
