//! The additive twin of the sealed-product `PUT`: move one product's held counts **by** a
//! signed delta on the collection or the wish list, for in-process callers that must not
//! read-modify-write (the MCP `add_products` / `remove_products` tools).
//!
//! This is the product side of [`super::holdings_adjust`] and reuses its engine outright:
//! the two product tables implement [`CardHoldingTable`] (their `product_id` is the key
//! column the engine calls `CARD_ID`), so [`apply_delta`]'s one transaction — write first
//! (an `INSERT … ON CONFLICT DO UPDATE` with a saturating `CASE`, or a plain `UPDATE` for a
//! pure removal), then read back the locked row, roll back over [`MAX_CARD_QUANTITY`],
//! delete at both zero — is the very statement the card adjust runs, on both backends.
//!
//! The `PUT`'s rules and side effects hold: the product is resolved by external id within
//! the game exactly as the `PUT` resolves it
//! ([`load_product`](super::product_holdings::load_product) — unknown = `404`),
//! `updated_at` moves on every write, and a write owes the surface's
//! [`after_product_write`] (the side-effect seam the `PUT` goes through too).
//!
//! [`MAX_CARD_QUANTITY`]: crate::entities::collection_item::MAX_CARD_QUANTITY

use sea_orm::{ConnectionTrait, TransactionTrait};

use crate::analytics_cache::HoldingsSurface;
use crate::entities::{collection_product_item, wishlist_product_item};
use crate::error::AppError;
use crate::state::AppState;

use super::holdings::HoldingCounts;
use super::holdings_adjust::{AdjustOutcome, CardHoldingTable, HoldingDelta, apply_delta};
use super::lookup::require_game;
use super::product_holdings::{after_product_write, load_product_in};

impl HoldingCounts for collection_product_item::Model {
    fn quantity(&self) -> i32 {
        self.quantity
    }

    fn foil_quantity(&self) -> i32 {
        self.foil_quantity
    }
}

impl HoldingCounts for wishlist_product_item::Model {
    fn quantity(&self) -> i32 {
        self.quantity
    }

    fn foil_quantity(&self) -> i32 {
        self.foil_quantity
    }
}

// The engine's `CARD_ID` is "the held item's internal id"; for these tables that is the
// product id, keyed by the same unique `(user, game, product)` index the `PUT` upserts on.
impl CardHoldingTable for collection_product_item::Entity {
    const USER_ID: Self::Column = collection_product_item::Column::UserId;
    const GAME: Self::Column = collection_product_item::Column::Game;
    const CARD_ID: Self::Column = collection_product_item::Column::ProductId;
    const QUANTITY: Self::Column = collection_product_item::Column::Quantity;
    const FOIL_QUANTITY: Self::Column = collection_product_item::Column::FoilQuantity;
    const CREATED_AT: Self::Column = collection_product_item::Column::CreatedAt;
    const UPDATED_AT: Self::Column = collection_product_item::Column::UpdatedAt;
}

impl CardHoldingTable for wishlist_product_item::Entity {
    const USER_ID: Self::Column = wishlist_product_item::Column::UserId;
    const GAME: Self::Column = wishlist_product_item::Column::Game;
    const CARD_ID: Self::Column = wishlist_product_item::Column::ProductId;
    const QUANTITY: Self::Column = wishlist_product_item::Column::Quantity;
    const FOIL_QUANTITY: Self::Column = wishlist_product_item::Column::FoilQuantity;
    const CREATED_AT: Self::Column = wishlist_product_item::Column::CreatedAt;
    const UPDATED_AT: Self::Column = wishlist_product_item::Column::UpdatedAt;
}

/// Adjust one sealed product's held counts on `surface` by `delta`, atomically, and
/// return the resulting absolute counts (zeros when the product ends up — or already was —
/// not held) plus whether anything was written.
///
/// `external_id` is the provider's (TCGplayer) product id, resolved exactly as the `PUT`
/// resolves it (unknown game or product → `404`). `422` for a no-op or oversized delta (the
/// card adjust's own [`HoldingDelta::validate`] — one rule, one set of messages), or for a
/// result over [`MAX_CARD_QUANTITY`] (nothing is written). A removal saturates at
/// zero; a pure removal on an unheld product writes nothing and answers zeros; both counts
/// zero deletes the row. Only a write owes the surface's side effects.
///
/// [`MAX_CARD_QUANTITY`]: crate::entities::collection_item::MAX_CARD_QUANTITY
pub(crate) async fn adjust_product_holding(
    state: &AppState,
    surface: HoldingsSurface,
    user_id: i32,
    game: &str,
    external_id: &str,
    delta: HoldingDelta,
) -> Result<AdjustOutcome, AppError> {
    let outcome =
        adjust_product_holding_in(&state.db, surface, user_id, game, external_id, delta).await?;
    if outcome.wrote {
        after_product_write(state, surface, user_id, game).await;
    }
    Ok(outcome)
}

