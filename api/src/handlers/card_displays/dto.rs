//! Wire shapes of the card-display routes. The device ones are the firmware's contract
//! (`docs/api-contracts.md#card-display-device-protocol`); the signed-in user's ones derive
//! `ts_rs::TS` (the SPA's generated types).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::card_displays::{
    panel::Panel,
    states::{CardDisplayShownStatus, Shown},
};

// ---------- Device protocol ----------

/// `POST /api/card-displays/device/token` → `{ "status": "pending" }` or the one-time token.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum CardDisplayTokenResponse {
    Pending,
    Approved {
        token: String,
        device_id: i32,
        name: String,
    },
}

/// `GET /api/card-displays/device/state?…`. The panel fields are read as text so that a
/// malformed one is the contract's `422` (and a malformed `battery` ignored), not the query
/// extractor's `400`.
#[derive(Debug, Default, Deserialize)]
pub struct StateQuery {
    pub width: Option<String>,
    pub height: Option<String>,
    pub bits: Option<String>,
    pub rotation: Option<String>,
    pub have: Option<String>,
    pub wait: Option<u64>,
    pub battery: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct StateResponse {
    pub version: String,
    /// `None` = nothing to show.
    pub frame: Option<Frame>,
    pub next_check_seconds: u32,
}

#[derive(Debug, Serialize)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bits: u32,
    pub size: usize,
}

/// `POST /api/card-displays/device/frames/{version}/ack`.
#[derive(Debug, Deserialize)]
pub struct FrameAckRequest {
    pub status: CardDisplayShownStatus,
    #[serde(default)]
    pub detail: Option<String>,
}

// ---------- The signed-in user's routes ----------

/// The panel a display described on its last check-in.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CardDisplayPanel {
    /// The raster's width and height in the panel's native scan order.
    pub width: u32,
    pub height: u32,
    /// Grey depth: 1 or 2 bits per pixel.
    pub bits: u32,
    /// Degrees clockwise from the upright card to the native raster: 0, 90, 180 or 270.
    pub rotation: u32,
}

impl From<Panel> for CardDisplayPanel {
    fn from(panel: Panel) -> Self {
        Self {
            width: panel.width,
            height: panel.height,
            bits: panel.bits,
            rotation: panel.rotation,
        }
    }
}

/// The card a display should be showing.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CardDisplayCurrent {
    pub game: String,
    /// The printing's external card id.
    pub card_id: String,
    /// 0-based; 0 is the card itself, or a multi-faced card's front.
    pub face: i32,
    /// The card's name — its `card_id` if the catalog no longer has the printing, whose
    /// `set_code` and `collector_number` are then empty.
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub sent_at: DateTime<Utc>,
    /// On the display once `shown` names this same version with status `shown`.
    pub version: String,
}

/// The display's last report on a version that was current when it reported.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CardDisplayShown {
    pub version: String,
    pub status: CardDisplayShownStatus,
    pub at: DateTime<Utc>,
    pub detail: Option<String>,
}

impl From<Shown> for CardDisplayShown {
    fn from(shown: Shown) -> Self {
        Self {
            version: shown.version,
            status: shown.status,
            at: shown.at,
            detail: shown.detail,
        }
    }
}

/// One paired card display. Never carries a token or its hash.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CardDisplayInfo {
    pub id: i32,
    pub name: String,
    /// What the device reported at pairing (may be absent).
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub created_at: DateTime<Utc>,
    /// The display's last check-in; `null` before the first.
    pub last_seen_at: Option<DateTime<Utc>>,
    /// Seen within the last 60 seconds. A healthy display sleeps between check-ins, so this is
    /// usually `false`.
    pub online: bool,
    /// `null` before the first check-in.
    pub panel: Option<CardDisplayPanel>,
    /// 0–100; `null` when the display has never reported one.
    pub battery_percent: Option<i32>,
    /// `null` when there is nothing to show.
    pub current: Option<CardDisplayCurrent>,
    pub shown: Option<CardDisplayShown>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CardDisplayList {
    pub displays: Vec<CardDisplayInfo>,
}

/// `PATCH /api/card-displays/{id}`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RenameCardDisplayRequest {
    /// 1–40 characters (control and bidi characters are dropped).
    pub name: String,
}

/// `PUT /api/card-displays/{id}/card`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SendDisplayCardRequest {
    pub game: String,
    /// The printing's external card id.
    pub card_id: String,
    /// 0-based face of a multi-faced card; the front (0) when absent.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub face: Option<i32>,
}

/// `GET /api/card-displays/{id}/preview` — with no `card_id`, the display's current card.
#[derive(Debug, Default, Deserialize)]
pub struct CardDisplayPreviewQuery {
    pub game: Option<String>,
    pub card_id: Option<String>,
    pub face: Option<i32>,
}

/// Exactly the raster the display would be sent, to draw as its preview.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CardDisplayPreview {
    /// The raster's dimensions, in the panel's native scan order.
    pub width: u32,
    pub height: u32,
    pub bits: u32,
    /// The raster is the upright image turned clockwise by this many degrees; turn it back
    /// to draw it.
    pub rotation: u32,
    /// The upright image's dimensions: `width`/`height`, swapped for a quarter turn.
    pub upright_width: u32,
    pub upright_height: u32,
    /// Standard base64 of the packed raster: rows padded to whole bytes, most significant bits
    /// = leftmost pixel, values are darkness (0 = white, 1 or 3 = black).
    pub raster: String,
}
