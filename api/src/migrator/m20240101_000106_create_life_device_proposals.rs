//! `life_device_proposals`: the prints the print assistant proposed to one paired life counter
//! (`crate::life_devices::proposals`), so its token can print those and nothing else, and each
//! at most once. A row is what to print, never what was said: a catalog card's external id, or
//! a text slip as the slip print route's JSON.
//!
//! `job_id` is stamped in the transaction that queues the job. It has no foreign key: jobs are
//! deleted after a day, and the row must keep answering "already printed" as long as it exists.
//! The device FK cascades, so unpairing drops its rows; the unique `(device_id, proposal_id)`
//! index is the lookup and covers that FK.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(LifeDeviceProposals::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(LifeDeviceProposals::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(LifeDeviceProposals::DeviceId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(LifeDeviceProposals::ProposalId)
                            .string()
                            .not_null(),
                    )
                    .col(ColumnDef::new(LifeDeviceProposals::CardId).string())
                    .col(ColumnDef::new(LifeDeviceProposals::Slip).text())
                    .col(ColumnDef::new(LifeDeviceProposals::JobId).integer())
                    .col(
                        ColumnDef::new(LifeDeviceProposals::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_life_device_proposals_device_id")
                            .from(LifeDeviceProposals::Table, LifeDeviceProposals::DeviceId)
                            .to(PairedDevices::Table, PairedDevices::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_life_device_proposals_device_proposal")
                    .table(LifeDeviceProposals::Table)
                    .col(LifeDeviceProposals::DeviceId)
                    .col(LifeDeviceProposals::ProposalId)
                    .unique()
                    .to_owned(),
            )
            .await?;
        // The prune.
        manager
            .create_index(
                Index::create()
                    .name("idx_life_device_proposals_created_at")
                    .table(LifeDeviceProposals::Table)
                    .col(LifeDeviceProposals::CreatedAt)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(LifeDeviceProposals::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum LifeDeviceProposals {
    Table,
    Id,
    DeviceId,
    ProposalId,
    CardId,
    Slip,
    JobId,
    CreatedAt,
}

#[derive(DeriveIden)]
enum PairedDevices {
    Table,
    Id,
}
