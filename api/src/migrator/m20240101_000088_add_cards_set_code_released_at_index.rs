use sea_orm::DatabaseBackend;
use sea_orm_migration::prelude::*;

/// Index `cards` on `(game, set_code, released_at, collector_number, id)` — a **covering**
/// index for the release calendar's two per-drop reads of the `sld` set.
///
/// `GET /api/games/{game}/releases` places Secret Lair drops through
/// `catalog::releases::sld_drops_releasing`, which reads `collector_number, released_at` of
/// every `sld` card `released_at <= to` (`game = ? AND set_code = 'sld' AND released_at <= ?`).
/// No earlier index carries `released_at`, so Postgres answered it through
/// `idx_cards_game_set_code_collector_number_int` (`m..025`) — one wide heap page per card for
/// two small columns. Profiled on a local Postgres 16 with the real catalog (111,109 `cards`),
/// cold cache, counting shared-buffer page reads (prod's cold cost tracks them at roughly
/// 0.75 ms per page): **2,011** page reads for a `2025-09-01..2026-03-31` window and **2,003**
/// for `2022-02-03..2022-12-04` — the single largest statement of the request. With this
/// index it is an index-only scan: **17** and **8** page reads.
///
/// Why each column, in this order:
/// - `game, set_code` — the equality prefix (`sld`'s slice of the index).
/// - `released_at` — the range bound, so the scan stops at `to` instead of filtering the set.
/// - `collector_number` — the projected column; without it the scan must visit the heap.
/// - `id` — makes the handler's sibling lookup (`handlers::catalog::releases::drop_products`:
///   `game = ? AND set_code = 'sld' AND id IN (…)` selecting `id, collector_number`)
///   index-only as well: **162 → 3** page reads. Without the trailing `id` it stayed a bitmap
///   heap scan.
///
/// 5.4 MB and built in 0.4 s on that catalog. A plain multi-column btree — no `INCLUDE`, no
/// partial predicate — so it is identical on both backends; SQLite uses a covering index
/// automatically.
///
/// **The index-only benefit on Postgres depends on the visibility map.** The daily card upsert
/// rewrites only changed rows and default autovacuum fires only at 20% dead tuples, so on its
/// own `cards`' map goes stale between autovacuums (simulated 10% churn: this scan went
/// 17 → 184 page reads, 1,403 heap fetches). That is why the sync tick now ends with
/// `catalog::maintain_cards` (a `VACUUM (ANALYZE) cards` after the tick's last `cards`
/// writer); without it this index degrades towards the heap reads it replaced.
///
/// Plain `CREATE INDEX` with `SET LOCAL statement_timeout = 0` on Postgres — the pattern
/// `m..066`/`m..069`/`m..074`/`m..084` set: the pending batch runs in one transaction on boot,
/// so a role-default timeout killing this build would roll back every migration with it.
const INDEX: &str = "idx_cards_game_set_code_released_at";

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        if manager.get_database_backend() == DatabaseBackend::Postgres {
            manager
                .get_connection()
                .execute_unprepared("SET LOCAL statement_timeout = 0")
                .await?;
        }

        manager
            .create_index(
                Index::create()
                    .if_not_exists()
                    .name(INDEX)
                    .table(Cards::Table)
                    .col(Cards::Game)
                    .col(Cards::SetCode)
                    .col(Cards::ReleasedAt)
                    .col(Cards::CollectorNumber)
                    .col(Cards::Id)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(Index::drop().name(INDEX).table(Cards::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Cards {
    Table,
    Id,
    Game,
    SetCode,
    ReleasedAt,
    CollectorNumber,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::card;
    use crate::entities::prelude::Card;
    use sea_orm::{
        ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect, QueryTrait, Statement,
    };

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

    /// Planner canary: SQLite serves `catalog::releases::sld_drops_releasing`'s read (rebuilt
    /// here with the same builder calls) from this index as a covering search bounded by
    /// `released_at`. If this flips to `idx_cards_game_set_code_collector_number`, the query or
    /// the index drifted — re-measure on Postgres before "fixing" either.
    #[tokio::test]
    async fn sqlite_serves_the_sld_drop_read_from_it() {
        let db = crate::test_support::migrated_memory_db().await;
        let stmt = Card::find()
            .select_only()
            .column(card::Column::CollectorNumber)
            .column(card::Column::ReleasedAt)
            .filter(card::Column::Game.eq("mtg"))
            .filter(card::Column::SetCode.eq("sld"))
            .filter(card::Column::ReleasedAt.lte("2026-03-31"))
            .build(db.get_database_backend());
        let explain = Statement::from_sql_and_values(
            stmt.db_backend,
            format!("EXPLAIN QUERY PLAN {}", stmt.sql),
            stmt.values.map(|values| values.0).unwrap_or_default(),
        );
        let details: Vec<String> = db
            .query_all(explain)
            .await
            .expect("explain")
            .iter()
            .map(|row| row.try_get::<String>("", "detail").expect("detail"))
            .collect();
        assert!(
            details
                .iter()
                .any(|d| d.contains(&format!("USING COVERING INDEX {INDEX} "))
                    && d.contains("released_at<")),
            "unexpected plan: {details:?}"
        );
    }
}
