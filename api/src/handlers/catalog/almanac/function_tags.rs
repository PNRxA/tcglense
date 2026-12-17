//! The function-tag statistics' pure fold: every `(tag, oracle id)` mapping row is pushed as
//! it is read and kept only when the oracle id is a counted card — as a pair of small
//! interned ids `(tag, card)`, 8 bytes each (a few hundred thousand rows ≈ a few MB), never
//! the strings. One pass over those pairs then counts every tag, the cards carrying any, and
//! the per-year / rarity / type breakdowns of the top tags. Unlike the colour pie, lands are
//! counted (a land can ramp, fix or draw).

use std::collections::{BTreeMap, HashMap};

use chrono::Datelike;

use super::dto::{
    AlmanacBucketCount, AlmanacBucketShare, AlmanacFunctionTag, AlmanacTagTrend, AlmanacTagYear,
    AlmanacYearCount,
};
use super::facts::CARD_TYPES;
use super::fold::{CardFacts, CardKey, Fold};

/// Tags listed in `top`.
pub(super) const TOP_TAGS: usize = 50;
/// Top tags broken down in `trends`.
pub(super) const TREND_TAGS: usize = 12;
/// The rarities bucketed (by the card's first printing); others are left out of `rarities`.
pub(super) const RARITIES: [&str; 4] = ["common", "uncommon", "rare", "mythic"];

/// A share rounded to 4 dp; 0 over an empty denominator.
fn share(cards: u32, of: u32) -> f64 {
    if of == 0 {
        return 0.0;
    }
    (f64::from(cards) / f64::from(of) * 10_000.0).round() / 10_000.0
}

/// The running tag fold over one [`Fold`]'s cards.
pub(super) struct TagFold<'a> {
    fold: &'a Fold,
    /// The taggable cards (those with an oracle id), indexed by the pairs.
    cards: Vec<&'a CardFacts>,
    by_oracle: HashMap<&'a str, u32>,
    slugs: Vec<String>,
    slug_ids: HashMap<String, u32>,
    pairs: Vec<(u32, u32)>,
}

/// What [`TagFold::build`] answers.
pub(super) struct Built {
    pub tagged_cards: u32,
    pub top: Vec<AlmanacFunctionTag>,
    pub years: Vec<AlmanacYearCount>,
    pub rarities: Vec<AlmanacBucketCount>,
    pub types: Vec<AlmanacBucketCount>,
    pub trends: Vec<AlmanacTagTrend>,
}

impl<'a> TagFold<'a> {
    pub(super) fn new(fold: &'a Fold) -> Self {
        let mut cards = Vec::new();
        let mut by_oracle = HashMap::new();
        for (key, card) in &fold.cards {
            if let CardKey::Oracle(oracle) = key {
                by_oracle.insert(oracle.as_str(), cards.len() as u32);
                cards.push(card);
            }
        }
        Self {
            fold,
            cards,
            by_oracle,
            slugs: Vec::new(),
            slug_ids: HashMap::new(),
            pairs: Vec::new(),
        }
    }

    /// Fold one tag's mapping rows in — its oracle ids, in any order, repeats allowed. An
    /// oracle id that is no counted card is dropped, and a tag none of whose ids is one is
    /// never interned (so it takes no part in the ranking, exactly as if it had no rows).
    pub(super) fn push_tag(&mut self, slug: &str, oracles: &[&str]) {
        let mut tag = None;
        for oracle in oracles {
            let Some(&card) = self.by_oracle.get(oracle) else {
                continue;
            };
            let tag = *tag.get_or_insert_with(|| self.intern(slug));
            self.pairs.push((tag, card));
        }
    }

    /// The slug's tag id, assigned on first sight.
    fn intern(&mut self, slug: &str) -> u32 {
        if let Some(&id) = self.slug_ids.get(slug) {
            return id;
        }
        let id = self.slugs.len() as u32;
        self.slugs.push(slug.to_string());
        self.slug_ids.insert(slug.to_string(), id);
        id
    }

