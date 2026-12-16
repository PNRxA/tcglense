//! **The one eligibility seam**: which stored printings the almanac counts, decided once per
//! printing here — the timeline, the records and the colour pie all read its verdict, so no
//! two figures can disagree on what a "card" is.
//!
//! A printing counts when it is (in this order — an excluded printing is tallied under the
//! first rule it fails): a row the grids list (the folded foil-★ variants are already absent:
//! the load reads through [`crate::handlers::catalog::catalog_cards`]), paper (neither the
//! printing nor its set digital-only), English, a game card (its layout not in
//! [`EXCLUDED_LAYOUTS`]), in a set of a counted type (not in [`EXCLUDED_SET_TYPES`]), dated (its
//! own release date, else its set's) and released (on or before the `as_of` date, when
//! known). A counted printing in a joke set ([`DESIGN_EXCLUDED_SET_TYPES`]) counts as a
//! printing but not as a card's design: Gleemax's mana value of 1,000,000 would otherwise be
//! every year's average and every record.

use chrono::{Datelike, NaiveDate};

use super::dto::AlmanacExcluded;

/// Layouts that are not cards of the game: tokens, emblems, art-series cards, and the
/// oversized casual-variant cards (planes, schemes, vanguards) — none is built into a deck, and
/// all would drag the mana value and colour figures (every one is a colourless 0).
pub(super) const EXCLUDED_LAYOUTS: [&str; 7] = [
    "token",
    "double_faced_token",
    "emblem",
    "art_series",
    "planar",
    "scheme",
    "vanguard",
];

/// Set types whose printings never count: token sets, memorabilia (gold-bordered,
/// oversized and other display reprints) and minigame inserts.
pub(super) const EXCLUDED_SET_TYPES: [&str; 3] = ["memorabilia", "token", "minigame"];

/// Set types whose printings count as printings, but never as a card's design.
pub(super) const DESIGN_EXCLUDED_SET_TYPES: [&str; 1] = ["funny"];

/// What a printing brings to the verdict.
#[derive(Debug, Clone, Copy)]
pub(super) struct PrintingFacts<'a> {
    pub digital: bool,
    pub lang: &'a str,
    pub layout: Option<&'a str>,
    pub released_at: Option<&'a str>,
}

/// What its set brings (`None` when the set row is missing: nothing set-level excludes it).
#[derive(Debug, Clone, Copy)]
pub(super) struct SetFacts<'a> {
    pub set_type: Option<&'a str>,
    pub digital: bool,
    pub released_at: Option<&'a str>,
}

/// Why a printing is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Exclusion {
    Digital,
    NonEnglish,
    Layout,
    SetType,
    Undated,
    Future,
}

/// A counted printing: its release date and whether it counts as a card's design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Counted {
    pub released: NaiveDate,
    pub design: bool,
}

impl Counted {
    pub(super) fn year(&self) -> i32 {
        self.released.year()
    }
}

/// A stored `YYYY-MM-DD` date (anything after the tenth character ignored); `None` when it
/// doesn't parse.
pub(super) fn parse_date(value: Option<&str>) -> Option<NaiveDate> {
    let value = value?.trim();
    NaiveDate::parse_from_str(value.get(..10)?, "%Y-%m-%d").ok()
}

/// The verdict on one printing, judged against `as_of` (the card data's refresh date).
pub(super) fn classify(
    printing: PrintingFacts<'_>,
    set: Option<SetFacts<'_>>,
    as_of: Option<NaiveDate>,
) -> Result<Counted, Exclusion> {
    if printing.digital || set.is_some_and(|s| s.digital) {
        return Err(Exclusion::Digital);
    }
    if printing.lang != "en" {
        return Err(Exclusion::NonEnglish);
    }
    if printing
        .layout
        .is_some_and(|layout| EXCLUDED_LAYOUTS.contains(&layout))
    {
        return Err(Exclusion::Layout);
    }
    let set_type = set.and_then(|s| s.set_type);
    if set_type.is_some_and(|t| EXCLUDED_SET_TYPES.contains(&t)) {
        return Err(Exclusion::SetType);
    }
    let released = parse_date(printing.released_at)
        .or_else(|| parse_date(set.and_then(|s| s.released_at)))
        .ok_or(Exclusion::Undated)?;
    if as_of.is_some_and(|as_of| released > as_of) {
        return Err(Exclusion::Future);
    }
    Ok(Counted {
        released,
        design: !set_type.is_some_and(|t| DESIGN_EXCLUDED_SET_TYPES.contains(&t)),
    })
}

