use sea_orm::DatabaseBackend;
use sea_orm_migration::prelude::*;

/// `idx_cards_listing` — the card listings' **projection index**: keyed on the default
/// listing order `(game, name, set_code, collector_number_int, id)`, partial on
/// `folded_onto_id IS NULL` (the predicate every grid carries, `catalog::catalog_cards`),
/// and on Postgres `INCLUDE`-ing the columns the listing's filters, sorts and `unique:`
/// folds read most that are not rewritten wholesale every day (never a price), so the listing's count and its id-only page query
/// (`handlers::shared::card_page`) are index-only scans instead of passes over the wide
/// `cards` heap.
///
/// **Measured** on a local Postgres 16 with the real catalog (110,614 listed cards; the
/// `cards` heap is 185 MB / 23.7k pages, ≈1.6 KB a row), counting shared-buffer touches with
/// `auto_explain` (prod is I/O-bound, so its latency tracks them: unfiltered page 1 ≈ 2.9 s,
/// deep pages 8–10 s, `t:creature` deep 17–19 s, `id:esper` 6–9 s on every page):
/// - SeaORM's `num_items()` counted `SELECT COUNT(*) FROM (<all columns> … ORDER BY name, …)`;
///   the ORDER BY blocks the subquery pull-up, so the unfiltered count walked
///   `idx_cards_game_name` in order with a heap visit per row: **111k** touches. The seam now
///   counts the sort-free id-only form; with this index that is index-only.
/// - Every non-trigram filter (`c:r`, `id:esper`, `cmc:3`, `r:mythic`, any non-name sort) was a
///   full heap scan **twice** (count + page): ~47k touches a request. Over this index each pass
///   is ~4.3k.
/// - The unfiltered default-order deep page walked the name index + heap (48.5k) — now an
///   index-only walk of this index (~0.7k); `t:creature` at offset 38,000 went 82k → 22.8k
///   from the id-only page query alone.
///
/// **After** (same harness, 1,203 replayed listing requests, identical totals and bodies):
/// the unfiltered listing **23.7k → 4.5k** buffers on page 1 and **110k → 7.9k** deep; any
/// static-column sort (`number`, `cmc`, `rarity`, …) **47.4k → 8.9k** at any depth; broad
/// filters likewise (`t:creature` 112k → 8.3k, `id<=bant` 105k → 7.7k, `pow>=10` 164k →
/// 8.7k); a price sort 47.4k → 28.3k (its id query still reads the heap). Every request outside
/// the `prints`/`sets` leaves: 38.7M → 22.9M buffers in all, time-to-first-byte 213 s → 84 s.
/// The cost: a selective filter's page now pays a ~180-buffer primary-key lookup for its rows
/// (already cached by the id query). Left over: `sort=set` deep pages still walk
/// `idx_cards_game_set_code_collector_number_int` + heap (131k → 50k) — this index's key order
/// cannot serve that sort.
///
/// **The `INCLUDE` list is the set of columns the listing reads most that the daily sync does
/// not rewrite wholesale** — the search
/// compiler's common column leaves (colour, identity, mana value/cost, type line, P/T,
/// rarity, artist, language, layout, frame/border/watermark, finishes, promo types, produced
/// mana, `is:reprint`/`promo`/`fullart`/`reserved`), the sorts' keys (`released_at`, `cmc`,
/// `rarity`, `edhrec_rank`, `artist`, collector number) and both `unique:` fold keys
/// (`oracle_id`; `illustration_id`, which the `art:` leaf probes too). **It is full:**
/// Postgres caps an index at 32 columns, key and `INCLUDE` together (`INDEX_MAX_KEYS`), and
/// 5 + 27 is 32 — the migration failed with "cannot use more than 32 columns in an index"
/// when the rarer leaves' columns (`loyalty`, `defense`, `color_indicator`, the other `is:`
/// booleans) were listed too. Those leaves read the heap, as every leaf did before; a new
/// column here means trading one out (a drop-and-recreate migration).
///
/// **`illustration_id` is in, `security_stamp` out** — the one trade made so far, measured
/// before this migration shipped anywhere. Without `illustration_id`, `art:animal` read the
/// heap on both passes (a 23.8k-buffer seq scan each, ~47.8k a request — the baseline) and the
/// `unique:art` listings 71k–112k; with it, `art:animal`'s count is an index-only scan of this
/// index (23.8k → 5.0k) and `unique:art`'s two passes ~4.9k each, for 27 → 32 MB of index.
/// `stamp:` is the rarest filter on the list, so it is the one given up — it reads the heap,
/// as it did before this index. Deliberately **never a price column and never `updated_at`**:
/// prices are rewritten daily, and keeping those columns out of every index keeps their
/// updates HOT-eligible and this index stable (a price filter or sort still reads the heap —
/// once per pass now, not per sorted row). **`edhrec_rank` is the deliberate exception:** it
/// is provider data `scryfall::ingest::flush_cards` upserts on every sync tick (the
/// `upsert_changed_guard` counts a rank change as a change), and Scryfall re-ranks the pool
/// when EDHREC's data moves — so a row whose rank changed now takes a non-HOT update and a new
/// entry in this index (and every other `cards` index). Kept because `order:edhrec` is the MCP
/// `search_cards` default and a listing sort; a row whose rank did not move stays
/// HOT-eligible as before. And
/// no wide text (`oracle_text`, `legalities`, `flavor_text`, `card_faces`, image URLs) — those
/// leaves recheck the heap regardless (or ride the `m..027`/`m..078` trigram indexes), and
/// they would bloat the index past the heap pages it saves.
///
/// **Index-only depends on the visibility map.** `catalog::maintain_cards` already runs
/// `VACUUM (ANALYZE) cards` at the end of every sync tick, after its last `cards` writer, so
/// the price rewrites that clear all-visible bits are swept before the next read burst; no new
/// maintenance is needed. This index adds no column to the ingest upsert (it indexes existing
/// columns only), so `scryfall::ingest::flush_cards`' deny-lists are untouched.
///
/// **SQLite** has no `INCLUDE`, so it gets the key-only partial index (plus a trailing
/// `folded_onto_id`, which its covering check needs even though the predicate pins it):
/// enough for the unfiltered count and default-order id page to be covering scans of it
/// (pinned by the planner canary below), with the same leading columns as
/// `idx_cards_game_name`, so nothing that used that index loses. Raw
/// `execute_unprepared` per backend, like `m..076`'s partial index (the predicate renders the
/// same on both); `SET LOCAL statement_timeout = 0` on Postgres, the `m..088` pattern — the
/// pending batch runs in one transaction on boot.
const INDEX: &str = "idx_cards_listing";

