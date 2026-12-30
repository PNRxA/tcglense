//! Life-counter devices (`LIFE_DEVICES_ENABLED`, off by default): a small table device (the
//! reference device is the Guition JC3636K718C — an ESP32-S3, a round touch screen, a
//! turn-only knob) paired to one account, driving that account's **life-counter games**
//! (`handlers::tools::life`). The second paired-device kind: pairing, the `tcgd_`
//! credential, the long-poll wake-ups and the prune are the shared seam (`crate::devices`, [`DeviceKind::LifeCounter`]). Contract:
//! `docs/api-contracts.md#life-counter-devices-api-contract`.
//!
//! One concern per file:
//!
//! * [`view`] — the `DeviceGame` shape the device sees and its content-digest `version`;
//!   pure.
//! * [`changes`] — the remembered `change_id`s (idempotency of a retried delta).
//! * [`voice`] — a spoken print: the print assistant's cores run for the device's owner, and
//!   printing what it proposed.
//! * [`proposals`] — what was proposed to which device, and its exactly-once print.
//! * [`extractor`] — [`extractor::LifeCounterDevice`], the device's only credential.
//!
//! What the device may do is deliberately small (v1): list the owner's **active** `mtg`
//! games, start one (or a rematch), read one (with a bounded long poll that holds no DB
//! connection), and move one seat's **life** by a delta through the life counter's own
//! adjust core — so a device's change is recorded exactly like a tap in the app. No other
//! counter, no undo, no finishing. Where the server can print by voice
//! (`Config::life_voice_print_enabled`) it may also ask the print assistant about its game and
//! print **what the assistant proposed to it**, nothing it names itself. The token reaches
//! nothing else: every other route answers it with a plain `401`, and a foreign game is a
//! `404`.
//!
//! [`DeviceKind::LifeCounter`]: crate::devices::DeviceKind::LifeCounter

pub mod changes;
pub mod extractor;
pub mod proposals;
pub mod view;
pub mod voice;

/// The game slug a device's games belong to — fixed server-side in v1 (a later `?game=` is
/// reserved by the contract).
pub const DEVICE_GAME: &str = "mtg";

/// The longest `games/{id}?wait=` a device may ask for (seconds); longer is clamped.
pub const MAX_WAIT_SECS: u64 = 25;
const _: () = assert!(MAX_WAIT_SECS <= 25, "the contract caps a wait at 25 s");

/// How long a device's `change_id` is remembered.
pub const CHANGE_RETENTION: chrono::Duration = chrono::Duration::hours(24);

/// How long a proposed print may be confirmed.
pub const PROPOSAL_TTL: chrono::Duration = chrono::Duration::minutes(10);

/// How long a proposal that printed keeps answering a repeat with its job: as long as the job's
/// own row lives.
pub const PRINTED_PROPOSAL_RETENTION: chrono::Duration = crate::printers::JOB_RETENTION;

/// `GET /games?limit=`: default and ceiling.
pub const DEFAULT_GAMES: u64 = 10;
pub const MAX_GAMES: u64 = 20;

/// The largest single delta a device may send — the life counter's own per-commit bound.
pub const MAX_DELTA: i32 = 1_000;

/// Seats a device may ask a new game for: one up to the life counter's own seat cap.
pub const MAX_PLAYER_COUNT: i64 = 12;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::DeviceKind;

    #[test]
    fn the_device_bounds_are_the_life_counters_own() {
        assert_eq!(DeviceKind::LifeCounter.token_prefix(), "tcgd_");
        assert_eq!(DeviceKind::LifeCounter.max_per_user(), 12);
        assert!(crate::handlers::tools::life::validate_delta(MAX_DELTA).is_ok());
        assert!(crate::handlers::tools::life::validate_delta(MAX_DELTA + 1).is_err());
        assert_eq!(
            usize::try_from(MAX_PLAYER_COUNT).unwrap(),
            crate::handlers::tools::life::MAX_PLAYERS
        );
    }
}
