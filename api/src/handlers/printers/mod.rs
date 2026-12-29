//! HTTP surface of the thermal token printers (`crate::printers`, `PRINTERS_ENABLED`). None
//! of it is registered while the flag is off.
//!
//! * [`device`] — the device protocol under `/api/printers/device/…` (the firmware's
//!   contract, `docs/api-contracts.md#thermal-printer-device-protocol`): open a pairing, poll
//!   for the token, long-poll for a job, fetch its raster, acknowledge it. Unauthenticated
//!   (pairing) or [`crate::printers::extractor::PrinterDevice`] only; per-IP limited.
//! * [`pairing`] — the signed-in user's side of pairing: preview and approve a code (the
//!   shared device pairing cores, `handlers::devices::pairing`).
//! * [`manage`] — the user's printers: list, rename, unpair.
//! * [`jobs`] — the user's print queue: list, enqueue a raw raster, cancel.
//! * [`assist`] — the print assistant (`PRINT_ASSISTANT_ENABLED`): a plain request, typed or
//!   spoken, into prints to confirm. It queues nothing.
//! * [`print`] — server-rendered prints: a card, its preview, the test print.
//! * [`slips`] — server-rendered text-only slips (tabletop helpers, custom tokens): the
//!   catalog, a preview, a print.
//!
//! Pairing, rename and unpair are `SessionUser` and out of OpenAPI (SPA session flow); the
//! printer and job lists (and the slip catalog and previews) are `AuthUser` and printing /
//! cancelling `WritableUser`, documented in
//! OpenAPI under "Printers" (an API key, an OAuth app — and the MCP tools over the same core —
//! can print). The device routes are a device protocol, not part of the public data API.

pub mod assist;
pub mod device;
pub mod dto;
pub mod jobs;
pub mod manage;
pub mod pairing;
pub mod print;
pub mod slips;

// Re-exported for `crate::openapi::ApiDoc`.
pub use jobs::{__path_cancel_print_job, __path_enqueue_print_job, __path_list_print_jobs};
pub use manage::__path_list_printers;
pub use print::{__path_preview_print, __path_print_card, __path_test_print};
pub use slips::{__path_list_slips, __path_preview_slip, __path_print_slip};

/// Body cap of every small printer JSON route (pairing, token poll, ack, preview, approve,
/// rename): a few fields of short text — the shared device cap.
pub const MAX_PRINTER_REQUEST_BYTES: usize = crate::devices::MAX_DEVICE_REQUEST_BYTES;

/// Body cap of the enqueue route: the largest raster ([`crate::printers::raster::MAX_RASTER_BYTES`],
/// 76,800 bytes) is 102,400 characters of base64, plus a title and a few numbers.
pub const MAX_PRINT_JOB_REQUEST_BYTES: usize = 128 * 1024;

// The enqueue cap must fit the tallest raster's base64 with room for the other fields.
const _: () = assert!(
    MAX_PRINT_JOB_REQUEST_BYTES
        > crate::printers::raster::MAX_RASTER_BYTES.div_ceil(3) * 4 + MAX_PRINTER_REQUEST_BYTES
);
