//! Catalog-wide **market trends**: `GET /api/games/{game}/trends?window=&min_price=` — what is
//! moving across *every* card and sealed product, not just a user's holdings (the collection
//! movers, `handlers::collection::price_movements`, are that per-user twin and share its
//! window vocabulary, [`MoverWindowSel`], and its money helpers).
//!
//! For one window it answers, per series (singles from `card_price_history`, sealed from
//! `product_price_history`, each with its own dates): the top `$` and `%` gainers and losers,
//! breadth (how many rose / fell / held) and a market index (summed price now vs then, over the
//! items the window compares), and — singles only — that index split by rarity and by price
//! tier, plus the sets on the move. Each series also carries its **total market value** — every
//! item priced on its latest complete date, one copy each — which, unlike the compared index,
//! is window-independent: summed once per epoch on the shared [`reference`].
//!
//! **Two date slices, never a per-row subplan.** Each series' reference date is its latest
//! **completely captured** day — the completed-capture stamp
//! ([`crate::catalog::capture_state`]), never the raw `MAX(as_of_date)`, which is a partial
//! slice while the daily capture's autocommitted batches are still landing. A window resolves
//! to ONE baseline date — the newest capture at or before the reference date minus the window
//! ([`MoverWindowSel::lookback_days`], the collection's own offsets) — and compares two
//! whole-day slices of the history table, each one contiguous range of `m…050`'s
//! `(game, as_of_date, id)` index ([`load`]). The ranking and every aggregate are a merge-join
//! of those slices in Rust, in integer cents ([`rank`]); only the final top-N rows are hydrated
//! into full card/product payloads. An item not captured on both dates simply isn't compared,
//! nor is one released after the baseline date (preorder pricing) or a finish whose two prices
//! are an implausible pair (an upstream placeholder) — both guards sit where [`rank`] forms
//! pairs, so the item is absent from every list and aggregate.
//! The `day` window keeps the collection movers' fallback: when the latest capture moved
//! nothing (an unchanged upstream feed), it compares the previous capture instead and says so
//! in `as_of`.
//!
//! **Computed once per price epoch, lazily, then memoised** ([`cache`]) — never per request.
//! Lazily on the first read rather than in the sync tick because the tick takes only a
//! `&DatabaseConnection` (no `AppState`, so no memo to fill), most windows are never asked for
//! between two ticks, and the public catalog CDN group already shields the origin. The latest
//! slice and the singles catalog metadata are the game's shared [`reference`], read once per
//! epoch for all six windows, so a cold window costs one baseline seek + one baseline slice
//! (plus the reference, for the first window of an epoch), once per epoch per replica, behind
//! a per-game gate so a cold burst computes once. Every `min_price` floor's body comes out of
//! that one pass, so the floor is a pick, not a recompute.
//!
//! **The same for every visitor**: public, no auth, no clock beyond the stored dates — CDN +
//! `ETag` cached in the public catalog group like every other catalog read. The parameter space
//! is closed (six windows × four floors), each value validated to a `422`.

mod cache;
mod dto;
mod load;
mod rank;
mod reference;

use std::collections::{HashMap, HashSet};

use axum::extract::State;
use chrono::{Duration, NaiveDate};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::Deserialize;

use crate::analytics_cache::json_body_response;
use crate::entities::prelude::{Card, CardSet, Product};
use crate::entities::{card, card_set, product};
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::price_window::MoverWindowSel;
use crate::handlers::shared::product_holdings::set_name_map;
use crate::handlers::shared::valuation::{format_cents, format_signed_cents};
use crate::handlers::shared::{CardResponse, ProductResponse, product_response, require_game};
use crate::scryfall::format_date;
use crate::state::AppState;

pub use cache::MarketTrendsCache;

