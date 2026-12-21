use sea_orm::entity::prelude::*;

/// SeaORM entity for the `life_device_changes` table: the `change_id`s a paired life counter
/// (`crate::life_devices`) sent with its life deltas, remembered for 24 hours so a retried
/// delta is recognised and never applied twice.
///
/// Written and read only inside the life adjust core's own transaction, under the session's
/// write lock (`handlers::tools::life::events::adjust_life_with`), so applying a change and
/// remembering it are one atomic step. `session_id` / `player_id` / `event_id` are FK-less
/// on purpose (orphan-tolerant like every life link: a seat may be removed or the event
/// undone afterwards); the device FK cascades. Pruned at 24 h.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "life_device_changes")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub device_id: i32,
    /// The device's id for the change: 8–64 characters of `A–Z a–z 0–9 _ -`.
    pub change_id: String,
    pub session_id: i32,
    pub player_id: i32,
    /// The `life_events` row the change wrote (it may since have been undone).
    pub event_id: i32,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
