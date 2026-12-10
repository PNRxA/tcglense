//! `get_needed_cards`: the cards the user's decks need that their collection does not cover —
//! the REST `GET /api/decks/{game}/needed` read through its core ([`needed_cards_for`], over
//! the one `needed_rows` fold the buy list shares), paged.
//!
//! The REST stances ride along unchanged: the demand is always every deck's, so a `deck_id`
//! scope only decides which shortfalls are reported (under `demand` "sum", that deck's share
//! of the cross-deck shortfall — two decks sharing one owned card both still need one; under
//! "max", the hungriest deck's lack unscoped and the deck on its own scoped); maybeboards never
//! count; `held_usd` / `cheapest_usd` are `null` (never `"0.00"`) when unpriced, and a total
//! is a floor while its unpriced count is non-zero. A `deck_id` that is not the user's is
//! `"deck not found"` (the core's [`load_deck`] gate).
//!
//! A read in the General class (as on REST). The REST list is unpaged; here it is cut into
//! pages of at most [`MAX_LIMIT`] cards with the exact total and `has_more`, and each card
//! names at most [`MAX_DECK_NAMES`] of the decks that want it (with the exact count).
//!
//! [`load_deck`]: crate::handlers::decks::load_deck

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::decks::{
    NeedDemand, NeedMode, NeededCard, NeededParams, NeededTotals, needed_cards_for,
};

use super::super::dto::CardLine;
use super::{
    ToolContext, ToolFailure, check_range, input_schema, read_only, resolve_deck_id, resolve_game,
};

pub const NAME: &str = "get_needed_cards";
/// Cards per page when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 50;
/// Most cards one page returns.
pub const MAX_LIMIT: u8 = 100;
/// Highest `page` accepted.
pub const MAX_PAGE: u32 = 10_000;
/// Most wanting decks named per card; `deck_count` is exact.
pub const MAX_DECK_NAMES: usize = 10;

/// How a wanted card is matched against the collection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum Matching {
    /// Any printing the user owns covers any printing a deck wants.
    #[default]
    Card,
    /// Only the exact printing a deck holds counts.
    Printing,
}

impl From<Matching> for NeedMode {
    fn from(mode: Matching) -> Self {
        match mode {
            Matching::Card => NeedMode::Card,
            Matching::Printing => NeedMode::Printing,
        }
    }
}

/// How several decks' demand for one card is combined.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum DemandMode {
    /// Every deck's copies added together (build every deck at once).
    #[default]
    Sum,
    /// The hungriest deck's copies (cards move between decks).
    Max,
}

