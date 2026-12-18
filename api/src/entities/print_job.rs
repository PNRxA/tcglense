use sea_orm::entity::prelude::*;

/// SeaORM entity for the `print_jobs` table: one raster queued for one paired printer
/// (`crate::printers::jobs`).
///
/// `status` is one of `queued` / `sent` / `printed` / `failed` / `expired` / `canceled`
/// (`crate::printers::jobs::JobStatus`). `raster` is the packed 1-bit image (48 bytes per
/// row, `height` rows) and is set to NULL as soon as the job reaches a terminal state.
/// `user_id` is the owner (the printer's user at enqueue time), kept for the cascade.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "print_jobs")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub printer_id: i32,
    pub user_id: i32,
    pub title: String,
    pub card_id: Option<String>,
    pub status: String,
    pub copies: i32,
    pub width: i32,
    pub height: i32,
    pub raster: Option<Vec<u8>>,
    pub detail: Option<String>,
    pub created_at: DateTimeUtc,
    pub sent_at: Option<DateTimeUtc>,
    pub finished_at: Option<DateTimeUtc>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
