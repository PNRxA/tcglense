//! Collection read endpoints: the owned-card list, the aggregate summary, a single
//! card's owned counts, and the batch owned-counts lookup that backs the browse-grid
//! badges.

use std::collections::HashMap;

use axum::{Json, extract::State};
use sea_orm::{
    ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
    RelationTrait, SelectModel, SelectTwo, Selector, sea_query::JoinType,
};

use crate::auth::extractor::AuthUser;
use crate::db::Dialect;
use crate::entities::prelude::{Card, CollectionItem};
use crate::entities::{card, collection_item};
use crate::error::AppError;
use crate::extract::{JsonBody, Path, Query};
use crate::handlers::shared::{
    CardResponse, CopyFilter, HoldingSummaryRow, Page, SortDir, apply_card_sort, build_page,
    copies_expr, dedupe_ids, load_card, narrow_summary_rows, require_game, resolve_holdings_list,
    resolve_set_scope, summarize_holdings,
};
use crate::state::AppState;

use super::{
    CollectionEntry, CollectionQuantities, CollectionSort, CollectionSummary, ListParams,
    MAX_OWNED_IDS, OwnedCountsRequest, OwnedCountsResponse, SummaryParams, find_row,
};

/// List collection
///
/// `GET /api/collection/{game}` -> the signed-in user's owned cards for a game,
/// most-recently-updated first, paginated. Each entry carries the full card payload
/// plus the owned counts.
#[utoipa::path(
    get,
    path = "/api/collection/{game}",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("page" = Option<u64>, Query, description = "1-based page number"),
        ("page_size" = Option<u64>, Query, description = "Rows per page (clamped)"),
        ("q" = Option<String>, Query, description = "Optional Scryfall-style search filter"),
        ("set" = Option<String>, Query, description = "Optional set-code scope"),
        ("include_related" = Option<bool>, Query, description = "With `set`, span the set's whole group"),
        ("sort" = Option<String>, Query, description = "Sort key (`updated`/`quantity`/`name`/`rarity`/`released`/`cmc`/`price`)"),
        ("dir" = Option<String>, Query, description = "Sort direction (`asc`/`desc`)"),
        ("min_copies" = Option<i32>, Query, description = "Keep only cards held in at least this many copies (of the `finish` counter)"),
        ("max_copies" = Option<i32>, Query, description = "Keep only cards held in at most this many copies (of the `finish` counter)"),
        ("finish" = Option<String>, Query, description = "Which counter the copy bounds read: `any` (regular + foil, default), `regular`, or `foil` — the latter two also require at least one copy of that finish"),
        ("leaving_standard" = Option<bool>, Query, description = "When `true`, only cards that leave Standard at the next announced rotation (none when no rotation is upcoming)"),
    ),
    responses(
        (status = 200, description = "A page of the signed-in user's owned cards.", body = Page<CollectionEntry>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "Malformed search query, sort, or copy-count filter."),
    ),
)]
pub async fn list_collection(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    Query(params): Query<ListParams>,
) -> Result<Json<Page<CollectionEntry>>, AppError> {
    let game_meta = require_game(&game)?;
    Ok(Json(
        owned_list_page(&state, game_meta, user.id, &game, &params).await?,
    ))
}

