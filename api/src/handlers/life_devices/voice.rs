//! The device's three voice-print routes, thin shells over [`crate::life_devices::voice`]: a
//! clip into words, the words into prints to confirm, and one confirmed print onto a printer.
//! [`LifeCounterDevice`] only, like the game routes. Registered only while
//! `Config::life_voice_print_enabled` (life-counter devices, printers and the print assistant
//! with voice); the games list's `voice_print` says so to the device.

use axum::{
    Json,
    body::Bytes,
    extract::{State, rejection::BytesRejection},
    http::HeaderMap,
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
    handlers::printers::assist::{clip_format, read_clip},
    life_devices::{extractor::LifeCounterDevice, voice as core},
    print_assistant::voice::audio::AudioFormat,
    state::AppState,
};

/// `POST /api/life-devices/device/games/{game_id}/voice/transcribe` — the body is the clip, raw
/// PCM and nothing else.
pub async fn transcribe(
    State(state): State<AppState>,
    LifeCounterDevice(device): LifeCounterDevice,
    Path(game_id): Path<i32>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    if clip_format(&headers) != Some(AudioFormat::Pcm16k) {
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
    let answer = core::assist(&state, &device, game_id, body.request).await?;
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
