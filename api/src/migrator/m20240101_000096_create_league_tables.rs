use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

/// A timestamp column defaulting to now (the life-counter tables' shape).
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
        // ---- leagues: one pod / league series ----
        manager
            .create_table(
                Table::create()
                    .table(Leagues::Table)
                    .if_not_exists()
                    .col(id(Leagues::Id))
                    .col(ColumnDef::new(Leagues::UserId).integer().not_null())
                    .col(ColumnDef::new(Leagues::Game).string().not_null())
                    .col(ColumnDef::new(Leagues::Name).string().not_null())
                    .col(ColumnDef::new(Leagues::Format).string().null())
                    .col(
                        ColumnDef::new(Leagues::PodSize)
                            .integer()
                            .not_null()
                            .default(4),
                    )
                    .col(
                        ColumnDef::new(Leagues::StartingLife)
                            .integer()
                            .not_null()
                            .default(40),
                    )
                    .col(
                        ColumnDef::new(Leagues::WinPoints)
                            .integer()
                            .not_null()
                            .default(3),
                    )
                    .col(
                        ColumnDef::new(Leagues::DrawPoints)
                            .integer()
                            .not_null()
                            .default(1),
                    )
                    .col(
                        ColumnDef::new(Leagues::LossPoints)
                            .integer()
                            .not_null()
                            .default(0),
                    )
                    .col(
                        ColumnDef::new(Leagues::Status)
                            .string()
                            .not_null()
                            .default("active"),
                    )
                    .col(timestamp(Leagues::CreatedAt))
                    .col(timestamp(Leagues::UpdatedAt))
                    // Deleting a user removes their leagues (and, through the cascades below,
                    // every roster row and pairing — never the life-counter games themselves).
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_leagues_user_id")
                            .from(Leagues::Table, Leagues::UserId)
                            .to(Users::Table, Users::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // A user's leagues for one game (the list, and the per-game cap's count).
        manager
            .create_index(
                Index::create()
                    .name("idx_leagues_user_game")
                    .table(Leagues::Table)
                    .col(Leagues::UserId)
                    .col(Leagues::Game)
                    .to_owned(),
            )
            .await?;

        // ---- league_players: the roster ----
        manager
            .create_table(
                Table::create()
                    .table(LeaguePlayers::Table)
                    .if_not_exists()
                    .col(id(LeaguePlayers::Id))
                    .col(ColumnDef::new(LeaguePlayers::LeagueId).integer().not_null())
                    .col(ColumnDef::new(LeaguePlayers::Position).integer().not_null())
                    .col(ColumnDef::new(LeaguePlayers::Name).string().not_null())
                    .col(ColumnDef::new(LeaguePlayers::NameKey).string().not_null())
                    // FK-less and orphan-tolerant, like `life_session_players.deck_id` /
                    // `commander_card_id`: a member's default deck being deleted (or a card
                    // re-imported away) must not fail or take the roster with it.
                    .col(ColumnDef::new(LeaguePlayers::DeckId).integer().null())
                    .col(
                        ColumnDef::new(LeaguePlayers::CommanderCardId)
                            .integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(LeaguePlayers::Dropped)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .col(timestamp(LeaguePlayers::CreatedAt))
                    .col(timestamp(LeaguePlayers::UpdatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_league_players_league_id")
                            .from(LeaguePlayers::Table, LeaguePlayers::LeagueId)
                            .to(Leagues::Table, Leagues::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // One member per (case-insensitive) name per league — `name_key` is the lowercased
        // trimmed name, so the rule needs no expression index and reads the same on both
        // backends. It also leads the roster read.
        manager
            .create_index(
                Index::create()
                    .name("idx_league_players_league_name_key")
                    .table(LeaguePlayers::Table)
                    .col(LeaguePlayers::LeagueId)
                    .col(LeaguePlayers::NameKey)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // ---- league_matches: one pod in a round (or a bye) ----
        manager
            .create_table(
                Table::create()
                    .table(LeagueMatches::Table)
                    .if_not_exists()
                    .col(id(LeagueMatches::Id))
                    .col(ColumnDef::new(LeagueMatches::LeagueId).integer().not_null())
                    .col(ColumnDef::new(LeagueMatches::Round).integer().not_null())
                    .col(
                        ColumnDef::new(LeagueMatches::TableNumber)
                            .integer()
                            .not_null(),
                    )
                    // FK-less and orphan-tolerant: deleting the life-counter game returns the
                    // match to pending rather than failing or deleting the pairing.
                    .col(ColumnDef::new(LeagueMatches::SessionId).integer().null())
                    .col(timestamp(LeagueMatches::CreatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_league_matches_league_id")
                            .from(LeagueMatches::Table, LeagueMatches::LeagueId)
                            .to(Leagues::Table, Leagues::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // The detail read walks a league's matches round by round.
        manager
            .create_index(
                Index::create()
                    .name("idx_league_matches_league_round")
                    .table(LeagueMatches::Table)
                    .col(LeagueMatches::LeagueId)
                    .col(LeagueMatches::Round)
                    .to_owned(),
            )
            .await?;

        // A game counts towards at most one match. Both SQLite and Postgres let a unique index
        // hold any number of NULLs, so every pending match coexists. It also backs the life
        // detail's "which league is this game in" lookup.
        manager
            .create_index(
                Index::create()
                    .name("idx_league_matches_session_id")
                    .table(LeagueMatches::Table)
                    .col(LeagueMatches::SessionId)
                    .unique()
                    .to_owned(),
            )
            .await?;

        // ---- league_match_players: who sits at a match ----
        manager
            .create_table(
                Table::create()
                    .table(LeagueMatchPlayers::Table)
                    .if_not_exists()
                    .col(id(LeagueMatchPlayers::Id))
                    .col(
                        ColumnDef::new(LeagueMatchPlayers::MatchId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(LeagueMatchPlayers::LeaguePlayerId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(LeagueMatchPlayers::Position)
                            .integer()
                            .not_null(),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_league_match_players_match_id")
                            .from(LeagueMatchPlayers::Table, LeagueMatchPlayers::MatchId)
                            .to(LeagueMatches::Table, LeagueMatches::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_league_match_players_league_player_id")
                            .from(
                                LeagueMatchPlayers::Table,
                                LeagueMatchPlayers::LeaguePlayerId,
                            )
                            .to(LeaguePlayers::Table, LeaguePlayers::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // A match's players in seat order.
        manager
            .create_index(
                Index::create()
                    .name("idx_league_match_players_match_position")
                    .table(LeagueMatchPlayers::Table)
                    .col(LeagueMatchPlayers::MatchId)
                    .col(LeagueMatchPlayers::Position)
                    .to_owned(),
            )
            .await?;

        // "Is this member in any match?" (the roster delete's refusal) and the FK cascade.
        manager
            .create_index(
                Index::create()
                    .name("idx_league_match_players_league_player_id")
                    .table(LeagueMatchPlayers::Table)
                    .col(LeagueMatchPlayers::LeaguePlayerId)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Children first — the FKs point up at the league.
        manager
            .drop_table(Table::drop().table(LeagueMatchPlayers::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(LeagueMatches::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(LeaguePlayers::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(Leagues::Table).to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Leagues {
    Table,
    Id,
    UserId,
    Game,
    Name,
    Format,
    PodSize,
    StartingLife,
    WinPoints,
    DrawPoints,
    LossPoints,
    Status,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum LeaguePlayers {
    Table,
    Id,
    LeagueId,
    Position,
    Name,
    NameKey,
    DeckId,
    CommanderCardId,
    Dropped,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum LeagueMatches {
    Table,
    Id,
    LeagueId,
    Round,
    TableNumber,
    SessionId,
    CreatedAt,
}

#[derive(DeriveIden)]
enum LeagueMatchPlayers {
    Table,
    Id,
    MatchId,
    LeaguePlayerId,
    Position,
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}
