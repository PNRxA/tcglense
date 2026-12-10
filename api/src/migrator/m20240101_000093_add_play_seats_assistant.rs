use sea_orm::DbErr;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // An **assistant seat** (playing against your AI assistant over MCP): the account
        // whose MCP credential seated it. Deliberately a column of its own rather than
        // `user_id` — every `user_id` lookup (the join's re-take-and-rotate, the room list's
        // "rooms I'm at", `viewer_seat`, the host check) must keep seeing only the human's
        // seat, and an assistant seat must never be mistaken for it. No FK, like `user_id`.
        manager
            .alter_table(
                Table::alter()
                    .table(PlaySeats::Table)
                    .add_column(ColumnDef::new(PlaySeats::AssistantUserId).integer().null())
                    .to_owned(),
            )
            .await?;

        // At most one assistant seat per account per room. NULLs are distinct in a unique
        // index on both SQLite and Postgres, so every human and guest seat (NULL here) is
        // unaffected; the join path re-checks inside its transaction, and this is the race's
        // backstop.
        manager
            .create_index(
                Index::create()
                    .name("idx_play_seats_room_assistant")
                    .table(PlaySeats::Table)
                    .col(PlaySeats::RoomId)
                    .col(PlaySeats::AssistantUserId)
                    .unique()
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name("idx_play_seats_room_assistant")
                    .table(PlaySeats::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(PlaySeats::Table)
                    .drop_column(PlaySeats::AssistantUserId)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum PlaySeats {
    Table,
    RoomId,
    AssistantUserId,
}
