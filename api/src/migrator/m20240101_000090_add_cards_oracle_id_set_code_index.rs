use sea_orm::DatabaseBackend;
use sea_orm_migration::prelude::*;

/// Index `cards` on `(game, oracle_id, set_code)` — the grouped pass behind the `prints` /
/// `sets` / `papersets` search leaves (`scryfall::search::compile::sets::sibling_count`).
///
/// Those leaves were a **correlated** subquery — `(SELECT COUNT(*) FROM cards c2 WHERE
/// c2.game = ? AND ((cards.oracle_id IS NOT NULL AND c2.oracle_id = cards.oracle_id) OR
/// (cards.oracle_id IS NULL AND c2.id = cards.id))) >= ?` — run once per candidate row: a
/// BitmapOr of `idx_cards_game_oracle_id` + the primary key + ~45 heap pages, 110,614 times
/// for a bare `prints>=20`. **Measured** on a local Postgres 16 with the real catalog
/// (110,614 listed cards, a 23.7k-page heap): **5.0M** shared buffers / 4.3 s for that
/// count; prod (I/O-bound) took **75–95 s** a request for `prints>=20` and `sets>5`, some
/// timing out. The leaf is now uncorrelated — `cards.oracle_id IN (SELECT c2.oracle_id FROM
/// cards c2 WHERE c2.game = ? AND c2.oracle_id IS NOT NULL GROUP BY c2.oracle_id HAVING
/// <agg> <op> ?)`, one pass then a hash probe per row: `prints>=20` **25k** buffers / ~160 ms
/// for the count, 2.9k for page 1 (before `m..089`'s listing index; with it, replaying the
/// benchmark's requests: `prints>=20` 5.0–10.0M → 15k buffers a request, 3.4–4.6 s → ~60 ms;
/// `sets>5` 5.0–9.0M → 7.7–12k, 4.8–5.6 s → 70–100 ms; identical totals and bodies).
///
/// This index is what keeps the `sets` arm from regressing under that rewrite: its
/// `COUNT(DISTINCT c2.set_code)` was fed by a sorted scan of `(game, oracle_id)` with a heap
/// fetch per row for `set_code`, and `t:creature -sets>5`'s first page went **649 → 111,922**
/// buffers. With `set_code` in the key the whole grouped pass is index-only: `sets>5` 25k /
/// ~150 ms count, 2.0k page 1; `t:creature -sets>5` **1.8k** page 1. 6.2 MB on that catalog.
/// SQLite needs it too, for its `COUNT(DISTINCT)` arm to stay a covering scan (pinned by the
/// planner canary below).
///
/// **`idx_cards_game_oracle_id` (`m..009`) is kept**, although it is a strict prefix of this
/// one: the planner still chooses it for the `COUNT(*)` (`prints`) arm and the per-card
/// printings lookups (`prints_query` / `all_prints_query`, the sealed and deck oracle-id reads),
/// none of which were re-measured against the wider key — dropping it is a separate,
/// measured decision, not a side effect of this one. Neither carries a column the daily price
/// rewrite touches, so both stay off the HOT-update path.
///
/// A plain multi-column btree — no `INCLUDE`, no partial predicate — identical on both
/// backends. `SET LOCAL statement_timeout = 0` on Postgres: the `m..088` pattern (the pending
/// batch runs in one transaction on boot, so a role-default timeout killing this build would
/// roll back every migration with it).
const INDEX: &str = "idx_cards_game_oracle_id_set_code";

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
                    .col(Cards::OracleId)
                    .col(Cards::SetCode)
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
    Game,
    OracleId,
    SetCode,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::prelude::Card;
    use sea_orm::{ConnectionTrait, EntityTrait, QueryFilter, QuerySelect, QueryTrait, Statement};

    /// The index applies with the chain, `down` drops it and `up` restores it (the chain-wide
    /// Postgres round trip is `integration_pg::migration_down_up_roundtrip_on_pg`).
    #[tokio::test]
    async fn applies_and_rolls_back_on_sqlite() {
        let db = crate::test_support::migrated_memory_db().await;
        let manager = SchemaManager::new(&db);
        assert!(manager.has_index("cards", INDEX).await.unwrap());
        // The narrower `m..009` index is deliberately kept (see the module doc).
        assert!(
            manager
                .has_index("cards", "idx_cards_game_oracle_id")
                .await
                .unwrap()
        );

        Migration.down(&manager).await.expect("down");
        assert!(!manager.has_index("cards", INDEX).await.unwrap());

        Migration.up(&manager).await.expect("up");
        assert!(manager.has_index("cards", INDEX).await.unwrap());
    }

    /// Planner canary: SQLite answers the `sets` leaf's grouped subquery (compiled through the
    /// real search compiler) from this index as a covering scan. If this flips to the heap or
    /// to `idx_cards_game_oracle_id`, the leaf or the index drifted — re-measure on Postgres
    /// before "fixing" either.
    #[tokio::test]
    async fn sqlite_serves_the_sets_leaf_from_it() {
        let db = crate::test_support::migrated_memory_db().await;
        let condition = crate::scryfall::search::parse_query("sets>5", crate::db::Dialect::Sqlite)
            .expect("parses")
            .condition;
        let stmt = Card::find()
            .select_only()
            .column(crate::entities::card::Column::Id)
            .filter(condition)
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
                .any(|d| d.contains(&format!("USING COVERING INDEX {INDEX} "))),
            "unexpected plan: {details:?}"
        );
    }
}
