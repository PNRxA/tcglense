//! **The one definition of "a release worth listing."**
//!
//! Two surfaces read it: the day-before release heads-ups ([`crate::release_alerts`]) and the
//! public release calendar (`GET /api/games/{game}/releases`,
//! [`crate::handlers::catalog::list_releases`]). They were written months apart, and the
//! calendar could easily have grown a second, slightly different filter — a set-type list
//! missing `box`, a per-set path that still admits `sld` — and then shown a page that
//! disagrees with the notification a subscriber gets. So the predicate, the Secret Lair
//! classification and the per-drop date derivation live here, once, and each surface only
//! decides what to *do* with a release: notify, or render.
//!
//! What counts (issue #679, and the reasoning in the alert engine's own docs):
//!
//! - **Regular sets** carry `card_sets.released_at` directly. One entry per *theme*, never
//!   per sealed product: top-level sets only (`parent_set_code IS NULL`, so an expansion's
//!   tied Commander / token child sets fold into the one theme), a curated set-type
//!   allow-list ([`ANNOUNCEABLE_SET_TYPES`]), non-digital, and never the continuously
//!   restocked `sld` set itself (its drops are listed per drop below).
//! - **A set that is itself a Secret Lair release** — an `sl`-prefixed code filed as its own
//!   top-level set, the way The Zeta Set (`slz`) was — passes the same filters and is then
//!   *upgraded* by [`is_secret_lair_release`]. The prefix only ever upgrades a set that
//!   already passed; it never rescues one the filters drop.
//! - **Secret Lair drops** aren't dated in the bulk API, so a drop's street date is the
//!   earliest `released_at` among its cards, grouped through the runtime drop table
//!   ([`crate::scryfall::drops`]) — and read **only off `sld`**: a Zeta section is a print
//!   treatment, not a product or a separately dated release, so `slz` is a set here and
//!   never a drop.
//!
//! One more thing is decided here, once: the **usual online sale schedule** of a Secret Lair
//! drop ([`secret_lair_sale_schedule`]) — when the pre-queue opens and when the sale starts.
//! It is a convention Wizards follows, not a catalog fact, so it is gated to the dates it is
//! known to describe — a Monday, or a date on the curated list of confirmed off-Monday online
//! sale days ([`SECRET_LAIR_OFF_MONDAY_SALE_DAYS`], issue #750) — and every surface words it as
//! "usual". It sits beside the release definition, not inside it: only the calendar reads it
//! (the heads-ups don't), and only for a drop's **first** date
//! ([`SldDropRelease::first_released_at`]).

use std::collections::HashMap;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::America::Los_Angeles;

use sea_orm::{
    ColumnTrait, DatabaseConnection, DbErr, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    Select,
};

use crate::entities::prelude::{Card, CardSet};
use crate::entities::{card, card_set};
use crate::scryfall::drops;

/// The game the Secret Lair surfaces cover (MTG). The per-drop path and the `sl`-prefix
/// classification are both Scryfall vocabulary, so every caller guards on this first.
pub const GAME: &str = crate::scryfall::GAME;

/// The Secret Lair set code (lowercased, as cards and sets store it) — the one set whose
/// releases are listed per *drop* rather than as a set.
pub const SLD_SET_CODE: &str = crate::mtgjson::sld::SET_CODE;

/// The set-code prefix Scryfall gives the Secret Lair family (`sld`, `slu`, `slc`, `slp`,
/// `slx`, `slz`, …). A set the set path admits whose code carries it is a Secret Lair release
/// of its own — see [`is_secret_lair_set_code`].
const SECRET_LAIR_CODE_PREFIX: &str = "sl";

