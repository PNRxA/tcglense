//! The colour pie's curated tag list and its pure fold: for each curated function (oracle)
//! tag the catalog has, how many distinct counted non-land cards carry it per colour bucket,
//! beside each bucket's total. Joined on `oracle_id` in Rust against the [`Fold`]'s cards
//! (the mapping rows are read per tag, on `card_oracle_tags`' `(game, tag_slug, oracle_id)`
//! index), so the colour pie counts exactly the cards the timeline does.

use std::collections::HashSet;

use super::dto::{AlmanacColorCounts, AlmanacPieTag};
use super::fold::{CardKey, Fold};

/// The curated functions, in wire order. Each entry lists the Scryfall Tagger slugs it may be
/// stored under, preferred first — the first one the catalog has is used (so a renamed tag or
/// the offline seed's spelling still lands), and an entry with none is reported missing under
/// its first slug. Rows are hierarchy-expanded at ingest, so a parent (`removal`) counts its
/// children's cards (`spot-removal`, `board-wipe` …).
pub(super) const CURATED: &[&[&str]] = &[
    &["ramp"],
    &["mana-rock"],
    &["mana-dork"],
    &["removal"],
    &["spot-removal"],
    &["board-wipe", "sweeper"],
    &["counterspell"],
    &["draw", "card-draw"],
    &["card-advantage"],
    &["tutor"],
    &["burn"],
    &["lifegain"],
    &["discard"],
    &["mill"],
    &["recursion"],
    &["sacrifice-outlet"],
    &["evasion"],
    &["graveyard-hate"],
];

/// Every slug [`CURATED`] may read, for the metadata lookup.
pub(super) fn candidate_slugs() -> Vec<&'static str> {
    CURATED
        .iter()
        .flat_map(|entry| entry.iter().copied())
        .collect()
}

/// One curated tag the catalog has: its stored metadata and tagged oracle ids.
pub(super) struct TagRows {
    pub slug: String,
    pub label: String,
    pub description: Option<String>,
    pub oracle_ids: Vec<String>,
}

/// Every counted non-land card per bucket — each share's denominator.
pub(super) fn totals(fold: &Fold) -> AlmanacColorCounts {
    let mut totals = AlmanacColorCounts::default();
    for card in fold.cards.values().filter(|c| !c.land) {
        totals.add(card.bucket);
    }
    totals
}

/// One tag's counts: its distinct counted non-land cards, per bucket. An oracle id no counted
/// card has (a token's, a digital-only card's, a joke card's) is simply not counted.
pub(super) fn tag(fold: &Fold, rows: TagRows) -> AlmanacPieTag {
    let mut counts = AlmanacColorCounts::default();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut cards = 0;
    for oracle in &rows.oracle_ids {
        if !seen.insert(oracle) {
            continue;
        }
        let Some(card) = fold.cards.get(&CardKey::Oracle(oracle.clone())) else {
            continue;
        };
        if card.land {
            continue;
        }
        counts.add(card.bucket);
        cards += 1;
    }
    AlmanacPieTag {
        slug: rows.slug,
        label: rows.label,
        description: rows.description,
        cards,
        counts,
    }
}

#[cfg(test)]
mod tests {
    use super::super::fold::CardRow;
    use super::super::fold::tests::row;
    use super::*;

    #[test]
    fn tags_count_distinct_counted_non_land_cards_per_bucket() {
        let mut fold = Fold::default();
        let colored = |id, oracle, colors: Option<&str>| CardRow {
            colors: colors.map(str::to_string),
            ..row(id, Some(oracle), "2020-01-01")
        };
        fold.push(&colored(1, "elf", Some("G")), None, None);
        fold.push(&colored(2, "elf", Some("G")), None, None); // a reprint: one card
        fold.push(&colored(3, "signet", None), None, None);
        fold.push(&colored(4, "charm", Some("U,G")), None, None);
        fold.push(
            &CardRow {
                type_line: Some("Land".into()),
                ..colored(5, "fetch", None)
            },
            None,
            None,
        );
        fold.push(
            &CardRow {
                layout: Some("token".into()),
                ..colored(6, "token", Some("G"))
            },
            None,
            None,
        );

        let totals = totals(&fold);
        assert_eq!(
            (totals.green, totals.colorless, totals.multicolor),
            (1, 1, 1),
            "lands are out of every bucket"
        );
        let ramp = tag(
            &fold,
            TagRows {
                slug: "ramp".into(),
                label: "ramp".into(),
                description: None,
                oracle_ids: ["elf", "signet", "charm", "fetch", "token", "unknown", "elf"]
                    .map(str::to_string)
                    .to_vec(),
            },
        );
        assert_eq!(ramp.cards, 3);
        assert_eq!(ramp.counts.green, 1);
        assert_eq!(ramp.counts.colorless, 1);
        assert_eq!(ramp.counts.multicolor, 1);
    }

    #[test]
    fn the_curated_list_has_no_repeated_slug() {
        let slugs = candidate_slugs();
        let unique: HashSet<_> = slugs.iter().collect();
        assert_eq!(slugs.len(), unique.len());
        assert!(CURATED.len() <= 18);
    }
}
