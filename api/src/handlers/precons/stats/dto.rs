//! The precon catalog stats' wire types. Money is a 2-dp USD **string** (signed for a
//! difference), folded in integer cents; counts are plain numbers; ratios and shares `f64` to
//! four decimals. An amount or ratio that cannot be known is `null` — never `"0.00"` / `0` — and
//! every deck a fold could not place is counted in an explicit unknown bucket.

use serde::Serialize;

use crate::handlers::precons::{PreconDeckResponse, PreconTypeRef};
use crate::handlers::shared::CardResponse;

/// Catalog-wide statistics over a game's preconstructed decks — the same for every visitor.
///
/// The population is the precon browse's own, unfiltered (`deck_count` is the browse total);
/// a card fold reads each deck's **deck proper** (command zone + mainboard, never the
/// sideboard).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PreconCatalogStats {
    /// Every precon of the game — the unfiltered precon browse's `total`.
    pub deck_count: u32,
    /// The cards in the most decks, most first (ties by name), at most 25: folded by card
    /// (any printing, either finish), basic lands excluded, only cards in at least
    /// `staple_min_decks` decks.
    pub staples: Vec<PreconStaple>,
    /// The share basis of `staples[].share`: decks whose deck proper lists at least one card
    /// still in the catalog (≤ `deck_count`).
    pub staple_basis: u32,
    /// The fewest decks a card must be in to be listed as a staple.
    pub staple_min_decks: u32,
    /// Decks per release year, oldest first; decks with no release date form one last row
    /// with `year: null`.
    pub by_year: Vec<PreconYearStats>,
    /// Decks per deck type over the whole population, most first (ties alphabetical).
    pub by_type: Vec<PreconTypeRef>,
    /// Decks per colour identity — all 32 identities, zero counts included, ordered by how
    /// many colours then WUBRG (`[]` colourless first, `["W","U","B","R","G"]` last). A deck's
    /// identity is its command zone's when it has one, else its mainboard's.
    pub by_color_identity: Vec<PreconColorIdentityCount>,
    /// Decks with no colour identity to read (none of their cards resolved).
    pub color_identity_unknown: u32,
    /// Estimated deck value against the linked sealed product's MSRP.
    pub value: PreconValueStats,
    /// The priciest printings a precon ships in its deck proper, at most 25, priced at the
    /// finish the precon ships them in.
    pub valuable_cards: Vec<PreconValuableCard>,
}

/// A card Wizards keeps putting in precons.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PreconStaple {
    /// The printing shown for the card: the one the decks run in the most copies.
    pub card: CardResponse,
    /// Distinct decks whose deck proper runs the card (any printing, either finish) — decks,
    /// not copies.
    pub decks: u32,
    /// `decks / staple_basis`, 0–1, four decimals.
    pub share: f64,
    /// Copies across those decks.
    pub copies: i64,
}

/// One release year's decks.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PreconYearStats {
    /// The calendar year of the deck's release date; `null` for decks with none.
    pub year: Option<i32>,
    pub deck_count: u32,
    /// The year's decks per type, most first (ties alphabetical).
    pub by_type: Vec<PreconTypeRef>,
    /// Decks with an estimated value (an unpriced deck is not counted as $0).
    pub priced: u32,
    /// The median estimated value of the `priced` decks, 2-dp USD; `null` when none is.
    pub median_value_usd: Option<String>,
}

/// How many decks carry one colour identity.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PreconColorIdentityCount {
    /// WUBRG letters in that order; `[]` is colourless.
    pub color_identity: Vec<String>,
    pub count: u32,
}

/// Estimated deck value vs the MSRP of the sealed product that ships the deck.
///
/// **The value is an estimate**: the deck proper's singles at today's market prices (each row
/// at the finish it ships in), the browse tile's `price_usd` — not what the sealed product
/// sells for. A deck some of whose cards have no price is still valued on the rest (a floor).
/// MSRPs are curated by hand for a subset of products, so most decks land in an unknown bucket.
/// A product several decks link (a multi-deck box or kit) is never compared — its MSRP is the
/// whole product's. The linked product is the first one upstream lists for the deck, so a
/// compared deck's product may still be a premium or collector's edition of it.
/// Every deck is counted once:
/// `compared + no_product + shared_product + no_msrp + unpriced = deck_count`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PreconValueStats {
    /// Decks with a value and a linked product of their own with an MSRP.
    pub compared: u32,
    /// Compared decks whose value is above / below / equal to the MSRP.
    pub above_msrp: u32,
    pub below_msrp: u32,
    pub at_msrp: u32,
    /// Unknown: no sealed product linked (or the linked product is gone).
    pub no_product: u32,
    /// Unknown: the linked product is shared with other decks (a multi-deck box or kit), so its
    /// MSRP is not this deck's.
    pub shared_product: u32,
    /// Unknown: the linked product has no MSRP on record.
    pub no_msrp: u32,
    /// Unknown: an MSRP, but none of the deck's cards is priced.
    pub unpriced: u32,
    /// The median `value / msrp` over the compared decks (1.0 = at MSRP), four decimals;
    /// `null` when none is compared.
    pub median_ratio: Option<f64>,
    /// The decks worth most over their MSRP, biggest difference first, at most 10.
    pub top_above: Vec<PreconValueRow>,
    /// The decks furthest under their MSRP, biggest shortfall first, at most 10.
    pub top_below: Vec<PreconValueRow>,
}

/// One deck compared against its product's MSRP.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PreconValueRow {
    /// The deck's browse tile (its `price_usd` is `value_usd`).
    pub precon: PreconDeckResponse,
    /// The sealed product's id (TCGplayer product id) — the sealed product page's `:id`.
    pub product_id: String,
    pub product_name: String,
    /// The product's MSRP, 2-dp USD.
    pub msrp_usd: String,
    /// The deck's estimated value, 2-dp USD.
    pub value_usd: String,
    /// `value_usd − msrp_usd`, signed 2-dp USD.
    pub difference_usd: String,
    /// `value / msrp`, four decimals.
    pub ratio: f64,
}

/// A pricey printing some precon ships.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PreconValuableCard {
    /// The exact printing the precons list.
    pub card: CardResponse,
    /// The finish they ship it in; `price_usd` is that finish's price.
    pub foil: bool,
    /// One copy's current market price in that finish, 2-dp USD.
    pub price_usd: String,
    /// Decks whose deck proper lists this printing in this finish.
    pub precon_count: u32,
    /// Up to three of those decks, newest first.
    pub precons: Vec<PreconStatsDeckRef>,
}

/// Just enough of a precon to link it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PreconStatsDeckRef {
    pub slug: String,
    pub name: String,
    pub set_code: String,
    pub released_at: Option<String>,
}
