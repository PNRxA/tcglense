use sea_orm_migration::prelude::*;

/// Tagger **oracle** tags (issue #760) — the `otag:` / `oracletag:` / `function:` search
/// filters: the twin of `m..063`'s art-tag tables, keyed on the card's gameplay identity
/// (`oracle_id`) instead of its artwork, with `m..066`'s transpose index created up front.
///
/// Both sides of the search's semi-join are indexed (the `docs/invariants.md` § Search and
/// indexes rule — `art:` took 86 s in production before `m..068` gave the card side one):
/// the mapping side by this migration's `(game, tag_slug, oracle_id)` unique index, the
/// `cards` side by `m..009`'s long-standing `idx_cards_game_oracle_id (game, oracle_id)`,
/// which the card-detail "other printings" lookup already rides — so no `cards` index here.
///
/// Fresh tables, so plain `CREATE INDEX` on empty tables needs none of `m..066`/`m..068`'s
/// `statement_timeout` care.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Tag metadata: one row per Tagger oracle tag. Powers the tag lookup / browser;
        // the search itself hits `card_oracle_tags` below.
        manager
            .create_table(
                Table::create()
                    .table(OracleTags::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(OracleTags::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(OracleTags::Game).string().not_null())
                    // The tag's stable Tagger UUID — slugs may drift as the community
                    // renames tags; this is the durable identity across refreshes.
                    .col(ColumnDef::new(OracleTags::ScryfallId).string().not_null())
                    .col(ColumnDef::new(OracleTags::Slug).string().not_null())
                    .col(ColumnDef::new(OracleTags::Label).string().not_null())
                    // Community descriptions can be long, so `text` rather than VARCHAR.
                    .col(ColumnDef::new(OracleTags::Description).text())
                    .col(
                        ColumnDef::new(OracleTags::TaggingsCount)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(OracleTags::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    .to_owned(),
            )
            .await?;

        // Lookup by `(game, slug)`; unique as defence in depth (the ingest already drops
        // duplicate slugs while parsing), exactly as `idx_art_tags_game_slug`.
        manager
            .create_index(
                Index::create()
                    .name("idx_oracle_tags_game_slug")
                    .table(OracleTags::Table)
                    .col(OracleTags::Game)
                    .col(OracleTags::Slug)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // Tag → gameplay identity mapping, hierarchy-expanded at ingest so `otag:`
        // compiles to a single indexed EXISTS probe. `id` is big_integer for the same
        // reason as `card_art_tags.id`: the wholesale rebuild re-inserts every row on each
        // changed tick, which would exhaust a 32-bit Postgres sequence within years.
        manager
            .create_table(
                Table::create()
                    .table(CardOracleTags::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(CardOracleTags::Id)
                            .big_integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(CardOracleTags::Game).string().not_null())
                    // Denormalized from `oracle_tags.slug` so the search EXISTS needs no
                    // join; the wholesale rebuild self-corrects slug drift.
                    .col(ColumnDef::new(CardOracleTags::TagSlug).string().not_null())
                    // Joins to `cards.oracle_id`. Not a foreign key — like `card_rulings`,
                    // the table is separately refreshed.
                    .col(ColumnDef::new(CardOracleTags::OracleId).string().not_null())
                    .to_owned(),
            )
            .await?;

        // The search's probe shape: `EXISTS (… WHERE game = ? AND tag_slug = ? AND
        // oracle_id = cards.oracle_id)` — a point lookup. Unique doubles as a defence
        // against double-inserted pairs.
        manager
            .create_index(
                Index::create()
                    .name("idx_card_oracle_tags_game_slug_oracle")
                    .table(CardOracleTags::Table)
                    .col(CardOracleTags::Game)
                    .col(CardOracleTags::TagSlug)
                    .col(CardOracleTags::OracleId)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // The transpose — every tag on one card (`/cards/{id}/oracle-tags`). Three
        // columns, covering, for `m..066`'s reason: SQLite never runs `ANALYZE` here, so
        // a non-covering `(game, oracle_id)` loses to the covering search index above and
        // the planner index-only-scans the whole `game` partition instead.
        manager
            .create_index(
                Index::create()
                    .name("idx_card_oracle_tags_game_oracle")
                    .table(CardOracleTags::Table)
                    .col(CardOracleTags::Game)
                    .col(CardOracleTags::OracleId)
                    .col(CardOracleTags::TagSlug)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(CardOracleTags::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(OracleTags::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum OracleTags {
    Table,
    Id,
    Game,
    ScryfallId,
    Slug,
    Label,
    Description,
    TaggingsCount,
    CreatedAt,
}

#[derive(DeriveIden)]
enum CardOracleTags {
    Table,
    Id,
    Game,
    TagSlug,
    OracleId,
}
