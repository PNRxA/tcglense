//! The precon catalog stats' pure pieces: every fold the response is made of, over plain data —
//! no I/O, so each rule is unit-tested here rather than through a database.
//!
//! Two inputs, two kinds of fold:
//!
//! * **Per deck** ([`deck_counts`], [`year_rows`], [`colour_counts`], [`value_vs_msrp`]) over
//!   the precon header rows — the browse's own population (`filtered_query`, unfiltered) —
//!   plus each linked product's MSRP. A deck missing what a fold reads (no release date, no
//!   colour identity, no linked product, no MSRP, no price) is **counted as unknown**, never
//!   dropped and never valued at $0.
//! * **Per card** ([`CardFold`]) over the deck-proper rows (command zone + mainboard; never the
//!   sideboard — the loader filters on `precons::DECK_PROPER_BOARDS`), fed one deck at a time so
//!   a deck counts once per card however many rows (printings, finishes, boards) it lists the
//!   card on. The staples fold **by card** — `decks::identity_key` (oracle id, else name),
//!   every printing and both finishes — skipping basic lands (`decks::is_basic_land_printing`);
//!   the valuable printings keep the precon row's own grain (one printing in one finish),
//!   priced at that finish — the `precon_values` convention, so a foil row is its foil price.
//!
//! Every ordering ends in a unique key, so the body is deterministic.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::entities::precon_deck;
use crate::handlers::decks::{identity_key, is_basic_land_printing, representative};
use crate::handlers::shared::valuation::price_cents;

/// The WUBRG letters in colour-pie order: bit `i` of a colour mask is `COLOURS[i]`.
pub(super) const COLOURS: [char; 5] = ['W', 'U', 'B', 'R', 'G'];

/// A card must be in at least this many decks to be listed as a staple — a card in one deck
/// is that deck's, not something the publisher keeps reprinting.
pub(super) const STAPLE_MIN_DECKS: u32 = 2;

// ---------- Per deck ----------

/// How many decks carry each deck type, most decks first, ties alphabetical (the facets
/// endpoint's order, so a legend and the browse filter agree).
pub(super) fn deck_counts<'a>(types: impl IntoIterator<Item = &'a str>) -> Vec<(String, u32)> {
    let mut counts: HashMap<&str, u32> = HashMap::new();
    for deck_type in types {
        *counts.entry(deck_type).or_default() += 1;
    }
    let mut out: Vec<(String, u32)> = counts
        .into_iter()
        .map(|(deck_type, count)| (deck_type.to_string(), count))
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// The calendar year of an ISO `YYYY-MM-DD` release date; `None` for a missing or malformed
/// date (counted under the unknown year, never dropped).
pub(super) fn release_year(released_at: Option<&str>) -> Option<i32> {
    let date = released_at?.trim();
    let year = date.get(..4)?;
    if !year.bytes().all(|b| b.is_ascii_digit())
        || date.as_bytes().get(4).is_some_and(|&b| b != b'-')
    {
        return None;
    }
    year.parse().ok()
}

/// The median of `values` (sorted in place); the mean of the middle two, rounded down, for an
/// even count. `None` for no values.
fn median_cents(values: &mut [i64]) -> Option<i64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]).div_euclid(2)
    })
}

/// One release year's decks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct YearRow {
    /// `None` = decks with no (or a malformed) release date.
    pub year: Option<i32>,
    pub decks: u32,
    /// Decks per type, most first (ties alphabetical).
    pub by_type: Vec<(String, u32)>,
    /// Decks with an estimated value (`price_cents` set — `0` included).
    pub priced: u32,
    /// The median estimated value of the priced decks; `None` when none is priced.
    pub median_cents: Option<i64>,
}