/// Whether a set counts as "released" in a year: paper, a counted type, dated on or before
/// `as_of`. The set-level twin of [`classify`] (same rules, same order).
pub(super) fn set_release(set: SetFacts<'_>, as_of: Option<NaiveDate>) -> Option<NaiveDate> {
    if set.digital
        || set
            .set_type
            .is_some_and(|t| EXCLUDED_SET_TYPES.contains(&t))
    {
        return None;
    }
    let released = parse_date(set.released_at)?;
    (!as_of.is_some_and(|as_of| released > as_of)).then_some(released)
}

impl AlmanacExcluded {
    pub(super) fn tally(&mut self, why: Exclusion) {
        let slot = match why {
            Exclusion::Digital => &mut self.digital,
            Exclusion::NonEnglish => &mut self.non_english,
            Exclusion::Layout => &mut self.layout,
            Exclusion::SetType => &mut self.set_type,
            Exclusion::Undated => &mut self.undated,
            Exclusion::Future => &mut self.future,
        };
        *slot += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printing<'a>(released: Option<&'a str>) -> PrintingFacts<'a> {
        PrintingFacts {
            digital: false,
            lang: "en",
            layout: Some("normal"),
            released_at: released,
        }
    }

    fn set<'a>(set_type: &'a str, released: Option<&'a str>) -> SetFacts<'a> {
        SetFacts {
            set_type: Some(set_type),
            digital: false,
            released_at: released,
        }
    }

    fn day(s: &str) -> NaiveDate {
        parse_date(Some(s)).unwrap()
    }

    #[test]
    fn a_paper_english_game_card_counts_with_its_own_date() {
        let verdict = classify(
            printing(Some("2003-07-28")),
            Some(set("expansion", Some("1999-01-01"))),
            Some(day("2026-01-01")),
        )
        .unwrap();
        assert_eq!(verdict.year(), 2003);
        assert!(verdict.design);
    }

    #[test]
    fn each_rule_excludes_in_order() {
        let as_of = Some(day("2026-01-01"));
        let digital = PrintingFacts {
            digital: true,
            lang: "ja",
            ..printing(Some("2020-01-01"))
        };
        assert_eq!(classify(digital, None, as_of), Err(Exclusion::Digital));
        let digital_set = SetFacts {
            digital: true,
            ..set("expansion", None)
        };
        assert_eq!(
            classify(printing(Some("2020-01-01")), Some(digital_set), as_of),
            Err(Exclusion::Digital)
        );
        let japanese = PrintingFacts {
            lang: "ja",
            ..printing(Some("2020-01-01"))
        };
        assert_eq!(classify(japanese, None, as_of), Err(Exclusion::NonEnglish));
        for layout in EXCLUDED_LAYOUTS {
            let row = PrintingFacts {
                layout: Some(layout),
                ..printing(Some("2020-01-01"))
            };
            assert_eq!(
                classify(row, None, as_of),
                Err(Exclusion::Layout),
                "{layout}"
            );
        }
        for set_type in EXCLUDED_SET_TYPES {
            assert_eq!(
                classify(
                    printing(Some("2020-01-01")),
                    Some(set(set_type, None)),
                    as_of
                ),
                Err(Exclusion::SetType),
                "{set_type}"
            );
        }
        assert_eq!(
            classify(printing(Some("garbage")), Some(set("core", None)), as_of),
            Err(Exclusion::Undated)
        );
        assert_eq!(
            classify(printing(Some("2026-01-02")), None, as_of),
            Err(Exclusion::Future)
        );
    }

    #[test]
    fn the_set_date_is_the_fallback_and_as_of_is_inclusive() {
        let verdict = classify(
            printing(None),
            Some(set("core", Some("2026-01-01"))),
            Some(day("2026-01-01")),
        )
        .unwrap();
        assert_eq!(verdict.released, day("2026-01-01"));
        // No as_of: nothing is judged future.
        assert!(classify(printing(Some("2999-01-01")), None, None).is_ok());
    }

    #[test]
    fn a_joke_set_printing_counts_but_not_as_design() {
        let verdict =
            classify(printing(Some("2004-11-19")), Some(set("funny", None)), None).unwrap();
        assert!(!verdict.design);
    }

    #[test]
    fn set_releases_follow_the_same_rules() {
        let as_of = Some(day("2026-01-01"));
        assert_eq!(
            set_release(set("expansion", Some("2025-02-07")), as_of),
            Some(day("2025-02-07"))
        );
        assert_eq!(set_release(set("token", Some("2025-02-07")), as_of), None);
        assert_eq!(set_release(set("core", Some("2026-03-01")), as_of), None);
        assert_eq!(set_release(set("core", None), as_of), None);
        let digital = SetFacts {
            digital: true,
            ..set("alchemy", Some("2022-01-01"))
        };
        assert_eq!(set_release(digital, as_of), None);
    }
}
