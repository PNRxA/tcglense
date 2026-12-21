use sea_orm::entity::prelude::*;

/// SeaORM entity for the `card_display_states` table: one paired card display's current card
/// (`crate::card_displays`), the panel it last reported and what it last said it shows.
///
/// One row per display, created lazily; a display with no row has nothing to show and has
/// never polled. The current card is an intent (`game`, `card_id`, `face`, `sent_at` — all
/// set or all NULL), never pixels. The device FK cascades. Read and written only through
/// `crate::card_displays::states`, bar the deletes in `crate::devices::store`.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "card_display_states")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub device_id: i32,
    /// The panel the device described on its last state poll (all four set, or all NULL
    /// before the first).
    pub panel_width: Option<i32>,
    pub panel_height: Option<i32>,
    pub panel_bits: Option<i32>,
    pub panel_rotation: Option<i32>,
    pub game: Option<String>,
    /// The external card id (FK-less, like every card reference).
    pub card_id: Option<String>,
    /// 0-based; `0` is the card itself, or a multi-faced card's front.
    pub face: Option<i32>,
    pub sent_at: Option<DateTimeUtc>,
    /// Bumped by every send, and by a clear that removes a card.
    pub revision: i64,
    /// The device's last report on a version that was current when it reported.
    pub shown_version: Option<String>,
    pub shown_at: Option<DateTimeUtc>,
    /// `shown` or `failed`.
    pub shown_status: Option<String>,
    pub shown_detail: Option<String>,
    pub battery_percent: Option<i32>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
