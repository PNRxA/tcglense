//! The catalog almanac's wire types. Counts are plain numbers; an average is `null` when
//! nothing was averaged (never a fabricated `0`); every list may be empty. Each response
//! carries the one [`AlmanacMethod`] — the counting rules and what they left out — so a page
//! can word its footnotes from data rather than restating the rules.

use serde::Serialize;

use crate::handlers::shared::CardResponse;

/// How the almanac counted, shared by all four endpoints: one eligibility rule decides
/// which printings count (`excluded_*` and `excluded`), and one further set-type rule which
/// of them count as a card's *design* (`design_excluded_set_types`).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacMethod {
    /// The date stored release dates are judged against (`YYYY-MM-DD`): the day the card data
    /// was last refreshed. A printing released after it is not counted yet (`excluded.future`)
    /// and its year is `partial`. `null` when the card data has never been refreshed (nothing
    /// is then excluded as future).
    pub as_of: Option<String>,
    /// Card layouts that are not game cards and never count (tokens, emblems, art cards and
    /// the oversized Planechase / Archenemy / Vanguard cards).
    pub excluded_layouts: Vec<String>,
    /// Set types whose printings never count.
    pub excluded_set_types: Vec<String>,
    /// Set types whose printings count as printings but never as a card's design (the
    /// joke sets): absent from the per-card figures, the records and the colour pie.
    pub design_excluded_set_types: Vec<String>,
    /// How many stored printings each rule left out, each counted under the first rule it
    /// fails (in the field order below).
    pub excluded: AlmanacExcluded,
    /// How many printings counted (`printings`) and how many distinct cards they make
    /// (`cards`: one per `oracle_id`, a printing without one its own card; joke-set printings
    /// excepted).
    pub printings: u32,
    pub cards: u32,
}

/// Printings left out of every figure, by the first rule each fails.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacExcluded {
    /// Foil-★ variants folded onto their base printing (the grids' own fold).
    pub folded_variants: u32,
    /// Digital-only printings (or printings in a digital-only set).
    pub digital: u32,
    /// Printings not in English.
    pub non_english: u32,
    /// Printings whose layout is in `excluded_layouts`.
    pub layout: u32,
    /// Printings in a set whose type is in `excluded_set_types`.
    pub set_type: u32,
    /// Printings with no usable release date (neither their own nor their set's).
    pub undated: u32,
    /// Printings released after `as_of`.
    pub future: u32,
}

/// Seven colour buckets, by a card's own colours (not its colour identity): the five
/// mono-coloured, `multicolor` (two or more) and `colorless`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacColorCounts {
    pub white: u32,
    pub blue: u32,
    pub black: u32,
    pub red: u32,
    pub green: u32,
    pub multicolor: u32,
    pub colorless: u32,
}

/// `GET /api/games/{game}/stats/timeline`: the catalog year by year.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacTimeline {
    pub method: AlmanacMethod,
    /// The year `method.as_of` falls in, when it is still under way (as_of is not 31 December)
    /// and has data: its figures are a partial year. `null` otherwise.
    pub partial_year: Option<i32>,
    /// Every year with a counted printing, a card's first printing or a set release, oldest
    /// first. A year with no data is absent, not zero.
    pub years: Vec<AlmanacYear>,
    /// The most common keywords over every card (at most 8), each with its count per year
    /// for every entry of `years` (zeros included), so a few keywords can be charted across
    /// time.
    pub keyword_trends: Vec<AlmanacKeywordTrend>,
}

/// One calendar year. Two units: **printings** (every counted printing released that year)
/// and **new cards** (each distinct card counted once, in the year of its first counted
/// printing — so a reprint never dilutes a later year's design figures).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacYear {
    pub year: i32,
    /// Printings released this year (joke sets included).
    pub printings: u32,
    /// Of those, the ones the provider flags as a first printing / a reprint. A printing it
    /// flags neither way is in `printings` only.
    pub new_printings: u32,
    pub reprint_printings: u32,
    /// Distinct cards first printed this year — the unit of every figure below.
    pub new_cards: u32,
    /// Of `new_cards`, the lands (any face): excluded from the mana value and colour figures.
    pub lands: u32,
    /// Mean mana value of the non-land new cards; `null` when none has one.
    pub avg_mana_value: Option<f64>,
    /// The non-land new cards by their own colours.
    pub colors: AlmanacColorCounts,
    /// New creatures (front face) whose power and toughness are both plain integers — the
    /// ones averaged below (`*`, `1+*`, `X` … are skipped).
    pub creatures_averaged: u32,
    pub avg_power: Option<f64>,
    pub avg_toughness: Option<f64>,
    /// Mean rules-text length in characters (every face's text, reminder text included; a
    /// card with none counts as 0).
    pub avg_rules_text_chars: Option<f64>,
    /// Mean number of keyword abilities per new card.
    pub avg_keywords: Option<f64>,
    /// The year's most common keywords among its new cards (at most 8; count desc, then name).
    pub top_keywords: Vec<AlmanacKeywordCount>,
    /// Sets released this year (paper, of a counted set type).
    pub sets_released: u32,
    /// `sets_released` by set type, most first.
    pub sets_by_type: Vec<AlmanacSetTypeCount>,
}

/// A keyword and how many cards carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacKeywordCount {
    pub keyword: String,
    pub cards: u32,
}

