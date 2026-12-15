//! A draft's lifecycle: open one (deal the packs and seat the bots), list the caller's, read
//! one, delete one. Every route is [`SessionUser`]; a read or delete proves ownership through
//! [`load_session`] first.

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};

use crate::auth::extractor::SessionUser;
use crate::auth::refresh::lock_user_session_state;
use crate::draft::{DraftCard, Table};
use crate::entities::draft_session;
use crate::entities::prelude::DraftSession;
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::catalog::product_draft_packs;
use crate::handlers::shared::{load_product, require_game};
use crate::state::AppState;

use super::view::{decode_table, encode_table, live_deck_ids, load_facts, session_view, summary};
use super::{
    DEFAULT_PACKS, DEFAULT_PLAYERS, DraftSessionList, DraftSessionView, MAX_PACKS, MAX_PLAYERS,
    MAX_SESSIONS_PER_GAME, MIN_PACKS, MIN_PLAYERS, STATUS_COMPLETE, STATUS_DRAFTING,
    StartDraftRequest, load_session,
};

/// Open a draft.
///
/// `POST /api/tools/{game}/draft/start` -> `201` with the new session's view. Deals
/// `players × packs_per_player` packs through the pack opener (Import rate class — it opens
/// up to the opener's whole bound), seats the bots and opens round one. `404` for an unknown
/// product; `422` for out-of-range seats or packs, a product that isn't draftable or past the
/// opener's bounds, a deal with no cards the catalog holds, or the per-game draft cap.
pub async fn start_draft(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(game): Path<String>,
    JsonBody(payload): JsonBody<StartDraftRequest>,
) -> Result<Response, AppError> {
    require_game(&game)?;
    let players = payload.players.unwrap_or(DEFAULT_PLAYERS);
    if !(MIN_PLAYERS..=MAX_PLAYERS).contains(&players) {
        return Err(AppError::Validation(format!(
            "players must be between {MIN_PLAYERS} and {MAX_PLAYERS}"
        )));
    }
    let packs_per_player = payload.packs_per_player.unwrap_or(DEFAULT_PACKS);
    if !(MIN_PACKS..=MAX_PACKS).contains(&packs_per_player) {
        return Err(AppError::Validation(format!(
            "packs_per_player must be between {MIN_PACKS} and {MAX_PACKS}"
        )));
    }
    let product = load_product(&state, &game, payload.product_id.trim()).await?;

    // A cheap early refusal before the opener runs; the cap itself is the re-check under the
    // per-user lock at the insert below.
    if held_drafts(&state.db, user.id, &game).await? >= MAX_SESSIONS_PER_GAME {
        return Err(at_cap());
    }

    let seed = payload.seed.unwrap_or_else(rand::random::<u32>);
    let dealt = product_draft_packs(&state, &game, &product, seed, players * packs_per_player)
        .await?
        .packs;
    if dealt.iter().all(Vec::is_empty) {
        return Err(AppError::Validation(
            "this product dealt no cards the catalog holds, so there is nothing to draft"
                .to_string(),
        ));
    }
    let packs: Vec<Vec<DraftCard>> = dealt
        .into_iter()
        .map(|pack| {
            pack.into_iter()
                .map(|(id, foil)| DraftCard { id, foil })
                .collect()
        })
        .collect();
    let ids: Vec<i32> = {
        let mut seen = std::collections::HashSet::new();
        packs
            .iter()
            .flatten()
            .map(|c| c.id)
            .filter(|id| seen.insert(*id))
            .collect()
    };
    let facts = load_facts(&state, &game, &ids).await?;
    let table = Table::deal(seed, players as usize, packs_per_player, packs, &facts);

    // The cap is exact, not a soft count: the insert runs in one transaction that first takes
    // the account's portable per-user lock (`lock_user_session_state` — the API-key cap's
    // seam), then counts and inserts under it. Concurrent starts serialise on that lock (a
    // row lock on Postgres, whose blocked `UPDATE` releases only after the winner commits, so
    // the `COUNT` after it — a fresh READ COMMITTED snapshot — sees the winner's row; SQLite's
    // single writer), so no two can both pass at 19.
    let txn = state.db.begin().await?;
    if !lock_user_session_state(&txn, user.id).await? {
        txn.rollback().await?;
        return Err(AppError::Unauthorized("user no longer exists".to_string()));
    }
    if held_drafts(&txn, user.id, &game).await? >= MAX_SESSIONS_PER_GAME {
        txn.rollback().await?;
        return Err(at_cap());
    }
    let now = Utc::now();
    let session = draft_session::ActiveModel {
        user_id: Set(user.id),
        game: Set(game.clone()),
        product_id: Set(product.external_id.clone()),
        product_name: Set(product.name.clone()),
        seed: Set(i64::from(seed)),
        players: Set(i32::try_from(players).unwrap_or(i32::MAX)),
        packs_per_player: Set(i32::try_from(packs_per_player).unwrap_or(i32::MAX)),
        status: Set(status_of(&table).to_string()),
        round: Set(i32::try_from(table.round).unwrap_or(i32::MAX)),
        pick_number: Set(1),
        state: Set(encode_table(&table)?),
        deck_id: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&txn)
    .await?;
    txn.commit().await?;

    let view = session_view(&state, &session, &table).await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

/// How many drafts `user_id` keeps for `game`, drafting and complete alike.
async fn held_drafts<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
) -> Result<u64, AppError> {
    Ok(DraftSession::find()
        .filter(draft_session::Column::UserId.eq(user_id))
        .filter(draft_session::Column::Game.eq(game))
        .count(db)
        .await?)
}