/// The key columns: the default listing order (`SortField::Name`'s `name, set_code,
/// collector_number_int NULLS LAST, id` — a b-tree's default ascending order already puts
/// `NULL`s last), behind the `game` equality.
const KEY: &str = "\"game\", \"name\", \"set_code\", \"collector_number_int\", \"id\"";

/// The Postgres `INCLUDE` payload — 27, the most the 32-column cap leaves beside the five key
/// columns; see the module doc for what belongs here (and what never does).
const INCLUDE: &[&str] = &[
    "collector_number",
    "released_at",
    "rarity",
    "cmc",
    "colors",
    "color_identity",
    "type_line",
    "power",
    "toughness",
    "edhrec_rank",
    "artist",
    "lang",
    "layout",
    "finishes",
    "mana_cost",
    "border_color",
    "frame",
    "frame_effects",
    "promo_types",
    "watermark",
    "produced_mana",
    "oracle_id",
    "illustration_id",
    "reprint",
    "promo",
    "full_art",
    "reserved",
];

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let conn = manager.get_connection();
        let columns = if manager.get_database_backend() == DatabaseBackend::Postgres {
            conn.execute_unprepared("SET LOCAL statement_timeout = 0")
                .await?;
            let cols: Vec<String> = INCLUDE.iter().map(|col| format!("\"{col}\"")).collect();
            format!("({KEY}) INCLUDE ({})", cols.join(", "))
        } else {
            // SQLite's covering-index check counts the partial predicate's own column as one
            // the query reads, so it must be in the index for the scan to stay off the table
            // (always `NULL` here — a constant tail that costs a byte a row).
            format!("({KEY}, \"folded_onto_id\")")
        };
        conn.execute_unprepared(&format!(
            "CREATE INDEX IF NOT EXISTS \"{INDEX}\" ON \"cards\" {columns} \
             WHERE \"folded_onto_id\" IS NULL"
        ))
        .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(&format!("DROP INDEX IF EXISTS \"{INDEX}\""))
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{ConnectionTrait, Statement};

    use crate::handlers::shared::card_page::{count_select, id_select};
    use crate::handlers::shared::{SortDir, SortField, apply_card_sort};

    /// The index applies with the chain, `down` drops it and `up` restores it (the chain-wide
    /// Postgres round trip is `integration_pg::migration_down_up_roundtrip_on_pg`).
    #[tokio::test]
    async fn applies_and_rolls_back_on_sqlite() {
        let db = crate::test_support::migrated_memory_db().await;
        let manager = SchemaManager::new(&db);
        assert!(manager.has_index("cards", INDEX).await.unwrap());

        Migration.down(&manager).await.expect("down");
        assert!(!manager.has_index("cards", INDEX).await.unwrap());

        Migration.up(&manager).await.expect("up");
        assert!(manager.has_index("cards", INDEX).await.unwrap());
    }

    /// Postgres refuses an index of more than 32 columns, key and `INCLUDE` together — boot
    /// would fail on the migration (the default SQLite suite never builds the `INCLUDE`).
    #[test]
    fn the_postgres_index_fits_the_column_cap() {
        let key = KEY.split(", ").count();
        assert_eq!(key, 5);
        assert!(key + INCLUDE.len() <= 32, "{} columns", key + INCLUDE.len());
        for col in INCLUDE {
            assert!(!col.starts_with("price") && *col != "updated_at", "{col}");
        }
        // The one measured trade: `art:` / `unique:art` read `illustration_id`; `stamp:` gave
        // up `security_stamp` for it (module doc).
        assert!(INCLUDE.contains(&"illustration_id"));
        assert!(!INCLUDE.contains(&"security_stamp"));
    }

    async fn plan(db: &sea_orm::DatabaseConnection, stmt: Statement) -> Vec<String> {
        let explain = Statement::from_sql_and_values(
            stmt.db_backend,
            format!("EXPLAIN QUERY PLAN {}", stmt.sql),
            stmt.values.map(|values| values.0).unwrap_or_default(),
        );
        db.query_all(explain)
            .await
            .expect("explain")
            .iter()
            .map(|row| row.try_get::<String>("", "detail").expect("detail"))
            .collect()
    }

    /// Planner canary: on SQLite the unfiltered listing's count and its default-order id page
    /// (the seam's own statements, built from the listing's own builder calls) are covering
    /// scans of this index. If either flips back to the table, the seam or the index drifted.
    #[tokio::test]
    async fn sqlite_serves_the_unfiltered_listing_from_it() {
        use sea_orm::{EntityTrait, QueryFilter, QueryTrait};

        use crate::entities::card;

        let db = crate::test_support::migrated_memory_db().await;
        let backend = db.get_database_backend();
        let listing = || {
            apply_card_sort(
                card::Entity::find()
                    .filter(sea_orm::ColumnTrait::eq(&card::Column::Game, "mtg"))
                    .filter(crate::scryfall::not_folded_foil_variant()),
                SortField::Name,
                SortDir::Asc,
                false,
                crate::db::Dialect::Sqlite,
            )
        };
        for stmt in [
            count_select(listing()).build(backend),
            id_select(listing(), 600, 60).build(backend),
        ] {
            let details = plan(&db, stmt).await;
            assert!(
                details
                    .iter()
                    .any(|d| d.contains(&format!("USING COVERING INDEX {INDEX}"))),
                "unexpected plan: {details:?}"
            );
        }
    }
}
