//! The reprint watch's pure fold: what counts as a **printing**, the per-card grouping, and
//! every ranking and total — no I/O, so each rule is pinned by the unit tests below.
//!
//! The loader ([`super::load`]) pushes every `catalog_cards` row of the game through
//! [`Folder::push`] (one keyset-paged pass); [`Folder::finish`] then ranks the groups once.
//! Money is integer cents throughout.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::handlers::decks::is_basic_land_type_line;
use crate::handlers::shared::valuation::price_cents;

/// Integer USD cents.
pub(super) type Cents = i64;

/// A calendar date as days since 0001-01-01 (`chrono`'s `num_days_from_ce`).
pub(super) type Day = i32;

/// Rows per ranked list.
pub(super) const LIST_CAP: usize = 25;

/// The scope floor of `due_for_reprint` and `never_reprinted`: a card's cheapest priced
/// printing must cost at least this, so the lists are cards people would pay to see reprinted
/// rather than every cheap card nobody has reprinted since 1995.
pub(super) const SCOPE_FLOOR_CENTS: Cents = 500;

/// A price gap whose **cheaper** side is under this many cents … (see [`IMPLAUSIBLE_RATIO`]).
/// The same constants as the market trends' implausible-pair guard
/// (`handlers::catalog::trends::rank`): a sub-dime price facing one 500× dearer is far more
/// often an upstream placeholder than a real market, so the pair is left out of the gap
/// ranking (and counted in `implausible`).
pub(super) const IMPLAUSIBLE_BELOW_CENTS: Cents = 10;

/// … and whose dearer side is at least this many times it.
pub(super) const IMPLAUSIBLE_RATIO: Cents = 500;

/// Set types whose rows are not printings of a card: token sets, memorabilia (art series,
/// gold-bordered World Championship decks, Collectors' Edition-style reproductions) and
/// minigame inserts.
pub(super) const EXCLUDED_SET_TYPES: &[&str] = &["token", "memorabilia", "minigame"];

/// Layouts that are not a card's printing: tokens, emblems and art-series cards.
pub(super) const EXCLUDED_LAYOUTS: &[&str] =
    &["token", "double_faced_token", "emblem", "art_series"];

/// One `cards` row as the scan reads it — already through `catalog_cards`, so a folded
/// foil-★ variant never arrives.
#[derive(Debug, Clone, Default)]
pub(super) struct Row {
    pub id: i32,
    pub oracle_id: Option<String>,
    pub name: String,
    pub set_code: String,
    pub released_at: Option<String>,
    pub type_line: Option<String>,
    pub layout: Option<String>,
    pub oversized: Option<bool>,
    pub digital: bool,
    pub reserved: Option<bool>,
    pub price_usd: Option<String>,
    pub price_usd_foil: Option<String>,
}

/// What the fold needs of a row's set.
#[derive(Debug, Clone, Default)]
pub(super) struct SetInfo {
    pub set_type: Option<String>,
    pub released: Option<Day>,
}

/// An ISO `YYYY-MM-DD` date (or a datetime's leading date) as a [`Day`]; `None` when absent or
/// unparseable.
pub(super) fn parse_day(date: Option<&str>) -> Option<Day> {
    let date = date?.trim();
    let date = date.get(..10).unwrap_or(date);
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .ok()
        .map(|d| chrono::Datelike::num_days_from_ce(&d))
}

/// A [`Day`] back as `YYYY-MM-DD`.
pub(super) fn format_day(day: Day) -> Option<String> {
    chrono::NaiveDate::from_num_days_from_ce_opt(day).map(|d| d.format("%Y-%m-%d").to_string())
}

/// Whether a row is a **printing** of a card (see the module docs of [`super`]): not
/// digital, not oversized, not a token/emblem/art-series layout, not in a token, memorabilia
/// or minigame set. A row whose set is unknown is judged on its own columns.
pub(super) fn is_printing(row: &Row, set: Option<&SetInfo>) -> bool {
    let excluded_layout = row
        .layout
        .as_deref()
        .is_some_and(|layout| EXCLUDED_LAYOUTS.contains(&layout));
    let excluded_set = set
        .and_then(|set| set.set_type.as_deref())
        .is_some_and(|set_type| EXCLUDED_SET_TYPES.contains(&set_type));
    !row.digital && row.oversized != Some(true) && !excluded_layout && !excluded_set
}

