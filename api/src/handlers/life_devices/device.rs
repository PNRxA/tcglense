//! The life-counter device protocol (`/api/life-devices/device/…`) — the firmware's whole
//! contract, written up in `docs/api-contracts.md#life-counter-devices-api-contract`.
//!
//! Pairing is the shared device flow (kind `life_counter`). The four game routes take a
//! [`LifeCounterDevice`] and reach only its owner's `mtg` life-counter games, through the
//! life counter's own cores (`handlers::tools::life`): a foreign game is that module's `404`,
//! a finished one its `409` (here with the stable `game_finished` code), and a life change is
//! `adjust_life_with` — the same history row a tap in the app writes, the device's
//! `change_id` remembered on the same transaction.

use axum::{Json, extract::State, http::StatusCode};

use super::dto::{
    CreateGameRequest, CreateGameResponse, GameQuery, GameWaitResponse, GamesQuery, GamesResponse,
    LifeChangeRequest, LifeChangeResponse, LifeDeviceTokenResponse,
};
use crate::{
    devices::{DeviceKind, store},
    error::AppError,
    extract::{JsonBody, Path, Query},
    handlers::{
        devices::{
            dto::{DevicePairRequest, DevicePairResponse, DeviceTokenRequest},
            pairing::{TokenPoll, pair_for, token_for},
        },
        tools::life::{
            AdjustLifeRequest, Adjusted, CreateLifeSessionRequest, DeviceChangeKey, LifeSeatInput,
            adjust_life_with, create_session_for, list_sessions_for, load_session, seats_of,
        },
    },
    life_devices::{
        DEFAULT_GAMES, DEVICE_GAME, MAX_DELTA, MAX_GAMES, MAX_PLAYER_COUNT, MAX_WAIT_SECS,
        RECHECK_EVERY, changes,
        extractor::{LifeCounterDevice, unauthorized},
        view::DeviceGame,
    },
    state::AppState,
};

/// `POST /api/life-devices/device/pair` — open a pairing. Unauthenticated (per-IP limited,
/// `IpRoute::LifeDevicePair`).
pub async fn pair(
    State(state): State<AppState>,
    JsonBody(body): JsonBody<DevicePairRequest>,
) -> Result<Json<DevicePairResponse>, AppError> {
    Ok(Json(pair_for(&state, DeviceKind::LifeCounter, body).await?))
}

/// `POST /api/life-devices/device/token` — `pending` until approved, then the `tcgd_` token
/// exactly once; `401` for an unknown, expired, already exchanged or other-kind secret.
pub async fn token(
    State(state): State<AppState>,
    JsonBody(body): JsonBody<DeviceTokenRequest>,
) -> Result<Json<LifeDeviceTokenResponse>, AppError> {
    match token_for(&state, DeviceKind::LifeCounter, body).await? {
        TokenPoll::Pending => Ok(Json(LifeDeviceTokenResponse::Pending)),
        TokenPoll::Approved { token, device } => Ok(Json(LifeDeviceTokenResponse::Approved {
            token,
            device_id: device.id,
            name: device.name,
        })),
    }
}

/// The game as the device sees it, read fresh: the life counter's own ownership check
/// (`404` for a foreign, other-game or deleted session) plus its seats in display order.
async fn device_game(state: &AppState, user_id: i32, game_id: i32) -> Result<DeviceGame, AppError> {
    let session = load_session(state, user_id, DEVICE_GAME, game_id).await?;
    let seats = seats_of(&state.db, session.id).await?;
    Ok(DeviceGame::from_session(&session, &seats))
}

/// `GET /api/life-devices/device/games?limit=<1..20>` — the owner's active games, newest
/// first. Stamps `last_seen_at`.
pub async fn list_games(
    State(state): State<AppState>,
    LifeCounterDevice(device): LifeCounterDevice,
    Query(query): Query<GamesQuery>,
) -> Result<Json<GamesResponse>, AppError> {
    store::stamp_seen(&state.db, DeviceKind::LifeCounter, device.id).await?;
    let limit = query.limit.unwrap_or(DEFAULT_GAMES).clamp(1, MAX_GAMES);
    let sessions = list_sessions_for(
        &state,
        device.user_id,
        DEVICE_GAME,
        Some(crate::handlers::tools::life::STATUS_ACTIVE),
        Some(limit),
        0,
    )
    .await?;
    Ok(Json(GamesResponse {
        games: sessions.iter().map(DeviceGame::from_response).collect(),
    }))
}

