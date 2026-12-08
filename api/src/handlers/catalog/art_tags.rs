//! Art-tag endpoints: the vocabulary lookup powering the advanced-search panel's
//! autocomplete and its "browse all tags" dialog (issue #140), plus the per-card
//! lookup behind the card page's "Artwork tags" panel. Tag data comes from the
//! ingested `art_tags` metadata table (`crate::scryfall::art_tags`); the search filter
//! itself (`art:`) is compiled by `crate::scryfall::search` against `card_art_tags`.
//!
//! The in-process cores here are shared with the MCP server's art tools
//! (`crate::mcp::tools::art_tags`): [`search_art_tags`] is the `q` lookup behind
//! [`list_art_tags`] (and `search_art_tags`), [`art_tags_by_slug`] the batched metadata read
//! behind [`card_art_tags`] (and `find_cards_by_art`'s tag check), and
//! [`cards_by_art_tags`] the "artwork carries every one of these tags" card read behind
//! `find_cards_by_art`.

use axum::{Json, extract::State};
use sea_orm::{
    ColumnTrait, Condition, EntityTrait, Order, QueryFilter, QueryOrder, QuerySelect, Select,
};
use serde::{Deserialize, Serialize};

use crate::db::Dialect;
use crate::entities::prelude::{ArtTag, CardArtTag};
use crate::entities::{art_tag, card, card_art_tag};
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{
    CardResponse, DataBody, SearchGroup, SortDir, SortField, apply_card_sort,
    every_word_matches_with, load_card, require_game, trim_query,
};
use crate::scryfall::search::{UniqueMode, art_tag_exists, cust_vals, escape_like};
use crate::state::AppState;

use super::{apply_unique, catalog_cards, indexed_name_like};

/// Default / max number of tag suggestions a `q` lookup returns. The max is higher
/// than the card-name autocomplete's: the tag browser's filter box also queries with
/// `q` and wants a fuller page of matches.
const DEFAULT_TAG_SUGGESTIONS: u64 = 10;
const MAX_TAG_SUGGESTIONS: u64 = 50;

/// Hard bound on the no-`q` full-vocabulary listing. Today's whole vocabulary is
/// ~10-11k tags (a few hundred KB of JSON, ETag/CDN-cached); the cap only exists so a
/// future runaway upstream vocabulary can't make this public route serve an unbounded
/// body. Burst cost is covered by the public catalog per-IP rate limiter the route
/// group already carries.
const FULL_LIST_MAX: u64 = 20_000;

/// One art tag: a community Tagger label describing what a card's artwork depicts.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ArtTagEntry {
    /// Canonical slug — the value the `art:` search filter matches (e.g. `squirrel`).
    pub slug: String,
    /// Human-readable name (e.g. `Squirrel`).
    pub label: String,
    /// Distinct artworks in the catalog matching this tag (hierarchy-expanded, so a
    /// parent tag counts its descendants' artworks too).
    pub count: i32,
    /// Optional community description of what the tag represents.
    pub description: Option<String>,
}

/// Query params for the art-tag lookup endpoint.
#[derive(Debug, Deserialize)]
pub struct ArtTagParams {
    /// Substring to match tag slugs/labels against (case-insensitively). Absent/blank
    /// returns the game's **full** tag list — the tag-browser payload.
    #[serde(default)]
    pub q: Option<String>,
    /// How many suggestions a `q` lookup returns, clamped to `[1, MAX_TAG_SUGGESTIONS]`.
    /// Absent = `DEFAULT_TAG_SUGGESTIONS`. Ignored without `q` (the full list has a
    /// natural bound: the tag vocabulary itself).
    #[serde(default)]
    pub limit: Option<u64>,
}