/// The decks bucketed by release year, oldest first, the undated bucket (if any) last.
pub(super) fn year_rows(decks: &[precon_deck::Model]) -> Vec<YearRow> {
    let mut buckets: BTreeMap<Option<i32>, Vec<&precon_deck::Model>> = BTreeMap::new();
    for deck in decks {
        buckets
            .entry(release_year(deck.released_at.as_deref()))
            .or_default()
            .push(deck);
    }
    let mut rows: Vec<YearRow> = buckets
        .into_iter()
        .map(|(year, decks)| {
            let mut values: Vec<i64> = decks.iter().filter_map(|d| d.price_cents).collect();
            YearRow {
                year,
                decks: decks.len() as u32,
                by_type: deck_counts(decks.iter().map(|d| d.deck_type.as_str())),
                priced: values.len() as u32,
                median_cents: median_cents(&mut values),
            }
        })
        .collect();
    // `None` sorts first in a BTreeMap; the undated bucket reads last.
    rows.sort_by_key(|row| (row.year.is_none(), row.year));
    rows
}

/// A stored colour identity (`"WUB"`, `""` colourless) as a WUBRG bit mask; `None` for no
/// identity, or one carrying anything but the five letters (counted as unknown).
pub(super) fn colour_mask(identity: Option<&str>) -> Option<u8> {
    let mut mask = 0u8;
    for letter in identity?.chars() {
        let bit = COLOURS
            .iter()
            .position(|&c| c == letter.to_ascii_uppercase())?;
        mask |= 1 << bit;
    }
    Some(mask)
}

/// A mask's letters in WUBRG order (`[]` = colourless).
pub(super) fn mask_letters(mask: u8) -> Vec<String> {
    COLOURS
        .iter()
        .enumerate()
        .filter(|(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, c)| c.to_string())
        .collect()
}

/// Decks per colour identity over **all 32** identities (zero counts included, so an
/// under-served identity shows as `0`), ordered by how many colours, then WUBRG order
/// (colourless, W, U, B, R, G, WU, WB, …, WUBRG) — plus the decks with no readable identity.
pub(super) fn colour_counts<'a>(
    identities: impl IntoIterator<Item = Option<&'a str>>,
) -> (Vec<(u8, u32)>, u32) {
    let mut counts = [0u32; 32];
    let mut unknown = 0u32;
    for identity in identities {
        match colour_mask(identity) {
            Some(mask) => counts[usize::from(mask)] += 1,
            None => unknown += 1,
        }
    }
    let mut masks: Vec<u8> = (0..32).collect();
    let bits = |mask: u8| -> Vec<u32> { (0..5).filter(|bit| mask & (1 << bit) != 0).collect() };
    masks.sort_by(|a, b| {
        a.count_ones()
            .cmp(&b.count_ones())
            .then_with(|| bits(*a).cmp(&bits(*b)))
    });
    (
        masks
            .into_iter()
            .map(|mask| (mask, counts[usize::from(mask)]))
            .collect(),
        unknown,
    )
}

/// What the MSRP comparison needs of a deck's linked product.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProductMsrp {
    /// The product's MSRP in cents; `None` when it has none (or an unparseable / non-positive
    /// one — no ratio can be taken over it).
    pub msrp_cents: Option<i64>,
}

/// One deck compared against its product's MSRP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Compared {
    /// Index into the deck slice the fold read.
    pub deck: usize,
    pub product_id: i32,
    pub value_cents: i64,
    pub msrp_cents: i64,
}

impl Compared {
    pub fn difference(&self) -> i64 {
        self.value_cents - self.msrp_cents
    }

    /// `value / msrp`, to four decimals (the MSRP is always positive here).
    pub fn ratio(&self) -> f64 {
        round4(self.value_cents as f64 / self.msrp_cents as f64)
    }
}

pub(super) fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

/// The value-vs-MSRP fold's outcome. Every deck lands in exactly one of `compared`,
/// `no_product`, `shared_product`, `no_msrp`, `unpriced`, judged in that order.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct ValueOutcome {
    pub compared: Vec<Compared>,
    pub above: u32,
    pub below: u32,
    pub at: u32,
    /// No linked product (`product_id` NULL, or the product row is gone).
    pub no_product: u32,
    /// A linked product that more than one deck of the population links (a multi-deck box or
    /// kit): its MSRP is the whole product's, not this one deck's, so it is never compared.
    pub shared_product: u32,
    /// A linked product with no MSRP.
    pub no_msrp: u32,
    /// A product with an MSRP, but the deck has no estimated value (none of its cards priced).
    pub unpriced: u32,
    /// The median `value / msrp` over `compared`; `None` when nothing is compared.
    pub median_ratio: Option<f64>,
}

