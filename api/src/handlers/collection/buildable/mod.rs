//! "What can I build" (issue #762, part 2): the game's preconstructed decks ranked by how much
//! of each the caller's collection already holds, and — for one precon — the cards still
//! missing, as the needed list's own rows and as a buy list.
//!
//! **Separate authed reads, never a per-user field on the public precon payload.** The precon
//! routes (`/api/games/{game}/precons…`) stay anonymous and CDN-cached; these live under the
//! caller's collection, on `AuthUser` (a read-only API key may read them), in the private
//! no-store group and the per-user **Analytics** rate class (`ratelimit::per_user`), the MCP
//! `get_buildable_precons` tool and the `precon` argument of `get_needed_cards` /
//! `get_buy_list` charging that class in-tool. Only the caller's own collection is ever read.
//!
//! **The rules are the needed list's** (`handlers::decks::needed`): a precon's **deck proper**
//! (its command zone and mainboard — [`catalog::DECK_PROPER_BOARDS`]; never the sideboard,
//! which `card_count` and the tile price leave out too) is folded by gameplay identity (oracle
//! id, else name) over any printing, regular and foil rows combined — a precon row is a single
//! finish, so it is folded by card before anything is compared — against the caller's
//! **whole** collection (the caller's own decks' demand is not subtracted: the question is
//! whether the collection holds the list). Counts are **copies**, an identity's owned copies
//! capped at what the list wants. Rows whose catalog card is gone are skipped.
//!
//! **Basic lands** would inflate every share (a Commander deck is a third basics), so each
//! row reports every card *and* the non-basic cards, and the ranking `share` is taken over the
//! non-basic cards (over every card for a list of nothing but basics). "Basic" is the deck
//! analysis's own test (`decks::is_basic_land_type_line`): the front type line carries both
//! `basic` and `land` — the five basics, snow basics and Wastes — read, like deck analysis
//! reads it, off the first stored face when the printing has no top-level line (a reversible
//! printing). It is decided per precon **line**, from that precon's own rows, so a card is
//! basic or not in a precon's ranking row exactly as on its own page.
//!
//! **Money** is the missing copies at each card's cheapest printing (the needed list's
//! `cheapest_usd`); an unpriced missing card is counted (`missing_unpriced_cards`), never
//! valued at $0, and the cost is `null` — never `"0.00"` — when no missing card is priced
//! (or nothing is missing).
//!
//! **One fold, two readers.** The ranking ([`buildable_precons_body`]) folds every precon at
//! once over a memoised catalog side ([`catalog`]) and rides the analytics response cache
//! under the Collection surface — the holdings version, the price epoch, the UTC day, and
//! the params plus the precon catalog's version in the key. The detail and buy list fold one
//! precon from its own rows through the same builder ([`fold::build_catalog`]), and its
//! missing cards are the needed fold run with the precon as the demand
//! (`decks::precon_shortfall_rows`) — so a row's `missing_count` / `missing_cards` /
//! `missing_cheapest_usd` are the detail's `totals.copies` / `totals.cards` /
//! `totals.cheapest_usd`. Those two are bounded (one precon) and computed per request, as
//! the deck needed list is. `slug` is the precon's identity throughout; its internal id
//! (re-minted every sync) never reaches a wire.

mod catalog;
mod fold;

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::State;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};

use crate::analytics_cache::json_body_response;
use crate::auth::extractor::AuthUser;
use crate::entities::prelude::{Card, PreconDeckCard};
use crate::entities::{card, precon_deck, precon_deck_card};
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::decks::{
    NeededCard, NeededTotals, Supply, buy_list_from, collection_supply, needed_cards_from,
    precon_shortfall_rows,
};
use crate::handlers::precons::{
    PreconDeckResponse, PreconListParams, dress_tiles, filtered_precons, load_precon,
};
use crate::handlers::shared::valuation::format_cents;
use crate::handlers::shared::{
    BuyList, DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE, Page, build_page, load_cheapest_by_oracle,
    require_game, resolve_page, set_name_map, trim_query,
};
use crate::state::AppState;

pub use catalog::PreconCatalogCache;
use catalog::{DECK_PROPER_BOARDS, catalog_version};
use fold::{CatalogRow, RankKey, Standing, build_catalog, held_by_identity, order, standing};

/// The analytics-cache endpoint tag of the ranking.
const CACHE_ENDPOINT: &str = "buildable-precons";

