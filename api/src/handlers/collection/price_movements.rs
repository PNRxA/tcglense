//! Collection price movements: the biggest **gain and loss movements** across the cards and
//! sealed products a signed-in user owns, from one day through all captured history.
//!
//! A "movement" is the change in the USD price of **one copy** of an owned item over a window
//! — never multiplied by how many copies the user holds (a $10 card that gained $1 reads
//! `10.00 +1.00` whether they own one copy or twenty; issue: owning two made it `20.00
//! +2.00`, which read as the card's price doubling). A holding owned in both finishes is
//! represented by the finish whose single-copy price moved the most (ties prefer regular),
//! and the response says which finish that was (`foil`).
//! Cards and sealed products are ranked independently by that per-copy change, then selected
//! in the UI with a Singles / Sealed switch. Each window also carries a **percentage** ranking
//! (`pct_gainers` / `pct_losers`) under the market trends' rule (`handlers::catalog::trends`):
//! among the owned finishes whose window-baseline price is at least the requested
//! `?min_price=` floor (`$1` default — the shared `price_window::PCT_FLOORS_USD` vocabulary),
//! the one whose single-copy price moved the most in percent represents the holding, so a
//! penny card's +300% cannot crowd out the list. That finish can differ from the `$` lists'
//! representative for the same holding. Both kinds expose seven windows (1d / 7d / 30d / 1y /
//! 2y / 3y / all time), measured back from the latest snapshot for that holding kind. When
//! the latest 1d comparison has no movers, the day window retries from the previous available
//! snapshot so an unchanged current capture does not hide the last daily movement. Fixed
//! windows carry the most recent price at or before their baseline; all time
//! uses each finish's own earliest captured non-null price so a newer printing is compared
//! across all of *its* available history rather than being excluded by a global start date.
//!
//! Like [`super::value_history`], this reconstructs everything from the daily
//! card/product price snapshots (keyed by the same internal ids the holdings store)
//! plus the user's *current* counts — the counts only decide which finishes are candidates
//! (an unowned finish's price is not the user's news) and still ride the response so the UI
//! can show how many copies sit behind a movement. A finish is a candidate for a window only
//! when both anchors are priced (else the delta would be bogus), and a card counts as a mover
//! only when its chosen finish's price actually moved. All money math is integer cents; f64
//! is used only for the reported percentage.
//!
//! The per-item anchors are gathered by *point-seeking*, not scanning. The query is driven
//! from the holdings table ([`CollectionItem`] / [`CollectionProductItem`], filtered to the
//! user + game), and each of the ten window anchors is a correlated `LIMIT 1` scalar
//! sub-select over the price-history table: `game = ? AND {card,product}_id = <holding>.id`
//! seeks straight to that one item's contiguous run of the `m…031` covering index, an
//! optional trailing-`as_of_date` predicate bounds it, and `ORDER BY as_of_date` picks the
//! wanted end. That is one tiny index descent per held item per anchor — never a scan of
//! every history row of every held card — and it stays fast on the churned Postgres
//! visibility map the daily capture leaves behind (the "tiny point-seek" shape
//! `docs/tradeoffs.md` endorses over a full-scan aggregate). On a large collection the query
//! is split by held item id and its ranges run a few at a time ([`super::anchor_seeks`]), since
//! the descents of one statement wait for each other on a cold cache.
//!
//! By default every window is computed and returned together, so the UI's window selector and
//! Singles / Sealed switch are pure client-side toggles. The SPA instead passes
//! `?window=<day|week|month|year|two_year|three_year|all_time>` to compute **only the active
//! date range on demand**: [`AnchorNeeds`] selects the unrequested windows' anchors as SQL
//! `NULL` (so those sub-selects are never evaluated) and [`RawMoverSeries::rank`] ranks only
//! the requested window. A landing that only ever shows its default window then seeks ~2
//! anchors per held item instead of ten and skips the all-time `first_priced` index walk
//! entirely. Both holding kinds are still returned for the requested window (so the Singles /
//! Sealed switch stays client-side and a sealed-only owner still sees the panel), and the
//! reference dates are computed regardless of window. Omitting the param preserves the
//! original all-windows response for API-key consumers. Each `(window, min_price)` pair caches
//! independently under the same version keys (both ride the analytics-cache params segment).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use axum::extract::State;
use chrono::{Duration, NaiveDate};
use sea_orm::sea_query::{
    BinOper, ColumnRef, Expr, Func, IntoColumnRef, IntoTableRef, Keyword, Order, Query,
    SelectStatement, SimpleExpr, SubQueryStatement, TableRef,
};
use sea_orm::{ColumnTrait, EntityTrait, FromQueryResult, QueryFilter, QuerySelect};
use serde::{Deserialize, Serialize};

use crate::analytics_cache::json_body_response;
use crate::auth::extractor::AuthUser;
use crate::entities::prelude::{
    Card, CardPriceHistory, CollectionItem, CollectionProductItem, Product, ProductPriceHistory,
};
use crate::entities::{
    card, card_price_history, collection_item, collection_product_item, product,
    product_price_history,
};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::CardResponse;
use crate::handlers::shared::price_window::{MoverWindowSel, parse_pct_floor};
use crate::handlers::shared::product_holdings::{ProductResponse, product_response, set_name_map};
use crate::handlers::shared::require_game;
use crate::handlers::shared::valuation::{format_cents, format_signed_cents, price_cents};
use crate::scryfall::format_date;
use crate::state::AppState;

use super::analytics_inputs::{
    HistoryTable, HoldingRow, latest_snapshot_date, load_card_holdings, load_product_holdings,
};
use super::anchor_seeks::AnchorRead;

/// How many movers to return per direction, per window.
const TOP_N: usize = 5;

/// Query params for [`collection_movers`]: an optional `window` that scopes the whole
/// computation + response to one date range (see the module docs), and an optional
/// `min_price` — the percentage lists' baseline floor in whole USD (one of
/// `price_window::PCT_FLOORS_USD`). Both parsed as optional strings, not typed values, so an
/// unknown value becomes our JSON `422` via [`MoverWindowSel::parse`] / [`parse_pct_floor`]
/// rather than axum's default query rejection.
#[derive(Debug, Deserialize)]
pub struct MoversParams {
    pub window: Option<String>,
    #[serde(default)]
    pub min_price: Option<String>,
}

/// Which per-item anchors a `window` request needs fetched. Unneeded anchors are selected as
/// SQL `NULL` (no sub-select), so a single-window request skips the other windows' point-seeks
/// — and, for anything but all-time, the two `first_priced` index walks.
struct AnchorNeeds {
    day: bool,
    prev_day: bool,
    week: bool,
    month: bool,
    year: bool,
    two_year: bool,
    three_year: bool,
    first: bool,
}

impl AnchorNeeds {
    fn for_window(window: Option<MoverWindowSel>) -> Self {
        let all = window.is_none();
        let want = |w: MoverWindowSel| all || window == Some(w);
        Self {
            // The 1D fallback baseline (`prev_day`) rides with the day anchor.
            day: want(MoverWindowSel::Day),
            prev_day: want(MoverWindowSel::Day),
            week: want(MoverWindowSel::Week),
            month: want(MoverWindowSel::Month),
            year: want(MoverWindowSel::Year),
            two_year: want(MoverWindowSel::TwoYear),
            three_year: want(MoverWindowSel::ThreeYear),
            first: want(MoverWindowSel::AllTime),
        }
    }
}

/// The biggest gain/loss movements across a user's collection, for each supported window.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionMovers {
    /// The reference ("as of") date the movements are measured to: the most recent
    /// snapshot date across the user's priced card holdings, `"YYYY-MM-DD"`. `None` when no
    /// owned card has any captured price history (all lists then empty).
    pub as_of: Option<String>,
    /// The snapshot date used by `day`. Normally the same as `as_of`; when the latest
    /// comparison has no movers and retrying from the previous available snapshot finds
    /// some, this reports that fallback date instead.
    pub day_as_of: Option<String>,
    /// The baseline price floor every `pct_gainers` / `pct_losers` list (cards and sealed)
    /// applied, 2-dp USD string — the requested `min_price` (default `"1.00"`).
    pub min_price_usd: String,
    pub day: CollectionMoverList,
    pub week: CollectionMoverList,
    pub month: CollectionMoverList,
    pub year: CollectionMoverList,
    pub two_year: CollectionMoverList,
    pub three_year: CollectionMoverList,
    pub all_time: CollectionMoverList,
    /// Sealed-product movers kept separate from the backward-compatible card lists above.
    pub sealed: CollectionSealedMovers,
}

/// The ranked movers for one window: the top gainers and losers by single-copy `$` change,
/// and by `%` change.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionMoverList {
    pub gainers: Vec<CollectionMover>,
    pub losers: Vec<CollectionMover>,
    /// Top gainers by percent change, among the owned finishes priced at least
    /// `min_price_usd` at the window baseline. A holding is represented by the qualifying
    /// finish that moved the most in percent, which can differ from its `$`-list finish.
    pub pct_gainers: Vec<CollectionMover>,
    /// Top losers by percent change, under the same floor as `pct_gainers`.
    pub pct_losers: Vec<CollectionMover>,
}

/// One card's single-copy price movement, plus the counts held for context.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionMover {
    pub card: CardResponse,
    pub quantity: i32,
    pub foil_quantity: i32,
    /// Whether the reported prices are the **foil** finish's. An owned holding is represented
    /// by the owned finish whose single-copy price moved the most over the window (ties
    /// prefer regular).
    pub foil: bool,
    /// The represented finish's current price for **one copy**, 2-dp USD string — never
    /// multiplied by the quantities above.
    pub price_now: String,
    /// The same finish's single-copy price at the window baseline, 2-dp USD string.
    pub price_prev: String,
    /// `price_now - price_prev`, signed 2-dp USD string (negative for a loss, e.g. `"-3.50"`).
    pub change_usd: String,
    /// Percent change = change / price_prev * 100. `None` when `price_prev` is 0.
    pub change_pct: Option<f64>,
}

/// The sealed-product mover series, with the same windows as the card series.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionSealedMovers {
    pub as_of: Option<String>,
    /// The snapshot date used by `day`, with the same fallback semantics as card movers.
    pub day_as_of: Option<String>,
    pub day: CollectionSealedMoverList,
    pub week: CollectionSealedMoverList,
    pub month: CollectionSealedMoverList,
    pub year: CollectionSealedMoverList,
    pub two_year: CollectionSealedMoverList,
    pub three_year: CollectionSealedMoverList,
    pub all_time: CollectionSealedMoverList,
}

/// The ranked sealed-product movers for one window (the same `$` / `%` lists as
/// [`CollectionMoverList`], under the response's one `min_price_usd`).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionSealedMoverList {
    pub gainers: Vec<CollectionSealedMover>,
    pub losers: Vec<CollectionSealedMover>,
    pub pct_gainers: Vec<CollectionSealedMover>,
    pub pct_losers: Vec<CollectionSealedMover>,
}

/// One sealed product's single-copy price movement, plus the counts held for context (the
/// same per-copy semantics as [`CollectionMover`]).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionSealedMover {
    pub product: ProductResponse,
    pub quantity: i32,
    pub foil_quantity: i32,
    pub foil: bool,
    pub price_now: String,
    pub price_prev: String,
    pub change_usd: String,
    pub change_pct: Option<f64>,
}

impl CollectionMovers {
    /// The all-empty response (no holdings, or no captured price history at all), still
    /// naming the requested `%` floor.
    fn empty(floor_usd: u32) -> Self {
        Self {
            as_of: None,
            day_as_of: None,
            min_price_usd: floor_usd_string(floor_usd),
            day: CollectionMoverList::empty(),
            week: CollectionMoverList::empty(),
            month: CollectionMoverList::empty(),
            year: CollectionMoverList::empty(),
            two_year: CollectionMoverList::empty(),
            three_year: CollectionMoverList::empty(),
            all_time: CollectionMoverList::empty(),
            sealed: CollectionSealedMovers::empty(),
        }
    }
}

