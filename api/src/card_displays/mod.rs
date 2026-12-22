//! Card displays (`CARD_DISPLAYS_ENABLED`, off by default): an e-paper device (the reference
//! hardware is the Xteink X3 / X4 / X4 Pro e-readers) paired to one account, showing the card
//! the user last sent it. The third paired-device kind: pairing, the `tcge_` credential, the
//! long-poll wake-ups and the prune are the shared seam (`crate::devices`,
//! [`DeviceKind::CardDisplay`]). Contract:
//! `docs/api-contracts.md#card-displays-api-contract`.
//!
//! **Latest wins — not a queue.** A display has at most one current card, stored as an intent
//! (game, card, face, when), never as pixels; sending replaces it, clearing removes it,
//! nothing expires. The raster is rendered on demand for the panel the device last reported.
//!
//! One concern per file:
//!
//! * [`panel`] — the panel a device describes: its bounds, its upright canvas, its byte
//!   layout; pure.
//! * [`states`] — the `card_display_states` rows: the panel report, send, clear, ack.
//! * [`version`] — the content digest the device compares; pure.
//! * [`render`] — a decoded card image in, the panel's wire raster out; pure CPU.
//! * [`raster`] — the one core behind the device's raster read and the user's preview: the
//!   image through the lazy image cache, the render on the shared render pool, the memo.
//! * [`extractor`] — [`extractor::CardDisplayDevice`], the frame routes' only credential.
//!
//! Every user route is `SessionUser` (v1): no API key, OAuth app or MCP tool sends a card.
//!
//! [`DeviceKind::CardDisplay`]: crate::devices::DeviceKind::CardDisplay

pub mod extractor;
pub mod panel;
pub mod raster;
pub mod render;
pub mod states;
pub mod version;

/// The longest `state?wait=` a device may ask for (seconds); longer is clamped.
pub const MAX_WAIT_SECS: u64 = 25;

/// The sleep the server suggests before a display's next timed wake (`next_check_seconds`).
pub const NEXT_CHECK_SECS: u32 = 900;

/// Max characters of an ack's `detail`.
pub const MAX_ACK_DETAIL_CHARS: usize = 200;

#[cfg(test)]
mod tests {
    use crate::devices::DeviceKind;

    #[test]
    fn the_kinds_wire_constants_are_the_contracts() {
        assert_eq!(DeviceKind::CardDisplay.slug(), "card_display");
        assert_eq!(DeviceKind::CardDisplay.token_prefix(), "tcge_");
        assert_eq!(DeviceKind::CardDisplay.max_per_user(), 12);
        assert_eq!(DeviceKind::CardDisplay.pair_page(), "/card-displays/pair");
        assert_eq!(DeviceKind::CardDisplay.noun(), "card display");
    }
}
