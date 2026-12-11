//! The precon ranking's pure pieces (issue #762, part 2): the decklists folded by gameplay
//! identity ([`build_catalog`]), a collection's supply laid over them ([`held_by_identity`]),
//! one precon's standing against it ([`standing`]), the ranking share and the two orders —
//! no I/O, so every rule is unit-tested here rather than through a database.
//!
//! The rules are the needed list's (`handlers::decks::needed`), restated over a whole catalog
//! of decklists at once, so a precon's row in the ranking and its missing-card list (which
//! *is* the needed fold, run with the precon as the demand) always agree:
//!
//! * **Identity** is `identity_key` — the oracle id, else the name — over any printing, the
//!   regular and foil rows of a card combined (a precon row is a single finish; it is folded
//!   by card before anything is compared).
//! * **Owned** is copies, capped per identity: `min(held, wanted)` — ten Forests held cover
//!   the precon's ten, never its other ninety cards.
//! * **Missing cost** is each missing copy at the identity's cheapest printing catalog-wide,
//!   else (no oracle id, or none of its printings priced catalog-wide) the cheapest of the
//!   printings the list itself runs — the needed list's `cheapest_usd` rule. A missing card
//!   with no price either way is **counted** (`missing_unpriced`), never valued at $0.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::handlers::decks::{identity_key, is_basic_land_type_line};
use crate::handlers::shared::valuation::cheapest_single_cents;
use crate::scryfall::model::StoredFace;

use super::BuildableSort;

/// One gameplay identity some precon runs. Only what is the same whichever precons were
/// folded beside it — so a precon's standing never depends on the rest of the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Identity {
    /// The cheapest single (cents) of any non-folded printing anywhere in the catalog, by
    /// oracle id — `None` for a name-keyed identity or one no printing of which is priced.
    pub cheapest_cents: Option<i64>,
}

/// One identity a precon runs: how many copies (every row of it in the deck proper — any
/// printing, both finishes), the cheapest single among the printings those rows name, and
/// whether it is a basic land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Line {
    pub identity: u32,
    pub wanted: i64,
    pub local_cheapest_cents: Option<i64>,
    /// Whether any of **this precon's own** rows of the identity is a basic land
    /// (`decks::is_basic_land_type_line` — the deck analysis's own test — on the row's
    /// [`CatalogRow::type_line`], else its first face's). Decided per line, never per
    /// identity across the catalog: the ranking folds every precon at once and the detail
    /// folds one, and a flag another precon's printing could set would make the two
    /// disagree about the same list (a reversible printing stores no top-level type line).
    pub basic: bool,
}

/// Every precon of a game folded by identity: what [`standing`] reads.
#[derive(Debug, Default)]
pub(super) struct PreconCatalog {
    pub identities: Vec<Identity>,
    /// `identity_key` -> index into `identities`.
    pub index: HashMap<String, u32>,
    /// Precon slug -> its lines (one per identity). A precon none of whose deck-proper rows
    /// joins a catalog card is absent.
    pub precons: HashMap<String, Vec<Line>>,
}

/// One deck-proper precon row joined to its catalog card, as [`build_catalog`] reads it.
pub(super) struct CatalogRow {
    pub precon_id: i32,
    pub quantity: i32,
    pub oracle_id: Option<String>,
    pub name: String,
    pub type_line: Option<String>,
    /// The card's stored faces (`cards.card_faces` JSON), read only when `type_line` is
    /// NULL — a `reversible_card` printing keeps its type line per face, and the basic-land
    /// test then reads the first face's, as deck analysis's `CardFacts::from` does. A reader
    /// may leave it `None` whenever `type_line` is set.
    pub card_faces: Option<String>,
    pub price_usd: Option<String>,
    pub price_usd_foil: Option<String>,
}

impl CatalogRow {
    /// Whether this row's printing is a basic land: the top-level type line, else the first
    /// stored face's (an unparseable faces column reads as no line — not basic).
    fn is_basic_land(&self) -> bool {
        if self.type_line.is_some() {
            return is_basic_land_type_line(self.type_line.as_deref());
        }
        let faces: Vec<StoredFace> = self
            .card_faces
            .as_deref()
            .and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default();
        is_basic_land_type_line(faces.first().and_then(|f| f.type_line.as_deref()))
    }
}

