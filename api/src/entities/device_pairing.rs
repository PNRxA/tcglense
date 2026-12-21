use sea_orm::entity::prelude::*;

/// SeaORM entity for the `device_pairings` table: one device-initiated pairing request
/// (`crate::devices::pairing`), for one device kind. The table was `printer_pairings` (and
/// `device_id` was `printer_id`) until the second kind arrived (migration `m…103`).
///
/// The device opens it (`POST /api/<kind>/device/pair`) and keeps the `device_secret`;
/// the user types the short `user_code` into the SPA. Both are stored as SHA-256 hex only.
/// Approval sets `user_id` + `device_id` + `approved_at` (and re-arms `expires_at` as the
/// exchange window); the device's one successful token exchange sets `exchanged_at`. A code
/// or secret only ever matches on its own kind's routes.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "device_pairings")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    #[sea_orm(unique)]
    pub device_secret_hash: String,
    #[sea_orm(unique)]
    pub user_code_hash: String,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub created_at: DateTimeUtc,
    pub expires_at: DateTimeUtc,
    pub user_id: Option<i32>,
    pub device_id: Option<i32>,
    pub approved_at: Option<DateTimeUtc>,
    pub exchanged_at: Option<DateTimeUtc>,
    /// `crate::devices::DeviceKind::slug` of the device this pairing is for.
    pub kind: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
