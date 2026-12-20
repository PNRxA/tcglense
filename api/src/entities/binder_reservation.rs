use sea_orm::entity::prelude::*;

/// SeaORM entity for the `binder_reservations` table.
///
/// **One row is one reserved, empty slot** of a binder — a gap for a card the owner doesn't have
/// yet, left by a set/product import (`handlers::binders::import`) or reserved by hand
/// (`handlers::binders::reservations`; the same row — there is no kind). It is deliberately **not**
/// a `binder_cards` row: a reservation is not a copy, so every copy reader (counts, value, the
/// linked allocation, the containing lookup, the list previews) never sees it. A slot is
/// filled **xor** reserved **xor** empty: anything landing on a reserved slot (an
/// explicit-position placement, a move or swap target, a position-less placement of that
/// printing) deletes the reservation in the same transaction.
///
/// `card_id` is the internal `cards.id` of the printing the slot waits for — **FK-less**
/// like `binder_cards.card_id`: a reservation whose catalog row is gone is skipped on read,
/// still occupies its slot and stays clearable. Unique per `(binder_id, position)`; deleting
/// the binder cascades its reservations away.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "binder_reservations")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Owning binder (`binders.id`).
    pub binder_id: i32,
    /// 0-based slot index, `< MAX_BINDER_SLOTS`; unique per binder.
    pub position: i32,
    /// `cards.id` of the printing the slot is reserved for (internal integer id).
    pub card_id: i32,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The binder this reservation belongs to.
    #[sea_orm(
        belongs_to = "super::binder::Entity",
        from = "Column::BinderId",
        to = "super::binder::Column::Id"
    )]
    Binder,
    /// The printing reserved for (`card_id` -> `cards.id`), for `find_also_related` reads.
    #[sea_orm(
        belongs_to = "super::card::Entity",
        from = "Column::CardId",
        to = "super::card::Column::Id"
    )]
    Card,
}

impl Related<super::binder::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Binder.def()
    }
}

impl Related<super::card::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Card.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