/// Fold deck-proper precon rows into a [`PreconCatalog`]. `slugs` names each precon id (a row
/// whose precon is not named is skipped); `cheapest_by_oracle` is the shared cheapest-printing
/// lookup (`handlers::shared::load_cheapest_by_oracle`) over the rows' oracle ids.
pub(super) fn build_catalog(
    rows: impl IntoIterator<Item = CatalogRow>,
    slugs: &HashMap<i32, String>,
    cheapest_by_oracle: &HashMap<String, i128>,
) -> PreconCatalog {
    let mut catalog = PreconCatalog::default();
    // (precon id, identity) -> its line, `identity` filled in when the map is drained.
    let mut lines: HashMap<(i32, u32), Line> = HashMap::new();
    for row in rows {
        if !slugs.contains_key(&row.precon_id) {
            continue;
        }
        let key = identity_key(row.oracle_id.as_deref(), &row.name);
        let identity = match catalog.index.get(&key) {
            Some(&index) => index,
            None => {
                let index = catalog.identities.len() as u32;
                let cheapest_cents = row
                    .oracle_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .and_then(|id| cheapest_by_oracle.get(id))
                    .and_then(|&cents| i64::try_from(cents).ok());
                catalog.identities.push(Identity { cheapest_cents });
                catalog.index.insert(key, index);
                index
            }
        };
        let local = cheapest_single_cents(row.price_usd.as_deref(), row.price_usd_foil.as_deref())
            .and_then(|cents| i64::try_from(cents).ok());
        let line = lines.entry((row.precon_id, identity)).or_insert(Line {
            identity,
            wanted: 0,
            local_cheapest_cents: None,
            basic: false,
        });
        line.wanted += i64::from(row.quantity);
        line.local_cheapest_cents = match (line.local_cheapest_cents, local) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        line.basic |= row.is_basic_land();
    }
    for ((precon_id, _), line) in lines {
        let Some(slug) = slugs.get(&precon_id) else {
            continue;
        };
        catalog.precons.entry(slug.clone()).or_default().push(line);
    }
    // A stable line order, so a fold over them is deterministic however the map iterated.
    for lines in catalog.precons.values_mut() {
        lines.sort_by_key(|line| line.identity);
    }
    catalog
}

/// The collection's copies of each catalog identity (regular + foil, any printing), indexed
/// like `catalog.identities`. `by_identity` is the needed fold's own supply
/// (`decks::collection_supply`), keyed by the same `identity_key`; held identities no precon
/// runs are simply not looked at.
pub(super) fn held_by_identity(
    catalog: &PreconCatalog,
    by_identity: &HashMap<String, i64>,
) -> Vec<i64> {
    let mut held = vec![0; catalog.identities.len()];
    for (key, copies) in by_identity {
        if let Some(&index) = catalog.index.get(key) {
            held[index as usize] = *copies;
        }
    }
    held
}

/// One precon measured against a collection. All counts are **copies** of the deck proper.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Standing {
    /// Copies the list runs (catalog cards only).
    pub total: i64,
    /// Copies covered: per identity `min(held, wanted)`.
    pub owned: i64,
    /// Identities with a shortfall (the missing list's length).
    pub missing_cards: i64,
    /// `total` and `owned` over the identities that are not basic lands.
    pub nonbasic_total: i64,
    pub nonbasic_owned: i64,
    /// The missing copies at their cheapest printing, over the missing identities that have
    /// a price; `None` when none does (including when nothing is missing).
    pub missing_cents: Option<i128>,
    /// Missing identities with no price at all — while non-zero, `missing_cents` is a floor.
    pub missing_unpriced: i64,
}

impl Standing {
    /// Copies still to get.
    pub fn missing(&self) -> i64 {
        self.total - self.owned
    }

    /// The copies of non-basic cards still to get.
    pub fn nonbasic_missing(&self) -> i64 {
        self.nonbasic_total - self.nonbasic_owned
    }

