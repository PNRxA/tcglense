//! The set stats' wire types. Counts are plain numbers, money a 2-dp USD **string**, shares
//! `f64` in `0..=1`. Every list may be empty and every optional block `null`: a set with
//! nothing to say about a stat (no mana values, no prices, no reprint flags) answers that,
//! never an error.
//!
//! Two denominators, named on every field: **printings** are the set's grid rows (a folded
//! foil-★ is not a printing of its own) and **cards** are those printings folded by gameplay
//! identity (`oracle_id`, else the name), so five treatments of one card count once.

use serde::Serialize;

/// The catalog statistics of one set — the same for every visitor.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SetStats {
    /// The set's code, canonical (lower-case).
    pub code: String,
    /// The set's printings: its grid rows, exact.
    pub printings: u64,
    /// Distinct cards among those printings (folded by `oracle_id`, else by name).
    pub cards: u64,
    /// Cards by colour identity — a partition of `cards`. Keys: `white` / `blue` / `black` /
    /// `red` / `green` (one colour), `multicolor` (two or more), `colorless` (none), and
    /// `land` for every card whose front face is a land, whatever its identity. Display
    /// order; empty buckets left out.
    pub colors: Vec<SetStatBucket>,
    /// Printings by rarity — a partition of `printings`. Scryfall's keys (`common` /
    /// `uncommon` / `rare` / `mythic` / `special` / `bonus`, any other as stored), `unknown`
    /// for none. Canonical order; empty buckets left out.
    pub rarities: Vec<SetStatBucket>,
    /// Cards on the mana curve — `curve_cards` of them, bucketed `0`..`6` then `7+` by mana
    /// value. Empty when `curve_cards` is 0.
    pub mana_curve: Vec<SetStatBucket>,
    /// The cards the curve counts: not lands, not tokens / emblems / art cards and the other
    /// non-cast layouts or never-cast types (Conspiracy, Attraction, Contraption, Stickers,
    /// Dungeon, Plane, Phenomenon, Scheme, Vanguard), and with a mana value.
    pub curve_cards: u64,
    /// The curve cards' mean mana value, leaving out any above 16 (the highest of a real
    /// card — above it is an Un-card joke, still in `7+`); `null` when none is left.
    pub average_mana_value: Option<f64>,
    /// Cards by card type on the front face (`Creature`, `Artifact`, `Enchantment`,
    /// `Instant`, `Sorcery`, `Planeswalker`, `Land`, `Battle`, else `Other`). A multi-typed
    /// card counts once in **each** of its types, so the counts can sum past `cards`.
    pub card_types: Vec<SetStatBucket>,
    /// The most common keyword abilities, by cards carrying them, at most 10.
    pub keywords: Vec<SetStatBucket>,
    /// Distinct keywords across the set (the length `keywords` is cut from).
    pub keyword_count: u64,
    /// New cards vs reprints, over `cards`. `null` when no printing carries a reprint flag.
    pub reprints: Option<SetReprints>,
    /// The most credited artists, by printings, at most 10.
    pub artists: Vec<SetArtist>,
    /// Distinct credited artists across the set.
    pub artist_count: u64,
    /// Printings with no artist credit.
    pub uncredited_printings: u64,
    /// What one of each printing costs. `null` when no printing is priced.
    pub cost: Option<SetCost>,
}

/// One bucket of a distribution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SetStatBucket {
    /// The bucket's stable key (see the field it rides on).
    pub key: String,
    /// What the bucket counts — cards or printings, per its field.
    pub count: u64,
}

/// New cards vs reprints, over the set's distinct cards. A card is **new** when any of its
/// printings here is flagged as not a reprint (it was first printed in this set), a
/// **reprint** when every flagged printing is one, and **unknown** when none is flagged —
/// never counted as new.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SetReprints {
    pub new_cards: u64,
    pub reprints: u64,
    pub unknown: u64,
}

/// One artist credit and the printings it is on. A joint credit (`"A & B"`) counts for each
/// artist only when the printing carries one artist id per name; otherwise the credit is kept
/// whole (a duo credited under one name stays one artist).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SetArtist {
    pub name: String,
    pub printings: u64,
}

/// Cost to complete the set — one copy of each printing in its cheapest finish (the lower
/// of regular and foil; etched ignored), the definition the collection's "missing from this
/// set" uses, so it equals what that reports for a collection holding none of the set. An
/// unpriced printing adds nothing and is counted in `unpriced`, never valued at zero.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SetCost {
    /// The summed cheapest-finish prices, 2-dp USD.
    pub total_usd: String,
    /// Printings with a regular or foil price.
    pub priced: u64,
    /// Printings with neither (they add nothing to `total_usd`).
    pub unpriced: u64,
    /// The dearest printings by cheapest-finish price, at most 5; ties in collector order.
    pub top: Vec<SetValueCard>,
    /// `top`'s summed price, 2-dp USD.
    pub top_usd: String,
    /// `top_usd` as a share of `total_usd` (`0..=1`). `null` when fewer than six printings
    /// are priced (the top five would be most or all of them) or the total is zero.
    pub top_share: Option<f64>,
}

/// One printing in [`SetCost::top`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SetValueCard {
    /// The card's public id (the card page's).
    pub id: String,
    pub name: String,
    pub collector_number: String,
    /// Its cheapest-finish price, 2-dp USD.
    pub price_usd: String,
    /// Whether that cheapest finish is the foil.
    pub foil: bool,
}
