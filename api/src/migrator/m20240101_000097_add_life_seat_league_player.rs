use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Which league roster member (`league_players.id`) sits in a life-counter seat — the
        // link the league standings fold reads a finished game's results through. Written only
        // by the leagues module (starting or attaching a match), never by a life-seat route,
        // and never copied by a rematch.
        //
        // FK-less and orphan-tolerant like `deck_id`: deleting a league must not fail or touch
        // the games it counted (the league delete clears the links it made, but a stale one
        // would simply resolve to no member).
        manager
            .alter_table(
                Table::alter()
                    .table(LifeSessionPlayers::Table)
                    .add_column(
                        ColumnDef::new(LifeSessionPlayers::LeaguePlayerId)
                            .integer()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;

        // Backs clearing a deleted league's links in one indexed UPDATE.
        manager
            .create_index(
                Index::create()
                    .name("idx_life_session_players_league_player_id")
                    .table(LifeSessionPlayers::Table)
                    .col(LifeSessionPlayers::LeaguePlayerId)
                    .to_owned(),
            )
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name("idx_life_session_players_league_player_id")
                    .table(LifeSessionPlayers::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(LifeSessionPlayers::Table)
                    .drop_column(LifeSessionPlayers::LeaguePlayerId)
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum LifeSessionPlayers {
    Table,
    LeaguePlayerId,
}
