//! Catalog-wide **reprint watch**: `GET /api/games/{game}/stats/reprints` — which cards have
//! the most printings, which reprinted cards have gone longest without one, which were never
//! reprinted, the Reserved List's size and cost, and the widest price gaps between printings
//! of one card.
//!
//! **What counts as a printing** ([`fold::is_printing`]) — one definition, stated once:
//!
//! - a row of [`crate::handlers::catalog::catalog_cards`], the base every grid and a card's
//!   "other printings" list read — so a **folded foil-★ variant is not its own printing** (it is
//!   its base's foil, as everywhere it is listed). The `prints:` search leaf counts it; this
//!   surface follows the grids, because it ranks and links printings as the catalog lists them;
//! - **paper only**: the catalog ingests only paper printings, and a `digital` row is excluded
//!   anyway; **oversized** cards are out;
//! - **not a token, emblem or art-series card** (`layout`), and **not in a `token`,
//!   `memorabilia` or `minigame` set** (`card_sets.set_type`: gold-bordered championship
//!   decks, art series and similar reproductions are not printings of the card);
//! - **promos, Secret Lair and other special printings count**, as does a printing only made in
//!   another language: the catalog stores Scryfall's `default_cards`, one row per printing
//!   (English where it exists), so a `lang` other than English is a distinct printing, never a
//!   translation duplicate.
//!
//! A **card** is every printing sharing an `oracle_id` (which [`crate::scryfall::map`] already
//! falls back to the first face's, so a reversible printing groups with its card); a row with
//! no `oracle_id` is its own sole printing, as the `prints:` leaf counts it. **Basic lands**
//! ([`crate::handlers::decks::is_basic_land_type_line`]: a front face typed Basic Land) would
//! swamp the most-reprinted list, so they are ranked apart in `basic_lands` and left out of
//! every other list and total.
//!
//! **Prices** are the live `cards` columns, USD only: one copy of a printing at its cheapest
//! of regular and foil ([`fold::printing_cents`] — the collection's "cheapest non-etched
//! finish"; etched is a price, not a held finish), in integer cents. An unpriced printing is
//! **counted as unpriced**, never as $0: a card's cheapest printing is its cheapest *priced*
//! one, the Reserved List total sums priced cards only and reports `unpriced` apart.
//!
//! **Computed once per price epoch, never per request** ([`cache`]): one keyset-paged pass over
//! the game's listed printings, folded by `oracle_id` in Rust ([`load`], [`fold`]) — no
//! `GROUP BY`, no correlated subquery — then the listed rows hydrated and the body serialized
//! once, memoised under the game's analytics price epoch + `BODY_TTL`, single-flight per game.
//! The same body for every visitor; public catalog cache group (CDN + `ETag`). No parameters.

mod cache;
mod dto;
mod fold;
mod load;

use std::collections::{HashMap, HashSet};

use axum::extract::State;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::analytics_cache::json_body_response;
use crate::entities::card;
use crate::entities::prelude::Card;
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::valuation::format_cents;
use crate::handlers::shared::{CardResponse, require_game};
use crate::state::AppState;

pub use cache::ReprintStatsCache;
pub use dto::{
    PriceGapCard, PriceGaps, ReprintCard, ReprintStats, ReprintedCards, ReservedList, ScopedCards,
};

use fold::{Entry, Folded, SCOPE_FLOOR_CENTS, format_day};

