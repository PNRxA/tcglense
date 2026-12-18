use sea_orm::entity::prelude::*;

/// SeaORM entity for the `printers` table: a thermal token printer paired to one account
/// (`crate::printers`).
///
/// A row is created when the user approves a pairing code; `token_hash` stays NULL until
/// the device exchanges its pairing secret for its `tcgp_` token (the SHA-256 hex of which
/// is stored here — the plaintext never is). Unpairing deletes the row, which kills the
/// token at once. `last_seen_at` is stamped by the device's job poll.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "printers")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub user_id: i32,
    /// The user's label (1–40 characters, control/bidi characters stripped).
    pub name: String,
    /// What the device reported at pairing (`model` / `firmware`, ≤ 40 characters each).
    pub model: Option<String>,
    pub firmware: Option<String>,
    #[sea_orm(unique)]
    pub token_hash: Option<String>,
    pub created_at: DateTimeUtc,
    pub last_seen_at: Option<DateTimeUtc>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