/// One copy of a printing at its cheapest finish: the lower of the regular and foil price, in
/// cents. Etched takes no part (a price, not a held finish — the collection's
/// `cheapest_single_cents` rule), and a missing, unparseable or non-positive price is
/// **unpriced**, never $0.
pub(super) fn printing_cents(usd: Option<&str>, foil: Option<&str>) -> Option<Cents> {
    let finish = |price: Option<&str>| {
        price_cents(price)
            .and_then(|cents| Cents::try_from(cents).ok())
            .filter(|cents| *cents > 0)
    };
    match (finish(usd), finish(foil)) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Whether a cheapest/dearest pair is an implausible gap (see [`IMPLAUSIBLE_BELOW_CENTS`]).
pub(super) fn implausible_gap(lo: Cents, hi: Cents) -> bool {
    hi > lo && lo < IMPLAUSIBLE_BELOW_CENTS && hi >= lo.saturating_mul(IMPLAUSIBLE_RATIO)
}

/// A card's identity: its `oracle_id`, or — for a row with none — the row itself (its own
/// sole printing, as the `prints:` search leaf counts it).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum CardKey {
    Oracle(String),
    Lone(i32),
}

/// One card's printings, folded as rows arrive.
#[derive(Debug, Clone)]
struct Group {
    printings: u32,
    sets: HashSet<u32>,
    first: Option<Day>,
    /// The representative printing — the newest dated one (ties: the higher id), else the
    /// highest id — and its name.
    rep: (bool, Day, i32),
    name: String,
    basic: bool,
    reserved: bool,
    priced: u32,
    cheapest: Option<(Cents, i32)>,
    dearest: Option<(Cents, i32)>,
    newest: Option<Day>,
}

/// One ranked card: everything a list row needs, plus the ids the handler hydrates.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Entry {
    pub key: CardKey,
    /// The newest printing (see [`Group::rep`]) — the row's `card`.
    pub rep_id: i32,
    pub name: String,
    pub printings: u32,
    pub sets: u32,
    pub first: Option<Day>,
    pub last: Option<Day>,
    pub priced: u32,
    /// The cheapest priced printing `(cents, card id)`.
    pub cheapest: Option<(Cents, i32)>,
    /// The dearest priced printing `(cents, card id)`.
    pub dearest: Option<(Cents, i32)>,
}

impl Entry {
    fn cheapest_cents(&self) -> Option<Cents> {
        self.cheapest.map(|(cents, _)| cents)
    }

    /// The dearest minus the cheapest priced printing (`None` under two priced printings).
    pub(super) fn gap(&self) -> Option<Cents> {
        match (self.cheapest, self.dearest) {
            (Some((lo, _)), Some((hi, _))) if self.priced >= 2 => Some(hi - lo),
            _ => None,
        }
    }
}

/// A ranked list with exact counts over its whole population.
#[derive(Debug, Default)]
pub(super) struct Reprinted {
    /// Distinct cards in the population.
    pub cards: u32,
    /// Of those, cards with two or more printings.
    pub reprinted: u32,
    /// Their printings, summed.
    pub printings: u32,
    pub top: Vec<Entry>,
}

/// A floor-scoped list: how many cards qualify, and the top of them.
#[derive(Debug, Default)]
pub(super) struct Scoped {
    pub eligible: u32,
    pub top: Vec<Entry>,
}

#[derive(Debug, Default)]
pub(super) struct Reserved {
    pub cards: u32,
    pub priced: u32,
    pub unpriced: u32,
    /// One copy of each priced card at its cheapest priced printing.
    pub total_cents: i128,
    pub top: Vec<Entry>,
}

#[derive(Debug, Default)]
pub(super) struct Gaps {
    /// Cards with two or more priced printings priced apart (a gap above zero) whose pair is
    /// plausible.
    pub eligible: u32,
    /// Cards left out by the implausible-pair guard.
    pub implausible: u32,
    pub top: Vec<Entry>,
}

/// The whole ranking.
#[derive(Debug, Default)]
pub(super) struct Folded {
    pub most_reprinted: Reprinted,
    pub basic_lands: Reprinted,
    pub due_for_reprint: Scoped,
    pub never_reprinted: Scoped,
    pub reserved: Reserved,
    pub gaps: Gaps,
}

