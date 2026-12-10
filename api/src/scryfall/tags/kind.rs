//! The two Tagger tag kinds — art tags (issue #140) and oracle tags (issue #760) — as one
//! [`TagKind`] description each, so the ingest, the dummy seed, the `art:` / `otag:` search
//! leaves and the lookup endpoints are each written once over the kind rather than forked.
//!
//! A kind is: which bulk dataset carries it (and its own `ingest_state` row), which line
//! `type` it keeps, which `cards` column a tagging joins on, and its two tables (tag
//! metadata + the hierarchy-expanded mapping), which share one shape across kinds.

use chrono::{DateTime, Utc};
use sea_orm::ActiveValue::{NotSet, Set};
use sea_orm::{EntityTrait, IntoActiveModel};

use super::super::model::ScryfallTagging;
use crate::entities::prelude::{ArtTag, CardArtTag, CardOracleTag, OracleTag};
use crate::entities::{art_tag, card, card_art_tag, card_oracle_tag, oracle_tag};

/// One tag's metadata row, borrowed — what both the ingest's swap and the dummy seed hand
/// to [`TagKind::tag_model`].
pub(crate) struct TagMeta<'a> {
    pub scryfall_id: &'a str,
    pub slug: &'a str,
    pub label: &'a str,
    pub description: Option<&'a str>,
    /// Distinct stored targets carrying the tag after hierarchy expansion.
    pub count: i32,
}

/// The metadata table's columns, by role.
pub(crate) struct TagColumns<C> {
    pub game: C,
    pub scryfall_id: C,
    pub slug: C,
    pub label: C,
    pub description: C,
    pub count: C,
}

/// The mapping table's columns, by role.
pub(crate) struct MappingColumns<C> {
    pub game: C,
    pub tag_slug: C,
    /// The join id (`illustration_id` / `oracle_id`).
    pub target: C,
}

/// One Tagger tag kind. Implemented by the marker types [`ArtTags`] and [`OracleTags`].
pub(crate) trait TagKind: Send + Sync + 'static {
    /// The Scryfall bulk dataset (catalog entry + mirror `kind`) carrying the kind, and its
    /// own `ingest_state (mtg, <dataset>)` row.
    const DATASET: &'static str;
    /// The bulk lines' `type` this kind keeps; any other type is dropped.
    const LINE_TYPE: &'static str;
    /// The kind's name in logs and errors, e.g. `art tag`.
    const NOUN: &'static str;
    /// What a tagging points at, in logs and errors, e.g. `artwork`.
    const TARGET: &'static str;
    /// The mapping table the search leaf probes.
    const MAPPING_TABLE: &'static str;
    /// The join column — named the same on the mapping table and on `cards`.
    const JOIN_COLUMN: &'static str;

    /// The metadata entity (`art_tags` / `oracle_tags`). (The `Model` bound is what
    /// SeaORM's `insert_many` asks of a generic entity; every derived entity meets it.)
    type Tag: EntityTrait<Model: IntoActiveModel<<Self::Tag as EntityTrait>::ActiveModel>>;
    /// The mapping entity (`card_art_tags` / `card_oracle_tags`).
    type Mapping: EntityTrait<Model: IntoActiveModel<<Self::Mapping as EntityTrait>::ActiveModel>>;

    /// The `cards` column a tagging joins on.
    fn card_column() -> card::Column;
    /// The card's own join id, if it has one.
    fn card_target(card: &card::Model) -> Option<&str>;
    /// The join id a bulk-file tagging carries for this kind.
    fn tagging_target(tagging: ScryfallTagging) -> Option<String>;
    fn tag_columns() -> TagColumns<<Self::Tag as EntityTrait>::Column>;
    fn mapping_columns() -> MappingColumns<<Self::Mapping as EntityTrait>::Column>;
    /// A fresh metadata row for `game`.
    fn tag_model(
        game: &str,
        meta: TagMeta<'_>,
        now: DateTime<Utc>,
    ) -> <Self::Tag as EntityTrait>::ActiveModel;
    /// A fresh mapping row for `game`.
    fn mapping_model(
        game: &str,
        tag_slug: String,
        target: String,
    ) -> <Self::Mapping as EntityTrait>::ActiveModel;
}

/// Tagger **art** tags: what a card's artwork depicts, keyed on `illustration_id`.
pub(crate) struct ArtTags;

/// Tagger **oracle** (function) tags: what a card does, keyed on `oracle_id`.
pub(crate) struct OracleTags;