impl CollectionSealedMovers {
    fn empty() -> Self {
        Self {
            as_of: None,
            day_as_of: None,
            day: CollectionSealedMoverList::empty(),
            week: CollectionSealedMoverList::empty(),
            month: CollectionSealedMoverList::empty(),
            year: CollectionSealedMoverList::empty(),
            two_year: CollectionSealedMoverList::empty(),
            three_year: CollectionSealedMoverList::empty(),
            all_time: CollectionSealedMoverList::empty(),
        }
    }
}

impl CollectionSealedMoverList {
    fn empty() -> Self {
        Self {
            gainers: Vec::new(),
            losers: Vec::new(),
            pct_gainers: Vec::new(),
            pct_losers: Vec::new(),
        }
    }
}

impl CollectionMoverList {
    fn empty() -> Self {
        Self {
            gainers: Vec::new(),
            losers: Vec::new(),
            pct_gainers: Vec::new(),
            pct_losers: Vec::new(),
        }
    }
}

/// A whole-dollar floor as the wire's 2-dp USD string (`5` -> `"5.00"`).
fn floor_usd_string(floor_usd: u32) -> String {
    format_cents(floor_cents(floor_usd))
}

/// A whole-dollar floor in cents.
fn floor_cents(floor_usd: u32) -> i128 {
    i128::from(floor_usd) * 100
}

/// List collection movers
///
/// `GET /api/collection/{game}/movers` -> the signed-in user's biggest gain/loss movements —
/// single-copy price changes, never quantity-weighted — over the 1d / 7d / 30d / 1y / 2y /
/// 3y / all-time windows, ranked by `$` change and (above a baseline price floor) by `%`
/// change. `404` if the game is unknown;
/// an all-empty `{ "as_of": null, ... }` when the user owns nothing or no owned item has
/// captured price history. An empty latest-day comparison retries from the previous available
/// snapshot. The existing card lists stay backward-compatible; sealed products use the
/// parallel `sealed` series. The top-N is fixed.
#[utoipa::path(
    get,
    path = "/api/collection/{game}/movers",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("window" = Option<String>, Query, description = "Restrict to one window (`day`/`week`/`month`/`year`/`two_year`/`three_year`/`all_time`) and compute only that date range on demand; absent = every window (the original response). Both the Singles and Sealed series for the requested window are returned; unrequested windows come back empty."),
        ("min_price" = Option<String>, Query, description = "The baseline price floor, in whole USD, for the percentage lists (`pct_gainers` / `pct_losers`): `1` (default) / `5` / `20` / `100`. The `$` lists ignore it."),
    ),
    responses(
        (status = 200, description = "The user's biggest card/sealed-product gain/loss movements, each the price change of ONE copy of an owned finish (never multiplied by the quantities held; `foil` says which finish moved), ranked by `$` change (`gainers` / `losers`) and by `%` change among finishes priced at least `min_price_usd` at the window baseline (`pct_gainers` / `pct_losers`). Absent `window` returns every window (1d / 7d / 30d / 1y / 2y / 3y / all-time); a `window` value populates only that one. An empty latest-day comparison retries the previous available snapshot (all-empty when nothing owned or no captured price history).", body = CollectionMovers),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "Unknown `window` or `min_price` value."),
    ),
)]
pub async fn collection_movers(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    crate::extract::Query(params): crate::extract::Query<MoversParams>,
) -> Result<axum::response::Response, AppError> {
    require_game(&game)?;
    Ok(json_body_response(
        movers_body(&state, &user, &game, &params).await?,
    ))
}

/// The movers read behind [`collection_movers`], callable without the extractors (the MCP
/// `get_holdings_analysis` tool calls it too): validates `window` and `min_price`, then
/// answers the cached
/// JSON body — the exact bytes the route serves — through the analytics response cache.
/// The caller has already checked `game`.
pub(crate) async fn movers_body(
    state: &AppState,
    user: &crate::entities::user::Model,
    game: &str,
    params: &MoversParams,
) -> Result<Vec<u8>, AppError> {
    // Blank/absent `window` -> every window (the original all-windows response, kept for
    // API-key consumers); a value scopes the computation + response to that one date range.
    // Unknown values are a 422, mirroring value-history's `range`.
    let window = match params
        .window
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => None,
        Some(value) => Some(MoverWindowSel::parse(value)?),
    };
    let floor_usd = parse_pct_floor(params.min_price.as_deref())?;

    // Version-keyed, single-flight response cache (issues #413/#365): between the
    // user's own edits and the daily price capture this response cannot change, and
    // computing a full response point-seeks every held item's anchors. `get_or_compute`
    // also coalesces concurrent misses for the same key onto one computation. `None`
    // key = cache degraded, compute as normal. The params segment is
    // `<window token, empty for every window>:min<floor>` — unambiguous (no window token
    // holds a `:`), so each (date range, floor) pair caches independently, and never the
    // pre-floor bare-window segment, whose bodies lack the `%` lists.
    let cache_params = format!(
        "{}:min{floor_usd}",
        window.map_or("", MoverWindowSel::token)
    );
    let cache_key = state
        .analytics_cache
        .body_key(user.id, game, "movers", &cache_params)
        .await;
    let body = state
        .analytics_cache
        .get_or_compute(cache_key, || {
            let (state, user, game) = (state.clone(), user.clone(), game.to_string());
            async move {
                let payload = movers_payload(state, user, game, window, floor_usd).await?;
                serde_json::to_vec(&payload)
                    .map_err(|err| AppError::Internal(format!("serialize movers: {err}")))
            }
        })
        .await?;
    Ok(body)
}