/// One keyword's new-card count, year by year.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacKeywordTrend {
    pub keyword: String,
    /// Cards carrying it over every year.
    pub cards: u32,
    /// One entry per `years` entry, in the same order.
    pub by_year: Vec<AlmanacYearCount>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacYearCount {
    pub year: i32,
    pub cards: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacSetTypeCount {
    /// The provider's set type (e.g. `expansion`, `commander`); `unknown` when unset.
    pub set_type: String,
    pub sets: u32,
}

/// `GET /api/games/{game}/stats/records`: the catalog's superlatives.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacRecords {
    pub method: AlmanacMethod,
    /// The records with data, in a fixed order.
    pub records: Vec<AlmanacRecord>,
    /// The keys of records left out because the catalog has nothing to rank for them (e.g.
    /// `most_rulings` before rulings were ever imported) — absent, never a row of zeros.
    pub unavailable: Vec<String>,
}

/// One superlative: its top cards (at most 5), best first; ties break by name.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacRecord {
    /// Stable id: `longest_name`, `shortest_name`, `longest_rules_text`, `highest_mana_value`,
    /// `most_colored_pips`, `biggest_power`, `biggest_toughness`, `most_keywords`,
    /// `most_printings`, `most_rulings`, `oldest_never_reprinted`.
    pub key: String,
    /// What `value` measures: `characters`, `mana_value`, `pips`, `power`, `toughness`,
    /// `keywords`, `printings`, `rulings` or `year`.
    pub unit: String,
    pub entries: Vec<AlmanacRecordEntry>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacRecordEntry {
    /// The card's newest counted printing (its card page link).
    pub card: CardResponse,
    pub value: f64,
    /// A short qualifier where the value needs one (the first printing's date for
    /// `oldest_never_reprinted`); `null` otherwise.
    pub detail: Option<String>,
}

/// `GET /api/games/{game}/stats/color-pie`: what each colour actually does, by function tag.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacColorPie {
    pub method: AlmanacMethod,
    /// `false` when no function (oracle) tags have been imported: then `tags` is empty and
    /// nothing is known — not "no card does anything". `true` otherwise.
    pub available: bool,
    /// Every counted non-land card per colour bucket — the denominator of a share.
    pub totals: AlmanacColorCounts,
    /// The curated tags present in the catalog, in a fixed order.
    pub tags: Vec<AlmanacPieTag>,
    /// Curated tags the imported tag data doesn't have (omitted from `tags`).
    pub missing_tags: Vec<String>,
}

/// One function tag across the colour buckets: distinct non-land cards carrying it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacPieTag {
    /// The tag's slug as stored (the `otag:` search value).
    pub slug: String,
    pub label: String,
    pub description: Option<String>,
    /// Cards carrying it, over every bucket.
    pub cards: u32,
    pub counts: AlmanacColorCounts,
}

/// `GET /api/games/{game}/stats/function-tags`: the **whole** function (oracle) tag
/// vocabulary over the counted cards — not the colour pie's curated list. The unit is the
/// card (`oracle_id`) as everywhere in the almanac, joke sets excluded; unlike the colour pie,
/// **lands are included** (a land can ramp, fix or draw).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacFunctionTags {
    pub method: AlmanacMethod,
    /// `false` when no function tags have been imported: `total_tags` and `tagged_cards` are
    /// then 0 and `top` / `trends` empty — unknown, not "no card does anything" — while `cards`,
    /// `years`, `rarities` and `types` still describe the counted cards.
    pub available: bool,
    /// How many tags the imported vocabulary has (whether or not a counted card carries
    /// them).
    pub total_tags: u32,
    /// Counted cards (= `method.cards`), the denominator of every `share`.
    pub cards: u32,
    /// Counted cards carrying at least one tag.
    pub tagged_cards: u32,
    /// The tags most cards carry (at most 50): count desc, then slug.
    pub top: Vec<AlmanacFunctionTag>,
    /// The year `method.as_of` falls in while still under way (as the timeline's).
    pub partial_year: Option<i32>,
    /// Each year's new cards (first counted printing that year) — the denominators of
    /// `trends[].by_year[].share`. Oldest first; only years with new cards.
    pub years: Vec<AlmanacYearCount>,
    /// Each main rarity's counted cards, by the card's first printing (`common`,
    /// `uncommon`, `rare`, `mythic`; other rarities aren't bucketed).
    pub rarities: Vec<AlmanacBucketCount>,
    /// Each card type's counted cards, by the front face (an artifact creature counts in
    /// both).
    pub types: Vec<AlmanacBucketCount>,
    /// The first 12 of `top`, broken down by year, rarity and card type.
    pub trends: Vec<AlmanacTagTrend>,
}

/// One function tag over the counted cards.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacFunctionTag {
    /// The tag's slug (the `otag:` search value).
    pub slug: String,
    pub label: String,
    pub description: Option<String>,
    /// Counted cards carrying it (hierarchy-expanded: a parent counts its children's cards).
    /// Our own count over the almanac's cards, so it can be below the tag lookup's `count`,
    /// which counts every stored card (tokens, joke cards …).
    pub cards: u32,
    /// `cards` ÷ every counted card, 0–1 (4 dp).
    pub share: f64,
}

/// A named bucket's counted cards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacBucketCount {
    pub key: String,
    pub cards: u32,
}

/// A tag's cards within one bucket, and their share of the bucket's cards (0–1, 4 dp; 0 for
/// an empty bucket).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacBucketShare {
    pub key: String,
    pub cards: u32,
    pub share: f64,
}

/// One tag's new-card count in one year, as a share of that year's new cards.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacTagYear {
    pub year: i32,
    pub cards: u32,
    pub share: f64,
}

/// One top tag broken down: per year (new cards — "is removal getting more common?"), per
/// first-printing rarity and per front-face card type, one entry per `years` / `rarities` /
/// `types` entry, in the same order (zeros included).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AlmanacTagTrend {
    pub slug: String,
    pub label: String,
    pub cards: u32,
    pub by_year: Vec<AlmanacTagYear>,
    pub by_rarity: Vec<AlmanacBucketShare>,
    pub by_type: Vec<AlmanacBucketShare>,
}
