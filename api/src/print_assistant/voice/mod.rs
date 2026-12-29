//! Speech to text for the print assistant: one short clip in, the words out. It only
//! transcribes — the front door shows the words and asks for them separately, so a mishearing
//! is seen before anything is worked out, let alone printed.
//!
//! * [`audio`] — the clip formats accepted, and which of them a body is.
//! * [`keyterms`] — the words to listen for: the tokens the table's decks make.
//! * [`elevenlabs`] — the one upstream call.

pub mod audio;
mod elevenlabs;
mod keyterms;

pub use elevenlabs::{ENDPOINT, SpeechToText};

use bytes::Bytes;

use crate::{entities::user, error::AppError, ratelimit::SpendPool, state::AppState};

use super::{MAX_REQUEST_CHARS, busy, clean, limits, off, resolve_game, seats};
use audio::AudioFormat;

/// Largest body the route reads: sixteen seconds of raw 16 kHz PCM. A compressed clip has a
/// smaller cap ([`audio::MAX_COMPRESSED_BYTES`]). Bytes, not seconds: the ten-second limit is
/// the app's own.
pub const MAX_AUDIO_BYTES: usize = 512 * 1024;

/// One recorded request, as any front door sends it.
#[derive(Clone)]
pub struct Clip {
    pub audio: Bytes,
    pub format: AudioFormat,
    /// Defaults to `mtg`.
    pub game: Option<String>,
    /// The life-counter game it was spoken at, for the words to listen for.
    pub life_session_id: Option<i32>,
}

/// The words in `clip`: the shape, a free slot, the voice spend caps, then the database (whose
/// connection is back in the pool before the upstream call) and ElevenLabs. `422` when nothing
/// was said.
pub async fn transcribe_for(
    state: &AppState,
    user: &user::Model,
    clip: Clip,
) -> Result<String, AppError> {
    let assistant = state.print_assistant.as_ref().ok_or_else(off)?;
    let (Some(speech), Some(voice)) = (&assistant.speech, &assistant.config.voice) else {
        return Err(off());
    };
    clip.format.check(&clip.audio)?;
    let game = resolve_game(clip.game.as_deref())?;
    let _permit = speech.permit().ok_or_else(busy)?;
    limits::charge(state, SpendPool::Voice, user.id, voice.limits).await?;
    let terms = match clip.life_session_id {
        Some(id) => {
            let seats = seats::load(state, user.id, &game, id).await?;
            keyterms::for_seats(state, user.id, &game, &seats).await?
        }
        None => Vec::new(),
    };
    let heard = clean(&speech.transcribe(clip.audio, clip.format, &terms).await?);
    if !heard.chars().any(char::is_alphanumeric) {
        return Err(audio::nothing_heard());
    }
    Ok(heard.chars().take(MAX_REQUEST_CHARS).collect())
}
