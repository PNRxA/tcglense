//! Reading a whole game's tag mapping **one tag at a time** — the catalog statistics' walk
//! (the almanac's function tags, the artist stats' art tags), written once over the kind.
//!
//! The mapping is hundreds of thousands to a million `(tag_slug, target)` rows. Read row by
//! row, nearly all of the time is the driver's per-row overhead (and two owned strings per
//! row), not the index walk; so each statement asks for one row **per tag**: `tag_slug`, its
//! targets joined by [`SEPARATOR`] (`Dialect::string_agg_function`), and their count —
//! `… WHERE game = ? [AND tag_slug > ?] GROUP BY tag_slug ORDER BY tag_slug LIMIT n`. Both
//! backends answer that as one range of the `(game, tag_slug, target)` index with a
//! streaming aggregate (no sort, no temp table), so a page is [`TAGS_PER_PAGE`] tags and
//! keyset-paging on the slug never re-walks a range.
//!
//! **Exactly the rows, never a reparse guess:** a group whose joined value doesn't split
//! into exactly its counted rows (a target holding the separator) is re-read row by row
//! along the same index, so a consumer always receives each tag's stored targets — in no
//! particular order (the aggregate's order is unspecified), which every consumer folds
//! order-free.

use sea_orm::sea_query::{Alias, Expr, Func, SimpleExpr};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect,
};

use super::kind::TagKind;
use crate::db::Dialect;

/// The ASCII unit separator: never part of a slug-keyed id (and checked, see the module docs).
const SEPARATOR: &str = "\u{1f}";

/// Tags per page. A page holds these tags' joined targets — bounded by the tags' sizes (the
/// largest art tag is a few tens of thousands of artworks, ~36 bytes each), a few MB at most.
const TAGS_PER_PAGE: u64 = 250;

/// Rows per page of the row-by-row fallback.
const FALLBACK_PAGE: u64 = 20_000;

/// Walk every `(tag_slug, targets)` of `game`'s `K` mapping in slug order, calling `each`
/// once per tag with all of its stored targets (unordered). A tag with no rows never appears.
pub(crate) async fn walk_by_tag<K: TagKind>(
    db: &DatabaseConnection,
    game: &str,
    mut each: impl FnMut(&str, &[&str]),
) -> Result<(), DbErr> {
    let cols = K::mapping_columns();
    let dialect = Dialect::from_backend(db.get_database_backend());
    let joined: SimpleExpr = Func::cust(Alias::new(dialect.string_agg_function()))
        .arg(Expr::col(cols.target))
        .arg(Expr::val(SEPARATOR))
        .into();
    let mut after: Option<String> = None;
    loop {
        let mut query = K::Mapping::find()
            .select_only()
            .column(cols.tag_slug)
            .column_as(joined.clone(), "targets")
            .column_as(cols.target.count(), "rows")
            .filter(cols.game.eq(game));
        if let Some(slug) = &after {
            query = query.filter(cols.tag_slug.gt(slug.as_str()));
        }
        let page: Vec<(String, String, i64)> = query
            .group_by(cols.tag_slug)
            .order_by_asc(cols.tag_slug)
            .limit(TAGS_PER_PAGE)
            .into_tuple()
            .all(db)
            .await?;
        let full = page.len() as u64 == TAGS_PER_PAGE;
        for (slug, joined, rows) in &page {
            let targets: Vec<&str> = joined.split(SEPARATOR).collect();
            if i64::try_from(targets.len()) == Ok(*rows) {
                each(slug, &targets);
            } else {
                let owned = tag_targets::<K>(db, game, slug).await?;
                let targets: Vec<&str> = owned.iter().map(String::as_str).collect();
                each(slug, &targets);
            }
        }
        after = page.into_iter().next_back().map(|(slug, _, _)| slug);
        if !full {
            break;
        }
    }
    Ok(())
}

