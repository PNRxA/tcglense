//! The records' pure ranking: each superlative's top cards out of the [`Fold`]'s per-card
//! facts (so joke-set cards are already absent), best first, ties broken by name and then by
//! the representative printing's id — deterministic for every visitor and every recompute.
//! A record with no candidate (no rulings imported, no integer-power creature …) is not
//! ranked at all: it is reported unavailable, never as a row of zeros.

use std::cmp::Ordering;
use std::collections::HashMap;

use chrono::Datelike;

use super::fold::{CardFacts, CardKey, Fold};

/// Cards listed per record.
pub(super) const RECORD_SIZE: usize = 5;

/// One ranked record before its cards are hydrated.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Ranked {
    pub key: &'static str,
    pub unit: &'static str,
    /// `(representative printing id, value, detail)`, best first.
    pub entries: Vec<(i32, f64, Option<String>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Best {
    Highest,
    Lowest,
}

/// The candidate value a record reads off one card (`None` = not a candidate).
type Measure = fn(&CardKey, &CardFacts, &HashMap<String, u32>) -> Option<f64>;

struct Spec {
    key: &'static str,
    unit: &'static str,
    best: Best,
    measure: Measure,
    detail: fn(&CardFacts) -> Option<String>,
}

fn no_detail(_: &CardFacts) -> Option<String> {
    None
}

fn first_printed(card: &CardFacts) -> Option<String> {
    Some(card.first.to_string())
}

/// The records, in their wire order.
const SPECS: &[Spec] = &[
    Spec {
        key: "longest_name",
        unit: "characters",
        best: Best::Highest,
        measure: |_, c, _| Some(f64::from(c.name_chars)),
        detail: no_detail,
    },
    Spec {
        key: "shortest_name",
        unit: "characters",
        best: Best::Lowest,
        measure: |_, c, _| (c.name_chars > 0).then(|| f64::from(c.name_chars)),
        detail: no_detail,
    },
    Spec {
        key: "longest_rules_text",
        unit: "characters",
        best: Best::Highest,
        measure: |_, c, _| (c.text_chars > 0).then(|| f64::from(c.text_chars)),
        detail: no_detail,
    },
    Spec {
        key: "highest_mana_value",
        unit: "mana_value",
        best: Best::Highest,
        measure: |_, c, _| c.mana_value,
        detail: no_detail,
    },
    Spec {
        key: "most_colored_pips",
        unit: "pips",
        best: Best::Highest,
        measure: |_, c, _| (c.pips > 0).then(|| f64::from(c.pips)),
        detail: no_detail,
    },
    Spec {
        key: "biggest_power",
        unit: "power",
        best: Best::Highest,
        measure: |_, c, _| c.power.map(f64::from),
        detail: no_detail,
    },
    Spec {
        key: "biggest_toughness",
        unit: "toughness",
        best: Best::Highest,
        measure: |_, c, _| c.toughness.map(f64::from),
        detail: no_detail,
    },
    Spec {
        key: "most_keywords",
        unit: "keywords",
        best: Best::Highest,
        measure: |_, c, _| (!c.keywords.is_empty()).then_some(c.keywords.len() as f64),
        detail: no_detail,
    },
    Spec {
        key: "most_printings",
        unit: "printings",
        best: Best::Highest,
        measure: |_, c, _| Some(f64::from(c.printings)),
        detail: no_detail,
    },
    Spec {
        key: "most_rulings",
        unit: "rulings",
        best: Best::Highest,
        measure: |key, _, rulings| match key {
            CardKey::Oracle(oracle) => rulings.get(oracle).map(|n| f64::from(*n)),
            CardKey::Printing(_) => None,
        },
        detail: no_detail,
    },
    Spec {
        key: "oldest_never_reprinted",
        unit: "year",
        best: Best::Lowest,
        // One counted printing: never reprinted (in paper, outside the joke sets). Ranked by
        // the full date, reported as its year with the date as the detail.
        measure: |_, c, _| (c.printings == 1).then(|| f64::from(c.first.num_days_from_ce())),
        detail: first_printed,
    },
];

/// Every record key, in wire order.
#[cfg(test)]
pub(super) fn keys() -> Vec<&'static str> {
    SPECS.iter().map(|s| s.key).collect()
}