/// Reprint statistics
///
/// `GET /api/games/{game}/stats/reprints` -> the cards with the most printings (basic lands
/// ranked apart), reprinted cards whose newest printing is oldest and cards never reprinted
/// (both scoped to a cheapest printing of at least $5, Reserved List excluded), the Reserved
/// List's size and the cost of one copy of each, and the widest price gaps between a card's
/// printings — at most 25 rows a list, with exact totals. Computed once per price update and
/// the same for every visitor.
#[utoipa::path(
    get,
    path = "/api/games/{game}/stats/reprints",
    tag = "Catalog",
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    responses(
        (status = 200, description = "The game's reprint statistics.", body = ReprintStats),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn reprint_stats(
    State(state): State<AppState>,
    Path(game): Path<String>,
) -> Result<axum::response::Response, AppError> {
    require_game(&game)?;
    let epoch = state.analytics_cache.price_epoch(&game).await;
    let body = state
        .reprint_stats
        .get_or_compute(&game, epoch, || compute_body(&state, &game))
        .await?;
    Ok(json_body_response(body.as_ref().clone()))
}

/// Fold the catalog, hydrate the listed printings, serialize.
async fn compute_body(state: &AppState, game: &str) -> Result<Vec<u8>, AppError> {
    let folded = load::fold_catalog(&state.db, game).await?;
    let cards = hydrate_cards(state, game, folded.card_ids()).await?;
    let response = shape(&folded, &cards);
    serde_json::to_vec(&response)
        .map_err(|err| AppError::Internal(format!("serialize reprint stats: {err}")))
}

/// The listed printings' payloads, keyed by internal id. A card gone since the fold is skipped
/// when shaped (a slightly short list, never an error).
async fn hydrate_cards(
    state: &AppState,
    game: &str,
    ids: HashSet<i32>,
) -> Result<HashMap<i32, CardResponse>, AppError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(Card::find()
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::Id.is_in(ids))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|model| (model.id, CardResponse::from(model)))
        .collect())
}

fn usd(cents: i64) -> String {
    format_cents(i128::from(cents))
}

fn reprint_cards(entries: &[Entry], cards: &HashMap<i32, CardResponse>) -> Vec<ReprintCard> {
    entries
        .iter()
        .filter_map(|entry| {
            Some(ReprintCard {
                card: cards.get(&entry.rep_id)?.clone(),
                printings: entry.printings,
                sets: entry.sets,
                first_printed: entry.first.and_then(format_day),
                last_printed: entry.last.and_then(format_day),
                priced_printings: entry.priced,
                cheapest_usd: entry.cheapest.map(|(cents, _)| usd(cents)),
            })
        })
        .collect()
}

fn reprinted(section: &fold::Reprinted, cards: &HashMap<i32, CardResponse>) -> ReprintedCards {
    ReprintedCards {
        cards: section.cards,
        reprinted: section.reprinted,
        printings: section.printings,
        top: reprint_cards(&section.top, cards),
    }
}

fn scoped(section: &fold::Scoped, cards: &HashMap<i32, CardResponse>) -> ScopedCards {
    ScopedCards {
        min_price_usd: usd(SCOPE_FLOOR_CENTS),
        eligible: section.eligible,
        top: reprint_cards(&section.top, cards),
    }
}

fn gap_cards(entries: &[Entry], cards: &HashMap<i32, CardResponse>) -> Vec<PriceGapCard> {
    entries
        .iter()
        .filter_map(|entry| {
            let (lo, low_id) = entry.cheapest?;
            let (hi, high_id) = entry.dearest?;
            Some(PriceGapCard {
                low: cards.get(&low_id)?.clone(),
                high: cards.get(&high_id)?.clone(),
                low_usd: usd(lo),
                high_usd: usd(hi),
                gap_usd: usd(hi - lo),
                ratio: ((hi as f64 / lo as f64) * 100.0).round() / 100.0,
                printings: entry.printings,
                priced_printings: entry.priced,
            })
        })
        .collect()
}

fn shape(folded: &Folded, cards: &HashMap<i32, CardResponse>) -> ReprintStats {
    ReprintStats {
        most_reprinted: reprinted(&folded.most_reprinted, cards),
        basic_lands: reprinted(&folded.basic_lands, cards),
        due_for_reprint: scoped(&folded.due_for_reprint, cards),
        never_reprinted: scoped(&folded.never_reprinted, cards),
        reserved_list: ReservedList {
            cards: folded.reserved.cards,
            priced: folded.reserved.priced,
            unpriced: folded.reserved.unpriced,
            total_usd: format_cents(folded.reserved.total_cents),
            top: reprint_cards(&folded.reserved.top, cards),
        },
        price_gaps: PriceGaps {
            eligible: folded.gaps.eligible,
            implausible: folded.gaps.implausible,
            top: gap_cards(&folded.gaps.top, cards),
        },
    }
}