    /// The `(owned, total)` the ranking share is taken over: the non-basic cards, or every
    /// card for a list that runs nothing but basic lands.
    pub fn share_basis(&self) -> (i64, i64) {
        if self.nonbasic_total > 0 {
            (self.nonbasic_owned, self.nonbasic_total)
        } else {
            (self.owned, self.total)
        }
    }

    /// The share as the wire carries it: `owned / total` of [`Self::share_basis`], rounded to
    /// four decimals (`0` for an empty basis). The orders compare the exact fraction.
    pub fn share(&self) -> f64 {
        let (owned, total) = self.share_basis();
        if total <= 0 {
            return 0.0;
        }
        (owned as f64 / total as f64 * 10_000.0).round() / 10_000.0
    }
}

/// `lines`' standing against `held` (indexed like `identities`).
pub(super) fn standing(lines: &[Line], identities: &[Identity], held: &[i64]) -> Standing {
    let mut out = Standing::default();
    for line in lines {
        let index = line.identity as usize;
        let (Some(identity), Some(&have)) = (identities.get(index), held.get(index)) else {
            continue;
        };
        let covered = have.clamp(0, line.wanted.max(0));
        out.total += line.wanted;
        out.owned += covered;
        if !line.basic {
            out.nonbasic_total += line.wanted;
            out.nonbasic_owned += covered;
        }
        let missing = line.wanted - covered;
        if missing <= 0 {
            continue;
        }
        out.missing_cards += 1;
        match identity.cheapest_cents.or(line.local_cheapest_cents) {
            Some(unit) => {
                out.missing_cents =
                    Some(out.missing_cents.unwrap_or(0) + i128::from(unit) * i128::from(missing));
            }
            None => out.missing_unpriced += 1,
        }
    }
    out
}

/// A ranked row's sort keys: the standing plus the name and slug that break final ties.
pub(super) struct RankKey<'a> {
    pub name: &'a str,
    pub slug: &'a str,
    pub standing: &'a Standing,
}

