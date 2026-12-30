//! The device's three voice-print routes, thin shells over [`crate::life_devices::voice`]: a
//! clip into words, the words into prints to confirm, and one confirmed print onto a printer.
//! [`LifeCounterDevice`] only, like the game routes. Registered only while
//! `Config::life_voice_print_enabled` (the print assistant is on); the games list's
//! `voice_print` says so to the device.

use axum::{
    Json,
    body::Bytes,
    extract::{State, rejection::BytesRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};

use super::dto::{
    VoiceAssistRequest, VoiceAssistResponse, VoicePrintRequest, VoicePrintResponse, VoicePrinter,
    VoiceProposal, VoiceTranscript,
};
use crate::{
    devices::store,
    error::AppError,
    extract::{JsonBody, Path},
    life_devices::{extractor::LifeCounterDevice, voice as core},
    print_assistant::voice::{MAX_AUDIO_BYTES, audio::is_clip},
    state::AppState,
};

/// Body cap of `assist`: 500 characters of any script, JSON-escaped.
pub const MAX_ASSIST_REQUEST_BYTES: usize = 8 * 1024;

/// The clip in a request's body, or the refusal to answer with.
fn read_clip(body: Result<Bytes, BytesRejection>) -> Result<Bytes, Box<Response>> {
    body.map_err(|rejection| {
        Box::new(if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            let limit = MAX_AUDIO_BYTES / 1024;
            let error = format!("that recording is too long; the limit is {limit} KB");
            let body = Json(serde_json::json!({ "error": error }));
            (StatusCode::PAYLOAD_TOO_LARGE, body).into_response()
        } else {
            AppError::BadRequest("could not read the recording".to_string()).into_response()
        })
    })
}

/// `POST /api/life-devices/device/games/{game_id}/voice/transcribe` — the body is the clip, raw
/// PCM and nothing else.
pub async fn transcribe(
    State(state): State<AppState>,
    LifeCounterDevice(device): LifeCounterDevice,
    Path(game_id): Path<i32>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let content_type = headers.get(header::CONTENT_TYPE);
    if !content_type.is_some_and(|value| value.to_str().is_ok_and(is_clip)) {
        return AppError::UnsupportedMediaType(
            "send audio/pcm: 16 kHz, mono, signed 16-bit little-endian".to_string(),
        )
        .into_response();
    }
    let audio = match read_clip(body) {
        Ok(audio) => audio,
        Err(refusal) => return *refusal,
    };
    core::transcribe(&state, &device, game_id, audio)
        .await
        .map(|text| Json(VoiceTranscript { text }))
        .into_response()
}

/// `POST /api/life-devices/device/games/{game_id}/voice/assist` — prints nothing.
pub async fn assist(
    State(state): State<AppState>,
    LifeCounterDevice(device): LifeCounterDevice,
    Path(game_id): Path<i32>,
    JsonBody(body): JsonBody<VoiceAssistRequest>,
) -> Result<Json<VoiceAssistResponse>, AppError> {
    let answer = core::assist(&state, &device, game_id, &body.request).await?;
    let now = chrono::Utc::now();
    Ok(Json(VoiceAssistResponse {
        message: answer.message,
        printers: answer
            .printers
            .into_iter()
            .map(|printer| VoicePrinter {
                online: store::is_online(&printer, now),
                id: printer.id,
                name: printer.name,
            })
            .collect(),
        proposals: answer
            .proposals
            .into_iter()
            .map(|proposal| VoiceProposal {
                id: proposal.id,
                title: proposal.title,
                detail: proposal.detail,
                copies: proposal.copies,
            })
            .collect(),
    }))
}

/// `POST /api/life-devices/device/voice/proposals/{proposal_id}/print` — at most once per
/// proposal, however often it is sent.
pub async fn print(
    State(state): State<AppState>,
    LifeCounterDevice(device): LifeCounterDevice,
    Path(proposal_id): Path<String>,
    JsonBody(body): JsonBody<VoicePrintRequest>,
) -> Result<Json<VoicePrintResponse>, AppError> {
    let confirmed =
        core::print(&state, &device, &proposal_id, body.printer_id, body.copies).await?;
    Ok(Json(VoicePrintResponse {
        duplicate: confirmed.duplicate,
        job_id: confirmed.job_id,
    }))
}
