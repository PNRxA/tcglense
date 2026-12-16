//! The timeline's pure build: the [`Fold`]'s printing tallies and per-card facts, plus the
//! sets released, shaped into one [`AlmanacYear`] per year. Printings are counted in their own
//! release year; every per-card figure in the year of the card's first counted printing.

use std::collections::{BTreeMap, HashMap};

use chrono::{Datelike, NaiveDate};

use super::dto::{
    AlmanacColorCounts, AlmanacKeywordCount, AlmanacKeywordTrend, AlmanacSetTypeCount, AlmanacYear,
    AlmanacYearCount,
};
use super::facts::Bucket;
use super::fold::{CardFacts, Fold};

/// The most common keywords listed per year, and tracked across every year.
pub(super) const TOP_KEYWORDS: usize = 8;

impl AlmanacColorCounts {
    pub(super) fn add(&mut self, bucket: Bucket) {
        let slot = match bucket {
            Bucket::White => &mut self.white,
            Bucket::Blue => &mut self.blue,
            Bucket::Black => &mut self.black,
            Bucket::Red => &mut self.red,
            Bucket::Green => &mut self.green,
            Bucket::Multicolor => &mut self.multicolor,
            Bucket::Colorless => &mut self.colorless,
        };
        *slot += 1;
    }
}

/// A mean rounded to 2 dp; `None` over nothing.
pub(super) fn mean(sum: f64, count: u32) -> Option<f64> {
    (count > 0).then(|| (sum / f64::from(count) * 100.0).round() / 100.0)
}

/// One year's per-card running sums.
#[derive(Default)]
struct Design {
    new_cards: u32,
    lands: u32,
    colors: AlmanacColorCounts,
    mv_sum: f64,
    mv_count: u32,
    creatures: u32,
    power_sum: f64,
    toughness_sum: f64,
    text_sum: f64,
    keyword_sum: u32,
    keywords: HashMap<String, u32>,
}

impl Design {
    fn add(&mut self, card: &CardFacts) {
        self.new_cards += 1;
        if card.land {
            self.lands += 1;
        } else {
            self.colors.add(card.bucket);
            if let Some(mv) = card.mana_value {
                self.mv_sum += mv;
                self.mv_count += 1;
            }
        }
        if let Some((power, toughness)) = card.averaged_creature() {
            self.creatures += 1;
            self.power_sum += f64::from(power);
            self.toughness_sum += f64::from(toughness);
        }
        self.text_sum += f64::from(card.text_chars);
        self.keyword_sum += card.keywords.len() as u32;
        for keyword in &card.keywords {
            *self.keywords.entry(keyword.clone()).or_default() += 1;
        }
    }
}

/// `counts` ranked count desc then name, at most `cap`.
fn ranked(counts: &HashMap<String, u32>, cap: usize) -> Vec<AlmanacKeywordCount> {
    let mut list: Vec<AlmanacKeywordCount> = counts
        .iter()
        .map(|(keyword, cards)| AlmanacKeywordCount {
            keyword: keyword.clone(),
            cards: *cards,
        })
        .collect();
    list.sort_by(|a, b| {
        b.cards
            .cmp(&a.cards)
            .then_with(|| a.keyword.cmp(&b.keyword))
    });
    list.truncate(cap);
    list
}

/// The year `as_of` falls in, when that year is still under way and has data.
pub(super) fn partial_year(as_of: Option<NaiveDate>, years: &[AlmanacYear]) -> Option<i32> {
    let as_of = as_of?;
    let still_going = !(as_of.month() == 12 && as_of.day() == 31);
    (still_going && years.iter().any(|y| y.year == as_of.year())).then_some(as_of.year())
}

