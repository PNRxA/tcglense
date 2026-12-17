use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The play-stats event aggregate (`handlers/tools/life/play_stats`): `SUM(delta)` per
        // `(seat, counter, source)` chain over the caller's finished sessions, for the
        // commander-damage and poison counters only. `(session_id, id)` found the sessions but
        // nothing covered `counter`, so every event of every game (up to 2,000 × 5,000) was read
        // from the heap — or, on Postgres, the whole table seq-scanned. Leading with the session
        // and then the counter seeks straight to the two chains per game, and carrying the
        // grouping columns and `delta` makes it covering (an index-only scan; `delta` is the one
        // column the undo re-fold rewrites, a churn this pays for). Its column order is also the
        // SQLite read's GROUP BY order, so SQLite aggregates without a temp b-tree.
        manager
            .create_index(
                Index::create()
                    .name("idx_life_events_session_counter_chain")
                    .table(LifeEvents::Table)
                    .col(LifeEvents::SessionId)
                    .col(LifeEvents::Counter)
                    .col(LifeEvents::PlayerId)
                    .col(LifeEvents::SourcePlayerId)
                    .col(LifeEvents::Delta)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name("idx_life_events_session_counter_chain")
                    .table(LifeEvents::Table)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum LifeEvents {
    Table,
    SessionId,
    Counter,
    PlayerId,
    SourcePlayerId,
    Delta,
}
