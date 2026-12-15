//! `POST /api/tools/{game}/draft/sessions/{id}/pick` — take one card; the bots take theirs,
//! the packs pass.
//!
//! **One pick per pick number.** The request names the session's current `pick_number`; the
//! engine runs on the state read, and the result is written by one compare-and-swap
//! `UPDATE … WHERE id = ? AND user_id = ? AND pick_number = ? AND status = 'drafting'`. Two
//! racing picks both compute from the same state but only the first `UPDATE` matches — the
//! second affects no row and answers 409, writing nothing — so a double-click or a second
//! tab can never take two cards from one pack. The statement is the lock: a single-row
//! write is atomic on SQLite and Postgres alike, and no transaction is held while the card
//! facts load.

use axum::{Json, extract::State};
use chrono::Utc;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

use crate::auth::extractor::SessionUser;
use crate::draft::{PickError, Table};
use crate::entities::draft_session;
use crate::entities::prelude::DraftSession;
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::sessions::status_of;
use super::view::{decode_table, encode_table, load_facts, session_view, table_card_ids};
use super::{DraftPickRequest, DraftSessionView, STATUS_COMPLETE, STATUS_DRAFTING, load_session};

/// The 409 a stale or lost pick answers.
fn moved_on() -> AppError {
    AppError::Conflict(
        "the draft has moved on since that pick was chosen; reload it and pick again".to_string(),
    )
}

/// Pick a card.
///
/// `POST …/draft/sessions/{id}/pick` `{ pick_number, index }` -> the session's new view.
/// `404` if the draft isn't yours; `409` if it is complete or `pick_number` isn't the current
/// one (a stale tab, a lost race); `422` for an index outside the current pack.
pub async fn pick_card(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path((game, id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<DraftPickRequest>,
) -> Result<Json<DraftSessionView>, AppError> {
    require_game(&game)?;
    let session = load_session(&state, user.id, &game, id).await?;
    if session.status == STATUS_COMPLETE {
        return Err(AppError::Conflict("this draft is complete".to_string()));
    }
    let expected = session.pick_number;
    if i64::from(payload.pick_number) != i64::from(expected) {
        return Err(moved_on());
    }

    let mut table = decode_table(&session)?;
    let facts = load_facts(&state, &game, &table_card_ids(&table)).await?;
    match table.pick(payload.index as usize, &facts) {
        Ok(_) => {}
        Err(PickError::Complete) => {
            return Err(AppError::Conflict("this draft is complete".to_string()));
        }
        Err(PickError::BadIndex) => {
            return Err(AppError::Validation(format!(
                "there is no card at index {} of your pack",
                payload.index
            )));
        }
    }

    if !commit_pick(&state.db, &session, &table).await? {
        return Err(moved_on());
    }

    let session = load_session(&state, user.id, &game, id).await?;
    let table = decode_table(&session)?;
    Ok(Json(session_view(&state, &session, &table).await?))
}

/// The compare-and-swap: write `table` (the engine's result from `session` as read) only if
/// the row still holds the `pick_number` and `drafting` status it was read with. `false` = it
/// had moved on (a racing pick won) and nothing was written.
pub(crate) async fn commit_pick(
    db: &DatabaseConnection,
    session: &draft_session::Model,
    table: &Table,
) -> Result<bool, AppError> {
    let expected = session.pick_number;
    let now = Utc::now();
    let next = expected.saturating_add(1);
    let written = DraftSession::update_many()
        .col_expr(
            draft_session::Column::State,
            Expr::value(encode_table(table)?),
        )
        .col_expr(draft_session::Column::PickNumber, Expr::value(next))
        .col_expr(
            draft_session::Column::Round,
            Expr::value(i32::try_from(table.round).unwrap_or(i32::MAX)),
        )
        .col_expr(
            draft_session::Column::Status,
            Expr::value(status_of(table).to_string()),
        )
        .col_expr(draft_session::Column::UpdatedAt, Expr::value(now))
        .filter(draft_session::Column::Id.eq(session.id))
        .filter(draft_session::Column::UserId.eq(session.user_id))
        .filter(draft_session::Column::PickNumber.eq(expected))
        .filter(draft_session::Column::Status.eq(STATUS_DRAFTING))
        .exec(db)
        .await?;
    Ok(written.rows_affected == 1)
}
