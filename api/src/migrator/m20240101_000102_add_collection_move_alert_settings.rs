use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The "big-move" subscription (`crate::move_alerts`): notify a user when a card they own
        // moves by at least `percent` over `window_days`, in `direction`, at or above
        // `min_price`. A per-user opt-in on the same `alert_channels` row as the release
        // heads-ups, so `enabled` defaults `false` like them — an existing settings row stays
        // silent until its owner subscribes. The tuning columns carry the defaults the settings
        // form shows. One ALTER per column: SQLite adds one column per statement.
        let columns = [
            ColumnDef::new(AlertChannels::CollectionMoveEnabled)
                .boolean()
                .not_null()
                .default(false)
                .to_owned(),
            ColumnDef::new(AlertChannels::CollectionMovePercent)
                .integer()
                .not_null()
                .default(25)
                .to_owned(),
            ColumnDef::new(AlertChannels::CollectionMoveWindowDays)
                .integer()
                .not_null()
                .default(7)
                .to_owned(),
            // A decimal USD string, normalised like an alert threshold ("1.00").
            ColumnDef::new(AlertChannels::CollectionMoveMinPrice)
                .string()
                .not_null()
                .default("1.00")
                .to_owned(),
            // `up` | `down` | `both`.
            ColumnDef::new(AlertChannels::CollectionMoveDirection)
                .string()
                .not_null()
                .default("up")
                .to_owned(),
        ];
        for mut column in columns {
            manager
                .alter_table(
                    Table::alter()
                        .table(AlertChannels::Table)
                        .add_column(&mut column)
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for column in [
            AlertChannels::CollectionMoveEnabled,
            AlertChannels::CollectionMovePercent,
            AlertChannels::CollectionMoveWindowDays,
            AlertChannels::CollectionMoveMinPrice,
            AlertChannels::CollectionMoveDirection,
        ] {
            manager
                .alter_table(
                    Table::alter()
                        .table(AlertChannels::Table)
                        .drop_column(column)
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum AlertChannels {
    Table,
    CollectionMoveEnabled,
    CollectionMovePercent,
    CollectionMoveWindowDays,
    CollectionMoveMinPrice,
    CollectionMoveDirection,
}
