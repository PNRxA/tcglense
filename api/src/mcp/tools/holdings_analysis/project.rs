//! The compact shapes `get_holdings_analysis` answers with, and the projections onto them.
//!
//! `summary` and `sets` read their cores' typed results. The four cached reads (`breakdown`,
//! `value_history`, `value_change`, `movers`) answer the analytics cache's JSON body — the
//! exact bytes the REST route serves — so they are decoded here through `Deserialize`
//! mirrors of just the fields projected (the REST DTOs are `Serialize`-only wire types and
//! stay untouched), then bounded:
//!
//! - `sets`: [`SETS_PER_PAGE`] sets a page, in the core's order (newest set first); a
//!   collection row also carries its missing totals (`collection::missing_totals_by_set`,
//!   read for that page's sets only);
//! - `set_missing`: [`MISSING_PER_PAGE`] compact card lines a page (no per-row link or image:
//!   the envelope carries the set's page link);
//! - `value_history`: the REST route's own down-sampled `range` series (never the full
//!   daily one), then at most [`MAX_HISTORY_POINTS`] points, the newest kept;
//! - `breakdown` and `movers`: already bounded by their cores (ten top holdings; five
//!   gainers and five losers per kind, one window).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::handlers::collection::{MissingSetPage, MissingTotals};
use crate::handlers::shared::holdings::CollectionSet;
use crate::handlers::shared::product_holdings::ProductHoldingSet;
use crate::handlers::shared::{CollectionEntry, CollectionSummary, Page};
use crate::mcp::dto::{CardLine, Links};
use crate::mcp::tools::ToolFailure;
use crate::mcp::tools::product_holdings::NOTE as PRODUCT_NOTE;
use crate::mcp::tools::products::ProductSummary;

/// Sets one `sets` or `product_sets` page carries.
pub const SETS_PER_PAGE: usize = 50;
/// Drops or treatments one `set_drops` / `set_subtypes` page carries.
pub const GROUPS_PER_PAGE: u64 = 10;
/// Most held printings listed per group (`held_cards` is exact).
pub const MAX_GROUP_CARDS: usize = 30;
/// Most points a `value_history` answer carries (every REST `range` but a long `all` fits).
pub const MAX_HISTORY_POINTS: usize = 60;
/// Missing printings one `set_missing` page carries.
pub const MISSING_PER_PAGE: u64 = 100;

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
    /// The part of `total_value_usd` in copies priced under the bulk cutoff each
    /// (`bulk_cutoff_cents`, default 100 = $1); `null` when nothing held is priced.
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
    /// The part of `held_value_usd` in copies priced under the bulk cutoff each
    /// (`bulk_cutoff_cents`); `null` when none is priced.
    pub held_bulk_value_usd: Option<String>,
    /// The set's cards are grouped into Secret Lair drops: kind "set_drops" lists the held
    /// ones by drop.
    pub has_drops: bool,
    /// The held cards include specially treated printings: kind "set_subtypes" lists them
    /// by treatment.
    pub has_subtypes: bool,
    /// Collection only (`null` on the wish list, and for a set whose details are not synced
    /// yet, which kind "set_missing" can't list either): the set's printings the collection
    /// does not hold, exact — kind "set_missing" lists them. Can differ slightly from
    /// `set_cards − held_cards` (that count includes printings the catalog doesn't list, and
    /// a held card and its held foil-★ twin are two held cards but one printing).
    pub missing_cards: Option<u64>,
    /// Collection only (`null` on the wish list, for a set whose details are not synced yet,
    /// and when no missing printing is priced): one
    /// copy of each missing printing in its cheapest finish, USD.
    pub missing_value_usd: Option<String>,
    /// An absolute link to the set's page.
    pub url: String,
}

/// One page of a list paged in memory: the page's items and the exact totals.
pub struct Window<T> {
    pub items: Vec<T>,
    pub page: u64,
    pub total: u64,
    pub has_more: bool,
}