/// List art tags
///
/// `GET /api/games/{game}/art-tags?q=&limit=` -> art tags usable with the `art:`
/// search filter. With `q`: up to `limit` tags whose slug or label contains `q`
/// (case-insensitively), starts-with matches first, then by how many artworks match,
/// for the advanced-search autocomplete. Without `q`: the game's full tag list
/// ordered by slug — the tag-browser payload (a few thousand entries, ETag/CDN
/// cacheable). Tags whose artworks we don't store are absent (their count would be 0).
#[utoipa::path(
    get,
    path = "/api/games/{game}/art-tags",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("q" = Option<String>, Query, description = "Substring to match tag slugs/labels against (case-insensitive); blank/absent returns the full tag list"),
        ("limit" = Option<u64>, Query, description = "Max suggestions for a `q` lookup (clamped to [1, 50]); absent = 10; ignored without `q`"),
    ),
    responses(
        (status = 200, description = "Matching art tags (with `q`), or the game's full tag list (without).", body = DataBody<Vec<ArtTagEntry>>),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn list_art_tags(
    State(state): State<AppState>,
    Path(game): Path<String>,
    Query(params): Query<ArtTagParams>,
) -> Result<Json<DataBody<Vec<ArtTagEntry>>>, AppError> {
    require_game(&game)?;
    let data = match trim_query(params.q.as_deref()) {
        // No search term: the whole vocabulary, slug-ordered, for the tag browser.
        None => {
            let query = ArtTag::find()
                .filter(art_tag::Column::Game.eq(game.as_str()))
                .order_by_asc(art_tag::Column::Slug)
                .limit(FULL_LIST_MAX);
            collect_entries(&state, query).await?
        }
        Some(term) => {
            let limit = params
                .limit
                .unwrap_or(DEFAULT_TAG_SUGGESTIONS)
                .clamp(1, MAX_TAG_SUGGESTIONS);
            search_art_tags(&state, &game, term, limit).await?
        }
    };

    Ok(Json(DataBody { data }))
}

/// The `q` lookup core, shared by [`list_art_tags`] and the MCP `search_art_tags` tool: up
/// to `limit` of `game`'s tags whose slug or label contains `term` (case-insensitively),
/// starts-with matches first, then by how many artworks carry the tag, then by slug. `term`
/// arrives trimmed and non-empty; `limit` is the caller's own, already clamped.
pub(crate) async fn search_art_tags(
    state: &AppState,
    game: &str,
    term: &str,
    limit: u64,
) -> Result<Vec<ArtTagEntry>, AppError> {
    // Case-insensitive literal substring over slug OR label, metacharacters escaped (same
    // posture as the card-name autocomplete). `to_ascii_lowercase` matches SQLite's ASCII
    // `LOWER()`; the table is ~10k narrow rows, so a scan is fine on both backends.
    let escaped = escape_like(term).to_ascii_lowercase();
    let dialect = state.dialect();
    let matches = |pattern: &str| {
        cust_vals(
            dialect,
            "LOWER(slug) LIKE ? ESCAPE '\\'",
            [pattern.to_string()],
        )
        .or(cust_vals(
            dialect,
            "LOWER(label) LIKE ? ESCAPE '\\'",
            [pattern.to_string()],
        ))
    };
    // Boolean sort key: DESC puts matches first on both backends (Postgres orders
    // true > false; SQLite orders 1 > 0).
    let starts_with = matches(&format!("{escaped}%"));
    let query = ArtTag::find()
        .filter(art_tag::Column::Game.eq(game))
        .filter(matches(&format!("%{escaped}%")))
        .order_by(starts_with, Order::Desc)
        .order_by_desc(art_tag::Column::TaggingsCount)
        .order_by_asc(art_tag::Column::Slug)
        .limit(limit);
    collect_entries(state, query).await
}

/// Get a card's art tags
///
/// `GET /api/games/{game}/cards/{id}/art-tags` -> the Tagger art tags on this card's
/// **artwork**, most specific first. Tags key on `illustration_id`, so every printing
/// reusing the same painting returns the same list, and a card whose artwork we have no
/// identity for returns an empty list. The list is **hierarchy-expanded**, exactly like
/// the `art:` filter it mirrors: an artwork tagged `squirrel` also carries its ancestors
/// (`rodent`, `animal`, …), so every tag here provably matches the card. `404` if the
/// game or card id is unknown.
#[utoipa::path(
    get,
    path = "/api/games/{game}/cards/{id}/art-tags",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("id" = String, Path, description = "External card id"),
    ),
    responses(
        (status = 200, description = "The card artwork's tags, most specific first.", body = DataBody<Vec<ArtTagEntry>>),
        (status = 404, description = "Unknown game or card."),
    ),
)]
pub async fn card_art_tags(
    State(state): State<AppState>,
    Path((game, id)): Path<(String, String)>,
) -> Result<Json<DataBody<Vec<ArtTagEntry>>>, AppError> {
    require_game(&game)?;
    let card = load_card(&state, &game, &id).await?;

    // Art tags key on the artwork, not the printing; a card with no stored illustration
    // identity (an unillustrated token, a layout whose faces the mapper couldn't flatten)
    // can't have any.
    let Some(illustration_id) = card.illustration_id.as_deref() else {
        return Ok(Json(DataBody { data: Vec::new() }));
    };

    // Two narrow queries rather than a join: the mapping table carries no SeaORM relation
    // to `art_tags` (the slug is denormalized onto it precisely so the hot `art:` probe
    // needs no join), and an artwork carries tens of tags, not thousands.
    let slugs: Vec<String> = CardArtTag::find()
        .filter(card_art_tag::Column::Game.eq(game.as_str()))
        .filter(card_art_tag::Column::IllustrationId.eq(illustration_id))
        .select_only()
        .column(card_art_tag::Column::TagSlug)
        .into_tuple::<String>()
        .all(&state.db)
        .await?;
    if slugs.is_empty() {
        return Ok(Json(DataBody { data: Vec::new() }));
    }

    // A slug with no metadata row can't happen (both tables are swapped in one
    // transaction) and is dropped.
    Ok(Json(DataBody {
        data: art_tags_by_slug(&state, &game, slugs).await?,
    }))
}

