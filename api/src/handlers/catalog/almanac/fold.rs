//! The one pass over the catalog: each stored printing is judged by [`super::eligibility`]
//! and folded **as it arrives** into two compact tallies — printings per release year, and one
//! [`CardFacts`] per distinct card — so no rules text is ever held beyond its own row. Pure:
//! [`Fold::push`] takes a row the load read; the unit tests build rows by hand.

use std::collections::{BTreeMap, HashMap};

use chrono::NaiveDate;
use sea_orm::FromQueryResult;

use super::dto::AlmanacExcluded;
use super::eligibility::{PrintingFacts, SetFacts, classify};
use super::facts::{self, Bucket};

/// The columns the pass selects (never the full model: no prices, images or legalities).
#[derive(Debug, Clone, Default, FromQueryResult)]
pub(super) struct CardRow {
    pub id: i32,
    pub oracle_id: Option<String>,
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub lang: String,
    pub released_at: Option<String>,
    pub mana_cost: Option<String>,
    pub cmc: Option<f64>,
    pub type_line: Option<String>,
    pub colors: Option<String>,
    pub layout: Option<String>,
    pub rarity: Option<String>,
    pub oracle_text: Option<String>,
    pub power: Option<String>,
    pub toughness: Option<String>,
    pub keywords: Option<String>,
    pub card_faces: Option<String>,
    pub reprint: Option<bool>,
    pub digital: bool,
}

/// A distinct card: its `oracle_id`, or — for a printing without one — the printing itself
/// (the catalog's own fallback: such a printing has no siblings to group with).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum CardKey {
    Oracle(String),
    Printing(i32),
}

/// One distinct card's facts, over its counted design printings. The design facts are read
/// off its representative printing (the newest; a `reversible_card` printing, then a `★`
/// collector number, only when nothing else) — the printing its record entries link to.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct CardFacts {
    /// Its first counted printing's release date: the year it is attributed to.
    pub first: NaiveDate,
    /// How many counted design printings it has.
    pub printings: u32,
    /// The representative printing's id, and the order it won by.
    pub rep_id: i32,
    rep_rank: (bool, bool, NaiveDate, i32),
    /// The front face's name and its length in characters.
    pub name: String,
    pub name_chars: u32,
    pub text_chars: u32,
    pub mana_value: Option<f64>,
    pub land: bool,
    pub creature: bool,
    /// Integer power / toughness (creature or not — a vehicle has them too); `None` when
    /// absent or not a plain integer.
    pub power: Option<i32>,
    pub toughness: Option<i32>,
    pub keywords: Vec<String>,
    pub bucket: Bucket,
    pub pips: u32,
    /// The front face's card types ([`facts::card_types`] bits).
    pub types: u8,
    /// The first counted printing's rarity (the card's rarity as designed; a later
    /// reprint's is often a special treatment's).
    pub first_rarity: Option<String>,
}

impl CardFacts {
    fn read(row: &CardRow, released: NaiveDate) -> Self {
        let cost = facts::mana_cost(row.mana_cost.as_deref(), row.card_faces.as_deref());
        // A `reversible_card` printing (the same card on both sides) is stored without a
        // top-level type line, mana value or cost, and with both identical faces' text joined:
        // read those off its front face instead (`rep_rank` keeps it from representing a card
        // that has any other printing, so this matters for reversible-only cards).
        let reversible = row.layout.as_deref() == Some(REVERSIBLE);
        let face = if reversible || row.type_line.is_none() {
            facts::front_face(row.card_faces.as_deref())
        } else {
            None
        };
        let face = face.unwrap_or_default();
        let type_line = row.type_line.as_deref().or(face.type_line.as_deref());
        let text = if reversible {
            face.oracle_text.as_deref().or(row.oracle_text.as_deref())
        } else {
            row.oracle_text.as_deref()
        };
        let mana_value = row
            .cmc
            .filter(|v| v.is_finite())
            .or_else(|| facts::mana_value_of(face.mana_cost.as_deref()));
        let (land, creature) = facts::land_and_creature(type_line);
        let name = facts::front_name(&row.name).to_string();
        Self {
            first: released,
            printings: 1,
            rep_id: row.id,
            rep_rank: rep_rank(row, released),
            name_chars: name.chars().count() as u32,
            name,
            text_chars: facts::rules_text_chars(text),
            mana_value,
            land,
            creature,
            power: facts::integer_stat(row.power.as_deref()),
            toughness: facts::integer_stat(row.toughness.as_deref()),
            keywords: facts::keyword_list(row.keywords.as_deref()),
            bucket: facts::bucket(
                row.colors.as_deref(),
                row.card_faces.as_deref(),
                cost.as_deref(),
            ),
            pips: facts::colored_pips(cost.as_deref()),
            types: facts::card_types(type_line),
            first_rarity: row.rarity.clone(),
        }
    }

