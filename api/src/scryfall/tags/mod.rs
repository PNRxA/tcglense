//! Streaming import of Scryfall's Tagger bulk files — `art_tags` (issue #140) and
//! `oracle_tags` (issue #760) — into each kind's metadata + mapping tables.
//!
//! Tagger tags are community labels: **art tags** describe what a card's artwork depicts
//! (the `art:` / `arttag:` / `atag:` search filters) and key on `illustration_id` (the
//! artwork identity shared by reprints of the same painting); **oracle tags** describe
//! what a card does (`otag:` / `oracletag:` / `function:`) and key on `oracle_id` (the
//! gameplay identity every printing shares). Both are stored on `cards`, and both kinds run
//! the one engine here, parameterised by [`TagKind`] ([`kind`]): like the rulings file, a
//! bulk file carries one tag object per line, so it streams line-by-line ([`parse`]); we
//! keep only taggings whose target belongs to a card we actually store, expand the tag
//! hierarchy at ingest ([`expand`]) so a parent tag like `animal` / `removal` matches its
//! descendants' targets without a query-time tree walk, then swap both tables in one
//! transaction so a refresh is atomic ([`store`]). Version-gated via the kind's own
//! `ingest_state (mtg, <dataset>)` row on the bulk file's `updated_at` **combined with**
//! the card dataset's imported version (the mapping derives from both inputs), so an
//! unchanged pair is skipped on the next tick and a card re-import rebuilds the mapping.
//!
//! Known limitation (art tags): `cards.illustration_id` is the catalog's *flattened*
//! artwork id (the first face carrying one — see `map::map_card`), so a tagging that
//! applies only to a non-first face's artwork (e.g. a transform card's back face) is
//! dropped here and `art:` won't match that card. Fixing that means per-face artwork
//! identity on `cards` (it equally affects `unique:art` grouping) — deferred with that
//! work.
//!
//! Oracle tags need no such caveat: `cards.oracle_id` falls back to the first face's when
//! Scryfall leaves the top-level id out (every `reversible_card` printing), so a reversible
//! printing carries its card's tags like any other printing (see `map::map_card`).

mod expand;
mod kind;
mod parse;
mod store;
mod walk;

use std::collections::HashSet;

use chrono::Utc;
use reqwest::Client;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QuerySelect};

use super::client;
use super::client::BulkCatalog;
use super::ingest::IngestError;
use super::{DATASET, GAME};
use crate::catalog::ingest_state::{self, StateFields};
use crate::datasets::SyncSource;
use crate::entities::card;
use crate::entities::prelude::Card;

pub(crate) use kind::{ArtTags, OracleTags, TagKind, TagMeta};
pub(crate) use walk::walk_by_tag;

/// Refresh MTG `K` tags from Scryfall, recording status in `ingest_state`.
///
/// `catalog` is the tick's shared bulk-data catalog (see [`BulkCatalog`]); this reads
/// its own dataset entry out of it rather than fetching the document itself.
///
/// On error the `(mtg, <dataset>)` state row is best-effort marked `"error"` so the next
/// boot retries, and the error is returned for logging by the caller.
pub async fn refresh<K: TagKind>(
    db: &DatabaseConnection,
    client: &Client,
    source: &SyncSource,
    catalog: &BulkCatalog,
) -> Result<(), IngestError> {
    match refresh_inner::<K>(db, client, source, catalog).await {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = ingest_state::mark_error(db, GAME, K::DATASET, &err.public_detail()).await;
            Err(err)
        }
    }
}

