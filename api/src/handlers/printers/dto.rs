//! Wire shapes of the printer routes. The user-facing ones derive `ts_rs::TS` (the SPA's
//! generated types); the device ones are the firmware's contract, documented in
//! `docs/api-contracts.md`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    devices::store,
    entities::paired_device,
    printers::jobs::{AckStatus, JobRow, PrintJobStatus},
};

// The pairing shapes are shared by every device kind (same names, so the SPA's generated
// types are unchanged); re-exported here for the printer handlers.
pub use crate::handlers::devices::dto::{
    ApprovePairingRequest, DevicePairRequest, DevicePairResponse, DeviceTokenRequest,
    PairingPreview, PairingPreviewRequest,
};

// ---------- Device protocol ----------

/// `POST /api/printers/device/token` → `{ "status": "pending" }` or the one-time token.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum DeviceTokenResponse {
    Pending,
    Approved {
        token: String,
        printer_id: i32,
        name: String,
    },
}

#[derive(Debug, Default, Deserialize)]
pub struct NextJobQuery {
    pub wait: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct DeviceJob {
    pub id: i32,
    pub width: i32,
    pub height: i32,
    pub size: usize,
    pub copies: i32,
}

#[derive(Debug, Serialize)]
pub struct NextJobResponse {
    pub job: Option<DeviceJob>,
}

#[derive(Debug, Deserialize)]
pub struct DeviceAckRequest {
    pub status: AckStatus,
    #[serde(default)]
    pub detail: Option<String>,
}

/// A request's optional `game`: blank or absent is the default game.
pub(super) fn game_of(game: Option<&str>) -> &str {
    game.map(str::trim)
        .filter(|g| !g.is_empty())
        .unwrap_or(crate::mcp::tools::DEFAULT_GAME)
}

// ---------- The signed-in user's routes ----------

/// One paired printer. Never carries a token or its hash.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrinterInfo {
    pub id: i32,
    pub name: String,
    /// What the device reported at pairing (may be absent).
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub created_at: DateTime<Utc>,
    /// The device's last poll; `null` until it first asks for a job.
    pub last_seen_at: Option<DateTime<Utc>>,
    /// Polled within the last 60 seconds.
    pub online: bool,
}

impl PrinterInfo {
    pub fn from_model(model: paired_device::Model, now: DateTime<Utc>) -> Self {
        let online = store::is_online(&model, now);
        Self {
            id: model.id,
            name: model.name,
            model: model.model,
            firmware: model.firmware,
            created_at: model.created_at,
            last_seen_at: model.last_seen_at,
            online,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrinterList {
    pub printers: Vec<PrinterInfo>,
}

/// `PATCH /api/printers/{id}`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RenamePrinterRequest {
    pub name: String,
}

/// One print job as the owner sees it (never the raster).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintJobInfo {
    pub id: i32,
    pub title: String,
    pub card_id: Option<String>,
    pub status: PrintJobStatus,
    pub copies: i32,
    pub height: i32,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    /// The device's note on a `printed` / `failed` acknowledgement.
    pub detail: Option<String>,
}

impl PrintJobInfo {
    pub fn from_row(row: JobRow, now: DateTime<Utc>) -> Self {
        let status = row.display_status(now);
        Self {
            id: row.id,
            title: row.title,
            card_id: row.card_id,
            status,
            copies: row.copies,
            height: row.height,
            created_at: row.created_at,
            finished_at: row.finished_at,
            detail: row.detail,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintJobList {
    pub jobs: Vec<PrintJobInfo>,
}

/// `POST /api/printers/{id}/jobs`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct EnqueuePrintJobRequest {
    /// 1–100 characters (control and bidi characters are dropped).
    pub title: String,
    /// The catalog card this print is of (an external card id), if any; ≤ 64 characters.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub card_id: Option<String>,
    /// Must be exactly 384.
    pub width: i32,
    /// 1–1600 rows.
    pub height: i32,
    /// 1–10; defaults to 1.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub copies: Option<i32>,
    /// Standard base64 of the packed raster: 48 bytes a row, MSB = leftmost pixel, 1 = black;
    /// exactly `48 × height` bytes.
    pub raster: String,
}

/// `POST /api/printers/{id}/print` — print a catalog card; the server renders it.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintCardRequest {
    /// The game the card belongs to; defaults to `mtg`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub game: Option<String>,
    /// The printing's external card id (as the catalog and collection routes use it).
    pub card_id: String,
    /// 1–10; defaults to 1.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub copies: Option<i32>,
}

/// How a server-rendered card print came out.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintRenderInfo {
    /// The size step the card fit at: `regular`, or `compact` (smaller text, shorter art)
    /// for a long card.
    pub layout: String,
    /// Rows of paper (dots; 8 ≈ 1 mm).
    pub height: i32,
    /// Art crops the print has room for: the card's, or a custom token's one chosen card's.
    pub art_slots: u32,
    /// Of those, how many could not be fetched and were printed text-only.
    pub missing_art: u32,
}

impl PrintRenderInfo {
    pub fn of(print: &crate::printers::render::RenderedPrint) -> Self {
        Self {
            layout: print
                .preset
                .map_or("test", |preset| preset.as_str())
                .to_string(),
            height: i32::try_from(print.height).unwrap_or(i32::MAX),
            art_slots: u32::try_from(print.art_slots).unwrap_or(u32::MAX),
            missing_art: u32::try_from(print.missing_art).unwrap_or(u32::MAX),
        }
    }
}

/// `201` of the print route: the queued job and how the card rendered.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintCardResponse {
    pub job: PrintJobInfo,
    pub render: PrintRenderInfo,
}

