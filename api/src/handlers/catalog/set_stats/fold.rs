//! The pure fold from a set's printings ([`StatRow`]s) to its [`SetStats`]. No I/O: the
//! handler reads the rows once ([`super::load`]) and everything here is deterministic over
//! them, whatever order they arrive in.
//!
//! What each stat counts (the wire doc says the same):
//!
//! - **Printings** — rarity, artists, cost. What is physically in the set: each treatment is
//!   its own collectible.
//! - **Cards** — colour, curve, type, keywords, new vs reprint. Gameplay questions, so the
//!   printings fold by identity first ([`identity_key`]: `oracle_id`, else the name). Each
//!   fact is read per card ([`CardFacts::of`]): the lowest-id printing that carries it, else
//!   the first stored face — a `reversible_card` printing stores its type line and mana value
//!   per face only, so no single printing is the card's representative.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::handlers::decks::{identity_key, mana_value_of};
use crate::handlers::shared::valuation::{cheapest_single_cents, format_cents, price_cents};
use crate::scryfall::model::StoredFace;

use super::dto::{SetArtist, SetCost, SetReprints, SetStatBucket, SetStats, SetValueCard};
use super::load::StatRow;

/// How many keywords / artists the lists name; the exact distinct count rides beside them.
pub(super) const TOP_NAMED: usize = 10;
/// How many dearest printings the cost block names.
pub(super) const TOP_VALUE: usize = 5;
/// The fewest priced printings for which the top five's share means anything (with five or
/// fewer the "top five" is every priced printing, a 100% that says nothing).
pub(super) const MIN_PRICED_FOR_SHARE: u64 = TOP_VALUE as u64 + 1;

/// Colour buckets in display order: the five colours (WUBRG), multicolour, colourless, then
/// lands — the holdings breakdown's keys plus `land`.
const COLOR_KEYS: &[&str] = &[
    "white",
    "blue",
    "black",
    "red",
    "green",
    "multicolor",
    "colorless",
    "land",
];

/// Card types counted, in display order (the deck composition's list); a card matching none
/// files under `Other`. Matched word-exact against the front face's type line.
const CARD_TYPES: &[&str] = &[
    "Creature",
    "Artifact",
    "Enchantment",
    "Instant",
    "Sorcery",
    "Planeswalker",
    "Land",
    "Battle",
];

/// Rarities in canonical order; anything else sorts after them alphabetically, `unknown` last.
const RARITY_ORDER: &[&str] = &["common", "uncommon", "rare", "mythic", "special", "bonus"];

/// Layouts that are not cast — tokens, emblems, art cards and the casual-format oversized
/// cards. Their stored mana value (0) is not a cost, so they stay off the curve.
const NON_CAST_LAYOUTS: &[&str] = &[
    "token",
    "double_faced_token",
    "emblem",
    "art_series",
    "planar",
    "scheme",
    "vanguard",
];

/// Front-face type words of cards that are never cast, though their layout is `normal`
/// (Un-set Attractions / Contraptions / Stickers, Conspiracies, Dungeons, and the casual
/// formats' Planes / Phenomena / Schemes / Vanguards when filed that way). Their stored mana
/// value (0) is not a cost either, so they stay off the curve beside [`NON_CAST_LAYOUTS`].
const NON_CAST_TYPES: &[&str] = &[
    "Conspiracy",
    "Attraction",
    "Contraption",
    "Stickers",
    "Dungeon",
    "Plane",
    "Phenomenon",
    "Scheme",
    "Vanguard",
];

/// The highest mana value of any real, castable card (Draco's 16). A stored value above it is
/// an Un-card joke (Gleemax's 1,000,000): still in the curve's `7+`, but left out of the
/// average, which one such card would otherwise swamp.
pub(super) const MAX_AVERAGED_MANA_VALUE: f64 = 16.0;

/// The words on a card's front-face type line, as printed (case-sensitive by design: the
/// buckets are the printed type names).
fn front_type_words(type_line: Option<&str>) -> HashSet<&str> {
    type_line
        .unwrap_or_default()
        .split("//")
        .next()
        .unwrap_or_default()
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|word| !word.is_empty())
        .collect()
}

