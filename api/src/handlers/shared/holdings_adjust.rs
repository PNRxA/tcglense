//! The additive twin of the holdings `PUT`: `POST /api/{collection,wishlist}/{game}/cards/{id}/adjust`
//! moves one card's counts **by** a signed delta instead of **to** an absolute value.
//!
//! The `PUT` takes absolute counts, so a caller that means "add one" or "remove one" has to
//! read, add and write back — and two such callers racing each other lose an update. This
//! seam folds the read-modify-write into the database instead: the counts move inside one
//! transaction whose **first statement is the write** (an `INSERT … ON CONFLICT DO UPDATE`
//! whose update arm reads the row's current value, or a plain `UPDATE` for a pure removal),
//! so the row is locked before anything is read — a Postgres row lock / SQLite's writer
//! lock — and two concurrent `+1`s end at `+2` on either backend. Only the SeaORM/sea-query
//! builder is used (no raw SQL), so both dialects render from the one statement.
//!
//! The rules the `PUT` keeps hold here too: a count saturates at zero (removing three of one
//! leaves none — "remove one" must be a safe undo for a caller that can't read first), a
//! result over [`MAX_CARD_QUANTITY`] is a `422` with nothing written, and both counts zero
//! deletes the row. The side effects are the `PUT`'s: `updated_at` moves on every write and
//! the surface's analytics-cache holdings version is bumped
//! ([`AnalyticsCache::bump_surface_holdings`](crate::analytics_cache::AnalyticsCache::bump_surface_holdings)).
//!
//! [`adjust_card_holding`] is the reusable core (the HTTP handlers in
//! `handlers::{collection,wishlist}::write` are thin wrappers over it), so an in-process
//! caller gets the identical semantics without going through axum.

use chrono::Utc;
use sea_orm::sea_query::{Expr, ExprTrait, OnConflict, Query, SimpleExpr};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    TransactionTrait,
};
use serde::Deserialize;

use crate::analytics_cache::HoldingsSurface;
use crate::entities::collection_item::{self, MAX_CARD_QUANTITY};
use crate::entities::wishlist_item;
use crate::error::AppError;
use crate::state::AppState;

use super::holdings::{CollectionQuantities, HoldingCounts};
use super::lookup::{load_card, require_game};

/// Body of `POST .../cards/{id}/adjust`: signed changes to the held counts (not absolute
/// values). Each delta is optional and defaults to `0`; a removal saturates at zero, and
/// both counts reaching zero removes the card. Both deltas zero is a `422`.
#[derive(Debug, Default, Clone, Copy, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AdjustQuantitiesRequest {
    /// Change to the regular (non-foil) count, e.g. `1` to add one, `-1` to remove one.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub quantity_delta: Option<i32>,
    /// Change to the foil count.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub foil_quantity_delta: Option<i32>,
}

/// The signed per-finish change [`adjust_card_holding`] applies. Plain values, validated by
/// the core itself, so an in-process caller needs nothing from the HTTP layer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HoldingDelta {
    /// Change to the regular (non-foil) count.
    pub quantity: i32,
    /// Change to the foil count.
    pub foil_quantity: i32,
}

impl From<AdjustQuantitiesRequest> for HoldingDelta {
    fn from(body: AdjustQuantitiesRequest) -> Self {
        Self {
            quantity: body.quantity_delta.unwrap_or(0),
            foil_quantity: body.foil_quantity_delta.unwrap_or(0),
        }
    }
}

impl HoldingDelta {
    /// `422` for a no-op (both zero — a caller bug) or a delta whose magnitude exceeds the
    /// per-bucket maximum the `PUT` enforces (no single call can move a count further than a
    /// count may be).
    fn validate(self) -> Result<Self, AppError> {
        if self.quantity == 0 && self.foil_quantity == 0 {
            return Err(AppError::Validation(
                "quantity_delta and foil_quantity_delta must not both be zero".to_string(),
            ));
        }
        for (value, field) in [
            (self.quantity, "quantity_delta"),
            (self.foil_quantity, "foil_quantity_delta"),
        ] {
            if value.unsigned_abs() > MAX_CARD_QUANTITY.unsigned_abs() {
                return Err(AppError::Validation(format!(
                    "{field} must be between -{MAX_CARD_QUANTITY} and {MAX_CARD_QUANTITY}"
                )));
            }
        }
        Ok(self)
    }

