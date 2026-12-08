//! The compact shapes `get_holdings_analysis` answers with, and the projections onto them.
//!
//! `summary` and `sets` read their cores' typed results. The four cached reads (`breakdown`,
//! `value_history`, `value_change`, `movers`) answer the analytics cache's JSON body — the
//! exact bytes the REST route serves — so they are decoded here through `Deserialize`
//! mirrors of just the fields projected (the REST DTOs are `Serialize`-only wire types and
//! stay untouched), then bounded:
//!
//! - `sets`: [`SETS_PER_PAGE`] sets a page, in the core's order (newest set first);
//! - `value_history`: the REST route's own down-sampled `range` series (never the full
//!   daily one), then at most [`MAX_HISTORY_POINTS`] points, the newest kept;
//! - `breakdown` and `movers`: already bounded by their cores (ten top holdings; five
//!   gainers and five losers per kind, one window).

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::handlers::shared::CollectionSummary;
use crate::handlers::shared::holdings::CollectionSet;
use crate::mcp::dto::{CardLine, Links};
use crate::mcp::tools::ToolFailure;
use crate::mcp::tools::products::ProductSummary;

/// Sets one `sets` page carries.
pub const SETS_PER_PAGE: usize = 50;
/// Most points a `value_history` answer carries (every REST `range` but a long `all` fits).
pub const MAX_HISTORY_POINTS: usize = 60;

/// Decode a cached analytics body. It is our own serialised payload, so a failure is an
/// internal error (logged, reported generically).
fn decode<T: for<'de> Deserialize<'de>>(body: &[u8], what: &str) -> Result<T, ToolFailure> {
    serde_json::from_slice(body)
        .map_err(|err| AppError::Internal(format!("decode cached {what}: {err}")).into())
}

// ---------- summary ----------

/// The list's cards in aggregate.
#[derive(Debug, Serialize)]
pub struct SummaryOut {
    /// The set code the figures are scoped to, or `null` for the whole list.
    pub set: Option<String>,
    /// Distinct printings held.
    pub unique_cards: i64,
    /// Copies held, regular + foil.
    pub total_copies: i64,
    /// Market value of those copies, USD (regular at the regular price, foil at the foil
    /// price); `null` when nothing held is priced.
    pub total_value_usd: Option<String>,
    /// The part of `total_value_usd` in copies priced under $1 each; `null` when nothing
    /// held is priced.
    pub bulk_value_usd: Option<String>,
}

pub fn summary(set: Option<String>, summary: CollectionSummary) -> SummaryOut {
    SummaryOut {
        set,
        unique_cards: summary.unique_cards,
        total_copies: summary.total_cards,
        total_value_usd: summary.total_value_usd,
        bulk_value_usd: summary.bulk_value_usd,
    }
}

// ---------- sets ----------

#[derive(Debug, Serialize)]
pub struct SetsOut {
    /// This page's sets, newest set first.
    pub sets: Vec<HeldSet>,
    pub page: u64,
    /// How many sets the list holds cards in.
    pub total_sets: u64,
    /// Whether a later page has more.
    pub has_more: bool,
}

/// One set the list holds cards in, and how much of it.
#[derive(Debug, Serialize)]
pub struct HeldSet {
    pub code: String,
    pub name: String,
    pub released_at: Option<String>,
    /// Distinct cards in the set (the completion denominator).
    pub set_cards: i32,
    /// Distinct cards of the set held (the app's "N/M" completion numerator).
    pub held_cards: i64,
    /// `held_cards / set_cards × 100`, one decimal; `null` when the set lists no cards.
    pub completion_pct: Option<f64>,
    /// Copies held in the set, regular + foil.
    pub held_copies: i64,
    /// Market value of those copies, USD; `null` when none is priced.
    pub held_value_usd: Option<String>,
    /// An absolute link to the set's page.
    pub url: String,
}

/// One page of the core's set tiles (`page` is 1-based and already range-checked).
pub fn sets(links: &Links, game: &str, all: Vec<CollectionSet>, page: u64) -> SetsOut {
    let total_sets = all.len() as u64;
    let skip = usize::try_from(page.saturating_sub(1))
        .unwrap_or(usize::MAX)
        .saturating_mul(SETS_PER_PAGE);
    let sets: Vec<HeldSet> = all
        .into_iter()
        .skip(skip)
        .take(SETS_PER_PAGE)
        .map(|set| HeldSet {
            url: links.set_page(game, &set.code),
            completion_pct: completion(set.owned_cards, set.card_count),
            code: set.code,
            name: set.name,
            released_at: set.released_at,
            set_cards: set.card_count,
            held_cards: set.owned_cards,
            held_copies: set.owned_copies,
            held_value_usd: set.owned_value_usd,
        })
        .collect();
    let shown = skip.saturating_add(sets.len()) as u64;
    SetsOut {
        sets,
        page,
        total_sets,
        has_more: shown < total_sets,
    }
}

