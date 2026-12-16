//! Oracle-tag endpoints (issue #760): the vocabulary lookup behind the `otag:` /
//! `function:` search filters — "which Tagger tag means *ramp*?" — plus the per-card read
//! of the tags on a card. Tag data comes from the ingested `oracle_tags` metadata table
//! (`crate::scryfall::tags`, the art-tag engine over [`OracleTags`]); the search filter
//! itself is compiled by `crate::scryfall::search` against `card_oracle_tags`.
//!
//! The twin of `super::art_tags`, over the same kind-generic cores in [`super::tags`]:
//! same params, caps, ordering and cache group. The `pub(crate)` cores
//! [`search_oracle_tags`] / [`card_oracle_tag_list`] are the in-process entry points for
//! callers outside HTTP (the MCP server). The DTO is its own: an oracle tag's `count` is
//! of **cards** (gameplay identities), where an art tag's is of artworks.

use axum::{Json, extract::State};
use serde::Serialize;

use super::tags::{TagListing, TagParams, TagRow, card_tags, list_tags, search_tags};
use crate::entities::card;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{DataBody, load_card, require_game};
use crate::scryfall::tags::OracleTags;
use crate::state::AppState;

/// One oracle tag: a community Tagger label describing what a card *does* (its function —
/// `ramp`, `spot-removal`, `card-draw`, …).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct OracleTagEntry {
    /// Canonical slug — the value the `otag:` / `function:` search filter matches (e.g.
    /// `spot-removal`).
    pub slug: String,
    /// Human-readable name (e.g. `spot removal`; Tagger's oracle labels are mostly
    /// lowercase).
    pub label: String,
    /// Distinct **cards** in the catalog matching this tag — gameplay identities, not
    /// printings, since oracle tags key on the oracle id every printing shares
    /// (hierarchy-expanded, so a parent tag counts its descendants' cards too).
    pub count: i32,
    /// Optional community description of what the tag represents.
    pub description: Option<String>,
}

impl From<TagRow> for OracleTagEntry {
    fn from(row: TagRow) -> Self {
        Self {
            slug: row.slug,
            label: row.label,
            count: row.count,
            description: row.description,
        }
    }
}

/// List oracle tags
///
/// `GET /api/games/{game}/oracle-tags?q=&limit=` -> oracle (function) tags usable with
/// the `otag:` / `oracletag:` / `function:` search filters. With `q`: up to `limit` tags
/// whose slug or label contains `q` (case-insensitively), starts-with matches first, then
/// by how many cards match. Without `q`: the game's full tag list ordered by slug — the
/// tag-browser payload (a few thousand entries, ETag/CDN cacheable). Tags whose cards we
/// don't store are absent (their count would be 0).
#[utoipa::path(
    get,
    path = "/api/games/{game}/oracle-tags",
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
        (status = 200, description = "Matching oracle tags (with `q`), the game's full tag list (without), or one page in browse mode.", body = TagListing<OracleTagEntry>),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "Unknown `sort` or `dir` (browse mode)."),
    ),
)]
pub async fn list_oracle_tags(
    State(state): State<AppState>,
    Path(game): Path<String>,
    Query(params): Query<TagParams>,
) -> Result<Json<TagListing<OracleTagEntry>>, AppError> {
    require_game(&game)?;
    Ok(Json(
        list_tags::<OracleTags, OracleTagEntry>(&state, &game, &params).await?,
    ))
}

/// The `q` lookup core, shared by [`list_oracle_tags`] and in-process callers (the MCP
/// server): up to `limit` of `game`'s oracle tags whose slug or label contains `term`
/// (case-insensitively), starts-with matches first, then by how many cards carry the tag,
/// then by slug. `term` arrives trimmed and non-empty; `limit` is the caller's own,
/// already clamped.
pub(crate) async fn search_oracle_tags(
    state: &AppState,
    game: &str,
    term: &str,
    limit: u64,
) -> Result<Vec<OracleTagEntry>, AppError> {
    Ok(into_entries(
        search_tags::<OracleTags>(state, game, term, limit).await?,
    ))
}

/// Get a card's oracle tags
///
/// `GET /api/games/{game}/cards/{id}/oracle-tags` -> the Tagger oracle (function) tags on
/// this **card**, most specific first. Tags key on `oracle_id`, so every printing of the
/// card returns the same list, and a card with no gameplay identity returns an empty
/// list. The list is **hierarchy-expanded**, exactly like the `otag:` filter it mirrors: a
/// card tagged `spot-removal` also carries its ancestors (`removal`, …), so every tag here
/// provably matches the card. `404` if the game or card id is unknown.
#[utoipa::path(
    get,
    path = "/api/games/{game}/cards/{id}/oracle-tags",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("id" = String, Path, description = "External card id"),
    ),
    responses(
        (status = 200, description = "The card's oracle tags, most specific first.", body = DataBody<Vec<OracleTagEntry>>),
        (status = 404, description = "Unknown game or card."),
    ),
)]
pub async fn card_oracle_tags(
    State(state): State<AppState>,
    Path((game, id)): Path<(String, String)>,
) -> Result<Json<DataBody<Vec<OracleTagEntry>>>, AppError> {
    require_game(&game)?;
    let card = load_card(&state, &game, &id).await?;
    let data = card_oracle_tag_list(&state, &game, &card).await?;
    Ok(Json(DataBody { data }))
}

/// The `/cards/{id}/oracle-tags` core: the Tagger oracle tags on `card`'s gameplay
/// identity in `game`, rarest (most specific) first. Shared by [`card_oracle_tags`] and
/// in-process callers (the MCP `get_card` tool); the caller has validated the game and
/// loaded `card` ([`load_card`]).
pub(crate) async fn card_oracle_tag_list(
    state: &AppState,
    game: &str,
    card: &card::Model,
) -> Result<Vec<OracleTagEntry>, AppError> {
    Ok(into_entries(
        card_tags::<OracleTags>(state, game, card).await?,
    ))
}

fn into_entries(rows: Vec<TagRow>) -> Vec<OracleTagEntry> {
    rows.into_iter().map(OracleTagEntry::from).collect()
}
