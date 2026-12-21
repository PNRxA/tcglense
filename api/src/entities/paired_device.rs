use sea_orm::entity::prelude::*;

/// SeaORM entity for the `paired_devices` table: a physical device paired to one account
/// (`crate::devices`) — a thermal printer (`kind = 'printer'`, `crate::printers`), a life
/// counter (`kind = 'life_counter'`, `crate::life_devices`) or an e-paper card display
/// (`kind = 'card_display'`, `crate::card_displays`). The table was `printers`
/// until the second kind arrived; existing ids were kept (migration `m…103`).
///
/// A row is created when the user approves a pairing code; `token_hash` stays NULL until
/// the device exchanges its pairing secret for its token (`tcgp_…` / `tcgd_…` / `tcge_…`, by kind —
/// the SHA-256 hex of which is stored here, the plaintext never is). Unpairing deletes the
/// row, which kills the token at once. `last_seen_at` is stamped by the device's polls.
///
/// Every query names its `kind` (`crate::devices::store`), so one kind's token, list or id
/// never reaches another's routes.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "paired_devices")]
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
    /// `crate::devices::DeviceKind::slug` — `printer`, `life_counter` or `card_display`.
    pub kind: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