/// Compute the movers payload (the handler above wraps this in the analytics
/// response cache; the early empty returns below are cached the same way).
async fn movers_payload(
    state: AppState,
    user: crate::entities::user::Model,
    game: String,
    window: Option<MoverWindowSel>,
    floor_usd: u32,
) -> Result<CollectionMovers, AppError> {
    let floor = floor_cents(floor_usd);
    // Which anchors to fetch for this request: every one for a full response, else just the
    // requested window's (the rest are selected as NULL below), and whether the 1D fallback
    // path runs at all.
    let needs = AnchorNeeds::for_window(window);
    let day_requested = window.is_none() || window == Some(MoverWindowSel::Day);

    // The user's current card + sealed holdings, reduced to ids/counts (the shared analytics
    // preamble). The counts decide which finishes are movement candidates (and ride the
    // response as context); the reported movement itself is always a single copy's price
    // change.
    let card_holdings = load_card_holdings(&state.db, user.id, &game).await?;
    let product_holdings = load_product_holdings(&state.db, user.id, &game).await?;

    if card_holdings.is_empty() && product_holdings.is_empty() {
        return Ok(CollectionMovers::empty(floor_usd));
    }

    // Find independent reference dates so the existing card series keeps its exact
    // semantics while sealed products can have a newer/older capture cadence.
    let card_latest =
        latest_snapshot_date(&state.db, &game, &card_holdings, HistoryTable::Cards).await?;
    let product_latest =
        latest_snapshot_date(&state.db, &game, &product_holdings, HistoryTable::Products).await?;
    if card_latest.is_none() && product_latest.is_none() {
        return Ok(CollectionMovers::empty(floor_usd));
    }
    let card_targets = card_latest
        .as_deref()
        .map(WindowTargets::from_latest)
        .transpose()?;
    let product_targets = product_latest
        .as_deref()
        .map(WindowTargets::from_latest)
        .transpose()?;

    // Gather the exact snapshots needed per item: the latest row, the last row at or before
    // each fixed baseline (plus `prev_day`, the 1D fallback's own baseline), and the first
    // non-null row for each finish. Prefixing each encoded snapshot with its ISO date lets a
    // `LIMIT 1` seek return the corresponding price row as one scalar. The query is driven
    // from the holdings table — one row per held card — and each anchor is a correlated
    // sub-select that descends the `m…031` covering index once for that one card
    // (`game = ? AND card_id = <holding>.card_id`, an optional trailing-date bound, then
    // `ORDER BY as_of_date {DESC|ASC} LIMIT 1`). Only these compact anchors cross the wire —
    // never the complete daily series. The date-bounded anchors (`latest`, `at_or_before`)
    // stop at the first matching row, so they never scan a card's whole history and stay a
    // handful of tiny index descents per item even on the churned visibility map the daily
    // capture leaves behind. The two `first_priced` anchors are the exception: their
    // `price_usd[_foil] IS NOT NULL` predicate is an index *filter* on a non-key column, so a
    // finish that is never priced (e.g. the foil price of a foil-less card) walks that one
    // item's run in index order finding nothing — still per-item and free of the old per-row
    // string aggregates, but not a point seek and not immune to post-capture heap-visibility
    // fetches. A held card with no captured history at all yields an all-NULL row (skipped
    // below), matching the old grouped query's silent omission.
    let mut price_rows: Vec<(i32, String, Option<String>, Option<String>)> = Vec::new();
    if let Some(targets) = &card_targets {
        let seek = SnapshotSeek::new(
            CardPriceHistory,
            card_price_history::Column::Game,
            card_price_history::Column::CardId,
            card_price_history::Column::AsOfDate,
            card_price_history::Column::PriceUsd,
            card_price_history::Column::PriceUsdFoil,
            (collection_item::Entity, collection_item::Column::CardId),
            &game,
        );
        let query = CollectionItem::find()
            .select_only()
            .column_as(collection_item::Column::CardId, "item_id")
            .expr_as(seek.latest(), "latest")
            .expr_as(seek.at_or_before_opt(&targets.day, needs.day), "day")
            .expr_as(
                seek.at_or_before_opt(&targets.prev_day, needs.prev_day),
                "prev_day",
            )
            .expr_as(seek.at_or_before_opt(&targets.week, needs.week), "week")
            .expr_as(seek.at_or_before_opt(&targets.month, needs.month), "month")
            .expr_as(seek.at_or_before_opt(&targets.year, needs.year), "year")
            .expr_as(
                seek.at_or_before_opt(&targets.two_year, needs.two_year),
                "two_year",
            )
            .expr_as(
                seek.at_or_before_opt(&targets.three_year, needs.three_year),
                "three_year",
            )
            .expr_as(
                seek.first_priced_opt(card_price_history::Column::PriceUsd, needs.first),
                "first_usd",
            )
            .expr_as(
                seek.first_priced_opt(card_price_history::Column::PriceUsdFoil, needs.first),
                "first_foil",
            )
            .filter(collection_item::Column::UserId.eq(user.id))
            .filter(collection_item::Column::Game.eq(game.as_str()));
        let rows: Vec<PriceAnchorSnapshots> = state
            .anchor_seeks
            .fetch(
                &state.db,
                AnchorRead::Movers,
                query,
                collection_item::Column::CardId,
                &card_holdings,
            )
            .await?;
        for anchors in rows {
            if anchors.latest.is_none() {
                continue;
            }
            price_rows.extend(anchors.into_price_rows()?);
        }
    }

    let mut product_price_rows: Vec<(i32, String, Option<String>, Option<String>)> = Vec::new();
    if let Some(targets) = &product_targets {
        let seek = SnapshotSeek::new(
            ProductPriceHistory,
            product_price_history::Column::Game,
            product_price_history::Column::ProductId,
            product_price_history::Column::AsOfDate,
            product_price_history::Column::PriceUsd,
            product_price_history::Column::PriceUsdFoil,
            (
                collection_product_item::Entity,
                collection_product_item::Column::ProductId,
            ),
            &game,
        );
        let query = CollectionProductItem::find()
            .select_only()
            .column_as(collection_product_item::Column::ProductId, "item_id")
            .expr_as(seek.latest(), "latest")
            .expr_as(seek.at_or_before_opt(&targets.day, needs.day), "day")
            .expr_as(
                seek.at_or_before_opt(&targets.prev_day, needs.prev_day),
                "prev_day",
            )
            .expr_as(seek.at_or_before_opt(&targets.week, needs.week), "week")
            .expr_as(seek.at_or_before_opt(&targets.month, needs.month), "month")
            .expr_as(seek.at_or_before_opt(&targets.year, needs.year), "year")
            .expr_as(
                seek.at_or_before_opt(&targets.two_year, needs.two_year),
                "two_year",
            )
            .expr_as(
                seek.at_or_before_opt(&targets.three_year, needs.three_year),
                "three_year",
            )
            .expr_as(
                seek.first_priced_opt(product_price_history::Column::PriceUsd, needs.first),
                "first_usd",
            )
            .expr_as(
                seek.first_priced_opt(product_price_history::Column::PriceUsdFoil, needs.first),
                "first_foil",
            )
            .filter(collection_product_item::Column::UserId.eq(user.id))
            .filter(collection_product_item::Column::Game.eq(game.as_str()));
        let rows: Vec<PriceAnchorSnapshots> = state
            .anchor_seeks
            .fetch(
                &state.db,
                AnchorRead::Movers,
                query,
                collection_product_item::Column::ProductId,
                &product_holdings,
            )
            .await?;
        for anchors in rows {
            if anchors.latest.is_none() {
                continue;
            }
            product_price_rows.extend(anchors.into_price_rows()?);
        }
    }

    // Group each card's snapshots (already ascending by date) and parse the decimal-string
    // prices to integer cents once, up front.
    let mut card_prices: HashMap<i32, Vec<PriceCell>> = HashMap::new();
    for (card_id, date, usd, foil) in price_rows {
        card_prices.entry(card_id).or_default().push(PriceCell {
            date,
            usd_cents: price_cents(usd.as_deref()),
            foil_cents: price_cents(foil.as_deref()),
        });
    }
    let mut product_prices: HashMap<i32, Vec<PriceCell>> = HashMap::new();
    for (product_id, date, usd, foil) in product_price_rows {
        product_prices
            .entry(product_id)
            .or_default()
            .push(PriceCell {
                date,
                usd_cents: price_cents(usd.as_deref()),
                foil_cents: price_cents(foil.as_deref()),
            });
    }

    let mut card_windows = RawMoverSeries::rank(
        &card_holdings,
        &card_prices,
        card_latest.as_deref(),
        card_targets.as_ref(),
        TOP_N,
        floor,
        window,
    );
    let mut product_windows = RawMoverSeries::rank(
        &product_holdings,
        &product_prices,
        product_latest.as_deref(),
        product_targets.as_ref(),
        TOP_N,
        floor,
        window,
    );

    // A daily capture can legitimately repeat every owned price (for example when the
    // upstream feed has not moved yet). In that case, retry 1D from the previous available
    // snapshot instead of returning a misleading "not enough history" state. Longer windows
    // keep their original latest anchor, so this fallback is independent and exposed via
    // `day_as_of` — which moves only when the retry actually found movement, so an empty 1D
    // list is never labeled with a reference date older than `as_of`.
    //
    // The trigger is a property of the *feed*, not of the user: a flat capture empties every
    // collection's 1D window at once, so this path is either cold or carrying the whole
    // endpoint's traffic for the day, over a private route nothing caches. It therefore reuses
    // the anchors already in hand wherever it can: `fallback_latest == targets.day` means the
    // previous capture is yesterday's (the daily-feed case), whose baseline is `prev_day` —
    // already fetched above, so the retry adds no I/O. Only a genuine hole in the capture
    // history lands the retry on a baseline no anchor selected, and pays for a second scan.
    // The `%` lists ride the retried window too; they never trigger it — every `%` mover is a
    // `$` mover (a qualifying owned finish that moved), so "no `$` movers" is the whole test.
    let mut card_day_as_of = card_latest.clone();
    if day_requested
        && raw_window_empty(&card_windows.day)
        && let Some(targets) = card_targets.as_ref()
        && let Some(fallback_latest) = previous_available_date(&card_prices, &targets.day)
    {
        let fallback_target = previous_day(&fallback_latest)?;
        if fallback_latest != targets.day {
            append_card_baselines(
                &state,
                &game,
                user.id,
                &card_holdings,
                &fallback_target,
                &mut card_prices,
            )
            .await?;
        }
        let retried = window_movers(
            &card_holdings,
            &card_prices,
            &fallback_latest,
            &fallback_target,
            TOP_N,
            floor,
        );
        if !raw_window_empty(&retried) {
            card_windows.day = retried;
            card_day_as_of = Some(fallback_latest);
        }
    }

    let mut product_day_as_of = product_latest.clone();
    if day_requested
        && raw_window_empty(&product_windows.day)
        && let Some(targets) = product_targets.as_ref()
        && let Some(fallback_latest) = previous_available_date(&product_prices, &targets.day)
    {
        let fallback_target = previous_day(&fallback_latest)?;
        if fallback_latest != targets.day {
            append_product_baselines(
                &state,
                &game,
                user.id,
                &product_holdings,
                &fallback_target,
                &mut product_prices,
            )
            .await?;
        }
        let retried = window_movers(
            &product_holdings,
            &product_prices,
            &fallback_latest,
            &fallback_target,
            TOP_N,
            floor,
        );
        if !raw_window_empty(&retried) {
            product_windows.day = retried;
            product_day_as_of = Some(fallback_latest);
        }
    }

    // The union of every item that survived into any final list. An item can rank in several
    // windows (and as a gainer in one, a loser in another), so de-duplicate before fetching.
    // The `%` lists are included: their representative can rank there and nowhere else.
    let needed_cards: HashSet<i32> = card_windows
        .lists()
        .into_iter()
        .flat_map(RawWindow::movers)
        .map(|raw| raw.item_id)
        .collect();
    let needed_products: HashSet<i32> = product_windows
        .lists()
        .into_iter()
        .flat_map(RawWindow::movers)
        .map(|raw| raw.item_id)
        .collect();

    // Fetch just those cards, keyed by the internal id the raw movers carry (capture the id
    // before `From` consumes the model). A raw mover whose card row is gone (a catalog
    // re-import dropped it) is skipped when shaped below — a slightly short list is correct;
    // we deliberately don't backfill.
    let cards: HashMap<i32, CardResponse> = if needed_cards.is_empty() {
        HashMap::new()
    } else {
        Card::find()
            .filter(card::Column::Game.eq(game.as_str()))
            .filter(card::Column::Id.is_in(needed_cards.iter().copied()))
            .all(&state.db)
            .await?
            .into_iter()
            .map(|model| {
                let id = model.id;
                (id, CardResponse::from(model))
            })
            .collect()
    };

    let products: HashMap<i32, ProductResponse> = if needed_products.is_empty() {
        HashMap::new()
    } else {
        let names = set_name_map(&state, &game).await?;
        Product::find()
            .filter(product::Column::Game.eq(game.as_str()))
            .filter(product::Column::Id.is_in(needed_products.iter().copied()))
            .all(&state.db)
            .await?
            .into_iter()
            .map(|model| {
                let id = model.id;
                (id, product_response(model, &names))
            })
            .collect()
    };

    Ok(CollectionMovers {
        as_of: card_latest,
        day_as_of: card_day_as_of,
        min_price_usd: floor_usd_string(floor_usd),
        day: shape_card_window(card_windows.day, &cards),
        week: shape_card_window(card_windows.week, &cards),
        month: shape_card_window(card_windows.month, &cards),
        year: shape_card_window(card_windows.year, &cards),
        two_year: shape_card_window(card_windows.two_year, &cards),
        three_year: shape_card_window(card_windows.three_year, &cards),
        all_time: shape_card_window(card_windows.all_time, &cards),
        sealed: CollectionSealedMovers {
            as_of: product_latest,
            day_as_of: product_day_as_of,
            day: shape_sealed_window(product_windows.day, &products),
            week: shape_sealed_window(product_windows.week, &products),
            month: shape_sealed_window(product_windows.month, &products),
            year: shape_sealed_window(product_windows.year, &products),
            two_year: shape_sealed_window(product_windows.two_year, &products),
            three_year: shape_sealed_window(product_windows.three_year, &products),
            all_time: shape_sealed_window(product_windows.all_time, &products),
        },
    })
}

/// Calendar baselines measured back from one holding kind's own latest snapshot (shared with
/// [`super::value_change`], which anchors its fixed windows to the same targets).
pub(super) struct WindowTargets {
    pub(super) day: String,
    /// The 1D fallback's baseline, not a window of its own. The previous available snapshot
    /// is by definition at or before `day`, and on a daily feed it *is* `day` — so the retry
    /// then measures `day` against `previous_day(day)`, which is exactly this target. Loading
    /// it with the other anchors keeps that retry free of a second pass over the price index.
    prev_day: String,
    pub(super) week: String,
    pub(super) month: String,
    pub(super) year: String,
    pub(super) two_year: String,
    pub(super) three_year: String,
}

impl WindowTargets {
    pub(super) fn from_latest(latest: &str) -> Result<Self, AppError> {
        let latest_date = NaiveDate::parse_from_str(latest, "%Y-%m-%d").map_err(|e| {
            AppError::Internal(format!("unparseable snapshot date {latest:?}: {e}"))
        })?;
        let back = |window: MoverWindowSel| {
            // Every fixed window has a lookback; only `AllTime` lacks one, and it isn't
            // asked for here.
            let days = window.lookback_days().unwrap_or_default();
            format_date(latest_date - Duration::days(days))
        };
        Ok(Self {
            day: back(MoverWindowSel::Day),
            prev_day: format_date(latest_date - Duration::days(2)),
            week: back(MoverWindowSel::Week),
            month: back(MoverWindowSel::Month),
            year: back(MoverWindowSel::Year),
            two_year: back(MoverWindowSel::TwoYear),
            three_year: back(MoverWindowSel::ThreeYear),
        })
    }
}

/// The previous available snapshot date represented in the compact anchor rows. The 1D
/// anchor query already includes every item's latest row at or before `on_or_before`, so the
/// maximum of those dates is the holding kind's previous capture without another lookup.
///
/// The anchors reaching further back can't raise that maximum: each holds the newest row at or
/// before a target older than `on_or_before`, so it lands on a row the 1D anchor was free to
/// pick and didn't — never past it. `prev_day` included, which is why carrying it costs this
/// answer nothing.
fn previous_available_date(
    prices: &HashMap<i32, Vec<PriceCell>>,
    on_or_before: &str,
) -> Option<String> {
    prices
        .values()
        .flat_map(|cells| cells.iter())
        .map(|cell| cell.date.as_str())
        .filter(|date| *date <= on_or_before)
        .max()
        .map(str::to_string)
}

fn previous_day(date: &str) -> Result<String, AppError> {
    Ok(WindowTargets::from_latest(date)?.day)
}

/// Whether a window found no `$` movers — the 1D fallback's trigger. The `%` lists need no
/// check of their own: they are a subset of the `$` movers' holdings.
fn raw_window_empty(window: &RawWindow) -> bool {
    window.gainers.is_empty() && window.losers.is_empty()
}

/// One fallback-baseline snapshot per item, shaped by the same compact point-seek used by
/// the main all-window query (and split the same way). Only a capture gap needs this — a daily
/// feed's fallback baseline is the `prev_day` anchor, which the main query already carries.
/// `snapshot` is `None` for a held item with no captured row at or before the fallback target.
#[derive(FromQueryResult)]
struct FallbackSnapshot {
    item_id: i32,
    snapshot: Option<String>,
}

