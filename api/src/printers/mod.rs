//! Thermal token printers (`PRINTERS_ENABLED`, off by default): a small 58 mm receipt
//! printer (an ESP32 board — the reference device is the M5Stack ATOM Printer, 384 dots
//! across) paired to one account, and the print queue it polls.
//!
//! The pairing machinery — the code flow, the device credential, its long-poll wake-ups and
//! the prune — is the shared paired-device seam (`crate::devices`, over
//! [`DeviceKind::Printer`](crate::devices::DeviceKind)); what is printer-only lives here, one
//! concern per file:
//!
//! * [`raster`] — the wire raster format (1 bit per pixel, 48 bytes a row) and its
//!   validation; pure.
//! * [`jobs`] — the queue: enqueue, the atomic at-most-once claim, the raster read, ack,
//!   cancel, list.
//! * [`render`] — the one card renderer (and the test print): a catalog card in, the wire
//!   raster out. Every print door uses it, so a card prints the same from the SPA, the REST
//!   API and MCP.
//! * [`slips`] — what a slip says (a tabletop helper or a custom token): a print
//!   plan for the same renderer, no catalog card; pure.
//! * [`print`] — the core those doors call: render a card, a slip (or the test print) and
//!   queue it; list and cancel the owner's jobs.
//! * [`extractor`] — [`extractor::PrinterDevice`], the device routes' only credential.
//!
//! The device's credential is a `tcgp_` token (SHA-256 at rest) accepted **only** by the
//! device routes: every other extractor and the MCP endpoint answer it with a plain `401`,
//! and the device routes answer every other credential the same way. A stolen printer token
//! can read and acknowledge that printer's own jobs, nothing else. Pairing, renaming and
//! unpairing a printer are `SessionUser` (a delegated credential never pairs or unpairs a
//! device); listing printers and jobs is `AuthUser`; printing (a card, a slip, the test print,
//! a raw raster) and cancelling are `WritableUser` — so an API key, an OAuth app or an MCP
//! assistant (every one of those but the raw raster) can print.

mod art_memo;
pub mod extractor;
pub mod jobs;
pub mod print;
pub mod raster;
pub mod render;
pub mod slips;

use chrono::Duration;

/// At most this many live queued jobs per printer; the next enqueue is a `422`.
pub const MAX_QUEUED_JOBS_PER_PRINTER: u64 = 20;

/// A job still queued this long after it was created is `expired`: never delivered late.
pub const JOB_TTL: Duration = Duration::minutes(10);

/// A claimed (`sent`) job's raster stays fetchable this long after the claim; an unacked
/// job past it keeps showing `sent` but its bytes are gone.
pub const SENT_RASTER_TTL: Duration = Duration::minutes(10);

/// Job rows (every status) are deleted this long after they were created.
pub const JOB_RETENTION: Duration = Duration::hours(24);

/// The longest `jobs/next?wait=` a device may ask for (seconds).
pub const MAX_WAIT_SECS: u64 = 25;

pub use crate::devices::{clean_optional, clean_required};
