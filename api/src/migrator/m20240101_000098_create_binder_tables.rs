use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

/// A timestamp column defaulting to now.
fn timestamp(col: impl IntoIden) -> ColumnDef {
    ColumnDef::new(col)
        .timestamp_with_time_zone()
        .not_null()
        .default(Expr::current_timestamp())
        .to_owned()
}

/// An auto-increment integer primary key.
fn id(col: impl IntoIden) -> ColumnDef {
    ColumnDef::new(col)
        .integer()
        .not_null()
        .auto_increment()
        .primary_key()
        .to_owned()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // ---- binders: a user's named, coloured slot grids ----
        manager
            .create_table(
                Table::create()
                    .table(Binders::Table)
                    .if_not_exists()
                    .col(id(Binders::Id))
                    .col(ColumnDef::new(Binders::UserId).integer().not_null())
                    .col(ColumnDef::new(Binders::Game).string().not_null())
                    .col(ColumnDef::new(Binders::Name).string().not_null())
                    .col(ColumnDef::new(Binders::Description).text().null())
                    .col(ColumnDef::new(Binders::Color).string().not_null())
                    .col(
                        ColumnDef::new(Binders::Rows)
                            .integer()
                            .not_null()
                            .default(3),
                    )
                    .col(
                        ColumnDef::new(Binders::Cols)
                            .integer()
                            .not_null()
                            .default(3),
                    )
                    // Fixed at creation: whether the slots are copies of the collection.
                    .col(ColumnDef::new(Binders::Linked).boolean().not_null())
                    .col(
                        ColumnDef::new(Binders::IsPublic)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .col(timestamp(Binders::CreatedAt))
                    .col(timestamp(Binders::UpdatedAt))
                    // Deleting a user removes their binders (and, below, every slot).
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_binders_user_id")
                            .from(Binders::Table, Binders::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // A user's binders for one game: the list, the per-game cap's count, the linked
        // allocation's scope and the containing lookup all start here.
        manager
            .create_index(
                Index::create()
                    .name("idx_binders_user_game")
                    .table(Binders::Table)
                    .col(Binders::UserId)
                    .col(Binders::Game)
                    .to_owned(),
            )
            .await?;

        // ---- binder_cards: one row per physical copy in one slot ----
        manager
            .create_table(
                Table::create()
                    .table(BinderCards::Table)
                    .if_not_exists()
                    .col(id(BinderCards::Id))
                    .col(ColumnDef::new(BinderCards::BinderId).integer().not_null())
                    .col(ColumnDef::new(BinderCards::Position).integer().not_null())
                    // Internal `cards.id`, deliberately NOT foreign-keyed (orphan-tolerant
                    // across catalog re-imports, like `deck_cards.card_id`).
                    .col(ColumnDef::new(BinderCards::CardId).integer().not_null())
                    .col(
                        ColumnDef::new(BinderCards::Foil)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .col(timestamp(BinderCards::CreatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_binder_cards_binder_id")
                            .from(BinderCards::Table, BinderCards::BinderId)
                            .to(Binders::Table, Binders::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // One copy per slot. Also leads every per-binder read (the slot list, the join from
        // a user's binders in the allocation and containing scans).
        manager
            .create_index(
                Index::create()
                    .name("idx_binder_cards_binder_position")
                    .table(BinderCards::Table)
                    .col(BinderCards::BinderId)
                    .col(BinderCards::Position)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // The card side of the allocation and containing lookups ("which slots hold this
        // card"), so the join is indexed on both sides.
        manager
            .create_index(
                Index::create()
                    .name("idx_binder_cards_card_binder")
                    .table(BinderCards::Table)
                    .col(BinderCards::CardId)
                    .col(BinderCards::BinderId)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(BinderCards::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(Binders::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Binders {
    Table,
    Id,
    UserId,
    Game,
    Name,
    Description,
    Color,
    Rows,
    Cols,
    Linked,
    IsPublic,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum BinderCards {
    Table,
    Id,
    BinderId,
    Position,
    CardId,
    Foil,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