async fn append_card_baselines(
    state: &AppState,
    game: &str,
    user_id: i32,
    holdings: &[HoldingRow],
    target: &str,
    prices: &mut HashMap<i32, Vec<PriceCell>>,
) -> Result<(), AppError> {
    let seek = SnapshotSeek::new(
        CardPriceHistory,
        card_price_history::Column::Game,
        card_price_history::Column::CardId,
        card_price_history::Column::AsOfDate,
        card_price_history::Column::PriceUsd,
        card_price_history::Column::PriceUsdFoil,
        (collection_item::Entity, collection_item::Column::CardId),
        game,
    );
    let query = CollectionItem::find()
        .select_only()
        .column_as(collection_item::Column::CardId, "item_id")
        .expr_as(seek.at_or_before(target), "snapshot")
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game));
    let rows: Vec<FallbackSnapshot> = state
        .anchor_seeks
        .fetch(
            &state.db,
            AnchorRead::Movers,
            query,
            collection_item::Column::CardId,
            holdings,
        )
        .await?;
    append_fallback_snapshots(rows, prices)?;
    Ok(())
}

async fn append_product_baselines(
    state: &AppState,
    game: &str,
    user_id: i32,
    holdings: &[HoldingRow],
    target: &str,
    prices: &mut HashMap<i32, Vec<PriceCell>>,
) -> Result<(), AppError> {
    let seek = SnapshotSeek::new(
        ProductPriceHistory,
        product_price_history::Column::Game,
        product_price_history::Column::ProductId,
        product_price_history::Column::AsOfDate,
        product_price_history::Column::PriceUsd,
        product_price_history::Column::PriceUsdFoil,
        (
            collection_product_item::Entity,
            collection_product_item::Column::ProductId,
        ),
        game,
    );
    let query = CollectionProductItem::find()
        .select_only()
        .column_as(collection_product_item::Column::ProductId, "item_id")
        .expr_as(seek.at_or_before(target), "snapshot")
        .filter(collection_product_item::Column::UserId.eq(user_id))
        .filter(collection_product_item::Column::Game.eq(game));
    let rows: Vec<FallbackSnapshot> = state
        .anchor_seeks
        .fetch(
            &state.db,
            AnchorRead::Movers,
            query,
            collection_product_item::Column::ProductId,
            holdings,
        )
        .await?;
    append_fallback_snapshots(rows, prices)?;
    Ok(())
}

fn append_fallback_snapshots(
    rows: Vec<FallbackSnapshot>,
    prices: &mut HashMap<i32, Vec<PriceCell>>,
) -> Result<(), AppError> {
    for row in rows {
        let Some(snapshot) = row.snapshot else {
            continue;
        };
        let (date, usd, foil) = decode_snapshot(&snapshot)?;
        let cells = prices.entry(row.item_id).or_default();
        cells.push(PriceCell {
            date,
            usd_cents: price_cents(usd.as_deref()),
            foil_cents: price_cents(foil.as_deref()),
        });
        cells.sort_unstable_by(|a, b| a.date.cmp(&b.date));
        cells.dedup_by(|a, b| a.date == b.date);
    }
    Ok(())
}

/// One window's raw ranked lists, before catalog payload shaping: the `$` lists and the `%`
/// lists (above the requested baseline floor).
#[derive(Default)]
struct RawWindow {
    gainers: Vec<RawMover>,
    losers: Vec<RawMover>,
    pct_gainers: Vec<RawMover>,
    pct_losers: Vec<RawMover>,
}

impl RawWindow {
    /// Every mover any of the four lists names (an item can appear in several).
    fn movers(&self) -> impl Iterator<Item = &RawMover> {
        self.gainers
            .iter()
            .chain(&self.losers)
            .chain(&self.pct_gainers)
            .chain(&self.pct_losers)
    }
}

/// Raw ranked lists for every supported window, before catalog payload shaping.
#[derive(Default)]
struct RawMoverSeries {
    day: RawWindow,
    week: RawWindow,
    month: RawWindow,
    year: RawWindow,
    two_year: RawWindow,
    three_year: RawWindow,
    all_time: RawWindow,
}

impl RawMoverSeries {
    /// `floor` is the `%` lists' baseline floor in cents.
    fn rank(
        holdings: &[HoldingRow],
        prices: &HashMap<i32, Vec<PriceCell>>,
        latest: Option<&str>,
        targets: Option<&WindowTargets>,
        top_n: usize,
        floor: i128,
        window: Option<MoverWindowSel>,
    ) -> Self {
        let mut series = Self::default();
        let (Some(latest), Some(targets)) = (latest, targets) else {
            return series;
        };
        // `None` ranks every window; a specific window ranks only its own list, leaving the
        // rest empty — their anchors were selected as NULL, so they'd rank empty anyway, and
        // this also skips the all-time scan whenever it wasn't asked for.
        let all = window.is_none();
        let want = |w: MoverWindowSel| all || window == Some(w);
        if want(MoverWindowSel::Day) {
            series.day = window_movers(holdings, prices, latest, &targets.day, top_n, floor);
        }
        if want(MoverWindowSel::Week) {
            series.week = window_movers(holdings, prices, latest, &targets.week, top_n, floor);
        }
        if want(MoverWindowSel::Month) {
            series.month = window_movers(holdings, prices, latest, &targets.month, top_n, floor);
        }
        if want(MoverWindowSel::Year) {
            series.year = window_movers(holdings, prices, latest, &targets.year, top_n, floor);
        }
        if want(MoverWindowSel::TwoYear) {
            series.two_year =
                window_movers(holdings, prices, latest, &targets.two_year, top_n, floor);
        }
        if want(MoverWindowSel::ThreeYear) {
            series.three_year =
                window_movers(holdings, prices, latest, &targets.three_year, top_n, floor);
        }
        if want(MoverWindowSel::AllTime) {
            series.all_time = all_time_movers(holdings, prices, latest, top_n, floor);
        }
        series
    }

    fn lists(&self) -> [&RawWindow; 7] {
        [
            &self.day,
            &self.week,
            &self.month,
            &self.year,
            &self.two_year,
            &self.three_year,
            &self.all_time,
        ]
    }
}

/// The exact history snapshots needed to rank one card across every response window, plus the
/// `prev_day` row the 1D fallback needs. Fixed baselines use the most recent row on/before
/// their target; `first_*` can differ because a finish may start receiving prices later than
/// its sibling. Each snapshot is encoded as `YYYY-MM-DD|regular|foil` by the point-seek
/// builders below (one correlated `LIMIT 1` sub-select per anchor).
///
/// Every carry-forward anchor — `day` through `three_year` — is the newest row with
/// `row.date <= target` over *all* of the item's rows, so none can hold a date past its own
/// target, and none can be `Some` while an anchor with a later target is `None`.
/// (`first_usd`/`first_foil` sit outside that rule: they are the earliest *priced* row for
/// their finish, not a carry-forward.) The ordering is why the anchors don't interfere with
/// each other: a cell any one of them contributes is a real row that some other anchor either
/// already selected or deliberately reached past, never one that displaces another's
/// carry-forward.
///
/// `latest` is `Option` because this query is driven from the holdings table: a held card with
/// no captured history at all produces a row of all-NULL sub-selects (`latest` included), which
/// the caller skips — reproducing the old grouped query's silent omission of such a card.
#[derive(FromQueryResult)]
struct PriceAnchorSnapshots {
    item_id: i32,
    latest: Option<String>,
    day: Option<String>,
    prev_day: Option<String>,
    week: Option<String>,
    month: Option<String>,
    year: Option<String>,
    two_year: Option<String>,
    three_year: Option<String>,
    first_usd: Option<String>,
    first_foil: Option<String>,
}

impl PriceAnchorSnapshots {
    /// Decode the anchor cells back to the compact row shape consumed by the existing ranker.
    /// Repeated dates are harmless: the sort below keeps them adjacent, and every encoding for
    /// a given card/date contains the same source-row prices.
    fn into_price_rows(
        self,
    ) -> Result<Vec<(i32, String, Option<String>, Option<String>)>, AppError> {
        let snapshots = [
            self.latest,
            self.day,
            self.prev_day,
            self.week,
            self.month,
            self.year,
            self.two_year,
            self.three_year,
            self.first_usd,
            self.first_foil,
        ];
        let mut rows = Vec::with_capacity(snapshots.len());
        for snapshot in snapshots.into_iter().flatten() {
            let (date, usd, foil) = decode_snapshot(&snapshot)?;
            rows.push((self.item_id, date, usd, foil));
        }
        rows.sort_unstable_by(|a, b| a.1.cmp(&b.1));
        rows.dedup();
        Ok(rows)
    }
}

/// One item's snapshot for a day: the date and its regular/foil price already in integer
/// cents (`None` = unpriced that day, so it contributes nothing).
struct PriceCell {
    date: String,
    usd_cents: Option<i128>,
    foil_cents: Option<i128>,
}

/// A ranked movement before it is dressed with the card/product payload: the counts held (for
/// context), which finish is represented, and that finish's single-copy prices/change over the
/// window, all in integer cents.
struct RawMover {
    item_id: i32,
    quantity: i32,
    foil_quantity: i32,
    foil: bool,
    price_now_cents: i128,
    price_prev_cents: i128,
    change_cents: i128,
    change_pct: Option<f64>,
}

/// Encode one history row as `YYYY-MM-DD|regular|foil`. ISO dates sort chronologically, so
/// ordering by this string and taking one row selects the whole price row for the chosen date.
/// `||` and `COALESCE` have identical text semantics on the supported SQLite and Postgres
/// backends; the query remains entirely parameterized through SeaQuery expressions.
pub(super) fn encoded_snapshot<D, U, F>(date_column: D, usd_column: U, foil_column: F) -> SimpleExpr
where
    D: IntoColumnRef,
    U: IntoColumnRef,
    F: IntoColumnRef,
{
    let concat = BinOper::Custom("||");
    Expr::col(date_column)
        .binary(concat, Expr::val("|"))
        .binary(
            concat,
            Func::coalesce([Expr::col(usd_column).into(), Expr::val("").into()]),
        )
        .binary(concat, Expr::val("|"))
        .binary(
            concat,
            Func::coalesce([Expr::col(foil_column).into(), Expr::val("").into()]),
        )
}

/// A literal SQL `NULL` in a snapshot column position — the placeholder a windowed request
/// selects for the anchors it doesn't need, so those sub-selects are never evaluated. It reads
/// back as `None` into [`PriceAnchorSnapshots`], indistinguishable from a held item that has no
/// such row, and both the ranker and the fallback then skip it.
pub(super) fn null_snapshot() -> SimpleExpr {
    SimpleExpr::Keyword(Keyword::Null)
}

/// A correlated point-seek builder over one price-history table (`card_price_history` or
/// `product_price_history`). Each method renders a scalar sub-select that returns a single
/// [`encoded_snapshot`] string for one held item at one anchor.
///
/// Each seek is `game = ? AND <id> = <outer>.<id>` — a straight descent to that item's
/// contiguous run of history — bounded by an anchor predicate and closed by
/// `ORDER BY as_of_date {DESC|ASC} LIMIT 1`, returning the row at the wanted end. Card seeks
/// ride `m…031`, the covering index on `card_price_history` (its price columns are the
/// `INCLUDE` payload on Postgres, so the read is index-only); product seeks ride `m…020`'s
/// unique `idx_product_price_history_game_product_date (game, product_id, as_of_date)`, which
/// is not covering, so each returned `LIMIT 1` row costs one heap fetch. The date-bounded
/// anchors ([`Self::latest`], [`Self::at_or_before`], [`Self::before`]) stop at the first
/// matching row — never a scan of the item's whole history, and robust to the churned Postgres
/// visibility map the daily capture leaves behind. [`Self::first_priced`] is the exception:
/// its `IS NOT NULL` predicate is an index *filter* on a non-key column, so for a finish that
/// is never priced it walks that one item's run in index order before returning NULL (and may
/// pay heap-visibility fetches on a freshly churned map) — still per-item and index-ordered,
/// but not a true point seek. The subquery is correlated to the *outer* holdings row
/// (`outer_id`, e.g. `collection_items.card_id`); the inner and outer table names differ, so
/// the qualified outer column disambiguates the join with no aliasing. `game` and the target
/// dates ride as bound values, never string-interpolated.
pub(super) struct SnapshotSeek {
    from: TableRef,
    game_col: ColumnRef,
    id_col: ColumnRef,
    date_col: ColumnRef,
    usd_col: ColumnRef,
    foil_col: ColumnRef,
    outer_id: ColumnRef,
    game: String,
}

