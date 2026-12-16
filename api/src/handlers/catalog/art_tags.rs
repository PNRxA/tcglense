//! Art-tag endpoints: the vocabulary lookup powering the advanced-search panel's
//! autocomplete and its "browse all tags" dialog (issue #140), plus the per-card
//! lookup behind the card page's "Artwork tags" panel. Tag data comes from the
//! ingested `art_tags` metadata table (`crate::scryfall::tags`); the search filter
//! itself (`art:`) is compiled by `crate::scryfall::search` against `card_art_tags`.
//!
//! The `q` lookup behind [`list_art_tags`] is the in-process core [`search_art_tags`], shared
//! with the MCP server's `search_art_tags` tool (`crate::mcp::tools::art_tags`). Every
//! body here is the kind-generic core in [`super::tags`] (shared with the oracle-tag twin,
//! `super::oracle_tags`) over [`ArtTags`], mapped onto [`ArtTagEntry`].

use axum::{Json, extract::State};
use serde::Serialize;

use super::tags::{TagListing, TagParams, TagRow, card_tags, list_tags, search_tags};
use crate::entities::card;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{DataBody, load_card, require_game};
use crate::scryfall::tags::ArtTags;
use crate::state::AppState;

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

impl From<TagRow> for ArtTagEntry {
    fn from(row: TagRow) -> Self {
        Self {
            slug: row.slug,
            label: row.label,
            count: row.count,
            description: row.description,
        }
    }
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
        ("limit" = Option<u64>, Query, description = "Max suggestions for a `q` lookup (clamped to [1, 50]); absent = 10; ignored without `q` and in browse mode"),
        ("sort" = Option<String>, Query, description = "Browse mode: `count` (default; ties by slug) or `name` (slug order). Any of `sort`/`dir`/`page`/`page_size` switches the answer to a `Page` (with `total`), `q` then filtering instead of ranking"),
        ("dir" = Option<String>, Query, description = "Browse mode: `asc` / `desc`; absent = `desc` for `count`, `asc` for `name`"),
        ("page" = Option<u64>, Query, description = "Browse mode: 1-based page (absent = 1)"),
        ("page_size" = Option<u64>, Query, description = "Browse mode: rows per page, clamped to [1, 200]; absent = 60"),
    ),
    responses(
        (status = 200, description = "Matching art tags (with `q`), the game's full tag list (without), or one page in browse mode.", body = TagListing<ArtTagEntry>),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "Unknown `sort` or `dir` (browse mode)."),
    ),
)]
pub async fn list_art_tags(
    State(state): State<AppState>,
    Path(game): Path<String>,
    Query(params): Query<TagParams>,
) -> Result<Json<TagListing<ArtTagEntry>>, AppError> {
    require_game(&game)?;
    Ok(Json(
        list_tags::<ArtTags, ArtTagEntry>(&state, &game, &params).await?,
    ))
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
    Ok(into_entries(
        search_tags::<ArtTags>(state, game, term, limit).await?,
    ))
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
    let data = card_art_tag_list(&state, &game, &card).await?;
    Ok(Json(DataBody { data }))
}

/// The `/cards/{id}/art-tags` core: the Tagger tags on `card`'s artwork in `game`, rarest
/// (most specific) first. Shared by [`card_art_tags`] and the MCP `get_card` tool; the
/// caller has validated the game and loaded `card` ([`load_card`]).
pub(crate) async fn card_art_tag_list(
    state: &AppState,
    game: &str,
    card: &card::Model,
) -> Result<Vec<ArtTagEntry>, AppError> {
    Ok(into_entries(card_tags::<ArtTags>(state, game, card).await?))
}

fn into_entries(rows: Vec<TagRow>) -> Vec<ArtTagEntry> {
    rows.into_iter().map(ArtTagEntry::from).collect()
}