/// The ranking's order under `sort`:
///
/// * **`share`** — the [`Standing::share_basis`] fraction, highest first (compared exactly, by
///   cross-multiplying), then the fewest missing copies, then name and slug.
/// * **`cost`** ("cheapest to finish") — first the lists with nothing missing, then those
///   whose missing cards are all priced, cheapest first, then those whose cost is only a
///   floor (an unpriced missing card): by that floor and then the fewest unpriced cards, and
///   after every list with a floor at all, the lists none of whose missing cards is priced
///   (no floor), by the fewest unpriced cards; ties by share (as above), then name and slug.
///   A list with an unpriced missing card never ranks as cheap on the strength of the price
///   it doesn't have — and a list with no price at all is no $0 floor.
pub(super) fn order(a: &RankKey<'_>, b: &RankKey<'_>, sort: BuildableSort) -> Ordering {
    let by_share = |a: &Standing, b: &Standing| {
        let (a_owned, a_total) = a.share_basis();
        let (b_owned, b_total) = b.share_basis();
        // a_owned / a_total vs b_owned / b_total, highest first; an empty basis reads as 0.
        let lhs = i128::from(b_owned) * i128::from(a_total.max(1));
        let rhs = i128::from(a_owned) * i128::from(b_total.max(1));
        lhs.cmp(&rhs).then_with(|| a.missing().cmp(&b.missing()))
    };
    let (sa, sb) = (a.standing, b.standing);
    let primary = match sort {
        BuildableSort::Share => by_share(sa, sb),
        BuildableSort::Cost => {
            let tier = |s: &Standing| match (s.missing(), s.missing_unpriced) {
                (0, _) => 0,
                (_, 0) => 1,
                _ => 2,
            };
            // Within a tier: a known cost (or floor) ascending, and no cost at all after every
            // known one — only tier 2 can hold a `None` beside a `Some` (tier 0 is always
            // `None`, tier 1 always `Some`), so this changes nothing for the other two.
            let floor = |s: &Standing| match s.missing_cents {
                Some(cents) => (false, cents),
                None => (true, 0),
            };
            tier(sa)
                .cmp(&tier(sb))
                .then_with(|| floor(sa).cmp(&floor(sb)))
                .then_with(|| sa.missing_unpriced.cmp(&sb.missing_unpriced))
                .then_with(|| by_share(sa, sb))
        }
    };
    primary
        .then_with(|| a.name.cmp(b.name))
        .then_with(|| a.slug.cmp(b.slug))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        precon_id: i32,
        quantity: i32,
        oracle: Option<&str>,
        name: &str,
        type_line: &str,
        usd: Option<&str>,
        usd_foil: Option<&str>,
    ) -> CatalogRow {
        CatalogRow {
            precon_id,
            quantity,
            oracle_id: oracle.map(str::to_string),
            name: name.to_string(),
            type_line: Some(type_line.to_string()),
            card_faces: None,
            price_usd: usd.map(str::to_string),
            price_usd_foil: usd_foil.map(str::to_string),
        }
    }

    fn slugs() -> HashMap<i32, String> {
        HashMap::from([(1, "alpha".to_string()), (2, "beta".to_string())])
    }

    /// Precon 1: Sol Ring ×1 (two rows — a regular and a foil printing), 10 Forests (two
    /// printings), one Odd Card with no oracle id and no price. Precon 2: Sol Ring ×1.
    fn catalog() -> PreconCatalog {
        let rows = vec![
            row(
                1,
                1,
                Some("sol"),
                "Sol Ring",
                "Artifact",
                Some("1.50"),
                None,
            ),
            row(
                1,
                1,
                Some("sol"),
                "Sol Ring",
                "Artifact",
                None,
                Some("4.00"),
            ),
            row(
                1,
                6,
                Some("forest"),
                "Forest",
                "Basic Land — Forest",
                Some("0.10"),
                None,
            ),
            row(
                1,
                4,
                Some("forest"),
                "Forest",
                "Basic Land — Forest",
                Some("0.20"),
                None,
            ),
            row(1, 1, None, "Odd Card", "Creature — Elf", None, None),
            row(
                2,
                1,
                Some("sol"),
                "Sol Ring",
                "Artifact",
                Some("2.00"),
                None,
            ),
            // An unnamed precon's rows are skipped.
            row(
                9,
                4,
                Some("sol"),
                "Sol Ring",
                "Artifact",
                Some("2.00"),
                None,
            ),
        ];
        let cheapest = HashMap::from([("sol".to_string(), 99_i128)]);
        build_catalog(rows, &slugs(), &cheapest)
    }

    fn held(catalog: &PreconCatalog, pairs: &[(&str, i64)]) -> Vec<i64> {
        let by_identity: HashMap<String, i64> = pairs
            .iter()
            .map(|(key, copies)| ((*key).to_string(), *copies))
            .collect();
        held_by_identity(catalog, &by_identity)
    }

    #[test]
    fn the_catalog_folds_rows_by_identity_across_printings_and_finishes() {
        let catalog = catalog();
        assert_eq!(catalog.identities.len(), 3);
        assert_eq!(catalog.precons.len(), 2, "precon 9 has no slug");
        let alpha = &catalog.precons["alpha"];
        assert_eq!(alpha.len(), 3, "one line per identity");
        let line = |key: &str| {
            let index = catalog.index[key];
            alpha.iter().find(|l| l.identity == index).cloned()
        };
        // The regular and the foil Sol Ring rows are one line of 2, the cheaper finish local.
        assert_eq!(
            line("o:sol").map(|l| (l.wanted, l.local_cheapest_cents)),
            Some((2, Some(150)))
        );
        assert_eq!(
            line("o:forest").map(|l| (l.wanted, l.local_cheapest_cents)),
            Some((10, Some(10)))
        );
        assert_eq!(
            line("n:Odd Card").map(|l| (l.wanted, l.local_cheapest_cents)),
            Some((1, None))
        );
        assert_eq!(line("o:forest").map(|l| l.basic), Some(true));
        assert_eq!(line("o:sol").map(|l| l.basic), Some(false));
        let forest = &catalog.identities[catalog.index["o:forest"] as usize];
        assert_eq!(forest.cheapest_cents, None, "absent from the oracle lookup");
        let sol = &catalog.identities[catalog.index["o:sol"] as usize];
        assert_eq!(sol.cheapest_cents, Some(99));
    }

    #[test]
    fn basic_is_decided_by_each_precons_own_rows_never_another_precons() {
        // The same identity in three precons: alpha runs a normal basic printing, beta a
        // reversible one whose top-level type line is NULL and whose faces say "Basic Land",
        // and gamma one whose faces can't be read (so: not basic). Each line is judged by
        // its own rows, so folding them together or one at a time answers the same.
        let faces = r#"[{"name":"Forest","type_line":"Basic Land — Forest"},{"name":"Forest","type_line":"Basic Land — Forest"}]"#;
        let faced = |precon_id: i32, faces: &str| CatalogRow {
            type_line: None,
            card_faces: Some(faces.to_string()),
            ..row(
                precon_id,
                1,
                Some("forest"),
                "Forest // Forest",
                "",
                None,
                None,
            )
        };
        let rows = || {
            vec![
                row(
                    1,
                    5,
                    Some("forest"),
                    "Forest",
                    "Basic Land — Forest",
                    None,
                    None,
                ),
                faced(2, faces),
                faced(3, "not json"),
            ]
        };
        let slugs = HashMap::from([
            (1, "alpha".to_string()),
            (2, "beta".to_string()),
            (3, "gamma".to_string()),
        ]);
        let all = build_catalog(rows(), &slugs, &HashMap::new());
        for (id, slug, basic) in [(1, "alpha", true), (2, "beta", true), (3, "gamma", false)] {
            assert_eq!(all.precons[slug][0].basic, basic, "{slug}");
            let alone = build_catalog(
                rows().into_iter().filter(|r| r.precon_id == id),
                &slugs,
                &HashMap::new(),
            );
            let held = held(&alone, &[]);
            assert_eq!(
                standing(&alone.precons[slug], &alone.identities, &held),
                standing(
                    &all.precons[slug],
                    &all.identities,
                    &held_by_identity(&all, &HashMap::new())
                ),
                "{slug}: folded alone it is the ranking's standing"
            );
        }
    }

    #[test]
    fn owned_is_capped_per_identity_and_basics_are_split_out() {
        let catalog = catalog();
        // 3 Forests and 5 Sol Rings held: the Sol Rings cover 2, never the Forests' gap.
        let held = held(
            &catalog,
            &[("o:forest", 3), ("o:sol", 5), ("o:elsewhere", 9)],
        );
        let s = standing(&catalog.precons["alpha"], &catalog.identities, &held);
        assert_eq!((s.total, s.owned, s.missing()), (13, 5, 8));
        assert_eq!(
            (s.nonbasic_total, s.nonbasic_owned, s.nonbasic_missing()),
            (3, 2, 1)
        );
        assert_eq!(s.missing_cards, 2, "the Forests and the Odd Card");
        // 7 Forests at their own cheapest printing ($0.10, no oracle-wide price), and the Odd
        // Card counted unpriced — never $0.
        assert_eq!(s.missing_cents, Some(70));
        assert_eq!(s.missing_unpriced, 1);
        assert_eq!(s.share_basis(), (2, 3));
        assert_eq!(s.share(), 0.6667);
    }

    #[test]
    fn the_catalog_wide_cheapest_printing_prices_a_missing_card_and_unpriced_is_none() {
        let catalog = catalog();
        let s = standing(
            &catalog.precons["beta"],
            &catalog.identities,
            &held(&catalog, &[]),
        );
        // The oracle-wide floor ($0.99) wins over the list's own $2.00 printing.
        assert_eq!(
            (s.missing(), s.missing_cents, s.missing_unpriced),
            (1, Some(99), 0)
        );
        // Complete: nothing missing reads as no cost, never "0.00".
        let s = standing(
            &catalog.precons["beta"],
            &catalog.identities,
            &held(&catalog, &[("o:sol", 1)]),
        );
        assert_eq!(
            (s.missing(), s.missing_cents, s.missing_cards),
            (0, None, 0)
        );
        assert_eq!(s.share(), 1.0);
    }

    #[test]
    fn a_basics_only_list_takes_its_share_over_every_card() {
        let rows = vec![row(
            1,
            20,
            Some("forest"),
            "Forest",
            "Basic Land — Forest",
            None,
            None,
        )];
        let catalog = build_catalog(rows, &slugs(), &HashMap::new());
        let s = standing(
            &catalog.precons["alpha"],
            &catalog.identities,
            &held(&catalog, &[("o:forest", 5)]),
        );
        assert_eq!(s.share_basis(), (5, 20));
        assert_eq!(s.share(), 0.25);
        assert_eq!(Standing::default().share(), 0.0);
    }

    fn standing_of(total: i64, owned: i64, cents: Option<i128>, unpriced: i64) -> Standing {
        let missing = total - owned;
        Standing {
            total,
            owned,
            missing_cards: missing.min(1),
            nonbasic_total: total,
            nonbasic_owned: owned,
            missing_cents: if missing > 0 { cents } else { None },
            missing_unpriced: unpriced,
        }
    }

    fn ranked(entries: &[(&'static str, Standing)], sort: BuildableSort) -> Vec<&'static str> {
        let mut keys: Vec<RankKey<'_>> = entries
            .iter()
            .map(|(name, standing)| RankKey {
                name,
                slug: name,
                standing,
            })
            .collect();
        keys.sort_by(|a, b| order(a, b, sort));
        keys.into_iter()
            .map(|k| {
                entries
                    .iter()
                    .find(|(name, _)| *name == k.name)
                    .map_or("", |(name, _)| *name)
            })
            .collect()
    }

    #[test]
    fn share_orders_by_the_exact_fraction_then_fewest_missing_then_name() {
        let entries = [
            ("half-big", standing_of(100, 50, Some(500), 0)),
            ("half-small", standing_of(10, 5, Some(100), 0)),
            ("most", standing_of(3, 2, Some(100), 0)),
            ("b-done", standing_of(4, 4, None, 0)),
            ("a-done", standing_of(4, 4, None, 0)),
        ];
        assert_eq!(
            ranked(&entries, BuildableSort::Share),
            ["a-done", "b-done", "most", "half-small", "half-big"]
        );
    }

    #[test]
    fn cost_puts_complete_lists_first_and_floors_after_every_known_total() {
        let entries = [
            ("floor-cheap", standing_of(10, 1, Some(1), 2)),
            ("known-dear", standing_of(10, 9, Some(5_000), 0)),
            ("known-cheap", standing_of(10, 1, Some(300), 0)),
            ("floor-none", standing_of(10, 9, None, 1)),
            ("done", standing_of(10, 10, None, 0)),
        ];
        assert_eq!(
            ranked(&entries, BuildableSort::Cost),
            [
                "done",
                "known-cheap",
                "known-dear",
                "floor-cheap",
                "floor-none"
            ]
        );
    }

    #[test]
    fn cost_never_reads_a_list_with_no_price_as_a_zero_floor() {
        // 40 missing, none priced: no floor at all, so it follows the $1 floor (one priced
        // card, one unpriced) rather than leading it as "$0". Among lists with no price, the
        // fewer unpriced cards first.
        let entries = [
            ("nothing-priced-40", standing_of(100, 60, None, 40)),
            ("nothing-priced-2", standing_of(100, 98, None, 2)),
            ("floor-1-dollar", standing_of(100, 98, Some(100), 1)),
            ("floor-2-dollar", standing_of(100, 98, Some(200), 1)),
            ("floor-1-dollar-more", standing_of(100, 97, Some(100), 2)),
            ("known-5-dollar", standing_of(100, 99, Some(500), 0)),
            ("complete", standing_of(100, 100, None, 0)),
        ];
        assert_eq!(
            ranked(&entries, BuildableSort::Cost),
            [
                "complete",
                "known-5-dollar",
                "floor-1-dollar",
                "floor-1-dollar-more",
                "floor-2-dollar",
                "nothing-priced-2",
                "nothing-priced-40",
            ]
        );
    }
}