/// The set types a release listing covers: the major retail themes a collector would want to
/// know about. Deliberately excludes the noise (tokens, promos, memorabilia, digital-only
/// alchemy, minigames, …) so an entry is a real release, not a same-day accessory printing.
///
/// `box` is on the list because that is how Scryfall filed The Zeta Set (`slz`, 2026-09-02): a
/// Secret Lair-line release published as its **own top-level `box` set** — no parent set, no
/// cards in `sld` — so the per-drop path (which reads `sld` cards only) never saw it and, with
/// `box` excluded here, neither did the set path: nobody was told. The `sld` set itself stays
/// out by code (its drops list per drop) and the `sld`-parented spin-offs (`slu`, `slc`) by the
/// top-level filter. The bucket is otherwise dormant: the catalog's other top-level `box` sets
/// (Game Night, Guild Kits, Challenger Decks, and older oddities such as the Salvat and
/// Hachette partworks) all released between 1996 and 2022, so in practice this entry admits a
/// future release like `slz` and whatever else Scryfall files as a top-level box.
pub const ANNOUNCEABLE_SET_TYPES: &[&str] = &[
    "core",
    "expansion",
    "commander",
    "draft_innovation",
    "masters",
    "funny",
    "box",
];

/// Whether a set code carries the Secret Lair family's `sl` prefix. Judged **after** the set
/// filters, never instead of them: `sld` itself is out by code, its spin-offs (`slu`, `slc`,
/// `slp`, `slx`) by their `sld` parent, and `slci` — The Lost Caverns of Ixalan's substitute
/// cards, a `token` child set — by both type and parent, so the prefix only ever upgrades a
/// set that would have been listed anyway. Case follows the catalog (codes are stored
/// lowercased).
pub fn is_secret_lair_set_code(code: &str) -> bool {
    code.starts_with(SECRET_LAIR_CODE_PREFIX)
}

/// Whether a set [`announceable_sets`] admitted is a Secret Lair release of its own — an MTG
/// set whose code carries the family prefix. The MTG guard is what keeps another game's
/// `sl…` code from being mislabelled.
pub fn is_secret_lair_release(set: &card_set::Model) -> bool {
    set.game == GAME && is_secret_lair_set_code(&set.code)
}

/// The sets releasing inside `[from, to]` (inclusive ISO `YYYY-MM-DD` bounds), across every
/// game, ordered by date then code. This is the predicate itself, returned as a query so a
/// caller can narrow it (the calendar adds its game) without restating a filter.
pub fn announceable_sets(from: &str, to: &str) -> Select<card_set::Entity> {
    CardSet::find()
        .filter(card_set::Column::ReleasedAt.gte(from))
        .filter(card_set::Column::ReleasedAt.lte(to))
        .filter(card_set::Column::Digital.eq(false))
        .filter(card_set::Column::ParentSetCode.is_null())
        .filter(card_set::Column::Code.ne(SLD_SET_CODE))
        .filter(
            card_set::Column::SetType.is_in(ANNOUNCEABLE_SET_TYPES.iter().map(|s| s.to_string())),
        )
        .order_by_asc(card_set::Column::ReleasedAt)
        .order_by_asc(card_set::Column::Code)
}

/// One Secret Lair drop with cards releasing inside a window, resolved to what a listing
/// needs. The `slug` is the drop's stable key (the drop table's, and what the set page's
/// by-drop view anchors on); `order` is its position in the snapshot's display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SldDropRelease {
    pub slug: String,
    pub title: String,
    pub order: usize,
    /// ISO `YYYY-MM-DD`: the earliest in-window `released_at` among the drop's cards.
    pub released_at: String,
    /// ISO `YYYY-MM-DD`: the earliest `released_at` among **all** the drop's cards up to the
    /// window's end, before it as well as inside it. Equal to `released_at` exactly when the
    /// window holds the drop's real first date; earlier when the drop began before the window
    /// and a later card merely lands in it (a straggler, not the drop's sale day) — which is
    /// how the calendar knows not to schedule a sale on that later date.
    pub first_released_at: String,
}