/// The whole-day slice seam the **big-move alerts** ([`crate::move_alerts`]) share with the
/// trends: the latest completely captured date and the baseline seek, the keyset slice read,
/// every printing's release date, and the one pair-forming function that applies both noise
/// guards (released after the baseline, implausible pair). Re-exported rather than copied so a
/// change to what "comparable" means lands on both surfaces at once.
pub(crate) mod slices {
    pub(crate) use super::load::{
        History, load_card_releases, load_slice, reference_capture, snapshot_date,
    };
    pub(crate) use super::rank::{
        Cents, Day, ReleaseDays, SliceRow, for_each_compared_finish, parse_day,
    };
}
pub use dto::{
    MarketTotal, MarketTrends, SealedTrends, SinglesTrends, TrendBucket, TrendCardMover,
    TrendProductMover, TrendSet, TrendStats,
};

use cache::TrendBodies;
use load::{History, load_slice, snapshot_date};
use rank::{
    CardMeta, Catalog, MIN_SET_PRICED, Move, PCT_FLOORS_USD, ReleaseDays, SeriesRank, Stats, Total,
    parse_day, rank_series,
};
use reference::Reference;

/// The window answered when the caller names none.
const DEFAULT_WINDOW: MoverWindowSel = MoverWindowSel::Week;

/// `?window=&min_price=`, both optional. Parsed as strings so a bad value is our JSON `422`.
#[derive(Debug, Default, Deserialize)]
pub struct TrendsParams {
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub min_price: Option<String>,
}

/// The requested window: a fixed one (`all_time` has no shared baseline date to slice at).
fn parse_window(value: Option<&str>) -> Result<MoverWindowSel, AppError> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(DEFAULT_WINDOW);
    };
    let window = MoverWindowSel::parse(value)?;
    if window.lookback_days().is_none() {
        return Err(AppError::Validation(format!(
            "market trends have no {value:?} window; expected one of \
             day/week/month/year/two_year/three_year"
        )));
    }
    Ok(window)
}

/// The requested percentage-list floor in whole dollars: one of [`PCT_FLOORS_USD`].
fn parse_floor(value: Option<&str>) -> Result<u32, AppError> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(PCT_FLOORS_USD[0]);
    };
    PCT_FLOORS_USD
        .iter()
        .copied()
        .find(|floor| floor.to_string() == value)
        .ok_or_else(|| {
            AppError::Validation(format!(
                "unknown min_price {value:?}; expected one of {}",
                PCT_FLOORS_USD.map(|f| f.to_string()).join("/")
            ))
        })
}

/// Market trends
///
/// `GET /api/games/{game}/trends` -> what is moving across the whole catalog over one window:
/// the top 25 singles and sealed gainers/losers by `$` and by `%` (the `%` lists above a
/// baseline price floor), breadth and a market index, the singles index by rarity and by price
/// tier, and the top 10 sets on the move each way. Each series compares two daily snapshots —
/// its newest completely captured one and the newest at or before that minus the window — so a
/// too-short history is a well-formed 200 with empty lists and a `null` baseline. The same for
/// every visitor and CDN-cacheable.
#[utoipa::path(
    get,
    path = "/api/games/{game}/trends",
    tag = "Catalog",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("window" = Option<String>, Query, description = "`day` / `week` (default) / `month` / `year` / `two_year` / `three_year`. `day` compares the previous capture when the latest moved nothing."),
        ("min_price" = Option<String>, Query, description = "The baseline price floor, in whole USD, for the percentage lists: `1` (default) / `5` / `20` / `100`."),
    ),
    responses(
        (status = 200, description = "The window's market trends.", body = MarketTrends),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "Unknown `window` (or `all_time`) or `min_price` value."),
    ),
)]
pub async fn market_trends(
    State(state): State<AppState>,
    Path(game): Path<String>,
    Query(params): Query<TrendsParams>,
) -> Result<axum::response::Response, AppError> {
    require_game(&game)?;
    let window = parse_window(params.window.as_deref())?;
    let floor = parse_floor(params.min_price.as_deref())?;
    let epoch = state.analytics_cache.price_epoch(&game).await;
    let bodies = state
        .market_trends
        .get_or_compute(
            &game,
            window,
            epoch,
            || Reference::load(&state.db, &game),
            |reference| {
                let (state, game) = (&state, &game);
                async move { compute_bodies(state, &reference, game, window).await }
            },
        )
        .await?;
    let body = bodies
        .body(floor)
        .ok_or_else(|| AppError::Internal(format!("market trends body for floor {floor}")))?;
    Ok(json_body_response(body.to_vec()))
}