// ---------- Wire DTOs ----------

/// One precon measured against the caller's collection: its public browse tile, unchanged,
/// beside the counts. Every count is **copies** of the deck proper (command zone +
/// mainboard; never the sideboard), over cards still in the catalog.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BuildablePrecon {
    /// The precon's browse tile — exactly the public precon list's item.
    pub precon: PreconDeckResponse,
    /// Copies in the deck proper.
    pub total: i64,
    /// Copies the collection covers: per card (any printing, both finishes) the copies held,
    /// capped at the copies the list runs.
    pub owned: i64,
    /// `total − owned`: copies still to get.
    pub missing_count: i64,
    /// Distinct cards with a shortfall — the missing list's length.
    pub missing_cards: i64,
    /// `total` over the cards that are not basic lands (a basic land: the front type line
    /// says both "Basic" and "Land" — snow basics and Wastes included).
    pub nonbasic_total: i64,
    /// `owned` over the non-basic cards.
    pub nonbasic_owned: i64,
    /// `missing_count` over the non-basic cards.
    pub nonbasic_missing_count: i64,
    /// The ranking share, 0–1 (four decimals): `nonbasic_owned / nonbasic_total` — or
    /// `owned / total` for a list of nothing but basic lands.
    pub share: f64,
    /// The missing copies at each card's cheapest printing, 2-dp USD, over the missing cards
    /// that have a price. `null` when none does or nothing is missing — never `"0.00"`. A
    /// floor while `missing_unpriced_cards` is above 0.
    pub missing_cheapest_usd: Option<String>,
    /// Missing cards with no price anywhere — counted, never valued at $0.
    pub missing_unpriced_cards: i64,
}

/// One precon's missing cards: its ranking row and the shortfall as needed-list rows.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BuildablePreconDetail {
    /// The precon's row, exactly as the ranking states it.
    pub summary: BuildablePrecon,
    /// The missing cards by name, as the needed list's rows: `required` is the list's copies,
    /// `owned` the copies held (any printing, both finishes), `needed` the shortfall;
    /// `decks` is always empty (a precon is no deck of yours).
    pub data: Vec<NeededCard>,
    /// The missing list's size and cost: `copies` is the summary's `missing_count`, `cards`
    /// its `missing_cards`, `cheapest_usd` its `missing_cheapest_usd`.
    pub totals: NeededTotals,
}

// ---------- Request DTOs ----------

/// How the ranking is ordered.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum BuildableSort {
    /// The share held, highest first (the default).
    #[default]
    Share,
    /// Cheapest to finish: complete lists first, then by the missing cards' cost, a cost
    /// that is only a floor after every known one, and a list with no priced missing card
    /// at all last.
    Cost,
}

/// Query for `GET /api/collection/{game}/buildable/precons`: the public precon browse's own
/// filters and paging, and the ranking's sort.
#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct BuildablePreconsParams {
    pub page: Option<u64>,
    pub page_size: Option<u64>,
    /// Name substring; every whitespace-separated word must match (the precon browse's rule).
    pub q: Option<String>,
    pub set: Option<String>,
    /// With `set`, span that set's whole catalog group (the browse's `include_related`).
    pub include_related: Option<bool>,
    #[serde(rename = "type")]
    pub deck_type: Option<String>,
    #[serde(default)]
    pub sort: BuildableSort,
}

impl BuildablePreconsParams {
    /// The browse filter these params name — the one `filtered_query` every precon listing
    /// reads, so the ranking can't be answered a different set of decks than the browse shows.
    fn filter(&self) -> PreconListParams {
        PreconListParams {
            q: self.q.clone(),
            set: self.set.clone(),
            include_related: self.include_related,
            deck_type: self.deck_type.clone(),
            ..PreconListParams::default()
        }
    }

    /// The params as the cache key carries them: resolved paging, trimmed filters, and the
    /// precon catalog's version (so a rebuild orphans a page even before the price epoch
    /// moves). JSON, so no field can bleed into another.
    fn cache_params(&self, page: u64, page_size: u64, version: Option<i32>) -> String {
        serde_json::json!([
            page,
            page_size,
            self.sort,
            version,
            trim_query(self.q.as_deref()),
            trim_query(self.set.as_deref()).map(str::to_lowercase),
            self.include_related.unwrap_or(false),
            trim_query(self.deck_type.as_deref()),
        ])
        .to_string()
    }
}

