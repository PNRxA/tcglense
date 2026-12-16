//! The reprint watch's wire types. Money is a 2-dp USD **string**, counts plain numbers,
//! dates `YYYY-MM-DD`. Every list may be empty: an empty catalog is a well-formed 200.

use serde::Serialize;

use crate::handlers::shared::CardResponse;

/// Catalog-wide reprint statistics. A **printing** is one listed paper card row (a folded
/// foil-★ variant is part of its base, never its own printing) that is not oversized, not a
/// token/emblem/art-series card and not in a token, memorabilia or minigame set — promos,
/// Secret Lair and other-language-only printings count. A **card** is every printing sharing an
/// `oracle_id` (a row without one is its own sole printing). A printing's price is one copy at
/// its cheapest of regular and foil (etched takes no part); an unpriced printing is counted as
/// unpriced, never as $0.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ReprintStats {
    /// The cards with the most printings, basic lands excluded (they are `basic_lands`).
    pub most_reprinted: ReprintedCards,
    /// Every basic land (snow-covered and Wastes included), by printings.
    pub basic_lands: ReprintedCards,
    /// Reprinted cards (two or more printings) whose newest printing is oldest — "due for a
    /// reprint". Scoped to cards whose cheapest priced printing costs at least
    /// `min_price_usd`; the Reserved List and basic lands are excluded (the Reserved List can't
    /// be reprinted), as is a card with no dated printing.
    pub due_for_reprint: ScopedCards,
    /// Cards with exactly one printing, dearest first. Scoped to cards whose printing costs at
    /// least `min_price_usd`; the Reserved List and basic lands are excluded. An undated
    /// printing is kept.
    pub never_reprinted: ScopedCards,
    pub reserved_list: ReservedList,
    pub price_gaps: PriceGaps,
}

/// A ranking with exact counts over its whole population (not just the listed rows).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ReprintedCards {
    /// Distinct cards in the population.
    pub cards: u32,
    /// Of those, the cards with two or more printings.
    pub reprinted: u32,
    /// Their printings, summed.
    pub printings: u32,
    /// At most 25, most printings first (then most sets, then name). `most_reprinted` lists
    /// only reprinted cards; `basic_lands` every basic land.
    pub top: Vec<ReprintCard>,
}

/// A price-floor-scoped list.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ScopedCards {
    /// The floor a card's cheapest priced printing must reach, 2-dp USD (unpriced cards are
    /// out of scope).
    pub min_price_usd: String,
    /// How many cards are in scope.
    pub eligible: u32,
    /// At most 25: `due_for_reprint` oldest newest printing first (then dearest),
    /// `never_reprinted` dearest first.
    pub top: Vec<ReprintCard>,
}

/// The Reserved List (`reserved` printings — never to be reprinted).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ReservedList {
    /// Distinct Reserved List cards.
    pub cards: u32,
    /// How many have at least one priced printing.
    pub priced: u32,
    /// How many have none — not counted in `total_usd`, never as $0.
    pub unpriced: u32,
    /// One copy of each priced card at its cheapest priced printing, 2-dp USD.
    pub total_usd: String,
    /// The 25 dearest priced cards by that cheapest printing (unpriced cards are not listed).
    pub top: Vec<ReprintCard>,
}

/// Cards whose printings are priced furthest apart.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PriceGaps {
    /// Cards (basic lands excluded) with two or more priced printings priced apart (a gap above
    /// zero) whose gap is plausible.
    pub eligible: u32,
    /// Cards left out because the cheapest printing is under $0.10 and the dearest at least
    /// 500× it (an upstream placeholder far more often than a market).
    pub implausible: u32,
    /// At most 25, widest dollar gap first.
    pub top: Vec<PriceGapCard>,
}

/// One card in a ranking.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ReprintCard {
    /// The card's newest printing (the newest dated one).
    pub card: CardResponse,
    /// How many printings it has.
    pub printings: u32,
    /// In how many distinct sets.
    pub sets: u32,
    /// The oldest printing's release date (the printing's own, else its set's).
    pub first_printed: Option<String>,
    /// The newest printing's release date — may be in the future for an announced reprint.
    pub last_printed: Option<String>,
    /// How many of its printings are priced.
    pub priced_printings: u32,
    /// Its cheapest priced printing, 2-dp USD; `null` when none is priced.
    pub cheapest_usd: Option<String>,
}

/// One card's cheapest and dearest priced printings.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PriceGapCard {
    /// The cheapest priced printing.
    pub low: CardResponse,
    /// The dearest priced printing.
    pub high: CardResponse,
    /// `low`'s price (its cheapest finish), 2-dp USD.
    pub low_usd: String,
    /// `high`'s price (its cheapest finish), 2-dp USD.
    pub high_usd: String,
    /// `high_usd − low_usd`, 2-dp USD.
    pub gap_usd: String,
    /// `high_usd / low_usd`.
    pub ratio: f64,
    pub printings: u32,
    pub priced_printings: u32,
}
