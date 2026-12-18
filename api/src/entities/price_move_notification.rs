use sea_orm::entity::prelude::*;

/// SeaORM entity for the `price_move_notifications` table: the per-user ledger of **big-move
/// alerts** already delivered ([`crate::move_alerts`]), one row per
/// `(user_id, game, card_id, finish)` (a unique index).
///
/// A row is upserted only after a channel accepted the digest that named the card — the same
/// latch-on-delivery contract the price-alert and release-alert evaluators keep, so an
/// undeliverable digest retries next pass. `as_of_date` is the capture date the move was
/// measured to; while it lies inside the user's window (`> latest − window days`) the card +
/// finish is in cooldown and isn't re-notified, whichever way it moves. `card_id` is the
/// internal catalog id, FK-less and orphan-tolerant (a re-import may drop the card). Rows older
/// than the longest window are pruned each pass.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "price_move_notifications")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Owning user (`users.id`). Deleting the user cascades the row away.
    pub user_id: i32,
    /// Game discriminator, e.g. `"mtg"`.
    pub game: String,
    /// The internal `cards.id` that moved (no FK — orphan-tolerant).
    pub card_id: i32,
    /// `"nonfoil"` or `"foil"`.
    pub finish: String,
    /// `"up"` or `"down"` — the way it moved when it fired.
    pub direction: String,
    /// The latest capture date (ISO `YYYY-MM-DD`) the move was measured to.
    pub as_of_date: String,
    /// The baseline price (USD decimal string) the move was measured from.
    pub baseline_price: String,
    /// The price (USD decimal string) on `as_of_date`.
    pub price: String,
    pub notified_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