impl Folded {
    /// Every card id a list row shows (the handler hydrates exactly these).
    pub(super) fn card_ids(&self) -> HashSet<i32> {
        let mut ids = HashSet::new();
        let lists = [
            &self.most_reprinted.top,
            &self.basic_lands.top,
            &self.due_for_reprint.top,
            &self.never_reprinted.top,
            &self.reserved.top,
        ];
        for entry in lists.into_iter().flatten() {
            ids.insert(entry.rep_id);
        }
        for entry in &self.gaps.top {
            ids.extend(entry.cheapest.map(|(_, id)| id));
            ids.extend(entry.dearest.map(|(_, id)| id));
        }
        ids
    }
}

/// Accumulates rows into per-card groups.
#[derive(Debug, Default)]
pub(super) struct Folder {
    groups: HashMap<CardKey, Group>,
    set_ids: HashMap<String, u32>,
}

impl Folder {
    /// Fold one row in — a no-op unless it [`is_printing`]. Its release date is its own, else
    /// its set's.
    pub(super) fn push(&mut self, row: Row, set: Option<&SetInfo>) {
        if !is_printing(&row, set) {
            return;
        }
        let day = parse_day(row.released_at.as_deref()).or_else(|| set.and_then(|s| s.released));
        let next_set = self.set_ids.len() as u32;
        let set_id = *self.set_ids.entry(row.set_code).or_insert(next_set);
        let cents = printing_cents(row.price_usd.as_deref(), row.price_usd_foil.as_deref());
        let key = match row.oracle_id.filter(|id| !id.is_empty()) {
            Some(oracle) => CardKey::Oracle(oracle),
            None => CardKey::Lone(row.id),
        };
        let basic = is_basic_land_type_line(row.type_line.as_deref());
        let rep = (day.is_some(), day.unwrap_or(Day::MIN), row.id);
        let group = self.groups.entry(key).or_insert_with(|| Group {
            printings: 0,
            sets: HashSet::new(),
            first: None,
            rep,
            name: row.name.clone(),
            basic: false,
            reserved: false,
            priced: 0,
            cheapest: None,
            dearest: None,
            newest: None,
        });
        group.printings += 1;
        group.sets.insert(set_id);
        group.basic |= basic;
        group.reserved |= row.reserved == Some(true);
        if let Some(day) = day {
            group.first = Some(group.first.map_or(day, |first| first.min(day)));
            group.newest = Some(group.newest.map_or(day, |newest| newest.max(day)));
        }
        if rep > group.rep {
            group.rep = rep;
            group.name = row.name;
        }
        if let Some(cents) = cents {
            group.priced += 1;
            let candidate = (cents, row.id);
            // Cheapest: lowest price, then lowest id. Dearest: highest price, then lowest id.
            if group.cheapest.is_none_or(|current| candidate < current) {
                group.cheapest = Some(candidate);
            }
            if group
                .dearest
                .is_none_or(|(c, id)| cents > c || (cents == c && row.id < id))
            {
                group.dearest = Some(candidate);
            }
        }
    }

