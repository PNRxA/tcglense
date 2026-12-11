use sea_orm::DbErr;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The **deck seal** (`handlers::tools::play::seal`) asks, once per MCP call, "does this
        // account have an assistant seat anywhere?" — a lookup by `assistant_user_id` alone,
        // which `idx_play_seats_room_assistant` (`room_id` first) cannot serve. Almost every
        // account has none, so the probe must be an index seek that finds nothing, never a
        // scan of every seat.
        manager
            .create_index(
                Index::create()
                    .name("idx_play_seats_assistant_user")
                    .table(PlaySeats::Table)
                    .col(PlaySeats::AssistantUserId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name("idx_play_seats_assistant_user")
                    .table(PlaySeats::Table)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum PlaySeats {
    Table,
    AssistantUserId,
}
