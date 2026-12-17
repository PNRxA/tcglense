//! The atomic swap of one tag kind's two tables.

use chrono::Utc;
use sea_orm::{
    ColumnTrait, DatabaseConnection, EntityName, EntityTrait, QueryFilter, TransactionTrait,
};

use super::super::GAME;
use super::super::ingest::IngestError;
use super::expand::Expanded;
use super::kind::{TagKind, TagMeta};

/// Rows per metadata insert batch: 7 bound columns, so 1000 × 7 = 7k parameters —
/// comfortably under SQLite's 32 766-parameter limit.
const TAG_BATCH: usize = 1000;
/// Rows per mapping insert batch: 3 bound columns, so 4000 × 3 = 12k parameters. The
/// mapping table is the big one (~1M rows for art tags), so batches run larger to cut
/// round trips.
const MAPPING_BATCH: usize = 4000;

/// Swap the whole game's `K` tags atomically: delete every row of both tables +
/// re-insert the fresh set in one transaction, so a concurrent reader sees either the
/// old tag set or the new one, never a half-rebuilt one (same contract as rulings; there
/// is no natural per-row id to upsert on once the hierarchy is expanded). The network
/// download already finished, so the transaction is DB-only.
///
/// After the commit both tables get a `VACUUM (ANALYZE)` (Postgres only, a failure only
/// logged — [`crate::catalog::vacuum_analyze`]): the swap leaves the *entire* previous set as
/// dead tuples and every page's all-visible bit clear, and autovacuum's one pass typically
/// lands while the load is still in flight (an unchanged daily re-import is skipped, so it
/// never reaches the 20% trigger again). Measured on a fresh real-catalog Postgres 16 sync:
/// 0 of 5,113 `card_oracle_tags` pages and 4,385 of 11,254 `card_art_tags` pages all-visible,
/// so every index-only scan (the `otag:`/`art:` leaves, the tag browse, the almanac's and the
/// artist stats' whole-table walks) paid one heap fetch per row. Runs only here — i.e. only
/// on a pass that actually swapped rows, never on a version-gated skip.
pub(super) async fn replace_tags<K: TagKind>(
    db: &DatabaseConnection,
    expanded: Expanded,
) -> Result<(), IngestError> {
    let now = Utc::now();
    let tag_cols = K::tag_columns();
    let mapping_cols = K::mapping_columns();
    let txn = db.begin().await?;
    // The post-swap VACUUM below needs the commit flushed (see the helper).
    crate::catalog::commit_swap_synchronously(&txn).await?;
    K::Mapping::delete_many()
        .filter(mapping_cols.game.eq(GAME))
        .exec(&txn)
        .await?;
    K::Tag::delete_many()
        .filter(tag_cols.game.eq(GAME))
        .exec(&txn)
        .await?;

    let Expanded { targets, tags, .. } = expanded;

    // Tag metadata first (small). Built fully up front, then inserted from an owned
    // iterator — no borrowing iterator/closure is held across an await, which trips
    // the compiler's Send inference inside the spawned sync task.
    let tag_models: Vec<<K::Tag as EntityTrait>::ActiveModel> = tags
        .iter()
        .map(|t| {
            K::tag_model(
                GAME,
                TagMeta {
                    scryfall_id: &t.scryfall_id,
                    slug: &t.slug,
                    label: &t.label,
                    description: t.description.as_deref(),
                    count: t.targets.len() as i32,
                },
                now,
            )
        })
        .collect();
    let mut tag_iter = tag_models.into_iter();
    loop {
        let chunk: Vec<<K::Tag as EntityTrait>::ActiveModel> =
            tag_iter.by_ref().take(TAG_BATCH).collect();
        if chunk.is_empty() {
            break;
        }
        K::Tag::insert_many(chunk)
            .exec_without_returning(&txn)
            .await?;
    }

    // The mapping rows are materialized one batch at a time, so the peak footprint stays
    // at the interner + one batch of ActiveModels (not a million owned rows).
    let mut batch: Vec<<K::Mapping as EntityTrait>::ActiveModel> =
        Vec::with_capacity(MAPPING_BATCH);
    for tag in tags {
        for &target in &tag.targets {
            batch.push(K::mapping_model(
                GAME,
                tag.slug.clone(),
                targets[target as usize].clone(),
            ));
            if batch.len() >= MAPPING_BATCH {
                K::Mapping::insert_many(std::mem::take(&mut batch))
                    .exec_without_returning(&txn)
                    .await?;
            }
        }
    }
    if !batch.is_empty() {
        K::Mapping::insert_many(batch)
            .exec_without_returning(&txn)
            .await?;
    }

    txn.commit().await?;

    let (mapping, tag) = (K::Mapping::default(), K::Tag::default());
    crate::catalog::vacuum_analyze(
        db,
        &[mapping.table_name(), tag.table_name()],
        "refreshed tag-table stats + visibility map after the swap",
        "post-swap VACUUM (ANALYZE) of a tag table failed",
    )
    .await;
    Ok(())
}