    /// Each tag's distinct counted cards, ranked count desc then slug: `(tag id, cards)`.
    fn ranked(&mut self) -> Vec<(u32, u32)> {
        self.pairs.sort_unstable();
        self.pairs.dedup();
        let mut counts = vec![0u32; self.slugs.len()];
        for (tag, _) in &self.pairs {
            counts[*tag as usize] += 1;
        }
        let mut ranked: Vec<(u32, u32)> = counts
            .into_iter()
            .enumerate()
            .map(|(tag, n)| (tag as u32, n))
            .collect();
        ranked.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| self.slugs[a.0 as usize].cmp(&self.slugs[b.0 as usize]))
        });
        ranked
    }

    /// The slugs `build` will list, in order — so the caller can read just their metadata.
    pub(super) fn top_slugs(&mut self) -> Vec<String> {
        self.ranked()
            .into_iter()
            .take(TOP_TAGS)
            .map(|(tag, _)| self.slugs[tag as usize].clone())
            .collect()
    }

    /// Everything but the vocabulary size; `meta` is the listed slugs' `(label, description)`
    /// (a slug with none is labelled by itself).
    pub(super) fn build(mut self, meta: &HashMap<String, (String, Option<String>)>) -> Built {
        let total = u32::try_from(self.fold.cards.len()).unwrap_or(u32::MAX);
        let ranked = self.ranked();
        let mut tagged = vec![false; self.cards.len()];
        for (_, card) in &self.pairs {
            tagged[*card as usize] = true;
        }
        let tagged_cards = tagged.iter().filter(|t| **t).count() as u32;

        // Denominators, over every counted card (lands and oracle-less cards included).
        let mut new_by_year: BTreeMap<i32, u32> = BTreeMap::new();
        let mut rarity_totals = [0u32; RARITIES.len()];
        let mut type_totals = [0u32; CARD_TYPES.len()];
        for card in self.fold.cards.values() {
            *new_by_year.entry(card.first.year()).or_default() += 1;
            if let Some(i) = rarity_index(card) {
                rarity_totals[i] += 1;
            }
            for (i, total) in type_totals.iter_mut().enumerate() {
                if card.types & (1 << i) != 0 {
                    *total += 1;
                }
            }
        }
        let years: Vec<i32> = new_by_year.keys().copied().collect();

        let label = |tag: u32| {
            let slug = &self.slugs[tag as usize];
            meta.get(slug)
                .cloned()
                .unwrap_or_else(|| (slug.clone(), None))
        };
        let top: Vec<AlmanacFunctionTag> = ranked
            .iter()
            .take(TOP_TAGS)
            .map(|&(tag, cards)| {
                let (label, description) = label(tag);
                AlmanacFunctionTag {
                    slug: self.slugs[tag as usize].clone(),
                    label,
                    description,
                    cards,
                    share: share(cards, total),
                }
            })
            .collect();

        // The top tags' breakdowns, from one more walk over the pairs.
        let trend_tags: Vec<(u32, u32)> = ranked.iter().take(TREND_TAGS).copied().collect();
        let slot: HashMap<u32, usize> = trend_tags
            .iter()
            .enumerate()
            .map(|(i, (tag, _))| (*tag, i))
            .collect();
        let mut by_year = vec![BTreeMap::<i32, u32>::new(); trend_tags.len()];
        let mut by_rarity = vec![[0u32; RARITIES.len()]; trend_tags.len()];
        let mut by_type = vec![[0u32; CARD_TYPES.len()]; trend_tags.len()];
        for (tag, card) in &self.pairs {
            let Some(&i) = slot.get(tag) else { continue };
            let card = self.cards[*card as usize];
            *by_year[i].entry(card.first.year()).or_default() += 1;
            if let Some(r) = rarity_index(card) {
                by_rarity[i][r] += 1;
            }
            for (t, count) in by_type[i].iter_mut().enumerate() {
                if card.types & (1 << t) != 0 {
                    *count += 1;
                }
            }
        }
        let trends = trend_tags
            .iter()
            .enumerate()
            .map(|(i, &(tag, cards))| AlmanacTagTrend {
                slug: self.slugs[tag as usize].clone(),
                label: label(tag).0,
                cards,
                by_year: years
                    .iter()
                    .map(|year| {
                        let n = by_year[i].get(year).copied().unwrap_or(0);
                        AlmanacTagYear {
                            year: *year,
                            cards: n,
                            share: share(n, new_by_year[year]),
                        }
                    })
                    .collect(),
                by_rarity: buckets(&RARITIES, &by_rarity[i], &rarity_totals),
                by_type: buckets(&CARD_TYPES, &by_type[i], &type_totals),
            })
            .collect();

        Built {
            tagged_cards,
            top,
            years: new_by_year
                .into_iter()
                .map(|(year, cards)| AlmanacYearCount { year, cards })
                .collect(),
            rarities: totals(&RARITIES, &rarity_totals),
            types: totals(&CARD_TYPES, &type_totals),
            trends,
        }
    }
}