impl SnapshotSeek {
    /// Bind the price-history table's columns and the outer holdings correlation column.
    /// `id_col` is the inner join column (`card_price_history.card_id`); `outer_id` is the
    /// qualified outer column (`(CollectionItem, card_id)`) — pass it as an `(Entity, Column)`
    /// tuple so it renders table-qualified and reaches the enclosing query's row.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new<T, G, I, D, U, F, O>(
        from: T,
        game_col: G,
        id_col: I,
        date_col: D,
        usd_col: U,
        foil_col: F,
        outer_id: O,
        game: &str,
    ) -> Self
    where
        T: IntoTableRef,
        G: IntoColumnRef,
        I: IntoColumnRef,
        D: IntoColumnRef,
        U: IntoColumnRef,
        F: IntoColumnRef,
        O: IntoColumnRef,
    {
        Self {
            from: from.into_table_ref(),
            game_col: game_col.into_column_ref(),
            id_col: id_col.into_column_ref(),
            date_col: date_col.into_column_ref(),
            usd_col: usd_col.into_column_ref(),
            foil_col: foil_col.into_column_ref(),
            outer_id: outer_id.into_column_ref(),
            game: game.to_string(),
        }
    }

    /// The shared skeleton: `SELECT <encoded snapshot> FROM <history> WHERE game = ? AND
    /// <id> = <outer>.<id> LIMIT 1`. Callers add the anchor predicate and the `ORDER BY`.
    fn base(&self) -> SelectStatement {
        let mut sub = Query::select();
        sub.expr(encoded_snapshot(
            self.date_col.clone(),
            self.usd_col.clone(),
            self.foil_col.clone(),
        ))
        .from(self.from.clone())
        .and_where(Expr::col(self.game_col.clone()).eq(self.game.as_str()))
        .and_where(Expr::col(self.id_col.clone()).eq(Expr::col(self.outer_id.clone())))
        .limit(1);
        sub
    }

    /// Wrap a finished `LIMIT 1` select as a scalar sub-expression for `expr_as`.
    fn scalar(sub: SelectStatement) -> SimpleExpr {
        SimpleExpr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(sub)))
    }

    /// The item's most recent captured snapshot (newest row).
    pub(super) fn latest(&self) -> SimpleExpr {
        let mut sub = self.base();
        sub.order_by(self.date_col.clone(), Order::Desc);
        Self::scalar(sub)
    }

    /// The item's most recent snapshot at or before a fixed target (carry-forward baseline).
    pub(super) fn at_or_before(&self, target: &str) -> SimpleExpr {
        let mut sub = self.base();
        sub.and_where(Expr::col(self.date_col.clone()).lte(target))
            .order_by(self.date_col.clone(), Order::Desc);
        Self::scalar(sub)
    }

    /// The item's most recent snapshot strictly before `cutoff` — the value-history seed
    /// anchor (note the strict `<`, distinct from [`Self::at_or_before`]'s `<=`).
    pub(super) fn before(&self, cutoff: &str) -> SimpleExpr {
        let mut sub = self.base();
        sub.and_where(Expr::col(self.date_col.clone()).lt(cutoff))
            .order_by(self.date_col.clone(), Order::Desc);
        Self::scalar(sub)
    }

    /// The item's earliest snapshot on which `price_col` is non-null.
    pub(super) fn first_priced<P>(&self, price_col: P) -> SimpleExpr
    where
        P: IntoColumnRef,
    {
        let mut sub = self.base();
        sub.and_where(Expr::col(price_col).is_not_null())
            .order_by(self.date_col.clone(), Order::Asc);
        Self::scalar(sub)
    }

    /// [`Self::at_or_before`] when `needed`, else a NULL placeholder — the anchor is skipped, so
    /// a windowed request never evaluates the sub-selects for windows it didn't ask for.
    fn at_or_before_opt(&self, target: &str, needed: bool) -> SimpleExpr {
        if needed {
            self.at_or_before(target)
        } else {
            null_snapshot()
        }
    }

    /// [`Self::first_priced`] when `needed`, else a NULL placeholder — so anything but an
    /// all-time request never pays the `first_priced` index walk (the honest non-point-seek
    /// anchor).
    fn first_priced_opt<P>(&self, price_col: P, needed: bool) -> SimpleExpr
    where
        P: IntoColumnRef,
    {
        if needed {
            self.first_priced(price_col)
        } else {
            null_snapshot()
        }
    }
}

/// Decode a compact aggregate snapshot. Stored prices are decimal strings, so `|` cannot
/// occur in a valid value; a malformed encoding indicates an internal data/query invariant
/// failure rather than bad client input.
pub(super) fn decode_snapshot(
    encoded: &str,
) -> Result<(String, Option<String>, Option<String>), AppError> {
    let mut parts = encoded.split('|');
    let (Some(date), Some(usd), Some(foil), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(AppError::Internal(format!(
            "malformed price snapshot aggregate {encoded:?}"
        )));
    };
    Ok((
        date.to_string(),
        (!usd.is_empty()).then(|| usd.to_string()),
        (!foil.is_empty()).then(|| foil.to_string()),
    ))
}

/// Rank the holdings by their **single-copy** price change between `target` (the window
/// baseline) and `latest` (the reference date) — gainers sorted by change descending, losers
/// by change ascending (most negative first), each capped at `top_n` — plus the `%` lists
/// above the baseline floor `floor` (cents).
///
/// Per holding, each **owned** finish (regular when `quantity > 0`, foil when
/// `foil_quantity > 0`) is a candidate **only** when both anchors have a snapshot and that
/// finish is priced at both — so an unpriced-at-one-anchor finish never fabricates a delta.
/// The card is represented by the candidate finish whose price moved the most in absolute
/// terms (a tie prefers regular, so the canonical printing wins over its foil), and it is a
/// mover only when that price actually changed. The quantities never scale anything — they
/// only gate candidacy and ride along as context. Ties across cards break toward the higher
/// current price, then the lower card id, so the order is fully deterministic. The `%` lists
/// apply the same candidacy, then [`best_pct`]'s representative and [`pct_gainer_order`] /
/// [`pct_loser_order`].
fn window_movers(
    holdings: &[HoldingRow],
    prices: &HashMap<i32, Vec<PriceCell>>,
    latest: &str,
    target: &str,
    top_n: usize,
    floor: i128,
) -> RawWindow {
    rank_movers(holdings, prices, latest, Some(target), top_n, floor)
}

/// Rank movements across every captured price for each finish. Unlike a fixed window, an
/// all-time comparison has no shared calendar anchor: a card first printed last year should
/// still participate even when another owned card has ten years of history. Each finish
/// therefore uses its own earliest non-null captured price as the baseline (which is also the
/// baseline the `%` floor is judged on).
fn all_time_movers(
    holdings: &[HoldingRow],
    prices: &HashMap<i32, Vec<PriceCell>>,
    latest: &str,
    top_n: usize,
    floor: i128,
) -> RawWindow {
    rank_movers(holdings, prices, latest, None, top_n, floor)
}

/// One owned finish priced at both anchors: `(foil, price_now, price_prev)` in cents.
type Candidate = (bool, i128, i128);

/// Shared ranker for fixed-window (`target = Some(date)`) and all-time (`target = None`)
/// movement. Fixed windows take both baseline finish prices from the last snapshot at or
/// before `target`; all time finds the first non-null baseline independently per finish.
fn rank_movers(
    holdings: &[HoldingRow],
    prices: &HashMap<i32, Vec<PriceCell>>,
    latest: &str,
    target: Option<&str>,
    top_n: usize,
    floor: i128,
) -> RawWindow {
    let mut movers: Vec<RawMover> = Vec::new();
    let mut pct_movers: Vec<RawMover> = Vec::new();

    for holding in holdings {
        let Some(cells) = prices.get(&holding.item_id) else {
            continue;
        };
        // The most recent snapshot at the common `latest` anchor, carried forward across a
        // missing day for this card.
        let Some(now_cell) = priced_at(cells, latest) else {
            continue;
        };
        let (prev_usd, prev_foil) = if let Some(target) = target {
            let Some(prev_cell) = priced_at(cells, target) else {
                continue;
            };
            (prev_cell.usd_cents, prev_cell.foil_cents)
        } else {
            (
                cells.iter().find_map(|cell| cell.usd_cents),
                cells.iter().find_map(|cell| cell.foil_cents),
            )
        };

        // The owned, both-anchors-priced finishes, regular first (so a tie keeps it).
        let candidates: Vec<Candidate> = [
            (false, now_cell.usd_cents, prev_usd, holding.quantity),
            (true, now_cell.foil_cents, prev_foil, holding.foil_quantity),
        ]
        .into_iter()
        .filter(|&(_, _, _, qty)| qty > 0)
        .filter_map(|(foil, now, prev, _)| Some((foil, now?, prev?)))
        .collect();

        if let Some(best) = best_abs(&candidates) {
            movers.push(raw_mover(holding, best));
        }
        if let Some(best) = best_pct(&candidates, floor) {
            pct_movers.push(raw_mover(holding, best));
        }
    }

    // Both lists hold only non-zero changes, so `> 0` cleanly splits gainers from losers.
    let (gainers, losers): (Vec<RawMover>, Vec<RawMover>) =
        movers.into_iter().partition(|m| m.change_cents > 0);
    let (gainers, losers) = rank_partitioned(gainers, losers, top_n);
    let (mut pct_gainers, mut pct_losers): (Vec<RawMover>, Vec<RawMover>) =
        pct_movers.into_iter().partition(|m| m.change_cents > 0);
    pct_gainers.sort_by(pct_gainer_order);
    pct_gainers.truncate(top_n);
    pct_losers.sort_by(pct_loser_order);
    pct_losers.truncate(top_n);

    RawWindow {
        gainers,
        losers,
        pct_gainers,
        pct_losers,
    }
}

/// The `$` lists' representative: the candidate with the biggest absolute single-copy change.
/// Regular is evaluated first and only a strictly bigger move replaces it, so a tie keeps the
/// regular printing. `None` when no finish qualifies or it did not move.
fn best_abs(candidates: &[Candidate]) -> Option<Candidate> {
    let mut best: Option<Candidate> = None;
    for &(foil, now, prev) in candidates {
        if best.is_none_or(|(_, b_now, b_prev)| (now - prev).abs() > (b_now - b_prev).abs()) {
            best = Some((foil, now, prev));
        }
    }
    best.filter(|&(_, now, prev)| now != prev)
}

/// The `%` lists' representative — the market trends' rule (`trends::rank::best_pct`): among
/// the candidates whose **baseline** is at least `floor` (never a zero baseline), the one with
/// the biggest absolute percentage change, compared exactly by cross-multiplication (a tie
/// keeps regular). `None` when none qualifies or it did not move.
fn best_pct(candidates: &[Candidate], floor: i128) -> Option<Candidate> {
    let mut best: Option<Candidate> = None;
    for &(foil, now, prev) in candidates {
        if prev < floor.max(1) {
            continue;
        }
        let bigger = best.is_none_or(|(_, b_now, b_prev)| {
            (now - prev).abs().saturating_mul(b_prev) > (b_now - b_prev).abs().saturating_mul(prev)
        });
        if bigger {
            best = Some((foil, now, prev));
        }
    }
    best.filter(|&(_, now, prev)| now != prev)
}

