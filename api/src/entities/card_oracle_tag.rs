use sea_orm::entity::prelude::*;

/// SeaORM entity for the `card_oracle_tags` table.
///
/// The oracle-tag → card mapping behind the `otag:`/`oracletag:`/`function:` search
/// filters (issue #760): one row per `(tag_slug, oracle_id)` pair, joined to
/// `cards.oracle_id`, so every printing of a card shares its tags. The twin of
/// [`super::card_art_tag`]: rows are **hierarchy-expanded at ingest** (a card directly
/// tagged `spot-removal` also gets a row for `removal`), and the slug is denormalized onto
/// each row so the search is a single indexed `EXISTS` with no join; the whole game's rows
/// are rebuilt wholesale by `scryfall::tags::refresh::<OracleTags>`.
///
/// `id` is `i64` for the same reason as `card_art_tags.id`: the wholesale rebuild
/// re-inserts every row on each changed tick.
///
/// `Eq` is derivable — every column is an integer or string.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "card_oracle_tags")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    /// Game discriminator, e.g. `"mtg"`.
    pub game: String,
    /// The (canonical) tag slug, e.g. `ramp` — denormalized from `oracle_tags.slug`.
    pub tag_slug: String,
    /// The tagged gameplay identity (Scryfall `oracle_id`); joins to `cards.oracle_id`.
    /// Not a foreign key — a separately-refreshed, wholesale-rebuilt table.
    pub oracle_id: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
