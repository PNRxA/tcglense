//! Collection per-set endpoints: the owned-set landing tiles and the owned cards of a
//! drop-grouped set, grouped by Secret Lair drop.

use axum::{Json, extract::State};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::auth::extractor::AuthUser;
use crate::entities::card_set;
use crate::entities::prelude::CardSet;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{
    Page, SetsParams, SortDir, SortField, build_collection_sets, holding_drop_page,
    holding_subtype_page, load_set, require_drop_table, require_game,
};
use crate::state::AppState;

use super::read::{collection_query, owned_summary_rows};
use super::{
    CollectionDropGroup, CollectionSetsResponse, CollectionSort, CollectionSubtypeGroup, ListParams,
};

/// List collection sets
///
/// `GET /api/collection/{game}/sets` -> the sets the signed-in user owns cards in,
/// newest set first, each with the catalog set metadata plus owned counts. Backs the
/// collection's per-set landing (mirrors the catalog's game -> sets view).
#[utoipa::path(
    get,
    path = "/api/collection/{game}/sets",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("bulk_max_cents" = Option<i64>, Query, description = "Per-unit bulk price cutoff in USD cents (clamped server-side; default $1)"),
    ),
    responses(
        (status = 200, description = "The sets the user owns cards in, each with catalog metadata and owned counts.", body = CollectionSetsResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn collection_sets(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    Query(params): Query<SetsParams>,
) -> Result<Json<CollectionSetsResponse>, AppError> {
    require_game(&game)?;
    Ok(Json(
        owned_sets(&state, user.id, &game, params.bulk_threshold_cents()).await?,
    ))
}

/// The owned-set landing tiles for a user + game, shared by the authed
/// [`collection_sets`] handler and the public (handle-resolved) read. Parameterised by
/// `user_id` so the two differ only in how that id is obtained.
pub(crate) async fn owned_sets(
    state: &AppState,
    user_id: i32,
    game: &str,
    bulk_threshold_cents: i128,
) -> Result<CollectionSetsResponse, AppError> {
    // Every owned card's fold-relevant columns for the game (never the wide card
    // rows) — bounded by how many distinct cards the user owns.
    let rows = owned_summary_rows(user_id, game, None)
        .all(&state.db)
        .await?;

    // The game's set metadata, to dress each owned set as a full catalog tile.
    let sets = CardSet::find()
        .filter(card_set::Column::Game.eq(game))
        .all(&state.db)
        .await?;
    // Each tile's `card_count` is the completion denominator, so it takes the same
    // folded-row adjustment the catalog's set reads apply — a card folded out of the grid
    // is one the owner can never own a tile's worth of.
    let folded = crate::scryfall::folded_counts_by_set(&state.db, game).await?;

    Ok(CollectionSetsResponse {
        data: build_collection_sets(game, rows, sets, &folded, bulk_threshold_cents),
    })
}

/// List collection set drops
///
/// `GET /api/collection/{game}/sets/{code}/drops` -> the signed-in user's owned cards
/// in a drop-grouped set (e.g. Secret Lair), grouped by Secret Lair drop and
/// **paginated by drop** — the collection mirror of the catalog's set-drops endpoint,
/// but scoped to (and carrying the owned counts of) what the user owns.
///
/// Only owned cards appear, so a drop the user owns nothing in is simply absent; cards
/// whose collector number isn't in the snapshot fall into a trailing "Other" group.
/// `404` if the set isn't drop-grouped (check `has_drops` first). An optional `q`
/// narrows the owned cards, dropping now-empty drops.
#[utoipa::path(
    get,
    path = "/api/collection/{game}/sets/{code}/drops",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("code" = String, Path, description = "Set code"),
        ("page" = Option<u64>, Query, description = "1-based page number (paginated by drop)"),
        ("page_size" = Option<u64>, Query, description = "Drops per page (clamped)"),
        ("q" = Option<String>, Query, description = "Optional Scryfall-style search filter over the owned cards"),
        ("min_copies" = Option<i32>, Query, description = "Copy-count floor, as on the collection list"),
        ("max_copies" = Option<i32>, Query, description = "Copy-count ceiling, as on the collection list"),
        ("finish" = Option<String>, Query, description = "`any`/`regular`/`foil` — the counter the copy bounds read, as on the collection list"),
        ("leaving_standard" = Option<bool>, Query, description = "When `true`, only cards that leave Standard at the next announced rotation (none when no rotation is upcoming)"),
    ),
    responses(
        (status = 200, description = "A page of the user's owned cards in the set, grouped by drop.", body = Page<CollectionDropGroup>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game or set, or the set isn't drop-grouped."),
        (status = 422, description = "Malformed search query or copy-count filter."),
    ),
)]
pub async fn collection_set_drops(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, code)): Path<(String, String)>,
    Query(params): Query<ListParams>,
) -> Result<Json<Page<CollectionDropGroup>>, AppError> {
    let game_meta = require_game(&game)?;
    Ok(Json(
        owned_drop_page(&state, game_meta, user.id, &game, &code, &params).await?,
    ))
}

