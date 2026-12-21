//! The pairing wire shapes, identical for every device kind. The device ones are the
//! firmware contracts (`docs/api-contracts.md`, thermal-printer, life-counter and
//! card-display device protocols); the signed-in user's ones derive `ts_rs::TS` (the SPA's generated types).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// ---------- Device protocol ----------

/// `POST /api/<kind>/device/pair` — what the device says about itself (both optional).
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

// ---------- The signed-in user's routes ----------

/// `POST /api/printers/pairing/preview` (and its `/api/life-devices/…` and `/api/card-displays/…` twins).
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PairingPreviewRequest {
    /// The code the device shows (`ABCD-EFGH`; case, `-` and spaces ignored).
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

/// `POST /api/printers/pairing/approve` (and its `/api/life-devices/…` and `/api/card-displays/…` twins).
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ApprovePairingRequest {
    pub code: String,
    /// 1–40 characters (control and bidi characters are dropped).
    pub name: String,
}
