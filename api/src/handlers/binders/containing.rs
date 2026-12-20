//! The card page's "in your binders" lookup: which of the caller's binders for a game hold
//! this exact printing, with the copies split by finish and the slots they sit in (so the UI
//! can say "page 3" — `position / (rows * cols)` — or "cover pocket 2" for a negative
//! position; a cover copy is a full copy, listed like any other).
//!
//! Matched by **printing** (the card id on screen), not gameplay identity as the deck lookup
//! does: a binder slot is a physical copy, and the question is where *that* copy is. Reads
//! only (`AuthUser`), no-store. A slot has no `user_id`, so the scan joins from the caller's
//! own binders.

use std::collections::HashMap;

use axum::{Json, extract::State};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

use crate::auth::extractor::AuthUser;
use crate::entities::prelude::{Binder, BinderCard};
use crate::entities::{binder, binder_card};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::{DataBody, load_card, require_game};
use crate::state::AppState;

use super::CardBinderRef;

/// List the caller's binders holding a card
///
/// `GET /api/binders/{game}/containing/{id}` -> the caller's binders holding this exact
/// printing, most recently updated first, each with its regular and foil copies and their
/// slots. Empty `{ "data": [] }` when none does. `404` for an unknown game/card.
#[utoipa::path(
    get,
    path = "/api/binders/{game}/containing/{id}",
    tag = "Binders",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("id" = String, Path, description = "External card id"),
    ),
    responses(
        (status = 200, description = "The caller's binders holding the printing, most recently updated first.", body = DataBody<Vec<CardBinderRef>>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game or card."),
    ),
)]
pub async fn binders_containing_card(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, id)): Path<(String, String)>,
) -> Result<Json<DataBody<Vec<CardBinderRef>>>, AppError> {
    require_game(&game)?;
    let card = load_card(&state, &game, &id).await?;

    let binders: Vec<binder::Model> = Binder::find()
        .filter(binder::Column::UserId.eq(user.id))
        .filter(binder::Column::Game.eq(&game))
        .order_by_desc(binder::Column::UpdatedAt)
        .order_by_desc(binder::Column::Id)
        .all(&state.db)
        .await?;
    if binders.is_empty() {
        return Ok(Json(DataBody { data: Vec::new() }));
    }

    let slots: Vec<(i32, i32, bool)> = BinderCard::find()
        .select_only()
        .column(binder_card::Column::BinderId)
        .column(binder_card::Column::Position)
        .column(binder_card::Column::Foil)
        .filter(binder_card::Column::CardId.eq(card.id))
        .filter(binder_card::Column::BinderId.is_in(binders.iter().map(|b| b.id)))
        .order_by_asc(binder_card::Column::Position)
        .into_tuple()
        .all(&state.db)
        .await?;

    let mut by_binder: HashMap<i32, (i64, i64, Vec<i32>)> = HashMap::new();
    for (binder_id, position, foil) in slots {
        let entry = by_binder.entry(binder_id).or_default();
        if foil {
            entry.1 += 1;
        } else {
            entry.0 += 1;
        }
        entry.2.push(position);
    }

    let data = binders
        .into_iter()
        .filter_map(|b| {
            by_binder
                .remove(&b.id)
                .map(|(quantity, foil_quantity, positions)| CardBinderRef {
                    binder_id: b.id,
                    name: b.name,
                    color: b.color,
                    rows: b.rows,
                    cols: b.cols,
                    cover_slots: b.cover_slots,
                    linked: b.linked,
                    is_public: b.is_public,
                    quantity,
                    foil_quantity,
                    positions,
                })
        })
        .collect();
    Ok(Json(DataBody { data }))
}