/// The owned cards of a drop-grouped set, grouped by drop and paginated by drop, for a
/// user + game, shared by the authed [`collection_set_drops`] handler and the public
/// (handle-resolved) read. Parameterised by `user_id`.
pub(crate) async fn owned_drop_page(
    state: &AppState,
    game_meta: &'static crate::catalog::Game,
    user_id: i32,
    game: &str,
    code: &str,
    params: &ListParams,
) -> Result<Page<CollectionDropGroup>, AppError> {
    // Canonicalise the set (and 404 an unknown one) exactly as the catalog does.
    let set = load_set(state, game, code).await?;
    let table = require_drop_table(game, &set.code)?;
    let dialect = state.dialect();

    // Parse the optional Scryfall-syntax query up front so a malformed one 422s before
    // we touch the DB (mirrors the list handler).
    let search = params.card_condition(game_meta, dialect)?;
    // The copy-count / finish filter (issue #677) narrows the grouped views exactly as it
    // does the flat list, so the browse chip can't disagree with the grouping toggle.
    let copies = params.copy_filter()?;

    // The user's owned cards in this set, in collector-number order (with their
    // holdings) — bounded by one set, so we group + paginate by drop in memory, keeping
    // every drop complete regardless of where the page boundary falls.
    let scope = [set.code.clone()];
    let rows = collection_query(
        user_id,
        game,
        Some(&scope),
        search,
        copies,
        CollectionSort::Card(SortField::Number),
        SortDir::Asc,
        dialect,
    )
    .all(&state.db)
    .await?;

    let (page, page_size) = params.drop_page_and_size();
    Ok(holding_drop_page(&table, rows, page, page_size))
}

/// List collection set sub-types
///
/// `GET /api/collection/{game}/sets/{code}/subtypes` -> the signed-in user's owned cards
/// in a set, grouped by card sub-type (treatment) and **paginated by sub-type** — the
/// collection mirror of the catalog's set-subtypes endpoint, scoped to (and carrying the
/// owned counts of) what the user owns.
///
/// Only owned cards appear, so a sub-type the user owns nothing in is simply absent. Any
/// set works (no drop-table gate); the SPA gates the toggle on the tile's `has_subtypes`.
/// An optional `q` narrows the owned cards, dropping now-empty sub-types.
#[utoipa::path(
    get,
    path = "/api/collection/{game}/sets/{code}/subtypes",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("code" = String, Path, description = "Set code"),
        ("page" = Option<u64>, Query, description = "1-based page number (paginated by sub-type)"),
        ("page_size" = Option<u64>, Query, description = "Sub-types per page (clamped)"),
        ("q" = Option<String>, Query, description = "Optional Scryfall-style search filter over the owned cards"),
        ("min_copies" = Option<i32>, Query, description = "Copy-count floor, as on the collection list"),
        ("max_copies" = Option<i32>, Query, description = "Copy-count ceiling, as on the collection list"),
        ("finish" = Option<String>, Query, description = "`any`/`regular`/`foil` — the counter the copy bounds read, as on the collection list"),
        ("leaving_standard" = Option<bool>, Query, description = "When `true`, only cards that leave Standard at the next announced rotation (none when no rotation is upcoming)"),
    ),
    responses(
        (status = 200, description = "A page of the user's owned cards in the set, grouped by sub-type.", body = Page<CollectionSubtypeGroup>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game or set."),
        (status = 422, description = "Malformed search query or copy-count filter."),
    ),
)]
pub async fn collection_set_subtypes(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, code)): Path<(String, String)>,
    Query(params): Query<ListParams>,
) -> Result<Json<Page<CollectionSubtypeGroup>>, AppError> {
    let game_meta = require_game(&game)?;
    Ok(Json(
        owned_subtype_page(&state, game_meta, user.id, &game, &code, &params).await?,
    ))
}

/// The owned cards of a set, grouped by card sub-type (treatment) and paginated by
/// sub-type, for a user + game, shared by the authed [`collection_set_subtypes`] handler
/// and the public (handle-resolved) read. Parameterised by `user_id`.
pub(crate) async fn owned_subtype_page(
    state: &AppState,
    game_meta: &'static crate::catalog::Game,
    user_id: i32,
    game: &str,
    code: &str,
    params: &ListParams,
) -> Result<Page<CollectionSubtypeGroup>, AppError> {
    // Canonicalise the set (and 404 an unknown one) exactly as the catalog does.
    let set = load_set(state, game, code).await?;
    let dialect = state.dialect();

    // Parse the optional Scryfall-syntax query up front so a malformed one 422s before we
    // touch the DB (mirrors the by-drop handler).
    let search = params.card_condition(game_meta, dialect)?;
    // The copy-count / finish filter (issue #677) narrows the grouped views exactly as it
    // does the flat list, so the browse chip can't disagree with the grouping toggle.
    let copies = params.copy_filter()?;

    // The user's owned cards in this set, in collector-number order (with their holdings)
    // — bounded by one set, so we group + paginate by sub-type in memory.
    let scope = [set.code.clone()];
    let rows = collection_query(
        user_id,
        game,
        Some(&scope),
        search,
        copies,
        CollectionSort::Card(SortField::Number),
        SortDir::Asc,
        dialect,
    )
    .all(&state.db)
    .await?;

    let (page, page_size) = params.drop_page_and_size();
    Ok(holding_subtype_page(rows, page, page_size))
}
