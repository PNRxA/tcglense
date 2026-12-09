use sea_orm::entity::prelude::*;

/// SeaORM entity for the `oracle_tags` table.
///
/// One row per Scryfall Tagger **oracle tag** — a community label describing what a card
/// *does* (e.g. `ramp`, `spot-removal`), sourced from Scryfall's `oracle_tags` bulk data
/// (issue #760). The twin of [`super::art_tag`]: this is the tag *metadata* table (the
/// search itself hits the `card_oracle_tags` mapping), powering the oracle-tag lookup.
/// Generic across games via the `game` discriminator; refreshed wholesale by
/// `scryfall::tags::refresh::<OracleTags>` alongside the mapping table.
///
/// `Eq` is derivable — every column is an integer or string.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "oracle_tags")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Game discriminator, e.g. `"mtg"`.
    pub game: String,
    /// The tag's stable Tagger UUID. Slugs may drift as the community renames tags; this
    /// id is the durable identity across refreshes.
    pub scryfall_id: String,
    /// URL-safe tag name, e.g. `ramp` — the value the `otag:` search filter matches.
    pub slug: String,
    /// Human-readable tag name, e.g. `ramp` (Tagger's oracle labels are mostly lowercase).
    pub label: String,
    /// Optional community description of what the tag represents.
    #[sea_orm(column_type = "Text", nullable)]
    pub description: Option<String>,
    /// Distinct stored **cards** (gameplay identities — `oracle_id`s, not printings)
    /// carrying this tag after hierarchy expansion (a parent tag counts its descendants'
    /// taggings) — the lookup's relevance-ranking signal.
    pub taggings_count: i32,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
