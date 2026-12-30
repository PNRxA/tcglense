//! Speech to text for the print assistant: one short clip in, the words out. It only
//! transcribes — the counter shows the words and asks for them separately, so a mishearing
//! is seen before anything is worked out, let alone printed.
//!
//! * [`audio`] — the one clip format accepted: raw PCM.
//! * [`keyterms`] — the words to listen for: the tokens the table's decks make.
//! * [`elevenlabs`] — the one upstream call.

pub mod audio;
mod elevenlabs;
mod keyterms;

pub use elevenlabs::{ENDPOINT, SpeechToText};

use bytes::Bytes;

use crate::{entities::user, error::AppError, ratelimit::SpendPool, state::AppState};

use super::{MAX_REQUEST_CHARS, busy, clean, limits, off, seats};

/// Largest clip taken: sixteen seconds of raw 16 kHz PCM (the firmware stops at ten).
pub const MAX_AUDIO_BYTES: usize = 512 * 1024;

/// The words in `audio`, spoken by `user` at their life-counter game `session_id` (of `game`),
/// whose decks say what to listen for: the shape, a free slot, the voice spend caps, then the
/// database (whose connection is back in the pool before the upstream call) and ElevenLabs.
/// `422` when nothing was said.
pub async fn transcribe_for(
    state: &AppState,
    user: &user::Model,
    game: &str,
    session_id: i32,
    audio: Bytes,
) -> Result<String, AppError> {
    let assistant = state.print_assistant.as_ref().ok_or_else(off)?;
    audio::check(&audio)?;
    let speech = &assistant.speech;
    let _permit = speech.permit().ok_or_else(busy)?;
    let limits = assistant.config.voice.limits;
    limits::charge(state, SpendPool::Voice, user.id, limits).await?;
    let seats = seats::load(state, user.id, game, session_id).await?;
    let terms = keyterms::for_seats(state, user.id, game, &seats).await?;
    let heard = clean(&speech.transcribe(audio, &terms).await?);
    if !heard.chars().any(char::is_alphanumeric) {
        return Err(audio::nothing_heard());
    }
    Ok(heard.chars().take(MAX_REQUEST_CHARS).collect())
}
