use sea_orm::entity::prelude::*;

/// SeaORM entity for the `league_players` table — a league's **roster**.
///
/// One row per member. A member has **no `user_id`** (it hangs off `league_id`), so every
/// member-scoped route loads the parent league first to prove ownership, exactly like a life
/// seat.
///
/// `name_key` is the trimmed, lowercased `name` — the case-insensitive identity a unique index
/// enforces per league (and what attaching a life-counter game matches seat names against),
/// kept as a column so the rule holds the same way on SQLite and Postgres.
///
/// `deck_id` / `commander_card_id` are the member's **default** deck — what a match started
/// from the league seats them with. The same mutually exclusive pair as a life seat, and FK-less
/// and orphan-tolerant for the same reasons: a deleted deck or a re-imported card reads as no
/// default rather than failing.
///
/// A `dropped` member keeps their record and their past matches but is skipped by pairing.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "league_players")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Parent `leagues.id`.
    pub league_id: i32,
    /// Roster order, 0-based — the last standings tiebreak.
    pub position: i32,
    pub name: String,
    /// `name` trimmed + lowercased: the per-league unique key.
    pub name_key: String,
    /// One of the owner's `decks.id`, or null. No FK — see the type doc.
    pub deck_id: Option<i32>,
    /// A `cards.id` (the commander), or null. No FK — see the type doc.
    pub commander_card_id: Option<i32>,
    pub dropped: bool,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
