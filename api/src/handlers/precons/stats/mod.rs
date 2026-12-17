//! **Precon catalog stats**: `GET /api/games/{game}/stats/precons` — what a game's
//! preconstructed decks look like as a whole: the cards Wizards keeps putting in them, how many
//! shipped each year by type, the colour identities they cover, and their estimated value
//! against the sealed product's MSRP. Not a deck's own stats (`/precons/{slug}/stats`, the deck
//! analysis) — the catalog's.
//!
//! **One population, the browse's.** The decks are `filtered_query` unfiltered
//! (`precons::filtered_precons`), so `deck_count` is the browse total and every count here
//! agrees with the listing. The card folds read each deck's **deck proper** (command zone +
//! mainboard — `precons::DECK_PROPER_BOARDS`; never the sideboard), fold **by card**
//! (`decks::identity_key`; a precon row is one finish of one printing) and leave basic lands out
//! of the staples (`decks::is_basic_land_printing`). The rules are pure and unit-tested in
//! [`fold`]; the reads are bounded and chunked in [`load`].
//!
//! **Unknown is never zero.** A deck with no release date, colour identity, linked product,
//! MSRP or estimated value is counted in an explicit unknown bucket, and an amount that can't
//! be known is `null`. The value is `precon_decks.price_cents` — an estimate folded from the
//! singles' live prices each sync tick (`catalog::precon_values`), the tile's `price_usd` — and
//! MSRP is the curated `products.msrp` (most products have none).
//!
//! **Computed once per price epoch and precon catalog version** ([`cache`]), lazily on the first
//! read, single-flight per game, with the analytics body TTL as a backstop — never per request.
//! A fold whose reads straddled a precon rebuild is retried once, and served `no-store` (never
//! memoised, never `ETag`ged) if the catalog moved again ([`compute_consistent`]).
//! **The same for every visitor**: no auth extractor, no parameter, public catalog cache group
//! (CDN + `ETag`), per-IP `PublicCatalog` limited.

mod cache;
mod dto;
mod fold;
mod load;

use std::collections::{HashMap, HashSet};

use axum::extract::State;
use axum::http::header;

use crate::analytics_cache::json_body_response;
use crate::entities::precon_deck;
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::precons::{PreconTypeRef, dress_tiles, precon_catalog_version};
use crate::handlers::shared::valuation::{format_cents, format_signed_cents};
use crate::handlers::shared::{CardResponse, require_game, set_name_map};
use crate::state::AppState;

pub use cache::PreconStatsCache;
pub use dto::{
    PreconCatalogStats, PreconColorIdentityCount, PreconStaple, PreconStatsDeckRef,
    PreconValuableCard, PreconValueRow, PreconValueStats, PreconYearStats,
};

use cache::{Computed, Key, Served, Snapshot};
use fold::{
    CardFold, ProductMsrp, STAPLE_MIN_DECKS, ValueOutcome, colour_counts, deck_counts,
    mask_letters, msrp_cents, round4, value_vs_msrp, year_rows,
};
use load::{LinkedProduct, fold_cards, hydrate_cards, linked_products, population};

/// Staples listed.
const STAPLES: usize = 25;
/// Valuable printings listed.
const VALUABLE: usize = 25;
/// Decks per value-vs-MSRP list.
const VALUE_ROWS: usize = 10;
/// Decks named per valuable printing.
const DECKS_PER_CARD: usize = 3;