    /// Both stats plain integers on a front-face creature: one the averages count.
    pub(super) fn averaged_creature(&self) -> Option<(i32, i32)> {
        self.creature.then_some(())?;
        Some((self.power?, self.toughness?))
    }
}

/// The representative order: a non-reversible printing (its stored facts are partial), then a
/// non-`★` one, then the newest, then the higher id.
fn rep_rank(row: &CardRow, released: NaiveDate) -> (bool, bool, NaiveDate, i32) {
    (
        row.layout.as_deref() != Some(REVERSIBLE),
        !row.collector_number.ends_with('★'),
        released,
        row.id,
    )
}

/// The layout of a printing with the same card on both sides (a Secret Lair reversible).
const REVERSIBLE: &str = "reversible_card";

/// Printings released in one year.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PrintingYear {
    pub printings: u32,
    pub new: u32,
    pub reprint: u32,
}

/// The pass's running tallies.
#[derive(Debug, Default)]
pub(super) struct Fold {
    pub excluded: AlmanacExcluded,
    pub printings: u32,
    pub by_year: BTreeMap<i32, PrintingYear>,
    pub cards: HashMap<CardKey, CardFacts>,
}

impl Fold {
    /// Judge one printing and fold it in. `set` is its `card_sets` row's facts (`None` when
    /// missing); `as_of` the card data's refresh date.
    pub(super) fn push(
        &mut self,
        row: &CardRow,
        set: Option<SetFacts<'_>>,
        as_of: Option<NaiveDate>,
    ) {
        let printing = PrintingFacts {
            digital: row.digital,
            lang: &row.lang,
            layout: row.layout.as_deref(),
            released_at: row.released_at.as_deref(),
        };
        let counted = match classify(printing, set, as_of) {
            Ok(counted) => counted,
            Err(why) => {
                self.excluded.tally(why);
                return;
            }
        };
        self.printings += 1;
        let year = self.by_year.entry(counted.year()).or_default();
        year.printings += 1;
        match row.reprint {
            Some(true) => year.reprint += 1,
            Some(false) => year.new += 1,
            None => {}
        }
        if !counted.design {
            return;
        }
        let key = match &row.oracle_id {
            Some(oracle) if !oracle.is_empty() => CardKey::Oracle(oracle.clone()),
            _ => CardKey::Printing(row.id),
        };
        match self.cards.get_mut(&key) {
            None => {
                self.cards
                    .insert(key, CardFacts::read(row, counted.released));
            }
            Some(card) => {
                // The earliest printing's date and rarity (a tie keeps the one seen first:
                // the pass reads in id order, so the outcome is deterministic).
                let (first, first_rarity) = if counted.released < card.first {
                    (counted.released, row.rarity.clone())
                } else {
                    (card.first, card.first_rarity.take())
                };
                let printings = card.printings + 1;
                if rep_rank(row, counted.released) > card.rep_rank {
                    *card = CardFacts::read(row, counted.released);
                }
                card.first = first;
                card.first_rarity = first_rarity;
                card.printings = printings;
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A counted English paper creature row; tests override what they vary.
    pub(in super::super) fn row(id: i32, oracle: Option<&str>, released: &str) -> CardRow {
        CardRow {
            id,
            oracle_id: oracle.map(str::to_string),
            name: format!("Card {id}"),
            set_code: "tst".into(),
            collector_number: id.to_string(),
            lang: "en".into(),
            released_at: Some(released.into()),
            mana_cost: Some("{1}{G}".into()),
            cmc: Some(2.0),
            type_line: Some("Creature — Elf".into()),
            colors: Some("G".into()),
            layout: Some("normal".into()),
            oracle_text: Some("Trample".into()),
            power: Some("2".into()),
            toughness: Some("2".into()),
            keywords: Some("Trample".into()),
            reprint: Some(false),
            rarity: Some("common".into()),
            ..CardRow::default()
        }
    }

    pub(in super::super) fn set(set_type: &str) -> SetFacts<'_> {
        SetFacts {
            set_type: Some(set_type),
            digital: false,
            released_at: None,
        }
    }

    #[test]
    fn a_reprint_is_attributed_to_the_first_printing_year() {
        let mut fold = Fold::default();
        let newest = CardRow {
            reprint: Some(true),
            name: "Llanowar Elves".into(),
            ..row(9, Some("elves"), "2018-07-13")
        };
        fold.push(&newest, Some(set("core")), None);
        fold.push(
            &row(1, Some("elves"), "1993-08-05"),
            Some(set("core")),
            None,
        );
        fold.push(&row(2, None, "2018-07-13"), Some(set("core")), None);

        assert_eq!(fold.printings, 3);
        assert_eq!(fold.by_year[&1993].printings, 1);
        assert_eq!(fold.by_year[&1993].new, 1);
        assert_eq!(fold.by_year[&2018].printings, 2);
        assert_eq!(fold.by_year[&2018].reprint, 1);
        assert_eq!(
            fold.cards.len(),
            2,
            "one per oracle id, a NULL oracle its own card"
        );
        let elves = &fold.cards[&CardKey::Oracle("elves".into())];
        assert_eq!(elves.first.to_string(), "1993-08-05");
        assert_eq!(elves.printings, 2);
        assert_eq!(elves.rep_id, 9, "the newest printing represents it");
        assert_eq!(elves.name, "Llanowar Elves");
        assert!(fold.cards.contains_key(&CardKey::Printing(2)));
    }

    #[test]
    fn excluded_rows_are_tallied_not_folded() {
        let mut fold = Fold::default();
        let as_of = NaiveDate::from_ymd_opt(2026, 1, 1);
        fold.push(
            &CardRow {
                digital: true,
                ..row(1, None, "2020-01-01")
            },
            None,
            as_of,
        );
        fold.push(
            &CardRow {
                lang: "ja".into(),
                ..row(2, None, "2020-01-01")
            },
            None,
            as_of,
        );
        fold.push(
            &CardRow {
                layout: Some("token".into()),
                ..row(3, None, "2020-01-01")
            },
            None,
            as_of,
        );
        fold.push(&row(4, None, "2020-01-01"), Some(set("memorabilia")), as_of);
        fold.push(&row(5, None, "2027-01-01"), None, as_of);
        fold.push(
            &CardRow {
                released_at: None,
                ..row(6, None, "x")
            },
            None,
            as_of,
        );
        assert_eq!(
            fold.excluded,
            AlmanacExcluded {
                folded_variants: 0,
                digital: 1,
                non_english: 1,
                layout: 1,
                set_type: 1,
                undated: 1,
                future: 1,
            }
        );
        assert_eq!(fold.printings, 0);
        assert!(fold.cards.is_empty() && fold.by_year.is_empty());
    }

    #[test]
    fn a_joke_printing_counts_as_a_printing_only() {
        let mut fold = Fold::default();
        let gleemax = CardRow {
            cmc: Some(1_000_000.0),
            ..row(1, Some("gleemax"), "2007-01-01")
        };
        fold.push(&gleemax, Some(set("funny")), None);
        assert_eq!(fold.by_year[&2007].printings, 1);
        assert!(fold.cards.is_empty());
    }

    #[test]
    fn a_star_printing_represents_only_when_nothing_else_does() {
        let mut fold = Fold::default();
        let star = CardRow {
            collector_number: "7★".into(),
            ..row(5, Some("x"), "2024-01-01")
        };
        fold.push(&star, None, None);
        assert_eq!(fold.cards[&CardKey::Oracle("x".into())].rep_id, 5);
        fold.push(&row(3, Some("x"), "2020-01-01"), None, None);
        let card = &fold.cards[&CardKey::Oracle("x".into())];
        assert_eq!(card.rep_id, 3, "an older plain printing beats a newer star");
        assert_eq!(card.printings, 2);
    }

    /// A Secret Lair reversible printing as `map_card` stores it: no top-level type line, mana
    /// value or cost, both identical faces' text joined.
    fn reversible(id: i32, oracle: &str, released: &str) -> CardRow {
        CardRow {
            name: "Sol Ring // Sol Ring".into(),
            layout: Some("reversible_card".into()),
            collector_number: "1512".into(),
            type_line: None,
            cmc: None,
            mana_cost: None,
            colors: None,
            power: None,
            toughness: None,
            keywords: None,
            oracle_text: Some("{T}: Add {C}{C}.\n//\n{T}: Add {C}{C}.".into()),
            card_faces: Some(
                r#"[{"name":"Sol Ring","mana_cost":"{1}","type_line":"Artifact","oracle_text":"{T}: Add {C}{C}."},{"name":"Sol Ring","mana_cost":"{1}","type_line":"Artifact","oracle_text":"{T}: Add {C}{C}."}]"#
                    .into(),
            ),
            ..row(id, Some(oracle), released)
        }
    }

    #[test]
    fn a_reversible_printing_never_represents_a_card_with_another_printing() {
        let mut fold = Fold::default();
        let original = CardRow {
            name: "Sol Ring".into(),
            type_line: Some("Artifact".into()),
            mana_cost: Some("{1}".into()),
            cmc: Some(1.0),
            colors: None,
            power: None,
            toughness: None,
            keywords: None,
            oracle_text: Some("{T}: Add {C}{C}.".into()),
            ..row(1, Some("sol"), "1993-08-05")
        };
        fold.push(&original, None, None);
        fold.push(&reversible(2, "sol", "2024-01-22"), None, None);
        let card = &fold.cards[&CardKey::Oracle("sol".into())];
        assert_eq!(card.rep_id, 1, "the older normal printing represents it");
        assert_eq!(card.printings, 2);
        assert_eq!(card.mana_value, Some(1.0));
        assert_eq!(card.types, 1 << 3, "Artifact");
        assert_eq!(card.text_chars, 16, "one face's text, not doubled");
        assert_eq!(card.name, "Sol Ring");
    }

    #[test]
    fn a_reversible_only_card_reads_its_front_face() {
        let mut fold = Fold::default();
        fold.push(&reversible(2, "sol", "2024-01-22"), None, None);
        let card = &fold.cards[&CardKey::Oracle("sol".into())];
        assert_eq!(card.rep_id, 2);
        assert_eq!(card.mana_value, Some(1.0));
        assert_eq!(card.types, 1 << 3);
        assert!(!card.land && !card.creature);
        assert_eq!(card.text_chars, 16);
        assert_eq!((card.name.as_str(), card.name_chars), ("Sol Ring", 8));
        assert_eq!(card.bucket, Bucket::Colorless);
    }

    #[test]
    fn non_numeric_stats_are_kept_out_of_the_averaged_creatures() {
        let tarmogoyf = CardFacts::read(
            &CardRow {
                power: Some("*".into()),
                toughness: Some("1+*".into()),
                ..row(1, None, "2007-01-01")
            },
            NaiveDate::from_ymd_opt(2007, 1, 1).unwrap(),
        );
        assert_eq!(tarmogoyf.averaged_creature(), None);
        let bear = CardFacts::read(
            &row(2, None, "2007-01-01"),
            NaiveDate::from_ymd_opt(2007, 1, 1).unwrap(),
        );
        assert_eq!(bear.averaged_creature(), Some((2, 2)));
    }
}
