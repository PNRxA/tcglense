use sea_orm::entity::prelude::*;

/// SeaORM entity for the `binder_cards` table.
///
/// **One row is one physical copy in one slot** of a binder: `position` is the 0-based linear
/// page-slot index (page = `position / (rows * cols)`, derived client-side, so re-shaping a
/// binder never rewrites a row), or a **cover pocket** at a negative position (`-1` is the
/// first of the binder's `cover_slots`, `-cover_slots` the last); unique per binder. `foil` is the copy's finish (etched is held as
/// foil, the collection's rule).
///
/// `card_id` references the internal `cards.id` (not the provider external id), like
/// `collection_items` and `deck_cards`, and is deliberately **FK-less**: a slot whose catalog
/// row vanished in a re-import is still read back (its card `null`) and still removable.
/// There is no `user_id`: every route proves the parent binder is the caller's first.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "binder_cards")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Owning binder (`binders.id`).
    pub binder_id: i32,
    /// 0-based page-slot index (`< MAX_BINDER_SLOTS`), or a cover pocket `-1..=-cover_slots`;
    /// unique per binder.
    pub position: i32,
    /// `cards.id` this copy is (internal integer id).
    pub card_id: i32,
    /// Whether this copy is the foil finish.
    pub foil: bool,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The binder this slot belongs to.
    #[sea_orm(
        belongs_to = "super::binder::Entity",
        from = "Column::BinderId",
        to = "super::binder::Column::Id"
    )]
    Binder,
    /// The card this copy is (`card_id` -> `cards.id`), for `find_also_related` reads.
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
