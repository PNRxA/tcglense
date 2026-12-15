//! The trade matcher's reads: one user's wish list or collection for a game as the matcher's
//! [`Holding`] rows (one narrow projection each, joined to the catalog for the identity and
//! the two holdable finishes' prices — never the etched one), and the catalog rows of the
//! printings that reach the wire. Every read is one bounded, indexed query on
//! `(user_id, game)` or the primary key; the visibility gate runs before any of them.

use std::collections::HashMap;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::entities::prelude::{Card, CollectionItem, WishlistItem};
use crate::entities::{card, collection_item, wishlist_item};
use crate::error::AppError;
use crate::handlers::shared::valuation::price_cents;
use crate::state::AppState;

use super::matching::Holding;

/// The projected columns: card id, external id, oracle id, name, the regular and foil USD
/// prices, then the regular and foil copies.
type Row = (
    i32,
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    i32,
    i32,
);

fn holding(row: Row) -> Holding {
    let (card_id, external_id, oracle_id, name, usd, usd_foil, quantity, foil_quantity) = row;
    Holding {
        card_id,
        external_id,
        oracle_id,
        name,
        regular: i64::from(quantity),
        foil: i64::from(foil_quantity),
        regular_cents: price_cents(usd.as_deref()),
        foil_cents: price_cents(usd_foil.as_deref()),
    }
}

/// `user_id`'s wish list of `game`.
pub(super) async fn wishlist_holdings(
    state: &AppState,
    user_id: i32,
    game: &str,
) -> Result<Vec<Holding>, AppError> {
    let rows: Vec<Row> = WishlistItem::find()
        .select_only()
        .column(wishlist_item::Column::CardId)
        .column(card::Column::ExternalId)
        .column(card::Column::OracleId)
        .column(card::Column::Name)
        .column(card::Column::PriceUsd)
        .column(card::Column::PriceUsdFoil)
        .column(wishlist_item::Column::Quantity)
        .column(wishlist_item::Column::FoilQuantity)
        .inner_join(Card)
        .filter(wishlist_item::Column::UserId.eq(user_id))
        .filter(wishlist_item::Column::Game.eq(game))
        .into_tuple()
        .all(&state.db)
        .await?;
    Ok(rows.into_iter().map(holding).collect())
}

/// `user_id`'s collection of `game`.
pub(super) async fn collection_holdings(
    state: &AppState,
    user_id: i32,
    game: &str,
) -> Result<Vec<Holding>, AppError> {
    let rows: Vec<Row> = CollectionItem::find()
        .select_only()
        .column(collection_item::Column::CardId)
        .column(card::Column::ExternalId)
        .column(card::Column::OracleId)
        .column(card::Column::Name)
        .column(card::Column::PriceUsd)
        .column(card::Column::PriceUsdFoil)
        .column(collection_item::Column::Quantity)
        .column(collection_item::Column::FoilQuantity)
        .inner_join(Card)
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game))
        .into_tuple()
        .all(&state.db)
        .await?;
    Ok(rows.into_iter().map(holding).collect())
}

/// The catalog rows of `ids` (internal card ids), by id — one primary-key `IN` query over the
/// printings that reach the wire (bounded by the response caps).
pub(super) async fn cards_by_id(
    state: &AppState,
    ids: impl IntoIterator<Item = i32>,
) -> Result<HashMap<i32, card::Model>, AppError> {
    let mut ids: Vec<i32> = ids.into_iter().collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(Card::find()
        .filter(card::Column::Id.is_in(ids))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|card| (card.id, card))
        .collect())
}
