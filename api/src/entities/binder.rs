use sea_orm::entity::prelude::*;

/// SeaORM entity for the `binders` table.
///
/// One row per user-built **binder** for a game — a named, coloured grid of card slots
/// (`rows` × `cols` slots per page), optionally with a cover page of `cover_slots` display
/// pockets. Its slots live in `binder_cards`, one row per physical
/// copy, cascading away with it. A user has many binders per game, so every binder-scoped
/// route first proves `binder.user_id == caller`; a binder that isn't theirs is a `404`
/// (never `403` — no existence oracle), exactly like a deck.
///
/// `linked` decides what the slots mean and is **immutable after creation**: a linked binder
/// holds copies of the owner's collection (allocation is checked against
/// `collection_items` — see `handlers::binders::allocation`), a standalone one (`false`) is
/// any card list — a buy list to share — that never touches the collection. `is_public`
/// exposes a read-only view at `/api/u/{handle}/binders/{id}`, per binder, like a deck's.
/// Deleting the user cascades the binder (and its slots) away.
///
/// `Eq` is derivable — every column is an integer, string, bool, or timestamp.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "binders")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Owning user (`users.id`).
    pub user_id: i32,
    /// Game discriminator, e.g. `"mtg"`.
    pub game: String,
    pub name: String,
    pub description: Option<String>,
    /// The binder's cover colour, `#rrggbb` lowercase (validated on every write).
    pub color: String,
    /// Slot rows per page, `1..=6`.
    pub rows: i32,
    /// Slot columns per page, `1..=6`.
    pub cols: i32,
    /// Display pockets on the binder's front cover, `0..=12` (`0` = no cover page). Cover
    /// pocket `i` (0-based) is the `binder_cards` position `-(i + 1)`, so the cover is
    /// `-1..=-cover_slots` beside the page slots `0..MAX_BINDER_SLOTS`. Independent of
    /// `rows`/`cols`; shrinking it below a filled pocket is refused.
    pub cover_slots: i32,
    /// Whether the slots are copies of the owner's collection. Fixed at creation.
    pub linked: bool,
    /// Whether this binder is publicly shareable by handle.
    pub is_public: bool,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::binder_card::Entity")]
    BinderCard,
}

impl Related<super::binder_card::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::BinderCard.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