/// Rank every record. `rulings` is each oracle id's ruling count (empty when rulings were
/// never imported — then `most_rulings` is unavailable). Returns the ranked records and the
/// keys of the unavailable ones.
pub(super) fn rank(fold: &Fold, rulings: &HashMap<String, u32>) -> (Vec<Ranked>, Vec<String>) {
    let mut records = Vec::new();
    let mut unavailable = Vec::new();
    for spec in SPECS {
        let mut candidates: Vec<(f64, &CardFacts)> = fold
            .cards
            .iter()
            .filter_map(|(key, card)| Some(((spec.measure)(key, card, rulings)?, card)))
            .filter(|(value, _)| value.is_finite())
            .collect();
        if candidates.is_empty() {
            unavailable.push(spec.key.to_string());
            continue;
        }
        // A total order (finite values, then name, then the representative printing's id —
        // one card's own), so selecting the best few and sorting only those lists exactly
        // what sorting every candidate would.
        let order = |(va, a): &(f64, &CardFacts), (vb, b): &(f64, &CardFacts)| {
            let by_value = va.partial_cmp(vb).unwrap_or(Ordering::Equal);
            match spec.best {
                Best::Highest => by_value.reverse(),
                Best::Lowest => by_value,
            }
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.rep_id.cmp(&b.rep_id))
        };
        if candidates.len() > RECORD_SIZE {
            candidates.select_nth_unstable_by(RECORD_SIZE - 1, order);
            candidates.truncate(RECORD_SIZE);
        }
        candidates.sort_by(order);
        let entries = candidates
            .into_iter()
            .map(|(value, card)| {
                let value = if spec.unit == "year" {
                    f64::from(card.first.year())
                } else {
                    value
                };
                (card.rep_id, value, (spec.detail)(card))
            })
            .collect();
        records.push(Ranked {
            key: spec.key,
            unit: spec.unit,
            entries,
        });
    }
    (records, unavailable)
}

#[cfg(test)]
mod tests {
    use super::super::fold::CardRow;
    use super::super::fold::tests::{row, set};
    use super::*;