/// Secret Lair drops with cards releasing inside `[from, to]`, one entry per drop, in the
/// snapshot's display order. Membership and `released_at` are judged on the in-window cards
/// alone; the query also reads the drop's earlier cards (everything `<= to`) only to fill
/// `first_released_at`. Cards are grouped to their drop via the runtime drop table, so a
/// card whose collector number isn't in the current snapshot (a not-yet-listed drop) is simply
/// skipped — the feature degrades to "not seen" rather than guessing. Reads **only `sld`**:
/// no other set's cards can produce a drop, by construction.
///
/// An absent drop table (no snapshot loaded yet) is an empty answer, not an error.
pub async fn sld_drops_releasing(
    db: &DatabaseConnection,
    from: &str,
    to: &str,
) -> Result<Vec<SldDropRelease>, DbErr> {
    let Some(table) = drops::table(GAME, SLD_SET_CODE) else {
        return Ok(Vec::new());
    };

    let rows: Vec<(String, Option<String>)> = Card::find()
        .select_only()
        .column(card::Column::CollectorNumber)
        .column(card::Column::ReleasedAt)
        .filter(card::Column::Game.eq(GAME))
        .filter(card::Column::SetCode.eq(SLD_SET_CODE))
        // No lower bound: a drop's cards before the window fill `first_released_at`. Still
        // bounded — one set, up to `to`.
        .filter(card::Column::ReleasedAt.lte(to))
        .into_tuple()
        .all(db)
        .await?;

    // Per slug: the drop as listed (in-window cards only) and its overall earliest date.
    let mut by_slug: HashMap<String, SldDropRelease> = HashMap::new();
    let mut first_by_slug: HashMap<String, String> = HashMap::new();
    for (collector_number, released_at) in rows {
        let Some(released_at) = released_at else {
            continue;
        };
        let Some(drop) = table.drop_for(&collector_number) else {
            continue;
        };
        match first_by_slug.get_mut(&drop.slug) {
            Some(first) if released_at < *first => *first = released_at.clone(),
            Some(_) => {}
            None => {
                first_by_slug.insert(drop.slug.clone(), released_at.clone());
            }
        }
        if released_at.as_str() < from {
            continue;
        }
        match by_slug.get_mut(&drop.slug) {
            Some(release) => {
                if released_at < release.released_at {
                    release.released_at = released_at;
                }
            }
            None => {
                by_slug.insert(
                    drop.slug.clone(),
                    SldDropRelease {
                        slug: drop.slug.clone(),
                        title: drop.title.clone(),
                        order: drop.order,
                        first_released_at: released_at.clone(),
                        released_at,
                    },
                );
            }
        }
    }
    for release in by_slug.values_mut() {
        if let Some(first) = first_by_slug.get(&release.slug) {
            release.first_released_at = first.clone();
        }
    }

    let mut releases: Vec<SldDropRelease> = by_slug.into_values().collect();
    releases.sort_by_key(|release| release.order);
    Ok(releases)
}

/// The hour (local Pacific time) a Secret Lair online sale goes live: "9:00 a.m. PT" in every
/// Wizards sale announcement. Pacific *local* time — `America/Los_Angeles`, so it follows
/// daylight saving (17:00Z in winter, 16:00Z in summer) — never a fixed UTC−8.
pub const SECRET_LAIR_SALE_HOUR_PT: u32 = 9;

/// How long before the sale the pre-queue opens. The Secret Lair Queue FAQ: "The Pre-Queue is
/// generally available one hour before the sale is live, usually at 8:00am PT", and
/// "Customers in the Pre-Queue will have their position randomly assigned when the site goes
/// live" (anyone arriving after the start queues in arrival order).
pub const SECRET_LAIR_PRE_QUEUE_LEAD_HOURS: i64 = 1;

