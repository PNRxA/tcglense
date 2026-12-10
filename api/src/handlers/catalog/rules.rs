//! Comprehensive Rules endpoints (issue #761): the table of contents or a search
//! (`/rules`), and one rule by number (`/rules/{number}`). The data is the vendored,
//! in-memory rulebook ([`crate::catalog::rules`]), so these handlers serialise
//! already-built rows; they sit in the public catalog route group all the same, for the
//! shared `ETag` + CDN caching and per-IP limit every other `/api/games/...` read has.

use axum::Json;
use serde::{Deserialize, Serialize};

use crate::catalog::rules::search::{DEFAULT_SEARCH_LIMIT, MAX_SEARCH_LIMIT};
use crate::catalog::rules::{self, RuleHit, RuleLookup, Rulebook, RulesSection, RulesSource};
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{require_game, trim_query};

/// Query params for `GET /api/games/{game}/rules`.
#[derive(Debug, Deserialize)]
pub struct RulesParams {
    /// Words to search the rules for. Absent/blank answers the table of contents alone.
    #[serde(default)]
    pub q: Option<String>,
    /// Most hits to return, clamped to `[1, 50]`; absent = 10. Ignored without `q`.
    #[serde(default)]
    pub limit: Option<u64>,
}

/// The body of `GET /api/games/{game}/rules`: always the table of contents, plus a
/// search's hits when `q` was given. One shape either way.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RulesResponse {
    /// The date these rules took effect, ISO `YYYY-MM-DD`.
    pub effective_date: String,
    /// Attribution: the document, its publisher and the official page.
    pub source: RulesSource,
    /// The table of contents: the nine sections, each with its three-digit rules.
    pub sections: Vec<RulesSection>,
    /// The trimmed search text; `null` when none was given.
    pub query: Option<String>,
    /// How many entries matched `query` in all; `null` when there was no query.
    pub total: Option<u32>,
    /// The best hits, at most `limit`: the rule whose number is the query, then headings
    /// and glossary terms that equal, start with or contain it, then every other match in
    /// document order. Empty without a query.
    pub data: Vec<RuleHit>,
}

/// The game's rulebook — `404` for an unknown game or one with no rules vendored, the
/// same not-found either way.
fn require_rulebook(game: &str) -> Result<&'static Rulebook, AppError> {
    require_game(game)?;
    rules::rulebook(game)
        .ok_or_else(|| AppError::NotFound(format!("no comprehensive rules for game '{game}'")))
}

/// Browse or search the Comprehensive Rules
///
/// `GET /api/games/{game}/rules?q=&limit=` -> the rules' table of contents (sections and
/// their three-digit rules), the date they took effect and their source. With `q`, also
/// the best `limit` entries — numbered rules and glossary terms — containing every word of
/// `q` (at word starts, case-insensitively, singular and plural matching each other —
/// `layers`/`layer`, `ability`/`abilities` — curly quotes matching straight ones), a rule number answering that rule first, headings and
/// glossary terms ranked before body text, plus the `total` that matched. Static data,
/// the same for every visitor.
#[utoipa::path(
    get,
    path = "/api/games/{game}/rules",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("q" = Option<String>, Query, description = "Words or a rule number to search for (at most 200 characters / 32 words). Blank/absent answers the table of contents only"),
        ("limit" = Option<u64>, Query, description = "Max hits (clamped to [1, 50]); absent = 10; ignored without `q`"),
    ),
    responses(
        (status = 200, description = "The table of contents, and the search's hits when `q` was given.", body = RulesResponse),
        (status = 404, description = "Unknown game, or a game with no rules."),
        (status = 422, description = "`q` is longer than 200 characters or 32 words."),
    ),
)]
pub async fn list_rules(
    Path(game): Path<String>,
    Query(params): Query<RulesParams>,
) -> Result<Json<RulesResponse>, AppError> {
    let book = require_rulebook(&game)?;
    let (query, total, data) = match trim_query(params.q.as_deref()) {
        None => (None, None, Vec::new()),
        Some(term) => {
            let limit = params
                .limit
                .unwrap_or(DEFAULT_SEARCH_LIMIT as u64)
                .clamp(1, MAX_SEARCH_LIMIT as u64) as usize;
            let found = book.search(term, limit)?;
            let total = u32::try_from(found.total).unwrap_or(u32::MAX);
            (Some(term.to_string()), Some(total), found.hits)
        }
    };
    Ok(Json(RulesResponse {
        effective_date: book.effective_date().to_string(),
        source: book.source(),
        sections: book.contents(),
        query,
        total,
        data,
    }))
}

/// Get one Comprehensive Rules entry
///
/// `GET /api/games/{game}/rules/{number}` -> the rule (`7`, `702`, `702.19`, `702.19b`; a
/// trailing dot and an upper-case letter are tolerated), its parents outermost first, the
/// numbers before and after it in document order, and its subrules: every descendant
/// when they total at most 32 KB of text, otherwise (and for a section, always) the
/// direct children only, each with its own `child_count`, flagged by
/// `descendants_omitted`. Static data, the same for every visitor.
#[utoipa::path(
    get,
    path = "/api/games/{game}/rules/{number}",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("number" = String, Path, description = "Rule number, e.g. `702.19b`"),
    ),
    responses(
        (status = 200, description = "The rule, its parents and its subrules.", body = RuleLookup),
        (status = 404, description = "Unknown game, a game with no rules, or no such rule."),
    ),
)]
pub async fn get_rule(
    Path((game, number)): Path<(String, String)>,
) -> Result<Json<RuleLookup>, AppError> {
    let book = require_rulebook(&game)?;
    book.lookup(&number)
        .map(Json)
        .ok_or_else(|| AppError::NotFound("rule not found".to_string()))
}
