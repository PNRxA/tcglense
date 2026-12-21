//! `life_device_changes`: the `change_id` a paired life counter (`crate::life_devices`)
//! sends with every life delta, remembered for 24 hours so a retry after a lost response is
//! recognised (`duplicate: true`) instead of applied twice. Written inside the life adjust
//! core's transaction, under the session's write lock, so apply + remember are atomic.
//!
//! `session_id` / `player_id` / `event_id` are deliberately FK-less (a seat may be removed
//! or the event undone in the app afterwards — the row still names what the change was);
//! the device FK cascades, so unpairing drops its rows. The unique `(device_id, change_id)`
//! index is the lookup, the backstop against a double insert, and covers the FK.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(LifeDeviceChanges::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(LifeDeviceChanges::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(LifeDeviceChanges::DeviceId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(LifeDeviceChanges::ChangeId)
                            .string()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(LifeDeviceChanges::SessionId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(LifeDeviceChanges::PlayerId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(LifeDeviceChanges::EventId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(LifeDeviceChanges::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_life_device_changes_device_id")
                            .from(LifeDeviceChanges::Table, LifeDeviceChanges::DeviceId)
                            .to(PairedDevices::Table, PairedDevices::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_life_device_changes_device_change")
                    .table(LifeDeviceChanges::Table)
                    .col(LifeDeviceChanges::DeviceId)
                    .col(LifeDeviceChanges::ChangeId)
                    .unique()
                    .to_owned(),
            )
            .await?;
        // The 24-hour prune.
        manager
            .create_index(
                Index::create()
                    .name("idx_life_device_changes_created_at")
                    .table(LifeDeviceChanges::Table)
                    .col(LifeDeviceChanges::CreatedAt)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(LifeDeviceChanges::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum LifeDeviceChanges {
    Table,
    Id,
    DeviceId,
    ChangeId,
    SessionId,
    PlayerId,
    EventId,
    CreatedAt,
}

#[derive(DeriveIden)]
enum PairedDevices {
    Table,
    Id,
}
