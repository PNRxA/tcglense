//! The clip formats accepted: what a browser's `MediaRecorder` makes, and raw PCM for a small
//! device that has no encoder.

use crate::error::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    WebM,
    Mp4,
    Ogg,
    Wav,
    /// Raw 16-bit little-endian PCM, 16 kHz, mono, no header (`audio/pcm`).
    Pcm16k,
}

/// 100 ms of [`AudioFormat::Pcm16k`], the shortest clip the service takes.
const MIN_PCM_BYTES: usize = 16_000 * 2 / 10;

/// Largest WebM, MP4 or Ogg clip. Speech is billed by its length, which a small compressed
/// file can hide: this is ten seconds at 200 kbit/s, for a browser that ignores the 32 the
/// recorder asks for.
pub const MAX_COMPRESSED_BYTES: usize = 256 * 1024;

pub(super) fn nothing_heard() -> AppError {
    AppError::Validation("I didn't catch that. Try again, a little closer to the mic.".to_string())
}

impl AudioFormat {
    /// The format a `Content-Type` names, its parameters (`; codecs=opus`) ignored — but for
    /// raw PCM, which has no header to say otherwise: a stated rate or channel count must be
    /// the one we read it as. `None` = not accepted.
    pub fn from_content_type(content_type: &str) -> Option<Self> {
        let mut parts = content_type.split(';');
        let essence = parts.next()?.trim().to_ascii_lowercase();
        match essence.as_str() {
            "audio/webm" => Some(Self::WebM),
            "audio/mp4" => Some(Self::Mp4),
            "audio/ogg" => Some(Self::Ogg),
            "audio/wav" => Some(Self::Wav),
            "audio/pcm" => parts
                .all(
                    |parameter| match parameter.trim().to_ascii_lowercase().split_once('=') {
                        Some(("rate", rate)) => rate == "16000",
                        Some(("channels", channels)) => channels == "1",
                        _ => true,
                    },
                )
                .then_some(Self::Pcm16k),
            _ => None,
        }
    }

    /// The upload's file name and media type.
    pub(super) fn upload(self) -> (&'static str, &'static str) {
        match self {
            Self::WebM => ("clip.webm", "audio/webm"),
            Self::Mp4 => ("clip.mp4", "audio/mp4"),
            Self::Ogg => ("clip.ogg", "audio/ogg"),
            Self::Wav => ("clip.wav", "audio/wav"),
            Self::Pcm16k => ("clip.pcm", "application/octet-stream"),
        }
    }

    /// `422` for a body that can't be a clip of this format, before anything is paid for.
    pub(super) fn check(self, audio: &[u8]) -> Result<(), AppError> {
        if audio.is_empty() {
            return Err(nothing_heard());
        }
        if matches!(self, Self::WebM | Self::Mp4 | Self::Ogg) && audio.len() > MAX_COMPRESSED_BYTES
        {
            return Err(AppError::Validation(
                "that recording is too long; keep it to about ten seconds".to_string(),
            ));
        }
        if self == Self::Pcm16k {
            if !audio.len().is_multiple_of(2) {
                return Err(AppError::Validation(
                    "audio/pcm must be whole 16-bit samples".to_string(),
                ));
            }
            if audio.len() < MIN_PCM_BYTES {
                return Err(nothing_heard());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allowlist_ignores_codecs_and_case() {
        for (content_type, format) in [
            ("audio/webm;codecs=opus", Some(AudioFormat::WebM)),
            ("Audio/WebM; codecs=\"opus\"", Some(AudioFormat::WebM)),
            ("audio/mp4", Some(AudioFormat::Mp4)),
            ("audio/ogg; codecs=opus", Some(AudioFormat::Ogg)),
            ("audio/wav", Some(AudioFormat::Wav)),
            ("audio/pcm", Some(AudioFormat::Pcm16k)),
            (
                "audio/pcm; rate=16000; channels=1",
                Some(AudioFormat::Pcm16k),
            ),
            ("audio/pcm; rate=44100", None),
            ("audio/pcm;rate=16000;channels=2", None),
            ("audio/mpeg", None),
            ("video/webm", None),
            ("application/json", None),
            ("", None),
        ] {
            assert_eq!(
                AudioFormat::from_content_type(content_type),
                format,
                "{content_type}"
            );
        }
    }

    #[test]
    fn empty_short_and_torn_clips_are_refused() {
        assert!(AudioFormat::WebM.check(&[]).is_err());
        assert!(AudioFormat::WebM.check(&[1]).is_ok());
        assert!(AudioFormat::Pcm16k.check(&[0; MIN_PCM_BYTES - 2]).is_err());
        assert!(AudioFormat::Pcm16k.check(&[0; MIN_PCM_BYTES + 1]).is_err());
        assert!(AudioFormat::Pcm16k.check(&[0; MIN_PCM_BYTES]).is_ok());
    }

    #[test]
    fn a_compressed_clip_has_the_smaller_cap() {
        let largest = vec![1; MAX_COMPRESSED_BYTES];
        let over = vec![1; MAX_COMPRESSED_BYTES + 2];
        for format in [AudioFormat::WebM, AudioFormat::Mp4, AudioFormat::Ogg] {
            assert!(format.check(&largest).is_ok(), "{format:?}");
            assert!(format.check(&over).is_err(), "{format:?}");
        }
        for format in [AudioFormat::Wav, AudioFormat::Pcm16k] {
            assert!(format.check(&over).is_ok(), "{format:?}");
        }
    }
}