    /// Rank every list and count every total.
    pub(super) fn finish(self) -> Folded {
        let entries: Vec<(Entry, bool, bool)> = self
            .groups
            .into_iter()
            .map(|(key, group)| {
                let entry = Entry {
                    key,
                    rep_id: group.rep.2,
                    name: group.name,
                    printings: group.printings,
                    sets: group.sets.len() as u32,
                    first: group.first,
                    last: group.newest,
                    priced: group.priced,
                    cheapest: group.cheapest,
                    dearest: group.dearest,
                };
                (entry, group.basic, group.reserved)
            })
            .collect();

        let mut folded = Folded::default();
        let mut most = Vec::new();
        let mut basics = Vec::new();
        let mut due = Vec::new();
        let mut never = Vec::new();
        let mut reserved = Vec::new();
        let mut gaps = Vec::new();
        for (entry, basic, is_reserved) in entries {
            if basic {
                tally(&mut folded.basic_lands, &entry);
                basics.push(entry);
                continue;
            }
            tally(&mut folded.most_reprinted, &entry);
            // A zero gap (every priced printing at one price) would list one printing twice.
            if entry.gap().is_some_and(|gap| gap > 0) {
                let (lo, hi) = (gap_side(&entry.cheapest), gap_side(&entry.dearest));
                if implausible_gap(lo, hi) {
                    folded.gaps.implausible += 1;
                } else {
                    folded.gaps.eligible += 1;
                    gaps.push(entry.clone());
                }
            }
            if is_reserved {
                folded.reserved.cards += 1;
                match entry.cheapest_cents() {
                    Some(cents) => {
                        folded.reserved.priced += 1;
                        folded.reserved.total_cents += i128::from(cents);
                    }
                    None => folded.reserved.unpriced += 1,
                }
                reserved.push(entry.clone());
            } else if entry
                .cheapest_cents()
                .is_some_and(|cents| cents >= SCOPE_FLOOR_CENTS)
            {
                if entry.printings == 1 {
                    folded.never_reprinted.eligible += 1;
                    never.push(entry.clone());
                } else if entry.last.is_some() {
                    folded.due_for_reprint.eligible += 1;
                    due.push(entry.clone());
                }
            }
            if entry.printings >= 2 {
                most.push(entry);
            }
        }

        folded.most_reprinted.top = top(most, by_printings);
        folded.basic_lands.top = top(basics, by_printings);
        folded.due_for_reprint.top = top(due, |a, b| {
            a.last
                .cmp(&b.last)
                .then_with(|| b.cheapest_cents().cmp(&a.cheapest_cents()))
                .then_with(|| by_name(a, b))
        });
        folded.never_reprinted.top = top(never, by_price_desc);
        reserved.retain(|entry| entry.cheapest.is_some());
        folded.reserved.top = top(reserved, by_price_desc);
        folded.gaps.top = top(gaps, |a, b| {
            b.gap().cmp(&a.gap()).then_with(|| by_name(a, b))
        });
        folded
    }
}

fn gap_side(side: &Option<(Cents, i32)>) -> Cents {
    side.map_or(0, |(cents, _)| cents)
}

fn tally(section: &mut Reprinted, entry: &Entry) {
    section.cards += 1;
    section.printings += entry.printings;
    if entry.printings >= 2 {
        section.reprinted += 1;
    }
}

/// The deterministic last word on every ordering: name, then identity.
fn by_name(a: &Entry, b: &Entry) -> Ordering {
    a.name.cmp(&b.name).then_with(|| a.key.cmp(&b.key))
}

fn by_printings(a: &Entry, b: &Entry) -> Ordering {
    b.printings
        .cmp(&a.printings)
        .then_with(|| b.sets.cmp(&a.sets))
        .then_with(|| by_name(a, b))
}

fn by_price_desc(a: &Entry, b: &Entry) -> Ordering {
    b.cheapest_cents()
        .cmp(&a.cheapest_cents())
        .then_with(|| by_name(a, b))
}

