//! Catalog card endpoints: the all-cards list (search + paginate), one card's full
//! detail, and a card's other printings.

use std::collections::HashMap;

use axum::{Json, extract::State};
use sea_orm::{
    ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Select,
};

use crate::entities::card;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{
    CardDetailResponse, CardResponse, DataBody, Page, SearchGroup, SortField, apply_card_sort,
    build_page, load_card, require_game, trim_query,
};
use crate::state::AppState;

use super::{
    ListParams, NameSuggestParams, apply_search, apply_unique, card_name_search_query,
    catalog_cards, name_suggestions_query, prints_query,
};

/// Default / max number of name suggestions the autocomplete endpoint returns.
const DEFAULT_NAME_SUGGESTIONS: u64 = 10;
const MAX_NAME_SUGGESTIONS: u64 = 25;
/// Default / max rows the card preview returns — a handful, by definition: a caller
/// that wants more than a glimpse pages the listing.
pub(crate) const DEFAULT_PREVIEW_ROWS: u64 = 8;
pub(crate) const MAX_PREVIEW_ROWS: u64 = 25;

/// List cards
///
/// `GET /api/games/{game}/cards` -> all cards (optional `q` search), by name.
#[utoipa::path(
    get,
    path = "/api/games/{game}/cards",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("page" = Option<u64>, Query, description = "1-based page number"),
        ("page_size" = Option<u64>, Query, description = "Rows per page (clamped)"),
        ("q" = Option<String>, Query, description = "Optional Scryfall-style search filter (name substrings plus `c:`, `t:`, `r:`, …)"),
        ("name" = Option<String>, Query, description = "Optional exact-name filter (matched literally)"),
        ("sort" = Option<String>, Query, description = "Sort key (`name`/`number`/`rarity`/`released`/`cmc`/`price`)"),
        ("dir" = Option<String>, Query, description = "Sort direction (`asc`/`desc`)"),
    ),
    responses(
        (status = 200, description = "A page of matching cards.", body = Page<CardResponse>),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "Malformed search query or sort."),
    ),
)]
pub async fn list_cards(
    State(state): State<AppState>,
    Path(game): Path<String>,
    Query(params): Query<ListParams>,
) -> Result<Json<Page<CardResponse>>, AppError> {
    let game_meta = require_game(&game)?;
    let (page, page_size) = params.page_and_size();

    let query = all_cards_query(&game, game_meta, &params, state.dialect())?;
    let paginator = query.paginate(&state.db, page_size);

    let total = paginator.num_items().await?;
    let rows = paginator.fetch_page(page - 1).await?;
    let data: Vec<CardResponse> = rows.into_iter().map(CardResponse::from).collect();
    Ok(Json(build_page(data, page, page_size, total)))
}

/// Preview cards
///
/// `GET /api/games/{game}/cards/preview?q&name&sort&dir&limit` -> the first `limit` rows
/// of the same search [`list_cards`] pages through, **without a total**.
///
/// A [`Page`]'s `total` is a `COUNT(*)` over every match — a second full pass over the
/// filter — that a caller showing "a few cards" never reads. The keyword glossary's example
/// panel is that caller (`kw:"Flying"`, eight cards, priciest first), and its count alone
/// was a 5 s scan of the whole `cards` heap on prod, for a number that only ever appeared
/// in a button label. This read is the listing's own query — built by [`all_cards_query`],
/// so a filter or sort added to the listing is automatically here too, and the preview is
/// provably the grid's first rows — fetched with one row of over-fetch so `has_more` is
/// honest without counting (the universal search's [`SearchGroup`] contract). A caller
/// that needs the total, or page two, uses the listing.
#[utoipa::path(
    get,
    path = "/api/games/{game}/cards/preview",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("q" = Option<String>, Query, description = "Optional Scryfall-style search filter, exactly as on the listing"),
        ("name" = Option<String>, Query, description = "Optional exact-name filter (matched literally)"),
        ("sort" = Option<String>, Query, description = "Sort key (`name`/`number`/`rarity`/`released`/`cmc`/`price`)"),
        ("dir" = Option<String>, Query, description = "Sort direction (`asc`/`desc`)"),
        ("limit" = Option<u64>, Query, description = "Rows to return (clamped to [1, 25]); absent = 8"),
    ),
    responses(
        (status = 200, description = "The first rows of the matching cards, plus whether more matched.", body = SearchGroup<CardResponse>),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "Malformed search query or sort."),
    ),
)]
pub async fn preview_cards(
    State(state): State<AppState>,
    Path(game): Path<String>,
    Query(params): Query<ListParams>,
) -> Result<Json<SearchGroup<CardResponse>>, AppError> {
    let game_meta = require_game(&game)?;
    let limit = params
        .limit
        .unwrap_or(DEFAULT_PREVIEW_ROWS)
        .clamp(1, MAX_PREVIEW_ROWS);

    let rows = all_cards_query(&game, game_meta, &params, state.dialect())?
        .limit(limit + 1)
        .all(&state.db)
        .await?;
    let data: Vec<CardResponse> = rows.into_iter().map(CardResponse::from).collect();
    Ok(Json(SearchGroup::from_overfetch(data, limit as usize)))
}

