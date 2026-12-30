//! Wire shapes of the life-device routes. The device ones are the firmware's contract
//! (`docs/api-contracts.md#life-counter-devices-api-contract`); the signed-in user's ones
//! derive `ts_rs::TS` (the SPA's generated types).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{devices::store, entities::paired_device, life_devices::view::DeviceGame};

// ---------- Device protocol ----------

/// `POST /api/life-devices/device/token` → `{ "status": "pending" }` or the one-time token.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum LifeDeviceTokenResponse {
    Pending,
    Approved {
        token: String,
        device_id: i32,
        name: String,
    },
}

/// `GET /api/life-devices/device/games?limit=`.
#[derive(Debug, Default, Deserialize)]
pub struct GamesQuery {
    pub limit: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct GamesResponse {
    pub games: Vec<DeviceGame>,
    /// The voice-print routes below exist. Beside the games, never inside one: a game's
    /// `version` is a digest of its own fields.
    pub voice_print: bool,
}

/// `POST …/games/{game_id}/voice/transcribe` → the words, to show and send back to `assist`.
#[derive(Debug, Serialize)]
pub struct VoiceTranscript {
    pub text: String,
}

/// `POST …/games/{game_id}/voice/assist`.
#[derive(Deserialize)]
pub struct VoiceAssistRequest {
    pub request: String,
}

/// Nothing has been printed or queued.
#[derive(Debug, Serialize)]
pub struct VoiceAssistResponse {
    pub message: String,
    pub printers: Vec<VoicePrinter>,
    pub proposals: Vec<VoiceProposal>,
}

#[derive(Debug, Serialize)]
pub struct VoicePrinter {
    pub id: i32,
    pub name: String,
    pub online: bool,
}

#[derive(Debug, Serialize)]
pub struct VoiceProposal {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub copies: i32,
}

/// `POST …/voice/proposals/{proposal_id}/print`.
#[derive(Debug, Deserialize)]
pub struct VoicePrintRequest {
    pub printer_id: i32,
    pub copies: i32,
}

#[derive(Debug, Serialize)]
pub struct VoicePrintResponse {
    pub duplicate: bool,
    pub job_id: i32,
}

/// `POST /api/life-devices/device/games` — exactly one of `player_count` / `from_game_id`.
/// Unknown fields are ignored (firmware forward-compatibility).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct CreateGameRequest {
    pub player_count: Option<i64>,
    pub from_game_id: Option<i32>,
    pub starting_life: Option<i32>,
    pub format: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CreateGameResponse {
    pub game: DeviceGame,
}

/// `GET /api/life-devices/device/games/{game_id}?since=&wait=`.
#[derive(Debug, Default, Deserialize)]
pub struct GameQuery {
    pub since: Option<String>,
    pub wait: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct GameWaitResponse {
    pub changed: bool,
    pub game: Option<DeviceGame>,
}

/// `POST /api/life-devices/device/games/{game_id}/players/{player_id}/life`.
#[derive(Debug, Deserialize)]
pub struct LifeChangeRequest {
    pub delta: i32,
    pub change_id: String,
}

#[derive(Debug, Serialize)]
pub struct LifeChangeResponse {
    pub duplicate: bool,
    pub event_id: i32,
    pub game: DeviceGame,
}

// ---------- The signed-in user's routes ----------

/// One paired life counter. Never carries a token or its hash.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeDeviceInfo {
    pub id: i32,
    pub name: String,
    /// What the device reported at pairing (may be absent).
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub created_at: DateTime<Utc>,
    /// The device's last games list or game read; `null` before the first.
    pub last_seen_at: Option<DateTime<Utc>>,
    /// Seen within the last 60 seconds.
    pub online: bool,
}

impl LifeDeviceInfo {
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

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct LifeDeviceList {
    pub devices: Vec<LifeDeviceInfo>,
}

/// `PATCH /api/life-devices/{id}`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RenameLifeDeviceRequest {
    /// 1–40 characters (control and bidi characters are dropped).
    pub name: String,
}
