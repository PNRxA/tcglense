//! Move held copies of a card to another printing of the same card — one surface (collection
//! or wish list), one finish, one transaction.
//!
//! [`move_card_holding`] is the core behind the MCP `change_card_printings` tool (no REST
//! route over it yet — the same core-first shape as the sealed-product adjust). It composes
//! the holdings `adjust` engine ([`super::holdings_adjust::apply_delta_in`]) twice inside one
//! transaction — `-n` on the source printing, `+n` on the target — so exactly the copies
//! removed are added, and a failure on either side (a target over [`MAX_CARD_QUANTITY`])
//! rolls the source back.
//!
//! It keeps the adjust's write-first rule: the transaction **opens with writes on both rows**
//! (an `UPDATE … SET updated_at` each, the `touch_deck` pattern), so they are locked — Postgres
//! row locks / SQLite's writer lock — before a count is read, and **in one fixed order, the
//! lower card id first**, so two opposite moves (A→B beside B→A) serialize instead of
//! deadlocking on Postgres. A target with no row yet locks nothing there (its insert is the
//! upsert's); a failed move rolls back the target's `updated_at` bump with everything else. Unlike the
//! adjust, a move **refuses rather than saturates**: asking for more copies than are held is
//! a `422` with nothing written (a silent "moved fewer" would desync the caller's report).
//! The side effect is the adjust's: the surface's analytics holdings version is bumped on
//! every move that wrote (`bump_surface_holdings`, on the wish list too — its breakdown is
//! cached per surface).

use chrono::Utc;
use sea_orm::sea_query::Expr;
use sea_orm::{ConnectionTrait, QueryFilter, TransactionTrait};

use crate::analytics_cache::HoldingsSurface;
use crate::entities::card;
use crate::entities::collection_item::{self, MAX_CARD_QUANTITY};
use crate::entities::wishlist_item;
use crate::error::AppError;
use crate::state::AppState;

use super::holdings::{CollectionQuantities, HoldingCounts};
use super::holdings_adjust::{CardHoldingTable, HoldingDelta, apply_delta_in, holding_key};
use super::lookup::{require_game, require_same_card};

/// What a move left behind: how many copies moved and both printings' resulting counts
/// (zeros for a source whose row was deleted).
#[derive(Debug)]
pub(crate) struct MoveOutcome {
    pub moved: i32,
    pub from: CollectionQuantities,
    pub to: CollectionQuantities,
}

/// Move `quantity` copies (`None` = every held copy) of one finish — the foil count when
/// `foil`, else the regular one — of `from` to `to` on `surface`, for `user_id`, atomically.
///
/// `422` when `to` is a different card ([`require_same_card`]), the same printing, or the
/// quantity is out of `1..=MAX_CARD_QUANTITY`, or more copies are asked for than are held, or
/// the target's count would exceed [`MAX_CARD_QUANTITY`]; `404` when no copies of `from` in
/// that finish are held. Nothing is written on any error. Both cards must already be
/// resolved in `game` (external ids → [`super::load_card`] or a batch lookup).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn move_card_holding(
    state: &AppState,
    surface: HoldingsSurface,
    user_id: i32,
    game: &str,
    from: &card::Model,
    to: &card::Model,
    foil: bool,
    quantity: Option<i32>,
) -> Result<MoveOutcome, AppError> {
    let outcome =
        move_card_holding_in(&state.db, surface, user_id, game, from, to, foil, quantity).await?;
    // The holdings changed: orphan the surface's cached analytics bodies, as `/adjust` does.
    state
        .analytics_cache
        .bump_surface_holdings(surface, user_id, game)
        .await;
    Ok(outcome)
}

