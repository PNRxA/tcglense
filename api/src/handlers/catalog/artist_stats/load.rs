//! The artist statistics' database reads. Every one is a bounded, indexed shape — keyset pages
//! or a handful of rows, never a per-row subplan, never a whole table in one statement:
//!
//! - **The catalog side** is the listed printings' `(id, name, artist, artist_ids,
//!   illustration_id, released_at, set_code, layout)` through
//!   [`crate::handlers::catalog::catalog_cards`] — the one
//!   base query every grid starts from, so a folded foil-★ variant is absent by construction —
//!   keyset-paged by id, each page folded into the [`Catalog`] as it arrives (no row
//!   accumulates). A missing release date falls back to its set's (one read of the game's set
//!   rows).
//! - **The tag side** is the game's `art_tags` metadata (one row per tag) and the
//!   hierarchy-expanded `card_art_tags` mapping, keyset-paged in `(tag_slug,
//!   illustration_id)` order — the unique `(game, tag_slug, illustration_id)` index's own order,
//!   so each page is one index range and a tag's rows arrive together. Each row is mapped
//!   straight to an artwork index (an artwork no listed printing carries is dropped), so the
//!   strings never accumulate: about 4 bytes per kept mapping row.
//! - **The epoch** is a point read of the game's card-data and art-tag `ingest_state` rows,
//!   plus a fingerprint of the game's foil-★ folds (`COUNT`/`SUM`s over the folded rows) read
//!   through `m..076`'s partial `folded_onto_id IS NOT NULL` index — a few hundred rows,
//!   never the table.
//! - **Hydration** reads only the shown artworks' representative printings, by id.

use std::collections::HashMap;

use chrono::NaiveDate;
use sea_orm::sea_query::{BinOper, Expr};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

use crate::entities::prelude::{ArtTag, Card, CardArtTag, CardSet, IngestState};
use crate::entities::{art_tag, card, card_art_tag, card_set, ingest_state};
use crate::error::AppError;
use crate::handlers::catalog::catalog_cards;
use crate::handlers::shared::CardResponse;

use super::aggregate::{Catalog, Printing, artist_id_count};
use super::tags::TagMembers;

/// Rows per keyset page.
const PAGE: u64 = 20_000;

/// A stored `YYYY-MM-DD` date (anything else is undated).
fn parse_date(value: Option<&str>) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value?, "%Y-%m-%d").ok()
}

/// What "the catalog changed" means here: the game's card-data and art-tag ingest rows —
/// status, provider version and finish time — plus the fingerprint of its foil-★ folds
/// ([`fold_fingerprint`]), joined into one key. A finished import (or a tag refresh, or one
/// starting) changes it, and so does the fold pass: the real tick records `default_cards`
/// complete *before* `refresh_foil_variant_folds` runs, so without the fingerprint a memo
/// computed in between would keep its pre-fold counts until the TTL. The memo's TTL covers
/// what moves without either (a reseed that leaves the folds as they were).
pub(super) async fn catalog_epoch(db: &DatabaseConnection, game: &str) -> Result<String, AppError> {
    type Raw = (
        String,
        String,
        Option<String>,
        Option<chrono::DateTime<chrono::Utc>>,
    );
    let rows: Vec<Raw> = IngestState::find()
        .select_only()
        .column(ingest_state::Column::Dataset)
        .column(ingest_state::Column::Status)
        .column(ingest_state::Column::SourceUpdatedAt)
        .column(ingest_state::Column::FinishedAt)
        .filter(ingest_state::Column::Game.eq(game))
        .filter(
            ingest_state::Column::Dataset
                .is_in([crate::scryfall::DATASET, crate::scryfall::DATASET_ART_TAGS]),
        )
        .order_by_asc(ingest_state::Column::Dataset)
        .into_tuple()
        .all(db)
        .await?;
    let mut epoch = rows
        .into_iter()
        .map(|(dataset, status, version, finished)| {
            format!(
                "{dataset}:{status}:{}:{}",
                version.unwrap_or_default(),
                finished.map(|f| f.to_rfc3339()).unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join("|");
    epoch.push_str(&fold_fingerprint(db, game).await?);
    Ok(epoch)
}

/// The game's foil-★ folds as a short key: how many rows are folded, and the sums of their ids
/// and of the bases they fold onto — any fold added, cleared or re-pointed moves it (barring a
/// change that keeps all three, which the TTL bounds). Read over `m..076`'s partial index on
/// `folded_onto_id IS NOT NULL` (the same probe `foil_variants::folded_counts` makes): the
/// ~500 folded rows, never the ~99.5% that fold nothing.
async fn fold_fingerprint(db: &DatabaseConnection, game: &str) -> Result<String, AppError> {
    let row: Option<(i64, Option<i64>, Option<i64>)> = Card::find()
        .select_only()
        .column_as(card::Column::Id.count(), "folded")
        .column_as(Expr::col(card::Column::Id).sum(), "id_sum")
        .column_as(Expr::col(card::Column::FoldedOntoId).sum(), "onto_sum")
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::FoldedOntoId.is_not_null())
        .into_tuple()
        .one(db)
        .await?;
    let (count, ids, onto) = row.unwrap_or((0, None, None));
    Ok(format!(
        "|folds:{count}:{}:{}",
        ids.unwrap_or_default(),
        onto.unwrap_or_default()
    ))
}

/// Each of `game`'s sets' release date, by code — the fallback for an undated printing.
async fn set_release_dates(
    db: &DatabaseConnection,
    game: &str,
) -> Result<HashMap<String, NaiveDate>, AppError> {
    let rows: Vec<(String, Option<String>)> = CardSet::find()
        .select_only()
        .column(card_set::Column::Code)
        .column(card_set::Column::ReleasedAt)
        .filter(card_set::Column::Game.eq(game))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(code, released)| Some((code, parse_date(released.as_deref())?)))
        .collect())
}