impl ValueOutcome {
    /// The `limit` decks worth most **over** their MSRP (difference > 0), biggest first.
    pub fn top_above(&self, decks: &[precon_deck::Model], limit: usize) -> Vec<&Compared> {
        self.ranked(decks, limit, |c| c.difference() > 0, |a, b| b.cmp(&a))
    }

    /// The `limit` decks furthest **under** their MSRP (difference < 0), biggest gap first.
    pub fn top_below(&self, decks: &[precon_deck::Model], limit: usize) -> Vec<&Compared> {
        self.ranked(decks, limit, |c| c.difference() < 0, |a, b| a.cmp(&b))
    }

    fn ranked(
        &self,
        decks: &[precon_deck::Model],
        limit: usize,
        keep: impl Fn(&Compared) -> bool,
        by_difference: impl Fn(i64, i64) -> Ordering,
    ) -> Vec<&Compared> {
        let mut rows: Vec<&Compared> = self.compared.iter().filter(|c| keep(c)).collect();
        rows.sort_by(|a, b| {
            by_difference(a.difference(), b.difference()).then_with(|| {
                let (da, db) = (&decks[a.deck], &decks[b.deck]);
                da.name.cmp(&db.name).then_with(|| da.slug.cmp(&db.slug))
            })
        });
        rows.truncate(limit);
        rows
    }
}

/// Each deck's estimated value (`price_cents`) against its linked product's MSRP. A deck is
/// compared only when all three are known **and** the product is this deck's alone; otherwise
/// it is counted under the first thing missing — never compared as $0.
///
/// `precon_decks.product_id` is the first sealed product upstream lists that resolved, which
/// can be a multi-deck box or kit several decks share; one deck's value against the whole
/// box's MSRP compares two different things, so a product linked by more than one deck of the
/// population is not compared (`shared_product`). A product linked by one deck may still be a
/// premium / collector's SKU of it — the caveat the wire wording carries.
pub(super) fn value_vs_msrp(
    decks: &[precon_deck::Model],
    products: &HashMap<i32, ProductMsrp>,
) -> ValueOutcome {
    let mut links: HashMap<i32, u32> = HashMap::new();
    for id in decks.iter().filter_map(|d| d.product_id) {
        *links.entry(id).or_default() += 1;
    }
    let mut out = ValueOutcome::default();
    for (index, deck) in decks.iter().enumerate() {
        let Some((product_id, product)) = deck
            .product_id
            .and_then(|id| products.get(&id).map(|p| (id, p)))
        else {
            out.no_product += 1;
            continue;
        };
        if links.get(&product_id).copied().unwrap_or(0) > 1 {
            out.shared_product += 1;
            continue;
        }
        let Some(msrp_cents) = product.msrp_cents.filter(|&cents| cents > 0) else {
            out.no_msrp += 1;
            continue;
        };
        let Some(value_cents) = deck.price_cents else {
            out.unpriced += 1;
            continue;
        };
        let compared = Compared {
            deck: index,
            product_id,
            value_cents,
            msrp_cents,
        };
        match compared.difference().cmp(&0) {
            Ordering::Greater => out.above += 1,
            Ordering::Less => out.below += 1,
            Ordering::Equal => out.at += 1,
        }
        out.compared.push(compared);
    }
    let mut ratios: Vec<f64> = out
        .compared
        .iter()
        .map(|c| c.value_cents as f64 / c.msrp_cents as f64)
        .collect();
    ratios.sort_by(f64::total_cmp);
    let mid = ratios.len() / 2;
    out.median_ratio = match ratios.len() {
        0 => None,
        n if n % 2 == 1 => Some(round4(ratios[mid])),
        _ => Some(round4((ratios[mid - 1] + ratios[mid]) / 2.0)),
    };
    out
}