/// A ranked movement from a holding and its represented finish.
fn raw_mover(holding: &HoldingRow, (foil, now, prev): Candidate) -> RawMover {
    let change_cents = now - prev;
    RawMover {
        item_id: holding.item_id,
        quantity: holding.quantity,
        foil_quantity: holding.foil_quantity,
        foil,
        price_now_cents: now,
        price_prev_cents: prev,
        change_cents,
        change_pct: (prev != 0).then(|| change_cents as f64 / prev as f64 * 100.0),
    }
}

/// `a.change / a.prev` vs `b.change / b.prev`, signed and exact (cross-multiplied; the `%`
/// lists only admit positive baselines).
fn cmp_pct(a: &RawMover, b: &RawMover) -> Ordering {
    a.change_cents
        .saturating_mul(b.price_prev_cents)
        .cmp(&b.change_cents.saturating_mul(a.price_prev_cents))
}

/// `%` gainers: biggest percent first, then the bigger cent gain, then the lower id (the
/// market trends' order).
fn pct_gainer_order(a: &RawMover, b: &RawMover) -> Ordering {
    cmp_pct(b, a)
        .then(b.change_cents.cmp(&a.change_cents))
        .then(a.item_id.cmp(&b.item_id))
}

/// `%` losers: biggest percent drop first, then the bigger cent loss, then the lower id.
fn pct_loser_order(a: &RawMover, b: &RawMover) -> Ordering {
    cmp_pct(a, b)
        .then(a.change_cents.cmp(&b.change_cents))
        .then(a.item_id.cmp(&b.item_id))
}

/// Order the `$` lists deterministically and apply the cap.
fn rank_partitioned(
    mut gainers: Vec<RawMover>,
    mut losers: Vec<RawMover>,
    top_n: usize,
) -> (Vec<RawMover>, Vec<RawMover>) {
    gainers.sort_by(|a, b| {
        b.change_cents
            .cmp(&a.change_cents)
            .then(b.price_now_cents.cmp(&a.price_now_cents))
            .then(a.item_id.cmp(&b.item_id))
    });
    gainers.truncate(top_n);

    losers.sort_by(|a, b| {
        a.change_cents
            .cmp(&b.change_cents)
            .then(b.price_now_cents.cmp(&a.price_now_cents))
            .then(a.item_id.cmp(&b.item_id))
    });
    losers.truncate(top_n);

    (gainers, losers)
}

/// The latest snapshot on or before `on_or_before` (cells are ascending by date, so scan
/// from the end). `None` when the card has no snapshot at or before that date — i.e. the
/// window's baseline predates the card's earliest captured price.
fn priced_at<'a>(cells: &'a [PriceCell], on_or_before: &str) -> Option<&'a PriceCell> {
    cells.iter().rev().find(|c| c.date.as_str() <= on_or_before)
}

/// Dress card movers with catalog payloads, dropping rows missing after a re-import.
fn shape_card_movers(
    raws: Vec<RawMover>,
    cards: &HashMap<i32, CardResponse>,
) -> Vec<CollectionMover> {
    raws.into_iter()
        .filter_map(|raw| {
            Some(CollectionMover {
                card: cards.get(&raw.item_id)?.clone(),
                quantity: raw.quantity,
                foil_quantity: raw.foil_quantity,
                foil: raw.foil,
                price_now: format_cents(raw.price_now_cents),
                price_prev: format_cents(raw.price_prev_cents),
                change_usd: format_signed_cents(raw.change_cents),
                change_pct: raw.change_pct,
            })
        })
        .collect()
}

fn shape_card_window(window: RawWindow, cards: &HashMap<i32, CardResponse>) -> CollectionMoverList {
    CollectionMoverList {
        gainers: shape_card_movers(window.gainers, cards),
        losers: shape_card_movers(window.losers, cards),
        pct_gainers: shape_card_movers(window.pct_gainers, cards),
        pct_losers: shape_card_movers(window.pct_losers, cards),
    }
}

/// Dress sealed movers with catalog payloads, keeping their wire shape separate from cards.
fn shape_sealed_movers(
    raws: Vec<RawMover>,
    products: &HashMap<i32, ProductResponse>,
) -> Vec<CollectionSealedMover> {
    raws.into_iter()
        .filter_map(|raw| {
            Some(CollectionSealedMover {
                product: products.get(&raw.item_id)?.clone(),
                quantity: raw.quantity,
                foil_quantity: raw.foil_quantity,
                foil: raw.foil,
                price_now: format_cents(raw.price_now_cents),
                price_prev: format_cents(raw.price_prev_cents),
                change_usd: format_signed_cents(raw.change_cents),
                change_pct: raw.change_pct,
            })
        })
        .collect()
}

