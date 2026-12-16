//! The almanac's database reads, each a bounded, indexed shape run once per computation —
//! no correlated per-row subplan, no SQL join, no `.paginate()`:
//!
//! - **The card pass** reads the listed printings through
//!   [`crate::handlers::catalog::catalog_cards`] (so a folded foil-★ variant is absent by
//!   construction), only the columns [`CardRow`] names, in keyset pages by id (`id > last
//!   ORDER BY id LIMIT n`): each page is folded into the [`Fold`] and dropped before the next
//!   is read, so rules text never accumulates and no connection is held across anything but
//!   the next page.
//! - **The sets** are one read of the game's few hundred `card_sets` rows.
//! - **The rulings** are one `GROUP BY oracle_id` count on `card_rulings`' `(game, oracle_id)`
//!   index.
//! - **The tags** are a one-row existence probe, the curated slugs' metadata, then each chosen
//!   slug's oracle ids keyset-paged along `card_oracle_tags`' `(game, tag_slug, oracle_id)`
//!   index.
//! - **The whole vocabulary's mappings** (function-tag stats) are read through the tag
//!   engine's own [`TagKind`] seam ([`OracleTags`]' mapping columns), keyset-paged along that
//!   same `(game, tag_slug, oracle_id)` index and folded page by page into a [`TagFold`];
//!   the vocabulary size is one `COUNT`, and only the listed tags' metadata is read.
//! - **The as-of date** is the card sync's `ingest_state` row's finish time.

use std::collections::HashMap;

use chrono::NaiveDate;
use sea_orm::{
    ColumnTrait, Condition, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect,
};

use crate::entities::prelude::{Card, CardOracleTag, CardRuling, CardSet, OracleTag};
use crate::entities::{card, card_oracle_tag, card_ruling, card_set, oracle_tag};
use crate::error::AppError;
use crate::handlers::catalog::catalog_cards;
use crate::scryfall::tags::{OracleTags, TagKind};

use super::eligibility::{SetFacts, set_release};
use super::fold::{CardRow, Fold};
use super::function_tags::TagFold;
use super::pie::{CURATED, TagRows, candidate_slugs};

/// Card rows per keyset page (rules text included, so smaller than the trends' slices).
const CARD_PAGE: u64 = 5_000;
/// Tag mapping rows per keyset page.
const TAG_PAGE: u64 = 20_000;

/// One `card_sets` row, cut to what the almanac reads.
pub(super) struct SetRow {
    pub code: String,
    pub set_type: Option<String>,
    pub digital: bool,
    pub released_at: Option<String>,
}

impl SetRow {
    pub(super) fn facts(&self) -> SetFacts<'_> {
        SetFacts {
            set_type: self.set_type.as_deref(),
            digital: self.digital,
            released_at: self.released_at.as_deref(),
        }
    }
}

/// The date the card data was last refreshed: the card sync's `ingest_state` row's finish
/// (else start) time, as a UTC day. A stored timestamp, never the clock — the same for every
/// request of an epoch. `None` when the card data was never synced or seeded.
pub(super) async fn as_of(
    db: &DatabaseConnection,
    game: &str,
) -> Result<Option<NaiveDate>, AppError> {
    let row = crate::catalog::ingest_state::load(db, game, crate::scryfall::DATASET).await?;
    Ok(row
        .and_then(|row| row.finished_at.or(row.started_at))
        .map(|at| at.date_naive()))
}

/// The game's sets, by code.
pub(super) async fn sets(
    db: &DatabaseConnection,
    game: &str,
) -> Result<HashMap<String, SetRow>, AppError> {
    let rows: Vec<(String, Option<String>, bool, Option<String>)> = CardSet::find()
        .select_only()
        .column(card_set::Column::Code)
        .column(card_set::Column::SetType)
        .column(card_set::Column::Digital)
        .column(card_set::Column::ReleasedAt)
        .filter(card_set::Column::Game.eq(game))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(code, set_type, digital, released_at)| {
            (
                code.clone(),
                SetRow {
                    code,
                    set_type,
                    digital,
                    released_at,
                },
            )
        })
        .collect())
}