/// `GET /api/printers/preview` query.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PrintPreviewQuery {
    /// The game the card belongs to; defaults to `mtg`.
    #[serde(default)]
    pub game: Option<String>,
    /// The printing's external card id.
    pub card_id: String,
}

/// Exactly the raster a print of the card would send, to draw as its preview.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintPreview {
    /// The card's name (the job title a print would get).
    pub title: String,
    /// Always 384.
    pub width: i32,
    pub height: i32,
    /// Standard base64 of the packed raster: 48 bytes a row, MSB = leftmost pixel,
    /// 1 = black; exactly `48 × height` bytes.
    pub raster: String,
    pub render: PrintRenderInfo,
}

// ---------- Slips: tabletop helpers and custom tokens ----------

/// One built-in tabletop helper slip.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct HelperSlipInfo {
    /// The stable id a print or preview names (`monarch`, `initiative`, `day_night`,
    /// `citys_blessing`, `ring`).
    pub id: String,
    pub name: String,
    /// One line on what the slip says.
    pub summary: String,
}

/// The bounds of a custom token slip's fields (characters, after control characters are
/// dropped and the ends trimmed).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CustomSlipLimits {
    pub name_max: u32,
    pub type_line_max: u32,
    pub text_max: u32,
    /// Power and toughness, each.
    pub pt_max: u32,
}

/// `GET /api/printers/slips` — what can be printed without a catalog card.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SlipCatalog {
    pub helpers: Vec<HelperSlipInfo>,
    pub custom: CustomSlipLimits,
}

/// A custom token slip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CustomSlipRequest {
    /// 1–60 characters (`Beast`, `Copy of Sol Ring`).
    pub name: String,
    /// ≤ 60 characters (`Token Creature — Beast`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub type_line: Option<String>,
    /// Rules text, ≤ 500 characters; a newline starts a paragraph (tabs and other whitespace
    /// become one space). `{T}`-style symbols (a brace body of 1–5 characters, no whitespace)
    /// and parenthesised reminder text print as on a card. Every field takes only characters
    /// the printer's font has (Latin letters and common punctuation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub text: Option<String>,
    /// ≤ 4 characters, no whitespace inside; send both power and toughness, or neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub power: Option<String>,
    /// ≤ 4 characters, no whitespace inside; send both power and toughness, or neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub toughness: Option<String>,
    /// Print a catalog card's art above the type line. Leave it out for a text-only token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub art: Option<SlipArtRequest>,
}

/// The catalog card whose art a custom token slip prints (the front face's, for a card with
/// several). A card without an image is a `422`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SlipArtRequest {
    /// The game the card belongs to; defaults to `mtg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub game: Option<String>,
    /// The printing's external card id (each printing has its own art); ≤ 64 characters.
    pub card_id: String,
}

impl CustomSlipRequest {
    fn input(&self) -> crate::printers::slips::CustomSlipInput<'_> {
        crate::printers::slips::CustomSlipInput {
            name: &self.name,
            type_line: self.type_line.as_deref(),
            text: self.text.as_deref(),
            power: self.power.as_deref(),
            toughness: self.toughness.as_deref(),
            art: self
                .art
                .as_ref()
                .map(|art| crate::printers::slips::SlipArtInput {
                    game: game_of(art.game.as_deref()),
                    card_id: &art.card_id,
                }),
        }
    }
}

/// `POST /api/printers/slips/preview` — exactly one of `helper` or `custom`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SlipRequest {
    /// A helper id from `GET /api/printers/slips`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub helper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub custom: Option<CustomSlipRequest>,
}

impl SlipRequest {
    /// The validated slip (`422` for both or neither, an unknown helper, a bad field).
    pub fn spec(&self) -> Result<crate::printers::slips::SlipSpec, crate::error::AppError> {
        crate::printers::slips::slip_spec(
            self.helper.as_deref(),
            self.custom.as_ref().map(CustomSlipRequest::input),
        )
    }
}

/// `POST /api/printers/{id}/slips` — exactly one of `helper` or `custom`, plus `copies`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintSlipRequest {
    /// A helper id from `GET /api/printers/slips`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub helper: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub custom: Option<CustomSlipRequest>,
    /// 1–10; defaults to 1.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub copies: Option<i32>,
}

impl PrintSlipRequest {
    /// The validated slip, as [`SlipRequest::spec`].
    pub fn spec(&self) -> Result<crate::printers::slips::SlipSpec, crate::error::AppError> {
        crate::printers::slips::slip_spec(
            self.helper.as_deref(),
            self.custom.as_ref().map(CustomSlipRequest::input),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A spoken print's proposal is stored as this JSON: one written before slips had art must
    /// still parse, and one without art is still written the same.
    #[test]
    fn a_slip_without_art_reads_and_writes_as_it_always_did() {
        let stored = r#"{"custom":{"name":"Beast","power":"3","toughness":"3"}}"#;
        let slip: SlipRequest = serde_json::from_str(stored).expect("parses");
        assert_eq!(slip.custom.as_ref().and_then(|c| c.art.as_ref()), None);
        assert_eq!(serde_json::to_string(&slip).expect("writes"), stored);

        // The art's game defaults, and the spec carries both.
        let with_art = r#"{"custom":{"name":"Beast","art":{"card_id":"card-1"}}}"#;
        let slip: SlipRequest = serde_json::from_str(with_art).expect("parses");
        let spec = slip.spec().expect("valid");
        let art = spec.art().expect("art");
        assert_eq!((art.game.as_str(), art.card_id.as_str()), ("mtg", "card-1"));
        assert_eq!(serde_json::to_string(&slip).expect("writes"), with_art);
    }
}
