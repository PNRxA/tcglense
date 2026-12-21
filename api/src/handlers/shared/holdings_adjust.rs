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
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, TransactionTrait,
};
use serde::Deserialize;

use crate::analytics_cache::HoldingsSurface;
use crate::entities::collection_item::{self, MAX_CARD_QUANTITY};
use crate::entities::wishlist_item;
use crate::error::AppError;
use crate::state::AppState;

use super::holdings::{CollectionQuantities, HoldingCounts};
use super::lookup::{load_card_in, require_game};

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
    /// count may be). Shared with the sealed-product twin
    /// ([`super::product_holdings_adjust::adjust_product_holding`]), so both adjusts refuse
    /// the same deltas with the same messages.
    pub(crate) fn validate(self) -> Result<Self, AppError> {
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
    let outcome =
        adjust_card_holding_in(&state.db, surface, user_id, game, external_id, delta).await?;

    if outcome.wrote {
        // The holdings changed: orphan the surface's cached analytics bodies (#413/#680).
        state
            .analytics_cache
            .bump_surface_holdings(surface, user_id, game)
            .await;
    }
    Ok(outcome.counts)
}

/// [`adjust_card_holding`]'s write on a caller's connection, **without** the side effect —
/// the caller owes `bump_surface_holdings` when `wrote` (the wrapper above pays it).
///
/// On the pool this is the real write (its own transaction); on an open transaction — an MCP
/// preview's (`mcp::tools::preview`) — that transaction is a savepoint, so a refused delta
/// rolls back alone while a later call on the same transaction sees this one's write.
pub(crate) async fn adjust_card_holding_in(
    conn: &(impl ConnectionTrait + TransactionTrait),
    surface: HoldingsSurface,
    user_id: i32,
    game: &str,
    external_id: &str,
    delta: HoldingDelta,
) -> Result<AdjustOutcome, AppError> {
    require_game(game)?;
    let delta = delta.validate()?;
    let card = load_card_in(conn, game, external_id).await?;

    match surface {
        HoldingsSurface::Collection => {
            apply_delta::<collection_item::Entity>(conn, user_id, game, card.id, delta).await
        }
        HoldingsSurface::Wishlist => {
            apply_delta::<wishlist_item::Entity>(conn, user_id, game, card.id, delta).await
        }
    }
}

/// What [`apply_delta`] / [`apply_delta_in`] left behind: the resulting counts, and whether a row was touched.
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
pub(crate) fn holding_key<E: CardHoldingTable>(
    user_id: i32,
    game: &str,
    card_id: i32,
) -> Condition {
    Condition::all()
        .add(E::USER_ID.eq(user_id))
        .add(E::GAME.eq(game))
        .add(E::CARD_ID.eq(card_id))
}

/// Write-lock the caller's `E` rows for `card_ids` (deduplicated, ascending — the order every
/// multi-row holdings writer locks in) with a no-op `UPDATE` (`updated_at` set to itself, so
/// nothing observable changes), so a caller can read the counts it is about to move without a
/// concurrent write slipping between the read and [`apply_delta_in`]. Must run on the caller's
/// transaction. A card with no row locks nothing (there is nothing to read yet).
pub(crate) async fn lock_holding_rows<E: CardHoldingTable, C: ConnectionTrait>(
    conn: &C,
    user_id: i32,
    game: &str,
    card_ids: &[i32],
) -> Result<(), AppError> {
    let mut ids: Vec<i32> = card_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    for card_id in ids {
        E::update_many()
            .col_expr(
                E::UPDATED_AT,
                Expr::col((E::default(), E::UPDATED_AT)).into(),
            )
            .filter(holding_key::<E>(user_id, game, card_id))
            .exec(conn)
            .await?;
    }
    Ok(())
}

