//! The one way a card listing reads a page: **count without the sort, fetch ids before
//! rows**. Every plain `Select<card::Entity>` listing — the all-cards grid, a set's grid,
//! the card preview and the MCP `search_cards` filter mode — hands its fully built
//! (filtered, folded, sorted) query here instead of SeaORM's paginator.
//!
//! Why not `query.paginate(..)`: its `num_items()` wraps the whole select — all ~70 columns
//! *and the ORDER BY* — in `SELECT COUNT(*) FROM (…)`. Postgres cannot pull up a subquery
//! that carries an ORDER BY, so the unfiltered listing's count walked `idx_cards_game_name`
//! in order, one random heap page per row (111k buffer touches, measured on the real
//! catalog, against a 23.7k-page heap). And `fetch_page` sorts full-width rows (≈1.6 KB
//! each), which the planner costs so badly it walks the name index + heap filter on deep
//! pages instead of a narrow sort. So:
//!
//! - **The count** ([`count_select`]) is the same query cut down to `cards.id` with its
//!   ORDER BY cleared, still wrapped as `SELECT COUNT(*) FROM (…)`. The wrapper is
//!   load-bearing on SQLite, where a `unique:` fold is a `GROUP BY` on the outer query
//!   (`catalog::fold_unique_by`): the subquery count counts groups, not printings. On
//!   Postgres the sort-free subquery is pulled up into a plain count the covering
//!   `idx_cards_listing` (`m..089`) can answer index-only.
//! - **The page** ([`page_ids`]) is the query cut down to `cards.id` — same filter, same
//!   fold, same ORDER BY (every [`super::apply_card_sort`] order ends on the id, so it is
//!   total) — with the LIMIT/OFFSET; the rows are then read by primary key
//!   ([`rows_by_id`]) and put back in the id order in Rust. Fetching by id also pins
//!   SQLite's fold: its bare-column `GROUP BY` picks an arbitrary representative per
//!   group, and the row returned is exactly the one whose id (and sort keys — SQLite takes
//!   every bare column from the same row) the page query picked.
//! - **Count and ids run concurrently** (`tokio::try_join!`): on Postgres two scans of the
//!   same table synchronise, so the pair costs about one pass of I/O. Each is a single
//!   statement on the shared pool — no connection is held across the join — so SQLite's
//!   one-connection pool simply serialises them.
//!
//! The SQL a listing *means* is unchanged — the `.txt` export still streams the very
//! `Select` its grid pages through (`handlers::catalog::export`), and a page is the same
//! rows in the same order the paginator returned.

use std::collections::HashMap;

use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, QuerySelect,
    QueryTrait, Select,
};

use crate::entities::card;
use crate::error::AppError;

/// `query` as its row count: only `cards.id`, no ORDER BY. Count it with
/// [`PaginatorTrait::count`], which keeps the `COUNT(*) FROM (…)` wrapper a grouped
/// (SQLite `unique:`) query needs.
pub(crate) fn count_select(query: Select<card::Entity>) -> Select<card::Entity> {
    let mut count = query.select_only().column(card::Column::Id);
    QueryTrait::query(&mut count).clear_order_by();
    count
}

/// `query` cut down to the ids of its rows `offset..offset + limit`, in the query's own
/// order.
pub(crate) fn id_select(
    query: Select<card::Entity>,
    offset: u64,
    limit: u64,
) -> Select<card::Entity> {
    query
        .select_only()
        .column(card::Column::Id)
        .offset(offset)
        .limit(limit)
}

/// The ids of `query`'s rows `offset..offset + limit`, in order.
async fn page_ids<C: ConnectionTrait>(
    db: &C,
    query: Select<card::Entity>,
    offset: u64,
    limit: u64,
) -> Result<Vec<i32>, AppError> {
    Ok(id_select(query, offset, limit)
        .into_tuple::<i32>()
        .all(db)
        .await?)
}

/// The full rows for `ids`, in `ids`' order. A row deleted between the id read and this
/// one (a catalog rebuild racing the request) is simply absent.
async fn rows_by_id<C: ConnectionTrait>(db: &C, ids: &[i32]) -> Result<Vec<card::Model>, AppError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut by_id: HashMap<i32, card::Model> = card::Entity::find()
        .filter(card::Column::Id.is_in(ids.iter().copied()))
        .all(db)
        .await?
        .into_iter()
        .map(|row| (row.id, row))
        .collect();
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

/// Rows `offset..offset + limit` of `query`, ids first then rows — for the readers that
/// show a slice without a total (the card preview, the MCP filter mode's over-fetch).
pub(crate) async fn fetch_card_rows<C: ConnectionTrait>(
    db: &C,
    query: Select<card::Entity>,
    offset: u64,
    limit: u64,
) -> Result<Vec<card::Model>, AppError> {
    let ids = page_ids(db, query, offset, limit).await?;
    rows_by_id(db, &ids).await
}

/// One page (1-based `page`, `page_size` rows) of `query` plus the total it matches —
/// the paginator's `fetch_page(page - 1)` + `num_items()`, through the narrow count and
/// the id-first fetch. A page past the end is an empty `Vec` with the true total, exactly
/// as before; `page` is already clamped to `MAX_PAGE` by `resolve_page`, so the offset
/// multiply cannot overflow (saturating regardless).
pub(crate) async fn fetch_card_page<C: ConnectionTrait>(
    db: &C,
    query: Select<card::Entity>,
    page: u64,
    page_size: u64,
) -> Result<(Vec<card::Model>, u64), AppError> {
    let offset = page.saturating_sub(1).saturating_mul(page_size);
    let count = count_select(query.clone());
    let (total, ids) = tokio::try_join!(
        async { Ok::<u64, AppError>(count.count(db).await?) },
        page_ids(db, query, offset, page_size),
    )?;
    let rows = rows_by_id(db, &ids).await?;
    Ok((rows, total))
}

#[cfg(test)]
mod tests {
    use sea_orm::{ColumnTrait, DatabaseBackend, EntityTrait, QueryFilter, QueryTrait};

    use super::*;
    use crate::db::Dialect;
    use crate::handlers::shared::{SortDir, SortField, apply_card_sort};

    /// The count is the narrow, sort-free form on both backends — never the listing's ORDER
    /// BY or its full column list; the id page keeps the order and selects nothing else. The
    /// `unique:` fold forms and the row-for-row equivalence with the paginator are pinned in
    /// `handlers::catalog::card_page_tests`.
    #[test]
    fn count_drops_the_sort_and_the_wide_select() {
        for (dialect, backend) in [
            (Dialect::Sqlite, DatabaseBackend::Sqlite),
            (Dialect::Postgres, DatabaseBackend::Postgres),
        ] {
            let listing = |sort| {
                apply_card_sort(
                    card::Entity::find().filter(card::Column::Game.eq("mtg")),
                    sort,
                    SortDir::Desc,
                    false,
                    dialect,
                )
            };
            let sql = count_select(listing(SortField::Price))
                .build(backend)
                .to_string();
            assert!(!sql.contains("ORDER BY"), "{sql}");
            assert!(
                sql.starts_with(r#"SELECT "cards"."id" FROM "cards" WHERE"#),
                "{sql}"
            );

            let sql = id_select(listing(SortField::Name), 60, 60)
                .build(backend)
                .to_string();
            assert!(
                sql.starts_with(r#"SELECT "cards"."id" FROM "cards" WHERE"#),
                "{sql}"
            );
            assert!(sql.contains("ORDER BY"), "{sql}");
            assert!(sql.ends_with("LIMIT 60 OFFSET 60"), "{sql}");
        }
    }
}