/// `POST /api/life-devices/device/games` — start a game: `player_count` unnamed seats, or a
/// rematch of `from_game_id` (exactly one). The life counter's own create core validates
/// the rest (starting life, format, the 2000-game cap, a foreign rematch's `404`). `201`.
pub async fn create_game(
    State(state): State<AppState>,
    LifeCounterDevice(device): LifeCounterDevice,
    JsonBody(body): JsonBody<CreateGameRequest>,
) -> Result<(StatusCode, Json<CreateGameResponse>), AppError> {
    let players = match (body.player_count, body.from_game_id) {
        (Some(count), None) => {
            if !(1..=MAX_PLAYER_COUNT).contains(&count) {
                return Err(AppError::Validation(format!(
                    "player_count must be between 1 and {MAX_PLAYER_COUNT}"
                )));
            }
            (0..count).map(|_| LifeSeatInput::default()).collect()
        }
        (None, Some(_)) => Vec::new(),
        _ => {
            return Err(AppError::Validation(
                "send exactly one of player_count or from_game_id".to_string(),
            ));
        }
    };
    let created = create_session_for(
        &state,
        device.user_id,
        DEVICE_GAME,
        CreateLifeSessionRequest {
            format: body.format,
            starting_life: body.starting_life,
            players,
            from_session_id: body.from_game_id,
            ..Default::default()
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreateGameResponse {
            game: DeviceGame::from_response(&created.session),
        }),
    ))
}

/// `GET /api/life-devices/device/games/{game_id}?since=&wait=<0..25>` — the game at once
/// when `since` isn't its current version, else wait (≤ 25 s) for it to change. Stamps
/// `last_seen_at`.
///
/// No database connection is held while waiting: both wake-ups (the game's, the device's)
/// are armed **before** each read, each read is its own pooled query, and the game is
/// re-read at least every 5 s so a change through another instance still arrives. An unpair
/// or a password reset during the wait is the `401`; a deletion the `404`.
pub async fn read_game(
    State(state): State<AppState>,
    LifeCounterDevice(device): LifeCounterDevice,
    Path(game_id): Path<i32>,
    Query(query): Query<GameQuery>,
) -> Result<Json<GameWaitResponse>, AppError> {
    store::stamp_seen(&state.db, DeviceKind::LifeCounter, device.id).await?;
    let wait = std::time::Duration::from_secs(query.wait.unwrap_or(0).min(MAX_WAIT_SECS));
    let deadline = tokio::time::Instant::now() + wait;
    let game_signal = state.life_signals.handle(game_id);
    let device_signal = state.device_signals.handle(device.id);
    loop {
        // Arm both wake-ups before looking, so a change between the look and the wait is
        // never missed.
        let game_woken = game_signal.notified();
        tokio::pin!(game_woken);
        game_woken.as_mut().enable();
        let device_woken = device_signal.notified();
        tokio::pin!(device_woken);
        device_woken.as_mut().enable();

        let game = device_game(&state, device.user_id, game_id).await?;
        if query.since.as_deref() != Some(game.version.as_str()) {
            return Ok(Json(GameWaitResponse {
                changed: true,
                game: Some(game),
            }));
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Ok(Json(GameWaitResponse {
                changed: false,
                game: None,
            }));
        }
        let nap = (deadline - now).min(RECHECK_EVERY);
        tokio::select! {
            () = &mut game_woken => {}
            () = &mut device_woken => {}
            () = tokio::time::sleep(nap) => {}
        }
        // Unpaired (or swept by a password reset) while waiting: the token is dead.
        if !store::exists(&state.db, DeviceKind::LifeCounter, device.id).await? {
            return Err(unauthorized());
        }
    }
}

/// `POST /api/life-devices/device/games/{game_id}/players/{player_id}/life` — move one
/// seat's life by `delta`, idempotent per `change_id`. Checks in the contract's order: the
/// field bounds here, then the game, finished, seat, and under the game's write lock the
/// `change_id`, the history cap and the apply (`adjust_life_with`).
pub async fn change_life(
    State(state): State<AppState>,
    LifeCounterDevice(device): LifeCounterDevice,
    Path((game_id, player_id)): Path<(i32, i32)>,
    JsonBody(body): JsonBody<LifeChangeRequest>,
) -> Result<Json<LifeChangeResponse>, AppError> {
    if body.delta == 0 || !(-MAX_DELTA..=MAX_DELTA).contains(&body.delta) {
        return Err(AppError::Validation(format!(
            "delta must be a non-zero integer between -{MAX_DELTA} and {MAX_DELTA}"
        )));
    }
    changes::validate_change_id(&body.change_id)?;
    let adjusted = adjust_life_with(
        &state,
        device.user_id,
        DEVICE_GAME,
        game_id,
        player_id,
        AdjustLifeRequest {
            delta: Some(body.delta),
            life: None,
            counter: None,
            source_player_id: None,
        },
        Some(DeviceChangeKey {
            device_id: device.id,
            change_id: &body.change_id,
        }),
    )
    .await
    .map_err(|err| match err {
        // The core's only conflict is its finished-game gate.
        AppError::Conflict(message) => AppError::CodedConflict {
            code: "game_finished",
            message,
        },
        other => other,
    })?;
    let (duplicate, event_id) = match adjusted {
        Adjusted::Applied(change) => (false, change.event.id),
        Adjusted::Duplicate { event_id } => (true, event_id),
    };
    let game = device_game(&state, device.user_id, game_id).await?;
    Ok(Json(LifeChangeResponse {
        duplicate,
        event_id,
        game,
    }))
}