/// A comma-joined column's non-empty, trimmed items.
fn list_items(value: Option<&str>) -> impl Iterator<Item = &str> {
    value
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

/// The colour bucket a card files under: `land` for a land, else by identity — one colour
/// names it, two or more (or a letter that isn't one of the five) is `multicolor`, none is
/// `colorless`.
fn color_key(color_identity: Option<&str>, is_land: bool) -> &'static str {
    if is_land {
        return "land";
    }
    let letters: HashSet<&str> = list_items(color_identity).collect();
    match letters.len() {
        0 => "colorless",
        1 => match letters.into_iter().next().unwrap_or_default() {
            "W" => "white",
            "U" => "blue",
            "B" => "black",
            "R" => "red",
            "G" => "green",
            _ => "multicolor",
        },
        _ => "multicolor",
    }
}

/// The artists one printing credits. A joint credit `"A & B"` splits into its names only when
/// the printing carries exactly one artist id per name — a duo credited under one name with
/// one id (`"Greg & Tim Hildebrandt"`) stays one artist.
fn artist_credits(row: &StatRow) -> Vec<&str> {
    let Some(artist) = row
        .artist
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
    else {
        return Vec::new();
    };
    let parts: Vec<&str> = artist
        .split(" & ")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let ids = list_items(row.artist_ids.as_deref()).count();
    let mut credits = if parts.len() > 1 && ids == parts.len() {
        parts
    } else {
        vec![artist]
    };
    credits.sort_unstable();
    credits.dedup();
    credits
}

/// Collector order: the numeric part (unnumbered last), the raw number, then the id.
fn collector_order(a: &StatRow, b: &StatRow) -> std::cmp::Ordering {
    let key = |r: &StatRow| (r.collector_number_int.is_none(), r.collector_number_int);
    key(a)
        .cmp(&key(b))
        .then_with(|| a.collector_number.cmp(&b.collector_number))
        .then_with(|| a.id.cmp(&b.id))
}

/// Counts as buckets, most first, ties by key, cut to `limit`.
fn top_counts(counts: HashMap<&str, u64>, limit: usize) -> Vec<SetStatBucket> {
    let mut ranked: Vec<(&str, u64)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    ranked
        .into_iter()
        .take(limit)
        .map(|(key, count)| SetStatBucket {
            key: key.to_string(),
            count,
        })
        .collect()
}

/// Counts in a fixed key order, empty buckets left out.
fn ordered_counts(order: &[&str], counts: &HashMap<&str, u64>) -> Vec<SetStatBucket> {
    order
        .iter()
        .filter_map(|key| {
            let count = counts.get(key).copied().unwrap_or(0);
            (count > 0).then(|| SetStatBucket {
                key: (*key).to_string(),
                count,
            })
        })
        .collect()
}

/// A rarity's sort key: canonical rank, then other rarities alphabetically, `unknown` last.
fn rarity_rank(key: &str) -> (usize, &str) {
    if key == "unknown" {
        return (RARITY_ORDER.len() + 1, key);
    }
    match RARITY_ORDER.iter().position(|r| *r == key) {
        Some(rank) => (rank, ""),
        None => (RARITY_ORDER.len(), key),
    }
}

/// Printings by rarity, canonical order.
fn rarities(rows: &[StatRow]) -> Vec<SetStatBucket> {
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for row in rows {
        let key = row
            .rarity
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .unwrap_or("unknown");
        *counts.entry(key).or_default() += 1;
    }
    let mut buckets: Vec<(&str, u64)> = counts.into_iter().collect();
    buckets.sort_by(|a, b| rarity_rank(a.0).cmp(&rarity_rank(b.0)));
    buckets
        .into_iter()
        .map(|(key, count)| SetStatBucket {
            key: key.to_string(),
            count,
        })
        .collect()
}