// ---------- Routes ----------

/// Rank precons by how much of each your collection holds
///
/// `GET /api/collection/{game}/buildable/precons` -> the game's preconstructed decks ranked
/// against the caller's collection: per precon its browse tile, the copies its deck proper
/// (command zone + mainboard) runs and how many the collection covers (by card — any printing,
/// both finishes — capped at what the list runs), the same over its non-basic cards, the
/// share held, and what the missing copies cost at each card's cheapest printing (unpriced
/// cards counted, never $0). The public precon browse's filters (`q`, `set`,
/// `include_related`, `type`) and paging; `sort=share` (default: the share of non-basic cards
/// held, highest first) or `sort=cost` (cheapest to finish). The caller's own decks are not
/// subtracted. A precon none of whose cards is in the catalog is left out.
#[utoipa::path(
    get,
    path = "/api/collection/{game}/buildable/precons",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("page" = Option<u64>, Query, description = "1-based page number"),
        ("page_size" = Option<u64>, Query, description = "Rows per page (default 60, max 200)"),
        ("q" = Option<String>, Query, description = "Name substring; every word must match"),
        ("set" = Option<String>, Query, description = "Set code, e.g. `tmc`"),
        ("include_related" = Option<bool>, Query, description = "With `set`, span its whole group (root + related sub-sets)"),
        ("type" = Option<String>, Query, description = "Deck type, e.g. `Commander Deck`"),
        ("sort" = Option<String>, Query, description = "`share` (default: share of non-basic cards held, highest first) or `cost` (cheapest to finish: complete lists first, then by the missing cards' cost, a cost that is only a floor after those, a list with no priced missing card last)"),
    ),
    responses(
        (status = 200, description = "A page of precons with how much of each the collection holds.", body = Page<BuildablePrecon>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn buildable_precons(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    Query(params): Query<BuildablePreconsParams>,
) -> Result<axum::response::Response, AppError> {
    require_game(&game)?;
    Ok(json_body_response(
        buildable_precons_body(&state, user.id, &game, &params).await?,
    ))
}

/// The cards a precon is missing from your collection
///
/// `GET /api/collection/{game}/buildable/precons/{slug}` -> one precon's row of the ranking
/// (`summary`) and the cards its deck proper is missing from the caller's collection, as the
/// needed list's rows (`NeededCard`: `required` the list's copies, `owned` the copies held
/// — any printing, both finishes — `needed` the shortfall, priced as the list holds the card
/// and at its cheapest printing; `decks` always empty) with their `totals`. The supply is the
/// whole collection; the caller's own decks are not subtracted. `404` for an unknown game or
/// precon.
#[utoipa::path(
    get,
    path = "/api/collection/{game}/buildable/precons/{slug}",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("slug" = String, Path, description = "Precon slug, e.g. `turtle-power-tmc`"),
    ),
    responses(
        (status = 200, description = "The precon's standing and its missing cards.", body = BuildablePreconDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game or preconstructed deck."),
    ),
)]
pub async fn buildable_precon(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, slug)): Path<(String, String)>,
) -> Result<Json<BuildablePreconDetail>, AppError> {
    require_game(&game)?;
    Ok(Json(
        buildable_precon_detail_for(&state, user.id, &game, &slug).await?,
    ))
}

/// A precon's missing cards as bulk-buy rows
///
/// `GET /api/collection/{game}/buildable/precons/{slug}/buy-list` -> the same missing cards
/// `GET …/buildable/precons/{slug}` lists, as the rows a store's bulk-entry page takes (the
/// shared `BuyList`): each card's missing copies as `quantity` at the printing the list runs
/// most, with its TCGplayer product id; `foil_quantity` is always `0` (the fold keeps no
/// finish — pick it at the store). Never any sealed products. Capped at 500 rows, `truncated`
/// + `total_cards` say what was cut. `404` for an unknown game or precon.
#[utoipa::path(
    get,
    path = "/api/collection/{game}/buildable/precons/{slug}/buy-list",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("slug" = String, Path, description = "Precon slug, e.g. `turtle-power-tmc`"),
    ),
    responses(
        (status = 200, description = "The missing cards as bulk-buy rows (at most 500); `products` is always empty.", body = BuyList),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game or preconstructed deck."),
    ),
)]
pub async fn buildable_precon_buy_list(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, slug)): Path<(String, String)>,
) -> Result<Json<BuyList>, AppError> {
    require_game(&game)?;
    Ok(Json(
        buildable_precon_buy_list_for(&state, user.id, &game, &slug).await?,
    ))
}

