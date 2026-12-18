//! Wire shapes of the printer routes. The user-facing ones derive `ts_rs::TS` (the SPA's
//! generated types); the device ones are the firmware's contract, documented in
//! `docs/api-contracts.md`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    entities::printer,
    printers::{
        devices,
        jobs::{AckStatus, JobRow, PrintJobStatus},
    },
};

// ---------- Device protocol ----------

/// `POST /api/printers/device/pair` — what the device says about itself (both optional).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct DevicePairRequest {
    pub model: Option<String>,
    pub firmware: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DevicePairResponse {
    pub device_secret: String,
    pub user_code: String,
    pub verification_url: String,
    pub expires_in: i64,
    pub interval: i64,
}

#[derive(Debug, Deserialize)]
pub struct DeviceTokenRequest {
    pub device_secret: String,
}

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

#[derive(Debug, Default, Deserialize)]
pub struct RasterQuery {
    pub offset: Option<u64>,
    pub limit: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct DeviceAckRequest {
    pub status: AckStatus,
    #[serde(default)]
    pub detail: Option<String>,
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
    pub fn from_model(model: printer::Model, now: DateTime<Utc>) -> Self {
        let online = devices::is_online(&model, now);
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

/// `POST /api/printers/pairing/preview`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PairingPreviewRequest {
    /// The code the printer shows (`ABCD-EFGH`; case, `-` and spaces ignored).
    pub code: String,
}

/// What the approval page shows about the device before the user approves it.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PairingPreview {
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// `POST /api/printers/pairing/approve`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ApprovePairingRequest {
    pub code: String,
    /// 1–40 characters (control and bidi characters are dropped).
    pub name: String,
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
    /// Art crops the card has.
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