/// The printings folded by identity: each card's printings, lowest id first.
fn cards_of(rows: &[StatRow]) -> Vec<Vec<&StatRow>> {
    let mut by_identity: HashMap<String, Vec<&StatRow>> = HashMap::new();
    for row in rows {
        by_identity
            .entry(identity_key(row.oracle_id.as_deref(), &row.name))
            .or_default()
            .push(row);
    }
    let mut cards: Vec<Vec<&StatRow>> = by_identity.into_values().collect();
    for printings in &mut cards {
        printings.sort_by_key(|row| row.id);
    }
    cards.sort_by_key(|printings| printings[0].id);
    cards
}

/// One card's gameplay facts, read across its printings rather than off one representative.
/// A `reversible_card` printing stores NULL top-level `type_line` / `cmc` (and an empty
/// keyword list as NULL), so whichever printing sorts first must not decide for the rest.
struct CardFacts<'a> {
    type_line: Option<String>,
    cmc: Option<f64>,
    layout: Option<&'a str>,
    color_identity: Option<&'a str>,
    /// The union over every printing (an empty list is stored as NULL, so a missing one is
    /// indistinguishable from "none").
    keywords: HashSet<&'a str>,
}

impl<'a> CardFacts<'a> {
    /// Each fact from the lowest-id printing carrying it; a type line or mana value none
    /// carries falls back to the first stored face, as deck analysis's `CardFacts::from`
    /// does (the face's `mana_cost` through the same cost reader; `""`, a land's, is 0; a
    /// face with no cost stays `None`). `printings` is lowest id first.
    fn of(printings: &[&'a StatRow]) -> Self {
        let first =
            |pick: fn(&'a StatRow) -> Option<&'a str>| printings.iter().find_map(|r| pick(r));
        let first_face: Option<StoredFace> = printings
            .iter()
            .filter_map(|row| row.card_faces.as_deref())
            .filter_map(|json| serde_json::from_str::<Vec<StoredFace>>(json).ok())
            .find_map(|faces| faces.into_iter().next());
        let type_line = first(|r| r.type_line.as_deref())
            .map(str::to_string)
            .or_else(|| first_face.as_ref().and_then(|f| f.type_line.clone()));
        let cmc = printings.iter().find_map(|r| r.cmc).or_else(|| {
            first_face
                .as_ref()
                .and_then(|f| f.mana_cost.as_deref())
                .map(|cost| mana_value_of(cost) as f64)
        });
        Self {
            type_line,
            cmc,
            layout: first(|r| r.layout.as_deref()),
            color_identity: first(|r| r.color_identity.as_deref()),
            keywords: printings
                .iter()
                .flat_map(|row| list_items(row.keywords.as_deref()))
                .collect(),
        }
    }
}

/// The gameplay folds over distinct cards.
struct CardFolds {
    colors: Vec<SetStatBucket>,
    curve: Vec<SetStatBucket>,
    curve_cards: u64,
    average_mana_value: Option<f64>,
    card_types: Vec<SetStatBucket>,
    keywords: Vec<SetStatBucket>,
    keyword_count: u64,
    reprints: Option<SetReprints>,
}

fn fold_cards(cards: &[Vec<&StatRow>]) -> CardFolds {
    let mut colors: HashMap<&str, u64> = HashMap::new();
    let mut types: HashMap<&str, u64> = HashMap::new();
    let mut keywords: HashMap<&str, u64> = HashMap::new();
    let mut curve = [0u64; 8];
    let (mut curve_cards, mut averaged_cards, mut mana_value_total) = (0u64, 0u64, 0f64);
    let mut reprints = SetReprints {
        new_cards: 0,
        reprints: 0,
        unknown: 0,
    };

    for printings in cards {
        let card = CardFacts::of(printings);
        let words = front_type_words(card.type_line.as_deref());
        let is_land = words.contains("Land");
        *colors
            .entry(color_key(card.color_identity, is_land))
            .or_default() += 1;

        let matched: Vec<&str> = CARD_TYPES
            .iter()
            .copied()
            .filter(|t| words.contains(t))
            .collect();
        if matched.is_empty() {
            *types.entry("Other").or_default() += 1;
        }
        for card_type in matched {
            *types.entry(card_type).or_default() += 1;
        }

        let cast = !card
            .layout
            .is_some_and(|layout| NON_CAST_LAYOUTS.contains(&layout))
            && !NON_CAST_TYPES.iter().any(|t| words.contains(t));
        if let Some(mana_value) = card.cmc.filter(|v| v.is_finite() && *v >= 0.0)
            && cast
            && !is_land
        {
            curve_cards += 1;
            curve[mana_value.floor().clamp(0.0, 7.0) as usize] += 1;
            if mana_value <= MAX_AVERAGED_MANA_VALUE {
                averaged_cards += 1;
                mana_value_total += mana_value;
            }
        }

        for keyword in card.keywords {
            *keywords.entry(keyword).or_default() += 1;
        }

        // New when any printing here is flagged first-printed; a reprint when every flagged
        // printing is one; unknown when none is flagged.
        let flags: Vec<bool> = printings.iter().filter_map(|row| row.reprint).collect();
        if flags.contains(&false) {
            reprints.new_cards += 1;
        } else if flags.is_empty() {
            reprints.unknown += 1;
        } else {
            reprints.reprints += 1;
        }
    }

    let keyword_count = keywords.len() as u64;
    CardFolds {
        colors: ordered_counts(COLOR_KEYS, &colors),
        curve: if curve_cards == 0 {
            Vec::new()
        } else {
            curve
                .iter()
                .enumerate()
                .map(|(index, count)| SetStatBucket {
                    key: if index == 7 {
                        "7+".to_string()
                    } else {
                        index.to_string()
                    },
                    count: *count,
                })
                .collect()
        },
        curve_cards,
        average_mana_value: (averaged_cards > 0).then(|| mana_value_total / averaged_cards as f64),
        card_types: ordered_counts(
            &CARD_TYPES
                .iter()
                .copied()
                .chain(std::iter::once("Other"))
                .collect::<Vec<_>>(),
            &types,
        ),
        keywords: top_counts(keywords, TOP_NAMED),
        keyword_count,
        reprints: (reprints.unknown < cards.len() as u64).then_some(reprints),
    }
}

/// The artist folds over printings: `(top, distinct, uncredited)`.
fn fold_artists(rows: &[StatRow]) -> (Vec<SetArtist>, u64, u64) {
    let mut counts: HashMap<&str, u64> = HashMap::new();
    let mut uncredited = 0u64;
    for row in rows {
        let credits = artist_credits(row);
        if credits.is_empty() {
            uncredited += 1;
        }
        for name in credits {
            *counts.entry(name).or_default() += 1;
        }
    }
    let distinct = counts.len() as u64;
    let top = top_counts(counts, TOP_NAMED)
        .into_iter()
        .map(|bucket| SetArtist {
            name: bucket.key,
            printings: bucket.count,
        })
        .collect();
    (top, distinct, uncredited)
}

/// One copy of each printing in its cheapest finish; `None` when nothing is priced.
fn fold_cost(rows: &[StatRow]) -> Option<SetCost> {
    let mut priced: Vec<(&StatRow, i128)> = rows
        .iter()
        .filter_map(|row| {
            cheapest_single_cents(row.price_usd.as_deref(), row.price_usd_foil.as_deref())
                .map(|cents| (row, cents))
        })
        .collect();
    if priced.is_empty() {
        return None;
    }
    let total: i128 = priced.iter().map(|(_, cents)| cents).sum();
    let priced_count = priced.len() as u64;
    priced.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| collector_order(a.0, b.0)));
    priced.truncate(TOP_VALUE);
    let top_total: i128 = priced.iter().map(|(_, cents)| cents).sum();
    let top = priced
        .into_iter()
        .map(|(row, cents)| SetValueCard {
            id: row.external_id.clone(),
            name: row.name.clone(),
            collector_number: row.collector_number.clone(),
            price_usd: format_cents(cents),
            foil: price_cents(row.price_usd.as_deref()) != Some(cents),
        })
        .collect();
    Some(SetCost {
        total_usd: format_cents(total),
        priced: priced_count,
        unpriced: rows.len() as u64 - priced_count,
        top,
        top_usd: format_cents(top_total),
        top_share: (priced_count >= MIN_PRICED_FOR_SHARE && total > 0)
            .then(|| top_total as f64 / total as f64),
    })
}