/// [`move_card_holding`]'s move on a caller's connection, **without** the side effect — a
/// successful move owes `bump_surface_holdings` (the wrapper above pays it).
///
/// On the pool this is the real move (its own transaction); on an open transaction — an MCP
/// preview's (`mcp::tools::preview`) — its transaction is a savepoint, so a refused move rolls
/// back alone while a later move on the same transaction sees this one (A→B then B→C).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn move_card_holding_in(
    conn: &(impl ConnectionTrait + TransactionTrait),
    surface: HoldingsSurface,
    user_id: i32,
    game: &str,
    from: &card::Model,
    to: &card::Model,
    foil: bool,
    quantity: Option<i32>,
) -> Result<MoveOutcome, AppError> {
    require_game(game)?;
    validate_move(from, to, quantity)?;
    match surface {
        HoldingsSurface::Collection => {
            move_in::<collection_item::Entity>(conn, user_id, game, from.id, to.id, foil, quantity)
                .await
        }
        HoldingsSurface::Wishlist => {
            move_in::<wishlist_item::Entity>(conn, user_id, game, from.id, to.id, foil, quantity)
                .await
        }
    }
}

/// The checks that need no database: same card, different printing, quantity in range.
fn validate_move(
    from: &card::Model,
    to: &card::Model,
    quantity: Option<i32>,
) -> Result<(), AppError> {
    require_same_card(from, to)?;
    if from.id == to.id {
        return Err(AppError::Validation(
            "new_card_id must be a different printing".to_string(),
        ));
    }
    if let Some(n) = quantity
        && !(1..=MAX_CARD_QUANTITY).contains(&n)
    {
        return Err(AppError::Validation(format!(
            "quantity must be between 1 and {MAX_CARD_QUANTITY}"
        )));
    }
    Ok(())
}

/// The finish's word in a message.
fn finish_word(foil: bool) -> &'static str {
    if foil { "foil" } else { "regular" }
}

/// One signed change on one finish.
fn finish_delta(foil: bool, n: i32) -> HoldingDelta {
    if foil {
        HoldingDelta {
            quantity: 0,
            foil_quantity: n,
        }
    } else {
        HoldingDelta {
            quantity: n,
            foil_quantity: 0,
        }
    }
}

/// The move on one surface's table, in one transaction whose first statements lock both rows
/// with writes, lower card id first. Internal card ids; the caller has validated the pair.
pub(crate) async fn move_in<E: CardHoldingTable>(
    db: &(impl ConnectionTrait + TransactionTrait),
    user_id: i32,
    game: &str,
    from_id: i32,
    to_id: i32,
    foil: bool,
    quantity: Option<i32>,
) -> Result<MoveOutcome, AppError> {
    let txn = db.begin().await?;
    match move_steps::<E, _>(&txn, user_id, game, from_id, to_id, foil, quantity).await {
        Ok(outcome) => {
            txn.commit().await?;
            Ok(outcome)
        }
        Err(error) => {
            // Restores the source if the target side failed after it was written.
            txn.rollback().await?;
            Err(error)
        }
    }
}