/// One series' comparison: the dates it ran between and its ranking.
struct SeriesOutcome {
    latest: Option<String>,
    as_of: Option<String>,
    baseline: Option<String>,
    rank: SeriesRank,
    /// The series' window-independent total on `latest` (the shared reference's).
    total: Total,
}

/// `date` minus `days`, as a snapshot-date string.
fn days_before(date: &str, days: i64) -> Result<String, AppError> {
    let parsed = NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map_err(|e| AppError::Internal(format!("unparseable snapshot date {date:?}: {e}")))?;
    Ok(format_date(parsed - Duration::days(days)))
}

/// A snapshot date as a [`rank::Day`] (the release guard's baseline).
fn day_of(date: &str) -> Result<rank::Day, AppError> {
    parse_day(Some(date))
        .ok_or_else(|| AppError::Internal(format!("unparseable snapshot date {date:?}")))
}

/// Compare one history table over `window`: the reference (latest complete) capture against the
/// newest at or before it minus the window, with the `day` fallback. The latest slice and the
/// singles catalog side come from the game's shared `reference` (read once per epoch — the
/// series' total needs them on every window, a baseline-less one included); this reads only the
/// baseline date and slice.
async fn compare(
    state: &AppState,
    reference: &Reference,
    table: History,
    game: &str,
    window: MoverWindowSel,
) -> Result<SeriesOutcome, AppError> {
    let db = &state.db;
    let total = reference.total(db, table, game).await?;
    let empty_meta = CardMeta::default();
    let empty = |latest: Option<String>, catalog: Catalog<'_>| SeriesOutcome {
        as_of: latest.clone(),
        latest,
        baseline: None,
        rank: rank_series(&[], &[], catalog, 0),
        total,
    };
    let meta_for_empty = match table {
        History::Cards => Catalog::Singles(&empty_meta),
        History::Products => Catalog::Sealed(&ReleaseDays::EMPTY),
    };

    let Some(latest) = reference.date(table).map(str::to_string) else {
        return Ok(empty(None, meta_for_empty));
    };
    let days = window.lookback_days().unwrap_or(1);
    let target = days_before(&latest, days)?;
    let Some(baseline) = snapshot_date(db, table, game, Some(&target)).await? else {
        return Ok(empty(Some(latest), meta_for_empty));
    };

    let catalog = match table {
        History::Cards => Catalog::Singles(reference.card_meta(db, game).await?),
        History::Products => Catalog::Sealed(reference.product_releases(db, game).await?),
    };
    let now = reference.slice(db, table, game).await?.unwrap_or_default();
    let prev = load_slice(db, table, game, &baseline).await?;
    let rank = rank_series(&prev, now, catalog, day_of(&baseline)?);

    // An unchanged latest capture moves nothing: for `day`, compare the previous capture (the
    // current baseline) against its own predecessor instead, reusing the slice in hand.
    if window == MoverWindowSel::Day && rank.has_no_movers() {
        let earlier_target = days_before(&baseline, days)?;
        if let Some(earlier) = snapshot_date(db, table, game, Some(&earlier_target)).await? {
            let earlier_slice = load_slice(db, table, game, &earlier).await?;
            let retried = rank_series(&earlier_slice, &prev, catalog, day_of(&earlier)?);
            if !retried.has_no_movers() {
                return Ok(SeriesOutcome {
                    latest: Some(latest),
                    as_of: Some(baseline),
                    baseline: Some(earlier),
                    rank: retried,
                    total,
                });
            }
        }
    }
    Ok(SeriesOutcome {
        as_of: Some(latest.clone()),
        latest: Some(latest),
        baseline: Some(baseline),
        rank,
        total,
    })
}

