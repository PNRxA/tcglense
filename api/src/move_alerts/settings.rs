//! The big-move subscription's **settings vocabulary**, written once for both of its readers:
//! the session-only settings write (`PUT /api/alerts/channels`, which validates a submitted value
//! to a `422` before anything is written) and the evaluator, which parses the stored row back
//! into a typed [`MoveSettings`]. Five columns on the user's `alert_channels` row:
//! `collection_move_{enabled,percent,window_days,min_price,direction}`.

use crate::entities::alert_channel;
use crate::error::AppError;
use crate::handlers::alerts::MAX_THRESHOLD_CENTS;
use crate::handlers::shared::valuation::{format_cents, price_cents};

/// The smallest threshold a user may pick, in whole percent — also the floor the evaluator's
/// shared per-window movers map is cut at, so no user's threshold can fall below what it holds.
pub(crate) const MIN_PERCENT: i32 = 5;
/// The largest threshold a user may pick (a 10× move).
pub(crate) const MAX_PERCENT: i32 = 1_000;
/// The largest threshold a `down` subscription may pick. A drop is `(prev − now) / prev` with
/// `prev > 0`, and a pair whose latest price is zero never forms (the trends' implausible-pair
/// guard drops a sub-dime low ≥ 500× apart, which `now = 0` always is), so every drop the
/// evaluator sees is **under** 100% — a whole-percent threshold above 99 could never fire.
/// `both` keeps [`MAX_PERCENT`]: a rise can exceed 100%.
pub(crate) const MAX_DOWN_PERCENT: i32 = 99;
/// The windows a user may pick, in days.
pub(crate) const WINDOW_DAYS: [i32; 3] = [1, 7, 30];
/// The longest window — how long a ledger row can still matter (the prune keeps a margin).
pub(crate) const MAX_WINDOW_DAYS: i32 = 30;

/// The defaults a new settings row (and the migration's column defaults) carry.
pub(crate) const DEFAULT_PERCENT: i32 = 25;
pub(crate) const DEFAULT_WINDOW_DAYS: i32 = 7;
pub(crate) const DEFAULT_MIN_PRICE: &str = "1.00";
pub(crate) const DEFAULT_DIRECTION: &str = "up";

/// Which way a move must go to count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoveDirection {
    Up,
    Down,
    Both,
}

impl MoveDirection {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            "both" => Some(Self::Both),
            _ => None,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Both => "both",
        }
    }

    /// Whether a non-zero `change` (cents) goes this way.
    pub(crate) fn admits(self, change: i64) -> bool {
        match self {
            Self::Up => change > 0,
            Self::Down => change < 0,
            Self::Both => change != 0,
        }
    }
}

/// One subscriber's big-move settings, typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MoveSettings {
    /// Whole percent, [`MIN_PERCENT`]..=[`MAX_PERCENT`].
    pub(crate) percent: i32,
    /// One of [`WINDOW_DAYS`].
    pub(crate) window_days: i32,
    /// The floor in cents: the higher of a move's two prices must reach it.
    pub(crate) min_cents: i64,
    pub(crate) direction: MoveDirection,
}

impl MoveSettings {
    /// Parse a stored row's settings; `None` for a value the write would have refused (only a
    /// hand-edited row) — the evaluator skips that user rather than guessing.
    pub(crate) fn from_row(
        percent: i32,
        window_days: i32,
        min_price: &str,
        direction: &str,
    ) -> Option<Self> {
        Some(Self {
            percent: validate_percent(percent).ok()?,
            window_days: validate_window_days(window_days).ok()?,
            min_cents: i64::try_from(min_price_cents(min_price).ok()?).ok()?,
            direction: MoveDirection::parse(direction)?,
        })
    }
}

/// `percent` in [`MIN_PERCENT`]..=[`MAX_PERCENT`], else a `422`.
pub(crate) fn validate_percent(percent: i32) -> Result<i32, AppError> {
    if (MIN_PERCENT..=MAX_PERCENT).contains(&percent) {
        Ok(percent)
    } else {
        Err(AppError::Validation(format!(
            "collection_move_percent must be between {MIN_PERCENT} and {MAX_PERCENT}"
        )))
    }
}

