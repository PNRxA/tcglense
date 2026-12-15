use sea_orm::entity::prelude::*;

/// SeaORM entity for the `leagues` table.
///
/// One row per **league** (a pod or a league night series) in the leagues tool — the container
/// behind `/api/tools/{game}/leagues`. Its roster lives in `league_players`, its pairings in
/// `league_matches` / `league_match_players`, all cascading away with it. Results are never
/// stored here: they are the linked `life_sessions`' seat results, folded on read.
///
/// Single-owner like a tracked game: every league-scoped route first proves
/// `league.user_id == caller`, and a league that isn't theirs is a `404` (never `403`).
///
/// `pod_size` is the table size the pairing generator aims for; `starting_life` and `format`
/// are what a match started from the league opens its life-counter game with; the three
/// `*_points` columns are the scoring rule the standings fold applies (a bye scores a win).
/// `status` is `active` until the organiser finishes the league, which freezes its roster,
/// rounds and matches (reads still work, and reopening is a `PATCH`).
///
/// `Eq` is derivable — every column is an integer, string, or timestamp.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "leagues")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Owning user (`users.id`).
    pub user_id: i32,
    /// Game discriminator, e.g. `"mtg"`.
    pub game: String,
    pub name: String,
    /// Free-form format label (e.g. `"commander"`), mirroring `life_sessions.format`, or null.
    pub format: Option<String>,
    /// The table size pairing aims for, `2..=12`.
    pub pod_size: i32,
    /// The life total a match's game starts on.
    pub starting_life: i32,
    pub win_points: i32,
    pub draw_points: i32,
    pub loss_points: i32,
    /// `"active"` or `"finished"`.
    pub status: String,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