/// [`SETS_PER_PAGE`] of `all` at 1-based `page` (already range-checked) — the one slice
/// `sets` and `product_sets` page by, so the codes a caller reads more for are the page's.
pub fn window<T>(all: Vec<T>, page: u64) -> Window<T> {
    let total = all.len() as u64;
    let skip = usize::try_from(page.saturating_sub(1))
        .unwrap_or(usize::MAX)
        .saturating_mul(SETS_PER_PAGE);
    let items: Vec<T> = all.into_iter().skip(skip).take(SETS_PER_PAGE).collect();
    let shown = skip.saturating_add(items.len()) as u64;
    Window {
        items,
        page,
        total,
        has_more: shown < total,
    }
}

/// One page of the core's set tiles, with each set's missing totals when `missing` is given
/// (the collection; `None` = the wish list, so both fields are `null` — as they are for a
/// collection set the map leaves out, one with no `card_sets` row).
pub fn sets(
    links: &Links,
    game: &str,
    window: Window<CollectionSet>,
    missing: Option<&HashMap<String, MissingTotals>>,
) -> SetsOut {
    let sets: Vec<HeldSet> = window
        .items
        .into_iter()
        .map(|set| {
            // A code absent from the map has no `card_sets` row (`set_missing` would 404):
            // `null`, never a zero default.
            let totals = missing.and_then(|m| m.get(&set.code).cloned());
            HeldSet {
                url: links.set_page(game, &set.code),
                completion_pct: completion(set.owned_cards, set.card_count),
                code: set.code,
                name: set.name,
                released_at: set.released_at,
                set_cards: set.card_count,
                held_cards: set.owned_cards,
                held_copies: set.owned_copies,
                held_value_usd: set.owned_value_usd,
                held_bulk_value_usd: set.owned_bulk_value_usd,
                has_drops: set.has_drops,
                has_subtypes: set.has_subtypes,
                missing_cards: totals.as_ref().map(|t| t.cards),
                missing_value_usd: totals.and_then(|t| t.value_usd),
            }
        })
        .collect();
    SetsOut {
        sets,
        page: window.page,
        total_sets: window.total,
        has_more: window.has_more,
    }
}

fn completion(held: i64, of: i32) -> Option<f64> {
    (of > 0).then(|| (held as f64 * 1000.0 / f64::from(of)).round() / 10.0)
}

// ---------- set_drops / set_subtypes ----------

/// One page of a set's held cards grouped by Secret Lair drop or by treatment.
#[derive(Debug, Serialize)]
pub struct GroupsOut {
    /// The set code the groups are in.
    pub set: String,
    /// This page's groups, in the set's own order (drops as released; "Other" last).
    pub groups: Vec<HeldGroup>,
    pub page: u64,
    /// How many groups hold at least one card of the list, exact.
    pub total_groups: u64,
    /// Whether a later page has more.
    pub has_more: bool,
}

/// One drop or treatment and the list's cards in it.
#[derive(Debug, Serialize)]
pub struct HeldGroup {
    /// Stable slug; `null` for the drops' catch-all "Other" group.
    pub slug: Option<String>,
    pub title: String,
    /// Distinct printings of the group held, exact (never the group's size in the catalog:
    /// get_set's drops give that, for completion).
    pub held_cards: usize,
    /// Copies held in the group, regular + foil.
    pub held_copies: i64,
    /// The held printings, collector-number order, at most [`MAX_GROUP_CARDS`].
    pub cards: Vec<GroupCard>,
    /// Whether `cards` stops short of `held_cards`.
    pub cards_truncated: bool,
    /// An absolute link to the drop on the set's page (drops only; not for "Other").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// One held printing inside a group.
#[derive(Debug, Serialize)]
pub struct GroupCard {
    /// The printing's `card_id`.
    pub id: String,
    pub name: String,
    pub collector_number: String,
    /// Regular copies held (wanted, on the wish list).
    pub quantity: i32,
    /// Foil copies held (wanted, on the wish list).
    pub foil_quantity: i32,
}

/// Which grouping a [`GroupsOut`] page is: drops link to their place on the set's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    Drops,
    Subtypes,
}

/// A group as both REST groupings answer it (`CollectionDropGroup` /
/// `CollectionSubtypeGroup` share the shape).
pub struct GroupIn {
    pub slug: Option<String>,
    pub title: String,
    pub cards: Vec<CollectionEntry>,
}