fn shape_sealed_window(
    window: RawWindow,
    products: &HashMap<i32, ProductResponse>,
) -> CollectionSealedMoverList {
    CollectionSealedMoverList {
        gainers: shape_sealed_movers(window.gainers, products),
        losers: shape_sealed_movers(window.losers, products),
        pct_gainers: shape_sealed_movers(window.pct_gainers, products),
        pct_losers: shape_sealed_movers(window.pct_losers, products),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default `%` floor ($1) in cents.
    const FLOOR: i128 = 100;

    fn cell(date: &str, usd: Option<&str>, foil: Option<&str>) -> PriceCell {
        PriceCell {
            date: date.to_string(),
            usd_cents: price_cents(usd),
            foil_cents: price_cents(foil),
        }
    }

    fn holding(item_id: i32, quantity: i32, foil_quantity: i32) -> HoldingRow {
        HoldingRow {
            item_id,
            quantity,
            foil_quantity,
        }
    }

    fn ids(movers: &[RawMover]) -> Vec<i32> {
        movers.iter().map(|m| m.item_id).collect()
    }

    fn changes(movers: &[RawMover]) -> Vec<i128> {
        movers.iter().map(|m| m.change_cents).collect()
    }

    #[test]
    fn compact_snapshot_decode_preserves_null_finishes() {
        assert_eq!(
            decode_snapshot("2024-01-02|12.34|").unwrap(),
            ("2024-01-02".to_string(), Some("12.34".to_string()), None)
        );
        assert_eq!(
            decode_snapshot("2024-01-02||56.78").unwrap(),
            ("2024-01-02".to_string(), None, Some("56.78".to_string()))
        );
        assert!(decode_snapshot("2024-01-02|12.34").is_err());
    }

    #[test]
    fn prev_day_anchor_is_the_daily_feeds_fallback_baseline() {
        // The identity the fallback's zero-query path rests on: when the previous available
        // snapshot is `day` (any feed capturing daily), the retry measures it against
        // `previous_day(day)` — which must be exactly the `prev_day` anchor already loaded.
        // Crossing a leap day also pins that these are calendar steps, not string math.
        let targets = WindowTargets::from_latest("2024-03-01").unwrap();
        assert_eq!(targets.day, "2024-02-29");
        assert_eq!(targets.prev_day, "2024-02-28");
        assert_eq!(previous_day(&targets.day).unwrap(), targets.prev_day);
    }

    fn card_seek() -> SnapshotSeek {
        SnapshotSeek::new(
            card_price_history::Entity,
            card_price_history::Column::Game,
            card_price_history::Column::CardId,
            card_price_history::Column::AsOfDate,
            card_price_history::Column::PriceUsd,
            card_price_history::Column::PriceUsdFoil,
            (collection_item::Entity, collection_item::Column::CardId),
            "mtg",
        )
    }

    #[test]
    fn point_seek_anchors_render_for_both_databases() {
        use sea_orm::sea_query::{PostgresQueryBuilder, Query, SqliteQueryBuilder};

        let seek = card_seek();
        // `latest` (newest), `at_or_before` (`<=` carry-forward), and `first_priced` (earliest
        // priced, ascending) — the three shapes the movers anchors use.
        let query = Query::select()
            .expr(seek.latest())
            .expr(seek.at_or_before("2024-01-02"))
            .expr(seek.first_priced(card_price_history::Column::PriceUsd))
            .to_owned();
        for sql in [
            query.to_string(SqliteQueryBuilder),
            query.to_string(PostgresQueryBuilder),
        ] {
            // A correlated `LIMIT 1` point-seek, not a grouped aggregate.
            assert!(sql.contains("LIMIT 1"), "{sql}");
            assert!(!sql.contains("MAX("), "{sql}");
            assert!(!sql.contains("GROUP BY"), "{sql}");
            // The encoded snapshot is still concatenated with COALESCE'd finishes.
            assert!(sql.contains(" || "), "{sql}");
            assert!(sql.contains("COALESCE("), "{sql}");
            // Correlated to the outer holdings row (qualified, so it reaches the enclosing
            // query); the carry-forward `<=` predicate; both order directions.
            assert!(sql.contains(r#""collection_items"."card_id""#), "{sql}");
            assert!(sql.contains("<="), "{sql}");
            assert!(sql.contains("ORDER BY"), "{sql}");
            assert!(sql.contains("DESC"), "{sql}");
            assert!(sql.contains("ASC"), "{sql}");
        }

        // The value-history seed uses a **strict** `<` before the cutoff — pinned distinct
        // from the `<=` carry-forward on both dialects.
        let before = Query::select().expr(seek.before("2024-01-02")).to_owned();
        for sql in [
            before.to_string(SqliteQueryBuilder),
            before.to_string(PostgresQueryBuilder),
        ] {
            assert!(sql.contains("LIMIT 1"), "{sql}");
            assert!(sql.contains('<'), "{sql}");
            assert!(!sql.contains("<="), "{sql}");
        }

        // Placeholders stay bound: the game and target date ride as parameters, never
        // string-interpolated. SQLite renders `?`, Postgres `$N`.
        let (sqlite_sql, sqlite_vals) = Query::select()
            .expr(seek.at_or_before("2024-01-02"))
            .to_owned()
            .build(SqliteQueryBuilder);
        assert!(sqlite_sql.contains("<= ?"), "{sqlite_sql}");
        assert!(!sqlite_sql.contains("2024-01-02"), "{sqlite_sql}");
        assert!(!sqlite_vals.0.is_empty(), "bound values expected");

        let (pg_sql, pg_vals) = Query::select()
            .expr(seek.at_or_before("2024-01-02"))
            .to_owned()
            .build(PostgresQueryBuilder);
        assert!(pg_sql.contains("<= $"), "{pg_sql}");
        assert!(!pg_sql.contains("2024-01-02"), "{pg_sql}");
        assert!(!pg_vals.0.is_empty(), "bound values expected");
    }

    #[test]
    fn gainers_desc_losers_asc_partitioned_by_sign() {
        // A single 1d window (latest 01-10, baseline 01-09). Each card holds one regular
        // copy; only the price differs, so the value change is the price change.
        let holdings = vec![
            holding(1, 1, 0),
            holding(2, 1, 0),
            holding(3, 1, 0),
            holding(4, 1, 0),
        ];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-09", Some("10.00"), None),
                cell("2024-01-10", Some("15.00"), None),
            ],
        );
        prices.insert(
            2,
            vec![
                cell("2024-01-09", Some("10.00"), None),
                cell("2024-01-10", Some("12.00"), None),
            ],
        );
        prices.insert(
            3,
            vec![
                cell("2024-01-09", Some("10.00"), None),
                cell("2024-01-10", Some("7.00"), None),
            ],
        );
        prices.insert(
            4,
            vec![
                cell("2024-01-09", Some("10.00"), None),
                cell("2024-01-10", Some("4.00"), None),
            ],
        );

        let RawWindow {
            gainers, losers, ..
        } = window_movers(&holdings, &prices, "2024-01-10", "2024-01-09", TOP_N, FLOOR);
        // Gainers, biggest first: card 1 (+$5), card 2 (+$2).
        assert_eq!(ids(&gainers), vec![1, 2]);
        assert_eq!(changes(&gainers), vec![500, 200]);
        // Losers, most negative first: card 4 (-$6), card 3 (-$3).
        assert_eq!(ids(&losers), vec![4, 3]);
        assert_eq!(changes(&losers), vec![-600, -300]);
    }

    #[test]
    fn card_without_a_baseline_snapshot_is_excluded() {
        // Both of the card's snapshots are *after* the baseline (01-03), so it has no
        // price at the window's start -> no honest delta -> excluded.
        let holdings = vec![holding(1, 1, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-05", Some("5.00"), None),
                cell("2024-01-10", Some("9.00"), None),
            ],
        );

        let RawWindow {
            gainers, losers, ..
        } = window_movers(&holdings, &prices, "2024-01-10", "2024-01-03", TOP_N, FLOOR);
        assert!(gainers.is_empty());
        assert!(losers.is_empty());
    }

    #[test]
    fn finish_unpriced_at_one_anchor_is_excluded() {
        // The regular finish is unpriced at the baseline but priced now: no delta can be
        // formed, so the card contributes nothing (and, foil-less, drops out entirely).
        let holdings = vec![holding(1, 1, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", None, None),
                cell("2024-01-02", Some("10.00"), None),
            ],
        );

        let RawWindow {
            gainers, losers, ..
        } = window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        assert!(gainers.is_empty());
        assert!(losers.is_empty());
    }

    #[test]
    fn mixed_finish_holding_reports_its_biggest_single_copy_move() {
        // Card 1: 2 regular + 3 foil. Regular moved $1->$2 (+$1/copy), foil $2->$5
        // (+$3/copy): the foil is the bigger single-copy move, so it represents the card —
        // and none of the numbers are multiplied by the counts held.
        // Card 2: foil-only, 2 copies, $3->$4 -> a +$1 foil movement (not +$2).
        let holdings = vec![holding(1, 2, 3), holding(2, 0, 2)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("1.00"), Some("2.00")),
                cell("2024-01-02", Some("2.00"), Some("5.00")),
            ],
        );
        prices.insert(
            2,
            vec![
                cell("2024-01-01", None, Some("3.00")),
                cell("2024-01-02", None, Some("4.00")),
            ],
        );

        let RawWindow {
            gainers, losers, ..
        } = window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        assert!(losers.is_empty());
        assert_eq!(ids(&gainers), vec![1, 2]);
        // Card 1 is represented by its foil: $2 -> $5, +$3 for one copy.
        assert!(gainers[0].foil);
        assert_eq!(gainers[0].price_now_cents, 500);
        assert_eq!(gainers[0].price_prev_cents, 200);
        assert_eq!(gainers[0].change_cents, 300);
        // Card 2 (foil-only): $3 -> $4, +$1 for one copy despite owning two.
        assert!(gainers[1].foil);
        assert_eq!(gainers[1].price_now_cents, 400);
        assert_eq!(gainers[1].price_prev_cents, 300);
        assert_eq!(gainers[1].change_cents, 100);
        // The counts still ride along as context, unscaled.
        assert_eq!(gainers[0].quantity, 2);
        assert_eq!(gainers[0].foil_quantity, 3);
    }

    #[test]
    fn quantity_never_multiplies_the_movement_or_the_ranking() {
        // Card 1: four copies of a +$0.50 mover. Card 2: one copy of a +$1.00 mover. The
        // old holding-value ranking put card 1 first (4 × $0.50 = +$2.00 > +$1.00); the
        // per-copy ranking puts card 2 first, and card 1's movement reads +$0.50, not +$2.
        let holdings = vec![holding(1, 4, 0), holding(2, 1, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("10.00"), None),
                cell("2024-01-02", Some("10.50"), None),
            ],
        );
        prices.insert(
            2,
            vec![
                cell("2024-01-01", Some("10.00"), None),
                cell("2024-01-02", Some("11.00"), None),
            ],
        );

        let RawWindow {
            gainers, losers, ..
        } = window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        assert!(losers.is_empty());
        assert_eq!(ids(&gainers), vec![2, 1]);
        assert_eq!(changes(&gainers), vec![100, 50]);
        assert_eq!(gainers[1].price_now_cents, 1050);
        assert_eq!(gainers[1].quantity, 4);
        assert!(!gainers[1].foil);
    }

    #[test]
    fn equal_finish_moves_prefer_the_regular_printing() {
        // Both owned finishes moved by the same +$1: the regular printing represents the
        // card (its price is the one a player recognises), not the foil.
        let holdings = vec![holding(1, 1, 1)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("4.00"), Some("9.00")),
                cell("2024-01-02", Some("5.00"), Some("10.00")),
            ],
        );

        let RawWindow { gainers, .. } =
            window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        assert_eq!(ids(&gainers), vec![1]);
        assert!(!gainers[0].foil);
        assert_eq!(gainers[0].price_now_cents, 500);
        assert_eq!(gainers[0].change_cents, 100);
    }

    #[test]
    fn offsetting_finishes_no_longer_cancel_out() {
        // Regular +$5 while the foil fell -$5: under the old summed holding value (one of
        // each) the card netted to zero and vanished; per-copy it is represented by the
        // regular's +$5 (the tie on |change| prefers regular).
        let holdings = vec![holding(1, 1, 1)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("10.00"), Some("20.00")),
                cell("2024-01-02", Some("15.00"), Some("15.00")),
            ],
        );

        let RawWindow {
            gainers, losers, ..
        } = window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        assert!(losers.is_empty());
        assert_eq!(ids(&gainers), vec![1]);
        assert!(!gainers[0].foil);
        assert_eq!(gainers[0].change_cents, 500);
    }

    #[test]
    fn an_unowned_finish_never_represents_the_holding() {
        // Foil-only holding (0 regular, 2 foil) where BOTH finishes are priced at both
        // anchors and the *regular* moved more: +$8.00 vs the foil's +$1.00. The regular is
        // not owned, so it is not the user's news — the foil must represent the card. This
        // pins the `qty > 0` candidacy gate, which per-copy semantics made load-bearing: it
        // now decides which price and which `foil` flag are published, not a zero-weighted
        // addend.
        let holdings = vec![holding(1, 0, 2)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("10.00"), Some("20.00")),
                cell("2024-01-02", Some("18.00"), Some("21.00")),
            ],
        );

        let RawWindow { gainers, .. } =
            window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        assert_eq!(ids(&gainers), vec![1]);
        assert!(gainers[0].foil, "an unowned regular must not represent it");
        assert_eq!(gainers[0].price_prev_cents, 2000);
        assert_eq!(gainers[0].price_now_cents, 2100);
        assert_eq!(gainers[0].change_cents, 100);
    }

    #[test]
    fn an_unowned_foil_never_represents_the_holding() {
        // The mirror: regular-only holding whose foil moved more.
        let holdings = vec![holding(1, 3, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("10.00"), Some("20.00")),
                cell("2024-01-02", Some("11.00"), Some("30.00")),
            ],
        );

        let RawWindow { gainers, .. } =
            window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        assert_eq!(ids(&gainers), vec![1]);
        assert!(!gainers[0].foil, "an unowned foil must not represent it");
        assert_eq!(gainers[0].change_cents, 100);
    }

    #[test]
    fn zero_change_card_is_excluded() {
        let holdings = vec![holding(1, 1, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("5.00"), None),
                cell("2024-01-02", Some("5.00"), None),
            ],
        );

        let RawWindow {
            gainers, losers, ..
        } = window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        assert!(gainers.is_empty());
        assert!(losers.is_empty());
    }

    #[test]
    fn top_n_cap_keeps_the_biggest() {
        // Seven gainers of increasing magnitude; only the five biggest survive the cap.
        let holdings: Vec<HoldingRow> = (1..=7).map(|k| holding(k, 1, 0)).collect();
        let mut prices = HashMap::new();
        for k in 1..=7 {
            let now = format!("{}.00", 1 + k); // card k gains exactly $k.
            prices.insert(
                k,
                vec![
                    cell("2024-01-01", Some("1.00"), None),
                    cell("2024-01-02", Some(&now), None),
                ],
            );
        }

        let RawWindow { gainers, .. } =
            window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        assert_eq!(gainers.len(), 5);
        // The five biggest, descending: cards 7,6,5,4,3.
        assert_eq!(ids(&gainers), vec![7, 6, 5, 4, 3]);
        assert_eq!(changes(&gainers), vec![700, 600, 500, 400, 300]);
    }

    #[test]
    fn change_pct_carries_sign_and_is_none_when_baseline_is_zero() {
        // Card 1: $10 -> $15, +50%. Card 2: $10 -> $5, -50%. Card 3: $0 -> $3, baseline
        // value 0 so the percentage is undefined (None) even though the card moved.
        let holdings = vec![holding(1, 1, 0), holding(2, 1, 0), holding(3, 1, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("10.00"), None),
                cell("2024-01-02", Some("15.00"), None),
            ],
        );
        prices.insert(
            2,
            vec![
                cell("2024-01-01", Some("10.00"), None),
                cell("2024-01-02", Some("5.00"), None),
            ],
        );
        prices.insert(
            3,
            vec![
                cell("2024-01-01", Some("0.00"), None),
                cell("2024-01-02", Some("3.00"), None),
            ],
        );

        let RawWindow {
            gainers, losers, ..
        } = window_movers(&holdings, &prices, "2024-01-02", "2024-01-01", TOP_N, FLOOR);
        // Gainers: card 1 (+50%) then card 3 (zero-baseline, None).
        assert_eq!(ids(&gainers), vec![1, 3]);
        assert_eq!(gainers[0].change_pct, Some(50.0));
        assert_eq!(gainers[1].price_prev_cents, 0);
        assert_eq!(gainers[1].change_pct, None);
        // Loser: card 2 at -50%.
        assert_eq!(ids(&losers), vec![2]);
        assert_eq!(losers[0].change_pct, Some(-50.0));
    }

    #[test]
    fn carry_forward_uses_the_latest_snapshot_before_the_baseline() {
        // No snapshot exactly on the baseline (01-06); the 01-05 price ($6) is carried
        // forward, and `latest` (01-10) reads the 01-10 price ($9): change = +$3.
        let holdings = vec![holding(1, 1, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("4.00"), None),
                cell("2024-01-05", Some("6.00"), None),
                cell("2024-01-10", Some("9.00"), None),
            ],
        );

        // priced_at picks the right cells directly.
        let cells = &prices[&1];
        assert_eq!(priced_at(cells, "2024-01-06").unwrap().usd_cents, Some(600));
        assert_eq!(priced_at(cells, "2024-01-10").unwrap().usd_cents, Some(900));

        let RawWindow {
            gainers, losers, ..
        } = window_movers(&holdings, &prices, "2024-01-10", "2024-01-06", TOP_N, FLOOR);
        assert!(losers.is_empty());
        assert_eq!(ids(&gainers), vec![1]);
        assert_eq!(gainers[0].change_cents, 300);
    }

    #[test]
    fn all_time_uses_each_finish_earliest_non_null_price() {
        // Regular history begins on 01-01 while foil starts on 01-02. All time compares
        // each finish to its own honest first price: regular $1->$4 (+$3) and foil $3->$5
        // (+$2) — the regular's move is bigger, so it represents the card.
        let holdings = vec![holding(1, 1, 1)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("1.00"), None),
                cell("2024-01-02", Some("2.00"), Some("3.00")),
                cell("2024-01-03", Some("4.00"), Some("5.00")),
            ],
        );

        let RawWindow {
            gainers, losers, ..
        } = all_time_movers(&holdings, &prices, "2024-01-03", TOP_N, FLOOR);
        assert!(losers.is_empty());
        assert_eq!(ids(&gainers), vec![1]);
        assert!(!gainers[0].foil);
        assert_eq!(gainers[0].price_prev_cents, 100);
        assert_eq!(gainers[0].price_now_cents, 400);
        assert_eq!(gainers[0].change_cents, 300);
    }

    #[test]
    fn anchor_needs_scopes_to_the_requested_window() {
        // A full response needs every anchor.
        let full = AnchorNeeds::for_window(None);
        assert!(
            full.day
                && full.prev_day
                && full.week
                && full.month
                && full.year
                && full.two_year
                && full.three_year
                && full.first
        );

        // A 1D request carries its fallback baseline (`prev_day`) but nothing else.
        let day = AnchorNeeds::for_window(Some(MoverWindowSel::Day));
        assert!(day.day && day.prev_day);
        assert!(!day.week && !day.month && !day.first);

        // A 7D request needs only the week anchor.
        let week = AnchorNeeds::for_window(Some(MoverWindowSel::Week));
        assert!(week.week);
        assert!(!week.day && !week.prev_day && !week.month && !week.first);

        // Only all-time pays the `first_priced` walk.
        let all_time = AnchorNeeds::for_window(Some(MoverWindowSel::AllTime));
        assert!(all_time.first);
        assert!(!all_time.day && !all_time.week && !all_time.three_year);
    }

    #[test]
    fn null_snapshot_renders_as_sql_null_on_both_databases() {
        use sea_orm::sea_query::{PostgresQueryBuilder, Query, SqliteQueryBuilder};

        let query = Query::select().expr(null_snapshot()).to_owned();
        for sql in [
            query.to_string(SqliteQueryBuilder),
            query.to_string(PostgresQueryBuilder),
        ] {
            // A skipped anchor is a bare NULL literal — no correlated sub-select is emitted.
            assert!(sql.contains("NULL"), "{sql}");
            assert!(!sql.contains("(SELECT"), "{sql}"); // no nested point-seek for a skipped anchor
        }
    }

    #[test]
    fn rank_computes_only_the_requested_window() {
        // One card whose cells cover every window's baseline. A full rank fills them all; a
        // single-window rank fills only that window, leaving the rest empty even though the
        // baseline cells are present (mirroring the NULL-anchor query, which wouldn't have
        // fetched them, and — for all-time — never paying the scan).
        let holdings = vec![holding(1, 1, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("2.00"), None), // earliest / month+ baseline
                cell("2024-01-25", Some("5.00"), None), // day baseline
                cell("2024-01-31", Some("9.00"), None), // latest
            ],
        );
        let targets = WindowTargets::from_latest("2024-01-31").unwrap();

        let full = RawMoverSeries::rank(
            &holdings,
            &prices,
            Some("2024-01-31"),
            Some(&targets),
            TOP_N,
            FLOOR,
            None,
        );
        assert!(!raw_window_empty(&full.day));
        assert!(!raw_window_empty(&full.week));
        assert!(!raw_window_empty(&full.month));
        assert!(!raw_window_empty(&full.all_time));

        let week_only = RawMoverSeries::rank(
            &holdings,
            &prices,
            Some("2024-01-31"),
            Some(&targets),
            TOP_N,
            FLOOR,
            Some(MoverWindowSel::Week),
        );
        assert!(!raw_window_empty(&week_only.week));
        assert!(raw_window_empty(&week_only.day));
        assert!(raw_window_empty(&week_only.month));
        assert!(raw_window_empty(&week_only.year));
        assert!(raw_window_empty(&week_only.all_time));
    }

    // ---------- the `%` lists ----------

    /// Two-cell `(prev, now)` history on 01-01 / 01-02 for `(regular, foil)`.
    fn two_day(
        prev: (Option<&str>, Option<&str>),
        now: (Option<&str>, Option<&str>),
    ) -> Vec<PriceCell> {
        vec![
            cell("2024-01-01", prev.0, prev.1),
            cell("2024-01-02", now.0, now.1),
        ]
    }

    fn day_window(
        holdings: &[HoldingRow],
        prices: &HashMap<i32, Vec<PriceCell>>,
        floor: i128,
    ) -> RawWindow {
        window_movers(holdings, prices, "2024-01-02", "2024-01-01", TOP_N, floor)
    }

    #[test]
    fn pct_floor_keeps_penny_items_out_of_the_pct_lists_only() {
        // Card 1: $0.10 -> $0.50 (+400%) — under the $1 floor. Card 2: $2 -> $3 (+50%).
        // Card 3: $0.80 -> $0.20 (-75%) — under the floor too. The `$` lists keep all three;
        // the `%` lists only card 2.
        let holdings = vec![holding(1, 1, 0), holding(2, 1, 0), holding(3, 1, 0)];
        let mut prices = HashMap::new();
        prices.insert(1, two_day((Some("0.10"), None), (Some("0.50"), None)));
        prices.insert(2, two_day((Some("2.00"), None), (Some("3.00"), None)));
        prices.insert(3, two_day((Some("0.80"), None), (Some("0.20"), None)));

        let window = day_window(&holdings, &prices, FLOOR);
        assert_eq!(ids(&window.gainers), vec![2, 1]);
        assert_eq!(ids(&window.losers), vec![3]);
        assert_eq!(ids(&window.pct_gainers), vec![2]);
        assert_eq!(window.pct_gainers[0].change_pct, Some(50.0));
        assert!(window.pct_losers.is_empty());

        // A $5 floor drops card 2 as well (its baseline is $2).
        let window = day_window(&holdings, &prices, 500);
        assert!(window.pct_gainers.is_empty() && window.pct_losers.is_empty());
        assert_eq!(
            ids(&window.gainers),
            vec![2, 1],
            "the $ lists ignore the floor"
        );
    }

    #[test]
    fn pct_representative_is_the_owned_finish_that_moved_most_in_percent() {
        // Both finishes owned. Regular $10 -> $15 (+$5, +50%); foil $2 -> $4 (+$2, +100%).
        // The `$` list shows the regular (bigger cents), the `%` list the foil (bigger percent).
        let holdings = vec![holding(1, 1, 1)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            two_day((Some("10.00"), Some("2.00")), (Some("15.00"), Some("4.00"))),
        );

        let window = day_window(&holdings, &prices, FLOOR);
        assert_eq!(ids(&window.gainers), vec![1]);
        assert!(!window.gainers[0].foil);
        assert_eq!(ids(&window.pct_gainers), vec![1]);
        assert!(window.pct_gainers[0].foil);
        assert_eq!(window.pct_gainers[0].price_prev_cents, 200);
        assert_eq!(window.pct_gainers[0].price_now_cents, 400);
        assert_eq!(window.pct_gainers[0].change_pct, Some(100.0));

        // At a $5 floor the foil no longer qualifies, so the regular represents it in `%` too.
        let window = day_window(&holdings, &prices, 500);
        assert_eq!(ids(&window.pct_gainers), vec![1]);
        assert!(!window.pct_gainers[0].foil);
        assert_eq!(window.pct_gainers[0].change_pct, Some(50.0));

        // Equal percentages keep the regular printing.
        let mut prices = HashMap::new();
        prices.insert(
            1,
            two_day(
                (Some("10.00"), Some("20.00")),
                (Some("12.00"), Some("24.00")),
            ),
        );
        let window = day_window(&holdings, &prices, FLOOR);
        assert!(!window.pct_gainers[0].foil);
    }

    #[test]
    fn pct_never_represents_a_holding_by_an_unowned_finish() {
        // Regular-only holding; the unowned foil rose 400%, the regular 10%.
        let holdings = vec![holding(1, 2, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            two_day(
                (Some("10.00"), Some("2.00")),
                (Some("11.00"), Some("10.00")),
            ),
        );

        let window = day_window(&holdings, &prices, FLOOR);
        assert_eq!(ids(&window.pct_gainers), vec![1]);
        assert!(!window.pct_gainers[0].foil);
        assert_eq!(window.pct_gainers[0].change_cents, 100);

        // A foil-only holding whose only qualifying finish is unowned is no `%` mover at all.
        let holdings = vec![holding(1, 0, 1)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            two_day((Some("10.00"), Some("0.50")), (Some("20.00"), Some("0.90"))),
        );
        let window = day_window(&holdings, &prices, FLOOR);
        assert_eq!(
            ids(&window.gainers),
            vec![1],
            "the owned foil still moved in $"
        );
        assert!(window.pct_gainers.is_empty());
    }

    #[test]
    fn pct_lists_order_by_percent_then_cents_then_id() {
        // Gainers: 1 $10->$20 (+100%, +$10), 2 $1->$2 (+100%, +$1), 3 $4->$8 (+100%, +$4),
        // 4 $10->$12 (+20%), 5 and 6 identical $5->$6 (+20%, +$1) — the id breaks that tie,
        // and card 4's bigger cent gain puts it ahead of both.
        // Losers: 7 $10->$5 (-50%, -$5), 8 $2->$1 (-50%, -$1), 9 $10->$1 (-90%).
        let holdings: Vec<HoldingRow> = (1..=9).map(|k| holding(k, 1, 0)).collect();
        let mut prices = HashMap::new();
        for (id, prev, now) in [
            (1, "10.00", "20.00"),
            (2, "1.00", "2.00"),
            (3, "4.00", "8.00"),
            (4, "10.00", "12.00"),
            (6, "5.00", "6.00"),
            (5, "5.00", "6.00"),
            (7, "10.00", "5.00"),
            (8, "2.00", "1.00"),
            (9, "10.00", "1.00"),
        ] {
            prices.insert(id, two_day((Some(prev), None), (Some(now), None)));
        }

        let window = day_window(&holdings, &prices, FLOOR);
        // Capped at TOP_N (5): card 6 falls off the end.
        assert_eq!(ids(&window.pct_gainers), vec![1, 3, 2, 4, 5]);
        assert_eq!(ids(&window.pct_losers), vec![9, 7, 8]);
        // The `$` lists keep their own order (cents, then the dearer current price).
        assert_eq!(ids(&window.gainers), vec![1, 3, 4, 5, 6]);
    }

    #[test]
    fn pct_all_time_judges_the_floor_on_each_finish_earliest_price() {
        // Regular's first price is $0.50 (under the floor) -> $5 (+$4.50, +800%); foil's first
        // is $3 (from 01-02) -> $6 (+$3, +100%). `$` picks the regular, `%` the foil.
        let holdings = vec![holding(1, 1, 1)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("0.50"), None),
                cell("2024-01-02", Some("1.00"), Some("3.00")),
                cell("2024-01-03", Some("5.00"), Some("6.00")),
            ],
        );

        let window = all_time_movers(&holdings, &prices, "2024-01-03", TOP_N, FLOOR);
        assert!(!window.gainers[0].foil);
        assert_eq!(window.gainers[0].price_prev_cents, 50);
        assert_eq!(ids(&window.pct_gainers), vec![1]);
        assert!(window.pct_gainers[0].foil);
        assert_eq!(window.pct_gainers[0].price_prev_cents, 300);
        assert_eq!(window.pct_gainers[0].change_pct, Some(100.0));
    }

    #[test]
    fn windowed_rank_leaves_other_windows_pct_lists_empty() {
        let holdings = vec![holding(1, 1, 0)];
        let mut prices = HashMap::new();
        prices.insert(
            1,
            vec![
                cell("2024-01-01", Some("2.00"), None),
                cell("2024-01-25", Some("5.00"), None),
                cell("2024-01-31", Some("9.00"), None),
            ],
        );
        let targets = WindowTargets::from_latest("2024-01-31").unwrap();

        let week_only = RawMoverSeries::rank(
            &holdings,
            &prices,
            Some("2024-01-31"),
            Some(&targets),
            TOP_N,
            FLOOR,
            Some(MoverWindowSel::Week),
        );
        assert_eq!(ids(&week_only.week.pct_gainers), vec![1]);
        for other in [&week_only.day, &week_only.month, &week_only.all_time] {
            assert!(other.movers().next().is_none());
        }
    }
}
