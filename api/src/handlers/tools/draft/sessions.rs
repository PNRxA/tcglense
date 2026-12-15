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
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, Set,
};

use crate::auth::extractor::SessionUser;
use crate::draft::{DraftCard, Table};
use crate::entities::draft_session;
use crate::entities::prelude::DraftSession;
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::catalog::product_draft_packs;
use crate::handlers::shared::{load_product, require_game};
use crate::state::AppState;

use super::view::{decode_table, encode_table, load_facts, session_view, summary};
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

    let held = DraftSession::find()
        .filter(draft_session::Column::UserId.eq(user.id))
        .filter(draft_session::Column::Game.eq(game.as_str()))
        .count(&state.db)
        .await?;
    if held >= MAX_SESSIONS_PER_GAME {
        return Err(AppError::Validation(format!(
            "you can keep at most {MAX_SESSIONS_PER_GAME} drafts; delete one to start another"
        )));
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
    .insert(&state.db)
    .await?;

    let view = session_view(&state, &session, &table).await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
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
    Ok(Json(DraftSessionList {
        data: rows.iter().map(summary).collect(),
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