/// [`adjust_product_holding`]'s write on a caller's connection, **without** the side effect —
/// a write (`wrote`) owes the surface's [`after_product_write`] (the wrapper above pays it).
///
/// On the pool this is the real write (its own transaction); on an open transaction — an MCP
/// preview's (`mcp::tools::preview`) — that transaction is a savepoint, so a refused delta
/// rolls back alone while a later call on the same transaction sees this one's write.
pub(crate) async fn adjust_product_holding_in(
    conn: &(impl ConnectionTrait + TransactionTrait),
    surface: HoldingsSurface,
    user_id: i32,
    game: &str,
    external_id: &str,
    delta: HoldingDelta,
) -> Result<AdjustOutcome, AppError> {
    require_game(game)?;
    let delta = delta.validate()?;
    let product = load_product_in(conn, game, external_id).await?;

    match surface {
        HoldingsSurface::Collection => {
            apply_delta::<collection_product_item::Entity>(conn, user_id, game, product.id, delta)
                .await
        }
        HoldingsSurface::Wishlist => {
            apply_delta::<wishlist_product_item::Entity>(conn, user_id, game, product.id, delta)
                .await
        }
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

    use super::*;
    use crate::entities::collection_item::MAX_CARD_QUANTITY;
    use crate::entities::prelude::{CollectionProductItem, WishlistProductItem};
    use crate::test_support::{insert_product, insert_user, migrated_memory_db, test_config};

    fn delta(quantity: i32, foil_quantity: i32) -> HoldingDelta {
        HoldingDelta {
            quantity,
            foil_quantity,
        }
    }

    async fn state() -> AppState {
        let db = migrated_memory_db().await;
        let http = reqwest::Client::builder().build().expect("http");
        AppState::new(test_config(), db, http.clone(), http, None).expect("state")
    }

    /// Insert a product under external id `ext` and return its internal id.
    async fn product(state: &AppState, ext: &str) -> i32 {
        insert_product(
            &state.db,
            ext,
            &format!("Box {ext}"),
            "tst",
            "Booster Box",
            None,
        )
        .await
    }

    /// The stored `(quantity, foil_quantity)` of a collection product row, `None` if absent.
    async fn owned(db: &DatabaseConnection, user_id: i32, product_id: i32) -> Option<(i32, i32)> {
        CollectionProductItem::find()
            .filter(collection_product_item::Column::UserId.eq(user_id))
            .filter(collection_product_item::Column::ProductId.eq(product_id))
            .one(db)
            .await
            .expect("read row")
            .map(|row| (row.quantity, row.foil_quantity))
    }

    /// The wish-list twin of [`owned`].
    async fn wanted(db: &DatabaseConnection, user_id: i32, product_id: i32) -> Option<(i32, i32)> {
        WishlistProductItem::find()
            .filter(wishlist_product_item::Column::UserId.eq(user_id))
            .filter(wishlist_product_item::Column::ProductId.eq(product_id))
            .one(db)
            .await
            .expect("read row")
            .map(|row| (row.quantity, row.foil_quantity))
    }

    async fn adjust(
        state: &AppState,
        user_id: i32,
        ext: &str,
        d: HoldingDelta,
    ) -> Result<AdjustOutcome, AppError> {
        adjust_product_holding(state, HoldingsSurface::Collection, user_id, "mtg", ext, d).await
    }

    fn pair(outcome: &AdjustOutcome) -> (i32, i32) {
        (outcome.counts.quantity, outcome.counts.foil_quantity)
    }

    /// The surface's analytics body key: it changes exactly when the surface's holdings
    /// version is bumped (the in-memory cache never degrades, so it is always `Some`).
    async fn body_key(state: &AppState, surface: HoldingsSurface, user_id: i32) -> String {
        state
            .analytics_cache
            .surface_body_key(surface, user_id, "mtg", "value-history", "")
            .await
            .expect("in-memory analytics cache")
    }

    #[tokio::test]
    async fn adds_from_nothing_and_onto_an_existing_row() {
        let state = state().await;
        let user = insert_user(&state.db, "a@example.com").await;
        let id = product(&state, "1001").await;

        let first = adjust(&state, user, "1001", delta(1, 0)).await.unwrap();
        assert_eq!(pair(&first), (1, 0));
        assert!(first.wrote);
        assert_eq!(owned(&state.db, user, id).await, Some((1, 0)));

        let second = adjust(&state, user, "1001", delta(2, 3)).await.unwrap();
        assert_eq!(pair(&second), (3, 3));
        assert_eq!(owned(&state.db, user, id).await, Some((3, 3)));
        assert_eq!(
            CollectionProductItem::find()
                .all(&state.db)
                .await
                .unwrap()
                .len(),
            1,
            "the existing row is updated in place"
        );
    }

    #[tokio::test]
    async fn a_removal_saturates_at_zero_and_both_zero_deletes_the_row() {
        let state = state().await;
        let user = insert_user(&state.db, "s@example.com").await;
        let id = product(&state, "1002").await;
        adjust(&state, user, "1002", delta(1, 2)).await.unwrap();

        // Removing three regular copies of one leaves none, without an error; foil kept.
        let out = adjust(&state, user, "1002", delta(-3, 0)).await.unwrap();
        assert_eq!(pair(&out), (0, 2));
        assert_eq!(owned(&state.db, user, id).await, Some((0, 2)));

        // Removing the last foils leaves both zero: the row is gone.
        let out = adjust(&state, user, "1002", delta(0, -2)).await.unwrap();
        assert_eq!(pair(&out), (0, 0));
        assert!(out.wrote);
        assert_eq!(owned(&state.db, user, id).await, None);
    }

    #[tokio::test]
    async fn a_removal_on_an_unheld_product_writes_nothing() {
        let state = state().await;
        let user = insert_user(&state.db, "n@example.com").await;
        let id = product(&state, "1003").await;

        let out = adjust(&state, user, "1003", delta(-1, -1)).await.unwrap();
        assert_eq!(pair(&out), (0, 0));
        assert!(!out.wrote);
        assert_eq!(owned(&state.db, user, id).await, None);
    }

    #[tokio::test]
    async fn a_mixed_delta_is_atomic() {
        let state = state().await;
        let user = insert_user(&state.db, "m@example.com").await;
        let id = product(&state, "1004").await;
        adjust(&state, user, "1004", delta(2, 0)).await.unwrap();

        // One regular copy becomes a foil one in a single write.
        let out = adjust(&state, user, "1004", delta(-1, 1)).await.unwrap();
        assert_eq!(pair(&out), (1, 1));
        assert_eq!(owned(&state.db, user, id).await, Some((1, 1)));

        // From nothing, a mixed delta takes only its positive part (the removal saturates).
        let other = product(&state, "1005").await;
        let out = adjust(&state, user, "1005", delta(-1, 1)).await.unwrap();
        assert_eq!(pair(&out), (0, 1));
        assert_eq!(owned(&state.db, user, other).await, Some((0, 1)));
    }

    #[tokio::test]
    async fn a_no_op_or_oversized_delta_is_422_and_writes_nothing() {
        let state = state().await;
        let user = insert_user(&state.db, "v@example.com").await;
        let id = product(&state, "1006").await;

        for bad in [
            delta(0, 0),
            delta(MAX_CARD_QUANTITY + 1, 0),
            delta(0, -MAX_CARD_QUANTITY - 1),
            // i32::MIN has no positive twin; the magnitude check must not overflow on it.
            delta(i32::MIN, 0),
        ] {
            let err = adjust(&state, user, "1006", bad).await.unwrap_err();
            assert!(matches!(err, AppError::Validation(_)), "{bad:?}: {err:?}");
        }
        assert_eq!(owned(&state.db, user, id).await, None);
        assert!(
            delta(MAX_CARD_QUANTITY, -MAX_CARD_QUANTITY)
                .validate()
                .is_ok()
        );
    }

    #[tokio::test]
    async fn a_result_over_the_maximum_is_422_and_writes_nothing() {
        let state = state().await;
        let user = insert_user(&state.db, "x@example.com").await;
        let id = product(&state, "1007").await;
        adjust(&state, user, "1007", delta(MAX_CARD_QUANTITY, 5))
            .await
            .unwrap();
        let before = body_key(&state, HoldingsSurface::Collection, user).await;

        // The regular bucket would overflow: the foil half of the same call rolls back too.
        let err = adjust(&state, user, "1007", delta(1, 1)).await.unwrap_err();
        assert!(matches!(err, AppError::Validation(_)), "{err:?}");
        assert_eq!(
            owned(&state.db, user, id).await,
            Some((MAX_CARD_QUANTITY, 5))
        );
        assert_eq!(
            body_key(&state, HoldingsSurface::Collection, user).await,
            before,
            "a refused adjust bumps nothing"
        );
    }

    #[tokio::test]
    async fn an_unknown_game_or_product_is_not_found() {
        let state = state().await;
        let user = insert_user(&state.db, "u@example.com").await;
        product(&state, "1008").await;

        let err = adjust(&state, user, "no-such-product", delta(1, 0))
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)), "{err:?}");
        let err = adjust_product_holding(
            &state,
            HoldingsSurface::Collection,
            user,
            "nope",
            "1008",
            delta(1, 0),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)), "{err:?}");
        assert!(
            CollectionProductItem::find()
                .all(&state.db)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn rows_are_keyed_per_user_and_surfaces_are_independent() {
        let state = state().await;
        let alice = insert_user(&state.db, "alice@example.com").await;
        let bob = insert_user(&state.db, "bob@example.com").await;
        let id = product(&state, "1009").await;
        adjust(&state, bob, "1009", delta(4, 0)).await.unwrap();

        adjust(&state, alice, "1009", delta(1, 0)).await.unwrap();
        assert_eq!(owned(&state.db, alice, id).await, Some((1, 0)));
        assert_eq!(
            owned(&state.db, bob, id).await,
            Some((4, 0)),
            "bob untouched"
        );

        // The wish-list table is its own: adjusting it leaves the collection alone.
        let out = adjust_product_holding(
            &state,
            HoldingsSurface::Wishlist,
            alice,
            "mtg",
            "1009",
            delta(0, 2),
        )
        .await
        .unwrap();
        assert_eq!(pair(&out), (0, 2));
        assert_eq!(wanted(&state.db, alice, id).await, Some((0, 2)));
        assert_eq!(owned(&state.db, alice, id).await, Some((1, 0)));
        assert_eq!(wanted(&state.db, bob, id).await, None);
    }

    #[tokio::test]
    async fn a_collection_write_bumps_its_analytics_and_a_no_write_does_not() {
        let state = state().await;
        let user = insert_user(&state.db, "b@example.com").await;
        product(&state, "1010").await;

        // A removal on an unheld product writes nothing, so nothing is orphaned.
        let before = body_key(&state, HoldingsSurface::Collection, user).await;
        let out = adjust(&state, user, "1010", delta(-1, 0)).await.unwrap();
        assert!(!out.wrote);
        assert_eq!(
            body_key(&state, HoldingsSurface::Collection, user).await,
            before
        );

        // A write orphans the cached collection analytics (value history, movers, …) —
        // the bump the collection `PUT` owes — and leaves the wish list's alone.
        let wish_before = body_key(&state, HoldingsSurface::Wishlist, user).await;
        let out = adjust(&state, user, "1010", delta(1, 0)).await.unwrap();
        assert!(out.wrote);
        assert_ne!(
            body_key(&state, HoldingsSurface::Collection, user).await,
            before
        );
        assert_eq!(
            body_key(&state, HoldingsSurface::Wishlist, user).await,
            wish_before
        );
    }

    #[tokio::test]
    async fn a_wishlist_write_owes_the_wishlist_put_side_effects_only() {
        let state = state().await;
        let user = insert_user(&state.db, "w@example.com").await;
        product(&state, "1011").await;
        let collection = body_key(&state, HoldingsSurface::Collection, user).await;
        let wishlist = body_key(&state, HoldingsSurface::Wishlist, user).await;

        let out = adjust_product_holding(
            &state,
            HoldingsSurface::Wishlist,
            user,
            "mtg",
            "1011",
            delta(1, 0),
        )
        .await
        .unwrap();
        assert!(out.wrote);
        // The wish-list `PUT` bumps nothing (its only cached analytics read, the
        // breakdown, is cards-only) — and neither does its additive twin.
        assert_eq!(
            body_key(&state, HoldingsSurface::Collection, user).await,
            collection
        );
        assert_eq!(
            body_key(&state, HoldingsSurface::Wishlist, user).await,
            wishlist
        );
    }
}
