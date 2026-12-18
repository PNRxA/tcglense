//! HTTP surface of the thermal token printers (`crate::printers`, `PRINTERS_ENABLED`). None
//! of it is registered while the flag is off.
//!
//! * [`device`] — the device protocol under `/api/printers/device/…` (the firmware's
//!   contract, `docs/api-contracts.md#thermal-printer-device-protocol`): open a pairing, poll
//!   for the token, long-poll for a job, fetch its raster, acknowledge it. Unauthenticated
//!   (pairing) or [`crate::printers::extractor::PrinterDevice`] only; per-IP limited.
//! * [`pairing`] — the signed-in user's side of pairing: preview and approve a code.
//! * [`manage`] — the user's printers: list, rename, unpair.
//! * [`jobs`] — the user's print queue: list, enqueue, cancel.
//!
//! Every user route is `SessionUser` (an API key or OAuth token can neither pair, list,
//! rename, unpair nor print) and out of OpenAPI; so are the device routes, which are a
//! device protocol rather than part of the public data API.

pub mod device;
pub mod dto;
pub mod jobs;
pub mod manage;
pub mod pairing;

/// Body cap of every small printer JSON route (pairing, token poll, ack, preview, approve,
/// rename): a few fields of short text.
pub const MAX_PRINTER_REQUEST_BYTES: usize = 4 * 1024;

/// Body cap of the enqueue route: the largest raster ([`crate::printers::raster::MAX_RASTER_BYTES`],
/// 76,800 bytes) is 102,400 characters of base64, plus a title and a few numbers.
pub const MAX_PRINT_JOB_REQUEST_BYTES: usize = 128 * 1024;

// The enqueue cap must fit the tallest raster's base64 with room for the other fields.
const _: () = assert!(
    MAX_PRINT_JOB_REQUEST_BYTES
        > crate::printers::raster::MAX_RASTER_BYTES.div_ceil(3) * 4 + MAX_PRINTER_REQUEST_BYTES
);
