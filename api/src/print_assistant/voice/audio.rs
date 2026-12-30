//! The one clip format accepted: raw 16-bit little-endian PCM, 16 kHz, mono, no header
//! (`audio/pcm`) — what a small device with a microphone and no encoder has.

use crate::error::AppError;

/// 100 ms, the shortest clip the service takes.
const MIN_BYTES: usize = 16_000 * 2 / 10;

pub(super) fn nothing_heard() -> AppError {
    AppError::Validation("I didn't catch that. Try again, a little closer to the mic.".to_string())
}

/// Whether a `Content-Type` names that format. It has no header to say otherwise, so a stated
/// rate or channel count must be the one it is read as; other parameters are ignored.
pub fn is_clip(content_type: &str) -> bool {
    let mut parts = content_type.split(';');
    let essence = parts.next().unwrap_or_default();
    essence.trim().eq_ignore_ascii_case("audio/pcm")
        && parts.all(
            |parameter| match parameter.trim().to_ascii_lowercase().split_once('=') {
                Some(("rate", rate)) => rate == "16000",
                Some(("channels", channels)) => channels == "1",
                _ => true,
            },
        )
}

/// `422` for a body that can't be a clip, before anything is paid for.
pub(super) fn check(audio: &[u8]) -> Result<(), AppError> {
    if !audio.len().is_multiple_of(2) {
        return Err(AppError::Validation(
            "audio/pcm must be whole 16-bit samples".to_string(),
        ));
    }
    if audio.len() < MIN_BYTES {
        return Err(nothing_heard());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_16_khz_mono_pcm_is_a_clip() {
        for (content_type, taken) in [
            ("audio/pcm", true),
            ("Audio/PCM", true),
            ("audio/pcm; rate=16000; channels=1", true),
            ("audio/pcm; note=x", true),
            ("audio/pcm; rate=44100", false),
            ("audio/pcm;rate=16000;channels=2", false),
            ("audio/webm;codecs=opus", false),
            ("audio/wav", false),
            ("application/json", false),
            ("", false),
        ] {
            assert_eq!(is_clip(content_type), taken, "{content_type}");
        }
    }

    #[test]
    fn empty_short_and_torn_clips_are_refused() {
        assert!(check(&[]).is_err());
        assert!(check(&[0; MIN_BYTES - 2]).is_err());
        assert!(check(&[0; MIN_BYTES + 1]).is_err());
        assert!(check(&[0; MIN_BYTES]).is_ok());
    }
}
