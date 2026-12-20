use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The big-move alerts' delivered ledger (`crate::move_alerts`): one row per
        // `(user, game, card, finish)` naming the capture date it last fired for. Written only
        // after a channel accepted the digest (latch-on-delivery, like the other two
        // evaluators), and read as a cooldown: a row whose `as_of_date` is inside the user's
        // window suppresses a re-notify. `card_id` is the internal id, FK-less and
        // orphan-tolerant like an alert's target (a re-import may drop the card).
        manager
            .create_table(
                Table::create()
                    .table(PriceMoveNotifications::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(PriceMoveNotifications::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(PriceMoveNotifications::UserId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PriceMoveNotifications::Game)
                            .string()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PriceMoveNotifications::CardId)
                            .integer()
                            .not_null(),
                    )
                    // `nonfoil` | `foil` — etched is a price, never a holding.
                    .col(
                        ColumnDef::new(PriceMoveNotifications::Finish)
                            .string()
                            .not_null(),
                    )
                    // `up` | `down` — the way it moved when it fired.
                    .col(
                        ColumnDef::new(PriceMoveNotifications::Direction)
                            .string()
                            .not_null(),
                    )
                    // The latest capture date (ISO `YYYY-MM-DD`) it fired for — the cooldown key.
                    .col(
                        ColumnDef::new(PriceMoveNotifications::AsOfDate)
                            .string()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PriceMoveNotifications::BaselinePrice)
                            .string()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PriceMoveNotifications::Price)
                            .string()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PriceMoveNotifications::NotifiedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_price_move_notifications_user_id")
                            .from(
                                PriceMoveNotifications::Table,
                                PriceMoveNotifications::UserId,
                            )
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // The latch key, and the per-user cooldown lookup's leading columns.
        manager
            .create_index(
                Index::create()
                    .name("idx_price_move_notifications_user_card")
                    .table(PriceMoveNotifications::Table)
                    .col(PriceMoveNotifications::UserId)
                    .col(PriceMoveNotifications::Game)
                    .col(PriceMoveNotifications::CardId)
                    .col(PriceMoveNotifications::Finish)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // The prune (`as_of_date < cutoff`) is a range seek, not a full scan.
        manager
            .create_index(
                Index::create()
                    .name("idx_price_move_notifications_as_of_date")
                    .table(PriceMoveNotifications::Table)
                    .col(PriceMoveNotifications::AsOfDate)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(PriceMoveNotifications::Table)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum PriceMoveNotifications {
    Table,
    Id,
    UserId,
    Game,
    CardId,
    Finish,
    Direction,
    AsOfDate,
    BaselinePrice,
    Price,
    NotifiedAt,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