    /// Whether this change can only ever remove copies (so it never creates a row).
    fn is_removal_only(self) -> bool {
        self.quantity <= 0 && self.foil_quantity <= 0
    }
}

/// One card-holdings table (`collection_items` / `wishlist_items`): the columns the adjust
/// statements name. The two tables are the same shape, so this is the only per-surface
/// fact the engine needs.
pub(crate) trait CardHoldingTable: EntityTrait<Model: HoldingCounts> {
    const USER_ID: Self::Column;
    const GAME: Self::Column;
    const CARD_ID: Self::Column;
    const QUANTITY: Self::Column;
    const FOIL_QUANTITY: Self::Column;
    const CREATED_AT: Self::Column;
    const UPDATED_AT: Self::Column;
}

impl CardHoldingTable for collection_item::Entity {
    const USER_ID: Self::Column = collection_item::Column::UserId;
    const GAME: Self::Column = collection_item::Column::Game;
    const CARD_ID: Self::Column = collection_item::Column::CardId;
    const QUANTITY: Self::Column = collection_item::Column::Quantity;
    const FOIL_QUANTITY: Self::Column = collection_item::Column::FoilQuantity;
    const CREATED_AT: Self::Column = collection_item::Column::CreatedAt;
    const UPDATED_AT: Self::Column = collection_item::Column::UpdatedAt;
}

impl CardHoldingTable for wishlist_item::Entity {
    const USER_ID: Self::Column = wishlist_item::Column::UserId;
    const GAME: Self::Column = wishlist_item::Column::Game;
    const CARD_ID: Self::Column = wishlist_item::Column::CardId;
    const QUANTITY: Self::Column = wishlist_item::Column::Quantity;
    const FOIL_QUANTITY: Self::Column = wishlist_item::Column::FoilQuantity;
    const CREATED_AT: Self::Column = wishlist_item::Column::CreatedAt;
    const UPDATED_AT: Self::Column = wishlist_item::Column::UpdatedAt;
}

/// Adjust one card's held counts on `surface` by `delta`, atomically, and return the
/// resulting absolute counts (zeros when the card ends up — or already was — not held).
///
/// `external_id` is the provider's card id, resolved exactly as the `PUT` resolves it
/// (unknown game or card → `404`). `422` for a no-op or oversized delta, or for a result
/// over [`MAX_CARD_QUANTITY`] (nothing is written). A pure removal on an unheld card writes
/// nothing and answers zeros. Every write bumps the surface's analytics holdings version.
pub(crate) async fn adjust_card_holding(
    state: &AppState,
    surface: HoldingsSurface,
    user_id: i32,
    game: &str,
    external_id: &str,
    delta: HoldingDelta,
) -> Result<CollectionQuantities, AppError> {
    require_game(game)?;
    let delta = delta.validate()?;
    let card = load_card(state, game, external_id).await?;

    let outcome = match surface {
        HoldingsSurface::Collection => {
            apply_delta::<collection_item::Entity>(&state.db, user_id, game, card.id, delta)
                .await?
        }
        HoldingsSurface::Wishlist => {
            apply_delta::<wishlist_item::Entity>(&state.db, user_id, game, card.id, delta).await?
        }
    };

    if outcome.wrote {
        // The holdings changed: orphan the surface's cached analytics bodies (#413/#680).
        state
            .analytics_cache
            .bump_surface_holdings(surface, user_id, game)
            .await;
    }
    Ok(outcome.counts)
}

/// What [`apply_delta`] left behind: the resulting counts, and whether a row was touched.
#[derive(Debug)]
pub(crate) struct AdjustOutcome {
    pub counts: CollectionQuantities,
    pub wrote: bool,
}

/// `current + delta`, floored at zero, as a SQL expression over the row's own column
/// (table-qualified, which both SQLite and Postgres accept in an `ON CONFLICT DO UPDATE`
/// arm and a plain `UPDATE`). `CASE` rather than `MAX`/`GREATEST`, which differ by dialect.
fn saturating_add<E: CardHoldingTable>(column: E::Column, delta: i32) -> SimpleExpr {
    let sum = Expr::col((E::default(), column)).add(delta);
    Expr::case(sum.clone().lt(0), 0).finally(sum).into()
}

/// The `(user, game, card)` key of one holding row.
fn holding_key<E: CardHoldingTable>(user_id: i32, game: &str, card_id: i32) -> Condition {
    Condition::all()
        .add(E::USER_ID.eq(user_id))
        .add(E::GAME.eq(game))
        .add(E::CARD_ID.eq(card_id))
}