fn rarity_index(card: &CardFacts) -> Option<usize> {
    let rarity = card.first_rarity.as_deref()?;
    RARITIES.iter().position(|r| *r == rarity)
}

fn totals(keys: &[&str], counts: &[u32]) -> Vec<AlmanacBucketCount> {
    keys.iter()
        .zip(counts)
        .map(|(key, cards)| AlmanacBucketCount {
            key: (*key).to_string(),
            cards: *cards,
        })
        .collect()
}

fn buckets(keys: &[&str], counts: &[u32], totals: &[u32]) -> Vec<AlmanacBucketShare> {
    keys.iter()
        .zip(counts.iter().zip(totals))
        .map(|(key, (cards, of))| AlmanacBucketShare {
            key: (*key).to_string(),
            cards: *cards,
            share: share(*cards, *of),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::fold::CardRow;
    use super::super::fold::tests::{row, set};
    use super::*;

    fn fold() -> Fold {
        let mut fold = Fold::default();
        // 2001: an elf (common creature) and a land; 2010: a rare sorcery, its 2012 reprint,
        // a joke card and a card without an oracle id.
        fold.push(&row(1, Some("elf"), "2001-01-01"), None, None);
        fold.push(
            &CardRow {
                type_line: Some("Land".into()),
                ..row(2, Some("land"), "2001-01-01")
            },
            None,
            None,
        );
        fold.push(
            &CardRow {
                type_line: Some("Sorcery".into()),
                rarity: Some("rare".into()),
                ..row(3, Some("wrath"), "2010-01-01")
            },
            None,
            None,
        );
        fold.push(
            &CardRow {
                type_line: Some("Sorcery".into()),
                rarity: Some("mythic".into()),
                ..row(4, Some("wrath"), "2012-01-01")
            },
            None,
            None,
        );
        fold.push(
            &row(5, Some("joke"), "2010-01-01"),
            Some(set("funny")),
            None,
        );
        fold.push(&row(6, None, "2010-01-01"), None, None);
        fold
    }

    impl TagFold<'_> {
        /// The row-at-a-time fold `push_tag` replaced, kept as its reference.
        fn push(&mut self, slug: &str, oracle: &str) {
            let Some(&card) = self.by_oracle.get(oracle) else {
                return;
            };
            let tag = match self.slug_ids.get(slug) {
                Some(id) => *id,
                None => {
                    let id = self.slugs.len() as u32;
                    self.slugs.push(slug.to_string());
                    self.slug_ids.insert(slug.to_string(), id);
                    id
                }
            };
            self.pairs.push((tag, card));
        }
    }

    /// Everything `build` answers, comparable.
    fn built_json(built: &Built) -> serde_json::Value {
        serde_json::json!({
            "tagged_cards": built.tagged_cards,
            "top": built.top,
            "years": built.years,
            "rarities": built.rarities,
            "types": built.types,
            "trends": built.trends,
        })
    }

    #[test]
    fn a_tag_at_a_time_folds_exactly_like_row_at_a_time() {
        let fold = fold();
        // Slug order (as the walk reads them), each tag's ids unordered and repeated; a tag
        // carried only by uncounted ids, and one only by a joke card.
        let rows: &[(&str, &[&str])] = &[
            ("draw", &["joke"]),
            ("lands", &["token", "land"]),
            ("nothing", &["token", "missing"]),
            ("ramp", &["land", "elf", "joke", "elf"]),
            ("removal", &["wrath", "wrath"]),
            ("sweeper", &["wrath"]),
        ];
        let mut by_tag = TagFold::new(&fold);
        let mut by_row = TagFold::new(&fold);
        for (slug, oracles) in rows {
            by_tag.push_tag(slug, oracles);
            for oracle in oracles.iter() {
                by_row.push(slug, oracle);
            }
        }
        assert_eq!(by_tag.slugs, by_row.slugs, "the same tags interned");
        assert_eq!(by_tag.top_slugs(), by_row.top_slugs());
        let meta = HashMap::from([("ramp".to_string(), ("Ramp".to_string(), None))]);
        assert_eq!(
            built_json(&by_tag.build(&meta)),
            built_json(&by_row.build(&meta))
        );
    }

    #[test]
    fn tags_count_counted_cards_lands_included() {
        let fold = fold();
        let mut tags = TagFold::new(&fold);
        for (slug, oracle) in [
            ("ramp", "elf"),
            ("ramp", "land"),
            ("ramp", "joke"),
            ("ramp", "token"),
            ("removal", "wrath"),
            ("removal", "wrath"),
            ("sweeper", "wrath"),
            ("draw", "joke"),
        ] {
            tags.push_tag(slug, &[oracle]);
        }
        assert_eq!(tags.top_slugs(), vec!["ramp", "removal", "sweeper"]);
        let meta = HashMap::from([("ramp".to_string(), ("Ramp".to_string(), None))]);
        let built = tags.build(&meta);
        assert_eq!(built.tagged_cards, 3, "elf, land, wrath");
        let ramp = &built.top[0];
        assert_eq!((ramp.label.as_str(), ramp.cards), ("Ramp", 2));
        assert_eq!(ramp.share, 0.5, "2 of the 4 counted cards");
        assert_eq!(built.top[1].label, "removal", "no metadata: the slug");
        assert_eq!(built.top[1].cards, 1, "a repeated row counts once");
        assert!(
            built.top.iter().all(|t| t.slug != "draw"),
            "only a joke card"
        );

        assert_eq!(
            built
                .years
                .iter()
                .map(|y| (y.year, y.cards))
                .collect::<Vec<_>>(),
            vec![(2001, 2), (2010, 2)]
        );
        let removal = &built.trends[1];
        assert_eq!(
            removal
                .by_year
                .iter()
                .map(|y| (y.year, y.cards, y.share))
                .collect::<Vec<_>>(),
            vec![(2001, 0, 0.0), (2010, 1, 0.5)],
            "the reprint stays a 2010 card"
        );
        let rare = removal.by_rarity.iter().find(|r| r.key == "rare").unwrap();
        assert_eq!(
            (rare.cards, rare.share),
            (1, 1.0),
            "the first printing's rarity"
        );
        let sorcery = removal.by_type.iter().find(|t| t.key == "Sorcery").unwrap();
        assert_eq!((sorcery.cards, sorcery.share), (1, 1.0));
        let land = built.types.iter().find(|t| t.key == "Land").unwrap();
        assert_eq!(land.cards, 1);
    }

    #[test]
    fn ties_rank_by_slug_and_an_empty_fold_is_empty() {
        let fold = fold();
        let mut tags = TagFold::new(&fold);
        tags.push_tag("zeta", &["elf"]);
        tags.push_tag("alpha", &["land"]);
        assert_eq!(tags.top_slugs(), vec!["alpha", "zeta"]);

        let empty = Fold::default();
        let built = TagFold::new(&empty).build(&HashMap::new());
        assert_eq!(built.tagged_cards, 0);
        assert!(built.top.is_empty() && built.trends.is_empty() && built.years.is_empty());
        assert_eq!(share(1, 0), 0.0);
    }
}