/// The owned-card list page for a user + game, shared by the authed
/// [`list_collection`] handler and the public (handle-resolved) read
/// ([`crate::handlers::sharing::public`]). Parameterised by `user_id` so the two differ
/// only in how that id is obtained; the query/join/sort and the LEFT-join skip of a
/// holding whose card row is gone are identical.
pub(crate) async fn owned_list_page(
    state: &AppState,
    game_meta: &'static crate::catalog::Game,
    user_id: i32,
    game: &str,
    params: &ListParams,
) -> Result<Page<CollectionEntry>, AppError> {
    let (page, page_size) = params.page_and_size();
    // Resolve the sort, the optional search condition, and the optional set scope through
    // the shared resolver, so this list and the card export stay one and the same query.
    let parts = resolve_holdings_list(state, game_meta, game, params).await?;

    let paginator = collection_query(
        user_id,
        game,
        parts.set_codes.as_deref(),
        parts.search,
        parts.copies,
        parts.sort,
        parts.dir,
        state.dialect(),
    )
    .paginate(&state.db, page_size);
    let total = paginator.num_items().await?;
    let rows = paginator.fetch_page(page - 1).await?;

    // `find_also_related` is a LEFT join, so a holding whose card row is gone (e.g.
    // removed by a catalog re-import) comes back with `None` — skip it, exactly as
    // the summary/valuation reads do.
    let data: Vec<CollectionEntry> = rows
        .into_iter()
        .filter_map(|(item, card)| {
            card.map(|c| CollectionEntry {
                card: CardResponse::from(c),
                quantity: item.quantity,
                foil_quantity: item.foil_quantity,
            })
        })
        .collect();

    Ok(build_page(data, page, page_size, total))
}

/// The per-user owned-holdings base query: every `collection_items` row for one
/// `user_id` + `game`, left-joined to its `cards` row, optionally scoped to a set-code
/// slice. This encodes the collection's core per-user scoping invariant, so the list,
/// summary, and owned-sets reads all build on the one join + filter.
///
/// `set_codes` scopes to the joined card's `set_code`: `None` = the whole collection,
/// a single code = the per-set view, several codes = the include-related group view. An
/// empty slice would match nothing, but the scope resolver never produces one (a group
/// always contains at least the set itself).
pub(crate) fn owned_with_cards(
    user_id: i32,
    game: &str,
    set_codes: Option<&[String]>,
) -> SelectTwo<collection_item::Entity, card::Entity> {
    let mut query = CollectionItem::find()
        .find_also_related(Card)
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game));
    if let Some(codes) = set_codes {
        query = query.filter(card::Column::SetCode.is_in(codes.iter().map(String::as_str)));
    }
    query
}

/// The summary/sets narrow variant of [`owned_with_cards`]: the identical per-user
/// scope and LEFT JOIN, but selecting only the columns the folds read instead of the
/// wide card row. The landing endpoints re-fetch the whole collection on every mount
/// / edit / refocus, so on a large collection the projection is the difference
/// between shipping a handful of short columns and the full 60+-column card row per
/// holding (issue #413). Keep the filters in lock-step with [`owned_with_cards`].
pub(crate) fn owned_summary_rows(
    user_id: i32,
    game: &str,
    set_codes: Option<&[String]>,
) -> Selector<SelectModel<HoldingSummaryRow>> {
    let mut query = CollectionItem::find()
        .join(JoinType::LeftJoin, collection_item::Relation::Card.def())
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game));
    if let Some(codes) = set_codes {
        query = query.filter(card::Column::SetCode.is_in(codes.iter().map(String::as_str)));
    }
    narrow_summary_rows(
        query,
        collection_item::Column::Quantity,
        collection_item::Column::FoilQuantity,
    )
}

/// Build the collection-list query for a user + game: the [`owned_with_cards`] base
/// (per-user scope + optional set scope), plus the optional already-parsed search
/// condition, the copy-count filter (issue #677) and the chosen sort. Kept separate from
/// the handler so the join/filter/sort can be unit-tested against a seeded DB without an
/// `AppState`.
///
/// The search condition, the set scope, and the card sort touch only `cards` columns;
/// the `user_id` and `game` filters, the copy-count filter and the recency sort stay on
/// `collection_items` columns, so nothing is ambiguous across the join (both tables carry
/// a `game` column).
pub(crate) fn collection_query(
    user_id: i32,
    game: &str,
    set_codes: Option<&[String]>,
    search: Option<Condition>,
    copies: CopyFilter,
    sort: CollectionSort,
    dir: SortDir,
    dialect: Dialect,
) -> SelectTwo<collection_item::Entity, card::Entity> {
    let mut query = owned_with_cards(user_id, game, set_codes);
    if let Some(condition) = search {
        query = query.filter(condition);
    }
    query = copies.apply(query);
    match sort {
        // Newest change first (or oldest, if reversed), with a stable id tiebreaker
        // for deterministic paging.
        CollectionSort::Recent => query
            .order_by(collection_item::Column::UpdatedAt, dir.order())
            .order_by(collection_item::Column::Id, dir.order()),
        // Total copies owned (regular + foil), with a stable id tiebreaker for
        // deterministic paging. The copies expression names holdings-only columns, so
        // it stays unambiguous under the card join.
        CollectionSort::Quantity => query
            .order_by(copies_expr(), dir.order())
            .order_by(collection_item::Column::Id, dir.order()),
        CollectionSort::Card(field) => apply_card_sort(query, field, dir, false, dialect),
    }
}

