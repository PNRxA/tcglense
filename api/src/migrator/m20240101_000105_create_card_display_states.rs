//! `card_display_states`: what a paired card display (`crate::card_displays`) should show and
//! what it last reported — one row per display, created lazily by its first state poll or the
//! first card sent to it.
//!
//! The current card is an **intent** (game + external card id + face + when), never pixels:
//! the raster is rendered on demand for the panel the device reported. `card_id` is
//! deliberately FK-less (external provider data, orphan-tolerant like every card reference);
//! the device FK cascades, so unpairing drops the row.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        use CardDisplayStates as C;
        manager
            .create_table(
                Table::create()
                    .table(C::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(C::DeviceId)
                            .integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(C::PanelWidth).integer())
                    .col(ColumnDef::new(C::PanelHeight).integer())
                    .col(ColumnDef::new(C::PanelBits).integer())
                    .col(ColumnDef::new(C::PanelRotation).integer())
                    .col(ColumnDef::new(C::Game).string())
                    .col(ColumnDef::new(C::CardId).string())
                    .col(ColumnDef::new(C::Face).integer())
                    .col(ColumnDef::new(C::SentAt).timestamp_with_time_zone())
                    .col(
                        ColumnDef::new(C::Revision)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(ColumnDef::new(C::ShownVersion).string())
                    .col(ColumnDef::new(C::ShownAt).timestamp_with_time_zone())
                    .col(ColumnDef::new(C::ShownStatus).string())
                    .col(ColumnDef::new(C::ShownDetail).string())
                    .col(ColumnDef::new(C::BatteryPercent).integer())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_card_display_states_device_id")
                            .from(C::Table, C::DeviceId)
                            .to(PairedDevices::Table, PairedDevices::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(CardDisplayStates::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum CardDisplayStates {
    Table,
    DeviceId,
    PanelWidth,
    PanelHeight,
    PanelBits,
    PanelRotation,
    Game,
    CardId,
    Face,
    SentAt,
    Revision,
    ShownVersion,
    ShownAt,
    ShownStatus,
    ShownDetail,
    BatteryPercent,
}

#[derive(DeriveIden)]
enum PairedDevices {
    Table,
    Id,
}