/// [`move_in`]'s statements on its open transaction; any `Err` means "roll back".
async fn move_steps<E: CardHoldingTable, C: ConnectionTrait>(
    txn: &C,
    user_id: i32,
    game: &str,
    from_id: i32,
    to_id: i32,
    foil: bool,
    quantity: Option<i32>,
) -> Result<MoveOutcome, AppError> {
    // (1) Lock both rows with a write before reading either — never read-then-write — and
    // in one fixed order, the lower card id first: two opposite moves (A→B beside B→A)
    // locking source-then-target would each hold the row the other waits on, a Postgres
    // deadlock (40P01) failing one valid move. The target may not exist yet (0 rows, fine);
    // its `updated_at` bump rides the transaction, so a failed move rolls it back.
    let now = Utc::now();
    let (first, second) = if from_id < to_id {
        (from_id, to_id)
    } else {
        (to_id, from_id)
    };
    let mut source_touched = 0;
    for card_id in [first, second] {
        let touched = E::update_many()
            .col_expr(E::UPDATED_AT, Expr::value(now))
            .filter(holding_key::<E>(user_id, game, card_id))
            .exec(txn)
            .await?;
        if card_id == from_id {
            source_touched = touched.rows_affected;
        }
    }
    if source_touched == 0 {
        return Err(AppError::NotFound(
            "no copies of this printing are held".to_string(),
        ));
    }

    // (2) The locked row's count of this finish.
    let row = E::find()
        .filter(holding_key::<E>(user_id, game, from_id))
        .one(txn)
        .await?
        .ok_or_else(|| AppError::NotFound("no copies of this printing are held".to_string()))?;
    let held = if foil {
        row.foil_quantity()
    } else {
        row.quantity()
    };
    let word = finish_word(foil);
    if held <= 0 {
        return Err(AppError::NotFound(format!(
            "no {word} copies of this printing are held"
        )));
    }

    // (3) Refuse, never saturate.
    let n = quantity.unwrap_or(held);
    if n > held {
        return Err(AppError::Validation(format!(
            "only {held} {word} copies of this printing are held"
        )));
    }

    // (4) + (5) Exactly the copies removed are added; over the maximum is an `Err`.
    let from = apply_delta_in::<E, _>(txn, user_id, game, from_id, finish_delta(foil, -n)).await?;
    let to = apply_delta_in::<E, _>(txn, user_id, game, to_id, finish_delta(foil, n)).await?;
    Ok(MoveOutcome {
        moved: n,
        from: from.counts,
        to: to.counts,
    })
}

#[cfg(test)]
mod tests {
    use sea_orm::{DatabaseConnection, EntityTrait};

    use super::*;
    use crate::entities::prelude::{CollectionItem, WishlistItem};
    use crate::test_support::{
        card_model, insert_card, insert_holding, insert_user, migrated_memory_db,
    };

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

    async fn mv(
        db: &DatabaseConnection,
        user: i32,
        from: i32,
        to: i32,
        foil: bool,
        quantity: Option<i32>,
    ) -> Result<MoveOutcome, AppError> {
        move_in::<collection_item::Entity>(db, user, "mtg", from, to, foil, quantity).await
    }

    fn pair(q: CollectionQuantities) -> (i32, i32) {
        (q.quantity, q.foil_quantity)
    }

