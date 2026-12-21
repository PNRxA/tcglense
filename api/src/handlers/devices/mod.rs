//! The HTTP halves every paired-device kind shares (`crate::devices`): the pairing wire
//! shapes ([`dto`]) and the pairing cores ([`pairing`]) each kind's thin handlers call with
//! its [`DeviceKind`](crate::devices::DeviceKind) — the printer's (`handlers::printers`), the
//! life counter's (`handlers::life_devices`) and the card display's
//! (`handlers::card_displays`). Same steps, same shapes, same refusals; only the paths, the
//! token prefix, the id field of the token response and the cap differ. [`raster`] serves a
//! packed raster whole or in chunks (the printer's jobs, the card display's frames).

pub mod dto;
pub mod pairing;
pub mod raster;