/// The metadata of each of `slugs` that is one of `game`'s tags — one batched `IN` read —
/// **rarest first**: `count` is how many stored artworks carry the tag, so ascending puts the
/// specific labels (`goblin-shaman`) ahead of the broad ancestors (`creature`) they expanded
/// from, which is the order a reader wants (and what makes the card page's "show the first
/// few" cut keep the descriptive ones). A slug that is no tag is simply absent, which is how
/// the MCP `find_cards_by_art` tool tells an unknown slug from a real one. Shared by
/// [`card_art_tags`] and that tool.
pub(crate) async fn art_tags_by_slug(
    state: &AppState,
    game: &str,
    slugs: Vec<String>,
) -> Result<Vec<ArtTagEntry>, AppError> {
    if slugs.is_empty() {
        return Ok(Vec::new());
    }
    let query = ArtTag::find()
        .filter(art_tag::Column::Game.eq(game))
        .filter(art_tag::Column::Slug.is_in(slugs))
        .order_by_asc(art_tag::Column::TaggingsCount)
        .order_by_asc(art_tag::Column::Slug);
    collect_entries(state, query).await
}

/// The MCP `find_cards_by_art` core: `game`'s cards whose artwork carries **every** one of
/// `query.slugs` (already normalised — `scryfall::search::normalize_slug` — and non-empty),
/// in one of `query.set_codes` and matching `query.filter` when given, up to `query.limit`,
/// plus whether more matched. Two shapes, picked by `name`:
///
/// - **Without `name`** — "which paintings show this?": **one row per distinct artwork**,
///   most popular first. Each row is *one example printing* of that artwork (the
///   `unique:art` fold's pick — SQLite's group representative, Postgres's lowest id — not a
///   chosen one); a caller wanting every printing that carries the art asks again with the
///   card's name.
/// - **With `name`** (every whitespace-separated word must be in the card's name) — "which
///   printings of this card show this?": **every** matching printing, unfolded, newest
///   release first. The name already narrows to a card or two, so the rows are the answer
///   rather than a sample, and `limit` + `has_more` still bound them.
///
/// No new SQL — every piece is an existing seam: the base is [`catalog_cards`] (a folded
/// foil-★ variant is never a result, as in every grid); each tag is the `art:` leaf's own
/// probe ([`art_tag_exists`] — one seam for the leaf and the index it rides, and
/// hierarchy-expanded at ingest, so a parent tag matches its descendants' artworks); the
/// name is the every-word rule ([`every_word_matches_with`]) spelled through
/// [`indexed_name_like`] so it rides the trigram index; the set is a bound `set_code IN (…)`
/// the `(game, set_code, …)` indexes answer; the filter is the listing's own compiled `q`
/// condition; the per-artwork fold — run over the already-narrowed rows — is
/// `unique:art` ([`apply_unique`]); and the row order is a listing sort through
/// [`apply_card_sort`] — [`SortField::Edhrec`] ascending without `name` (unranked last), or
/// [`SortField::Released`] descending with it (undated last) — each ending name, then id,
/// so the row order is deterministic. `has_more` is one row of over-fetch
/// ([`SearchGroup::from_overfetch`]), never a `COUNT(*)`; the fold and sort still cover
/// every matching row.
///
/// Art tags key on `illustration_id`, which the ingest takes from a multi-faced card's
/// front face, so such a card matches by its front-face art only. The probe binds the MTG
/// game id (the only game with art tags), so another game simply answers no cards.
pub(crate) async fn cards_by_art_tags(
    state: &AppState,
    game: &str,
    query: ArtCardsQuery<'_>,
) -> Result<SearchGroup<CardResponse>, AppError> {
    let limit = query.limit;
    let rows = cards_by_art_tags_query(game, query, state.dialect())?
        .all(&state.db)
        .await?;
    let data: Vec<CardResponse> = rows.into_iter().map(CardResponse::from).collect();
    Ok(SearchGroup::from_overfetch(data, limit))
}

