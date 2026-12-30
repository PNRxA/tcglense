//! The print assistant's two routes, thin shells over [`crate::print_assistant`]'s cores:
//! a request into proposals, and a voice clip into the words of one.
//!
//! Both are `SessionUser` — no API key, OAuth app or printer reaches them, so the paid
//! services behind them are spent only by someone using the site — and out of OpenAPI. (A
//! paired life counter has its own three routes over the same cores: `life_devices::voice`.)
//! Neither prints: the app sends what the person confirms to the ordinary print routes.
//! Registered only while `PRINT_ASSISTANT_ENABLED` (the clip route only with voice on).

use axum::{
    Json,
    body::Bytes,
    extract::{State, rejection::BytesRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use super::dto::SlipRequest;
use crate::{
    auth::extractor::SessionUser,
    error::AppError,
    extract::{JsonBody, Query},
    handlers::shared::CardResponse,
    print_assistant::{
        self as core, AssistAnswer, Proposal,
        voice::{Clip, MAX_AUDIO_BYTES, audio::AudioFormat, transcribe_for},
    },
    state::AppState,
};

/// Body cap of the request route: 500 characters of any script, JSON-escaped, and two ids.
pub const MAX_ASSIST_REQUEST_BYTES: usize = 8 * 1024;

/// `POST /api/printers/assist`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintAssistRequest {
    /// What to print, in plain words: 1–500 characters.
    pub request: String,
    /// The game the cards are from; defaults to `mtg`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub game: Option<String>,
    /// The life-counter game it is asked from: its seats' decks say which tokens are meant.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub life_session_id: Option<i32>,
}

/// One proposed print, to confirm. A card goes to `POST /api/printers/{id}/print`, a slip to
/// `POST /api/printers/{id}/slips`.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum PrintProposal {
    Card {
        card: Box<CardResponse>,
        /// 1–10.
        copies: i32,
    },
    Slip {
        /// The slip exactly as the slip print route takes it.
        slip: SlipRequest,
        /// The name it prints under.
        title: String,
        /// 1–10.
        copies: i32,
    },
}

/// Nothing has been printed or queued.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintAssistResponse {
    /// A sentence for the person.
    pub message: String,
    /// 0–5 prints to confirm.
    pub proposals: Vec<PrintProposal>,
}

impl From<AssistAnswer> for PrintAssistResponse {
    fn from(answer: AssistAnswer) -> Self {
        Self {
            message: answer.message,
            proposals: answer
                .proposals
                .into_iter()
                .map(|proposal| match proposal {
                    Proposal::Card { card, copies } => PrintProposal::Card { card, copies },
                    Proposal::Slip {
                        slip,
                        title,
                        copies,
                    } => PrintProposal::Slip {
                        slip,
                        title,
                        copies,
                    },
                })
                .collect(),
        }
    }
}

pub async fn assist(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    JsonBody(body): JsonBody<PrintAssistRequest>,
) -> Result<Json<PrintAssistResponse>, AppError> {
    let request = core::AssistRequest {
        request: body.request,
        game: body.game,
        life_session_id: body.life_session_id,
    };
    Ok(Json(core::assist_for(&state, &user, request).await?.into()))
}

#[derive(Debug, Deserialize)]
pub struct TranscribeQuery {
    #[serde(default)]
    pub game: Option<String>,
    /// The life-counter game it was spoken at: its decks' tokens are the words to listen for.
    #[serde(default)]
    pub life_session_id: Option<i32>,
}

/// `POST /api/printers/assist/transcribe`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PrintTranscript {
    /// What was said, ready to show and to send as a `request`.
    pub text: String,
}

/// The clip format a request's `Content-Type` names, if it is one we take.
pub(crate) fn clip_format(headers: &HeaderMap) -> Option<AudioFormat> {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(AudioFormat::from_content_type)
}

/// The clip in a request's body, or the refusal to answer with.
pub(crate) fn read_clip(body: Result<Bytes, BytesRejection>) -> Result<Bytes, Box<Response>> {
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

/// The raw clip is the body; its `Content-Type` says what it is.
pub async fn transcribe(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Query(query): Query<TranscribeQuery>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let Some(format) = clip_format(&headers) else {
        return AppError::UnsupportedMediaType(
            "send audio/webm, audio/mp4, audio/ogg, audio/wav, or audio/pcm (16 kHz mono 16-bit \
             little-endian)"
                .to_string(),
        )
        .into_response();
    };
    let audio = match read_clip(body) {
        Ok(audio) => audio,
        Err(refusal) => return *refusal,
    };
    let clip = Clip {
        audio,
        format,
        game: query.game,
        life_session_id: query.life_session_id,
    };
    transcribe_for(&state, &user, clip)
        .await
        .map(|text| Json(PrintTranscript { text }))
        .into_response()
}
