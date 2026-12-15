//! The trade matcher's wire shapes (`GET /api/wishlist/{game}/trade/{handle}`).

use serde::{Deserialize, Serialize};

use crate::handlers::shared::CardResponse;

use super::matching::{TradeFinish, TradeMode};

/// Query for `GET /api/wishlist/{game}/trade/{handle}`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct TradeParams {
    /// `card` (default) or `printing`; anything else is a bad query string (400).
    #[serde(default)]
    pub mode: TradeMode,
}

/// One copy-bearing line of a match list: one printing in one finish that its holder could
/// hand over.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TradeLine {
    /// The holder's printing that would change hands.
    pub card: CardResponse,
    pub finish: TradeFinish,
    /// Copies on offer from this line (≥ 1): its share of `min(wanted, held)` over the match.
    pub quantity: i64,
    /// Copies of this printing in this finish the holder holds.
    pub held: i64,
    /// Copies the wanter's wish list asks for: the whole card (any printing, either finish)
    /// under `mode=card` — the same figure on each of the card's lines — or this printing in
    /// this finish under `mode=printing`.
    pub wanted: i64,
    /// One copy's USD price at this finish (foil for a foil copy, etched included); `null`
    /// when unpriced, never `"0.00"`.
    pub unit_usd: Option<String>,
    /// `unit_usd × quantity`; `null` when unpriced.
    pub total_usd: Option<String>,
}

/// A match list's exact size and value, before the row cap.
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TradeSideTotals {
    /// Every matching line (the list may carry fewer — see `truncated`).
    pub lines: i64,
    /// Copies on offer over every line.
    pub copies: i64,
    /// The priced lines' `total_usd` summed; `null` when no line is priced (a floor when
    /// `unpriced_lines > 0`).
    pub value_usd: Option<String>,
    /// Lines with no price at their finish — listed, never valued at $0, never suggested.
    pub unpriced_lines: i64,
    /// Copies on those lines.
    pub unpriced_copies: i64,
    /// Whether `data` was cut at the row cap (500).
    pub truncated: bool,
}

/// One direction of the trade.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TradeSide {
    /// Whether this direction could be read. Always `true` for `receive`; for `give`, `false`
    /// when the friend's wish list for the game isn't public — then `data` is empty and the
    /// totals are zero because nothing was read, not because nothing matches.
    pub available: bool,
    /// The matching lines by card name (at most 500).
    pub data: Vec<TradeLine>,
    pub totals: TradeSideTotals,
}

/// One line of the suggested trade.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TradePickRow {
    pub card: CardResponse,
    pub finish: TradeFinish,
    /// Copies of this line in the suggestion (≤ the line's `quantity`).
    pub quantity: i64,
    pub unit_usd: String,
    /// `unit_usd × quantity`.
    pub total_usd: String,
}

/// One side of the suggested trade.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TradePick {
    /// The chosen lines, by card name.
    pub data: Vec<TradePickRow>,
    /// Copies chosen.
    pub copies: i64,
    /// The chosen lines' value, exact to the cent.
    pub total_usd: String,
    /// Whether this side had more priced copies than the search considers (100); the
    /// cheapest were left out.
    pub capped: bool,
}

/// Which way a suggested trade leans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "lowercase")]
pub enum TradeFavour {
    /// The caller receives more value than they give.
    You,
    /// The friend receives more value.
    Them,
    /// Both totals are equal to the cent.
    Even,
}

/// A trade of priced copies whose two totals are as close as possible while as much value as
/// possible changes hands: balanced (within `tolerance_usd`) pairs first, the larger smaller
/// side, then the smaller difference; with no balanced pair, the closest.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TradeSuggestion {
    /// What the caller receives (from `receive`).
    pub receive: TradePick,
    /// What the caller gives (from `give`).
    pub give: TradePick,
    /// `|receive.total_usd − give.total_usd|`.
    pub difference_usd: String,
    pub favours: TradeFavour,
    /// Whether the difference is within `tolerance_usd`.
    pub balanced: bool,
    /// `max($1.00, 5% of the larger total)`.
    pub tolerance_usd: String,
    /// The price unit the search ran at, in cents: `1` (exact to the cent) unless the larger
    /// side's candidate copies (its up-to-100 most valuable priced copies) total over
    /// $10,485.76, when prices are rounded to this unit for the search only (the totals above
    /// are still exact).
    pub resolution_cents: i64,
}

/// `GET /api/wishlist/{game}/trade/{handle}`: the caller's wish list against the friend's
/// public collection, the friend's public wish list against the caller's collection, and a
/// fair trade between the two.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct TradeMatches {
    /// The friend's canonical handle.
    pub handle: String,
    pub mode: TradeMode,
    /// They have, you want: the caller's wish list met by the friend's public collection.
    pub receive: TradeSide,
    /// You have, they want: the friend's public wish list met by the caller's collection.
    pub give: TradeSide,
    /// `null` when either side has no line priced above $0 that may be suggested (or `give`
    /// is unavailable).
    pub suggestion: Option<TradeSuggestion>,
    /// Cards matching **both** ways — you both want and both hold them — left out of
    /// `suggestion`, since swapping one back and forth trades nothing: under `mode=card` a
    /// card (any printing, either finish), under `mode=printing` a printing in one finish.
    /// Their lines stay in both lists. `0` when `give` is unavailable.
    pub both_ways_left_out: i64,
}