// ---------- Cores ----------

/// The ranking page for `user_id`'s collection of `game` (already validated) — the cached
/// JSON body the route serves, through the analytics response cache under the Collection
/// surface. The core behind [`buildable_precons`], shared with the MCP
/// `get_buildable_precons` tool (which decodes it).
pub(crate) async fn buildable_precons_body(
    state: &AppState,
    user_id: i32,
    game: &str,
    params: &BuildablePreconsParams,
) -> Result<Vec<u8>, AppError> {
    let (page, page_size) = resolve_page(
        params.page,
        params.page_size,
        DEFAULT_PAGE_SIZE,
        MAX_PAGE_SIZE,
    );
    let version = catalog_version(state, game).await?;
    let key = state
        .analytics_cache
        .body_key(
            user_id,
            game,
            CACHE_ENDPOINT,
            &params.cache_params(page, page_size, version),
        )
        .await;
    state
        .analytics_cache
        .get_or_compute(key, || {
            let (state, game, params) = (state.clone(), game.to_string(), params.clone());
            async move {
                let ranked =
                    rank_page(&state, user_id, &game, &params, version, page, page_size).await?;
                serde_json::to_vec(&ranked).map_err(|err| {
                    AppError::Internal(format!("serialize buildable precons: {err}"))
                })
            }
        })
        .await
}

/// Fold, filter, order and page the ranking (uncached).
async fn rank_page(
    state: &AppState,
    user_id: i32,
    game: &str,
    params: &BuildablePreconsParams,
    version: Option<i32>,
    page: u64,
    page_size: u64,
) -> Result<Page<BuildablePrecon>, AppError> {
    let catalog = state.precon_catalog.get(state, game, version).await?;
    let supply = collection_supply(state, user_id, game).await?;
    let held = held_by_identity(&catalog, &supply.by_identity);

    // Only the precons the browse's own filters match; one with no catalog card left (no
    // lines) has nothing to build and is left out.
    let mut ranked: Vec<(precon_deck::Model, Standing)> =
        filtered_precons(state, game, &params.filter())
            .await?
            .into_iter()
            .filter_map(|row| {
                let lines = catalog.precons.get(&row.slug)?;
                let standing = standing(lines, &catalog.identities, &held);
                (standing.total > 0).then_some((row, standing))
            })
            .collect();
    ranked.sort_by(|(a, sa), (b, sb)| {
        order(
            &RankKey {
                name: &a.name,
                slug: &a.slug,
                standing: sa,
            },
            &RankKey {
                name: &b.name,
                slug: &b.slug,
                standing: sb,
            },
            params.sort,
        )
    });

    let total = ranked.len() as u64;
    let start =
        usize::try_from(page.saturating_sub(1).saturating_mul(page_size)).unwrap_or(usize::MAX);
    let (rows, standings): (Vec<precon_deck::Model>, Vec<Standing>) = ranked
        .into_iter()
        .skip(start)
        .take(page_size as usize)
        .unzip();
    let names = set_name_map(state, game).await?;
    let tiles = dress_tiles(state, &rows, &names).await?;
    let data = tiles
        .into_iter()
        .zip(standings)
        .map(|(tile, standing)| buildable_row(tile, &standing))
        .collect();
    Ok(build_page(data, page, page_size, total))
}

/// One precon's missing cards for `user_id` (the core behind [`buildable_precon`], shared
/// with the MCP `get_needed_cards` tool's `precon`): `404` for an unknown slug before any
/// collection read.
pub(crate) async fn buildable_precon_detail_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    slug: &str,
) -> Result<BuildablePreconDetail, AppError> {
    let precon = load_precon(state, game, slug).await?;
    let rows = deck_proper_rows(state, &precon).await?;
    let supply = collection_supply(state, user_id, game).await?;
    let standing = one_standing(state, game, &precon, &rows, &supply).await?;
    let shortfall = precon_shortfall_rows(state, game, demand_rows(rows), &supply).await?;
    let (data, totals) = needed_cards_from(shortfall);

    let names = set_name_map(state, game).await?;
    let tile = dress_tiles(state, std::slice::from_ref(&precon), &names)
        .await?
        .pop()
        .ok_or_else(|| AppError::Internal("precon tile missing".to_string()))?;
    Ok(BuildablePreconDetail {
        summary: buildable_row(tile, &standing),
        data,
        totals,
    })
}