/// The weekday the regular online drops and superdrops go on sale. Scryfall's `released_at`
/// on those `sld` cards is the sale day, and the regular sales fall on a Monday. An `sld` date
/// on any other day (a Friday lining up with a MagicCon, say) is usually a convention or promo
/// item sold on its own terms, so [`secret_lair_sale_schedule`] declines it — unless the date
/// is on [`SECRET_LAIR_OFF_MONDAY_SALE_DAYS`], the few confirmed exceptions.
pub const SECRET_LAIR_SALE_WEEKDAY: Weekday = Weekday::Mon;

/// The confirmed **off-Monday** online sale days (ISO `YYYY-MM-DD`, sorted, unique): dates on
/// which a regular Secret Lair storefront sale runs although the day isn't a
/// [`SECRET_LAIR_SALE_WEEKDAY`], so [`secret_lair_sale_schedule`] gives them the usual schedule
/// too (issue #750).
///
/// **Admission rule:** a date joins only when Wizards' own announcement puts a regular online
/// sale on the Secret Lair storefront (MagicSecretLair.com) that day. A convention or promo
/// item (a MagicCon Friday, an Extra Life charity drop, a one-off commander deck) never does —
/// nothing in the catalog tells those apart from an online sale, which is why the weekday gate
/// exists and why this list is curated by hand rather than inferred. An announcement that
/// gives no time still qualifies: the schedule is the *usual* 9 a.m. PT one, worded as such.
///
/// **Date-keyed, not slug-keyed:** drop slugs derive from the runtime-scraped drop table
/// ([`crate::scryfall::drops`]), so a slug key could silently stop matching, while the date is
/// what [`secret_lair_sale_schedule`] already takes. The cost of that coarseness: any other
/// drop first dated the same day shares the schedule — accepted, since a regular storefront
/// sale day is the drop's sale day for everything Wizards lists on it.
///
/// A Monday entry would be dead weight (the weekday already admits it); a test pins that, the
/// order and the format.
pub const SECRET_LAIR_OFF_MONDAY_SALE_DAYS: &[&str] = &[
    // Wed: "Secret Lair Announces: Doomsdrop" (magic.wizards.com, 2026-12-14) — "Marvel: Bound
    // by Fate", "Marvel: Squirrel Girl" and "Marvel: The Will of Doom" "arrive in the Secret
    // Lair storefront on December 16, 2026". No time is stated; the usual 9 a.m. PT applies.
    "2026-12-16",
];

/// Whether `day` is a Secret Lair online sale day: a [`SECRET_LAIR_SALE_WEEKDAY`], or a date on
/// [`SECRET_LAIR_OFF_MONDAY_SALE_DAYS`].
fn is_secret_lair_sale_day(day: NaiveDate) -> bool {
    day.weekday() == SECRET_LAIR_SALE_WEEKDAY
        || SECRET_LAIR_OFF_MONDAY_SALE_DAYS.iter().any(|listed| {
            listed
                .parse::<NaiveDate>()
                .is_ok_and(|listed| listed == day)
        })
}

/// The usual online sale schedule of one Secret Lair drop, as UTC instants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecretLairSale {
    /// When the pre-queue usually opens ([`SECRET_LAIR_PRE_QUEUE_LEAD_HOURS`] before the start).
    pub queue_opens_at: DateTime<Utc>,
    /// When the sale usually goes live (9:00 a.m. Pacific on the sale day).
    pub starts_at: DateTime<Utc>,
}

