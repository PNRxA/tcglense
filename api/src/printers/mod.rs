//! Thermal token printers (`PRINTERS_ENABLED`, off by default): a small 58 mm receipt
//! printer (an ESP32 board — the reference device is the M5Stack ATOM Printer, 384 dots
//! across) paired to one account, and the print queue it polls.
//!
//! The pieces, one concern per file:
//!
//! * [`codes`] — the pairing code a person types (8 characters, 40 bits) and its
//!   normalisation; pure.
//! * [`raster`] — the wire raster format (1 bit per pixel, 48 bytes a row) and its
//!   validation; pure.
//! * [`pairing`] — the device-initiated pairing (device code flow): open, preview, approve,
//!   and the exactly-once token exchange.
//! * [`devices`] — the paired printers: token resolution, list / rename / unpair, the
//!   password-reset sweep.
//! * [`jobs`] — the queue: enqueue, the atomic at-most-once claim, the raster read, ack,
//!   cancel, list.
//! * [`render`] — the one card renderer (and the test print): a catalog card in, the wire
//!   raster out. Every print door uses it, so a card prints the same from the SPA, the REST
//!   API and MCP.
//! * [`print`] — the core those doors call: render a card (or the test print) and queue it.
//! * [`signals`] — the in-process wake-up that ends a device's long poll when a job lands.
//! * [`extractor`] — [`extractor::PrinterDevice`], the device routes' only credential.
//! * [`prune`] — the housekeeping pass (`tasks.rs`).
//!
//! The device's credential is a `tcgp_` token (SHA-256 at rest) accepted **only** by the
//! device routes: every other extractor and the MCP endpoint answer it with a plain `401`,
//! and the device routes answer every other credential the same way. A stolen printer token
//! can read and acknowledge that printer's own jobs, nothing else. Pairing, renaming and
//! unpairing a printer are `SessionUser` (a delegated credential never pairs or unpairs a
//! device); listing printers and jobs is `AuthUser`; printing (a card, the test print, a raw
//! raster) and cancelling are `WritableUser` — so an API key, an OAuth app or the MCP
//! `print_card` tool can print.

pub mod codes;
pub mod devices;
pub mod extractor;
pub mod jobs;
pub mod pairing;
pub mod print;
pub mod prune;
pub mod raster;
pub mod render;
pub mod signals;

use chrono::Duration;

/// The label every printer token starts with — distinct from a session JWT (three base64url
/// segments), a `tcgl_` API key and a `tcgo_` OAuth token, so no extractor can mistake one
/// for another.
pub const PRINTER_TOKEN_PREFIX: &str = "tcgp_";

/// How long a pairing request stays approvable, and (re-armed at approval) how long an
/// approved pairing waits for the device's token exchange.
pub const PAIRING_TTL: Duration = Duration::minutes(10);

/// The poll interval the device is told to use against `/token` (seconds).
pub const PAIRING_POLL_INTERVAL_SECS: i64 = 5;

/// At most this many printers per account; the next approval is a `422`.
pub const MAX_PRINTERS_PER_USER: u64 = 5;

/// At most this many live queued jobs per printer; the next enqueue is a `422`.
pub const MAX_QUEUED_JOBS_PER_PRINTER: u64 = 20;

/// A job still queued this long after it was created is `expired`: never delivered late.
pub const JOB_TTL: Duration = Duration::minutes(10);

/// A claimed (`sent`) job's raster stays fetchable this long after the claim; an unacked
/// job past it keeps showing `sent` but its bytes are gone.
pub const SENT_RASTER_TTL: Duration = Duration::minutes(10);

/// Job rows (every status) are deleted this long after they were created.
pub const JOB_RETENTION: Duration = Duration::hours(24);

/// A printer counts as online when its last poll is this recent (seconds). The device
/// long-polls at most [`MAX_WAIT_SECS`] at a time, so a live one is seen far more often.
pub const ONLINE_WINDOW_SECS: i64 = 60;

/// The longest `jobs/next?wait=` a device may ask for (seconds).
pub const MAX_WAIT_SECS: u64 = 25;

/// Display text the device or the user supplies (names, model, firmware, titles, ack
/// detail): control and bidi characters dropped, then trimmed. `None` when nothing is left.
pub fn clean_text(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !crate::text::is_stripped_from_display(*c))
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// [`clean_text`] for an optional field bounded to `max` characters: absent or blank is
/// `None`; longer than `max` is a `422` naming `field`.
pub fn clean_optional(
    raw: Option<&str>,
    field: &str,
    max: usize,
) -> Result<Option<String>, crate::error::AppError> {
    let Some(cleaned) = raw.and_then(clean_text) else {
        return Ok(None);
    };
    if cleaned.chars().count() > max {
        return Err(crate::error::AppError::Validation(format!(
            "{field} must be at most {max} characters"
        )));
    }
    Ok(Some(cleaned))
}

/// [`clean_text`] for a required field of 1..=`max` characters (`422` otherwise).
pub fn clean_required(
    raw: &str,
    field: &str,
    max: usize,
) -> Result<String, crate::error::AppError> {
    match clean_optional(Some(raw), field, max)? {
        Some(cleaned) => Ok(cleaned),
        None => Err(crate::error::AppError::Validation(format!(
            "{field} must not be empty"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_drops_controls_and_bidi_then_trims() {
        assert_eq!(
            clean_text("  Desk\u{202E} printer\n "),
            Some("Desk printer".to_string())
        );
        assert_eq!(clean_text(" \n\t "), None);
    }

    #[test]
    fn clean_required_bounds_by_characters_not_bytes() {
        assert!(clean_required(&"é".repeat(40), "name", 40).is_ok());
        assert!(clean_required(&"é".repeat(41), "name", 40).is_err());
        assert!(clean_required("\u{200E}", "name", 40).is_err());
        assert_eq!(clean_optional(None, "model", 40).unwrap(), None);
        assert_eq!(clean_optional(Some("  "), "model", 40).unwrap(), None);
    }
}
