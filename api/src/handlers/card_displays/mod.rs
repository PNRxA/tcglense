//! HTTP surface of the card displays (`crate::card_displays`, `CARD_DISPLAYS_ENABLED`). None
//! of it is registered while the flag is off.
//!
//! * [`device`] — the device protocol under `/api/card-displays/device/…` (the firmware's
//!   contract, `docs/api-contracts.md#card-display-device-protocol`): open a pairing, poll for
//!   the token, then read (long-poll) what to show, fetch its raster and acknowledge it.
//!   Unauthenticated (pairing) or
//!   [`CardDisplayDevice`](crate::card_displays::extractor::CardDisplayDevice) only; per-IP
//!   limited, outside the per-user limiter.
//! * [`pairing`] — the signed-in user's side of pairing: preview and approve a code (the
//!   shared device pairing cores).
//! * [`manage`] — the user's displays: list, rename, unpair.
//! * [`card`] — what a display shows: send a card, clear it, preview the exact raster.
//!
//! Every route here is out of OpenAPI: the user's are `SessionUser` (v1 — a delegated
//! credential never manages a display or sends a card to one) and the device routes are a
//! device protocol, not part of the public data API.

pub mod card;
pub mod device;
pub mod dto;
pub mod manage;
pub mod pairing;

/// Body cap of every card-display JSON route: a few fields of short text.
pub const MAX_CARD_DISPLAY_REQUEST_BYTES: usize = crate::devices::MAX_DEVICE_REQUEST_BYTES;
