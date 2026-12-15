use sea_orm::entity::prelude::*;

/// SeaORM entity for the `league_matches` table — one pod (table) in one round of a league.
///
/// A match with exactly **one** player (see `league_match_players`) is a **bye**. Otherwise its
/// state is *derived* from `session_id`, never stored: no session (or one that no longer
/// exists) = pending, an active one = active, a finished one = finished — so deleting the
/// life-counter game simply returns the match to pending.
///
/// `session_id` is the `life_sessions.id` the match was started as or attached to. FK-less and
/// orphan-tolerant (deleting a tracked game must neither fail nor take the pairing with it), and
/// unique — a game counts towards at most one match. The unique index allows any number of
/// NULLs on both SQLite and Postgres.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "league_matches")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Parent `leagues.id`.
    pub league_id: i32,
    /// 1-based round number.
    pub round: i32,
    /// 1-based table number within the round.
    pub table_number: i32,
    /// The linked `life_sessions.id`, or null while pending. No FK — see the type doc.
    pub session_id: Option<i32>,
    pub created_at: DateTimeUtc,
}

/// Join metadata only — `session_id` deliberately carries no database foreign key.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::league::Entity",
        from = "Column::LeagueId",
        to = "super::league::Column::Id"
    )]
    League,
    #[sea_orm(
        belongs_to = "super::life_session::Entity",
        from = "Column::SessionId",
        to = "super::life_session::Column::Id"
    )]
    Session,
}

impl Related<super::league::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::League.def()
    }
}

impl Related<super::life_session::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Session.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