impl TagKind for ArtTags {
    const DATASET: &'static str = super::super::DATASET_ART_TAGS;
    const LINE_TYPE: &'static str = "illustration";
    const NOUN: &'static str = "art tag";
    const TARGET: &'static str = "artwork";
    const MAPPING_TABLE: &'static str = "card_art_tags";
    const JOIN_COLUMN: &'static str = "illustration_id";

    type Tag = ArtTag;
    type Mapping = CardArtTag;

    fn card_column() -> card::Column {
        card::Column::IllustrationId
    }

    fn card_target(card: &card::Model) -> Option<&str> {
        card.illustration_id.as_deref()
    }

    fn tagging_target(tagging: ScryfallTagging) -> Option<String> {
        tagging.illustration_id
    }

    fn tag_columns() -> TagColumns<art_tag::Column> {
        TagColumns {
            game: art_tag::Column::Game,
            scryfall_id: art_tag::Column::ScryfallId,
            slug: art_tag::Column::Slug,
            label: art_tag::Column::Label,
            description: art_tag::Column::Description,
            count: art_tag::Column::TaggingsCount,
        }
    }

    fn mapping_columns() -> MappingColumns<card_art_tag::Column> {
        MappingColumns {
            game: card_art_tag::Column::Game,
            tag_slug: card_art_tag::Column::TagSlug,
            target: card_art_tag::Column::IllustrationId,
        }
    }

    fn tag_model(game: &str, meta: TagMeta<'_>, now: DateTime<Utc>) -> art_tag::ActiveModel {
        art_tag::ActiveModel {
            id: NotSet,
            game: Set(game.to_string()),
            scryfall_id: Set(meta.scryfall_id.to_string()),
            slug: Set(meta.slug.to_string()),
            label: Set(meta.label.to_string()),
            description: Set(meta.description.map(str::to_string)),
            taggings_count: Set(meta.count),
            created_at: Set(now),
        }
    }

    fn mapping_model(game: &str, tag_slug: String, target: String) -> card_art_tag::ActiveModel {
        card_art_tag::ActiveModel {
            id: NotSet,
            game: Set(game.to_string()),
            tag_slug: Set(tag_slug),
            illustration_id: Set(target),
        }
    }
}

impl TagKind for OracleTags {
    const DATASET: &'static str = super::super::DATASET_ORACLE_TAGS;
    const LINE_TYPE: &'static str = "oracle";
    const NOUN: &'static str = "oracle tag";
    const TARGET: &'static str = "card";
    const MAPPING_TABLE: &'static str = "card_oracle_tags";
    const JOIN_COLUMN: &'static str = "oracle_id";

    type Tag = OracleTag;
    type Mapping = CardOracleTag;

    fn card_column() -> card::Column {
        card::Column::OracleId
    }

    fn card_target(card: &card::Model) -> Option<&str> {
        card.oracle_id.as_deref()
    }

    fn tagging_target(tagging: ScryfallTagging) -> Option<String> {
        tagging.oracle_id
    }

    fn tag_columns() -> TagColumns<oracle_tag::Column> {
        TagColumns {
            game: oracle_tag::Column::Game,
            scryfall_id: oracle_tag::Column::ScryfallId,
            slug: oracle_tag::Column::Slug,
            label: oracle_tag::Column::Label,
            description: oracle_tag::Column::Description,
            count: oracle_tag::Column::TaggingsCount,
        }
    }

    fn mapping_columns() -> MappingColumns<card_oracle_tag::Column> {
        MappingColumns {
            game: card_oracle_tag::Column::Game,
            tag_slug: card_oracle_tag::Column::TagSlug,
            target: card_oracle_tag::Column::OracleId,
        }
    }

    fn tag_model(game: &str, meta: TagMeta<'_>, now: DateTime<Utc>) -> oracle_tag::ActiveModel {
        oracle_tag::ActiveModel {
            id: NotSet,
            game: Set(game.to_string()),
            scryfall_id: Set(meta.scryfall_id.to_string()),
            slug: Set(meta.slug.to_string()),
            label: Set(meta.label.to_string()),
            description: Set(meta.description.map(str::to_string)),
            taggings_count: Set(meta.count),
            created_at: Set(now),
        }
    }

    fn mapping_model(game: &str, tag_slug: String, target: String) -> card_oracle_tag::ActiveModel {
        card_oracle_tag::ActiveModel {
            id: NotSet,
            game: Set(game.to_string()),
            tag_slug: Set(tag_slug),
            oracle_id: Set(target),
        }
    }
}
