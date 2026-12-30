//! HTTP surface of the life-counter devices (`crate::life_devices`, `LIFE_DEVICES_ENABLED`).
//! None of it is registered while the flag is off.
//!
//! * [`device`] — the device protocol under `/api/life-devices/device/…` (the firmware's
//!   contract, `docs/api-contracts.md#life-counter-devices-api-contract`): open a pairing,
//!   poll for the token, then list / start / read (long poll) the owner's games and change a
//!   seat's life. Unauthenticated (pairing) or
//!   [`LifeCounterDevice`](crate::life_devices::extractor::LifeCounterDevice) only; per-IP
//!   limited, outside the per-user limiter.
//! * [`voice`] — the rest of that protocol, only while the server can print by voice: a clip
//!   into words, words into prints to confirm, a confirmed one onto the owner's printer.
//! * [`pairing`] — the signed-in user's side of pairing: preview and approve a code (the
//!   shared device pairing cores).
//! * [`manage`] — the user's life counters: list, rename, unpair.
//!
//! Every route here is out of OpenAPI: management is `SessionUser` (SPA session flow — a
//! delegated credential never pairs, lists, renames or unpairs a device) and the device
//! routes are a device protocol, not part of the public data API.

pub mod device;
pub mod dto;
pub mod manage;
pub mod pairing;
pub mod voice;

/// Body cap of every life-device JSON route: a few fields of short text.
pub const MAX_LIFE_DEVICE_REQUEST_BYTES: usize = crate::devices::MAX_DEVICE_REQUEST_BYTES;
