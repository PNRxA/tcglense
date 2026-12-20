use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // A binder's optional **cover page**: how many display pockets its front cover has
        // (`0..=12`). Its copies are ordinary `binder_cards` rows at negative positions
        // (`-1..=-cover_slots`), so no other table changes. Default 0 — every existing binder
        // has no cover.
        manager
            .alter_table(
                Table::alter()
                    .table(Binders::Table)
                    .add_column(
                        ColumnDef::new(Binders::CoverSlots)
                            .integer()
                            .not_null()
                            .default(0),
                    )
                    .to_owned(),
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Binders::Table)
                    .drop_column(Binders::CoverSlots)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Binders {
    Table,
    CoverSlots,
}