fn completion(held: i64, of: i32) -> Option<f64> {
    (of > 0).then(|| (held as f64 * 1000.0 / f64::from(of)).round() / 10.0)
}

// ---------- the card line inside a cached body ----------

/// The fields of a cached body's `Card` this tool projects.
#[derive(Debug, Deserialize)]
struct CardIn {
    id: String,
    name: String,
    set_code: String,
    collector_number: String,
    type_line: Option<String>,
    mana_cost: Option<String>,
    prices: PricesIn,
}

#[derive(Debug, Deserialize)]
struct PricesIn {
    usd: Option<String>,
    usd_foil: Option<String>,
}

impl From<CardIn> for CardLine {
    fn from(card: CardIn) -> Self {
        Self {
            id: card.id,
            name: card.name,
            set_code: card.set_code,
            collector_number: card.collector_number,
            type_line: card.type_line,
            mana_cost: card.mana_cost,
            usd: card.prices.usd,
            usd_foil: card.prices.usd_foil,
        }
    }
}

// ---------- breakdown ----------

#[derive(Debug, Deserialize)]
struct BreakdownIn {
    summary: SummaryIn,
    rarity: Vec<Bucket>,
    color: Vec<Bucket>,
    card_type: Vec<Bucket>,
    finish: Vec<Bucket>,
    top: Vec<TopIn>,
    unpriced_cards: i64,
}

#[derive(Debug, Deserialize)]
struct SummaryIn {
    unique_cards: i64,
    total_cards: i64,
    total_value_usd: Option<String>,
    bulk_value_usd: Option<String>,
}