impl From<DemandMode> for NeedDemand {
    fn from(demand: DemandMode) -> Self {
        match demand {
            DemandMode::Sum => NeedDemand::Sum,
            DemandMode::Max => NeedDemand::Max,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetNeededCardsInput {
    /// "card" (default): any printing the user owns covers any printing a deck wants.
    /// "printing": only the exact printing counts, and each row names that printing.
    #[serde(default)]
    #[schemars(with = "Matching")]
    pub mode: Option<Matching>,
    /// "sum" (default): every deck's copies add up — build every deck at once. "max": the
    /// user moves cards between decks, so only the hungriest deck's copies count (with
    /// `deck_id`, that deck on its own: what it wants minus what is owned).
    #[serde(default)]
    #[schemars(with = "DemandMode")]
    pub demand: Option<DemandMode>,
    /// Only what this one deck (a `deck_id` from list_decks) still needs — with demand
    /// "sum", its share of the shortfall across every deck. Omit for every deck.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub deck_id: Option<i64>,
    /// Cards per page (1–100, default 50).
    #[schemars(range(min = 1, max = 100))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page (1-based, default 1); cards are sorted by name.
    #[schemars(range(min = 1, max = 10000))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetNeededCardsOutput {
    pub mode: Matching,
    pub demand: DemandMode,
    /// The deck the list is scoped to, or `null` for every deck.
    pub deck: Option<ScopedDeck>,
    /// The whole list's size and cost, whatever page this is.
    pub totals: NeededTotals,
    /// This page's cards, by name.
    pub cards: Vec<Needed>,
    pub page: u32,
    /// How many cards are needed in all (`totals.cards`).
    pub total: usize,
    /// Whether a later page has more.
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct ScopedDeck {
    pub deck_id: i32,
    pub name: String,
    pub url: String,
}

/// One card the decks need more copies of.
#[derive(Debug, Serialize)]
pub struct Needed {
    /// A printing the decks use (in "printing" mode, the exact one that is short).
    pub card: CardLine,
    /// Copies still to get (always > 0).
    pub needed: i64,
    /// Copies the decks want (the scoped deck's alone with `deck_id`; with demand "max"
    /// and no `deck_id`, the hungriest deck's).
    pub required: i64,
    /// Copies the collection holds (any printing in "card" mode).
    pub owned: i64,
    /// Up to 10 of the user's decks that want the card.
    pub decks: Vec<WantingDeck>,
    /// How many of the user's decks want it.
    pub deck_count: usize,
    /// What the needed copies cost at the printings and finishes the decks hold, USD;
    /// `null` when unpriced.
    pub held_usd: Option<String>,
    /// What they cost at the card's cheapest printing, USD; `null` when unpriced.
    pub cheapest_usd: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct WantingDeck {
    pub deck_id: i32,
    pub name: String,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "List the cards the user's decks need more copies of than their collection holds — a \
         shopping list for building every deck at once, or with `deck_id` (from list_decks) \
         for one deck: that deck's share of the shortfall across every deck, so a copy two \
         decks share is never counted as owned by both. Maybeboards don't count. `mode` \
         \"card\" (default) lets any owned printing cover any printing a deck wants; \
         \"printing\" counts only the exact printing. `demand` \"sum\" (default) adds every \
         deck's copies together; \"max\" is for a user who moves cards between decks: only \
         the hungriest deck's copies count (`required` is that deck's), and with `deck_id` \
         the deck is judged on its own (its copies minus those owned). Each card gives \
         `needed`, `required`, \
         `owned`, the decks that want it, `held_usd` (the shortfall at the printings and \
         finishes the decks hold) and `cheapest_usd` (at the card's cheapest printing) — \
         `null` means unpriced, never free — and `totals` sums the whole list (a total is a \
         floor while its unpriced count is above 0). Sorted by name, up to 100 cards a page \
         with the exact `total` and `has_more`. get_buy_list with source \"decks\" gives the \
         same shortfall as a store-ready buy list.",
        input_schema::<GetNeededCardsInput>(),
    )
    .with_title("Get needed cards")
    .with_annotations(read_only("Get needed cards"))
}

/// The validated page window: `(page, limit)`.
fn window(input: &GetNeededCardsInput) -> Result<(u32, u8), ToolFailure> {
    let limit = check_range("limit", input.limit.unwrap_or(DEFAULT_LIMIT), MAX_LIMIT)?;
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;
    Ok((page, limit))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetNeededCardsInput,
) -> Result<GetNeededCardsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (page, limit) = window(&input)?;
    let deck_id = input.deck_id.map(resolve_deck_id).transpose()?;
    let mode = input.mode.unwrap_or_default();
    let demand = input.demand.unwrap_or_default();
    let params = NeededParams {
        mode: mode.into(),
        demand: demand.into(),
        deck_id,
    };
    let list = needed_cards_for(ctx.state, ctx.principal.user.id, &game, &params).await?;

    let total = list.data.len();
    let skip = (page as usize - 1).saturating_mul(usize::from(limit));
    let cards: Vec<Needed> = list
        .data
        .into_iter()
        .skip(skip)
        .take(usize::from(limit))
        .map(needed)
        .collect();
    let has_more = skip.saturating_add(cards.len()) < total;
    Ok(GetNeededCardsOutput {
        mode,
        demand,
        deck: list.deck.map(|deck| ScopedDeck {
            url: ctx.links.deck_page(&game, deck.id),
            deck_id: deck.id,
            name: deck.name,
        }),
        totals: list.totals,
        cards,
        page,
        total,
        has_more,
    })
}

fn needed(card: NeededCard) -> Needed {
    let deck_count = card.decks.len();
    Needed {
        card: CardLine::from(card.card),
        needed: card.needed,
        required: card.required,
        owned: card.owned,
        decks: card
            .decks
            .into_iter()
            .take(MAX_DECK_NAMES)
            .map(|deck| WantingDeck {
                deck_id: deck.id,
                name: deck.name,
            })
            .collect(),
        deck_count,
        held_usd: card.held_usd,
        cheapest_usd: card.cheapest_usd,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(limit: Option<u8>, page: Option<u32>) -> GetNeededCardsInput {
        GetNeededCardsInput {
            mode: None,
            demand: None,
            deck_id: None,
            limit,
            page,
            game: None,
        }
    }

    #[test]
    fn the_page_window_is_bounded() {
        assert_eq!(window(&input(None, None)).ok(), Some((1, DEFAULT_LIMIT)));
        assert_eq!(window(&input(Some(100), Some(3))).ok(), Some((3, 100)));
        for bad in [
            input(Some(0), None),
            input(Some(101), None),
            input(None, Some(0)),
            input(None, Some(10_001)),
        ] {
            assert!(window(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_mode_maps_onto_the_rest_mode() {
        assert_eq!(NeedMode::from(Matching::default()), NeedMode::Card);
        assert_eq!(NeedMode::from(Matching::Printing), NeedMode::Printing);
        assert_eq!(NeedDemand::from(DemandMode::default()), NeedDemand::Sum);
        assert_eq!(NeedDemand::from(DemandMode::Max), NeedDemand::Max);
    }
}