/// One tag's targets row by row, keyset-paged along the `(game, tag_slug, target)` index —
/// the fallback for a group whose joined value doesn't split cleanly.
async fn tag_targets<K: TagKind>(
    db: &DatabaseConnection,
    game: &str,
    slug: &str,
) -> Result<Vec<String>, DbErr> {
    let cols = K::mapping_columns();
    let mut out: Vec<String> = Vec::new();
    loop {
        let mut query = K::Mapping::find()
            .select_only()
            .column(cols.target)
            .filter(cols.game.eq(game))
            .filter(cols.tag_slug.eq(slug));
        if let Some(last) = out.last() {
            query = query.filter(cols.target.gt(last.as_str()));
        }
        let page: Vec<String> = query
            .order_by_asc(cols.target)
            .limit(FALLBACK_PAGE)
            .into_tuple()
            .all(db)
            .await?;
        let full = page.len() as u64 == FALLBACK_PAGE;
        out.extend(page);
        if !full {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::kind::{ArtTags, OracleTags};
    use super::*;
    use crate::test_support::migrated_memory_db;

    /// The row-at-a-time read the walk replaced, kept as its reference: every mapping row of
    /// `game`, grouped by slug, each tag's targets sorted.
    async fn by_rows<K: TagKind>(
        db: &DatabaseConnection,
        game: &str,
    ) -> BTreeMap<String, Vec<String>> {
        let cols = K::mapping_columns();
        let rows: Vec<(String, String)> = K::Mapping::find()
            .select_only()
            .column(cols.tag_slug)
            .column(cols.target)
            .filter(cols.game.eq(game))
            .into_tuple()
            .all(db)
            .await
            .unwrap();
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (slug, target) in rows {
            out.entry(slug).or_default().push(target);
        }
        out.values_mut().for_each(|targets| targets.sort());
        out
    }

    async fn walk_all<K: TagKind>(
        db: &DatabaseConnection,
        game: &str,
    ) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
        let mut order = Vec::new();
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        walk_by_tag::<K>(db, game, |slug, targets| {
            order.push(slug.to_string());
            let mut targets: Vec<String> = targets.iter().map(|t| (*t).to_string()).collect();
            targets.sort();
            assert!(
                out.insert(slug.to_string(), targets).is_none(),
                "one call per tag"
            );
        })
        .await
        .unwrap();
        (order, out)
    }

    async fn insert<K: TagKind>(db: &DatabaseConnection, rows: Vec<(String, String, String)>) {
        for chunk in rows.chunks(1000) {
            K::Mapping::insert_many(
                chunk.iter().map(|(game, slug, target)| {
                    K::mapping_model(game, slug.clone(), target.clone())
                }),
            )
            .exec(db)
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn the_walk_hands_each_tag_exactly_its_stored_rows_in_slug_order() {
        let db = migrated_memory_db().await;
        let mut rows = Vec::new();
        // More tags than a page, with a few to a few hundred targets each.
        for tag in 0..(TAGS_PER_PAGE as usize * 2 + 17) {
            for target in 0..(tag % 7 + (tag % 50 == 0) as usize * 300) {
                rows.push((
                    "mtg".to_string(),
                    format!("tag-{tag:04}"),
                    format!("{target:08x}-oracle"),
                ));
            }
        }
        // A target holding the separator (re-read row by row), and an empty one.
        rows.push(("mtg".into(), "odd".into(), format!("a{SEPARATOR}b")));
        rows.push(("mtg".into(), "odd".into(), "c".into()));
        rows.push(("mtg".into(), "blank".into(), String::new()));
        rows.push(("mtg".into(), "blank".into(), "x".into()));
        // Another game's rows never appear.
        rows.push(("other".into(), "tag-0001".into(), "elsewhere".into()));
        insert::<OracleTags>(&db, rows).await;

        let (order, walked) = walk_all::<OracleTags>(&db, "mtg").await;
        let expected = by_rows::<OracleTags>(&db, "mtg").await;
        assert_eq!(walked, expected);
        assert_eq!(
            walked["odd"],
            vec![format!("a{SEPARATOR}b"), "c".to_string()]
        );
        assert_eq!(walked["blank"], vec![String::new(), "x".to_string()]);
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted, "slug order");

        // The art kind rides the same walk; an empty mapping walks nothing.
        let (order, walked) = walk_all::<ArtTags>(&db, "mtg").await;
        assert!(order.is_empty() && walked.is_empty());
        insert::<ArtTags>(
            &db,
            vec![
                ("mtg".into(), "dragon".into(), "ill-2".into()),
                ("mtg".into(), "dragon".into(), "ill-1".into()),
                ("mtg".into(), "animal".into(), "ill-1".into()),
            ],
        )
        .await;
        assert_eq!(
            walk_all::<ArtTags>(&db, "mtg").await.1,
            by_rows::<ArtTags>(&db, "mtg").await
        );
    }
}