/// Run one window's computation and serialize a body per `min_price` floor.
async fn compute_bodies(
    state: &AppState,
    reference: &Reference,
    game: &str,
    window: MoverWindowSel,
) -> Result<TrendBodies, AppError> {
    let singles = compare(state, reference, History::Cards, game, window).await?;
    let sealed = compare(state, reference, History::Products, game, window).await?;

    let cards = hydrate_cards(state, game, singles.rank.mover_ids().collect()).await?;
    let products = hydrate_products(state, game, sealed.rank.mover_ids().collect()).await?;
    let sets = load_sets(
        state,
        game,
        singles
            .rank
            .sets_up
            .iter()
            .chain(&singles.rank.sets_down)
            .map(|(code, _)| code.clone())
            .collect(),
    )
    .await?;

    let mut by_floor = Vec::with_capacity(PCT_FLOORS_USD.len());
    for floor in PCT_FLOORS_USD {
        let response = MarketTrends {
            window: window.token().to_string(),
            min_price_usd: format_cents(i128::from(floor) * 100),
            singles: singles_trends(&singles, floor, &cards, &sets),
            sealed: sealed_trends(&sealed, floor, &products),
        };
        let body = serde_json::to_vec(&response)
            .map_err(|err| AppError::Internal(format!("serialize market trends: {err}")))?;
        by_floor.push((floor, body));
    }
    Ok(TrendBodies { by_floor })
}

/// The listed card payloads for the movers, keyed by internal id. A card gone since the
/// snapshot is skipped when shaped (a slightly short list, never an error).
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

/// The product payloads for the sealed movers, keyed by internal id.
async fn hydrate_products(
    state: &AppState,
    game: &str,
    ids: HashSet<i32>,
) -> Result<HashMap<i32, ProductResponse>, AppError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let names = set_name_map(state, game).await?;
    Ok(Product::find()
        .filter(product::Column::Game.eq(game))
        .filter(product::Column::Id.is_in(ids))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|model| (model.id, product_response(model, &names)))
        .collect())
}

/// The `card_sets` rows of the ranked sets, keyed by code.
async fn load_sets(
    state: &AppState,
    game: &str,
    codes: HashSet<String>,
) -> Result<HashMap<String, card_set::Model>, AppError> {
    if codes.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(CardSet::find()
        .filter(card_set::Column::Game.eq(game))
        .filter(card_set::Column::Code.is_in(codes))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|set| (set.code.clone(), set))
        .collect())
}

fn total_dto(outcome: &SeriesOutcome) -> MarketTotal {
    MarketTotal {
        as_of: outcome.latest.clone(),
        priced: outcome.total.priced,
        total_usd: format_cents(outcome.total.cents),
    }
}

fn stats_dto(stats: &Stats) -> TrendStats {
    TrendStats {
        priced: stats.priced,
        up: stats.up,
        down: stats.down,
        unchanged: stats.unchanged,
        total_prev: format_cents(stats.prev_total),
        total_now: format_cents(stats.now_total),
        change_usd: format_signed_cents(stats.change()),
        change_pct: rank::pct(stats.change(), stats.prev_total),
    }
}

/// The movement fields every mover row shares: `(prev, now, change, pct)`.
fn money(m: &Move) -> (String, String, String, Option<f64>) {
    (
        format_cents(i128::from(m.prev)),
        format_cents(i128::from(m.now)),
        format_signed_cents(i128::from(m.change)),
        m.pct(),
    )
}

fn card_movers(moves: &[Move], cards: &HashMap<i32, CardResponse>) -> Vec<TrendCardMover> {
    moves
        .iter()
        .filter_map(|m| {
            let (price_prev, price_now, change_usd, change_pct) = money(m);
            Some(TrendCardMover {
                card: cards.get(&m.id)?.clone(),
                foil: m.foil,
                price_prev,
                price_now,
                change_usd,
                change_pct,
            })
        })
        .collect()
}

fn product_movers(
    moves: &[Move],
    products: &HashMap<i32, ProductResponse>,
) -> Vec<TrendProductMover> {
    moves
        .iter()
        .filter_map(|m| {
            let (price_prev, price_now, change_usd, change_pct) = money(m);
            Some(TrendProductMover {
                product: products.get(&m.id)?.clone(),
                foil: m.foil,
                price_prev,
                price_now,
                change_usd,
                change_pct,
            })
        })
        .collect()
}

