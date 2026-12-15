use sea_orm::entity::prelude::*;

/// SeaORM entity for the `league_match_players` table — who was paired at a match, in seat
/// order. Cascades away with its match and with its roster member (a member in any match is
/// refused deletion, so the second cascade only ever runs under a league delete).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "league_match_players")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Parent `league_matches.id`.
    pub match_id: i32,
    /// The `league_players.id` paired here.
    pub league_player_id: i32,
    /// Seat order within the match, 0-based.
    pub position: i32,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::league_match::Entity",
        from = "Column::MatchId",
        to = "super::league_match::Column::Id"
    )]
    Match,
}

impl Related<super::league_match::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Match.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