/// Apply a validated `delta` to one internal card's holding row in a single transaction.
///
/// The transaction wrapper around [`apply_delta_in`]: commits when it wrote, rolls back when
/// it did not (an unheld removal) or failed (a result over the maximum). On an open
/// transaction (a preview) "the transaction" is a savepoint under it.
pub(crate) async fn apply_delta<E: CardHoldingTable>(
    db: &(impl ConnectionTrait + TransactionTrait),
    user_id: i32,
    game: &str,
    card_id: i32,
    delta: HoldingDelta,
) -> Result<AdjustOutcome, AppError> {
    let txn = db.begin().await?;
    match apply_delta_in::<E, _>(&txn, user_id, game, card_id, delta).await {
        Ok(outcome) => {
            if outcome.wrote {
                txn.commit().await?;
            } else {
                txn.rollback().await?;
            }
            Ok(outcome)
        }
        Err(error) => {
            txn.rollback().await?;
            Err(error)
        }
    }
}

/// [`apply_delta`]'s statements on a caller's open transaction (or connection), with no
/// begin/commit/rollback of its own — so a caller can compose several deltas into one
/// transaction (the printing move, [`super::holdings_move`]).
///
/// The write comes first so the row is locked before it is read back: an additive change
/// upserts on the unique `(user, game, card)` index (a missing row is inserted at the
/// delta's positive parts; an existing one moves by the saturating delta), and a pure
/// removal is an `UPDATE` that never creates a row. The read-back then sees exactly this
/// call's result; both-zero deletes. `wrote: false` means nothing was changed (a removal on
/// an unheld card); a result over the maximum is an `Err` **after** the write — the caller
/// must roll its transaction back.
pub(crate) async fn apply_delta_in<E: CardHoldingTable, C: ConnectionTrait>(
    conn: &C,
    user_id: i32,
    game: &str,
    card_id: i32,
    delta: HoldingDelta,
) -> Result<AdjustOutcome, AppError> {
    let now = Utc::now();
    let not_held = AdjustOutcome {
        counts: CollectionQuantities {
            quantity: 0,
            foil_quantity: 0,
        },
        wrote: false,
    };

    if delta.is_removal_only() {
        let updated = E::update_many()
            .col_expr(
                E::QUANTITY,
                saturating_add::<E>(E::QUANTITY, delta.quantity),
            )
            .col_expr(
                E::FOIL_QUANTITY,
                saturating_add::<E>(E::FOIL_QUANTITY, delta.foil_quantity),
            )
            .col_expr(E::UPDATED_AT, Expr::value(now))
            .filter(holding_key::<E>(user_id, game, card_id))
            .exec(conn)
            .await?;
        if updated.rows_affected == 0 {
            // Nothing held: removing from zero stays zero, and nothing is written.
            return Ok(not_held);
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
                    .value(
                        E::QUANTITY,
                        saturating_add::<E>(E::QUANTITY, delta.quantity),
                    )
                    .value(
                        E::FOIL_QUANTITY,
                        saturating_add::<E>(E::FOIL_QUANTITY, delta.foil_quantity),
                    )
                    .value(E::UPDATED_AT, Expr::value(now))
                    .to_owned(),
            );
        let statement = conn.get_database_backend().build(&insert);
        conn.execute(statement).await?;
    }

    // The row is locked by the write above, so this reads exactly this call's result.
    let Some(row) = E::find()
        .filter(holding_key::<E>(user_id, game, card_id))
        .one(conn)
        .await?
    else {
        // Unreachable after a successful write, but never invent a row: report "not held".
        return Ok(not_held);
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
            return Err(AppError::Validation(format!(
                "{field} would exceed {MAX_CARD_QUANTITY}"
            )));
        }
    }

    // Holding zero of both is "not held": drop the row, exactly as the `PUT` does.
    if counts.quantity == 0 && counts.foil_quantity == 0 {
        E::delete_many()
            .filter(holding_key::<E>(user_id, game, card_id))
            .exec(conn)
            .await?;
    }

    Ok(AdjustOutcome {
        counts,
        wrote: true,
    })
}