/// The all-cards listing's filtered + sorted query, without pagination.
///
/// Shared by [`list_cards`], [`preview_cards`] and the plain-text export
/// ([`super::export::export_cards`]) so "export these results" / "the first few of these
/// results" is provably the *same* search as the grid the visitor is looking at — a filter
/// or sort added to one is automatically in the others. Only the page/row limit differs
/// between the callers.
pub(super) fn all_cards_query(
    game: &str,
    game_meta: &crate::catalog::Game,
    params: &ListParams,
    dialect: crate::db::Dialect,
) -> Result<Select<card::Entity>, AppError> {
    let query = catalog_cards(game);
    let (mut query, shape) = apply_search(query, game_meta, params, dialect)?;
    // Optional exact-name scope (the quick-add "printings of this name" step): an
    // equality bind, so a name full of punctuation/quotes matches literally and
    // there's no injection surface. ANDed with any `q`.
    if let Some(name) = params.exact_name() {
        query = query.filter(card::Column::Name.eq(name));
    }
    let (sort, dir) = params.sort_spec_with(SortField::Name, shape.order, shape.direction)?;
    let query = apply_unique(query, shape.unique, dialect);
    Ok(apply_card_sort(query, sort, dir, false, dialect))
}

/// List card names
///
/// `GET /api/games/{game}/card-names?q=&limit=` -> up to `limit` **distinct** card
/// names in the game whose name contains `q` (case-insensitively), with names that
/// *start* with `q` surfaced first, then alphabetically. Powers the collection
/// quick-add autocomplete (one hint per unique name). A blank/absent `q` returns an
/// empty list — there's nothing to suggest yet.
#[utoipa::path(
    get,
    path = "/api/games/{game}/card-names",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("q" = Option<String>, Query, description = "Substring to match card names against (case-insensitive); blank/absent yields an empty list"),
        ("limit" = Option<u64>, Query, description = "Max suggestions to return (clamped to [1, 25]); absent = 10"),
    ),
    responses(
        (status = 200, description = "Up to `limit` distinct matching card names, starts-with matches first.", body = DataBody<Vec<String>>),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn card_names(
    State(state): State<AppState>,
    Path(game): Path<String>,
    Query(params): Query<NameSuggestParams>,
) -> Result<Json<DataBody<Vec<String>>>, AppError> {
    require_game(&game)?;
    let Some(term) = trim_query(params.q.as_deref()) else {
        return Ok(Json(DataBody { data: Vec::new() }));
    };
    let limit = params
        .limit
        .unwrap_or(DEFAULT_NAME_SUGGESTIONS)
        .clamp(1, MAX_NAME_SUGGESTIONS);

    let names: Vec<String> = name_suggestions_query(&game, term, limit, state.dialect())
        .into_tuple::<String>()
        .all(&state.db)
        .await?;

    Ok(Json(DataBody { data: names }))
}

/// The universal search's card leg (`GET /api/games/{game}/search`, see
/// [`crate::handlers::search`]): up to `limit` distinct card names matching `term`, each
/// as the full card payload of one representative printing, plus whether more matched.
/// The query is [`card_name_search_query`]; this runs it with one row of over-fetch so the
/// group can say `has_more` without a `COUNT(*)`. The game is the caller's to validate, and
/// `set_names` is the game's set map the handler already loaded for the other legs — the
/// card leg reads it to let a word name a printing's set (issue #709).
pub(crate) async fn search_cards(
    state: &AppState,
    game: &str,
    term: &str,
    limit: usize,
    set_names: &HashMap<String, String>,
) -> Result<SearchGroup<CardResponse>, AppError> {
    let rows = card_name_search_query(game, term, limit as u64 + 1, state.dialect(), set_names)?
        .all(&state.db)
        .await?;
    let data: Vec<CardResponse> = rows.into_iter().map(CardResponse::from).collect();
    Ok(SearchGroup::from_overfetch(data, limit))
}

/// Get card
///
/// `GET /api/games/{game}/cards/{id}` -> one card's full detail: the shared `Card` shape
/// every listing carries plus the print + collector details only this route exposes
/// (artist, flavour text, finishes, frame, Reserved List, defense, … — issue #673).
#[utoipa::path(
    get,
    path = "/api/games/{game}/cards/{id}",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("id" = String, Path, description = "External card id"),
    ),
    responses(
        (status = 200, description = "The card's full detail: every `Card` field plus the print details (artist, flavour text, finishes, frame, Reserved List, defense, ranks).", body = CardDetailResponse),
        (status = 404, description = "Unknown game or card."),
    ),
)]
pub async fn get_card(
    State(state): State<AppState>,
    Path((game, id)): Path<(String, String)>,
) -> Result<Json<CardDetailResponse>, AppError> {
    require_game(&game)?;
    let card = load_card(&state, &game, &id).await?;
    // The foil-★ variants folded onto this row (`folded_onto_id`, the `m..076` partial index
    // — ~500 rows catalog-wide): their finishes and foil-treatment tags are unioned into the
    // response, since the star is hidden from every listing and its foil price already
    // rides this card. The spelled-out `IS NOT NULL` keeps SQLite on that partial index
    // (see `foil_variants::has_folded_foil_variant`). Two narrow columns, never the row.
    let folded: Vec<(Option<String>, Option<String>)> = card::Entity::find()
        .select_only()
        .column(card::Column::Finishes)
        .column(card::Column::PromoTypes)
        .filter(card::Column::FoldedOntoId.is_not_null())
        .filter(card::Column::FoldedOntoId.eq(card.id))
        .order_by_asc(card::Column::Id)
        .into_tuple()
        .all(&state.db)
        .await?;
    Ok(Json(
        CardDetailResponse::from(card).with_folded_variants(folded),
    ))
}