    #[tokio::test]
    async fn moves_every_copy_by_default_and_a_partial_quantity_merges() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "a@example.com").await;
        let a = insert_card(&db, "a").await;
        let b = insert_card(&db, "b").await;
        insert_holding(&db, user, a, 5, 1).await;
        insert_holding(&db, user, b, 2, 0).await;

        let out = mv(&db, user, a, b, false, Some(2)).await.unwrap();
        assert_eq!(out.moved, 2);
        assert_eq!((pair(out.from), pair(out.to)), ((3, 1), (4, 0)));
        assert_eq!(stored(&db, user, a).await, Some((3, 1)));
        assert_eq!(stored(&db, user, b).await, Some((4, 0)));

        // Omitted = every regular copy; the foil one stays behind on the source row.
        let out = mv(&db, user, a, b, false, None).await.unwrap();
        assert_eq!(out.moved, 3);
        assert_eq!((pair(out.from), pair(out.to)), ((0, 1), (7, 0)));
        assert_eq!(stored(&db, user, a).await, Some((0, 1)));
    }

    #[tokio::test]
    async fn a_foil_move_leaves_regular_alone_and_a_both_zero_source_is_deleted() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "f@example.com").await;
        let a = insert_card(&db, "fa").await;
        let b = insert_card(&db, "fb").await;
        insert_holding(&db, user, a, 0, 2).await;

        let out = mv(&db, user, a, b, true, None).await.unwrap();
        assert_eq!(out.moved, 2);
        assert_eq!((pair(out.from), pair(out.to)), ((0, 0), (0, 2)));
        assert_eq!(
            stored(&db, user, a).await,
            None,
            "the empty source row is gone"
        );
        assert_eq!(stored(&db, user, b).await, Some((0, 2)));

        // A regular move from a row with foils only touches the regular count.
        insert_holding(&db, user, a, 1, 3).await;
        let out = mv(&db, user, a, b, false, None).await.unwrap();
        assert_eq!((pair(out.from), pair(out.to)), ((0, 3), (1, 2)));
    }

    #[tokio::test]
    async fn more_than_held_is_refused_and_leaves_the_source_untouched() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "m@example.com").await;
        let a = insert_card(&db, "ma").await;
        let b = insert_card(&db, "mb").await;
        insert_holding(&db, user, a, 2, 0).await;
        let before = CollectionItem::find().one(&db).await.unwrap().unwrap();

        let err = mv(&db, user, a, b, false, Some(3)).await.unwrap_err();
        assert!(
            matches!(&err, AppError::Validation(m) if m == "only 2 regular copies of this printing are held"),
            "{err:?}"
        );
        let after = CollectionItem::find().one(&db).await.unwrap().unwrap();
        assert_eq!((after.quantity, after.foil_quantity), (2, 0));
        assert_eq!(
            after.updated_at, before.updated_at,
            "the lock was rolled back"
        );
        assert_eq!(stored(&db, user, b).await, None);
    }

    /// The target's lock is a write too (`updated_at`), so a move that fails after it must
    /// leave the target's row exactly as it was — whichever side is touched first.
    #[tokio::test]
    async fn a_failed_move_leaves_the_target_rows_updated_at_unchanged() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "t@example.com").await;
        let a = insert_card(&db, "ta").await;
        let b = insert_card(&db, "tb").await;
        insert_holding(&db, user, a, 2, 0).await;
        insert_holding(&db, user, b, 1, 0).await;
        let updated_at = |id: i32| {
            let db = db.clone();
            async move {
                CollectionItem::find()
                    .filter(holding_key::<collection_item::Entity>(user, "mtg", id))
                    .one(&db)
                    .await
                    .unwrap()
                    .unwrap()
                    .updated_at
            }
        };
        let (a_before, b_before) = (updated_at(a).await, updated_at(b).await);

        // Lower id is the source (a < b): source touched first, then the target.
        let err = mv(&db, user, a, b, false, Some(3)).await.unwrap_err();
        assert!(matches!(err, AppError::Validation(_)), "{err:?}");
        // Lower id is the target: the target is touched first.
        let err = mv(&db, user, b, a, true, None).await.unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)), "{err:?}");
        let err = mv(&db, user, b, a, false, Some(2)).await.unwrap_err();
        assert!(matches!(err, AppError::Validation(_)), "{err:?}");

        assert_eq!(updated_at(a).await, a_before);
        assert_eq!(updated_at(b).await, b_before);
        assert_eq!(stored(&db, user, a).await, Some((2, 0)));
        assert_eq!(stored(&db, user, b).await, Some((1, 0)));

        // And an opposite move (higher id → lower) still works.
        let out = mv(&db, user, b, a, false, None).await.unwrap();
        assert_eq!((pair(out.from), pair(out.to)), ((0, 0), (3, 0)));
    }

    #[tokio::test]
    async fn an_unheld_printing_or_finish_is_not_found() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "n@example.com").await;
        let a = insert_card(&db, "na").await;
        let b = insert_card(&db, "nb").await;

        let err = mv(&db, user, a, b, false, None).await.unwrap_err();
        assert!(
            matches!(&err, AppError::NotFound(m) if m == "no copies of this printing are held")
        );

        insert_holding(&db, user, a, 1, 0).await;
        let err = mv(&db, user, a, b, true, None).await.unwrap_err();
        assert!(
            matches!(&err, AppError::NotFound(m) if m == "no foil copies of this printing are held"),
            "{err:?}"
        );
        assert_eq!(stored(&db, user, a).await, Some((1, 0)));
        assert_eq!(stored(&db, user, b).await, None);
    }

    #[tokio::test]
    async fn a_target_over_the_maximum_rolls_the_source_back() {
        let db = migrated_memory_db().await;
        let user = insert_user(&db, "x@example.com").await;
        let a = insert_card(&db, "xa").await;
        let b = insert_card(&db, "xb").await;
        insert_holding(&db, user, a, 3, 0).await;
        insert_holding(&db, user, b, MAX_CARD_QUANTITY, 0).await;

        let err = mv(&db, user, a, b, false, Some(1)).await.unwrap_err();
        assert!(matches!(err, AppError::Validation(_)), "{err:?}");
        assert_eq!(stored(&db, user, a).await, Some((3, 0)));
        assert_eq!(stored(&db, user, b).await, Some((MAX_CARD_QUANTITY, 0)));
    }

    #[tokio::test]
    async fn rows_are_keyed_per_user_and_surface() {
        let db = migrated_memory_db().await;
        let alice = insert_user(&db, "alice@example.com").await;
        let bob = insert_user(&db, "bob@example.com").await;
        let a = insert_card(&db, "ua").await;
        let b = insert_card(&db, "ub").await;
        insert_holding(&db, bob, a, 4, 0).await;

        // Bob's copies are not Alice's to move.
        let err = mv(&db, alice, a, b, false, None).await.unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)), "{err:?}");
        assert_eq!(stored(&db, bob, a).await, Some((4, 0)));
        assert_eq!(stored(&db, alice, b).await, None);

        // The wish-list table is its own: moving there leaves the collection alone.
        let err = move_in::<wishlist_item::Entity>(&db, bob, "mtg", a, b, false, None)
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)), "{err:?}");
        assert!(WishlistItem::find().all(&db).await.unwrap().is_empty());
        assert_eq!(stored(&db, bob, a).await, Some((4, 0)));
    }

    #[test]
    fn validation_refuses_a_different_card_the_same_printing_and_a_bad_quantity() {
        let oracle = |id: i32, o: Option<&str>, name: &str| card::Model {
            oracle_id: o.map(str::to_string),
            name: name.to_string(),
            ..card_model(id)
        };
        let a = oracle(1, Some("o-1"), "Bolt");
        let b = oracle(2, Some("o-1"), "Bolt");
        assert!(validate_move(&a, &b, None).is_ok());
        assert!(validate_move(&a, &b, Some(1)).is_ok());
        assert!(validate_move(&a, &b, Some(MAX_CARD_QUANTITY)).is_ok());
        for bad in [0, -1, MAX_CARD_QUANTITY + 1] {
            assert!(matches!(
                validate_move(&a, &b, Some(bad)),
                Err(AppError::Validation(_))
            ));
        }
        assert!(matches!(
            validate_move(&a, &a, None),
            Err(AppError::Validation(m)) if m == "new_card_id must be a different printing"
        ));
        let other = oracle(3, Some("o-2"), "Bolt");
        assert!(matches!(
            validate_move(&a, &other, None),
            Err(AppError::Validation(m)) if m == "replacement must be another printing of the same card"
        ));
    }

    #[test]
    fn same_card_is_the_oracle_id_or_the_name_when_neither_has_one() {
        let model = |id: i32, o: Option<&str>, name: &str| card::Model {
            oracle_id: o.map(str::to_string),
            name: name.to_string(),
            ..card_model(id)
        };
        // Same oracle id: same card, whatever the names.
        assert!(require_same_card(&model(1, Some("o"), "A"), &model(2, Some("o"), "B")).is_ok());
        // Different oracle ids: different cards, even with one name.
        assert!(require_same_card(&model(1, Some("o"), "A"), &model(2, Some("p"), "A")).is_err());
        // Neither has one: the name decides.
        assert!(require_same_card(&model(1, None, "A"), &model(2, None, "A")).is_ok());
        assert!(require_same_card(&model(1, None, "A"), &model(2, None, "B")).is_err());
        // Only one has one: never the same card.
        assert!(require_same_card(&model(1, Some("o"), "A"), &model(2, None, "A")).is_err());
    }
}