/// The timeline's years (oldest first) and keyword trends. `sets` is each released set's
/// `(release date, set type)`, already filtered by [`super::eligibility::set_release`].
pub(super) fn build(
    fold: &Fold,
    sets: &[(NaiveDate, Option<String>)],
) -> (Vec<AlmanacYear>, Vec<AlmanacKeywordTrend>) {
    let mut design: BTreeMap<i32, Design> = BTreeMap::new();
    let mut all_keywords: HashMap<String, u32> = HashMap::new();
    for card in fold.cards.values() {
        design.entry(card.first.year()).or_default().add(card);
        for keyword in &card.keywords {
            *all_keywords.entry(keyword.clone()).or_default() += 1;
        }
    }
    let mut set_types: BTreeMap<i32, HashMap<String, u32>> = BTreeMap::new();
    for (released, set_type) in sets {
        let key = set_type.clone().unwrap_or_else(|| "unknown".to_string());
        *set_types
            .entry(released.year())
            .or_default()
            .entry(key)
            .or_default() += 1;
    }

    let mut years: Vec<i32> = fold
        .by_year
        .keys()
        .chain(design.keys())
        .chain(set_types.keys())
        .copied()
        .collect();
    years.sort_unstable();
    years.dedup();

    let empty = Design::default();
    let out: Vec<AlmanacYear> = years
        .iter()
        .map(|&year| {
            let printed = fold.by_year.get(&year).copied().unwrap_or_default();
            let d = design.get(&year).unwrap_or(&empty);
            let mut by_type: Vec<AlmanacSetTypeCount> = set_types
                .get(&year)
                .into_iter()
                .flatten()
                .map(|(set_type, sets)| AlmanacSetTypeCount {
                    set_type: set_type.clone(),
                    sets: *sets,
                })
                .collect();
            by_type.sort_by(|a, b| {
                b.sets
                    .cmp(&a.sets)
                    .then_with(|| a.set_type.cmp(&b.set_type))
            });
            AlmanacYear {
                year,
                printings: printed.printings,
                new_printings: printed.new,
                reprint_printings: printed.reprint,
                new_cards: d.new_cards,
                lands: d.lands,
                avg_mana_value: mean(d.mv_sum, d.mv_count),
                colors: d.colors.clone(),
                creatures_averaged: d.creatures,
                avg_power: mean(d.power_sum, d.creatures),
                avg_toughness: mean(d.toughness_sum, d.creatures),
                avg_rules_text_chars: mean(d.text_sum, d.new_cards),
                avg_keywords: mean(f64::from(d.keyword_sum), d.new_cards),
                top_keywords: ranked(&d.keywords, TOP_KEYWORDS),
                sets_released: by_type.iter().map(|t| t.sets).sum(),
                sets_by_type: by_type,
            }
        })
        .collect();

    let trends = ranked(&all_keywords, TOP_KEYWORDS)
        .into_iter()
        .map(|top| AlmanacKeywordTrend {
            by_year: years
                .iter()
                .map(|&year| AlmanacYearCount {
                    year,
                    cards: design
                        .get(&year)
                        .and_then(|d| d.keywords.get(&top.keyword))
                        .copied()
                        .unwrap_or(0),
                })
                .collect(),
            keyword: top.keyword,
            cards: top.cards,
        })
        .collect();
    (out, trends)
}

