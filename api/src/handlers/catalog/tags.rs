//! The shared cores behind both Tagger tag surfaces — art tags (`art_tags.rs`, issue
//! #140) and oracle tags (`oracle_tags.rs`, issue #760): the vocabulary lookup (`?q=`, or
//! the whole slug-ordered list without one) and the per-card read. Each is written once
//! over [`TagKind`], whose two tables share one shape; the kind's own file wraps a core in
//! its route and maps [`TagRow`] onto its wire DTO (whose `count` means artworks for one
//! kind and cards for the other, so the DTOs stay separate).

use sea_orm::{ColumnTrait, EntityTrait, Order, QueryFilter, QueryOrder, QuerySelect, Select};
use serde::Deserialize;

use crate::entities::card;
use crate::error::AppError;
use crate::scryfall::search::{cust_vals, escape_like};
use crate::scryfall::tags::TagKind;
use crate::state::AppState;

/// Default / max number of tag suggestions a `q` lookup returns. The max is higher
/// than the card-name autocomplete's: the tag browser's filter box also queries with
/// `q` and wants a fuller page of matches.
const DEFAULT_TAG_SUGGESTIONS: u64 = 10;
const MAX_TAG_SUGGESTIONS: u64 = 50;

/// Hard bound on the no-`q` full-vocabulary listing. Today's whole vocabulary is
/// ~10-11k art tags / ~4.6k oracle tags (a few hundred KB of JSON, ETag/CDN-cached); the
/// cap only exists so a future runaway upstream vocabulary can't make this public route
/// serve an unbounded body. Burst cost is covered by the public catalog per-IP rate
/// limiter the route group already carries.
const FULL_LIST_MAX: u64 = 20_000;

/// One tag row as both kinds' tables store it — mapped onto each kind's wire DTO.
pub(super) struct TagRow {
    pub slug: String,
    pub label: String,
    /// Distinct stored targets (artworks / cards) carrying the tag, hierarchy-expanded.
    pub count: i32,
    pub description: Option<String>,
}

/// Query params for the tag lookup endpoints (`/art-tags`, `/oracle-tags`).
#[derive(Debug, Deserialize)]
pub struct TagParams {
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

/// The `limit` a `q` lookup runs with: the caller's, clamped to `[1, MAX_TAG_SUGGESTIONS]`,
/// or `DEFAULT_TAG_SUGGESTIONS` when absent.
pub(super) fn suggestion_limit(params: &TagParams) -> u64 {
    params
        .limit
        .unwrap_or(DEFAULT_TAG_SUGGESTIONS)
        .clamp(1, MAX_TAG_SUGGESTIONS)
}

/// The no-`q` listing: the game's whole `K` vocabulary, slug-ordered — the tag-browser
/// payload.
pub(super) async fn all_tags<K: TagKind>(
    state: &AppState,
    game: &str,
) -> Result<Vec<TagRow>, AppError> {
    let cols = K::tag_columns();
    let query = K::Tag::find()
        .filter(cols.game.eq(game))
        .order_by_asc(cols.slug)
        .limit(FULL_LIST_MAX);
    collect_rows::<K>(state, query).await
}

/// The `q` lookup core: up to `limit` of `game`'s `K` tags whose slug or label contains
/// `term` (case-insensitively), starts-with matches first, then by how many targets carry
/// the tag, then by slug. `term` arrives trimmed and non-empty; `limit` is the caller's
/// own, already clamped.
pub(super) async fn search_tags<K: TagKind>(
    state: &AppState,
    game: &str,
    term: &str,
    limit: u64,
) -> Result<Vec<TagRow>, AppError> {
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
    let cols = K::tag_columns();
    let query = K::Tag::find()
        .filter(cols.game.eq(game))
        .filter(matches(&format!("%{escaped}%")))
        .order_by(starts_with, Order::Desc)
        .order_by_desc(cols.count)
        .order_by_asc(cols.slug)
        .limit(limit);
    collect_rows::<K>(state, query).await
}

/// The per-card core: the `K` tags on `card`'s join id (its artwork / gameplay identity)
/// in `game`, rarest (most specific) first. The caller has validated the game and loaded
/// `card`.
pub(super) async fn card_tags<K: TagKind>(
    state: &AppState,
    game: &str,
    card: &card::Model,
) -> Result<Vec<TagRow>, AppError> {
    // Tags key on the artwork / gameplay identity, not the printing; a card with no stored
    // join id (an unillustrated token, a layout whose faces the mapper couldn't flatten, a
    // card Scryfall gives no oracle id) can't have any.
    let Some(target) = K::card_target(card) else {
        return Ok(Vec::new());
    };

    // Two narrow queries rather than a join: the mapping table carries no SeaORM relation
    // to the metadata table (the slug is denormalized onto it precisely so the hot search
    // probe needs no join), and a target carries tens of tags, not thousands. The first
    // rides the mapping's covering `(game, <join id>, tag_slug)` index.
    let mapping = K::mapping_columns();
    let slugs: Vec<String> = K::Mapping::find()
        .filter(mapping.game.eq(game))
        .filter(mapping.target.eq(target))
        .select_only()
        .column(mapping.tag_slug)
        .into_tuple::<String>()
        .all(&state.db)
        .await?;
    if slugs.is_empty() {
        return Ok(Vec::new());
    }

    // Rarest tag first: `count` is how many stored targets carry the tag, so ascending
    // puts the specific labels (`goblin-shaman`, `spot-removal`) ahead of the broad
    // ancestors (`creature`, `removal`) they expanded from — which is the order a reader
    // wants, and the order that makes the page's "show the first few" cut keep the
    // descriptive ones. A slug with no metadata row can't happen (both tables are swapped
    // in one transaction) and is dropped.
    let cols = K::tag_columns();
    let query = K::Tag::find()
        .filter(cols.game.eq(game))
        .filter(cols.slug.is_in(slugs))
        .order_by_asc(cols.count)
        .order_by_asc(cols.slug);

    collect_rows::<K>(state, query).await
}

/// Run an already-filtered/ordered metadata select, selecting just the wire columns.
async fn collect_rows<K: TagKind>(
    state: &AppState,
    query: Select<K::Tag>,
) -> Result<Vec<TagRow>, AppError> {
    let cols = K::tag_columns();
    Ok(query
        .select_only()
        .column(cols.slug)
        .column(cols.label)
        .column(cols.count)
        .column(cols.description)
        .into_tuple::<(String, String, i32, Option<String>)>()
        .all(&state.db)
        .await?
        .into_iter()
        .map(|(slug, label, count, description)| TagRow {
            slug,
            label,
            count,
            description,
        })
        .collect())
}
