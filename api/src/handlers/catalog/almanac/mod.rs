//! The **catalog almanac**: catalog-shape statistics, public and the same for every visitor.
//!
//! - `GET /api/games/{game}/stats/timeline` — the catalog year by year: printings (new vs
//!   reprint), each year's new cards' mana value, colours, creature size, rules-text length
//!   and keywords, and the sets released.
//! - `GET /api/games/{game}/stats/records` — superlatives (longest name, highest mana value,
//!   most printings, most rulings …), each with its top cards.
//! - `GET /api/games/{game}/stats/color-pie` — curated function tags × colour buckets.
//!
//! **One eligibility seam** ([`eligibility`]) decides which printings count, and every figure
//! reads its verdict; the payloads carry the rules and what they left out ([`AlmanacMethod`]).
//! **Two units**: a *printing* counts in its own release year; a *card* (an `oracle_id`) once,
//! in the year of its first counted printing ([`fold`]).
//!
//! **Computed once per catalog epoch, never per request** ([`cache`]): the first read of a
//! game after a sync tick runs one keyset-paged pass over the listed printings ([`load`]),
//! folds it in Rust ([`fold`], [`timeline`], [`records`], [`pie`] — pure and unit-tested),
//! hydrates only the record holders' card payloads, and memoises all three serialized bodies
//! for every visitor. No clock beyond stored dates (the card sync's own finish time is the
//! `as_of` future-dated printings are judged against), so CDN + `ETag` caching in the public
//! catalog group holds. No query parameters, so nothing to validate beyond the game.

mod cache;
mod dto;
mod eligibility;
mod facts;
mod fold;
mod load;
mod pie;
mod records;
mod timeline;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::State;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::analytics_cache::json_body_response;
use crate::entities::card;
use crate::entities::prelude::Card;
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::{CardResponse, require_game};
use crate::scryfall::format_date;
use crate::state::AppState;

pub use cache::AlmanacCache;
use dto::{
    AlmanacColorCounts, AlmanacColorPie, AlmanacMethod, AlmanacRecord, AlmanacRecordEntry,
    AlmanacRecords, AlmanacTimeline,
};

use cache::AlmanacBodies;
use eligibility::{DESIGN_EXCLUDED_SET_TYPES, EXCLUDED_LAYOUTS, EXCLUDED_SET_TYPES};
use fold::Fold;

/// The game's memoised bodies (computing them on a miss).
async fn bodies(state: &AppState, game: &str) -> Result<Arc<AlmanacBodies>, AppError> {
    require_game(game)?;
    let epoch = state.analytics_cache.price_epoch(game).await;
    state
        .almanac
        .get_or_compute(game, epoch, || compute(state, game))
        .await
}

