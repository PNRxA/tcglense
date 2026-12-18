//! Thermal token printers (`crate::printers`, `PRINTERS_ENABLED`): the paired devices, the
//! short-lived pairing requests a device opens before a user approves it, and the print
//! queue each device polls.
//!
//! Every secret is stored as its SHA-256 hex only (`printers.token_hash`,
//! `printer_pairings.device_secret_hash` / `user_code_hash`). A job's raster is a plain
//! BLOB/BYTEA (the `card_fingerprint` precedent) and is set to NULL once the job reaches a
//! terminal state, so the table holds bytes only for work still in flight.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Printers::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(Printers::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(Printers::UserId).integer().not_null())
                    .col(ColumnDef::new(Printers::Name).string().not_null())
                    .col(ColumnDef::new(Printers::Model).string().null())
                    .col(ColumnDef::new(Printers::Firmware).string().null())
                    // NULL until the device exchanges its pairing for the token.
                    .col(ColumnDef::new(Printers::TokenHash).string().null())
                    .col(
                        ColumnDef::new(Printers::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(Printers::LastSeenAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_printers_user_id")
                            .from(Printers::Table, Printers::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        // The device-route lookup key. Unique; NULLs (not yet exchanged) never collide on
        // either backend.
        manager
            .create_index(
                Index::create()
                    .name("idx_printers_token_hash")
                    .table(Printers::Table)
                    .col(Printers::TokenHash)
                    .unique()
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_printers_user_id")
                    .table(Printers::Table)
                    .col(Printers::UserId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(PrinterPairings::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(PrinterPairings::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(PrinterPairings::DeviceSecretHash)
                            .string()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PrinterPairings::UserCodeHash)
                            .string()
                            .not_null(),
                    )
                    .col(ColumnDef::new(PrinterPairings::Model).string().null())
                    .col(ColumnDef::new(PrinterPairings::Firmware).string().null())
                    .col(
                        ColumnDef::new(PrinterPairings::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PrinterPairings::ExpiresAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    // Set together by the approval.
                    .col(ColumnDef::new(PrinterPairings::UserId).integer().null())
                    .col(ColumnDef::new(PrinterPairings::PrinterId).integer().null())
                    .col(
                        ColumnDef::new(PrinterPairings::ApprovedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    // Set by the one successful token exchange.
                    .col(
                        ColumnDef::new(PrinterPairings::ExchangedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_printer_pairings_user_id")
                            .from(PrinterPairings::Table, PrinterPairings::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_printer_pairings_printer_id")
                            .from(PrinterPairings::Table, PrinterPairings::PrinterId)
                            .to(Printers::Table, Printers::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_printer_pairings_device_secret_hash")
                    .table(PrinterPairings::Table)
                    .col(PrinterPairings::DeviceSecretHash)
                    .unique()
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_printer_pairings_user_code_hash")
                    .table(PrinterPairings::Table)
                    .col(PrinterPairings::UserCodeHash)
                    .unique()
                    .to_owned(),
            )
            .await?;
        // The expiry prune.
        manager
            .create_index(
                Index::create()
                    .name("idx_printer_pairings_expires_at")
                    .table(PrinterPairings::Table)
                    .col(PrinterPairings::ExpiresAt)
                    .to_owned(),
            )
            .await?;
        // The password-reset sweep and the user/printer cascades.
        manager
            .create_index(
                Index::create()
                    .name("idx_printer_pairings_user_id")
                    .table(PrinterPairings::Table)
                    .col(PrinterPairings::UserId)
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_printer_pairings_printer_id")
                    .table(PrinterPairings::Table)
                    .col(PrinterPairings::PrinterId)
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(PrintJobs::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(PrintJobs::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(PrintJobs::PrinterId).integer().not_null())
                    .col(ColumnDef::new(PrintJobs::UserId).integer().not_null())
                    .col(ColumnDef::new(PrintJobs::Title).string().not_null())
                    .col(ColumnDef::new(PrintJobs::CardId).string().null())
                    .col(ColumnDef::new(PrintJobs::Status).string().not_null())
                    .col(ColumnDef::new(PrintJobs::Copies).integer().not_null())
                    .col(ColumnDef::new(PrintJobs::Width).integer().not_null())
                    .col(ColumnDef::new(PrintJobs::Height).integer().not_null())
                    .col(ColumnDef::new(PrintJobs::Raster).binary().null())
                    .col(ColumnDef::new(PrintJobs::Detail).string().null())
                    .col(
                        ColumnDef::new(PrintJobs::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(PrintJobs::SentAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(PrintJobs::FinishedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_print_jobs_printer_id")
                            .from(PrintJobs::Table, PrintJobs::PrinterId)
                            .to(Printers::Table, Printers::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_print_jobs_user_id")
                            .from(PrintJobs::Table, PrintJobs::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        // The claim (`printer_id = ? AND status = 'queued' … ORDER BY id`), the queue-cap
        // count and the per-printer list all lead with the printer.
        manager
            .create_index(
                Index::create()
                    .name("idx_print_jobs_printer_status_id")
                    .table(PrintJobs::Table)
                    .col(PrintJobs::PrinterId)
                    .col(PrintJobs::Status)
                    .col(PrintJobs::Id)
                    .to_owned(),
            )
            .await?;
        // The prune passes (expire queued jobs past their TTL, delete day-old rows).
        manager
            .create_index(
                Index::create()
                    .name("idx_print_jobs_created_at")
                    .table(PrintJobs::Table)
                    .col(PrintJobs::CreatedAt)
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_print_jobs_user_id")
                    .table(PrintJobs::Table)
                    .col(PrintJobs::UserId)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(PrintJobs::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(PrinterPairings::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(Printers::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Printers {
    Table,
    Id,
    UserId,
    Name,
    Model,
    Firmware,
    TokenHash,
    CreatedAt,
    LastSeenAt,
}

#[derive(DeriveIden)]
enum PrinterPairings {
    Table,
    Id,
    DeviceSecretHash,
    UserCodeHash,
    Model,
    Firmware,
    CreatedAt,
    ExpiresAt,
    UserId,
    PrinterId,
    ApprovedAt,
    ExchangedAt,
}

#[derive(DeriveIden)]
enum PrintJobs {
    Table,
    Id,
    PrinterId,
    UserId,
    Title,
    CardId,
    Status,
    Copies,
    Width,
    Height,
    Raster,
    Detail,
    CreatedAt,
    SentAt,
    FinishedAt,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