#[cfg(test)]
mod tests {
    use super::super::fold::CardRow;
    use super::super::fold::tests::{row, set};
    use super::*;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn printings_and_new_cards_are_two_units() {
        let mut fold = Fold::default();
        // Bear: first printed 2001, reprinted 2010 — 2010 gets the printing, not the card.
        fold.push(&row(1, Some("bear"), "2001-05-01"), Some(set("core")), None);
        fold.push(
            &CardRow {
                reprint: Some(true),
                ..row(2, Some("bear"), "2010-05-01")
            },
            Some(set("core")),
            None,
        );
        // A 2010 blue flyer with a longer text, and a 2010 land.
        fold.push(
            &CardRow {
                colors: Some("U".into()),
                cmc: Some(4.0),
                power: Some("3".into()),
                toughness: Some("*".into()),
                oracle_text: Some("Flying\n//\nWard 2".into()),
                keywords: Some("Flying,Ward".into()),
                ..row(3, Some("drake"), "2010-06-01")
            },
            Some(set("expansion")),
            None,
        );
        fold.push(
            &CardRow {
                type_line: Some("Land".into()),
                colors: None,
                cmc: Some(0.0),
                power: None,
                toughness: None,
                oracle_text: None,
                keywords: None,
                ..row(4, Some("land"), "2010-06-01")
            },
            Some(set("expansion")),
            None,
        );
        let sets = vec![
            (day("2010-01-01"), Some("core".to_string())),
            (day("2010-06-01"), Some("expansion".to_string())),
            (day("2010-09-01"), Some("expansion".to_string())),
            (day("1999-01-01"), None),
        ];
        let (years, trends) = build(&fold, &sets);
        assert_eq!(
            years.iter().map(|y| y.year).collect::<Vec<_>>(),
            vec![1999, 2001, 2010],
            "a year with only a set release is present; empty years are absent"
        );
        let y2001 = &years[1];
        assert_eq!((y2001.printings, y2001.new_cards), (1, 1));
        assert_eq!(y2001.avg_mana_value, Some(2.0));
        assert_eq!(y2001.colors.green, 1);

        let y2010 = &years[2];
        assert_eq!(y2010.printings, 3);
        assert_eq!((y2010.new_printings, y2010.reprint_printings), (2, 1));
        assert_eq!(y2010.new_cards, 2, "the reprinted bear is not a 2010 card");
        assert_eq!(y2010.lands, 1);
        assert_eq!(y2010.avg_mana_value, Some(4.0), "lands excluded");
        assert_eq!(y2010.colors.blue, 1);
        assert_eq!(y2010.colors.colorless, 0, "the land is not colourless");
        assert_eq!(y2010.creatures_averaged, 0, "a `*` toughness is skipped");
        assert_eq!(y2010.avg_power, None);
        assert_eq!(y2010.avg_rules_text_chars, Some(6.0), "(12 + 0) / 2");
        assert_eq!(y2010.avg_keywords, Some(1.0));
        assert_eq!(y2010.top_keywords[0].keyword, "Flying");
        assert_eq!(y2010.sets_released, 3);
        assert_eq!(y2010.sets_by_type[0].set_type, "expansion");
        assert_eq!(years[0].sets_by_type[0].set_type, "unknown");

        // Trample (the bear, 2001) and Flying/Ward (2010): counts per year, zeros included.
        let trample = trends.iter().find(|t| t.keyword == "Trample").unwrap();
        assert_eq!(
            trample
                .by_year
                .iter()
                .map(|y| (y.year, y.cards))
                .collect::<Vec<_>>(),
            vec![(1999, 0), (2001, 1), (2010, 0)]
        );
    }

    #[test]
    fn the_partial_year_is_the_as_of_year_when_it_has_data() {
        let year = |year| AlmanacYear {
            year,
            printings: 1,
            new_printings: 0,
            reprint_printings: 0,
            new_cards: 0,
            lands: 0,
            avg_mana_value: None,
            colors: AlmanacColorCounts::default(),
            creatures_averaged: 0,
            avg_power: None,
            avg_toughness: None,
            avg_rules_text_chars: None,
            avg_keywords: None,
            top_keywords: vec![],
            sets_released: 0,
            sets_by_type: vec![],
        };
        let years = vec![year(2025), year(2026)];
        assert_eq!(partial_year(Some(day("2026-03-01")), &years), Some(2026));
        assert_eq!(partial_year(Some(day("2026-12-31")), &years), None);
        assert_eq!(partial_year(Some(day("2027-01-02")), &years), None);
        assert_eq!(partial_year(None, &years), None);
    }

    #[test]
    fn means_round_and_never_divide_by_zero() {
        assert_eq!(mean(10.0, 3), Some(3.33));
        assert_eq!(mean(0.0, 0), None);
    }
}