/// The `%` lists for `floor` (always present: one per [`PCT_FLOORS_USD`] entry).
fn pct_lists(rank: &SeriesRank, floor: u32) -> (&[Move], &[Move]) {
    rank.pct
        .iter()
        .find(|lists| lists.floor_usd == floor)
        .map_or((&[], &[]), |lists| {
            (lists.gainers.as_slice(), lists.losers.as_slice())
        })
}

fn trend_sets(
    ranked: &[(String, Stats)],
    sets: &HashMap<String, card_set::Model>,
) -> Vec<TrendSet> {
    ranked
        .iter()
        .map(|(code, stats)| {
            let row = sets.get(code);
            TrendSet {
                code: code.clone(),
                name: row.map_or_else(|| code.to_uppercase(), |set| set.name.clone()),
                set_type: row.and_then(|set| set.set_type.clone()),
                released_at: row.and_then(|set| set.released_at.clone()),
                stats: stats_dto(stats),
            }
        })
        .collect()
}

fn singles_trends(
    outcome: &SeriesOutcome,
    floor: u32,
    cards: &HashMap<i32, CardResponse>,
    sets: &HashMap<String, card_set::Model>,
) -> SinglesTrends {
    let rank = &outcome.rank;
    let (pct_up, pct_down) = pct_lists(rank, floor);
    SinglesTrends {
        latest: outcome.latest.clone(),
        as_of: outcome.as_of.clone(),
        baseline: outcome.baseline.clone(),
        gainers: card_movers(&rank.gainers, cards),
        losers: card_movers(&rank.losers, cards),
        pct_gainers: card_movers(pct_up, cards),
        pct_losers: card_movers(pct_down, cards),
        market: stats_dto(&rank.market),
        total: total_dto(outcome),
        by_rarity: rank
            .by_rarity
            .iter()
            .map(|(key, stats)| TrendBucket {
                key: key.clone(),
                stats: stats_dto(stats),
            })
            .collect(),
        by_price_tier: rank
            .by_tier
            .iter()
            .map(|(key, stats)| TrendBucket {
                key: (*key).to_string(),
                stats: stats_dto(stats),
            })
            .collect(),
        sets_up: trend_sets(&rank.sets_up, sets),
        sets_down: trend_sets(&rank.sets_down, sets),
        set_min_priced: MIN_SET_PRICED,
    }
}

fn sealed_trends(
    outcome: &SeriesOutcome,
    floor: u32,
    products: &HashMap<i32, ProductResponse>,
) -> SealedTrends {
    let rank = &outcome.rank;
    let (pct_up, pct_down) = pct_lists(rank, floor);
    SealedTrends {
        latest: outcome.latest.clone(),
        as_of: outcome.as_of.clone(),
        baseline: outcome.baseline.clone(),
        gainers: product_movers(&rank.gainers, products),
        losers: product_movers(&rank.losers, products),
        pct_gainers: product_movers(pct_up, products),
        pct_losers: product_movers(pct_down, products),
        market: stats_dto(&rank.market),
        total: total_dto(outcome),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_and_floor_parse_to_a_closed_set() {
        assert_eq!(parse_window(None).unwrap(), DEFAULT_WINDOW);
        assert_eq!(parse_window(Some(" ")).unwrap(), DEFAULT_WINDOW);
        assert_eq!(parse_window(Some("day")).unwrap(), MoverWindowSel::Day);
        assert_eq!(
            parse_window(Some("three_year")).unwrap(),
            MoverWindowSel::ThreeYear
        );
        assert!(matches!(
            parse_window(Some("all_time")),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            parse_window(Some("fortnight")),
            Err(AppError::Validation(_))
        ));

        assert_eq!(parse_floor(None).unwrap(), 1);
        assert_eq!(parse_floor(Some("20")).unwrap(), 20);
        for bad in ["0", "2", "1.00", "-1", "abc"] {
            assert!(
                matches!(parse_floor(Some(bad)), Err(AppError::Validation(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn days_before_measures_calendar_days() {
        assert_eq!(days_before("2024-03-01", 1).unwrap(), "2024-02-29");
        assert_eq!(days_before("2024-03-01", 30).unwrap(), "2024-01-31");
        assert!(days_before("garbage", 1).is_err());
    }
}