/// The per-game cap's 422.
fn at_cap() -> AppError {
    AppError::Validation(format!(
        "you can keep at most {MAX_SESSIONS_PER_GAME} drafts; delete one to start another"
    ))
}

/// The status column for a table.
pub(super) fn status_of(table: &Table) -> &'static str {
    if table.complete {
        STATUS_COMPLETE
    } else {
        STATUS_DRAFTING
    }
}

/// List your drafts.
///
/// `GET /api/tools/{game}/draft/sessions` -> the caller's drafts for `game`, newest first
/// (at most [`MAX_SESSIONS_PER_GAME`], so unpaged).
pub async fn list_drafts(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(game): Path<String>,
) -> Result<Json<DraftSessionList>, AppError> {
    require_game(&game)?;
    let rows = DraftSession::find()
        .filter(draft_session::Column::UserId.eq(user.id))
        .filter(draft_session::Column::Game.eq(game.as_str()))
        .order_by_desc(draft_session::Column::CreatedAt)
        .order_by_desc(draft_session::Column::Id)
        .all(&state.db)
        .await?;
    let deck_ids: Vec<i32> = rows.iter().filter_map(|row| row.deck_id).collect();
    let live = live_deck_ids(&state, user.id, &deck_ids).await?;
    Ok(Json(DraftSessionList {
        data: rows
            .iter()
            .map(|row| summary(row, &live))
            .collect::<Result<_, _>>()?,
    }))
}

/// Read one draft.
///
/// `GET /api/tools/{game}/draft/sessions/{id}` -> its view (`404` if it isn't yours).
pub async fn get_draft(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path((game, id)): Path<(String, i32)>,
) -> Result<Json<DraftSessionView>, AppError> {
    require_game(&game)?;
    let session = load_session(&state, user.id, &game, id).await?;
    let table = decode_table(&session)?;
    Ok(Json(session_view(&state, &session, &table).await?))
}

/// Delete a draft.
///
/// `DELETE /api/tools/{game}/draft/sessions/{id}` -> `204`. A deck saved from it stays.
pub async fn delete_draft(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path((game, id)): Path<(String, i32)>,
) -> Result<StatusCode, AppError> {
    require_game(&game)?;
    let session = load_session(&state, user.id, &game, id).await?;
    DraftSession::delete_many()
        .filter(draft_session::Column::Id.eq(session.id))
        .filter(draft_session::Column::UserId.eq(user.id))
        .exec(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
