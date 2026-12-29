//! The one call to ElevenLabs: `POST /v1/speech-to-text`, one clip, no speakers, no audio-event
//! tags, no timestamps (<https://elevenlabs.io/docs/api-reference/speech-to-text/convert>).
//!
//! Nothing about a clip is logged but the status of a failure: not the audio, the words, the
//! key terms or the service's own error text. A failure here never says more than "try again".

use std::time::Duration;

use bytes::Bytes;
use reqwest::{
    StatusCode,
    multipart::{Form, Part},
};
use serde::Deserialize;
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::error::AppError;
use crate::print_assistant::settings::VoiceConfig;

use super::audio::{AudioFormat, nothing_heard};

pub const ENDPOINT: &str = "https://api.elevenlabs.io/v1/speech-to-text";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Largest answer read (the words of a short clip, with room for its per-word detail).
const MAX_ANSWER_BYTES: usize = 512 * 1024;
/// Clips in flight at once in this process; one more is refused, not queued.
const MAX_CONCURRENT: usize = 8;

pub struct SpeechToText {
    http: reqwest::Client,
    endpoint: String,
    api_key: String,
    model: String,
    permits: Semaphore,
}

#[derive(Deserialize)]
struct Answer {
    text: String,
}

impl SpeechToText {
    /// `http` must not follow redirects: the request carries the key and a voice recording.
    pub fn new(config: &VoiceConfig, http: reqwest::Client, endpoint: String) -> Self {
        Self {
            http,
            endpoint,
            api_key: config.api_key.clone(),
            model: config.model.clone(),
            permits: Semaphore::new(MAX_CONCURRENT),
        }
    }

    /// A free slot, if there is one.
    pub(super) fn permit(&self) -> Option<SemaphorePermit<'_>> {
        self.permits.try_acquire().ok()
    }

    /// The words in `audio`, as the service heard them (possibly none).
    pub(super) async fn transcribe(
        &self,
        audio: Bytes,
        format: AudioFormat,
        keyterms: &[String],
    ) -> Result<String, AppError> {
        let (file_name, media_type) = format.upload();
        let file = Part::stream(audio)
            .file_name(file_name)
            .mime_str(media_type)
            .map_err(|_| AppError::Internal("bad clip media type".to_string()))?;
        let mut form = Form::new()
            .text("model_id", self.model.clone())
            .text("tag_audio_events", "false")
            .text("diarize", "false")
            .text("timestamps_granularity", "none")
            .text(
                "file_format",
                match format {
                    AudioFormat::Pcm16k => "pcm_s16le_16",
                    _ => "other",
                },
            );
        for term in keyterms {
            form = form.text("keyterms", term.clone());
        }
        let request = self
            .http
            .post(&self.endpoint)
            .header("xi-api-key", &self.api_key)
            .timeout(TIMEOUT)
            .multipart(form.part("file", file));
        let mut response = request.send().await.map_err(|err| unreachable(&err))?;
        let status = response.status();
        if status != StatusCode::OK {
            tracing::warn!(status = status.as_u16(), "speech-to-text refused the clip");
            // What the service says of a clip it can't decode, or one too short to hear.
            return Err(match status {
                StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => nothing_heard(),
                _ => unavailable(),
            });
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|err| unreachable(&err))? {
            if body.len() + chunk.len() > MAX_ANSWER_BYTES {
                tracing::warn!("speech-to-text answered with an oversized body");
                return Err(unavailable());
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice::<Answer>(&body)
            .map(|answer| answer.text)
            .map_err(|_| {
                tracing::warn!("speech-to-text answered with an unexpected shape");
                unavailable()
            })
    }
}

fn unreachable(err: &reqwest::Error) -> AppError {
    tracing::warn!(timeout = err.is_timeout(), "speech-to-text call failed");
    unavailable()
}

fn unavailable() -> AppError {
    AppError::ServiceUnavailable(
        "voice requests are unavailable right now; type it instead, or try again in a moment"
            .to_string(),
    )
}