#[cfg(test)]
mod tests {
    use sea_orm::DatabaseConnection;

    use super::*;
    use crate::entities::prelude::{CollectionItem, WishlistItem};
    use crate::test_support::{insert_card, insert_holding, insert_user, migrated_memory_db};

    fn delta(quantity: i32, foil_quantity: i32) -> HoldingDelta {
        HoldingDelta {
            quantity,
            foil_quantity,
        }
    }

    /// The stored `(quantity, foil_quantity)` of a collection row, `None` when absent.
    async fn stored(db: &DatabaseConnection, user_id: i32, card_id: i32) -> Option<(i32, i32)> {
        CollectionItem::find()
            .filter(holding_key::<collection_item::Entity>(
                user_id, "mtg", card_id,
            ))
            .one(db)
            .await
            .expect("read row")
            .map(|row| (row.quantity, row.foil_quantity))
    }

    async fn adjust(
        db: &DatabaseConnection,
        user_id: i32,
        card_id: i32,
        d: HoldingDelta,
    ) -> Result<AdjustOutcome, AppError> {
        apply_delta::<collection_item::Entity>(db, user_id, "mtg", card_id, d.validate()?).await
    }

    fn pair(outcome: &AdjustOutcome) -> (i32, i32) {
        (outcome.counts.quantity, outcome.counts.foil_quantity)
    }