/// Fold set `code`'s printings into its stats.
pub(super) fn fold(code: &str, rows: &[StatRow]) -> SetStats {
    let cards = cards_of(rows);
    let folds = fold_cards(&cards);
    let (artists, artist_count, uncredited_printings) = fold_artists(rows);
    SetStats {
        code: code.to_string(),
        printings: rows.len() as u64,
        cards: cards.len() as u64,
        colors: folds.colors,
        rarities: rarities(rows),
        mana_curve: folds.curve,
        curve_cards: folds.curve_cards,
        average_mana_value: folds.average_mana_value,
        card_types: folds.card_types,
        keywords: folds.keywords,
        keyword_count: folds.keyword_count,
        reprints: folds.reprints,
        artists,
        artist_count,
        uncredited_printings,
        cost: fold_cost(rows),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i32, name: &str) -> StatRow {
        StatRow {
            id,
            external_id: format!("ext-{id}"),
            name: name.to_string(),
            collector_number: id.to_string(),
            collector_number_int: Some(id),
            rarity: Some("common".into()),
            cmc: Some(2.0),
            type_line: Some("Creature — Bear".into()),
            color_identity: Some("G".into()),
            layout: Some("normal".into()),
            ..StatRow::default()
        }
    }

    fn keys(buckets: &[SetStatBucket]) -> Vec<(&str, u64)> {
        buckets.iter().map(|b| (b.key.as_str(), b.count)).collect()
    }

    #[test]
    fn an_empty_set_says_nothing() {
        let stats = fold("nil", &[]);
        assert_eq!(stats.printings, 0);
        assert_eq!(stats.cards, 0);
        assert!(stats.colors.is_empty() && stats.rarities.is_empty());
        assert!(stats.mana_curve.is_empty());
        assert_eq!(stats.curve_cards, 0);
        assert_eq!(stats.average_mana_value, None);
        assert!(stats.card_types.is_empty() && stats.keywords.is_empty());
        assert_eq!(stats.reprints, None);
        assert!(stats.artists.is_empty());
        assert_eq!(stats.cost, None);
    }

    #[test]
    fn gameplay_stats_count_distinct_cards_and_printing_stats_count_printings() {
        // One card in three treatments (shared oracle id) plus a second card.
        let mut a1 = row(1, "Bear");
        a1.oracle_id = Some("o-bear".into());
        let mut a2 = row(2, "Bear");
        a2.oracle_id = Some("o-bear".into());
        a2.rarity = Some("rare".into());
        let mut a3 = row(3, "Bear");
        a3.oracle_id = Some("o-bear".into());
        a3.rarity = Some("mythic".into());
        let mut b = row(4, "Shock");
        b.oracle_id = Some("o-shock".into());
        b.type_line = Some("Instant".into());
        b.color_identity = Some("R".into());
        b.cmc = Some(1.0);
        let stats = fold("tst", &[a3, a1, b, a2]);
        assert_eq!(stats.printings, 4);
        assert_eq!(stats.cards, 2);
        assert_eq!(keys(&stats.colors), [("red", 1), ("green", 1)]);
        assert_eq!(
            keys(&stats.rarities),
            [("common", 2), ("rare", 1), ("mythic", 1)]
        );
        assert_eq!(keys(&stats.card_types), [("Creature", 1), ("Instant", 1)]);
        assert_eq!(stats.curve_cards, 2);
        assert_eq!(stats.mana_curve.len(), 8);
        assert_eq!(stats.mana_curve[1].count, 1);
        assert_eq!(stats.mana_curve[2].count, 1);
        assert_eq!(stats.average_mana_value, Some(1.5));
    }

    #[test]
    fn a_null_oracle_id_folds_by_name_and_never_merges_with_an_oracle() {
        let a = row(1, "Mystery");
        let b = row(2, "Mystery");
        let mut c = row(3, "Mystery");
        c.oracle_id = Some("o-real".into());
        let stats = fold("tst", &[a, b, c]);
        assert_eq!(
            stats.cards, 2,
            "two name-keyed rows fold; the oracle row stays apart"
        );
    }

    #[test]
    fn lands_file_under_land_and_stay_off_the_curve_with_the_non_cast_layouts() {
        let mut land = row(1, "Dual");
        land.type_line = Some("Land — Forest Island".into());
        land.color_identity = Some("G,U".into());
        land.cmc = Some(0.0);
        let mut token = row(2, "Soldier");
        token.type_line = Some("Token Creature — Soldier".into());
        token.layout = Some("token".into());
        token.color_identity = Some("W".into());
        token.cmc = Some(0.0);
        let mut no_mv = row(3, "Odd");
        no_mv.cmc = None;
        let mut gold = row(4, "Gold");
        gold.color_identity = Some("W,U".into());
        gold.cmc = Some(9.0);
        let mut artifact = row(5, "Golem");
        artifact.type_line = Some("Artifact Creature — Golem".into());
        artifact.color_identity = None;
        artifact.cmc = Some(3.0);
        let stats = fold("tst", &[land, token, no_mv, gold, artifact]);
        assert_eq!(
            keys(&stats.colors),
            [
                ("white", 1),
                ("green", 1),
                ("multicolor", 1),
                ("colorless", 1),
                ("land", 1)
            ]
        );
        assert_eq!(stats.curve_cards, 2, "only the gold card and the golem");
        assert_eq!(stats.mana_curve[7].key, "7+");
        assert_eq!(stats.mana_curve[7].count, 1);
        assert_eq!(stats.mana_curve[3].count, 1);
        assert_eq!(
            stats.mana_curve[0].count, 0,
            "the land and token are not 0s"
        );
        // A multi-typed card counts in each type.
        assert_eq!(
            keys(&stats.card_types),
            [("Creature", 4), ("Artifact", 1), ("Land", 1)]
        );
    }

    /// A `reversible_card` printing as `scryfall::map` stores it: no top-level type line, mana
    /// value or keywords — those live on its faces (Secret Lair's Sol Ring, sld 1512).
    fn reversible(id: i32, name: &str, type_line: &str, mana_cost: &str) -> StatRow {
        let face =
            serde_json::json!({ "name": name, "mana_cost": mana_cost, "type_line": type_line });
        StatRow {
            oracle_id: Some(format!("o-{name}")),
            type_line: None,
            cmc: None,
            color_identity: None,
            layout: Some("reversible_card".into()),
            card_faces: Some(serde_json::json!([face, face]).to_string()),
            ..row(id, &format!("{name} // {name}"))
        }
    }

    #[test]
    fn a_reversible_printing_at_a_lower_id_never_poisons_the_cards_normal_printings() {
        let reversible = reversible(1, "Sol Ring", "Artifact", "{1}");
        let normal = StatRow {
            oracle_id: Some("o-Sol Ring".into()),
            type_line: Some("Artifact".into()),
            cmc: Some(1.0),
            color_identity: None,
            keywords: Some("Flash".into()),
            card_faces: None,
            ..row(2, "Sol Ring")
        };
        let stats = fold("sld", &[normal, reversible]);
        assert_eq!(stats.cards, 1);
        assert_eq!(keys(&stats.card_types), [("Artifact", 1)]);
        assert_eq!(keys(&stats.colors), [("colorless", 1)]);
        assert_eq!(stats.curve_cards, 1);
        assert_eq!(stats.mana_curve[1].count, 1);
        assert_eq!(
            keys(&stats.keywords),
            [("Flash", 1)],
            "keywords are the union over the printings"
        );
    }

    #[test]
    fn a_card_whose_only_printing_is_reversible_reads_its_first_face() {
        let stats = fold("sld", &[reversible(1, "Sol Ring", "Artifact", "{1}")]);
        assert_eq!(keys(&stats.card_types), [("Artifact", 1)]);
        assert_eq!(stats.curve_cards, 1);
        assert_eq!(stats.mana_curve[1].count, 1);
        assert_eq!(stats.average_mana_value, Some(1.0));
    }

    #[test]
    fn a_reversible_land_is_a_land_and_stays_off_the_curve() {
        let stats = fold("sld", &[reversible(1, "Forest", "Basic Land — Forest", "")]);
        assert_eq!(keys(&stats.colors), [("land", 1)]);
        assert_eq!(keys(&stats.card_types), [("Land", 1)]);
        assert_eq!(stats.curve_cards, 0);
        assert!(stats.mana_curve.is_empty());
    }

    #[test]
    fn a_joke_mana_value_lands_in_seven_plus_but_stays_out_of_the_average() {
        let mut gleemax = row(1, "Gleemax");
        gleemax.type_line = Some("Legendary Artifact".into());
        gleemax.cmc = Some(1_000_000.0);
        let mut draco = row(2, "Draco");
        draco.cmc = Some(16.0);
        let bear = row(3, "Bear");
        let stats = fold("unh", &[gleemax, draco, bear]);
        assert_eq!(stats.curve_cards, 3);
        assert_eq!(stats.mana_curve[7].count, 2);
        assert_eq!(stats.mana_curve[2].count, 1);
        assert_eq!(stats.average_mana_value, Some(9.0), "(16 + 2) / 2");
        // Only joke values: a curve but no average.
        let mut alone = row(1, "Gleemax");
        alone.cmc = Some(1_000_000.0);
        let stats = fold("unh", &[alone]);
        assert_eq!(stats.curve_cards, 1);
        assert_eq!(stats.average_mana_value, None);
    }

    #[test]
    fn never_cast_types_with_a_normal_layout_stay_off_the_curve() {
        let lines = [
            "Conspiracy",
            "Artifact — Attraction",
            "Artifact — Contraption",
            "Stickers",
            "Dungeon",
            "Plane — Ravnica",
            "Phenomenon",
            "Ongoing Scheme",
            "Vanguard",
        ];
        let mut rows: Vec<StatRow> = lines
            .iter()
            .enumerate()
            .map(|(i, line)| StatRow {
                type_line: Some((*line).into()),
                cmc: Some(0.0),
                ..row(i as i32 + 1, line)
            })
            .collect();
        let mut walker = row(99, "Walker");
        walker.type_line = Some("Legendary Planeswalker — Jace".into());
        walker.cmc = Some(4.0);
        rows.push(walker);
        let stats = fold("tst", &rows);
        assert_eq!(stats.curve_cards, 1, "only the planeswalker is cast");
        assert_eq!(stats.mana_curve[0].count, 0);
        assert_eq!(stats.mana_curve[4].count, 1);
        // They still count in their card types.
        assert!(keys(&stats.card_types).contains(&("Artifact", 2)));
    }

    #[test]
    fn a_set_with_no_curve_cards_has_no_curve() {
        let mut land = row(1, "Plains");
        land.type_line = Some("Basic Land — Plains".into());
        let stats = fold("tst", &[land]);
        assert!(stats.mana_curve.is_empty());
        assert_eq!(stats.average_mana_value, None);
    }

    #[test]
    fn keywords_count_cards_once_and_rank_with_an_exact_total() {
        let mut rows = Vec::new();
        for id in 1..=14 {
            let mut r = row(id, &format!("Card {id}"));
            // Keyword k{id} once each, plus Flying on every card (twice on the first, deduped).
            r.keywords = Some(if id == 1 {
                format!("Flying, k{id},Flying")
            } else {
                format!("Flying,k{id}")
            });
            rows.push(r);
        }
        // A second printing of card 1 does not add another Flying.
        let mut again = row(99, "Card 1");
        again.keywords = Some("Flying".into());
        rows.push(again);
        let stats = fold("tst", &rows);
        assert_eq!(stats.keyword_count, 15);
        assert_eq!(stats.keywords.len(), TOP_NAMED);
        assert_eq!(keys(&stats.keywords)[0], ("Flying", 14));
        assert_eq!(stats.keywords[1].key, "k1", "ties by key");
    }

    #[test]
    fn reprint_share_is_per_card_and_unknown_is_never_new() {
        let mut new_card = row(1, "Fresh");
        new_card.reprint = Some(false);
        // Its showcase twin is flagged a reprint: the card is still new to this set.
        let mut twin = row(2, "Fresh");
        twin.reprint = Some(true);
        let mut old = row(3, "Old");
        old.reprint = Some(true);
        let mixed_unknown = row(4, "Mixed");
        let mut mixed_known = row(5, "Mixed");
        mixed_known.reprint = Some(true);
        let unknown = row(6, "Unflagged");
        let stats = fold(
            "tst",
            &[new_card, twin, old, mixed_unknown, mixed_known, unknown],
        );
        assert_eq!(
            stats.reprints,
            Some(SetReprints {
                new_cards: 1,
                reprints: 2,
                unknown: 1
            })
        );
        // No flag anywhere: no share at all.
        assert_eq!(fold("tst", &[row(1, "A"), row(2, "B")]).reprints, None);
    }

    #[test]
    fn artists_split_a_joint_credit_only_with_one_id_per_name() {
        let mut joint = row(1, "A");
        joint.artist = Some("Ann & Bo".into());
        joint.artist_ids = Some("id-ann,id-bo".into());
        let mut duo = row(2, "B");
        duo.artist = Some("Greg & Tim Hildebrandt".into());
        duo.artist_ids = Some("id-duo".into());
        let mut solo = row(3, "C");
        solo.artist = Some("Ann".into());
        solo.artist_ids = Some("id-ann".into());
        let uncredited = row(4, "D");
        let stats = fold("tst", &[joint, duo, solo, uncredited]);
        assert_eq!(
            stats.artists,
            [
                SetArtist {
                    name: "Ann".into(),
                    printings: 2
                },
                SetArtist {
                    name: "Bo".into(),
                    printings: 1
                },
                SetArtist {
                    name: "Greg & Tim Hildebrandt".into(),
                    printings: 1
                },
            ]
        );
        assert_eq!(stats.artist_count, 3);
        assert_eq!(stats.uncredited_printings, 1);
    }

    #[test]
    fn cost_is_the_cheapest_finish_per_printing_and_unpriced_is_counted() {
        let mut regular = row(1, "A");
        regular.price_usd = Some("1.50".into());
        regular.price_usd_foil = Some("4.00".into());
        let mut foil_cheaper = row(2, "B");
        foil_cheaper.price_usd = Some("3.00".into());
        foil_cheaper.price_usd_foil = Some("2.25".into());
        let mut foil_only = row(3, "C");
        foil_only.price_usd_foil = Some("10.00".into());
        let unpriced = row(4, "D");
        let cost = fold("tst", &[regular, foil_cheaper, foil_only, unpriced])
            .cost
            .expect("priced");
        assert_eq!(cost.total_usd, "13.75");
        assert_eq!((cost.priced, cost.unpriced), (3, 1));
        let top: Vec<(&str, &str, bool)> = cost
            .top
            .iter()
            .map(|c| (c.id.as_str(), c.price_usd.as_str(), c.foil))
            .collect();
        assert_eq!(
            top,
            [
                ("ext-3", "10.00", true),
                ("ext-2", "2.25", true),
                ("ext-1", "1.50", false)
            ]
        );
        assert_eq!(cost.top_usd, "13.75");
        assert_eq!(cost.top_share, None, "three priced printings: no share");
    }

    #[test]
    fn an_all_unpriced_set_has_no_cost_block() {
        assert_eq!(fold("tst", &[row(1, "A"), row(2, "B")]).cost, None);
    }

    #[test]
    fn the_top_five_share_needs_six_priced_and_ties_go_to_collector_order() {
        let mut rows = Vec::new();
        for id in 1..=8 {
            let mut r = row(id, &format!("Card {id}"));
            // 1..=7 at $1, #8 at $13: the top five is #8 then #1..#4 (collector order).
            r.price_usd = Some(if id == 8 { "13.00" } else { "1.00" }.into());
            rows.push(r);
        }
        let cost = fold("tst", &rows).cost.expect("priced");
        assert_eq!(cost.total_usd, "20.00");
        let ids: Vec<&str> = cost.top.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["ext-8", "ext-1", "ext-2", "ext-3", "ext-4"]);
        assert_eq!(cost.top_usd, "17.00");
        assert_eq!(cost.top_share, Some(0.85));
    }
}