/// The released sets' `(release date, set type)`, oldest first (ties by code).
pub(super) fn released_sets(
    sets: &HashMap<String, SetRow>,
    as_of: Option<NaiveDate>,
) -> Vec<(NaiveDate, Option<String>)> {
    let mut out: Vec<(NaiveDate, &str, Option<String>)> = sets
        .values()
        .filter_map(|set| {
            Some((
                set_release(set.facts(), as_of)?,
                set.code.as_str(),
                set.set_type.clone(),
            ))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    out.into_iter().map(|(day, _, kind)| (day, kind)).collect()
}

/// The card pass: every listed printing of `game` judged and folded, page by page.
pub(super) async fn fold_cards(
    db: &DatabaseConnection,
    game: &str,
    sets: &HashMap<String, SetRow>,
    as_of: Option<NaiveDate>,
) -> Result<Fold, AppError> {
    let mut fold = Fold::default();
    let mut after = i32::MIN;
    loop {
        let page: Vec<CardRow> = catalog_cards(game)
            .select_only()
            .columns([
                card::Column::Id,
                card::Column::OracleId,
                card::Column::Name,
                card::Column::SetCode,
                card::Column::CollectorNumber,
                card::Column::Lang,
                card::Column::ReleasedAt,
                card::Column::ManaCost,
                card::Column::Cmc,
                card::Column::TypeLine,
                card::Column::Colors,
                card::Column::Layout,
                card::Column::Rarity,
                card::Column::OracleText,
                card::Column::Power,
                card::Column::Toughness,
                card::Column::Keywords,
                card::Column::CardFaces,
                card::Column::Reprint,
                card::Column::Digital,
            ])
            .filter(card::Column::Id.gt(after))
            .order_by_asc(card::Column::Id)
            .limit(CARD_PAGE)
            .into_model::<CardRow>()
            .all(db)
            .await?;
        let full = page.len() as u64 == CARD_PAGE;
        if let Some(last) = page.last() {
            after = last.id;
        }
        for row in &page {
            fold.push(row, sets.get(&row.set_code).map(SetRow::facts), as_of);
        }
        if !full {
            break;
        }
    }
    Ok(fold)
}

/// How many printings the grids' fold hides (foil-★ variants folded onto their base).
pub(super) async fn folded_variants(db: &DatabaseConnection, game: &str) -> Result<u32, AppError> {
    let count = Card::find()
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::FoldedOntoId.is_not_null())
        .count(db)
        .await?;
    Ok(u32::try_from(count).unwrap_or(u32::MAX))
}

/// Each oracle id's ruling count (empty when no rulings were imported).
pub(super) async fn rulings(
    db: &DatabaseConnection,
    game: &str,
) -> Result<HashMap<String, u32>, AppError> {
    let rows: Vec<(String, i64)> = CardRuling::find()
        .select_only()
        .column(card_ruling::Column::OracleId)
        .column_as(card_ruling::Column::Id.count(), "rulings")
        .filter(card_ruling::Column::Game.eq(game))
        .group_by(card_ruling::Column::OracleId)
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(oracle, n)| (oracle, u32::try_from(n).unwrap_or(u32::MAX)))
        .collect())
}

/// The curated tags' data: `None` when no oracle tag was ever imported for `game` (the colour
/// pie is then unavailable), else the present tags (in [`CURATED`] order) and the missing
/// entries' first slugs.
pub(super) async fn tags(
    db: &DatabaseConnection,
    game: &str,
) -> Result<Option<(Vec<TagRows>, Vec<String>)>, AppError> {
    let any: Option<i64> = CardOracleTag::find()
        .select_only()
        .column(card_oracle_tag::Column::Id)
        .filter(card_oracle_tag::Column::Game.eq(game))
        .limit(1)
        .into_tuple()
        .one(db)
        .await?;
    if any.is_none() {
        return Ok(None);
    }
    let meta: HashMap<String, (String, Option<String>)> = OracleTag::find()
        .select_only()
        .column(oracle_tag::Column::Slug)
        .column(oracle_tag::Column::Label)
        .column(oracle_tag::Column::Description)
        .filter(oracle_tag::Column::Game.eq(game))
        .filter(oracle_tag::Column::Slug.is_in(candidate_slugs()))
        .into_tuple::<(String, String, Option<String>)>()
        .all(db)
        .await?
        .into_iter()
        .map(|(slug, label, description)| (slug, (label, description)))
        .collect();

    let mut present = Vec::new();
    let mut missing = Vec::new();
    for entry in CURATED {
        let Some((slug, (label, description))) = entry
            .iter()
            .find_map(|slug| meta.get(*slug).map(|m| (*slug, m.clone())))
        else {
            missing.push(entry[0].to_string());
            continue;
        };
        present.push(TagRows {
            slug: slug.to_string(),
            label,
            description,
            oracle_ids: tagged_oracle_ids(db, game, slug).await?,
        });
    }
    Ok(Some((present, missing)))
}