async fn refresh_inner<K: TagKind>(
    db: &DatabaseConnection,
    client: &Client,
    source: &SyncSource,
    catalog: &BulkCatalog,
) -> Result<(), IngestError> {
    let dataset = K::DATASET;
    let entry = catalog.entry(dataset)?;

    // The mapping derives from BOTH inputs — the tag file *and* the card catalog's join
    // ids it's scoped to — so the version gate folds the card dataset's imported version
    // into its value: a card re-import (new sets → new artworks/cards) rebuilds the
    // mapping even when the tag file itself is unchanged.
    let cards_version = ingest_state::load(db, GAME, DATASET)
        .await?
        .and_then(|s| s.source_updated_at)
        .unwrap_or_default();
    let source_version = format!("{} (cards {cards_version})", entry.updated_at);

    // Skip if we already imported this exact input pair.
    if let Some(state) = ingest_state::load(db, GAME, dataset).await?
        && state.status == "complete"
        && state.source_updated_at.as_deref() == Some(source_version.as_str())
    {
        tracing::info!(updated_at = %entry.updated_at, "scryfall {dataset} already up to date");
        return Ok(());
    }

    // Taggings key on the kind's join id; keep only those for targets we actually store,
    // so the table stays scoped to the (paper) catalog — same posture as rulings. No
    // stored targets (fresh DB, or the card import failed this tick) means building now
    // would swap in empty tables and stamp them complete — defer instead, leaving the
    // previous state so the next tick retries once cards exist.
    let known = known_targets::<K>(db).await?;
    if known.is_empty() {
        tracing::info!(
            "no stored {}s yet; deferring scryfall {dataset} import",
            K::TARGET
        );
        return Ok(());
    }

    let started = Utc::now();
    tracing::info!(
        updated_at = %entry.updated_at,
        download_mb = entry.transfer_size().unwrap_or(0) / 1_000_000,
        "importing scryfall {dataset}"
    );
    ingest_state::put(
        db,
        StateFields {
            game: GAME,
            dataset,
            status: "running",
            source_updated_at: Some(&source_version),
            detail: &format!("importing {}s", K::NOUN),
            sets_imported: 0,
            cards_imported: 0,
            started_at: started,
            finished_at: None,
        },
    )
    .await?;

    // In mirror mode the file streams from the mirror; upstream mode follows the location
    // the catalog entry advertises.
    let download_url = client::file_url(source, dataset, entry)?;
    let inputs = parse::collect_tags::<K>(client, &download_url).await?;
    let expanded = expand::expand(inputs, &known);

    // A run that fetched everything but matched nothing — while we DO hold targets
    // (guaranteed by the empty-`known` deferral above) — means the download was bad
    // (empty/garbage body, or a format drift). Fail it — before touching the tables —
    // rather than wiping good tags and version-locking the empty state.
    if expanded.rows == 0 {
        return Err(IngestError::Other(format!(
            "{} import produced 0 rows despite stored {}s; treating as failure to retry",
            K::NOUN,
            K::TARGET
        )));
    }

    let tag_count = expanded.tags.len() as i32;
    let row_count = expanded.rows as i32;
    store::replace_tags::<K>(db, expanded).await?;

    ingest_state::put(
        db,
        StateFields {
            game: GAME,
            dataset,
            status: "complete",
            source_updated_at: Some(&source_version),
            detail: &format!(
                "imported {tag_count} {}s ({row_count} {} mappings)",
                K::NOUN,
                K::TARGET
            ),
            sets_imported: tag_count,
            cards_imported: row_count,
            started_at: started,
            finished_at: Some(Utc::now()),
        },
    )
    .await?;
    tracing::info!(
        tags = tag_count,
        mappings = row_count,
        "scryfall {dataset} import complete"
    );
    Ok(())
}

/// The game's distinct, non-null card join ids for `K` (`illustration_id` / `oracle_id`),
/// for scoping taggings to stored targets.
async fn known_targets<K: TagKind>(
    db: &DatabaseConnection,
) -> Result<HashSet<String>, IngestError> {
    let column = K::card_column();
    let ids = Card::find()
        .select_only()
        .column(column)
        .filter(card::Column::Game.eq(GAME))
        .filter(column.is_not_null())
        .distinct()
        .into_tuple::<Option<String>>()
        .all(db)
        .await?
        .into_iter()
        .flatten()
        .collect();
    Ok(ids)
}

/// Run the real expand + swap path ([`store::replace_tags`], post-swap `VACUUM` included) on
/// a hand-built tag set — `(slug, directly tagged targets)`, no hierarchy, every target
/// treated as stored — for the Postgres integration test. Returns the mapping rows written.
#[cfg(test)]
pub(crate) async fn replace_for_test<K: TagKind>(
    db: &DatabaseConnection,
    tags: &[(&str, &[&str])],
) -> Result<usize, IngestError> {
    let inputs: Vec<expand::TagInput> = tags
        .iter()
        .map(|(slug, targets)| expand::TagInput {
            scryfall_id: format!("tag-{slug}"),
            slug: (*slug).to_string(),
            label: (*slug).to_string(),
            description: None,
            child_ids: Vec::new(),
            taggings: targets.iter().map(|t| (*t).to_string()).collect(),
        })
        .collect();
    let known: HashSet<String> = tags
        .iter()
        .flat_map(|(_, targets)| targets.iter().map(|t| (*t).to_string()))
        .collect();
    let expanded = expand::expand(inputs, &known);
    let rows = expanded.rows;
    store::replace_tags::<K>(db, expanded).await?;
    Ok(rows)
}