/// One precon's missing cards as bulk-buy rows for `user_id` (the core behind
/// [`buildable_precon_buy_list`], shared with the MCP `get_buy_list` tool's `precon`
/// source). Reads the same shortfall as [`buildable_precon_detail_for`].
pub(crate) async fn buildable_precon_buy_list_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    slug: &str,
) -> Result<BuyList, AppError> {
    let precon = load_precon(state, game, slug).await?;
    let rows = deck_proper_rows(state, &precon).await?;
    let supply = collection_supply(state, user_id, game).await?;
    let shortfall = precon_shortfall_rows(state, game, demand_rows(rows), &supply).await?;
    Ok(buy_list_from(&shortfall))
}

/// The precon's deck-proper rows joined to their catalog cards; a row whose card is gone is
/// dropped, as the detail read and the copy drop it.
async fn deck_proper_rows(
    state: &AppState,
    precon: &precon_deck::Model,
) -> Result<Vec<(precon_deck_card::Model, card::Model)>, AppError> {
    Ok(PreconDeckCard::find()
        .find_also_related(Card)
        .filter(precon_deck_card::Column::PreconDeckId.eq(precon.id))
        .filter(
            precon_deck_card::Column::Board
                .is_in(DECK_PROPER_BOARDS.iter().map(|board| board.as_str())),
        )
        .all(&state.db)
        .await?
        .into_iter()
        .filter_map(|(row, card)| Some((row, card?)))
        .collect())
}

/// The rows as the needed fold's demand: a row is one finish, so its copies are regular or
/// foil.
fn demand_rows(rows: Vec<(precon_deck_card::Model, card::Model)>) -> Vec<(card::Model, i64, i64)> {
    rows.into_iter()
        .map(|(row, card)| {
            let copies = i64::from(row.quantity);
            if row.foil {
                (card, 0, copies)
            } else {
                (card, copies, 0)
            }
        })
        .collect()
}

/// One precon's standing, folded from its own rows by the ranking's builder — so the detail's
/// summary is the ranking row for the same data.
async fn one_standing(
    state: &AppState,
    game: &str,
    precon: &precon_deck::Model,
    rows: &[(precon_deck_card::Model, card::Model)],
    supply: &Supply,
) -> Result<Standing, AppError> {
    let oracle_ids: HashSet<&str> = rows
        .iter()
        .filter_map(|(_, card)| card.oracle_id.as_deref().filter(|id| !id.is_empty()))
        .collect();
    let cheapest = load_cheapest_by_oracle(&state.db, game, &oracle_ids).await?;
    let catalog = build_catalog(
        rows.iter().map(|(row, card)| CatalogRow {
            precon_id: row.precon_deck_id,
            quantity: row.quantity,
            oracle_id: card.oracle_id.clone(),
            name: card.name.clone(),
            type_line: card.type_line.clone(),
            // As the ranking's read selects it: only where the top-level line is missing.
            card_faces: card
                .type_line
                .is_none()
                .then(|| card.card_faces.clone())
                .flatten(),
            price_usd: card.price_usd.clone(),
            price_usd_foil: card.price_usd_foil.clone(),
        }),
        &HashMap::from([(precon.id, precon.slug.clone())]),
        &cheapest,
    );
    let held = held_by_identity(&catalog, &supply.by_identity);
    Ok(catalog
        .precons
        .get(&precon.slug)
        .map(|lines| standing(lines, &catalog.identities, &held))
        .unwrap_or_default())
}

/// A tile and its standing as the wire row.
fn buildable_row(precon: PreconDeckResponse, standing: &Standing) -> BuildablePrecon {
    BuildablePrecon {
        precon,
        total: standing.total,
        owned: standing.owned,
        missing_count: standing.missing(),
        missing_cards: standing.missing_cards,
        nonbasic_total: standing.nonbasic_total,
        nonbasic_owned: standing.nonbasic_owned,
        nonbasic_missing_count: standing.nonbasic_missing(),
        share: standing.share(),
        missing_cheapest_usd: standing.missing_cents.map(format_cents),
        missing_unpriced_cards: standing.missing_unpriced,
    }
}