/// Get collection summary
///
/// `GET /api/collection/{game}/summary` -> aggregate stats (distinct cards, total
/// copies, estimated USD value) for the signed-in user's collection in a game.
/// An optional `?set` scopes the stats to a single set (the per-set collection view);
/// `?include_related=true` with a set spans its whole group (root + related sub-sets),
/// so the header value matches the set / include-related collection browse view.
#[utoipa::path(
    get,
    path = "/api/collection/{game}/summary",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("set" = Option<String>, Query, description = "Optional set-code scope"),
        ("include_related" = Option<bool>, Query, description = "With `set`, span the set's whole group"),
    ),
    responses(
        (status = 200, description = "Aggregate stats for the user's collection.", body = CollectionSummary),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn collection_summary(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    Query(params): Query<SummaryParams>,
) -> Result<Json<CollectionSummary>, AppError> {
    require_game(&game)?;

    // Resolve the optional scope: one set, or its whole group under include-related, or
    // `None` for the whole collection — the same resolution the collection list uses, so
    // the value spans identical sets. Then aggregate over exactly those holdings.
    let set = params
        .set
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let set_codes =
        resolve_set_scope(&state, &game, set, params.include_related.unwrap_or(false)).await?;
    Ok(Json(
        summary(
            &state.db,
            user.id,
            &game,
            set_codes.as_deref(),
            params.bulk_threshold_cents(),
        )
        .await?,
    ))
}

/// Aggregate stats (distinct cards, total copies, estimated USD value) for a user's
/// collection in a game, optionally scoped. `set_codes = Some(codes)` scopes to those sets
/// (never empty — `resolve_set_scope` yields at least the scoped set); `None` spans the
/// whole collection. The fold itself is the shared [`summarize_holdings`] core: each
/// holding is left-joined to its card, so a holding whose card row is gone (a catalog
/// re-import) is skipped for **all three** stats — matching the collection list
/// (`list_collection`).
pub(crate) async fn summary(
    db: &sea_orm::DatabaseConnection,
    user_id: i32,
    game: &str,
    set_codes: Option<&[String]>,
    bulk_threshold_cents: i128,
) -> Result<CollectionSummary, AppError> {
    let rows = owned_summary_rows(user_id, game, set_codes).all(db).await?;
    Ok(summarize_holdings(&rows, bulk_threshold_cents))
}

/// Get collection card
///
/// `GET /api/collection/{game}/cards/{id}` -> how many copies of one card the user
/// owns (zeros when the card isn't in their collection). `id` is the external card
/// id; a `404` means the game or card is unknown.
#[utoipa::path(
    get,
    path = "/api/collection/{game}/cards/{id}",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("id" = String, Path, description = "External card id"),
    ),
    responses(
        (status = 200, description = "How many copies of the card the user owns (zeros if none).", body = CollectionQuantities),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game or card."),
    ),
)]
pub async fn get_collection_entry(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, id)): Path<(String, String)>,
) -> Result<Json<CollectionQuantities>, AppError> {
    require_game(&game)?;
    let card = load_card(&state, &game, &id).await?;
    let row = find_row(&state, user.id, &game, card.id).await?;
    Ok(Json(match row {
        Some(r) => CollectionQuantities {
            quantity: r.quantity,
            foil_quantity: r.foil_quantity,
        },
        None => CollectionQuantities {
            quantity: 0,
            foil_quantity: 0,
        },
    }))
}