/// Fold every listed printing of `game` into a [`Catalog`].
pub(super) async fn load_catalog(db: &DatabaseConnection, game: &str) -> Result<Catalog, AppError> {
    type Raw = (
        i32,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
    );
    let set_dates = set_release_dates(db, game).await?;
    let mut catalog = Catalog::default();
    let mut after = i32::MIN;
    loop {
        let page: Vec<Raw> = catalog_cards(game)
            .select_only()
            .column(card::Column::Id)
            .column(card::Column::Name)
            .column(card::Column::Artist)
            .column(card::Column::ArtistIds)
            .column(card::Column::IllustrationId)
            .column(card::Column::ReleasedAt)
            .column(card::Column::SetCode)
            .column(card::Column::Layout)
            .filter(card::Column::Id.gt(after))
            .order_by_asc(card::Column::Id)
            .limit(PAGE)
            .into_tuple()
            .all(db)
            .await?;
        let full = page.len() as u64 == PAGE;
        if let Some(last) = page.last() {
            after = last.0;
        }
        for (id, name, artist, artist_ids, illustration, released, set_code, layout) in &page {
            catalog.push(Printing {
                id: *id,
                name,
                artist: artist.as_deref(),
                artist_ids: artist_id_count(artist_ids.as_deref()),
                illustration: illustration.as_deref().filter(|i| !i.is_empty()),
                released: parse_date(released.as_deref())
                    .or_else(|| set_dates.get(set_code).copied()),
                layout: layout.as_deref(),
            });
        }
        if !full {
            break;
        }
    }
    Ok(catalog)
}

/// The game's art tags and the listed artworks carrying each, or `None` when the art-tag data
/// isn't loaded (no tag metadata for the game).
pub(super) async fn load_tags(
    db: &DatabaseConnection,
    game: &str,
    catalog: &Catalog,
) -> Result<Option<Vec<TagMembers>>, AppError> {
    let meta: Vec<(String, String, i32)> = ArtTag::find()
        .select_only()
        .column(art_tag::Column::Slug)
        .column(art_tag::Column::Label)
        .column(art_tag::Column::TaggingsCount)
        .filter(art_tag::Column::Game.eq(game))
        .into_tuple()
        .all(db)
        .await?;
    if meta.is_empty() {
        return Ok(None);
    }
    let mut tags: Vec<TagMembers> = Vec::with_capacity(meta.len());
    let mut by_slug: HashMap<String, usize> = HashMap::with_capacity(meta.len());
    for (slug, label, ingest_count) in meta {
        by_slug.insert(slug.clone(), tags.len());
        tags.push(TagMembers {
            slug,
            label,
            ingest_count,
            artworks: Vec::new(),
        });
    }

    let mut after: Option<(String, String)> = None;
    loop {
        let mut query = CardArtTag::find()
            .select_only()
            .column(card_art_tag::Column::TagSlug)
            .column(card_art_tag::Column::IllustrationId)
            .filter(card_art_tag::Column::Game.eq(game));
        if let Some((slug, illustration)) = &after {
            // `(tag_slug, illustration_id) > (?, ?)` — a row-value comparison both backends
            // answer as one range of the unique `(game, tag_slug, illustration_id)` index.
            query = query.filter(
                Expr::tuple([
                    Expr::col(card_art_tag::Column::TagSlug).into(),
                    Expr::col(card_art_tag::Column::IllustrationId).into(),
                ])
                .binary(
                    BinOper::GreaterThan,
                    Expr::tuple([Expr::value(slug.clone()), Expr::value(illustration.clone())]),
                ),
            );
        }
        let page: Vec<(String, String)> = query
            .order_by_asc(card_art_tag::Column::TagSlug)
            .order_by_asc(card_art_tag::Column::IllustrationId)
            .limit(PAGE)
            .into_tuple()
            .all(db)
            .await?;
        let full = page.len() as u64 == PAGE;
        for (slug, illustration) in &page {
            let Some(&artwork) = catalog.artwork_index.get(illustration) else {
                continue;
            };
            let tag = match by_slug.get(slug) {
                Some(&tag) => tag,
                // A mapping row whose metadata row is missing: list it under its slug.
                None => {
                    by_slug.insert(slug.clone(), tags.len());
                    tags.push(TagMembers {
                        slug: slug.clone(),
                        label: slug.clone(),
                        ingest_count: 0,
                        artworks: Vec::new(),
                    });
                    tags.len() - 1
                }
            };
            tags[tag].artworks.push(artwork);
        }
        after = page.into_iter().last();
        if !full {
            break;
        }
    }
    for tag in &mut tags {
        tag.artworks.sort_unstable();
        tag.artworks.dedup();
        tag.artworks.shrink_to_fit();
    }
    Ok(Some(tags))
}

/// The card payloads of the shown artworks' representative printings, by internal id. A
/// printing gone since the fold is simply absent (its artwork is then shown as `null`).
pub(super) async fn hydrate(
    db: &DatabaseConnection,
    game: &str,
    ids: Vec<i32>,
) -> Result<HashMap<i32, CardResponse>, AppError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(Card::find()
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .map(|model| (model.id, CardResponse::from(model)))
        .collect())
}
