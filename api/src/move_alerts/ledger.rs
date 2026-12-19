//! The `price_move_notifications` ledger: the cooldown read, the latch-on-delivery write and
//! the prune. Every read and write is scoped to one user and game (the unique
//! `(user_id, game, card_id, finish)` index leads with both), except the prune, a range seek on
//! `as_of_date` (filtered to one game).

use std::collections::HashSet;

use sea_orm::prelude::DateTimeUtc;
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, DatabaseConnection, DbErr, EntityTrait, QueryFilter, QuerySelect, Set};

use crate::entities::prelude::PriceMoveNotification;
use crate::entities::price_move_notification;
use crate::handlers::shared::valuation::format_cents;

use super::fold::MoveRow;

/// Ledger rows per upsert statement (10 columns each — well under SQLite's bind cap).
const UPSERT_CHUNK: usize = 500;

/// The user's `(card id, foil)` pairs notified for a capture date **after** `cutoff`
/// (`latest − window days`) — still cooling down, whichever way they moved.
pub(crate) async fn cooling(
    db: &DatabaseConnection,
    user_id: i32,
    game: &str,
    cutoff: &str,
) -> Result<HashSet<(i32, bool)>, DbErr> {
    let rows: Vec<(i32, String)> = PriceMoveNotification::find()
        .select_only()
        .column(price_move_notification::Column::CardId)
        .column(price_move_notification::Column::Finish)
        .filter(price_move_notification::Column::UserId.eq(user_id))
        .filter(price_move_notification::Column::Game.eq(game))
        .filter(price_move_notification::Column::AsOfDate.gt(cutoff))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(card_id, finish)| (card_id, finish == "foil"))
        .collect())
}

/// Latch every mover a delivered digest named — upserting on the `(user, game, card, finish)`
/// key so a card that fires again after its cooldown moves its row forward. Called **only**
/// after a channel accepted the digest.
pub(crate) async fn record(
    db: &DatabaseConnection,
    user_id: i32,
    game: &str,
    as_of_date: &str,
    movers: &[MoveRow],
    now: DateTimeUtc,
) -> Result<(), DbErr> {
    for chunk in movers.chunks(UPSERT_CHUNK) {
        let rows = chunk
            .iter()
            .map(|mover| price_move_notification::ActiveModel {
                user_id: Set(user_id),
                game: Set(game.to_string()),
                card_id: Set(mover.card_id),
                finish: Set(mover.finish().to_string()),
                direction: Set(mover.direction().to_string()),
                as_of_date: Set(as_of_date.to_string()),
                baseline_price: Set(format_cents(i128::from(mover.prev))),
                price: Set(format_cents(i128::from(mover.now))),
                notified_at: Set(now),
                ..Default::default()
            });
        PriceMoveNotification::insert_many(rows)
            .on_conflict(
                OnConflict::columns([
                    price_move_notification::Column::UserId,
                    price_move_notification::Column::Game,
                    price_move_notification::Column::CardId,
                    price_move_notification::Column::Finish,
                ])
                .update_columns([
                    price_move_notification::Column::Direction,
                    price_move_notification::Column::AsOfDate,
                    price_move_notification::Column::BaselinePrice,
                    price_move_notification::Column::Price,
                    price_move_notification::Column::NotifiedAt,
                ])
                .to_owned(),
            )
            .exec(db)
            .await?;
    }
    Ok(())
}

/// Drop `game`'s ledger rows measured before `before` (ISO date, the game's latest capture
/// date minus the prune margin) — long past every window's cooldown.
pub(crate) async fn prune(db: &DatabaseConnection, game: &str, before: &str) -> Result<u64, DbErr> {
    Ok(PriceMoveNotification::delete_many()
        .filter(price_move_notification::Column::Game.eq(game))
        .filter(price_move_notification::Column::AsOfDate.lt(before))
        .exec(db)
        .await?
        .rows_affected)
}