/// What [`cards_by_art_tags`] is asked: the tags every row's artwork must carry, plus the
/// optional narrowings, all ANDed.
pub(crate) struct ArtCardsQuery<'a> {
    /// Normalised (`scryfall::search::normalize_slug`), non-empty art-tag slugs.
    pub slugs: &'a [String],
    /// Words the card's name must all contain; selects the unfolded, newest-first shape.
    pub name: Option<&'a str>,
    /// Set codes a row's set must be one of — already resolved and bounded by the caller
    /// (`handlers::shared::sets_named_by_term`), bound as one `set_code IN (…)`.
    pub set_codes: Option<&'a [String]>,
    /// An extra row condition in the listing's grammar, compiled by
    /// [`super::compile_card_filter`] (directives refused there).
    pub filter: Option<Condition>,
    /// Rows to return; one more is fetched for `has_more`.
    pub limit: usize,
}

/// The query behind [`cards_by_art_tags`], with one row of over-fetch.
fn cards_by_art_tags_query(
    game: &str,
    query: ArtCardsQuery<'_>,
    dialect: Dialect,
) -> Result<Select<card::Entity>, AppError> {
    if query.slugs.is_empty() {
        // Zero tags would be "every card": never what a caller means.
        return Err(AppError::Validation(
            "at least one art tag is required".to_string(),
        ));
    }
    // One flat AND (never a `.filter()` chain per tag — see `every_word_matches`).
    let mut filter = Condition::all();
    for slug in query.slugs {
        filter = filter.add(art_tag_exists(dialect, slug));
    }
    if let Some(codes) = query.set_codes {
        filter = filter.add(card::Column::SetCode.is_in(codes.iter().cloned()));
    }
    if let Some(extra) = query.filter {
        filter = filter.add(extra);
    }
    // Every narrowing is in `filter` before the fold below, so the fold's example printing
    // is one that satisfies all of them (SQLite groups the filtered rows; Postgres's MIN(id)
    // subquery clones the filtered query).
    let name = query.name.map(str::trim).filter(|name| !name.is_empty());
    let rows = match name {
        // Every printing of the named card(s) that carries the art, newest first.
        Some(name) => {
            filter = filter.add(every_word_matches_with(name, |pattern| {
                indexed_name_like(dialect, pattern)
            })?);
            apply_card_sort(
                catalog_cards(game).filter(filter),
                SortField::Released,
                SortDir::Desc,
                false,
                dialect,
            )
        }
        // One example printing per artwork, most popular first.
        None => apply_card_sort(
            apply_unique(
                catalog_cards(game).filter(filter),
                Some(UniqueMode::Art),
                dialect,
            ),
            SortField::Edhrec,
            SortDir::Asc,
            false,
            dialect,
        ),
    };
    Ok(rows.limit(query.limit as u64 + 1))
}

/// Run an already-filtered/ordered `art_tags` select, selecting just the wire columns.
async fn collect_entries(
    state: &AppState,
    query: sea_orm::Select<art_tag::Entity>,
) -> Result<Vec<ArtTagEntry>, AppError> {
    Ok(query
        .select_only()
        .column(art_tag::Column::Slug)
        .column(art_tag::Column::Label)
        .column(art_tag::Column::TaggingsCount)
        .column(art_tag::Column::Description)
        .into_tuple::<(String, String, i32, Option<String>)>()
        .all(&state.db)
        .await?
        .into_iter()
        .map(|(slug, label, count, description)| ArtTagEntry {
            slug,
            label,
            count,
            description,
        })
        .collect())
}
