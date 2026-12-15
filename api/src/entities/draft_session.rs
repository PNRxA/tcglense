use sea_orm::entity::prelude::*;

/// SeaORM entity for the `draft_sessions` table: one **booster draft** against server-side
/// bots — the container behind `/api/tools/{game}/draft/sessions`.
///
/// A session is the caller's own (`user_id`; a foreign id is a `404`, never a `403`). The
/// product is snapshotted by its **external** id and name — booster table row ids are rebuilt
/// with every sealed sync, so nothing here points into them — and `seed` replays the packs
/// the opener dealt. The live table (every seat's current pack, unopened packs and picks, as
/// internal card ids + finish) is one versioned JSON **text** column, `state`, read and
/// written whole by the pure engine in [`crate::draft`]; `round`, `pick_number` and
/// `status` are columns because the list and the optimistic pick check read them.
/// `deck_id` links the deck the draft was last saved as — FK-less and orphan-tolerant,
/// like the life counter's seat links.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "draft_sessions")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Owning user (`users.id`, cascades).
    pub user_id: i32,
    /// Game discriminator, e.g. `"mtg"`.
    pub game: String,
    /// The drafted product's external id (`products.external_id`).
    pub product_id: String,
    /// The product's name when the draft was opened.
    pub product_name: String,
    /// The opener seed (an unsigned 32-bit value, stored widened).
    pub seed: i64,
    /// Seats at the table, the user's included (2–8).
    pub players: i32,
    /// Packs each seat opens = rounds (1–6).
    pub packs_per_player: i32,
    /// `drafting` or `complete`.
    pub status: String,
    /// 1-based current round.
    pub round: i32,
    /// 1-based number of the user's next pick across the whole draft; a pick request must
    /// name it (optimistic concurrency).
    pub pick_number: i32,
    /// JSON: the engine's `TableState`.
    pub state: String,
    /// The deck this draft was last saved as, or null. FK-less.
    pub deck_id: Option<i32>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
