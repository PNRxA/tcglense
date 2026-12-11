use sea_orm::DbErr;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // A **seal tombstone** (`handlers::tools::play::seal`): an account's assistant gave up
        // its seat in a lobby through the MCP leave tool. Without a record of that, leaving would
        // lift the deck seal, the assistant could read the user's loaded deck, and then join
        // again. One row per (room, account) keeps the room's other decks sealed for that account
        // while the room is still a lobby; it goes with the room (FK cascade), and a re-join
        // replaces it with the live seat.
        manager
            .create_table(
                Table::create()
                    .table(PlayAssistantTombstones::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(PlayAssistantTombstones::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(PlayAssistantTombstones::RoomId)
                            .integer()
                            .not_null(),
                    )
                    // FK-less, like `play_seats.assistant_user_id`.
                    .col(
                        ColumnDef::new(PlayAssistantTombstones::UserId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PlayAssistantTombstones::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_play_assistant_tombstones_room_id")
                            .from(
                                PlayAssistantTombstones::Table,
                                PlayAssistantTombstones::RoomId,
                            )
                            .to(PlayRooms::Table, PlayRooms::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // One per account per room (a second leave refreshes it).
        manager
            .create_index(
                Index::create()
                    .name("idx_play_assistant_tombstones_room_user")
                    .table(PlayAssistantTombstones::Table)
                    .col(PlayAssistantTombstones::RoomId)
                    .col(PlayAssistantTombstones::UserId)
                    .unique()
                    .to_owned(),
            )
            .await?;
        // The seal's per-call probe is by account.
        manager
            .create_index(
                Index::create()
                    .name("idx_play_assistant_tombstones_user")
                    .table(PlayAssistantTombstones::Table)
                    .col(PlayAssistantTombstones::UserId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(PlayAssistantTombstones::Table)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum PlayAssistantTombstones {
    Table,
    Id,
    RoomId,
    UserId,
    CreatedAt,
}

#[derive(DeriveIden)]
enum PlayRooms {
    Table,
    Id,
}
