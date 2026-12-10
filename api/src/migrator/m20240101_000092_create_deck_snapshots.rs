use sea_orm_migration::prelude::*;

/// Deck **snapshots** (issue #764): a deck's sections and cards frozen at one moment, so the
/// owner can see what changed since and roll the deck back.
///
/// A snapshot is immutable and only ever read whole, so its contents are one serialized,
/// versioned JSON **text** column (`payload`) rather than two child tables mirroring
/// `deck_sections`/`deck_cards` — see `docs/tradeoffs.md` §Decks. Plain `text` (not a JSON
/// column type) so the column means the same thing on SQLite and Postgres; nothing ever
/// queries inside it.
///
/// `deck_id` cascades exactly as `deck_sections`/`deck_cards` do: deleting a deck removes its
/// snapshots with it.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(DeckSnapshots::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(DeckSnapshots::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(DeckSnapshots::DeckId).integer().not_null())
                    .col(ColumnDef::new(DeckSnapshots::Label).string())
                    // `manual` (the owner took it) or `auto` (taken by the app, e.g. before a
                    // restore) — each kind has its own per-deck budget.
                    .col(ColumnDef::new(DeckSnapshots::Origin).string().not_null())
                    // Copies in the deck proper at capture time (the deck list's `card_count`
                    // grain), stored so the list never has to parse a payload.
                    .col(
                        ColumnDef::new(DeckSnapshots::CardCount)
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .col(ColumnDef::new(DeckSnapshots::Payload).text().not_null())
                    .col(
                        ColumnDef::new(DeckSnapshots::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_deck_snapshots_deck_id")
                            .from(DeckSnapshots::Table, DeckSnapshots::DeckId)
                            .to(Decks::Table, Decks::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // "A deck's snapshots, newest first" (the list, the cap count, the auto prune) is one
        // indexed range scan.
        manager
            .create_index(
                Index::create()
                    .name("idx_deck_snapshots_deck_created")
                    .table(DeckSnapshots::Table)
                    .col(DeckSnapshots::DeckId)
                    .col(DeckSnapshots::CreatedAt)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(DeckSnapshots::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum DeckSnapshots {
    Table,
    Id,
    DeckId,
    Label,
    Origin,
    CardCount,
    Payload,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Decks {
    Table,
    Id,
}
