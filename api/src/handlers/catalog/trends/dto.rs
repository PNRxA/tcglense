//! The market trends' wire types. Money is a 2-dp USD **string** (signed for a change, like
//! the collection movers), counts are plain numbers, percentages `f64` (`null` only for a zero
//! baseline). Every list may be empty and every date `null`: an empty or too-short price
//! history is a well-formed 200, never an error.

use serde::Serialize;

use crate::handlers::shared::{CardResponse, ProductResponse};

/// The catalog-wide market trends for one window: singles and sealed, each compared between
/// its own two snapshot dates.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct MarketTrends {
    /// The window answered (`day` / `week` / `month` / `year` / `two_year` / `three_year`).
    pub window: String,
    /// The baseline price floor the four percentage lists (`pct_gainers` / `pct_losers`, both
    /// series) apply, 2-dp USD: an item ranks there only when its represented finish cost at
    /// least this at the baseline, so penny items can't dominate a percent ranking. The `$`
    /// lists have no floor.
    pub min_price_usd: String,
    pub singles: SinglesTrends,
    pub sealed: SealedTrends,
}

/// The singles (card printings) side. A folded foil-★ variant never appears on its own (its
/// base printing carries its foil price); etched prices take no part. A printing released
/// after `baseline` (the printing's date, else its set's) is not compared, nor is a finish
/// whose two prices are implausible (the lower under $0.10 and the higher at least 500× it) —
/// absent from every list and count below.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SinglesTrends {
    /// The newest completely captured card price snapshot (`YYYY-MM-DD`) — a day still being
    /// captured is not used until its capture finishes; `null` with no history at all.
    pub latest: Option<String>,
    /// The snapshot compared **to** — normally `latest`; for `day`, when the latest capture
    /// moved nothing (an unchanged feed), the previous capture that did move.
    pub as_of: Option<String>,
    /// The snapshot compared **from**: the newest capture at or before `as_of` minus the
    /// window. `null` when the history doesn't reach back that far (every list then empty).
    pub baseline: Option<String>,
    /// Top gainers by cent change, at most 25 (as is every mover list). Each row is the finish
    /// (regular or foil) whose price moved the most, priced at both dates.
    pub gainers: Vec<TrendCardMover>,
    /// Top losers by cent change (most negative first).
    pub losers: Vec<TrendCardMover>,
    /// Top gainers by percent change, among finishes priced at least `min_price_usd` at the
    /// baseline (the finish with the biggest percent move represents the card).
    pub pct_gainers: Vec<TrendCardMover>,
    /// Top losers by percent change, same floor.
    pub pct_losers: Vec<TrendCardMover>,
    /// The window's **compared** market: every listed printing compared (priced at both dates
    /// and not excluded), each counted once at its primary finish (regular when priced at both
    /// dates, else foil). Like-for-like, so it covers fewer printings as the window lengthens —
    /// `total` is the whole market.
    pub market: TrendStats,
    /// The whole singles market on `latest`, the same for every window and floor.
    pub total: MarketTotal,
    /// `market` split by rarity, known rarities first (common, uncommon, rare, mythic,
    /// special, bonus), only those present.
    pub by_rarity: Vec<TrendBucket>,
    /// `market` split by the primary finish's **baseline** price: always all five tiers,
    /// keyed `under_1`, `1_to_5`, `5_to_20`, `20_to_100`, `100_plus` (USD, lower bound
    /// inclusive).
    pub by_price_tier: Vec<TrendBucket>,
    /// The sets whose summed singles value rose the most, by percent.
    pub sets_up: Vec<TrendSet>,
    /// The sets whose summed singles value fell the most, by percent.
    pub sets_down: Vec<TrendSet>,
    /// The minimum priced printings a set needs to rank in `sets_up` / `sets_down`.
    pub set_min_priced: u32,
}

/// The sealed-product side, with its own snapshot dates (the sealed feed has its own cadence).
/// A product released after `baseline` and an implausible price pair are not compared, as for
/// singles.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SealedTrends {
    pub latest: Option<String>,
    pub as_of: Option<String>,
    pub baseline: Option<String>,
    pub gainers: Vec<TrendProductMover>,
    pub losers: Vec<TrendProductMover>,
    pub pct_gainers: Vec<TrendProductMover>,
    pub pct_losers: Vec<TrendProductMover>,
    /// Every product compared (priced at both dates and not excluded), counted once at its
    /// primary finish.
    pub market: TrendStats,
    /// The whole sealed market on `latest`, the same for every window and floor.
    pub total: MarketTotal,
}

/// A series' **total market value**: every item priced on the series' latest completely
/// captured date, one copy each at its primary finish for a single date — regular when priced,
/// else foil (singles: the listed printings only, so a folded foil-★ variant never counts on its
/// own). Unlike `market`, nothing is paired: there is no baseline, so neither the
/// released-after-baseline guard nor the implausible-pair guard applies, and the figure is the
/// same whichever window or `min_price` is asked for.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct MarketTotal {
    /// The date it is priced on (`YYYY-MM-DD`): the series' `latest`, which `as_of` can trail
    /// by one capture on the `day` window. `null` with no history at all.
    pub as_of: Option<String>,
    /// How many items are priced on `as_of`.
    pub priced: u32,
    /// Their summed price, 2-dp USD (`"0.00"` with no history).
    pub total_usd: String,
}

/// One card printing's price movement in one finish.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TrendCardMover {
    pub card: CardResponse,
    /// Whether the prices below are the foil finish's.
    pub foil: bool,
    /// The finish's price at the baseline, 2-dp USD.
    pub price_prev: String,
    /// The finish's price at `as_of`, 2-dp USD.
    pub price_now: String,
    /// `price_now − price_prev`, signed 2-dp USD (e.g. `"-3.50"`).
    pub change_usd: String,
    /// The change as a percent of `price_prev`.
    pub change_pct: Option<f64>,
}

/// One sealed product's price movement in one finish.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TrendProductMover {
    pub product: ProductResponse,
    pub foil: bool,
    pub price_prev: String,
    pub price_now: String,
    pub change_usd: String,
    pub change_pct: Option<f64>,
}

/// Totals over a group of compared items — priced at both dates, neither released after the
/// baseline nor an implausible pair — each counted once at its primary finish.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TrendStats {
    /// How many items are compared.
    pub priced: u32,
    /// How many of them rose / fell / held.
    pub up: u32,
    pub down: u32,
    pub unchanged: u32,
    /// Their summed price at the baseline, 2-dp USD.
    pub total_prev: String,
    /// Their summed price at `as_of`, 2-dp USD.
    pub total_now: String,
    /// `total_now − total_prev`, signed 2-dp USD.
    pub change_usd: String,
    /// The change as a percent of `total_prev`; `null` when nothing is priced.
    pub change_pct: Option<f64>,
}

/// One named slice of the singles market (a rarity or a price tier).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TrendBucket {
    /// The rarity as stored (e.g. `mythic`), or the price-tier key.
    pub key: String,
    pub stats: TrendStats,
}

/// One set's summed singles movement.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TrendSet {
    /// The set code (lowercase) — `/api/games/{game}/sets/{code}` and its icon route.
    pub code: String,
    /// The set's name; the upper-cased code when the set row is missing.
    pub name: String,
    pub set_type: Option<String>,
    pub released_at: Option<String>,
    pub stats: TrendStats,
}