/// Preconstructed-deck catalog stats
///
/// `GET /api/games/{game}/stats/precons` -> statistics over every preconstructed deck of the
/// game (the precon browse's population, unfiltered): the cards in the most decks (by card,
/// any printing, basic lands excluded, deck proper only — command zone + mainboard), decks per
/// release year and type, decks per colour identity (all 32, plus unknown), the decks' estimated
/// value against their sealed product's MSRP (with explicit unknown counts), and the priciest
/// printings the decks ship. Values are estimates from today's singles prices, never what a
/// sealed deck sells for. Computed once per price update and the same for every visitor.
#[utoipa::path(
    get,
    path = "/api/games/{game}/stats/precons",
    tag = "Preconstructed decks",
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    responses(
        (status = 200, description = "The game's precon catalog stats.", body = PreconCatalogStats),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn precon_catalog_stats(
    State(state): State<AppState>,
    Path(game): Path<String>,
) -> Result<axum::response::Response, AppError> {
    require_game(&game)?;
    let key = Key {
        epoch: state.analytics_cache.price_epoch(&game).await,
        version: precon_catalog_version(&state, &game).await?,
    };
    let served = state
        .precon_stats
        .get_or_compute(&game, key, || {
            compute_consistent(&state, &game, key.version)
        })
        .await?;
    Ok(stats_response(served))
}

/// Folds attempted before a body whose reads straddled a rebuild is served torn (one retry).
const ATTEMPTS: u32 = 2;

/// Fold the game's precons, checking the catalog version (`MAX(precon_decks.id)`, which every
/// wholesale rebuild moves — it commits in one transaction) did not move under the reads.
///
/// [`compute_body`] reads the population, the products and the deck rows (a chunk at a time) as
/// separate statements, so a rebuild committing between them would mix two catalogs. Rather
/// than one long read transaction — a true snapshot on Postgres only under `REPEATABLE READ`,
/// on SQLite a held read lock (WAL checkpoint starvation) and on both a pooled connection held
/// for the whole fold — the fold re-reads the version after it: unmoved = consistent; moved =
/// fold once more against the new version; moved again = [`Snapshot::Torn`], served `no-store`
/// to this request only and never memoised (a rebuild is a daily sync's, so two in one fold are
/// near impossible — the bound only keeps the request finite).
async fn compute_consistent(
    state: &AppState,
    game: &str,
    keyed: Option<i32>,
) -> Result<Computed, AppError> {
    let mut before = keyed;
    let mut attempts = 0;
    loop {
        attempts += 1;
        let body = compute_body(state, game).await?;
        let after = precon_catalog_version(state, game).await?;
        match (after == before, attempts >= ATTEMPTS) {
            (true, _) => {
                let snapshot = if after == keyed {
                    Snapshot::Keyed
                } else {
                    Snapshot::Moved
                };
                return Ok(Computed { body, snapshot });
            }
            (false, true) => {
                return Ok(Computed {
                    body,
                    snapshot: Snapshot::Torn,
                });
            }
            (false, false) => before = after,
        }
    }
}

/// The JSON response. A torn body is marked `no-store` here, so the public catalog layer keeps
/// the header (it only fills an unset one) and the `ETag` layer skips it (`is_etaggable`).
fn stats_response(served: Served) -> axum::response::Response {
    let mut response = json_body_response(served.body.to_vec());
    if !served.shareable {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static(crate::handlers::cache::NO_STORE),
        );
    }
    response
}

/// Fold the game's precons into the serialized response.
async fn compute_body(state: &AppState, game: &str) -> Result<Vec<u8>, AppError> {
    let decks = population(state, game).await?;
    let products = linked_products(state, game, &decks).await?;
    let cards = fold_cards(state, game, &decks).await?;
    let stats = build_stats(state, game, &decks, &products, &cards).await?;
    serde_json::to_vec(&stats)
        .map_err(|err| AppError::Internal(format!("serialize precon stats: {err}")))
}

fn type_refs(counts: Vec<(String, u32)>) -> Vec<PreconTypeRef> {
    counts
        .into_iter()
        .map(|(deck_type, count)| PreconTypeRef {
            deck_type,
            count: i64::from(count),
        })
        .collect()
}

async fn build_stats(
    state: &AppState,
    game: &str,
    decks: &[precon_deck::Model],
    products: &HashMap<i32, LinkedProduct>,
    cards: &CardFold,
) -> Result<PreconCatalogStats, AppError> {
    let staples = cards.top_staples(STAPLES);
    let valuable = cards.top_valuable(VALUABLE);
    let card_ids: HashSet<i32> = staples
        .iter()
        .map(|s| s.card_id)
        .chain(valuable.iter().map(|v| v.card_id))
        .collect();
    let hydrated = hydrate_cards(state, game, card_ids).await?;

    let msrps: HashMap<i32, ProductMsrp> = products
        .iter()
        .map(|(id, product)| {
            (
                *id,
                ProductMsrp {
                    msrp_cents: msrp_cents(product.msrp.as_deref()),
                },
            )
        })
        .collect();
    let value = value_vs_msrp(decks, &msrps);

    let basis = cards.decks_with_cards();
    let (colours, colour_unknown) =
        colour_counts(decks.iter().map(|d| d.color_identity.as_deref()));
    Ok(PreconCatalogStats {
        deck_count: decks.len() as u32,
        staples: staples
            .iter()
            .filter_map(|staple| {
                Some(PreconStaple {
                    card: hydrated.get(&staple.card_id)?.clone(),
                    decks: staple.decks,
                    share: if basis == 0 {
                        0.0
                    } else {
                        round4(f64::from(staple.decks) / f64::from(basis))
                    },
                    copies: staple.copies,
                })
            })
            .collect(),
        staple_basis: basis,
        staple_min_decks: STAPLE_MIN_DECKS,
        by_year: year_rows(decks)
            .into_iter()
            .map(|row| PreconYearStats {
                year: row.year,
                deck_count: row.decks,
                by_type: type_refs(row.by_type),
                priced: row.priced,
                median_value_usd: row.median_cents.map(|c| format_cents(i128::from(c))),
            })
            .collect(),
        by_type: type_refs(deck_counts(decks.iter().map(|d| d.deck_type.as_str()))),
        by_color_identity: colours
            .into_iter()
            .map(|(mask, count)| PreconColorIdentityCount {
                color_identity: mask_letters(mask),
                count,
            })
            .collect(),
        color_identity_unknown: colour_unknown,
        value: value_stats(state, game, decks, products, &value).await?,
        valuable_cards: valuable_cards(decks, &valuable, &hydrated),
    })
}

