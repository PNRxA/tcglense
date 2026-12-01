//! Collection write endpoints: set the absolute owned counts for one card (both-zero
//! deletes the holding), or adjust them by a signed delta (the shared additive core in
//! [`crate::handlers::shared::holdings_adjust`]).

use axum::{Json, extract::State};
use chrono::Utc;
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Set};

use crate::analytics_cache::HoldingsSurface;
use crate::auth::extractor::WritableUser;
use crate::entities::collection_item;
use crate::entities::prelude::CollectionItem;
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::{
    AdjustQuantitiesRequest, HoldingDelta, adjust_card_holding, load_card, require_game,
    validate_quantity,
};
use crate::state::AppState;

use super::{CollectionQuantities, SetQuantitiesRequest};

/// Update collection card
///
/// `PUT /api/collection/{game}/cards/{id}` -> set the owned counts for one card
/// (absolute values, not a delta). Both zero removes the card from the collection.
/// Returns the resulting counts. `404` for an unknown game/card, `422` for a
/// negative or oversized count.
#[utoipa::path(
    put,
    path = "/api/collection/{game}/cards/{id}",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("id" = String, Path, description = "External card id"),
    ),
    request_body = SetQuantitiesRequest,
    responses(
        (status = 200, description = "The resulting owned counts (both zero removes the holding).", body = CollectionQuantities),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "A read-scoped API key cannot write."),
        (status = 404, description = "Unknown game or card."),
        (status = 422, description = "A negative or oversized count."),
    ),
)]
pub async fn set_collection_entry(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, id)): Path<(String, String)>,
    JsonBody(payload): JsonBody<SetQuantitiesRequest>,
) -> Result<Json<CollectionQuantities>, AppError> {
    require_game(&game)?;
    let quantity = validate_quantity(payload.quantity, "quantity")?;
    let foil_quantity = validate_quantity(payload.foil_quantity, "foil_quantity")?;
    let card = load_card(&state, &game, &id).await?;

    // Owning zero of both is "not in the collection": drop the row by key if present.
    if quantity == 0 && foil_quantity == 0 {
        CollectionItem::delete_many()
            .filter(collection_item::Column::UserId.eq(user.id))
            .filter(collection_item::Column::Game.eq(game.as_str()))
            .filter(collection_item::Column::CardId.eq(card.id))
            .exec(&state.db)
            .await?;
        // The holdings changed: orphan the user's cached analytics bodies (#413).
        state.analytics_cache.bump_holdings(user.id, &game).await;
        return Ok(Json(CollectionQuantities {
            quantity: 0,
            foil_quantity: 0,
        }));
    }

    let now = Utc::now();
    let active = collection_item::ActiveModel {
        user_id: Set(user.id),
        game: Set(game.clone()),
        card_id: Set(card.id),
        quantity: Set(quantity),
        foil_quantity: Set(foil_quantity),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };
    // Upsert on the unique (user, game, card) index so a concurrent first-add can't
    // abort on a unique violation — the row is created or updated atomically either way.
    // `created_at` stays out of the update set, so it's preserved when the row exists.
    CollectionItem::insert(active)
        .on_conflict(
            OnConflict::columns([
                collection_item::Column::UserId,
                collection_item::Column::Game,
                collection_item::Column::CardId,
            ])
            .update_columns([
                collection_item::Column::Quantity,
                collection_item::Column::FoilQuantity,
                collection_item::Column::UpdatedAt,
            ])
            .to_owned(),
        )
        .exec(&state.db)
        .await?;

    // The holdings changed: orphan the user's cached analytics bodies (#413).
    state.analytics_cache.bump_holdings(user.id, &game).await;

    Ok(Json(CollectionQuantities {
        quantity,
        foil_quantity,
    }))
}

/// Adjust collection card
///
/// `POST /api/collection/{game}/cards/{id}/adjust` -> change the owned counts for one card
/// **by** a signed delta (the additive twin of the `PUT`), atomically. `{"quantity_delta": 1}`
/// adds one copy; `{"foil_quantity_delta": -1}` removes one foil. A removal saturates at
/// zero; both counts reaching zero removes the card. Returns the resulting counts. `404`
/// for an unknown game/card, `422` for a no-op or oversized delta or a result over the
/// per-finish maximum (nothing written).
#[utoipa::path(
    post,
    path = "/api/collection/{game}/cards/{id}/adjust",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("id" = String, Path, description = "External card id"),
    ),
    request_body = AdjustQuantitiesRequest,
    responses(
        (status = 200, description = "The resulting owned counts (both zero means the holding was removed, or never existed).", body = CollectionQuantities),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "A read-scoped API key cannot write."),
        (status = 404, description = "Unknown game or card."),
        (status = 422, description = "Both deltas zero, a delta over the maximum, or a resulting count over the maximum."),
    ),
)]
pub async fn adjust_collection_entry(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, id)): Path<(String, String)>,
    JsonBody(payload): JsonBody<AdjustQuantitiesRequest>,
) -> Result<Json<CollectionQuantities>, AppError> {
    adjust_card_holding(
        &state,
        HoldingsSurface::Collection,
        user.id,
        &game,
        &id,
        HoldingDelta::from(payload),
    )
    .await
    .map(Json)
}