/// A stored MSRP string as cents (the market prices' decimal-string convention).
pub(super) fn msrp_cents(msrp: Option<&str>) -> Option<i64> {
    price_cents(msrp).and_then(|cents| i64::try_from(cents).ok())
}

// ---------- Per card ----------

/// One deck-proper precon row joined to its catalog card, as [`CardFold::add_deck`] reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CardRow {
    pub card_id: i32,
    pub quantity: i32,
    pub foil: bool,
    pub oracle_id: Option<String>,
    pub name: String,
    pub type_line: Option<String>,
    /// The stored faces, read only when `type_line` is NULL (the basic-land test's fallback).
    pub card_faces: Option<String>,
    pub price_usd: Option<String>,
    pub price_usd_foil: Option<String>,
}

#[derive(Debug, Default)]
struct IdentityTally {
    name: String,
    decks: u32,
    copies: i64,
    by_printing: HashMap<i32, i64>,
}

#[derive(Debug)]
struct PrintingTally {
    name: String,
    cents: i64,
    decks: Vec<i32>,
}

/// A card many precons run (basic lands excluded), folded by gameplay identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Staple {
    /// The printing shown for it: the one the decks run in the most copies, ties to the
    /// lowest id (`decks::representative`).
    pub card_id: i32,
    pub name: String,
    /// Distinct decks whose deck proper runs it (any printing, either finish).
    pub decks: u32,
    /// Copies across those decks.
    pub copies: i64,
}

/// A printing in one finish a precon ships, priced at that finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Valuable {
    pub card_id: i32,
    pub foil: bool,
    pub cents: i64,
    /// Every deck whose deck proper lists the printing in this finish.
    pub decks: Vec<i32>,
}

/// The per-card fold, fed one deck at a time.
#[derive(Debug, Default)]
pub(super) struct CardFold {
    identities: HashMap<String, IdentityTally>,
    printings: HashMap<(i32, bool), PrintingTally>,
    /// Decks with at least one deck-proper catalog card: the staples' share basis.
    decks_with_cards: u32,
}

impl CardFold {
    /// Fold one deck's deck-proper rows (every row of the deck, in one call — a deck added
    /// twice would count twice).
    pub fn add_deck(&mut self, deck_id: i32, rows: &[CardRow]) {
        if rows.is_empty() {
            return;
        }
        self.decks_with_cards += 1;
        let mut seen_identities: HashSet<String> = HashSet::new();
        let mut seen_printings: HashSet<(i32, bool)> = HashSet::new();
        for row in rows {
            let copies = i64::from(row.quantity.max(0));
            if !is_basic_land_printing(row.type_line.as_deref(), row.card_faces.as_deref()) {
                let key = identity_key(row.oracle_id.as_deref(), &row.name);
                let tally = self.identities.entry(key.clone()).or_default();
                if seen_identities.insert(key) {
                    tally.decks += 1;
                    if tally.name.is_empty() {
                        tally.name = row.name.clone();
                    }
                }
                tally.copies += copies;
                *tally.by_printing.entry(row.card_id).or_default() += copies;
            }
            let price = if row.foil {
                row.price_usd_foil.as_deref()
            } else {
                row.price_usd.as_deref()
            };
            if let Some(cents) = price_cents(price).and_then(|c| i64::try_from(c).ok()) {
                let tally = self
                    .printings
                    .entry((row.card_id, row.foil))
                    .or_insert_with(|| PrintingTally {
                        name: row.name.clone(),
                        cents,
                        decks: Vec::new(),
                    });
                if seen_printings.insert((row.card_id, row.foil)) {
                    tally.decks.push(deck_id);
                }
            }
        }
    }

    pub fn decks_with_cards(&self) -> u32 {
        self.decks_with_cards
    }

