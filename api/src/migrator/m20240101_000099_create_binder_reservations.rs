use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // ---- binder_reservations: reserved (empty) slots a set/product import left ----
        manager
            .create_table(
                Table::create()
                    .table(BinderReservations::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(BinderReservations::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(BinderReservations::BinderId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(BinderReservations::Position)
                            .integer()
                            .not_null(),
                    )
                    // Internal `cards.id`, deliberately NOT foreign-keyed (orphan-tolerant
                    // across catalog re-imports, like `binder_cards.card_id`).
                    .col(
                        ColumnDef::new(BinderReservations::CardId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(BinderReservations::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    // Deleting a binder removes its reservations.
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_binder_reservations_binder_id")
                            .from(BinderReservations::Table, BinderReservations::BinderId)
                            .to(Binders::Table, Binders::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // One reservation per slot; also leads every per-binder read (the detail's reserved
        // list, the placement's and the import's occupancy reads).
        manager
            .create_index(
                Index::create()
                    .name("idx_binder_reservations_binder_position")
                    .table(BinderReservations::Table)
                    .col(BinderReservations::BinderId)
                    .col(BinderReservations::Position)
                    .unique()
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(BinderReservations::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum BinderReservations {
    Table,
    Id,
    BinderId,
    Position,
    CardId,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Binders {
    Table,
    Id,
}