/// The value-vs-MSRP section: the counts, and the two ranked lists dressed as browse tiles.
async fn value_stats(
    state: &AppState,
    game: &str,
    decks: &[precon_deck::Model],
    products: &HashMap<i32, LinkedProduct>,
    value: &ValueOutcome,
) -> Result<PreconValueStats, AppError> {
    let above = value.top_above(decks, VALUE_ROWS);
    let below = value.top_below(decks, VALUE_ROWS);
    let rows: Vec<precon_deck::Model> = above
        .iter()
        .chain(&below)
        .map(|c| decks[c.deck].clone())
        .collect();
    let names = set_name_map(state, game).await?;
    let mut tiles = dress_tiles(state, &rows, &names).await?.into_iter();
    let mut shape = |compared: &[&fold::Compared]| -> Vec<PreconValueRow> {
        compared
            .iter()
            .filter_map(|c| {
                let tile = tiles.next()?;
                let product = products.get(&c.product_id)?;
                Some(PreconValueRow {
                    precon: tile,
                    product_id: product.external_id.clone(),
                    product_name: product.name.clone(),
                    msrp_usd: format_cents(i128::from(c.msrp_cents)),
                    value_usd: format_cents(i128::from(c.value_cents)),
                    difference_usd: format_signed_cents(i128::from(c.difference())),
                    ratio: c.ratio(),
                })
            })
            .collect()
    };
    let top_above = shape(&above);
    let top_below = shape(&below);
    Ok(PreconValueStats {
        compared: value.compared.len() as u32,
        above_msrp: value.above,
        below_msrp: value.below,
        at_msrp: value.at,
        no_product: value.no_product,
        shared_product: value.shared_product,
        no_msrp: value.no_msrp,
        unpriced: value.unpriced,
        median_ratio: value.median_ratio,
        top_above,
        top_below,
    })
}

/// The valuable printings, each with up to [`DECKS_PER_CARD`] of its decks, newest first
/// (undated last), then name and slug.
fn valuable_cards(
    decks: &[precon_deck::Model],
    valuable: &[fold::Valuable],
    hydrated: &HashMap<i32, CardResponse>,
) -> Vec<PreconValuableCard> {
    let by_id: HashMap<i32, &precon_deck::Model> = decks.iter().map(|d| (d.id, d)).collect();
    valuable
        .iter()
        .filter_map(|row| {
            let mut listed: Vec<&precon_deck::Model> = row
                .decks
                .iter()
                .filter_map(|id| by_id.get(id).copied())
                .collect();
            listed.sort_by(|a, b| {
                b.released_at
                    .is_some()
                    .cmp(&a.released_at.is_some())
                    .then_with(|| b.released_at.cmp(&a.released_at))
                    .then_with(|| a.name.cmp(&b.name))
                    .then_with(|| a.slug.cmp(&b.slug))
            });
            Some(PreconValuableCard {
                card: hydrated.get(&row.card_id)?.clone(),
                foil: row.foil,
                price_usd: format_cents(i128::from(row.cents)),
                precon_count: row.decks.len() as u32,
                precons: listed
                    .into_iter()
                    .take(DECKS_PER_CARD)
                    .map(|deck| PreconStatsDeckRef {
                        slug: deck.slug.clone(),
                        name: deck.name.clone(),
                        set_code: deck.set_code.clone(),
                        released_at: deck.released_at.clone(),
                    })
                    .collect(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::handlers::cache::{NO_STORE, is_etaggable, public_cache_value};

    fn cache_control(response: &axum::response::Response) -> Option<&str> {
        response
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
    }

    #[test]
    fn a_torn_body_is_no_store_and_never_etagged_a_shareable_one_takes_the_public_policy() {
        let torn = stats_response(Served {
            body: Arc::new(b"{}".to_vec()),
            shareable: false,
        });
        assert_eq!(cache_control(&torn), Some(NO_STORE));
        // The public layer leaves a pre-set header alone, and no-store earns no validator.
        assert_eq!(public_cache_value(torn.status(), true), None);
        assert!(!is_etaggable(torn.status(), cache_control(&torn)));

        let kept = stats_response(Served {
            body: Arc::new(b"{}".to_vec()),
            shareable: true,
        });
        assert_eq!(
            cache_control(&kept),
            None,
            "the public catalog layer fills it"
        );
        let policy = public_cache_value(kept.status(), false);
        assert!(is_etaggable(kept.status(), policy));
    }
}
