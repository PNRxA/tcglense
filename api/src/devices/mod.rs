//! Paired physical devices, whatever they are: the machinery every **device kind** shares —
//! a thermal printer (`crate::printers`, `PRINTERS_ENABLED`), a table life counter
//! (`crate::life_devices`, `LIFE_DEVICES_ENABLED`) and an e-paper card display
//! (`crate::card_displays`, `CARD_DISPLAYS_ENABLED`). One concern per file:
//!
//! * [`codes`] — the pairing code a person types (8 characters, 40 bits); pure.
//! * [`pairing`] — the device-initiated pairing (device code flow): open, preview, approve,
//!   and the exactly-once token exchange, per kind.
//! * [`store`] — the paired devices: token resolution, list / rename / unpair, the
//!   password-reset sweep. **Every query names its kind**; nothing outside this module reads
//!   `paired_devices` / `device_pairings` (pinned by a source scan below).
//! * [`extractor`] — resolving a device route's bearer for one kind (each kind wraps it in
//!   its own extractor).
//! * [`signals`] — the in-process wake-ups behind every long poll; [`long_poll`] — the bounded
//!   wait itself.
//! * [`prune`] — the housekeeping pass (`tasks.rs`).
//!
//! A kind is a [`DeviceKind`] variant: its own token prefix, pairing page, per-account cap
//! and routes. Codes, secrets, tokens and ids never cross kinds — a printer's code is the
//! generic 404 on the life counter's pairing page, a life counter's token a plain 401 on the
//! printer's device routes. Every device token is a plain 401 everywhere but its own kind's
//! device routes ([`is_device_token`] in `auth::extractor::resolve_principal`).

pub mod codes;
pub mod extractor;
pub mod long_poll;
pub mod pairing;
pub mod prune;
pub mod signals;
pub mod store;

use chrono::Duration;

/// A kind of paired device. Stored as [`DeviceKind::slug`] in the `kind` column of
/// `paired_devices` and `device_pairings`; a new kind is a variant here (and its routes),
/// never a migration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Printer,
    LifeCounter,
    CardDisplay,
}

impl DeviceKind {
    pub const ALL: [DeviceKind; 3] = [Self::Printer, Self::LifeCounter, Self::CardDisplay];

    /// The stored `kind` value.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Printer => "printer",
            Self::LifeCounter => "life_counter",
            Self::CardDisplay => "card_display",
        }
    }

    /// The label every token of this kind starts with — distinct per kind and from a session
    /// JWT (three base64url segments), a `tcgl_` API key, a `tcgo_` OAuth token and the
    /// OAuth `tcgc_` / `tcgr_` labels, so no extractor can mistake one for another.
    pub fn token_prefix(self) -> &'static str {
        match self {
            Self::Printer => "tcgp_",
            Self::LifeCounter => "tcgd_",
            // e-paper.
            Self::CardDisplay => "tcge_",
        }
    }

    /// At most this many devices of this kind per account; the next approval is a `422`.
    pub fn max_per_user(self) -> u64 {
        match self {
            Self::Printer => 5,
            // Room for one unit per seat of the largest table the life counter seats.
            Self::LifeCounter => 12,
            Self::CardDisplay => 12,
        }
    }

    /// The SPA page a person types (or scans) this kind's pairing code on.
    pub fn pair_page(self) -> &'static str {
        match self {
            Self::Printer => "/printers/pair",
            Self::LifeCounter => "/life-devices/pair",
            Self::CardDisplay => "/card-displays/pair",
        }
    }

    /// The noun the cap message uses (`"…maximum of 5 printers…"`).
    pub fn noun(self) -> &'static str {
        match self {
            Self::Printer => "printer",
            Self::LifeCounter => "life counter",
            Self::CardDisplay => "card display",
        }
    }
}

/// Whether `token` carries any device kind's label — the shared refusal in
/// `resolve_principal` (a device token is a plain 401 on every ordinary route).
pub fn is_device_token(token: &str) -> bool {
    DeviceKind::ALL
        .iter()
        .any(|kind| token.starts_with(kind.token_prefix()))
}

/// How long a pairing request stays approvable, and (re-armed at approval) how long an
/// approved pairing waits for the device's token exchange.
pub const PAIRING_TTL: Duration = Duration::minutes(10);

/// The poll interval the device is told to use against `/token` (seconds).
pub const PAIRING_POLL_INTERVAL_SECS: i64 = 5;

/// A device counts as online when it was last seen this recently (seconds).
pub const ONLINE_WINDOW_SECS: i64 = 60;

/// Max characters of a device's name (the user's label).
pub const MAX_DEVICE_NAME_CHARS: usize = 40;

/// Max characters of the device-reported `model` / `firmware`.
pub const MAX_DEVICE_FIELD_CHARS: usize = 40;

/// Body cap of every small device JSON route (pairing, token poll, preview, approve, rename,
/// a life delta): a few fields of short text.
pub const MAX_DEVICE_REQUEST_BYTES: usize = 4 * 1024;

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

    #[test]
    fn every_kind_has_its_own_prefix_and_none_shadows_another_credential() {
        for (i, a) in DeviceKind::ALL.iter().enumerate() {
            for b in &DeviceKind::ALL[i + 1..] {
                assert!(!a.token_prefix().starts_with(b.token_prefix()));
                assert!(!b.token_prefix().starts_with(a.token_prefix()));
                assert_ne!(a.slug(), b.slug());
                assert_ne!(a.pair_page(), b.pair_page());
            }
            for taken in ["tcgl_", "tcgo_", "tcgc_", "tcgr_"] {
                assert_ne!(a.token_prefix(), taken, "{a:?}");
            }
            assert!(is_device_token(&format!("{}abc", a.token_prefix())));
        }
        // The printer's wire contract: `tcgp_`, five per account.
        assert_eq!(DeviceKind::Printer.token_prefix(), "tcgp_");
        assert_eq!(DeviceKind::Printer.max_per_user(), 5);
        assert!(!is_device_token("tcgl_abc"));
        assert!(!is_device_token("eyJ.a.b"));
    }

    /// Defence in depth for "every query names its kind": the device tables are only ever
    /// queried from this module, where every predicate carries a `kind`. A query anywhere
    /// else (a printer list that forgot its kind would show life counters) fails this scan.
    #[test]
    fn the_device_tables_are_queried_only_from_this_module() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        scan(&src, &src.join("devices"), &mut offenders);
        assert!(
            offenders.is_empty(),
            "query paired_devices / device_pairings only through crate::devices::store / \
             pairing / prune (every predicate names its kind): {offenders:#?}"
        );
    }

    fn scan(dir: &std::path::Path, allowed: &std::path::Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                // The HTTP-level suites seed and age rows directly, like every other suite.
                if path.starts_with(allowed) || path.ends_with("security_tests") {
                    continue;
                }
                scan(&path, allowed, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                // The migration's own preservation check reads the rows it seeded.
                if path.to_string_lossy().contains("migrator") {
                    continue;
                }
                for needle in ["PairedDevice::", "DevicePairing::"] {
                    if text.contains(needle) {
                        out.push(format!("{} uses {needle}", path.display()));
                    }
                }
            }
        }
    }
}
