//! `GET /api/tools/{game}/draft/products?q=&page=&page_size=` — the products a draft can be
//! opened from: those whose every booster is a draft-style one
//! (`catalog::draftable_product_condition`), newest release first. Catalog data, so the same
//! answer for every user; paged with the catalog's own page bounds.

use axum::{Json, extract::State};
use sea_orm::sea_query::NullOrdering;
use sea_orm::{ColumnTrait, EntityTrait, Order, PaginatorTrait, QueryFilter, QueryOrder};
use serde::Deserialize;

use crate::auth::extractor::SessionUser;
use crate::entities::prelude::Product;
use crate::entities::product;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::catalog::draftable_product_condition;
use crate::handlers::shared::{
    DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE, Page, ProductResponse, build_page, every_word_matches,
    product_response, require_game, resolve_page, set_name_map, trim_query,
};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct DraftProductParams {
    pub page: Option<u64>,
    pub page_size: Option<u64>,
    /// Every whitespace-separated word must be a substring of the product name.
    #[serde(default)]
    pub q: Option<String>,
}

/// List the products a draft can be opened from (session-only, like every draft route).
pub async fn list_draft_products(
    State(state): State<AppState>,
    SessionUser(_user): SessionUser,
    Path(game): Path<String>,
    Query(params): Query<DraftProductParams>,
) -> Result<Json<Page<ProductResponse>>, AppError> {
    require_game(&game)?;
    let (page, page_size) = resolve_page(
        params.page,
        params.page_size,
        DEFAULT_PAGE_SIZE,
        MAX_PAGE_SIZE,
    );

    let mut query = Product::find()
        .filter(product::Column::Game.eq(game.as_str()))
        .filter(draftable_product_condition(&game));
    if let Some(term) = trim_query(params.q.as_deref()) {
        query = query.filter(every_word_matches(
            (product::Entity, product::Column::Name),
            term,
        )?);
    }
    let paginator = query
        .order_by_with_nulls(product::Column::ReleasedAt, Order::Desc, NullOrdering::Last)
        .order_by_asc(product::Column::Name)
        .order_by_asc(product::Column::Id)
        .paginate(&state.db, page_size);
    let total = paginator.num_items().await?;
    let rows = paginator.fetch_page(page - 1).await?;

    let names = set_name_map(&state, &game).await?;
    let data = rows
        .into_iter()
        .map(|p| product_response(p, &names))
        .collect();
    Ok(Json(build_page(data, page, page_size, total)))
}