/// Every oracle id tagged `slug`, keyset-paged along the `(game, tag_slug, oracle_id)` index.
async fn tagged_oracle_ids(
    db: &DatabaseConnection,
    game: &str,
    slug: &str,
) -> Result<Vec<String>, AppError> {
    let mut out: Vec<String> = Vec::new();
    loop {
        let mut query = CardOracleTag::find()
            .select_only()
            .column(card_oracle_tag::Column::OracleId)
            .filter(card_oracle_tag::Column::Game.eq(game))
            .filter(card_oracle_tag::Column::TagSlug.eq(slug));
        if let Some(last) = out.last() {
            query = query.filter(card_oracle_tag::Column::OracleId.gt(last.clone()));
        }
        let page: Vec<String> = query
            .order_by_asc(card_oracle_tag::Column::OracleId)
            .limit(TAG_PAGE)
            .into_tuple()
            .all(db)
            .await?;
        let full = page.len() as u64 == TAG_PAGE;
        out.extend(page);
        if !full {
            break;
        }
    }
    Ok(out)
}

/// Every function-tag mapping row of `game`, folded into `tags` page by page — keyset-paged
/// in `(tag_slug, oracle_id)` order along the mapping's `(game, tag_slug, oracle_id)` index.
pub(super) async fn fold_taggings(
    db: &DatabaseConnection,
    game: &str,
    tags: &mut TagFold<'_>,
) -> Result<(), AppError> {
    let cols = OracleTags::mapping_columns();
    let mut after: Option<(String, String)> = None;
    loop {
        let mut query = <OracleTags as TagKind>::Mapping::find()
            .select_only()
            .column(cols.tag_slug)
            .column(cols.target)
            .filter(cols.game.eq(game));
        if let Some((slug, target)) = &after {
            // The standalone `tag_slug >= s` is the range bound the index seek starts from;
            // the OR alone gives the planner none, and every page would re-walk the game's
            // rows from the start.
            query = query.filter(cols.tag_slug.gte(slug.as_str())).filter(
                Condition::any().add(cols.tag_slug.gt(slug.as_str())).add(
                    Condition::all()
                        .add(cols.tag_slug.eq(slug.as_str()))
                        .add(cols.target.gt(target.as_str())),
                ),
            );
        }
        let page: Vec<(String, String)> = query
            .order_by_asc(cols.tag_slug)
            .order_by_asc(cols.target)
            .limit(TAG_PAGE)
            .into_tuple()
            .all(db)
            .await?;
        let full = page.len() as u64 == TAG_PAGE;
        for (slug, oracle) in &page {
            tags.push(slug, oracle);
        }
        after = page.into_iter().next_back();
        if !full {
            break;
        }
    }
    Ok(())
}

/// How many function tags `game`'s imported vocabulary has.
pub(super) async fn function_tag_total(
    db: &DatabaseConnection,
    game: &str,
) -> Result<u32, AppError> {
    let cols = OracleTags::tag_columns();
    let total: Option<i64> = <OracleTags as TagKind>::Tag::find()
        .select_only()
        .column_as(cols.slug.count(), "total")
        .filter(cols.game.eq(game))
        .into_tuple()
        .one(db)
        .await?;
    Ok(total.map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX)))
}

/// The `(label, description)` of each of `slugs` (one `IN` read of at most the top list).
pub(super) async fn function_tag_meta(
    db: &DatabaseConnection,
    game: &str,
    slugs: Vec<String>,
) -> Result<HashMap<String, (String, Option<String>)>, AppError> {
    if slugs.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(OracleTag::find()
        .select_only()
        .column(oracle_tag::Column::Slug)
        .column(oracle_tag::Column::Label)
        .column(oracle_tag::Column::Description)
        .filter(oracle_tag::Column::Game.eq(game))
        .filter(oracle_tag::Column::Slug.is_in(slugs))
        .into_tuple::<(String, String, Option<String>)>()
        .all(db)
        .await?
        .into_iter()
        .map(|(slug, label, description)| (slug, (label, description)))
        .collect())
}