fn top(mut entries: Vec<Entry>, order: impl Fn(&Entry, &Entry) -> Ordering) -> Vec<Entry> {
    entries.sort_by(order);
    entries.truncate(LIST_CAP);
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(date: &str) -> Day {
        parse_day(Some(date)).unwrap()
    }

    fn row(id: i32, oracle: Option<&str>, set: &str, date: &str, usd: Option<&str>) -> Row {
        Row {
            id,
            oracle_id: oracle.map(str::to_string),
            name: oracle.map_or_else(|| format!("Lone {id}"), |o| format!("Card {o}")),
            set_code: set.to_string(),
            released_at: Some(date.to_string()),
            type_line: Some("Instant".to_string()),
            price_usd: usd.map(str::to_string),
            ..Row::default()
        }
    }

    fn fold(rows: Vec<Row>) -> Folded {
        fold_with_sets(rows, &HashMap::new())
    }

    fn fold_with_sets(rows: Vec<Row>, sets: &HashMap<String, SetInfo>) -> Folded {
        let mut folder = Folder::default();
        for row in rows {
            let set = sets.get(&row.set_code);
            folder.push(row, set);
        }
        folder.finish()
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn what_counts_as_a_printing() {
        let mut sets = HashMap::new();
        sets.insert(
            "tok".to_string(),
            SetInfo {
                set_type: Some("token".into()),
                released: None,
            },
        );
        sets.insert(
            "mem".to_string(),
            SetInfo {
                set_type: Some("memorabilia".into()),
                released: None,
            },
        );
        let base = row(1, Some("a"), "aaa", "2020-01-01", Some("1.00"));
        let digital = Row {
            id: 2,
            digital: true,
            ..base.clone()
        };
        let oversized = Row {
            id: 3,
            oversized: Some(true),
            ..base.clone()
        };
        let art = Row {
            id: 4,
            layout: Some("art_series".into()),
            ..base.clone()
        };
        let in_token_set = Row {
            id: 5,
            set_code: "tok".into(),
            ..base.clone()
        };
        let in_memorabilia = Row {
            id: 6,
            set_code: "mem".into(),
            ..base.clone()
        };
        let promo = Row {
            id: 7,
            set_code: "ppp".into(),
            ..base.clone()
        };
        let folded = fold_with_sets(
            vec![
                base,
                digital,
                oversized,
                art,
                in_token_set,
                in_memorabilia,
                promo,
            ],
            &sets,
        );
        assert_eq!(folded.most_reprinted.cards, 1);
        assert_eq!(
            folded.most_reprinted.printings, 2,
            "the base and the promo only"
        );
        assert_eq!(folded.most_reprinted.top[0].sets, 2);
    }

    #[test]
    fn a_row_without_an_oracle_id_is_its_own_sole_printing() {
        let folded = fold(vec![
            row(1, None, "aaa", "2020-01-01", Some("9.00")),
            row(2, None, "bbb", "2021-01-01", Some("9.00")),
        ]);
        assert_eq!(folded.most_reprinted.cards, 2);
        assert_eq!(folded.most_reprinted.reprinted, 0);
        assert!(folded.most_reprinted.top.is_empty());
        assert_eq!(folded.never_reprinted.eligible, 2);
    }

    #[test]
    fn basic_lands_are_ranked_apart() {
        let mut rows = Vec::new();
        for id in 1..=5 {
            let mut plains = row(id, Some("plains"), &format!("s{id}"), "2020-01-01", None);
            plains.type_line = Some("Basic Land — Plains".into());
            rows.push(plains);
        }
        // Snow-covered basics are basic lands too; a nonbasic land is not.
        let mut snow = row(10, Some("snow"), "s1", "2020-01-01", None);
        snow.type_line = Some("Basic Snow Land — Island".into());
        let mut nonbasic = row(11, Some("dual"), "s1", "2020-01-01", None);
        nonbasic.type_line = Some("Land — Plains Island".into());
        let mut nonbasic2 = row(12, Some("dual"), "s2", "2021-01-01", None);
        nonbasic2.type_line = nonbasic.type_line.clone();
        rows.extend([snow, nonbasic, nonbasic2]);
        let folded = fold(rows);
        assert_eq!(names(&folded.basic_lands.top), ["Card plains", "Card snow"]);
        assert_eq!(folded.basic_lands.cards, 2);
        assert_eq!(folded.basic_lands.printings, 6);
        assert_eq!(folded.basic_lands.reprinted, 1);
        assert_eq!(names(&folded.most_reprinted.top), ["Card dual"]);
        assert_eq!(folded.most_reprinted.cards, 1);
    }

    #[test]
    fn most_reprinted_orders_by_printings_then_sets_then_name_and_caps() {
        let mut rows = Vec::new();
        let mut id = 0;
        // 30 cards with 2 printings in two sets; "b" has 3 printings in two sets, "c" 3 in 3.
        for n in 0..30 {
            for set in ["x", "y"] {
                id += 1;
                rows.push(row(id, Some(&format!("n{n:02}")), set, "2020-01-01", None));
            }
        }
        for (oracle, sets) in [("b", ["x", "x", "y"]), ("c", ["x", "y", "z"])] {
            for set in sets {
                id += 1;
                rows.push(row(id, Some(oracle), set, "2020-01-01", None));
            }
        }
        let folded = fold(rows);
        let most = &folded.most_reprinted;
        assert_eq!(most.top.len(), LIST_CAP);
        assert_eq!(most.cards, 32, "exact, past the cap");
        assert_eq!(most.reprinted, 32);
        assert_eq!(most.printings, 66);
        assert_eq!(
            names(&most.top[..4]),
            ["Card c", "Card b", "Card n00", "Card n01"]
        );
    }

    #[test]
    fn the_representative_is_the_newest_dated_printing() {
        let mut undated = row(9, Some("a"), "zzz", "", Some("1.00"));
        undated.released_at = None;
        let folded = fold(vec![
            row(3, Some("a"), "aaa", "2001-01-01", Some("1.00")),
            row(2, Some("a"), "bbb", "2019-05-05", Some("1.00")),
            undated,
        ]);
        let top = &folded.most_reprinted.top[0];
        assert_eq!(top.rep_id, 2);
        assert_eq!(top.first, Some(day("2001-01-01")));
        assert_eq!(top.last, Some(day("2019-05-05")));
        // A set's date stands in for a printing's own missing one.
        let mut sets = HashMap::new();
        sets.insert(
            "zzz".to_string(),
            SetInfo {
                set_type: Some("expansion".into()),
                released: Some(day("2024-02-02")),
            },
        );
        let mut undated = row(9, Some("a"), "zzz", "", Some("1.00"));
        undated.released_at = None;
        let folded = fold_with_sets(
            vec![
                row(2, Some("a"), "bbb", "2019-05-05", Some("1.00")),
                undated,
            ],
            &sets,
        );
        assert_eq!(folded.most_reprinted.top[0].rep_id, 9);
        assert_eq!(folded.most_reprinted.top[0].last, Some(day("2024-02-02")));
    }

    #[test]
    fn the_cheapest_finish_prices_a_printing_and_unpriced_is_never_zero() {
        assert_eq!(printing_cents(Some("2.00"), Some("1.50")), Some(150));
        assert_eq!(printing_cents(None, Some("3.00")), Some(300));
        assert_eq!(printing_cents(None, None), None);
        assert_eq!(
            printing_cents(Some("0.00"), None),
            None,
            "non-positive = unpriced"
        );
        assert_eq!(printing_cents(Some("abc"), Some("4.00")), Some(400));

        // An unpriced reprint never drags a card's cheapest printing to $0.
        let folded = fold(vec![
            row(1, Some("a"), "aaa", "2001-01-01", Some("12.00")),
            row(2, Some("a"), "bbb", "2002-01-01", None),
        ]);
        let entry = &folded.due_for_reprint.top[0];
        assert_eq!(entry.cheapest, Some((1200, 1)));
        assert_eq!(entry.priced, 1);
        assert_eq!(entry.gap(), None, "one priced printing has no gap");
        assert_eq!(folded.gaps.eligible, 0);
    }

    #[test]
    fn due_and_never_reprinted_are_floor_scoped_and_skip_the_reserved_list() {
        let mut reserved = row(5, Some("rl"), "aaa", "1994-01-01", Some("900.00"));
        reserved.reserved = Some(true);
        let folded = fold(vec![
            // Reprinted long ago and pricey: due.
            row(1, Some("old"), "aaa", "1995-01-01", Some("8.00")),
            row(2, Some("old"), "bbb", "1999-01-01", Some("20.00")),
            // Reprinted recently: due, but later in the list.
            row(3, Some("new"), "aaa", "1995-01-01", Some("9.00")),
            row(4, Some("new"), "ccc", "2024-01-01", Some("6.00")),
            // Under the floor: not in scope.
            row(6, Some("cheap"), "aaa", "1990-01-01", Some("4.99")),
            row(7, Some("cheap"), "bbb", "1991-01-01", Some("4.99")),
            // One printing, pricey, and one unpriced.
            row(8, Some("solo"), "aaa", "2010-01-01", Some("30.00")),
            row(9, Some("solo2"), "aaa", "2010-01-01", Some("5.00")),
            row(10, Some("unpriced"), "aaa", "1990-01-01", None),
            reserved,
        ]);
        assert_eq!(names(&folded.due_for_reprint.top), ["Card old", "Card new"]);
        assert_eq!(folded.due_for_reprint.eligible, 2);
        assert_eq!(folded.due_for_reprint.top[0].last, Some(day("1999-01-01")));
        assert_eq!(
            names(&folded.never_reprinted.top),
            ["Card solo", "Card solo2"]
        );
        assert_eq!(folded.never_reprinted.eligible, 2);
        assert_eq!(folded.reserved.cards, 1);
    }

    #[test]
    fn the_reserved_list_counts_unpriced_apart_and_sums_the_cheapest_printing() {
        let rl = |id: i32, oracle: &str, set: &str, usd: Option<&str>| {
            let mut r = row(id, Some(oracle), set, "1994-01-01", usd);
            r.reserved = Some(true);
            r
        };
        let folded = fold(vec![
            rl(1, "lotus", "aaa", Some("30000.00")),
            rl(2, "lotus", "bbb", Some("12000.00")),
            rl(3, "mox", "aaa", Some("5000.00")),
            rl(4, "nobody", "aaa", None),
            rl(5, "nobody", "bbb", None),
        ]);
        let reserved = &folded.reserved;
        assert_eq!(
            (reserved.cards, reserved.priced, reserved.unpriced),
            (3, 2, 1)
        );
        assert_eq!(reserved.total_cents, 1_700_000);
        assert_eq!(
            names(&reserved.top),
            ["Card lotus", "Card mox"],
            "priced only"
        );
        assert_eq!(reserved.top[0].cheapest, Some((1_200_000, 2)));
        // Reserved cards still count as cards and can show a price gap.
        assert_eq!(folded.most_reprinted.cards, 3);
        assert_eq!(folded.gaps.top[0].name, "Card lotus");
    }

    #[test]
    fn price_gaps_need_two_priced_printings_and_drop_implausible_pairs() {
        let folded = fold(vec![
            row(1, Some("wide"), "aaa", "2001-01-01", Some("1.00")),
            row(2, Some("wide"), "bbb", "2002-01-01", Some("101.00")),
            row(3, Some("wide"), "ccc", "2003-01-01", Some("50.00")),
            row(4, Some("narrow"), "aaa", "2001-01-01", Some("2.00")),
            row(5, Some("narrow"), "bbb", "2002-01-01", Some("3.00")),
            // 5¢ against $30 (600×): a placeholder, not a market.
            row(6, Some("glitch"), "aaa", "2001-01-01", Some("0.05")),
            row(7, Some("glitch"), "bbb", "2002-01-01", Some("30.00")),
            // 5¢ against $20 (400×): plausible.
            row(8, Some("cheapish"), "aaa", "2001-01-01", Some("0.05")),
            row(9, Some("cheapish"), "bbb", "2002-01-01", Some("20.00")),
        ]);
        assert_eq!(
            names(&folded.gaps.top),
            ["Card wide", "Card cheapish", "Card narrow"]
        );
        assert_eq!(folded.gaps.eligible, 3);
        assert_eq!(folded.gaps.implausible, 1);
        let wide = &folded.gaps.top[0];
        assert_eq!(wide.cheapest, Some((100, 1)));
        assert_eq!(wide.dearest, Some((10_100, 2)));
        assert_eq!(wide.gap(), Some(10_000));
        assert!(implausible_gap(9, 4_500));
        assert!(!implausible_gap(10, 100_000));
        assert!(!implausible_gap(5, 5));
        let ids = folded.card_ids();
        assert!(ids.contains(&1) && ids.contains(&2));
    }

    #[test]
    fn printings_all_at_one_price_have_no_gap_to_list() {
        let folded = fold(vec![
            row(1, Some("flat"), "aaa", "2001-01-01", Some("4.00")),
            row(2, Some("flat"), "bbb", "2002-01-01", Some("4.00")),
        ]);
        assert_eq!(folded.most_reprinted.top[0].gap(), Some(0));
        assert_eq!(folded.gaps.eligible, 0, "a zero gap is not eligible");
        assert_eq!(folded.gaps.implausible, 0);
        assert!(folded.gaps.top.is_empty(), "never listed against itself");
    }

    #[test]
    fn ties_break_by_name_then_identity_whatever_the_push_order() {
        let rows = vec![
            row(1, Some("b"), "aaa", "2001-01-01", Some("7.00")),
            row(2, Some("a"), "aaa", "2001-01-01", Some("7.00")),
            row(3, None, "aaa", "2001-01-01", Some("7.00")),
        ];
        let forward = fold(rows.clone());
        let backward = fold(rows.into_iter().rev().collect());
        assert_eq!(forward.never_reprinted.top, backward.never_reprinted.top);
        assert_eq!(
            names(&forward.never_reprinted.top),
            ["Card a", "Card b", "Lone 3"]
        );
    }

    #[test]
    fn days_round_trip() {
        assert_eq!(format_day(day("1993-08-05")).as_deref(), Some("1993-08-05"));
        assert_eq!(
            parse_day(Some("2024-01-02T00:00:00Z")),
            Some(day("2024-01-02"))
        );
        assert_eq!(parse_day(Some("nope")), None);
    }
}