    /// The `limit` cards in the most decks (at least [`STAPLE_MIN_DECKS`]): most decks first,
    /// then name, then identity.
    pub fn top_staples(&self, limit: usize) -> Vec<Staple> {
        let mut rows: Vec<(&String, &IdentityTally)> = self
            .identities
            .iter()
            .filter(|(_, tally)| tally.decks >= STAPLE_MIN_DECKS)
            .collect();
        rows.sort_by(|(ka, a), (kb, b)| {
            b.decks
                .cmp(&a.decks)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| ka.cmp(kb))
        });
        rows.into_iter()
            .take(limit)
            .filter_map(|(_, tally)| {
                Some(Staple {
                    card_id: representative(tally.by_printing.iter().map(|(id, n)| (id, *n)))?,
                    name: tally.name.clone(),
                    decks: tally.decks,
                    copies: tally.copies,
                })
            })
            .collect()
    }

    /// The `limit` priciest printing-finishes: price first, then name, card id, regular
    /// before foil.
    pub fn top_valuable(&self, limit: usize) -> Vec<Valuable> {
        let mut rows: Vec<(&(i32, bool), &PrintingTally)> = self.printings.iter().collect();
        rows.sort_by(|(ka, a), (kb, b)| {
            b.cents
                .cmp(&a.cents)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| ka.cmp(kb))
        });
        rows.into_iter()
            .take(limit)
            .map(|(&(card_id, foil), tally)| Valuable {
                card_id,
                foil,
                cents: tally.cents,
                decks: tally.decks.clone(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn deck(
        id: i32,
        slug: &str,
        deck_type: &str,
        released: Option<&str>,
        colours: Option<&str>,
        product: Option<i32>,
        price: Option<i64>,
    ) -> precon_deck::Model {
        precon_deck::Model {
            id,
            game: "mtg".into(),
            slug: slug.into(),
            name: slug.into(),
            set_code: "tst".into(),
            deck_type: deck_type.into(),
            released_at: released.map(str::to_string),
            color_identity: colours.map(str::to_string),
            card_count: 100,
            sideboard_count: 0,
            face_card_id: None,
            product_id: product,
            price_cents: price,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn row(card_id: i32, oracle: Option<&str>, name: &str, type_line: &str) -> CardRow {
        CardRow {
            card_id,
            quantity: 1,
            foil: false,
            oracle_id: oracle.map(str::to_string),
            name: name.into(),
            type_line: Some(type_line.into()),
            card_faces: None,
            price_usd: None,
            price_usd_foil: None,
        }
    }

    #[test]
    fn release_years_read_iso_dates_and_unknown_is_none() {
        assert_eq!(release_year(Some("2024-06-20")), Some(2024));
        assert_eq!(release_year(Some("1999")), Some(1999));
        assert_eq!(release_year(None), None);
        assert_eq!(release_year(Some("")), None);
        assert_eq!(release_year(Some("20x4-01-01")), None);
        assert_eq!(release_year(Some("202406-20")), None);
    }

    #[test]
    fn years_bucket_by_type_with_the_undated_last_and_medians_over_priced_decks() {
        let decks = [
            deck(
                1,
                "a",
                "Commander Deck",
                Some("2024-01-01"),
                None,
                None,
                Some(1000),
            ),
            deck(
                2,
                "b",
                "Commander Deck",
                Some("2024-05-01"),
                None,
                None,
                Some(3000),
            ),
            deck(3, "c", "Jumpstart", Some("2024-05-01"), None, None, None),
            deck(
                4,
                "d",
                "Starter Deck",
                Some("2019-12-02"),
                None,
                None,
                Some(0),
            ),
            deck(5, "e", "Jumpstart", None, None, None, Some(500)),
            deck(6, "f", "Jumpstart", Some("garbage"), None, None, None),
        ];
        let rows = year_rows(&decks);
        let years: Vec<Option<i32>> = rows.iter().map(|r| r.year).collect();
        assert_eq!(years, [Some(2019), Some(2024), None]);
        assert_eq!(
            rows.iter().map(|r| r.decks).sum::<u32>(),
            6,
            "nothing dropped"
        );

        let y2024 = &rows[1];
        assert_eq!(y2024.decks, 3);
        assert_eq!(
            y2024.by_type,
            [
                ("Commander Deck".to_string(), 2),
                ("Jumpstart".to_string(), 1)
            ]
        );
        assert_eq!(y2024.priced, 2, "an unpriced deck is not a $0 deck");
        assert_eq!(
            y2024.median_cents,
            Some(2000),
            "even count: mean of the middle two"
        );

        // A priced-at-zero deck is priced (it has a value: $0.00).
        assert_eq!(rows[0].priced, 1);
        assert_eq!(rows[0].median_cents, Some(0));

        let undated = &rows[2];
        assert_eq!(undated.decks, 2);
        assert_eq!(undated.priced, 1);
        assert_eq!(undated.median_cents, Some(500));
    }

    #[test]
    fn deck_type_counts_lead_with_the_biggest_ties_alphabetical() {
        let counts = deck_counts(["Jumpstart", "Commander Deck", "Jumpstart", "Box Set"]);
        assert_eq!(
            counts,
            [
                ("Jumpstart".to_string(), 2),
                ("Box Set".to_string(), 1),
                ("Commander Deck".to_string(), 1)
            ]
        );
    }

    #[test]
    fn colour_identities_cover_all_32_in_order_with_unknown_apart() {
        let (counts, unknown) = colour_counts([
            Some("WU"),
            Some("UW"),
            Some(""),
            Some("WUBRG"),
            None,
            Some("X"),
            Some("g"),
        ]);
        assert_eq!(counts.len(), 32, "every identity, zero counts included");
        assert_eq!(unknown, 2, "no identity, and an unreadable one");
        let total: u32 = counts.iter().map(|(_, n)| n).sum();
        assert_eq!(total + unknown, 7);

        let letters: Vec<String> = counts
            .iter()
            .map(|(m, _)| mask_letters(*m).concat())
            .collect();
        assert_eq!(&letters[..7], ["", "W", "U", "B", "R", "G", "WU"]);
        assert_eq!(letters[7], "WB");
        assert_eq!(letters[31], "WUBRG");
        let count_of = |s: &str| counts[letters.iter().position(|l| l == s).unwrap()].1;
        assert_eq!(count_of("WU"), 2, "letter order doesn't matter");
        assert_eq!(count_of(""), 1, "colourless is an identity, not unknown");
        assert_eq!(count_of("G"), 1);
        assert_eq!(count_of("WUBRG"), 1);
        assert_eq!(count_of("R"), 0);
    }

    #[test]
    fn value_vs_msrp_counts_every_unknown_and_never_compares_a_zero_it_lacks() {
        let priced = |id: i32, slug: &str, product: Option<i32>, price: Option<i64>| {
            deck(id, slug, "Commander Deck", None, None, product, price)
        };
        let decks = [
            priced(1, "above", Some(10), Some(6000)),
            priced(2, "below", Some(11), Some(2000)),
            priced(3, "at", Some(12), Some(4000)),
            priced(4, "no-product", None, Some(9000)),
            priced(5, "gone-product", Some(99), Some(9000)),
            priced(6, "no-msrp", Some(13), Some(9000)),
            priced(7, "unpriced", Some(14), None),
            priced(8, "worthless", Some(15), Some(0)),
            priced(9, "above-2", Some(16), Some(5000)),
            // Two decks of one box: the box's MSRP is neither deck's.
            priced(10, "box-a", Some(17), Some(9000)),
            priced(11, "box-b", Some(17), Some(100)),
            // A shared product with no MSRP is still shared (judged first).
            priced(12, "kit-a", Some(13), Some(100)),
        ];
        let msrp = |cents: Option<i64>| ProductMsrp { msrp_cents: cents };
        let products = HashMap::from([
            (10, msrp(Some(4000))),
            (11, msrp(Some(4000))),
            (12, msrp(Some(4000))),
            (13, msrp(None)),
            (14, msrp(Some(4000))),
            (15, msrp(Some(4000))),
            (16, msrp(Some(4000))),
            (17, msrp(Some(4000))),
        ]);
        let out = value_vs_msrp(&decks, &products);
        assert_eq!(out.compared.len(), 5);
        assert_eq!((out.above, out.below, out.at), (2, 2, 1));
        assert_eq!(
            out.no_product, 2,
            "no link, and a link to a vanished product"
        );
        assert_eq!(
            out.shared_product, 4,
            "both box decks, and both decks of the MSRP-less kit"
        );
        assert_eq!(out.no_msrp, 0);
        assert_eq!(out.unpriced, 1, "a NULL value is unknown, never $0");
        assert_eq!(
            out.compared.len() as u32
                + out.no_product
                + out.shared_product
                + out.no_msrp
                + out.unpriced,
            decks.len() as u32,
            "every deck in exactly one bucket"
        );
        assert!(
            out.compared.iter().all(|c| c.product_id != 17),
            "neither deck sharing a product is compared"
        );
        // Ratios 1.5, 0.5, 1.0, 0.0, 1.25 → median 1.0.
        assert_eq!(out.median_ratio, Some(1.0));

        let above: Vec<&str> = out
            .top_above(&decks, 10)
            .iter()
            .map(|c| decks[c.deck].slug.as_str())
            .collect();
        assert_eq!(above, ["above", "above-2"]);
        let below: Vec<&str> = out
            .top_below(&decks, 10)
            .iter()
            .map(|c| decks[c.deck].slug.as_str())
            .collect();
        assert_eq!(below, ["worthless", "below"], "biggest gap first");
        assert_eq!(out.top_above(&decks, 1).len(), 1);
        assert_eq!(out.compared[0].ratio(), 1.5);
        assert_eq!(out.compared[0].difference(), 2000);
    }

    #[test]
    fn a_product_only_one_deck_links_is_compared_and_no_msrp_follows_shared() {
        let decks = [
            deck(1, "solo", "X", None, None, Some(1), Some(5000)),
            deck(2, "bare", "X", None, None, Some(2), Some(5000)),
        ];
        let products = HashMap::from([
            (
                1,
                ProductMsrp {
                    msrp_cents: Some(1000),
                },
            ),
            (2, ProductMsrp { msrp_cents: None }),
        ]);
        let out = value_vs_msrp(&decks, &products);
        assert_eq!(out.compared.len(), 1);
        assert_eq!((out.shared_product, out.no_msrp), (0, 1));
    }

    #[test]
    fn value_ties_break_by_name_then_slug() {
        let decks = [
            deck(1, "b", "X", None, None, Some(1), Some(5000)),
            deck(2, "a", "X", None, None, Some(2), Some(5000)),
        ];
        let products = HashMap::from([
            (
                1,
                ProductMsrp {
                    msrp_cents: Some(1000),
                },
            ),
            (
                2,
                ProductMsrp {
                    msrp_cents: Some(1000),
                },
            ),
        ]);
        let out = value_vs_msrp(&decks, &products);
        let above: Vec<&str> = out
            .top_above(&decks, 10)
            .iter()
            .map(|c| decks[c.deck].slug.as_str())
            .collect();
        assert_eq!(above, ["a", "b"]);
        assert_eq!(value_vs_msrp(&[], &products).median_ratio, None);
    }

    #[test]
    fn msrp_strings_parse_to_cents() {
        assert_eq!(msrp_cents(Some("44.99")), Some(4499));
        assert_eq!(msrp_cents(Some("")), None);
        assert_eq!(msrp_cents(None), None);
    }

    #[test]
    fn staples_fold_by_card_count_decks_not_copies_and_skip_basics() {
        let mut fold = CardFold::default();
        let sol = |id: i32, foil: bool, qty: i32| CardRow {
            quantity: qty,
            foil,
            ..row(id, Some("sol"), "Sol Ring", "Artifact")
        };
        let forest = |id: i32| CardRow {
            quantity: 30,
            ..row(id, Some("forest"), "Forest", "Basic Land — Forest")
        };
        let snow = |id: i32| {
            row(
                id,
                Some("snow"),
                "Snow-Covered Island",
                "Basic Snow Land — Island",
            )
        };
        // Deck 1 runs two printings of Sol Ring, one of them in both finishes: one deck.
        fold.add_deck(
            1,
            &[
                sol(10, false, 1),
                sol(10, true, 1),
                sol(11, false, 1),
                forest(50),
                snow(51),
            ],
        );
        fold.add_deck(
            2,
            &[
                sol(11, false, 2),
                forest(50),
                row(20, None, "Arcane Signet", "Artifact"),
            ],
        );
        fold.add_deck(
            3,
            &[
                forest(50),
                row(21, None, "Arcane Signet", "Artifact"),
                snow(51),
            ],
        );
        fold.add_deck(4, &[row(30, Some("lone"), "Lone Card", "Creature")]);
        fold.add_deck(5, &[]);

        assert_eq!(fold.decks_with_cards(), 4, "an empty deck is no basis");
        let staples = fold.top_staples(10);
        let names: Vec<(&str, u32)> = staples.iter().map(|s| (s.name.as_str(), s.decks)).collect();
        // Basics (snow included) never list; a one-deck card is no staple; deck count ties
        // break by name.
        assert_eq!(names, [("Arcane Signet", 2), ("Sol Ring", 2)]);
        let sol_ring = &staples[1];
        assert_eq!(sol_ring.copies, 5);
        assert_eq!(
            sol_ring.card_id, 11,
            "the printing run in the most copies (3 vs 2)"
        );
        // Name-keyed identities fold by name across printings.
        assert_eq!(staples[0].card_id, 20, "a tie goes to the lowest id");
        assert_eq!(fold.top_staples(1).len(), 1);
    }

    #[test]
    fn a_reversible_printing_reads_basic_off_its_first_face() {
        let mut fold = CardFold::default();
        let reversible = CardRow {
            type_line: None,
            card_faces: Some(r#"[{"name":"Plains","type_line":"Basic Land — Plains"}]"#.into()),
            ..row(1, Some("plains"), "Plains // Plains", "")
        };
        fold.add_deck(1, std::slice::from_ref(&reversible));
        fold.add_deck(2, std::slice::from_ref(&reversible));
        assert!(fold.top_staples(10).is_empty());
    }

    #[test]
    fn valuable_printings_price_the_row_finish_and_list_each_deck_once() {
        let mut fold = CardFold::default();
        let priced =
            |id: i32, foil: bool, name: &str, usd: Option<&str>, usd_foil: Option<&str>| CardRow {
                foil,
                price_usd: usd.map(str::to_string),
                price_usd_foil: usd_foil.map(str::to_string),
                ..row(id, None, name, "Artifact")
            };
        fold.add_deck(
            1,
            &[
                priced(1, false, "Cheap", Some("1.00"), Some("90.00")),
                priced(2, true, "Shiny", Some("1.00"), Some("50.00")),
                // A foil row of a card with no foil price values nothing.
                priced(3, true, "Unpriced Foil", Some("80.00"), None),
                priced(4, false, "Also Fifty", Some("50.00"), None),
            ],
        );
        fold.add_deck(2, &[priced(2, true, "Shiny", Some("1.00"), Some("50.00"))]);
        let top = fold.top_valuable(10);
        let got: Vec<(i32, bool, i64, Vec<i32>)> = top
            .iter()
            .map(|v| (v.card_id, v.foil, v.cents, v.decks.clone()))
            .collect();
        assert_eq!(
            got,
            [
                (4, false, 5000, vec![1]),
                (2, true, 5000, vec![1, 2]),
                (1, false, 100, vec![1]),
            ],
            "the row's finish is its price; ties by name"
        );
        assert_eq!(fold.top_valuable(1).len(), 1);
    }

    #[test]
    fn a_staple_row_is_folded_whatever_the_board_was() {
        // The fold never sees boards — the loader hands it the deck proper only — so a card
        // on both the command zone and the main board of one deck is still one deck.
        let mut fold = CardFold::default();
        let commander = row(1, Some("cmd"), "Commander", "Legendary Creature");
        fold.add_deck(1, &[commander.clone(), commander.clone()]);
        fold.add_deck(2, &[commander]);
        assert_eq!(fold.top_staples(5)[0].decks, 2);
    }
}