    #[tokio::test]
    async fn adds_from_nothing_and_onto_an_existing_row() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "a@example.com").await;
        let card = insert_card(&db, "card-a").await;

        let first = adjust(&db, user, card, delta(1, 0)).await.unwrap();
        assert_eq!(pair(&first), (1, 0));
        assert!(first.wrote);
        assert_eq!(stored(&db, user, card).await, Some((1, 0)));

        let second = adjust(&db, user, card, delta(2, 3)).await.unwrap();
        assert_eq!(pair(&second), (3, 3));
        assert_eq!(stored(&db, user, card).await, Some((3, 3)));
    }

    #[tokio::test]
    async fn an_existing_rows_created_at_survives_and_updated_at_moves() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "t@example.com").await;
        let card = insert_card(&db, "card-t").await;
        insert_holding(&db, user, card, 1, 0).await;
        let before = CollectionItem::find().one(&db).await.unwrap().unwrap();

        adjust(&db, user, card, delta(1, 0)).await.unwrap();
        let after = CollectionItem::find().one(&db).await.unwrap().unwrap();
        assert_eq!(after.created_at, before.created_at);
        assert!(after.updated_at >= before.updated_at);
        assert_eq!(
            after.id, before.id,
            "the row is updated in place, not replaced"
        );
    }

    #[tokio::test]
    async fn a_removal_saturates_at_zero_and_both_zero_deletes_the_row() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "s@example.com").await;
        let card = insert_card(&db, "card-s").await;
        insert_holding(&db, user, card, 1, 2).await;

        // Removing three regular copies of one leaves none, without an error; foil kept.
        let out = adjust(&db, user, card, delta(-3, 0)).await.unwrap();
        assert_eq!(pair(&out), (0, 2));
        assert_eq!(stored(&db, user, card).await, Some((0, 2)));

        // Removing the last foils leaves both zero: the row is gone.
        let out = adjust(&db, user, card, delta(0, -2)).await.unwrap();
        assert_eq!(pair(&out), (0, 0));
        assert!(out.wrote);
        assert_eq!(stored(&db, user, card).await, None);
    }

    #[tokio::test]
    async fn a_removal_on_an_unheld_card_writes_nothing() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "n@example.com").await;
        let card = insert_card(&db, "card-n").await;

        let out = adjust(&db, user, card, delta(-1, -1)).await.unwrap();
        assert_eq!(pair(&out), (0, 0));
        assert!(!out.wrote);
        assert_eq!(stored(&db, user, card).await, None);
    }

    #[tokio::test]
    async fn a_mixed_adjust_moves_one_copy_from_regular_to_foil_atomically() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "m@example.com").await;
        let card = insert_card(&db, "card-m").await;
        insert_holding(&db, user, card, 2, 0).await;

        let out = adjust(&db, user, card, delta(-1, 1)).await.unwrap();
        assert_eq!(pair(&out), (1, 1));
        assert_eq!(stored(&db, user, card).await, Some((1, 1)));

        // From nothing, a mixed adjust takes only its positive part (the removal saturates).
        let other = insert_card(&db, "card-m2").await;
        let out = adjust(&db, user, other, delta(-1, 1)).await.unwrap();
        assert_eq!(pair(&out), (0, 1));
        assert_eq!(stored(&db, user, other).await, Some((0, 1)));
    }

    #[tokio::test]
    async fn a_no_op_or_oversized_delta_is_422() {
        assert!(matches!(
            delta(0, 0).validate(),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            delta(MAX_CARD_QUANTITY + 1, 0).validate(),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            delta(0, -MAX_CARD_QUANTITY - 1).validate(),
            Err(AppError::Validation(_))
        ));
        // i32::MIN has no positive twin; the magnitude check must not overflow on it.
        assert!(matches!(
            delta(i32::MIN, 0).validate(),
            Err(AppError::Validation(_))
        ));
        assert!(
            delta(MAX_CARD_QUANTITY, -MAX_CARD_QUANTITY)
                .validate()
                .is_ok()
        );
        // `null`/absent deltas default to zero.
        assert_eq!(
            HoldingDelta::from(AdjustQuantitiesRequest::default()),
            delta(0, 0)
        );
    }

    #[tokio::test]
    async fn a_result_over_the_maximum_is_422_and_writes_nothing() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "x@example.com").await;
        let card = insert_card(&db, "card-x").await;
        insert_holding(&db, user, card, MAX_CARD_QUANTITY, 5).await;

        // The regular bucket would overflow: the foil half of the same call is rolled back too.
        let err = adjust(&db, user, card, delta(1, 1)).await.unwrap_err();
        assert!(matches!(err, AppError::Validation(_)), "{err:?}");
        assert_eq!(stored(&db, user, card).await, Some((MAX_CARD_QUANTITY, 5)));

        // Landing exactly on the maximum is fine.
        let fresh = insert_card(&db, "card-x2").await;
        let out = adjust(&db, user, fresh, delta(MAX_CARD_QUANTITY, 0))
            .await
            .unwrap();
        assert_eq!(pair(&out), (MAX_CARD_QUANTITY, 0));
    }

    #[tokio::test]
    async fn rows_are_keyed_per_user_and_surfaces_are_independent() {
        let db = migrated_memory_db().await;
        let alice = insert_user(&db, "alice@example.com").await;
        let bob = insert_user(&db, "bob@example.com").await;
        let card = insert_card(&db, "card-u").await;
        insert_holding(&db, bob, card, 4, 0).await;

        adjust(&db, alice, card, delta(1, 0)).await.unwrap();
        assert_eq!(stored(&db, alice, card).await, Some((1, 0)));
        assert_eq!(stored(&db, bob, card).await, Some((4, 0)), "bob untouched");

        // The wish-list table is its own: adjusting it leaves the collection alone.
        let out = apply_delta::<wishlist_item::Entity>(&db, alice, "mtg", card, delta(0, 2))
            .await
            .unwrap();
        assert_eq!(pair(&out), (0, 2));
        assert_eq!(stored(&db, alice, card).await, Some((1, 0)));
        let wanted = WishlistItem::find().all(&db).await.unwrap();
        assert_eq!(wanted.len(), 1);
        assert_eq!((wanted[0].quantity, wanted[0].foil_quantity), (0, 2));
    }
}
