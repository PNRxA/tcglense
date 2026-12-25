//! **The one definition of "this card is about to leave Standard."**
//!
//! Every surface that warns about rotation — a deck's legality verdict and its list header, the
//! collection's rotation read, the holdings lists' `leaving_standard` filter — asks this module,
//! so they can't disagree about a card.
//!
//! Two facts decide it, and neither is enough alone:
//!
//! * **When** — a curated [`Rotation`] (the provider publishes no date, and no list of sets).
//! * **Which cards** — the provider's own per-card legalities: legal in `standard` today and
//!   `not_legal` in `future`, the provider's name for Standard after the next rotation
//!   ([`is_leaving`] in Rust, [`leaving_condition`] in SQL). A set list couldn't answer this:
//!   legality belongs to the *card*, so a basic or Evolving Wilds printed in a leaving set stays
//!   (another printing keeps it legal), while the promo printing of a leaving card leaves.
//!   Missing data is unknown, never a warning; a banned card isn't legal now, so it has nothing
//!   to rotate out of (it is already a legality issue).
//!
//! `future` only means "after *this* rotation" until the rotation happens, so nothing here
//! answers without an [`upcoming`] event: from `rotates_on` (UTC) on, every surface is `null`
//! and the filter matches nothing, with no deploy needed.
//!
//! **Next year's rotation:** once Wizards has announced it *and* the provider's `future` flag
//! describes it, add an entry to [`ROTATIONS`] with its date, its sets and the sources. Check
//! the flag against the set list first: the cards [`is_leaving`] accepts should be exactly those
//! with a printing in a leaving set and none in a staying one.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use sea_orm::Condition;
use sea_orm::sea_query::Expr;
use serde::Serialize;

use crate::db::Dialect;
use crate::scryfall::search::legality_in;

/// The legality key of the format that rotates.
pub(crate) const FORMAT: &str = "standard";
/// The provider's key for that format as it will be after the next rotation.
const NEXT_FORMAT: &str = "future";

/// A set that leaves Standard at a rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RotatingSet {
    /// The set code, lower-case as the catalog stores it.
    #[schema(value_type = String)]
    pub code: &'static str,
    #[schema(value_type = String)]
    pub name: &'static str,
}

/// One announced Standard rotation.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Rotation {
    /// The first day the sets are out of tabletop Standard.
    pub rotates_on: NaiveDate,
    /// The sets that leave, oldest first — for display; the cards are the provider's call.
    pub sets: &'static [RotatingSet],
}

impl Rotation {
    /// `rotates_on` as it goes on the wire (`YYYY-MM-DD`).
    pub(crate) fn date(&self) -> String {
        self.rotates_on.to_string()
    }
}

const fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    // Evaluated at compile time: a date that doesn't exist fails the build.
    match NaiveDate::from_ymd_opt(year, month, day) {
        Some(date) => date,
        None => panic!("no such date"),
    }
}

const fn set(code: &'static str, name: &'static str) -> RotatingSet {
    RotatingSet { code, name }
}

/// Every curated rotation, oldest first.
const ROTATIONS: &[Rotation] = &[
    // Tabletop; MTG Arena follows on 2027-02-02. Foundations (fdn) stays, although it is a 2024
    // set. Sets:
    // https://magic.wizards.com/en/news/announcements/banned-and-restricted-october-12-2026
    // Date: https://magic.wizards.com/en/news/feature/collecting-nauctis-the-sunken-realm
    Rotation {
        rotates_on: date(2027, 1, 29),
        sets: &[
            set("woe", "Wilds of Eldraine"),
            set("lci", "The Lost Caverns of Ixalan"),
            set("mkm", "Murders at Karlov Manor"),
            set("otj", "Outlaws of Thunder Junction"),
            set("big", "The Big Score"),
            set("blb", "Bloomburrow"),
            set("dsk", "Duskmourn: House of Horror"),
        ],
    },
];