/// Batch owned counts
///
/// `POST /api/collection/{game}/owned` -> the owned counts for the subset of the
/// given external card ids that the signed-in user actually owns, keyed by external
/// id. Cards the user doesn't own are absent from the map (so an all-unowned page
/// returns `{ "data": {} }`). This backs the owned-count badges overlaid on the
/// public browse grids without an N+1 of per-card lookups. `422` if more than
/// [`MAX_OWNED_IDS`] ids are requested at once.
#[utoipa::path(
    post,
    path = "/api/collection/{game}/owned",
    tag = "Collection",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
    ),
    request_body = OwnedCountsRequest,
    responses(
        (status = 200, description = "Owned counts for the requested ids the user actually owns, keyed by external id (unowned ids are absent, so an all-unowned request returns `{}`).", body = OwnedCountsResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "More than the allowed number of card ids were requested at once."),
    ),
)]
pub async fn owned_counts(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    JsonBody(payload): JsonBody<OwnedCountsRequest>,
) -> Result<Json<OwnedCountsResponse>, AppError> {
    require_game(&game)?;

    let external_ids = dedupe_ids(payload.ids);
    if external_ids.len() > MAX_OWNED_IDS {
        return Err(AppError::Validation(format!(
            "at most {MAX_OWNED_IDS} card ids may be looked up at once"
        )));
    }

    Ok(Json(
        owned_counts_map(&state, user.id, &game, external_ids).await?,
    ))
}

/// The owned-counts core, parameterised by `user_id` so both the authed handler above
/// and the public sharing handler (`crate::handlers::sharing::public::public_owned_counts`)
/// share the exact resolve + holdings query — only how `user_id` is resolved differs. The
/// caller is responsible for validating the id count against [`MAX_OWNED_IDS`]; this takes
/// an already-deduped id list (an empty one short-circuits to `{}`).
pub(crate) async fn owned_counts_map(
    state: &AppState,
    user_id: i32,
    game: &str,
    external_ids: Vec<String>,
) -> Result<OwnedCountsResponse, AppError> {
    if external_ids.is_empty() {
        return Ok(OwnedCountsResponse {
            data: HashMap::new(),
        });
    }

    // Resolve external -> internal ids for this game, keeping the reverse map so the
    // response can be keyed by the external id the client sent. Unknown ids just don't
    // appear here (and so never in the result).
    let external_by_internal: HashMap<i32, String> = Card::find()
        .select_only()
        .column(card::Column::Id)
        .column(card::Column::ExternalId)
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::ExternalId.is_in(external_ids))
        .into_tuple::<(i32, String)>()
        .all(&state.db)
        .await?
        .into_iter()
        .collect();
    if external_by_internal.is_empty() {
        return Ok(OwnedCountsResponse {
            data: HashMap::new(),
        });
    }

    // One query for the user's holdings among those cards; a card with no row is
    // simply not owned and contributes nothing to the map.
    let internal_ids: Vec<i32> = external_by_internal.keys().copied().collect();
    let rows = CollectionItem::find()
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game))
        .filter(collection_item::Column::CardId.is_in(internal_ids))
        .all(&state.db)
        .await?;

    let data: HashMap<String, CollectionQuantities> = rows
        .into_iter()
        .filter_map(|r| {
            external_by_internal.get(&r.card_id).map(|external_id| {
                (
                    external_id.clone(),
                    CollectionQuantities {
                        quantity: r.quantity,
                        foil_quantity: r.foil_quantity,
                    },
                )
            })
        })
        .collect();

    Ok(OwnedCountsResponse { data })
}
