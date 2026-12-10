use sea_orm::entity::prelude::*;

/// SeaORM entity for the `deck_snapshots` table (issue #764).
///
/// One row per snapshot of a deck: its sections and cards at one moment, serialized whole
/// into `payload` (a versioned JSON document — `handlers::decks::snapshots::payload`), plus
/// the few columns the list shows without parsing it. Immutable once written; deleting the
/// deck cascades its snapshots away (`ON DELETE CASCADE`, like `deck_sections`/`deck_cards`).
///
/// Snapshots are private to the deck's owner: like `deck_cards` there is no `user_id`, so every
/// read goes through `load_deck` first and then scopes by `deck_id`.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "deck_snapshots")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Owning deck (`decks.id`).
    pub deck_id: i32,
    /// Optional owner-given label (trimmed; blank stored as null).
    pub label: Option<String>,
    /// `"manual"`, `"auto"` or `"assistant"` — see `DeckSnapshotOrigin`.
    pub origin: String,
    /// Copies in the deck proper (maybeboards excluded) when the snapshot was taken.
    pub card_count: i64,
    /// The serialized, versioned snapshot document.
    #[sea_orm(column_type = "Text")]
    pub payload: String,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