/// The next rotation as of `today`, or `None` when none is announced. The rotation day itself is
/// already too late: the sets are out.
pub(crate) fn upcoming(today: NaiveDate) -> Option<&'static Rotation> {
    ROTATIONS.iter().find(|r| today < r.rotates_on)
}

/// [`upcoming`] as of now (UTC) — what every request path reads.
pub(crate) fn current() -> Option<&'static Rotation> {
    upcoming(today())
}

#[cfg(not(test))]
fn today() -> NaiveDate {
    chrono::Utc::now().date_naive()
}

/// In tests "today" is a fixed day before the first curated rotation, so no test's outcome
/// depends on when it runs; [`test_clock::set_today`] moves it.
#[cfg(test)]
fn today() -> NaiveDate {
    test_clock::today()
}

#[cfg(test)]
pub(crate) mod test_clock {
    use std::cell::Cell;

    use chrono::NaiveDate;

    /// The day every test runs on unless it says otherwise.
    const TODAY: NaiveDate = super::date(2026, 12, 1);

    thread_local! {
        // Per thread, so parallel tests can't move each other's clock. `#[tokio::test]`'s
        // default runtime polls everything on the test's own thread.
        static OVERRIDE: Cell<Option<NaiveDate>> = const { Cell::new(None) };
    }

    pub(super) fn today() -> NaiveDate {
        OVERRIDE.get().unwrap_or(TODAY)
    }

    /// Restores the default day when dropped.
    pub(crate) struct ClockGuard;

    impl Drop for ClockGuard {
        fn drop(&mut self) {
            OVERRIDE.set(None);
        }
    }

    /// Make rotation believe it is `day` (`YYYY-MM-DD`) on this thread until the guard drops.
    #[must_use]
    pub(crate) fn set_today(day: &str) -> ClockGuard {
        OVERRIDE.set(Some(day.parse().expect("a YYYY-MM-DD date")));
        ClockGuard
    }

    /// [`set_today`] to the day the last curated rotation happens, the first with none upcoming.
    /// Read off the list, so appending next year's entry breaks no test.
    #[must_use]
    pub(crate) fn set_last_rotation_day() -> ClockGuard {
        let last = super::ROTATIONS.last().expect("a curated rotation");
        set_today(&last.date())
    }
}

/// Whether a card with these legalities leaves Standard at the upcoming rotation. Only
/// meaningful while there is one ([`current`]).
pub(crate) fn is_leaving(legalities: Option<&BTreeMap<String, String>>) -> bool {
    let status = |format: &str| legalities?.get(format).map(String::as_str);
    status(FORMAT) == Some("legal") && status(NEXT_FORMAT) == Some("not_legal")
}

/// [`is_leaving`] as a condition over the `cards.legalities` column, through the search
/// compiler's own legality leaf.
pub(crate) fn leaving_condition(dialect: Dialect) -> Condition {
    Condition::all()
        .add(legality_in(dialect, FORMAT, &["legal"]))
        .add(legality_in(dialect, NEXT_FORMAT, &["not_legal"]))
}