/// The usual pre-queue and sale-start instants for a Secret Lair **drop** dated `released_at`
/// (`YYYY-MM-DD`, a drop's street date from [`sld_drops_releasing`]), or `None` when the
/// convention can't be trusted to apply.
///
/// It **declines when unsure** — a wrong countdown is worse than none:
///
/// - not a `YYYY-MM-DD` date → `None`;
/// - neither a [`SECRET_LAIR_SALE_WEEKDAY`] (Monday) nor a confirmed online sale day on
///   [`SECRET_LAIR_OFF_MONDAY_SALE_DAYS`] → `None`: the online drops sell on Mondays bar those
///   listed exceptions, and any other off-day date is usually a convention/promo item that
///   doesn't follow the 9 a.m. PT pattern.
///
/// Drops only, never sets: a Secret Lair *set* (`slz`) is dated by Scryfall on a day that
/// isn't its sale day (The Zeta Set sold from Tue 2026-09-01 9 a.m. PT, dated 2026-09-02), so
/// the calendar gives sets no schedule. And it is the *usual* schedule — sales have been
/// paused or delayed after opening — so every surface words it as a convention, not a promise.
/// Pure (no clock), so the calendar response stays the same for every visitor.
pub fn secret_lair_sale_schedule(released_at: &str) -> Option<SecretLairSale> {
    let day: NaiveDate = released_at.trim().parse().ok()?;
    if !is_secret_lair_sale_day(day) {
        return None;
    }
    let local = day.and_time(NaiveTime::from_hms_opt(SECRET_LAIR_SALE_HOUR_PT, 0, 0)?);
    // 09:00 is never inside a Los Angeles DST gap or fold, but resolve it without unwrapping:
    // an ambiguous time takes the earlier instant, a non-existent one declines.
    let starts_at = Los_Angeles
        .from_local_datetime(&local)
        .earliest()?
        .with_timezone(&Utc);
    let queue_opens_at =
        starts_at.checked_sub_signed(Duration::hours(SECRET_LAIR_PRE_QUEUE_LEAD_HOURS))?;
    Some(SecretLairSale {
        queue_opens_at,
        starts_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{card_set_model, migrated_memory_db};
    use chrono::Utc;
    use sea_orm::{ActiveModelTrait, Set};

    /// The Secret Lair family is recognised by its `sl` code prefix and nothing else — the set
    /// filters, not this predicate, keep `sld` and its child sets out.
    #[test]
    fn secret_lair_set_code_is_the_sl_prefix() {
        assert!(is_secret_lair_set_code("slz"));
        assert!(is_secret_lair_set_code("sld"));
        assert!(is_secret_lair_set_code("slu"));
        assert!(!is_secret_lair_set_code("tbox"));
        assert!(!is_secret_lair_set_code("s"));
        assert!(!is_secret_lair_set_code(""));
        // Case follows the catalog (codes are stored lowercased).
        assert!(!is_secret_lair_set_code("SLZ"));
    }

    fn instant(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    /// A winter Monday is 9 a.m. PST (UTC−8): sale 17:00Z, queue 16:00Z.
    #[test]
    fn sale_schedule_follows_pacific_standard_time() {
        let sale = secret_lair_sale_schedule("2026-12-07").unwrap();
        assert_eq!(sale.starts_at, instant("2026-12-07T17:00:00Z"));
        assert_eq!(sale.queue_opens_at, instant("2026-12-07T16:00:00Z"));
    }

    /// A summer Monday is 9 a.m. PDT (UTC−7): sale 16:00Z, queue 15:00Z.
    #[test]
    fn sale_schedule_follows_pacific_daylight_time() {
        let sale = secret_lair_sale_schedule("2026-08-31").unwrap();
        assert_eq!(sale.starts_at, instant("2026-08-31T16:00:00Z"));
        assert_eq!(sale.queue_opens_at, instant("2026-08-31T15:00:00Z"));
    }

    /// A confirmed off-Monday online sale day (Wed 2026-12-16, the Doomsdrop — issue #750)
    /// gets the usual schedule: 9 a.m. PST, so sale 17:00Z, queue 16:00Z.
    #[test]
    fn sale_schedule_admits_a_confirmed_off_monday_sale_day() {
        let sale = secret_lair_sale_schedule("2026-12-16").unwrap();
        assert_eq!(sale.starts_at, instant("2026-12-16T17:00:00Z"));
        assert_eq!(sale.queue_opens_at, instant("2026-12-16T16:00:00Z"));
    }

    /// The curated list itself: every entry a real date that is **not** a Monday (a Monday
    /// would be dead weight — the weekday already admits it), sorted and unique.
    #[test]
    fn off_monday_sale_days_are_dated_off_monday_sorted_and_unique() {
        for listed in SECRET_LAIR_OFF_MONDAY_SALE_DAYS {
            let day: NaiveDate = listed
                .parse()
                .unwrap_or_else(|_| panic!("{listed} is not a YYYY-MM-DD date"));
            assert_eq!(day.to_string(), *listed, "{listed} is not canonical ISO");
            assert_ne!(
                day.weekday(),
                SECRET_LAIR_SALE_WEEKDAY,
                "{listed} is a Monday: the weekday already admits it"
            );
        }
        assert!(
            SECRET_LAIR_OFF_MONDAY_SALE_DAYS
                .windows(2)
                .all(|pair| pair[0] < pair[1]),
            "the list must be sorted and unique: {SECRET_LAIR_OFF_MONDAY_SALE_DAYS:?}"
        );
    }

    /// Off-Monday dates not on the confirmed list (convention items, e.g. MagicCon Amsterdam's
    /// Friday) and garbage decline rather than guess.
    #[test]
    fn sale_schedule_declines_off_monday_and_garbage() {
        assert_eq!(secret_lair_sale_schedule("2026-07-17"), None);
        assert_eq!(secret_lair_sale_schedule("2026-09-01"), None);
        assert_eq!(secret_lair_sale_schedule("not-a-date"), None);
        assert_eq!(secret_lair_sale_schedule(""), None);
        assert_eq!(secret_lair_sale_schedule("2026-02-30"), None);
    }

    /// The upgrade is MTG vocabulary: another game's `sl…` code is not a Secret Lair.
    #[test]
    fn secret_lair_release_is_gated_on_the_game() {
        let mtg = card_set::Model {
            game: GAME.to_string(),
            ..card_set_model("slz")
        };
        assert!(is_secret_lair_release(&mtg));
        let other = card_set::Model {
            game: "pkm".to_string(),
            ..card_set_model("slz")
        };
        assert!(!is_secret_lair_release(&other));
        let plain = card_set::Model {
            game: GAME.to_string(),
            ..card_set_model("blb")
        };
        assert!(!is_secret_lair_release(&plain));
    }

    async fn insert_set(
        db: &DatabaseConnection,
        code: &str,
        set_type: &str,
        released_at: &str,
        digital: bool,
        parent: Option<&str>,
    ) {
        let now = Utc::now();
        card_set::ActiveModel {
            game: Set(GAME.to_string()),
            code: Set(code.to_string()),
            name: Set(code.to_uppercase()),
            set_type: Set(Some(set_type.to_string())),
            released_at: Set(Some(released_at.to_string())),
            card_count: Set(0),
            digital: Set(digital),
            parent_set_code: Set(parent.map(str::to_string)),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap();
    }

    /// The set predicate, end to end: top-level, allow-listed type (including `box`), paper,
    /// never `sld`, inside the inclusive window, ordered by date then code.
    #[tokio::test]
    async fn announceable_sets_apply_every_filter() {
        let db = migrated_memory_db().await;
        insert_set(&db, "blb", "expansion", "2026-08-01", false, None).await;
        insert_set(&db, "blc", "commander", "2026-08-01", false, Some("blb")).await;
        insert_set(&db, "tblb", "token", "2026-08-01", false, Some("blb")).await;
        insert_set(&db, "slz", "box", "2026-08-02", false, None).await;
        insert_set(&db, "sld", "box", "2026-08-02", false, None).await;
        insert_set(&db, "slu", "box", "2026-08-02", false, Some("sld")).await;
        insert_set(&db, "ymid", "alchemy", "2026-08-03", true, None).await;
        insert_set(&db, "pblb", "promo", "2026-08-03", false, None).await;
        insert_set(&db, "aaa", "core", "2026-08-01", false, None).await;
        insert_set(&db, "old", "expansion", "2026-07-31", false, None).await;
        insert_set(&db, "late", "expansion", "2026-08-11", false, None).await;
        insert_set(&db, "edge", "masters", "2026-08-10", false, None).await;

        let codes: Vec<String> = announceable_sets("2026-08-01", "2026-08-10")
            .all(&db)
            .await
            .unwrap()
            .into_iter()
            .map(|set| set.code)
            .collect();
        assert_eq!(codes, ["aaa", "blb", "slz", "edge"]);
    }

    async fn insert_sld_card(db: &DatabaseConnection, collector_number: &str, released_at: &str) {
        let now = Utc::now();
        card::ActiveModel {
            game: Set(GAME.to_string()),
            external_id: Set(format!("sld-{collector_number}")),
            name: Set(format!("SLD {collector_number}")),
            set_code: Set(SLD_SET_CODE.to_string()),
            set_name: Set("Secret Lair Drop".to_string()),
            collector_number: Set(collector_number.to_string()),
            lang: Set("en".to_string()),
            released_at: Set(Some(released_at.to_string())),
            digital: Set(false),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(db)
        .await
        .unwrap();
    }

    /// A drop's date is the earliest in-window date among its cards; cards outside the window
    /// or outside the snapshot contribute nothing.
    #[tokio::test]
    async fn sld_drops_group_cards_by_the_snapshot_and_window() {
        let db = migrated_memory_db().await;
        // #2658 and #2659 are in the committed snapshot's "Wild in Bloom" drop.
        insert_sld_card(&db, "2658", "2026-07-22").await;
        insert_sld_card(&db, "2659", "2026-07-21").await;
        // Outside the window: must not pull the drop's date earlier.
        insert_sld_card(&db, "2660", "2026-07-01").await;
        // A collector number no snapshot lists: skipped rather than guessed.
        insert_sld_card(&db, "999999", "2026-07-21").await;

        let releases = sld_drops_releasing(&db, "2026-07-20", "2026-07-31")
            .await
            .unwrap();
        assert_eq!(releases.len(), 1, "{releases:?}");
        let wild = &releases[0];
        assert_eq!(wild.title, "Wild in Bloom");
        assert_eq!(wild.released_at, "2026-07-21");

        let none = sld_drops_releasing(&db, "2026-08-01", "2026-08-31")
            .await
            .unwrap();
        assert!(none.is_empty());
    }

    /// `first_released_at` reaches back before the window (up to its end) while membership and
    /// `released_at` stay in-window: a drop that sold on 2026-11-30 and has a straggler card on
    /// 2026-12-07 lists on 12-07 for a December window, but says it first released 11-30.
    #[tokio::test]
    async fn sld_drops_report_their_first_date_across_the_window_start() {
        let db = migrated_memory_db().await;
        // All in the committed snapshot's "Wild in Bloom" drop.
        insert_sld_card(&db, "2658", "2026-11-30").await;
        insert_sld_card(&db, "2659", "2026-12-07").await;
        // After the window's end: never read.
        insert_sld_card(&db, "2660", "2027-01-04").await;

        let december = sld_drops_releasing(&db, "2026-12-01", "2026-12-31")
            .await
            .unwrap();
        assert_eq!(december.len(), 1, "{december:?}");
        assert_eq!(december[0].released_at, "2026-12-07");
        assert_eq!(december[0].first_released_at, "2026-11-30");

        let november = sld_drops_releasing(&db, "2026-11-01", "2026-11-30")
            .await
            .unwrap();
        assert_eq!(november.len(), 1, "{november:?}");
        assert_eq!(november[0].released_at, "2026-11-30");
        assert_eq!(november[0].first_released_at, "2026-11-30");

        // A window holding only earlier cards' aftermath lists nothing (no in-window card).
        let none = sld_drops_releasing(&db, "2026-12-08", "2026-12-31")
            .await
            .unwrap();
        assert!(none.is_empty(), "{none:?}");
    }
}