/// Catalog timeline
///
/// `GET /api/games/{game}/stats/timeline` -> the catalog year by year: printings released
/// (new vs reprint), and each year's **new cards** — a card counted once, in the year of its
/// first printing — by mana value, colour, creature power/toughness, rules-text length and
/// keywords, plus the sets released by type. Which printings count is stated in `method`. The
/// same for every visitor and CDN-cacheable.
#[utoipa::path(
    get,
    path = "/api/games/{game}/stats/timeline",
    tag = "Catalog",
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    responses(
        (status = 200, description = "The catalog timeline.", body = AlmanacTimeline),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn almanac_timeline(
    State(state): State<AppState>,
    Path(game): Path<String>,
) -> Result<axum::response::Response, AppError> {
    let bodies = bodies(&state, &game).await?;
    Ok(json_body_response(bodies.timeline.clone()))
}

/// Catalog records
///
/// `GET /api/games/{game}/stats/records` -> the catalog's superlatives — longest and shortest
/// name, longest rules text, highest mana value, most coloured pips, biggest power and
/// toughness, most keywords, most printings, most rulings, oldest card never reprinted — each
/// with its top 5 cards. Joke-set cards take no part; a record with no data is listed in
/// `unavailable` instead. The same for every visitor and CDN-cacheable.
#[utoipa::path(
    get,
    path = "/api/games/{game}/stats/records",
    tag = "Catalog",
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    responses(
        (status = 200, description = "The catalog records.", body = AlmanacRecords),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn almanac_records(
    State(state): State<AppState>,
    Path(game): Path<String>,
) -> Result<axum::response::Response, AppError> {
    let bodies = bodies(&state, &game).await?;
    Ok(json_body_response(bodies.records.clone()))
}

/// Colour pie in practice
///
/// `GET /api/games/{game}/stats/color-pie` -> for a curated list of function (oracle) tags,
/// how many distinct non-land cards carry each, per colour bucket, beside each bucket's total.
/// `available: false` when no tags have been imported (unknown, not zero). The same for every
/// visitor and CDN-cacheable.
#[utoipa::path(
    get,
    path = "/api/games/{game}/stats/color-pie",
    tag = "Catalog",
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    responses(
        (status = 200, description = "The colour pie.", body = AlmanacColorPie),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn almanac_color_pie(
    State(state): State<AppState>,
    Path(game): Path<String>,
) -> Result<axum::response::Response, AppError> {
    let bodies = bodies(&state, &game).await?;
    Ok(json_body_response(bodies.color_pie.clone()))
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_string()).collect()
}

fn method(fold: &Fold, as_of: Option<chrono::NaiveDate>) -> AlmanacMethod {
    AlmanacMethod {
        as_of: as_of.map(format_date),
        excluded_layouts: strings(&EXCLUDED_LAYOUTS),
        excluded_set_types: strings(&EXCLUDED_SET_TYPES),
        design_excluded_set_types: strings(&DESIGN_EXCLUDED_SET_TYPES),
        excluded: fold.excluded.clone(),
        printings: fold.printings,
        cards: u32::try_from(fold.cards.len()).unwrap_or(u32::MAX),
    }
}

fn serialize<T: serde::Serialize>(value: &T, what: &str) -> Result<Vec<u8>, AppError> {
    serde_json::to_vec(value).map_err(|err| AppError::Internal(format!("serialize {what}: {err}")))
}

/// One computation: the reads, the folds, the record holders' hydration, three bodies.
async fn compute(state: &AppState, game: &str) -> Result<AlmanacBodies, AppError> {
    let db = &state.db;
    let as_of = load::as_of(db, game).await?;
    let sets = load::sets(db, game).await?;
    let mut fold = load::fold_cards(db, game, &sets, as_of).await?;
    fold.excluded.folded_variants = load::folded_variants(db, game).await?;
    let rulings = load::rulings(db, game).await?;
    let tags = load::tags(db, game).await?;
    let method = method(&fold, as_of);

    let (years, keyword_trends) = timeline::build(&fold, &load::released_sets(&sets, as_of));
    let timeline = AlmanacTimeline {
        method: method.clone(),
        partial_year: timeline::partial_year(as_of, &years),
        years,
        keyword_trends,
    };

    let (ranked, unavailable) = records::rank(&fold, &rulings);
    let cards = hydrate(
        state,
        game,
        ranked
            .iter()
            .flat_map(|r| r.entries.iter().map(|e| e.0))
            .collect(),
    )
    .await?;
    let records = AlmanacRecords {
        method: method.clone(),
        records: ranked
            .into_iter()
            .map(|record| AlmanacRecord {
                key: record.key.to_string(),
                unit: record.unit.to_string(),
                entries: record
                    .entries
                    .into_iter()
                    .filter_map(|(id, value, detail)| {
                        Some(AlmanacRecordEntry {
                            card: cards.get(&id)?.clone(),
                            value,
                            detail,
                        })
                    })
                    .collect(),
            })
            .collect(),
        unavailable,
    };

    let color_pie = match tags {
        None => AlmanacColorPie {
            method,
            available: false,
            totals: AlmanacColorCounts::default(),
            tags: Vec::new(),
            missing_tags: Vec::new(),
        },
        Some((present, missing)) => AlmanacColorPie {
            method,
            available: true,
            totals: pie::totals(&fold),
            tags: present
                .into_iter()
                .map(|rows| pie::tag(&fold, rows))
                .collect(),
            missing_tags: missing,
        },
    };

    Ok(AlmanacBodies {
        timeline: serialize(&timeline, "almanac timeline")?,
        records: serialize(&records, "almanac records")?,
        color_pie: serialize(&color_pie, "almanac colour pie")?,
    })
}

/// The record holders' card payloads, keyed by internal id (a card gone since the pass is
/// skipped when shaped — a slightly short list, never an error).
async fn hydrate(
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