/// List card printings
///
/// `GET /api/games/{game}/cards/{id}/prints` -> this card's **other** printings:
/// every card sharing its gameplay identity (Scryfall `oracle_id`) in the same
/// game, excluding the card itself, newest printing first (capped at `MAX_PAGE_SIZE`).
/// `404` if the game or card id is unknown; an empty `{ "data": [] }` when the card
/// has no other printings (or carries no `oracle_id`, so its siblings can't be
/// identified — e.g. reversible cards, whose `oracle_id` lives only per-face).
#[utoipa::path(
    get,
    path = "/api/games/{game}/cards/{id}/prints",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("id" = String, Path, description = "External card id"),
    ),
    responses(
        (status = 200, description = "The card's other printings (newest first).", body = DataBody<Vec<CardResponse>>),
        (status = 404, description = "Unknown game or card."),
    ),
)]
pub async fn card_prints(
    State(state): State<AppState>,
    Path((game, id)): Path<(String, String)>,
) -> Result<Json<DataBody<Vec<CardResponse>>>, AppError> {
    require_game(&game)?;
    let card = load_card(&state, &game, &id).await?;
    let data = other_printings(&state, &game, &card).await?;
    Ok(Json(DataBody { data }))
}

/// The `/prints` core: `card`'s **other** printings in `game` (newest first, capped at
/// `MAX_PAGE_SIZE`), shared by [`card_prints`] and the MCP `list_printings` tool. Without
/// an `oracle_id` there's no key to find sibling printings by, so the card has no listable
/// other printings.
pub(crate) async fn other_printings(
    state: &AppState,
    game: &str,
    card: &card::Model,
) -> Result<Vec<CardResponse>, AppError> {
    Ok(match card.oracle_id.as_deref().filter(|s| !s.is_empty()) {
        None => Vec::new(),
        Some(oracle_id) => prints_query(game, oracle_id, card.id)
            .all(&state.db)
            .await?
            .into_iter()
            .map(CardResponse::from)
            .collect(),
    })
}