/// `window_days` one of [`WINDOW_DAYS`], else a `422`.
pub(crate) fn validate_window_days(window_days: i32) -> Result<i32, AppError> {
    if WINDOW_DAYS.contains(&window_days) {
        Ok(window_days)
    } else {
        Err(AppError::Validation(
            "collection_move_window_days must be 1, 7 or 30".to_string(),
        ))
    }
}

/// `direction` one of `up` / `down` / `both`, else a `422`.
pub(crate) fn validate_direction(direction: &str) -> Result<&'static str, AppError> {
    MoveDirection::parse(direction)
        .map(MoveDirection::as_str)
        .ok_or_else(|| {
            AppError::Validation(
                "collection_move_direction must be 'up', 'down' or 'both'".to_string(),
            )
        })
}

/// A floor in cents: a number from zero to the alert threshold cap.
fn min_price_cents(min_price: &str) -> Result<i128, AppError> {
    let cents = price_cents(Some(min_price)).ok_or_else(|| {
        AppError::Validation("collection_move_min_price must be a number".to_string())
    })?;
    if cents < 0 {
        return Err(AppError::Validation(
            "collection_move_min_price must not be negative".to_string(),
        ));
    }
    if cents > MAX_THRESHOLD_CENTS {
        return Err(AppError::Validation(
            "collection_move_min_price is too large".to_string(),
        ));
    }
    Ok(cents)
}

/// Parse + normalise the price floor to a canonical 2-dp decimal (via integer cents, like an
/// alert threshold — but zero is allowed: "any price"). Negative, unparseable or over the
/// threshold cap is a `422`.
pub(crate) fn normalize_min_price(min_price: &str) -> Result<String, AppError> {
    min_price_cents(min_price).map(format_cents)
}

/// The settings as a submitted PUT leaves them: each `Some` field validated and applied over
/// `current` (the saved row's values, or the defaults for a user with no row yet); an omitted
/// field keeps what is saved. Returns the five column values, or the first `422`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MoveColumns {
    pub(crate) enabled: bool,
    pub(crate) percent: i32,
    pub(crate) window_days: i32,
    pub(crate) min_price: String,
    pub(crate) direction: String,
}

impl MoveColumns {
    /// The defaults a user with no settings row starts from.
    pub(crate) fn defaults() -> Self {
        Self {
            enabled: false,
            percent: DEFAULT_PERCENT,
            window_days: DEFAULT_WINDOW_DAYS,
            min_price: DEFAULT_MIN_PRICE.to_string(),
            direction: DEFAULT_DIRECTION.to_string(),
        }
    }

    /// The values saved on a settings row.
    pub(crate) fn of(row: &alert_channel::Model) -> Self {
        Self {
            enabled: row.collection_move_enabled,
            percent: row.collection_move_percent,
            window_days: row.collection_move_window_days,
            min_price: row.collection_move_min_price.clone(),
            direction: row.collection_move_direction.clone(),
        }
    }

