//! The HTTP halves every paired-device kind shares (`crate::devices`): the pairing wire
//! shapes ([`dto`]) and the pairing cores ([`pairing`]) each kind's thin handlers call with
//! its [`DeviceKind`](crate::devices::DeviceKind) — the printer's (`handlers::printers`) and
//! the life counter's (`handlers::life_devices`). Same steps, same shapes, same refusals;
//! only the paths, the token prefix, the id field of the token response and the cap differ.

pub mod dto;
pub mod pairing;
pub mod raster;
