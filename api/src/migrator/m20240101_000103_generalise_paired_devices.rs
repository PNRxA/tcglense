//! The second paired-device kind (the life counter, `crate::life_devices`): the printer's
//! tables become the shared device tables, **in place** — `printers` → `paired_devices`,
//! `printer_pairings` → `device_pairings` (its `printer_id` → `device_id`) — each gaining a
//! `kind` column, every existing row `'printer'`. Renaming (rather than creating sibling
//! tables and copying) keeps every id, so a printer's `printer_id` on the wire, its jobs'
//! foreign key and its token all survive untouched; a third kind is a new `kind` value, not
//! a migration. Rationale: `docs/tradeoffs.md#life-counter-devices`.
//!
//! One alteration per statement (SQLite's `ALTER TABLE` does one thing at a time). The
//! child tables' foreign keys follow the rename on both backends: SQLite (≥ 3.26, legacy
//! alter off) rewrites the `REFERENCES` clause of `print_jobs` / `device_pairings`, and
//! Postgres binds a foreign key to the table, not its name. The old index and constraint
//! names (`idx_printers_token_hash`, `fk_print_jobs_printer_id`, …) are kept: names are
//! cosmetic, and SQLite can't rename an index.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

/// The per-kind list and the per-kind cap count (`user_id = ? AND kind = ?`).
const USER_KIND_INDEX: &str = "idx_paired_devices_user_id_kind";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .rename_table(
                Table::rename()
                    .table(Printers::Table, PairedDevices::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(PairedDevices::Table)
                    .add_column(
                        ColumnDef::new(PairedDevices::Kind)
                            .string()
                            .not_null()
                            .default("printer"),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .rename_table(
                Table::rename()
                    .table(PrinterPairings::Table, DevicePairings::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(DevicePairings::Table)
                    .rename_column(PrinterPairings::PrinterId, DevicePairings::DeviceId)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(DevicePairings::Table)
                    .add_column(
                        ColumnDef::new(DevicePairings::Kind)
                            .string()
                            .not_null()
                            .default("printer"),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name(USER_KIND_INDEX)
                    .table(PairedDevices::Table)
                    .col(PairedDevices::UserId)
                    .col(PairedDevices::Kind)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name(USER_KIND_INDEX)
                    .table(PairedDevices::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(DevicePairings::Table)
                    .drop_column(DevicePairings::Kind)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(DevicePairings::Table)
                    .rename_column(DevicePairings::DeviceId, PrinterPairings::PrinterId)
                    .to_owned(),
            )
            .await?;
        manager
            .rename_table(
                Table::rename()
                    .table(DevicePairings::Table, PrinterPairings::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(PairedDevices::Table)
                    .drop_column(PairedDevices::Kind)
                    .to_owned(),
            )
            .await?;
        manager
            .rename_table(
                Table::rename()
                    .table(PairedDevices::Table, Printers::Table)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Printers {
    Table,
}

#[derive(DeriveIden)]
enum PrinterPairings {
    Table,
    PrinterId,
}

#[derive(DeriveIden)]
enum PairedDevices {
    Table,
    UserId,
    Kind,
}

#[derive(DeriveIden)]
enum DevicePairings {
    Table,
    DeviceId,
    Kind,
}

/// The data-preservation check, shared by the SQLite unit test below and its Postgres twin
/// in `integration_pg.rs`: seed a printer, a pairing and a job under the pre-rename schema,
/// migrate, and prove every row (and id) survived, the new `kind` is `'printer'`, and
/// deleting the device still cascades its job and pairing through the renamed parent.
#[cfg(test)]
pub(crate) mod preservation {
    use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, Statement};
    use sea_orm_migration::{MigrationName, MigratorTrait};

    use crate::entities::{
        device_pairing, paired_device,
        prelude::{DevicePairing, PairedDevice, PrintJob},
        print_job,
    };
    use crate::migrator::Migrator;

    /// `db` must be a fresh, empty database.
    pub(crate) async fn check(db: &DatabaseConnection) {
        use sea_orm::ColumnTrait;
        use sea_orm_migration::prelude::{Alias, Expr, Query};

        let before = Migrator::migrations()
            .iter()
            .position(|m| m.name() == super::Migration.name())
            .expect("migration registered");
        Migrator::up(db, Some(u32::try_from(before).expect("count")))
            .await
            .expect("migrate to the printer schema");

        let backend = db.get_database_backend();
        let now = chrono::Utc::now();
        let insert =
            |table: &str, cols: &[&str], values: Vec<sea_orm_migration::prelude::SimpleExpr>| {
                let mut q = Query::insert();
                q.into_table(Alias::new(table))
                    .columns(cols.iter().map(|c| Alias::new(*c)))
                    .values_panic(values);
                backend.build(&q)
            };
        let user_id = crate::test_support::insert_user(db, "keep@example.com").await;
        db.execute(insert(
            "printers",
            &["id", "user_id", "name", "token_hash", "created_at"],
            vec![
                Expr::value(7),
                Expr::value(user_id),
                Expr::value("Desk printer"),
                Expr::value("hash-7"),
                Expr::value(now),
            ],
        ))
        .await
        .expect("printer");
        db.execute(insert(
            "printer_pairings",
            &[
                "id",
                "device_secret_hash",
                "user_code_hash",
                "created_at",
                "expires_at",
                "user_id",
                "printer_id",
                "approved_at",
            ],
            vec![
                Expr::value(3),
                Expr::value("secret-3"),
                Expr::value("code-3"),
                Expr::value(now),
                Expr::value(now),
                Expr::value(user_id),
                Expr::value(7),
                Expr::value(now),
            ],
        ))
        .await
        .expect("pairing");
        db.execute(insert(
            "print_jobs",
            &[
                "id",
                "printer_id",
                "user_id",
                "title",
                "status",
                "copies",
                "width",
                "height",
                "created_at",
            ],
            vec![
                Expr::value(11),
                Expr::value(7),
                Expr::value(user_id),
                Expr::value("Job"),
                Expr::value("queued"),
                Expr::value(1),
                Expr::value(384),
                Expr::value(1),
                Expr::value(now),
            ],
        ))
        .await
        .expect("job");

        Migrator::up(db, None).await.expect("migrate the rest");

        let device = PairedDevice::find_by_id(7)
            .one(db)
            .await
            .expect("read")
            .expect("device kept");
        assert_eq!(device.user_id, user_id);
        assert_eq!(device.name, "Desk printer");
        assert_eq!(device.token_hash.as_deref(), Some("hash-7"));
        assert_eq!(device.kind, "printer");
        let pairing = DevicePairing::find_by_id(3)
            .one(db)
            .await
            .expect("read")
            .expect("pairing kept");
        assert_eq!(pairing.device_id, Some(7));
        assert_eq!(pairing.kind, "printer");
        let job = PrintJob::find_by_id(11)
            .one(db)
            .await
            .expect("read")
            .expect("job kept");
        assert_eq!(job.printer_id, 7);

        if backend == sea_orm::DatabaseBackend::Sqlite {
            let broken = db
                .query_all(Statement::from_string(backend, "PRAGMA foreign_key_check"))
                .await
                .expect("fk check");
            assert!(broken.is_empty(), "dangling foreign keys after the rename");
        }

        // The cascades still run through the renamed parent.
        PairedDevice::delete_by_id(7)
            .exec(db)
            .await
            .expect("delete");
        assert!(
            PrintJob::find()
                .filter(print_job::Column::PrinterId.eq(7))
                .one(db)
                .await
                .expect("read")
                .is_none()
        );
        assert!(
            DevicePairing::find()
                .filter(device_pairing::Column::DeviceId.eq(7))
                .one(db)
                .await
                .expect("read")
                .is_none()
        );
        let _ = paired_device::Column::Kind;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_rename_keeps_every_printer_row_on_sqlite() {
        let mut opts = crate::db::connect_options("sqlite::memory:");
        opts.max_connections(1).min_connections(1);
        let db = sea_orm::Database::connect(opts).await.expect("connect");
        preservation::check(&db).await;
    }

    #[tokio::test]
    async fn applies_and_rolls_back_on_sqlite() {
        let db = crate::test_support::migrated_memory_db().await;
        let manager = SchemaManager::new(&db);
        // `m…106`, `m…105` and `m…104` hang off the renamed table; take them down first, like the
        // chain would.
        super::super::m20240101_000106_create_life_device_proposals::Migration
            .down(&manager)
            .await
            .expect("down 106");
        super::super::m20240101_000105_create_card_display_states::Migration
            .down(&manager)
            .await
            .expect("down 105");
        super::super::m20240101_000104_create_life_device_changes::Migration
            .down(&manager)
            .await
            .expect("down 104");
        Migration.down(&manager).await.expect("down");
        assert!(manager.has_table("printers").await.unwrap());
        assert!(
            manager
                .has_column("printer_pairings", "printer_id")
                .await
                .unwrap()
        );
        assert!(!manager.has_table("paired_devices").await.unwrap());
        Migration.up(&manager).await.expect("up");
        assert!(manager.has_column("paired_devices", "kind").await.unwrap());
        assert!(
            manager
                .has_column("device_pairings", "device_id")
                .await
                .unwrap()
        );
        assert!(
            manager
                .has_index("paired_devices", USER_KIND_INDEX)
                .await
                .unwrap()
        );
    }
}