/// The cards that leave at the [`current`] rotation — nothing at all when none is announced.
pub(crate) fn leaving_now_condition(dialect: Dialect) -> Condition {
    match current() {
        Some(_) => leaving_condition(dialect),
        None => Condition::all().add(Expr::val(1).eq(0)),
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::{EntityTrait, IntoActiveModel, QueryFilter, QueryOrder};

    use super::*;
    use crate::entities::card;
    use crate::entities::prelude::Card;
    use crate::test_support::{card_model, migrated_memory_db};

    fn day(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    #[test]
    fn a_rotation_is_upcoming_until_the_day_it_happens() {
        let event = upcoming(day("2026-10-12")).expect("announced");
        assert_eq!(event.date(), "2027-01-29");
        assert_eq!(upcoming(day("2027-01-28")), Some(event));
        assert_ne!(upcoming(day("2027-01-29")), Some(event));

        let last = ROTATIONS.last().unwrap().rotates_on;
        assert_eq!(upcoming(last), None);
        assert_eq!(upcoming(last + chrono::Days::new(120)), None);
    }

    #[test]
    fn the_curated_rotations_are_in_order_and_their_codes_as_stored() {
        assert!(ROTATIONS.is_sorted_by_key(|r| r.rotates_on));
        for rotation in ROTATIONS {
            assert!(!rotation.sets.is_empty());
            for set in rotation.sets {
                assert_eq!(set.code, set.code.to_lowercase());
            }
        }
        let next = upcoming(day("2026-12-01")).unwrap();
        assert!(!next.sets.iter().any(|s| s.code == "fdn"));
    }

    /// Every shape the column takes: the Rust predicate and the SQL condition pick the same rows.
    #[tokio::test]
    async fn the_predicate_and_the_condition_agree() {
        let cases: &[(Option<&str>, bool)] = &[
            (Some(r#"{"standard":"legal","future":"not_legal"}"#), true),
            (Some(r#"{"standard":"legal","future":"legal"}"#), false),
            (Some(r#"{"standard":"banned","future":"not_legal"}"#), false),
            (Some(r#"{"standard":"legal","future":"banned"}"#), false),
            (
                Some(r#"{"standard":"not_legal","future":"not_legal"}"#),
                false,
            ),
            (Some(r#"{"standard":"not_legal","future":"legal"}"#), false),
            (Some(r#"{"standard":"legal"}"#), false),
            (Some(r#"{"future":"not_legal"}"#), false),
            (Some("{}"), false),
            (None, false),
        ];
        let db = migrated_memory_db().await;
        for (id, (legalities, _)) in (1..).zip(cases) {
            let model = card::Model {
                legalities: legalities.map(str::to_string),
                ..card_model(id)
            };
            Card::insert(model.into_active_model())
                .exec(&db)
                .await
                .unwrap();
        }
        let in_sql: Vec<i32> = Card::find()
            .filter(leaving_condition(Dialect::Sqlite))
            .order_by_asc(card::Column::Id)
            .all(&db)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
        for (id, (legalities, leaving)) in (1..).zip(cases) {
            let parsed: Option<BTreeMap<String, String>> =
                legalities.map(|json| serde_json::from_str(json).unwrap());
            assert_eq!(is_leaving(parsed.as_ref()), *leaving, "{legalities:?}");
            assert_eq!(in_sql.contains(&id), *leaving, "SQL: {legalities:?}");
        }
    }

    /// The same two leaves on Postgres: bare json keys, every bound value in its place.
    #[test]
    fn the_condition_renders_for_postgres() {
        use sea_orm::{DatabaseBackend, QueryTrait};

        let sql = Card::find()
            .filter(leaving_condition(Dialect::Postgres))
            .build(DatabaseBackend::Postgres)
            .to_string();
        let leaf = |format: &str, status: &str| {
            format!(
                "COALESCE(NULLIF(legalities, '')::jsonb ->> CAST('{format}' AS text), '') \
                 IN ('{status}')"
            )
        };
        assert!(sql.contains(&leaf("standard", "legal")), "{sql}");
        assert!(sql.contains(&leaf("future", "not_legal")), "{sql}");
    }

    #[tokio::test]
    async fn the_condition_matches_nothing_once_the_sets_have_left() {
        let db = migrated_memory_db().await;
        let model = card::Model {
            legalities: Some(r#"{"standard":"legal","future":"not_legal"}"#.into()),
            ..card_model(1)
        };
        Card::insert(model.into_active_model())
            .exec(&db)
            .await
            .unwrap();
        let held = async || {
            Card::find()
                .filter(leaving_now_condition(Dialect::Sqlite))
                .all(&db)
                .await
                .unwrap()
                .len()
        };
        assert_eq!(held().await, 1);
        let _clock = test_clock::set_last_rotation_day();
        assert_eq!(held().await, 0);
    }
}
