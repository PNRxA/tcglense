use sea_orm::entity::prelude::*;

/// SeaORM entity for the `play_assistant_tombstones` table.
///
/// A **seal tombstone**: the account's AI assistant gave up its seat in this room's lobby through
/// the MCP `leave_play_room` tool. The deck seal (`handlers::tools::play::seal`) keeps sealing
/// the room's other seats' decks for that account while the room is still a lobby — otherwise
/// leave, read the user's deck, join again would lift it at will. A child of its room (FK
/// `ON DELETE CASCADE`); a re-join deletes it; one per (room, account).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "play_assistant_tombstones")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub room_id: i32,
    /// The account whose assistant left.
    pub user_id: i32,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::play_room::Entity",
        from = "Column::RoomId",
        to = "super::play_room::Column::Id"
    )]
    Room,
}

impl Related<super::play_room::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Room.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