    fn record<'a>(records: &'a [Ranked], key: &str) -> &'a Ranked {
        records.iter().find(|r| r.key == key).expect(key)
    }

    fn ids(record: &Ranked) -> Vec<i32> {
        record.entries.iter().map(|e| e.0).collect()
    }

    /// The full sort `rank` replaced with a selection, kept as its reference.
    fn rank_by_full_sort(fold: &Fold, rulings: &HashMap<String, u32>) -> Vec<Ranked> {
        let mut records = Vec::new();
        for spec in SPECS {
            let mut candidates: Vec<(f64, &CardFacts)> = fold
                .cards
                .iter()
                .filter_map(|(key, card)| Some(((spec.measure)(key, card, rulings)?, card)))
                .filter(|(value, _)| value.is_finite())
                .collect();
            if candidates.is_empty() {
                continue;
            }
            candidates.sort_by(|(va, a), (vb, b)| {
                let by_value = va.partial_cmp(vb).unwrap_or(Ordering::Equal);
                match spec.best {
                    Best::Highest => by_value.reverse(),
                    Best::Lowest => by_value,
                }
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.rep_id.cmp(&b.rep_id))
            });
            candidates.truncate(RECORD_SIZE);
            let entries = candidates
                .into_iter()
                .map(|(value, card)| {
                    let value = if spec.unit == "year" {
                        f64::from(card.first.year())
                    } else {
                        value
                    };
                    (card.rep_id, value, (spec.detail)(card))
                })
                .collect();
            records.push(Ranked {
                key: spec.key,
                unit: spec.unit,
                entries,
            });
        }
        records
    }

    #[test]
    fn selecting_the_top_lists_exactly_what_a_full_sort_does() {
        let mut fold = Fold::default();
        let mut rulings = HashMap::new();
        // Many ties on every measure: a few values, a few names, ids breaking the rest.
        for id in 1..=300 {
            let oracle = format!("o{id}");
            rulings.insert(oracle.clone(), (id % 4) as u32);
            fold.push(
                &CardRow {
                    name: ["Aa", "Bbbb", "Cc", "Dddddd"][(id % 4) as usize].into(),
                    cmc: Some(f64::from(id % 7)),
                    mana_cost: Some(["{G}", "{G}{G}", "{2}"][(id % 3) as usize].into()),
                    power: Some((id % 5).to_string()),
                    toughness: Some((id % 6).to_string()),
                    oracle_text: Some("x".repeat((id % 9) as usize)),
                    keywords: Some(["", "Flying", "Flying, Trample"][(id % 3) as usize].into()),
                    ..row(
                        id,
                        Some(&oracle),
                        ["2001-01-01", "1999-05-05"][(id % 2) as usize],
                    )
                },
                Some(set("core")),
                None,
            );
        }
        let (ranked, _) = rank(&fold, &rulings);
        assert_eq!(ranked, rank_by_full_sort(&fold, &rulings));
        assert!(ranked.iter().all(|r| r.entries.len() == RECORD_SIZE));
    }

    #[test]
    fn records_rank_best_first_with_deterministic_ties() {
        let mut fold = Fold::default();
        for (id, name, cmc) in [
            (1, "Bbb", 7.0),
            (2, "Aaa", 7.0),
            (3, "Ccccc", 3.0),
            (4, "Dd", 16.0),
        ] {
            fold.push(
                &CardRow {
                    name: name.into(),
                    cmc: Some(cmc),
                    ..row(id, None, "2001-01-01")
                },
                Some(set("core")),
                None,
            );
        }
        let (records, _) = rank(&fold, &HashMap::new());
        assert_eq!(
            ids(record(&records, "highest_mana_value")),
            vec![4, 2, 1, 3]
        );
        assert_eq!(record(&records, "highest_mana_value").entries[0].1, 16.0);
        assert_eq!(ids(record(&records, "longest_name")), vec![3, 2, 1, 4]);
        assert_eq!(ids(record(&records, "shortest_name")), vec![4, 2, 1, 3]);
        // Rerunning gives the same answer (the HashMap order never leaks).
        let (again, _) = rank(&fold, &HashMap::new());
        assert_eq!(records, again);
    }

    #[test]
    fn records_without_data_are_unavailable_never_zero() {
        let mut fold = Fold::default();
        fold.push(
            &CardRow {
                power: Some("*".into()),
                toughness: Some("*".into()),
                keywords: None,
                ..row(1, Some("goyf"), "2007-01-01")
            },
            Some(set("core")),
            None,
        );
        let (records, unavailable) = rank(&fold, &HashMap::new());
        for key in [
            "biggest_power",
            "biggest_toughness",
            "most_keywords",
            "most_rulings",
        ] {
            assert!(unavailable.contains(&key.to_string()), "{key}");
            assert!(records.iter().all(|r| r.key != key));
        }
        let rulings = HashMap::from([("goyf".to_string(), 4)]);
        let (records, unavailable) = rank(&fold, &rulings);
        assert!(!unavailable.contains(&"most_rulings".to_string()));
        assert_eq!(record(&records, "most_rulings").entries[0].1, 4.0);
        assert_eq!(records.len() + unavailable.len(), keys().len());
    }

    #[test]
    fn never_reprinted_means_one_counted_printing_oldest_first() {
        let mut fold = Fold::default();
        fold.push(&row(1, Some("old-reprinted"), "1993-08-05"), None, None);
        fold.push(&row(2, Some("old-reprinted"), "1994-01-01"), None, None);
        fold.push(&row(3, Some("alone"), "1994-06-01"), None, None);
        fold.push(&row(4, Some("later"), "1999-01-01"), None, None);
        // A joke reprint doesn't count as a printing of the design.
        fold.push(
            &row(5, Some("later"), "2004-01-01"),
            Some(set("funny")),
            None,
        );
        let (records, _) = rank(&fold, &HashMap::new());
        let oldest = record(&records, "oldest_never_reprinted");
        assert_eq!(ids(oldest), vec![3, 4]);
        assert_eq!(oldest.entries[0].1, 1994.0);
        assert_eq!(oldest.entries[0].2.as_deref(), Some("1994-06-01"));
        let printings = record(&records, "most_printings");
        assert_eq!(printings.entries[0], (2, 2.0, None));
    }
}
