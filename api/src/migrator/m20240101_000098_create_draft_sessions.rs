use sea_orm_migration::prelude::*;

/// Booster **drafts** against server-side bots (`handlers::tools::draft`): one row per draft.
///
/// The table in play — every seat's packs and picks — is one versioned JSON **text** column
/// (`state`), read and written whole by the pure engine (`crate::draft`) and never queried
/// inside, like `deck_snapshots.payload`. Plain `text` so it means the same on SQLite and
/// Postgres. `deck_id` is FK-less (deleting the saved deck must not touch the draft).
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(DraftSessions::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(DraftSessions::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(DraftSessions::UserId).integer().not_null())
                    .col(ColumnDef::new(DraftSessions::Game).string().not_null())
                    .col(ColumnDef::new(DraftSessions::ProductId).string().not_null())
                    .col(
                        ColumnDef::new(DraftSessions::ProductName)
                            .string()
                            .not_null(),
                    )
                    .col(ColumnDef::new(DraftSessions::Seed).big_integer().not_null())
                    .col(ColumnDef::new(DraftSessions::Players).integer().not_null())
                    .col(
                        ColumnDef::new(DraftSessions::PacksPerPlayer)
                            .integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(DraftSessions::Status).string().not_null())
                    .col(ColumnDef::new(DraftSessions::Round).integer().not_null())
                    .col(
                        ColumnDef::new(DraftSessions::PickNumber)
                            .integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(DraftSessions::State).text().not_null())
                    .col(ColumnDef::new(DraftSessions::DeckId).integer().null())
                    .col(
                        ColumnDef::new(DraftSessions::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    .col(
                        ColumnDef::new(DraftSessions::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    // Deleting a user removes their drafts.
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_draft_sessions_user_id")
                            .from(DraftSessions::Table, DraftSessions::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // "The caller's drafts for one game, newest first" and the per-user cap count are
        // one indexed range scan.
        manager
            .create_index(
                Index::create()
                    .name("idx_draft_sessions_user_game_created")
                    .table(DraftSessions::Table)
                    .col(DraftSessions::UserId)
                    .col(DraftSessions::Game)
                    .col(DraftSessions::CreatedAt)
                    .col(DraftSessions::Id)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(DraftSessions::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum DraftSessions {
    Table,
    Id,
    UserId,
    Game,
    ProductId,
    ProductName,
    Seed,
    Players,
    PacksPerPlayer,
    Status,
    Round,
    PickNumber,
    State,
    DeckId,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