/// One REST page of groups, projected and bounded.
pub fn groups(
    links: &Links,
    game: &str,
    set: String,
    grouping: Grouping,
    page: Page<GroupIn>,
) -> GroupsOut {
    let groups = page
        .data
        .into_iter()
        .map(|group| {
            let held_cards = group.cards.len();
            let held_copies = group
                .cards
                .iter()
                .map(|e| i64::from(e.quantity) + i64::from(e.foil_quantity))
                .sum();
            let url = match (grouping, &group.slug) {
                (Grouping::Drops, Some(_)) => Some(links.drop_page(game, &set, &group.title)),
                _ => None,
            };
            HeldGroup {
                slug: group.slug,
                title: group.title,
                held_cards,
                held_copies,
                cards: group
                    .cards
                    .into_iter()
                    .take(MAX_GROUP_CARDS)
                    .map(|e| GroupCard {
                        id: e.card.id,
                        name: e.card.name,
                        collector_number: e.card.collector_number,
                        quantity: e.quantity,
                        foil_quantity: e.foil_quantity,
                    })
                    .collect(),
                cards_truncated: held_cards > MAX_GROUP_CARDS,
                url,
            }
        })
        .collect();
    GroupsOut {
        set,
        groups,
        page: page.page,
        total_groups: page.total,
        has_more: page.has_more,
    }
}

// ---------- product_sets ----------

/// One page of the per-set sealed-product tiles.
#[derive(Debug, Serialize)]
pub struct ProductSetsOut {
    /// This page's sets, newest set first.
    pub sets: Vec<HeldProductSet>,
    pub page: u64,
    /// How many sets the list holds sealed products in, exact.
    pub total_sets: u64,
    /// Whether a later page has more.
    pub has_more: bool,
    /// What the counts mean.
    pub note: &'static str,
}

/// One set the list holds sealed products in.
#[derive(Debug, Serialize)]
pub struct HeldProductSet {
    pub code: String,
    /// `null` when the set has no catalog row.
    pub name: Option<String>,
    /// How many different products of the set are held.
    pub unique_products: i64,
    /// Sealed copies held in the set, regular + foil — never a count of cards.
    pub total_products: i64,
    /// Market value of those sealed copies, USD; `null` when none is priced.
    pub total_value_usd: Option<String>,
    /// An absolute link to the set's page.
    pub url: String,
}

/// One page of the core's sealed set tiles.
pub fn product_sets(
    links: &Links,
    game: &str,
    window: Window<ProductHoldingSet>,
) -> ProductSetsOut {
    let sets: Vec<HeldProductSet> = window
        .items
        .into_iter()
        .map(|set| HeldProductSet {
            url: links.set_page(game, &set.code),
            code: set.code,
            name: set.name,
            unique_products: set.unique_products,
            total_products: set.total_products,
            total_value_usd: set.total_value_usd,
        })
        .collect();
    ProductSetsOut {
        sets,
        page: window.page,
        total_sets: window.total,
        has_more: window.has_more,
        note: PRODUCT_NOTE,
    }
}

// ---------- set_missing ----------

/// One page of a set's printings the collection does not hold, and what they would cost.
#[derive(Debug, Serialize)]
pub struct MissingOut {
    /// The set's code.
    pub set: String,
    pub name: String,
    /// An absolute link to the set's page.
    pub url: String,
    /// Distinct cards in the set (the sets tile's completion denominator).
    pub set_cards: i32,
    /// Printings of the set held (the sets tile's `held_cards`).
    pub held_cards: u64,
    /// The set's printings not held, exact (the total this read pages through).
    pub missing_cards: u64,
    /// One copy of each missing printing in its cheapest finish (the lower of `usd` and
    /// `usd_foil`), USD; `null` when none is priced.
    pub missing_value_usd: Option<String>,
    /// Missing printings with no regular or foil price: in `missing_cards`, not in the value.
    pub unpriced_missing: u64,
    /// The order: "price" (dearest first, unpriced last) or "number" (collector order).
    pub sort: &'static str,
    /// This page's missing printings.
    pub cards: Vec<CardLine>,
    pub page: u64,
    /// Whether a later page has more.
    pub has_more: bool,
}

