//! The price-movement **window** vocabulary: the `?window=` tokens (`day` … `all_time`) and
//! how far back each reaches. One seam so the collection movers, the collection value change
//! and the catalog-wide market trends name and measure their windows identically — plus the
//! `?min_price=` floor vocabulary ([`PCT_FLOORS_USD`], [`parse_pct_floor`]) the percentage
//! mover lists of the collection movers and the market trends share.

use crate::error::AppError;

/// One requested price-movement window. In the collection movers a `None` window means "every
/// window" — the original all-windows response. Shared by the collection movers, the
/// collection value change (`handlers::collection::value_change`) and the catalog-wide market
/// trends (`handlers::catalog::trends`), whose `?window=` all take these tokens so the
/// surfaces speak one vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum MoverWindowSel {
    Day,
    Week,
    Month,
    Year,
    TwoYear,
    ThreeYear,
    AllTime,
}

impl MoverWindowSel {
    /// Parse a wire token into a window, or a `422` for anything else (mirrors
    /// `PriceRange::parse`). The tokens match the response field names, so the SPA passes the
    /// window it already keys on with no mapping.
    pub(crate) fn parse(value: &str) -> Result<Self, AppError> {
        Ok(match value {
            "day" => Self::Day,
            "week" => Self::Week,
            "month" => Self::Month,
            "year" => Self::Year,
            "two_year" => Self::TwoYear,
            "three_year" => Self::ThreeYear,
            "all_time" => Self::AllTime,
            other => {
                return Err(AppError::Validation(format!(
                    "unknown movers window {other:?}; expected one of \
                     day/week/month/year/two_year/three_year/all_time"
                )));
            }
        })
    }

    /// The wire token, reused in the analytics-cache params segment (value-change's whole
    /// segment; the movers' `<token>:min<floor>`, where an absent window is an empty token).
    pub(crate) fn token(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Year => "year",
            Self::TwoYear => "two_year",
            Self::ThreeYear => "three_year",
            Self::AllTime => "all_time",
        }
    }

    /// How many calendar days the window reaches back from its reference date — the one
    /// definition of each window's baseline target (`latest − days`). `None` for `AllTime`,
    /// which has no shared calendar anchor (each finish uses its own earliest price).
    pub(crate) const fn lookback_days(self) -> Option<i64> {
        match self {
            Self::Day => Some(1),
            Self::Week => Some(7),
            Self::Month => Some(30),
            Self::Year => Some(365),
            Self::TwoYear => Some(730),
            Self::ThreeYear => Some(1095),
            Self::AllTime => None,
        }
    }
}

/// The allowed percentage-list price floors, in whole dollars — the `?min_price=` tokens of the
/// collection movers and the market trends. The first is the default. A tiny closed set
/// because it is part of their cache keys (the trends memo's and the CDN's, the movers'
/// analytics-cache params segment).
pub(crate) const PCT_FLOORS_USD: [u32; 4] = [1, 5, 20, 100];

/// The requested percentage-list floor in whole dollars: one of [`PCT_FLOORS_USD`] (absent or
/// blank = the first), anything else a `422`.
pub(crate) fn parse_pct_floor(value: Option<&str>) -> Result<u32, AppError> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(PCT_FLOORS_USD[0]);
    };
    PCT_FLOORS_USD
        .iter()
        .copied()
        .find(|floor| floor.to_string() == value)
        .ok_or_else(|| {
            AppError::Validation(format!(
                "unknown min_price {value:?}; expected one of {}",
                PCT_FLOORS_USD.map(|f| f.to_string()).join("/")
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mover_window_parse_accepts_tokens_and_422s_unknown() {
        for (token, expected) in [
            ("day", MoverWindowSel::Day),
            ("week", MoverWindowSel::Week),
            ("month", MoverWindowSel::Month),
            ("year", MoverWindowSel::Year),
            ("two_year", MoverWindowSel::TwoYear),
            ("three_year", MoverWindowSel::ThreeYear),
            ("all_time", MoverWindowSel::AllTime),
        ] {
            let parsed = MoverWindowSel::parse(token).expect("known token parses");
            assert_eq!(parsed, expected);
            // The token round-trips, so the SPA's response-field name is also the cache segment.
            assert_eq!(parsed.token(), token);
        }
        assert!(matches!(
            MoverWindowSel::parse("bogus"),
            Err(AppError::Validation(_))
        ));
    }

    #[test]
    fn lookback_days_match_the_window_names() {
        assert_eq!(MoverWindowSel::Day.lookback_days(), Some(1));
        assert_eq!(MoverWindowSel::Week.lookback_days(), Some(7));
        assert_eq!(MoverWindowSel::Month.lookback_days(), Some(30));
        assert_eq!(MoverWindowSel::Year.lookback_days(), Some(365));
        assert_eq!(MoverWindowSel::TwoYear.lookback_days(), Some(730));
        assert_eq!(MoverWindowSel::ThreeYear.lookback_days(), Some(1095));
        assert_eq!(MoverWindowSel::AllTime.lookback_days(), None);
    }

    #[test]
    fn pct_floor_parse_defaults_and_422s_unknown() {
        assert_eq!(parse_pct_floor(None).unwrap(), 1);
        assert_eq!(parse_pct_floor(Some(" ")).unwrap(), 1);
        for floor in PCT_FLOORS_USD {
            assert_eq!(parse_pct_floor(Some(&floor.to_string())).unwrap(), floor);
        }
        for bad in ["0", "2", "1.00", "-1", "abc"] {
            assert!(
                matches!(parse_pct_floor(Some(bad)), Err(AppError::Validation(_))),
                "{bad}"
            );
        }
    }
}