/// One bucket of a facet, as the REST breakdown reports it.
#[derive(Debug, Deserialize, Serialize)]
pub struct Bucket {
    pub key: String,
    /// Distinct cards in the bucket.
    pub cards: i64,
    /// Copies in the bucket.
    pub copies: i64,
    /// Market value of the bucket's copies, USD; `null` when none is priced.
    pub value_usd: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TopIn {
    card: CardIn,
    quantity: i32,
    foil_quantity: i32,
    value_usd: String,
}

#[derive(Debug, Serialize)]
pub struct BreakdownOut {
    pub summary: SummaryOut,
    pub rarity: Vec<Bucket>,
    pub color: Vec<Bucket>,
    pub card_type: Vec<Bucket>,
    pub finish: Vec<Bucket>,
    /// The most valuable holdings by held value (price × copies), highest first, at most ten.
    pub top: Vec<TopHolding>,
    /// Distinct cards contributing no value because no finish they are held in is priced.
    pub unpriced_cards: i64,
}

#[derive(Debug, Serialize)]
pub struct TopHolding {
    #[serde(flatten)]
    pub card: CardLine,
    pub quantity: i32,
    pub foil_quantity: i32,
    /// The held value (price × copies), USD.
    pub value_usd: String,
}

pub fn breakdown(body: &[u8]) -> Result<BreakdownOut, ToolFailure> {
    let b: BreakdownIn = decode(body, "breakdown")?;
    Ok(BreakdownOut {
        summary: SummaryOut {
            set: None,
            unique_cards: b.summary.unique_cards,
            total_copies: b.summary.total_cards,
            total_value_usd: b.summary.total_value_usd,
            bulk_value_usd: b.summary.bulk_value_usd,
        },
        rarity: b.rarity,
        color: b.color,
        card_type: b.card_type,
        finish: b.finish,
        top: b
            .top
            .into_iter()
            .map(|t| TopHolding {
                card: t.card.into(),
                quantity: t.quantity,
                foil_quantity: t.foil_quantity,
                value_usd: t.value_usd,
            })
            .collect(),
        unpriced_cards: b.unpriced_cards,
    })
}

// ---------- value history ----------

#[derive(Debug, Deserialize)]
struct HistoryIn {
    data: Vec<ValuePoint>,
}

/// One day of the series.
#[derive(Debug, Deserialize, Serialize)]
pub struct ValuePoint {
    pub date: String,
    /// The cards' value that day, USD; `null` before any held card has a price.
    pub value_usd: Option<String>,
    /// The sealed products' value that day, USD; `null` before any held product has a price.
    pub sealed_value_usd: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct HistoryOut {
    /// The window and resolution read (the REST `range`).
    pub range: &'static str,
    /// Oldest day first.
    pub points: Vec<ValuePoint>,
    /// Points in the series before any cap.
    pub point_count: usize,
    /// Whether older points were dropped to keep the newest [`MAX_HISTORY_POINTS`].
    pub truncated: bool,
}

pub fn history(body: &[u8], range: &'static str) -> Result<HistoryOut, ToolFailure> {
    let mut points = decode::<HistoryIn>(body, "value history")?.data;
    let point_count = points.len();
    let truncated = point_count > MAX_HISTORY_POINTS;
    if truncated {
        points.drain(..point_count - MAX_HISTORY_POINTS);
    }
    Ok(HistoryOut {
        range,
        points,
        point_count,
        truncated,
    })
}

// ---------- value change ----------

/// The REST value-change payload, small enough to pass through whole.
#[derive(Debug, Deserialize, Serialize)]
pub struct ValueChangeOut {
    pub window: String,
    pub cards: Change,
    pub sealed: Change,
    pub total: Change,
}

/// One kind's value at its latest capture and its movement over the window.
#[derive(Debug, Deserialize, Serialize)]
pub struct Change {
    pub as_of: Option<String>,
    pub value_usd: Option<String>,
    pub previous_usd: Option<String>,
    pub change_usd: Option<String>,
    pub change_pct: Option<f64>,
}

pub fn value_change(body: &[u8]) -> Result<ValueChangeOut, ToolFailure> {
    decode(body, "value change")
}

// ---------- movers ----------

#[derive(Debug, Deserialize)]
struct MoverListIn<T> {
    gainers: Vec<T>,
    losers: Vec<T>,
}

#[derive(Debug, Deserialize)]
struct CardMoverIn {
    card: CardIn,
    quantity: i32,
    foil_quantity: i32,
    foil: bool,
    price_now: String,
    price_prev: String,
    change_usd: String,
    change_pct: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct ProductIn {
    id: String,
    name: String,
    set_code: String,
    set_name: Option<String>,
    product_type: String,
    released_at: Option<String>,
    prices: ProductPricesIn,
}

#[derive(Debug, Deserialize)]
struct ProductPricesIn {
    usd: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SealedMoverIn {
    product: ProductIn,
    quantity: i32,
    foil_quantity: i32,
    foil: bool,
    price_now: String,
    price_prev: String,
    change_usd: String,
    change_pct: Option<f64>,
}

/// One window's movers, per kind.
#[derive(Debug, Serialize)]
pub struct MoversOut {
    pub window: &'static str,
    /// The newest card snapshot the card movements are measured to (`null`: no held card
    /// has price history).
    pub as_of: Option<String>,
    pub card_gainers: Vec<CardMover>,
    pub card_losers: Vec<CardMover>,
    /// The newest sealed-product snapshot the sealed movements are measured to.
    pub sealed_as_of: Option<String>,
    pub sealed_gainers: Vec<SealedMover>,
    pub sealed_losers: Vec<SealedMover>,
}

/// How one held printing's single-copy price moved.
#[derive(Debug, Serialize)]
pub struct CardMover {
    #[serde(flatten)]
    pub card: CardLine,
    pub quantity: i32,
    pub foil_quantity: i32,
    #[serde(flatten)]
    pub movement: Movement,
}

/// How one held sealed product's single-copy price moved.
#[derive(Debug, Serialize)]
pub struct SealedMover {
    pub product: ProductSummary,
    pub quantity: i32,
    pub foil_quantity: i32,
    #[serde(flatten)]
    pub movement: Movement,
}

/// A single copy's price movement (never multiplied by the copies held).
#[derive(Debug, Serialize)]
pub struct Movement {
    /// Whether the prices are the foil finish's.
    pub foil: bool,
    pub price_now: String,
    pub price_prev: String,
    pub change_usd: String,
    pub change_pct: Option<f64>,
}

pub fn movers(
    body: &[u8],
    window: &'static str,
    links: &Links,
    game: &str,
) -> Result<MoversOut, ToolFailure> {
    let mut all: serde_json::Value = decode(body, "movers")?;
    // The `day` window reports its own (possibly fallback) snapshot date.
    let as_of_key = if window == "day" {
        "day_as_of"
    } else {
        "as_of"
    };
    let as_of = all[as_of_key].as_str().map(str::to_string);
    let sealed_as_of = all["sealed"][as_of_key].as_str().map(str::to_string);
    let cards: MoverListIn<CardMoverIn> = decode_value(all[window].take())?;
    let sealed: MoverListIn<SealedMoverIn> = decode_value(all["sealed"][window].take())?;

    let card = |m: CardMoverIn| CardMover {
        card: m.card.into(),
        quantity: m.quantity,
        foil_quantity: m.foil_quantity,
        movement: Movement {
            foil: m.foil,
            price_now: m.price_now,
            price_prev: m.price_prev,
            change_usd: m.change_usd,
            change_pct: m.change_pct,
        },
    };
    let product = |m: SealedMoverIn| SealedMover {
        product: ProductSummary {
            url: links.product_page(game, &m.product.id),
            id: m.product.id,
            name: m.product.name,
            set_code: m.product.set_code,
            set_name: m.product.set_name,
            product_type: m.product.product_type,
            released_at: m.product.released_at,
            usd: m.product.prices.usd,
        },
        quantity: m.quantity,
        foil_quantity: m.foil_quantity,
        movement: Movement {
            foil: m.foil,
            price_now: m.price_now,
            price_prev: m.price_prev,
            change_usd: m.change_usd,
            change_pct: m.change_pct,
        },
    };
    Ok(MoversOut {
        window,
        as_of,
        card_gainers: cards.gainers.into_iter().map(card).collect(),
        card_losers: cards.losers.into_iter().map(card).collect(),
        sealed_as_of,
        sealed_gainers: sealed.gainers.into_iter().map(product).collect(),
        sealed_losers: sealed.losers.into_iter().map(product).collect(),
    })
}

fn decode_value<T: for<'de> Deserialize<'de>>(value: serde_json::Value) -> Result<T, ToolFailure> {
    serde_json::from_value(value)
        .map_err(|err| AppError::Internal(format!("decode cached movers: {err}")).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn set(code: &str, card_count: i32, owned_cards: i64) -> CollectionSet {
        CollectionSet {
            code: code.into(),
            name: code.to_uppercase(),
            set_type: None,
            released_at: None,
            card_count,
            icon_svg_uri: None,
            parent_set_code: None,
            has_drops: false,
            drop_noun: None,
            has_subtypes: false,
            owned_cards,
            owned_copies: owned_cards,
            owned_value_usd: None,
            owned_bulk_value_usd: None,
        }
    }

    #[test]
    fn sets_page_in_the_cores_order_with_exact_counts() {
        let links = Links::new("https://cards.example");
        let all: Vec<CollectionSet> = (0..120).map(|i| set(&format!("s{i}"), 3, 1)).collect();
        let first = sets(&links, "mtg", all, 1);
        assert_eq!(first.sets.len(), SETS_PER_PAGE);
        assert_eq!(first.sets[0].code, "s0");
        assert_eq!((first.total_sets, first.has_more), (120, true));
        assert_eq!(first.sets[0].completion_pct, Some(33.3));
        assert_eq!(first.sets[0].url, "https://cards.example/cards/mtg/sets/s0");

        let all: Vec<CollectionSet> = (0..120).map(|i| set(&format!("s{i}"), 0, 1)).collect();
        let last = sets(&links, "mtg", all, 3);
        assert_eq!(last.sets.len(), 20);
        assert_eq!(last.sets[0].code, "s100");
        assert!(!last.has_more);
        assert_eq!(last.sets[0].completion_pct, None);
        let past = sets(&links, "mtg", vec![set("a", 1, 1)], 5);
        assert!(past.sets.is_empty() && !past.has_more);
    }

    #[test]
    fn a_long_history_keeps_the_newest_points() {
        let data: Vec<_> = (0..75)
            .map(|i| json!({ "date": format!("d{i:03}"), "value_usd": "1.00", "sealed_value_usd": null }))
            .collect();
        let body = serde_json::to_vec(&json!({ "data": data })).unwrap();
        let out = history(&body, "all").expect("decodes");
        assert_eq!(out.points.len(), MAX_HISTORY_POINTS);
        assert_eq!((out.point_count, out.truncated), (75, true));
        assert_eq!(out.points[0].date, "d015");
        assert_eq!(out.points.last().unwrap().date, "d074");

        let body = serde_json::to_vec(&json!({ "data": [] })).unwrap();
        let out = history(&body, "30d").expect("decodes");
        assert!(out.points.is_empty() && !out.truncated);
    }

    #[test]
    fn a_body_that_does_not_decode_is_an_internal_failure() {
        let failure = history(b"not json", "7d").expect_err("refused");
        assert!(!failure.0.contains("not json"), "{}", failure.0);
    }
}