pub fn missing(links: &Links, game: &str, sort: &'static str, read: MissingSetPage) -> MissingOut {
    MissingOut {
        url: links.set_page(game, &read.set.code),
        set: read.set.code,
        name: read.set.name,
        set_cards: read.set_cards,
        held_cards: read.held_cards,
        missing_cards: read.totals.cards,
        missing_value_usd: read.totals.value_usd,
        unpriced_missing: read.totals.unpriced,
        sort,
        cards: read.page.data.into_iter().map(CardLine::from).collect(),
        page: read.page.page,
        has_more: read.page.has_more,
    }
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
        let first = sets(&links, "mtg", window(all, 1), None);
        assert_eq!(first.sets.len(), SETS_PER_PAGE);
        assert_eq!(first.sets[0].code, "s0");
        assert_eq!((first.total_sets, first.has_more), (120, true));
        assert_eq!(first.sets[0].completion_pct, Some(33.3));
        assert_eq!(first.sets[0].url, "https://cards.example/cards/mtg/sets/s0");

        let all: Vec<CollectionSet> = (0..120).map(|i| set(&format!("s{i}"), 0, 1)).collect();
        let last = sets(&links, "mtg", window(all, 3), None);
        assert_eq!(last.sets.len(), 20);
        assert_eq!(last.sets[0].code, "s100");
        assert!(!last.has_more);
        assert_eq!(last.sets[0].completion_pct, None);
        let past = sets(&links, "mtg", window(vec![set("a", 1, 1)], 5), None);
        assert!(past.sets.is_empty() && !past.has_more);
    }

    #[test]
    fn a_set_tile_carries_its_bulk_part_and_groupings() {
        let links = Links::new("https://cards.example");
        let mut tile = set("sld", 10, 2);
        tile.owned_value_usd = Some("12.00".into());
        tile.owned_bulk_value_usd = Some("0.40".into());
        tile.has_drops = true;
        let out = sets(&links, "mtg", window(vec![tile], 1), None);
        let held = &out.sets[0];
        assert_eq!(held.held_bulk_value_usd.as_deref(), Some("0.40"));
        assert!(held.has_drops && !held.has_subtypes);
        // The wish list (no missing map): both missing fields present and null.
        assert_eq!(
            (held.missing_cards, held.missing_value_usd.as_deref()),
            (None, None)
        );
        let json = serde_json::to_value(held).expect("json");
        assert!(json["missing_cards"].is_null() && json["missing_value_usd"].is_null());
    }

    #[test]
    fn collection_set_rows_carry_their_missing_totals() {
        let links = Links::new("https://cards.example");
        let missing: HashMap<String, MissingTotals> = [(
            "aaa".to_string(),
            MissingTotals {
                cards: 7,
                value_usd: Some("12.50".into()),
                unpriced: 2,
            },
        )]
        .into_iter()
        .collect();
        let out = sets(
            &links,
            "mtg",
            window(vec![set("aaa", 10, 3), set("bbb", 4, 4)], 1),
            Some(&missing),
        );
        assert_eq!(out.sets[0].missing_cards, Some(7));
        assert_eq!(out.sets[0].missing_value_usd.as_deref(), Some("12.50"));
        // A set the map has nothing for has no `card_sets` row (the core leaves it out):
        // both fields `null`, never a zero default.
        assert_eq!(out.sets[1].missing_cards, None);
        assert_eq!(out.sets[1].missing_value_usd, None);
        let json = serde_json::to_value(&out.sets[1]).expect("json");
        assert!(json["missing_cards"].is_null() && json["missing_value_usd"].is_null());
    }

    #[test]
    fn the_missing_page_projects_compact_lines_and_exact_totals() {
        let links = Links::new("https://cards.example");
        let card = crate::entities::card::Model {
            external_id: "abc".into(),
            name: "Missing One".into(),
            set_code: "aaa".into(),
            price_usd: Some("3.00".into()),
            price_usd_foil: Some("1.00".into()),
            ..crate::test_support::card_model(1)
        };
        let read = MissingSetPage {
            set: crate::entities::card_set::Model {
                name: "Alpha A".into(),
                ..crate::test_support::card_set_model("aaa")
            },
            set_cards: 250,
            held_cards: 140,
            totals: MissingTotals {
                cards: 101,
                value_usd: Some("99.00".into()),
                unpriced: 3,
            },
            page: Page::new(
                vec![crate::handlers::shared::dto::CardResponse::from(card)],
                2,
                MISSING_PER_PAGE,
                101,
            ),
        };
        let out = missing(&links, "mtg", "price", read);
        assert_eq!((out.set.as_str(), out.name.as_str()), ("aaa", "Alpha A"));
        assert_eq!(out.url, "https://cards.example/cards/mtg/sets/aaa");
        assert_eq!(
            (out.set_cards, out.held_cards, out.missing_cards),
            (250, 140, 101)
        );
        assert_eq!(out.missing_value_usd.as_deref(), Some("99.00"));
        assert_eq!((out.unpriced_missing, out.sort), (3, "price"));
        assert_eq!((out.page, out.has_more), (2, false));
        assert_eq!(out.cards[0].id, "abc");
        assert_eq!(out.cards[0].usd_foil.as_deref(), Some("1.00"));
        // A compact line: no per-row link or image.
        let json = serde_json::to_value(&out.cards[0]).expect("json");
        assert!(json.get("url").is_none() && json.get("image").is_none());
    }

    fn entry(id: &str, quantity: i32, foil_quantity: i32) -> CollectionEntry {
        let card = crate::entities::card::Model {
            external_id: id.into(),
            name: format!("Card {id}"),
            collector_number: id.into(),
            ..crate::test_support::card_model(1)
        };
        CollectionEntry {
            card: crate::handlers::shared::dto::CardResponse::from(card),
            quantity,
            foil_quantity,
        }
    }

    fn page_of(groups: Vec<GroupIn>, total: u64, has_more: bool) -> Page<GroupIn> {
        Page {
            data: groups,
            page: 2,
            page_size: GROUPS_PER_PAGE,
            total,
            has_more,
        }
    }

    #[test]
    fn groups_count_exactly_and_list_a_bounded_few() {
        let links = Links::new("https://cards.example");
        let big: Vec<CollectionEntry> = (0..40).map(|i| entry(&i.to_string(), 1, 1)).collect();
        let page = page_of(
            vec![
                GroupIn {
                    slug: Some("bob-ross".into()),
                    title: "Bob Ross".into(),
                    cards: big,
                },
                GroupIn {
                    slug: None,
                    title: "Other".into(),
                    cards: vec![entry("x", 3, 0)],
                },
            ],
            12,
            true,
        );
        let out = groups(&links, "mtg", "sld".into(), Grouping::Drops, page);
        assert_eq!((out.page, out.total_groups, out.has_more), (2, 12, true));
        let drop = &out.groups[0];
        assert_eq!((drop.held_cards, drop.held_copies), (40, 80));
        assert_eq!(drop.cards.len(), MAX_GROUP_CARDS);
        assert!(drop.cards_truncated);
        assert_eq!(
            drop.url.as_deref(),
            Some("https://cards.example/cards/mtg/sets/sld?drop=Bob%20Ross")
        );
        let other = &out.groups[1];
        assert_eq!((other.held_cards, other.held_copies), (1, 3));
        assert!(!other.cards_truncated && other.url.is_none());

        // A treatment has no link of its own.
        let page = page_of(
            vec![GroupIn {
                slug: Some("borderless".into()),
                title: "Borderless".into(),
                cards: vec![entry("1", 0, 2)],
            }],
            1,
            false,
        );
        let out = groups(&links, "mtg", "dsk".into(), Grouping::Subtypes, page);
        assert!(out.groups[0].url.is_none());
        let json = serde_json::to_value(&out.groups[0]).expect("json");
        assert!(json.get("url").is_none());
    }

    #[test]
    fn product_sets_page_with_exact_counts_and_the_sealed_note() {
        let links = Links::new("https://cards.example");
        let all: Vec<ProductHoldingSet> = (0..60)
            .map(|i| ProductHoldingSet {
                code: format!("p{i}"),
                name: None,
                unique_products: 1,
                total_products: 3,
                total_value_usd: None,
            })
            .collect();
        let first = product_sets(&links, "mtg", window(all, 2));
        assert_eq!(first.sets.len(), 10);
        assert_eq!(first.sets[0].code, "p50");
        assert_eq!(first.sets[0].total_products, 3);
        assert_eq!((first.total_sets, first.has_more), (60, false));
        assert_eq!(
            first.sets[0].url,
            "https://cards.example/cards/mtg/sets/p50"
        );
        assert!(first.note.contains("never the cards inside"));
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
