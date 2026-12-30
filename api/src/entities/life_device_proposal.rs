use sea_orm::entity::prelude::*;

/// SeaORM entity for the `life_device_proposals` table: what the print assistant proposed to
/// one paired life counter, all that device's token may print
/// (`crate::life_devices::proposals`, its one reader and writer). Exactly one of `card_id` and
/// `slip` is set. Never the words that were spoken.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "life_device_proposals")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub device_id: i32,
    /// The id the device is given: random, unique per device.
    pub proposal_id: String,
    /// A catalog card's external id, in the device's game.
    pub card_id: Option<String>,
    /// A text slip: `handlers::printers::dto::SlipRequest` as JSON.
    #[sea_orm(column_type = "Text", nullable)]
    pub slip: Option<String>,
    /// The print job it became (the job row itself is deleted after a day). `None` = not
    /// printed yet.
    pub job_id: Option<i32>,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