/// Apply a validated `delta` to one internal card's holding row in a single transaction.
///
/// The write comes first so the row is locked before it is read back: an additive change
/// upserts on the unique `(user, game, card)` index (a missing row is inserted at the
/// delta's positive parts; an existing one moves by the saturating delta), and a pure
/// removal is an `UPDATE` that never creates a row. The read-back then sees exactly this
/// call's result; over the maximum rolls the whole thing back, and both-zero deletes.
pub(crate) async fn apply_delta<E: CardHoldingTable>(
    db: &DatabaseConnection,
    user_id: i32,
    game: &str,
    card_id: i32,
    delta: HoldingDelta,
) -> Result<AdjustOutcome, AppError> {
    let txn = db.begin().await?;
    let now = Utc::now();

    if delta.is_removal_only() {
        let updated = E::update_many()
            .col_expr(E::QUANTITY, saturating_add::<E>(E::QUANTITY, delta.quantity))
            .col_expr(
                E::FOIL_QUANTITY,
                saturating_add::<E>(E::FOIL_QUANTITY, delta.foil_quantity),
            )
            .col_expr(E::UPDATED_AT, Expr::value(now))
            .filter(holding_key::<E>(user_id, game, card_id))
            .exec(&txn)
            .await?;
        if updated.rows_affected == 0 {
            // Nothing held: removing from zero stays zero, and nothing is written.
            txn.rollback().await?;
            return Ok(AdjustOutcome {
                counts: CollectionQuantities {
                    quantity: 0,
                    foil_quantity: 0,
                },
                wrote: false,
            });
        }
    } else {
        let mut insert = Query::insert();
        insert
            .into_table(E::default())
            .columns([
                E::USER_ID,
                E::GAME,
                E::CARD_ID,
                E::QUANTITY,
                E::FOIL_QUANTITY,
                E::CREATED_AT,
                E::UPDATED_AT,
            ])
            .values([
                Expr::value(user_id),
                Expr::value(game),
                Expr::value(card_id),
                Expr::value(delta.quantity.max(0)),
                Expr::value(delta.foil_quantity.max(0)),
                Expr::value(now),
                Expr::value(now),
            ])
            .map_err(|e| AppError::Internal(format!("building the adjust upsert: {e}")))?
            // `created_at` stays out of the update arm, so it's preserved on an existing row.
            .on_conflict(
                OnConflict::columns([E::USER_ID, E::GAME, E::CARD_ID])
                    .value(E::QUANTITY, saturating_add::<E>(E::QUANTITY, delta.quantity))
                    .value(
                        E::FOIL_QUANTITY,
                        saturating_add::<E>(E::FOIL_QUANTITY, delta.foil_quantity),
                    )
                    .value(E::UPDATED_AT, Expr::value(now))
                    .to_owned(),
            );
        let statement = txn.get_database_backend().build(&insert);
        txn.execute(statement).await?;
    }

    // The row is locked by the write above, so this reads exactly this call's result.
    let Some(row) = E::find()
        .filter(holding_key::<E>(user_id, game, card_id))
        .one(&txn)
        .await?
    else {
        // Unreachable after a successful write, but never invent a row: report "not held".
        txn.rollback().await?;
        return Ok(AdjustOutcome {
            counts: CollectionQuantities {
                quantity: 0,
                foil_quantity: 0,
            },
            wrote: false,
        });
    };
    let counts = CollectionQuantities {
        quantity: row.quantity(),
        foil_quantity: row.foil_quantity(),
    };

    for (value, field) in [
        (counts.quantity, "quantity"),
        (counts.foil_quantity, "foil_quantity"),
    ] {
        if value > MAX_CARD_QUANTITY {
            txn.rollback().await?;
            return Err(AppError::Validation(format!(
                "{field} would exceed {MAX_CARD_QUANTITY}"
            )));
        }
    }

    // Holding zero of both is "not held": drop the row, exactly as the `PUT` does.
    if counts.quantity == 0 && counts.foil_quantity == 0 {
        E::delete_many()
            .filter(holding_key::<E>(user_id, game, card_id))
            .exec(&txn)
            .await?;
    }

    txn.commit().await?;
    Ok(AdjustOutcome {
        counts,
        wrote: true,
    })
}
