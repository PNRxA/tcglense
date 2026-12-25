//! What a collection loses at the next Standard rotation: the held cards that leave, counted
//! and valued. Which cards leave, and when, is [`crate::catalog::rotation`]'s to say; the rows
//! here are exactly the list's under `leaving_standard=true` (the same condition over the same
//! per-user base), so `unique_cards` is that list's `total`.

use axum::extract::State;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use serde::Serialize;

use crate::analytics_cache::json_body_response;
use crate::auth::extractor::AuthUser;
use crate::catalog::rotation::{self, RotatingSet, Rotation};
use crate::entities::prelude::{Card, CollectionItem};
use crate::entities::{card, collection_item};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::valuation::Valuation;
use crate::handlers::shared::{DataBody, require_game};
use crate::state::AppState;

/// The held cards that leave Standard at the next rotation, counted and valued.
#[derive(Debug, Serialize, PartialEq, Eq, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionRotation {
    /// The day the cards stop being legal in tabletop Standard (`YYYY-MM-DD`).
    pub rotates_on: String,
    /// Every set that leaves at this rotation, whether or not anything from it is held.
    pub sets: Vec<RotatingSet>,
    /// Distinct held cards that leave (one per collection row) — the `total` of the collection
    /// list under `leaving_standard=true`.
    pub unique_cards: i64,
    /// Copies of them held (regular + foil).
    pub copies: i64,
    /// What they are worth as held (regular copies at `usd`, foil at `usd_foil`), a 2-dp
    /// decimal string; `null` when none of them is priced.
    pub value_usd: Option<String>,
    /// How many of `unique_cards` add nothing to `value_usd` because no finish they are held in
    /// is priced.
    pub unpriced_cards: i64,
}

/// A leaving holding: `(quantity, foil_quantity, usd, usd_foil)`.
type Row = (i32, i32, Option<String>, Option<String>);

/// Get collection rotation
///
/// `GET /api/collection/{game}/rotation` -> the held cards that leave Standard at the next
/// announced rotation: the date, the leaving sets, and the cards' count, copies and value. A
/// card leaves when it is legal in Standard now and won't be afterwards, whatever printing is
/// held — so a card reprinted in a staying set isn't counted, and one with no legality data
/// never is. `{ "data": null }` when no rotation is upcoming (from the rotation day on) or
/// nothing held leaves. The cards themselves are the collection list under
/// `leaving_standard=true`. `404` if the game is unknown.
#[utoipa::path(
    get,
    path = "/api/collection/{game}/rotation",
    tag = "Collection",
    security(("api_key" = [])),
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    responses(
        (status = 200, description = "The held cards leaving Standard at the next rotation, or null when none do.", body = DataBody<Option<CollectionRotation>>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn collection_rotation(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
) -> Result<axum::response::Response, AppError> {
    require_game(&game)?;
    // Whether a rotation is still ahead is part of the key, so a body cached the day before
    // can't outlive the date.
    let next = rotation::current();
    let params = next.map_or_else(|| "none".to_string(), Rotation::date);
    let cache_key = state
        .analytics_cache
        .body_key(user.id, &game, "rotation", &params)
        .await;
    let body = state
        .analytics_cache
        .get_or_compute(cache_key, || {
            let (state, game) = (state.clone(), game.clone());
            async move {
                let data = match next {
                    Some(next) => fold_rotation(next, &leaving_rows(&state, user.id, &game).await?),
                    None => None,
                };
                serde_json::to_vec(&DataBody { data }).map_err(|err| {
                    AppError::Internal(format!("serialize collection rotation: {err}"))
                })
            }
        })
        .await?;
    Ok(json_body_response(body))
}

/// The user's holdings whose card leaves, narrowed to what the fold reads.
async fn leaving_rows(state: &AppState, user_id: i32, game: &str) -> Result<Vec<Row>, AppError> {
    Ok(CollectionItem::find()
        .select_only()
        .column(collection_item::Column::Quantity)
        .column(collection_item::Column::FoilQuantity)
        .column(card::Column::PriceUsd)
        .column(card::Column::PriceUsdFoil)
        .inner_join(Card)
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game))
        .filter(rotation::leaving_condition(state.dialect()))
        .into_tuple()
        .all(&state.db)
        .await?)
}

/// Count and value the leaving holdings; `None` when there are none.
fn fold_rotation(next: &Rotation, rows: &[Row]) -> Option<CollectionRotation> {
    if rows.is_empty() {
        return None;
    }
    let mut total = Valuation::default();
    let (mut copies, mut unpriced_cards) = (0, 0);
    for (quantity, foil_quantity, usd, usd_foil) in rows {
        copies += i64::from(*quantity) + i64::from(*foil_quantity);
        // A price only counts for a finish that is held: `Valuation` reads any price as
        // "something is priced", copies or not (the breakdown's own guard).
        let usd = usd.as_deref().filter(|_| *quantity > 0);
        let usd_foil = usd_foil.as_deref().filter(|_| *foil_quantity > 0);
        let mut held = Valuation::default();
        held.add(usd, *quantity, usd_foil, *foil_quantity);
        if !held.any_priced {
            unpriced_cards += 1;
        }
        total.add(usd, *quantity, usd_foil, *foil_quantity);
    }
    Some(CollectionRotation {
        rotates_on: next.date(),
        sets: next.sets.to_vec(),
        unique_cards: rows.len() as i64,
        copies,
        value_usd: total.total_usd(),
        unpriced_cards,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(quantity: i32, foil: i32, usd: Option<&str>, usd_foil: Option<&str>) -> Row {
        (
            quantity,
            foil,
            usd.map(str::to_string),
            usd_foil.map(str::to_string),
        )
    }

    #[test]
    fn copies_are_valued_as_held_and_the_unpriced_counted() {
        let next = rotation::upcoming("2026-12-01".parse().unwrap()).unwrap();
        assert_eq!(fold_rotation(next, &[]), None);

        let folded = fold_rotation(
            next,
            &[
                row(2, 1, Some("1.50"), Some("4.00")),
                // Held only in the finish that has no price.
                row(0, 3, Some("9.00"), None),
                row(1, 0, None, None),
            ],
        )
        .unwrap();
        assert_eq!((folded.unique_cards, folded.copies), (3, 7));
        assert_eq!(folded.value_usd.as_deref(), Some("7.00"));
        assert_eq!(folded.unpriced_cards, 2);

        let unpriced = fold_rotation(next, &[row(0, 3, Some("9.00"), None)]).unwrap();
        assert_eq!(unpriced.value_usd, None, "unpriced is not $0.00");
    }
}