    /// Apply a PUT's present fields over `self`, validating each.
    pub(crate) fn apply(
        mut self,
        enabled: Option<bool>,
        percent: Option<i32>,
        window_days: Option<i32>,
        min_price: Option<&str>,
        direction: Option<&str>,
    ) -> Result<Self, AppError> {
        if let Some(percent) = percent {
            self.percent = validate_percent(percent)?;
        }
        if let Some(window_days) = window_days {
            self.window_days = validate_window_days(window_days)?;
        }
        if let Some(min_price) = min_price {
            self.min_price = normalize_min_price(min_price)?;
        }
        if let Some(direction) = direction {
            self.direction = validate_direction(direction)?.to_string();
        }
        if let Some(enabled) = enabled {
            self.enabled = enabled;
        }
        // Judged on the merged values (patch semantics): saving `down` over a saved 200% — or
        // 200% over a saved `down` — is the same impossible subscription.
        if self.direction == MoveDirection::Down.as_str() && self.percent > MAX_DOWN_PERCENT {
            return Err(AppError::Validation(format!(
                "collection_move_percent must be at most {MAX_DOWN_PERCENT} when \
                 collection_move_direction is 'down' (a drop can't reach 100%)"
            )));
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_bounds_are_inclusive() {
        assert!(validate_percent(5).is_ok());
        assert!(validate_percent(1000).is_ok());
        assert!(validate_percent(4).is_err());
        assert!(validate_percent(1001).is_err());
        assert!(validate_percent(-25).is_err());
    }

    #[test]
    fn windows_are_a_closed_set() {
        for ok in [1, 7, 30] {
            assert!(validate_window_days(ok).is_ok());
        }
        for bad in [0, 2, 14, 31, 365, -7] {
            assert!(validate_window_days(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn min_price_normalises_and_allows_zero() {
        assert_eq!(normalize_min_price("1").unwrap(), "1.00");
        assert_eq!(normalize_min_price(" 2.5 ").unwrap(), "2.50");
        assert_eq!(normalize_min_price("0").unwrap(), "0.00");
        assert_eq!(normalize_min_price("1000000").unwrap(), "1000000.00");
        for bad in ["-1", "abc", "", "1000000.01", "NaN", "inf"] {
            assert!(normalize_min_price(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_omitted_field_keeps_what_is_saved() {
        let saved = MoveColumns {
            enabled: true,
            percent: 40,
            window_days: 30,
            min_price: "5.00".into(),
            direction: "both".into(),
        };
        assert_eq!(
            saved.clone().apply(None, None, None, None, None).unwrap(),
            saved
        );
        let changed = saved
            .clone()
            .apply(Some(false), Some(10), None, Some("0.5"), Some("down"))
            .unwrap();
        assert!(!changed.enabled);
        assert_eq!(changed.percent, 10);
        assert_eq!(changed.window_days, 30);
        assert_eq!(changed.min_price, "0.50");
        assert_eq!(changed.direction, "down");
        assert!(saved.apply(None, None, Some(14), None, None).is_err());
    }

    #[test]
    fn a_drop_threshold_must_be_reachable_on_the_merged_values() {
        let up = MoveColumns {
            percent: 200,
            direction: "up".into(),
            ..MoveColumns::defaults()
        };
        // `down` over a saved 200% is refused, as is 200% over a saved `down`.
        assert!(
            up.clone()
                .apply(None, None, None, None, Some("down"))
                .is_err()
        );
        let down = MoveColumns {
            percent: 50,
            direction: "down".into(),
            ..MoveColumns::defaults()
        };
        assert!(
            down.clone()
                .apply(None, Some(100), None, None, None)
                .is_err()
        );
        assert_eq!(
            down.clone()
                .apply(None, Some(99), None, None, None)
                .unwrap()
                .percent,
            99
        );
        // Changing both together is fine; `both` keeps the full range (a rise can pass 100%).
        assert!(
            up.clone()
                .apply(None, Some(99), None, None, Some("down"))
                .is_ok()
        );
        assert!(up.apply(None, None, None, None, Some("both")).is_ok());
        assert!(
            down.apply(None, Some(1000), None, None, Some("both"))
                .is_ok()
        );
    }

    #[test]
    fn stored_settings_parse_or_skip() {
        let parsed = MoveSettings::from_row(25, 7, "1.00", "up").unwrap();
        assert_eq!(parsed.min_cents, 100);
        assert_eq!(parsed.direction, MoveDirection::Up);
        assert!(MoveSettings::from_row(3, 7, "1.00", "up").is_none());
        assert!(MoveSettings::from_row(25, 3, "1.00", "up").is_none());
        assert!(MoveSettings::from_row(25, 7, "x", "up").is_none());
        assert!(MoveSettings::from_row(25, 7, "1.00", "sideways").is_none());
    }

    #[test]
    fn direction_admits_its_sign() {
        assert!(MoveDirection::Up.admits(1) && !MoveDirection::Up.admits(-1));
        assert!(MoveDirection::Down.admits(-1) && !MoveDirection::Down.admits(1));
        assert!(MoveDirection::Both.admits(1) && MoveDirection::Both.admits(-1));
        assert!(!MoveDirection::Both.admits(0));
    }
}
