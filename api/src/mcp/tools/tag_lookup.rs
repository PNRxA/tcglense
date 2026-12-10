//! The engine both Tagger tag-vocabulary tools share — `search_art_tags`
//! ([`super::art_tags`]) and `search_oracle_tags` ([`super::oracle_tags`]): the same input
//! caps, the same per-query result shape and the same sequential run over the matching
//! `q` lookup core ([`crate::handlers::catalog::search_art_tags`] /
//! [`crate::handlers::catalog::search_oracle_tags`]). Each tool keeps only its own name,
//! input docs and description; which core runs is a [`TagVocabulary`].
//!
//! An assistant cannot guess Tagger's slugs, so these are the vocabulary step; the cards
//! come from `search_cards` (or `list_holdings`) with a chosen slug in the search grammar.

use serde::Serialize;

use crate::error::AppError;
use crate::handlers::catalog::{ArtTagEntry, OracleTagEntry, search_art_tags, search_oracle_tags};

use super::super::dto::truncate_chars;
use super::{
    ToolContext, ToolFailure, app_error_message, check_range, resolve_game, trimmed_queries,
};

/// Most queries in one call.
pub const MAX_QUERIES: usize = 20;
/// Longest query, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 100;
/// Tags per query when the call names no `limit`.
pub const DEFAULT_TAG_LIMIT: u8 = 10;
/// Most tags per query (the REST lookups allow 50; an assistant needs a shortlist).
pub const MAX_TAG_LIMIT: u8 = 25;
/// A tag description longer than this many characters is cut (with an ellipsis):
/// assistants pay per token, and the first sentence carries the meaning.
pub const MAX_DESCRIPTION_CHARS: usize = 200;

/// Which Tagger vocabulary a lookup reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagVocabulary {
    /// What a card's artwork depicts (`art:<slug>`), counted in artworks.
    Art,
    /// What a card does — its function or role (`otag:<slug>`), counted in cards.
    Oracle,
}

#[derive(Debug, Serialize)]
pub struct TagLookupOutput {
    pub results: Vec<TagQueryResult>,
}

#[derive(Debug, Serialize)]
pub struct TagQueryResult {
    pub query: String,
    pub tags: Vec<TagSummary>,
    /// Set when this one query could not run (the others still did).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One tag, as the lookup tools report it.
#[derive(Debug, Serialize)]
pub struct TagSummary {
    /// The slug: `art:<slug>` / `otag:<slug>` in the search grammar.
    pub slug: String,
    pub label: String,
    /// Distinct artworks (art tags) or cards (oracle tags) carrying the tag,
    /// hierarchy-expanded.
    pub count: i32,
    /// The community description, cut to [`MAX_DESCRIPTION_CHARS`]; absent when none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl TagSummary {
    fn new(slug: String, label: String, count: i32, description: Option<String>) -> Self {
        Self {
            slug,
            label,
            count,
            description: description
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(truncate_description),
        }
    }
}

impl From<ArtTagEntry> for TagSummary {
    fn from(entry: ArtTagEntry) -> Self {
        Self::new(entry.slug, entry.label, entry.count, entry.description)
    }
}

impl From<OracleTagEntry> for TagSummary {
    fn from(entry: OracleTagEntry) -> Self {
        Self::new(entry.slug, entry.label, entry.count, entry.description)
    }
}

/// Validate the input before any query runs: an out-of-range call is rejected whole.
fn validate(queries: &[String], limit: Option<u8>) -> Result<(Vec<String>, u64), ToolFailure> {
    if queries.is_empty() || queries.len() > MAX_QUERIES {
        return Err(ToolFailure::new(format!(
            "queries must contain between 1 and {MAX_QUERIES} entries"
        )));
    }
    let queries = trimmed_queries(queries, MAX_QUERY_CHARS)?;
    let limit = check_range("limit", limit.unwrap_or(DEFAULT_TAG_LIMIT), MAX_TAG_LIMIT)?;
    Ok((queries, u64::from(limit)))
}

/// One term's lookup in `vocabulary`, through its REST route's own core.
async fn lookup(
    ctx: &ToolContext<'_>,
    vocabulary: TagVocabulary,
    game: &str,
    term: &str,
    limit: u64,
) -> Result<Vec<TagSummary>, AppError> {
    Ok(match vocabulary {
        TagVocabulary::Art => search_art_tags(ctx.state, game, term, limit)
            .await?
            .into_iter()
            .map(TagSummary::from)
            .collect(),
        TagVocabulary::Oracle => search_oracle_tags(ctx.state, game, term, limit)
            .await?
            .into_iter()
            .map(TagSummary::from)
            .collect(),
    })
}

/// Run a lookup tool: validate the whole call, then each query in turn (a failing query
/// reports its own `error`; the others still run).
pub async fn run(
    ctx: &ToolContext<'_>,
    vocabulary: TagVocabulary,
    game: Option<&str>,
    queries: &[String],
    limit: Option<u8>,
) -> Result<TagLookupOutput, ToolFailure> {
    let game = resolve_game(game)?;
    let (queries, limit) = validate(queries, limit)?;
    // Sequential on purpose, like search_cards: each query is one bounded read of a small
    // table, and 20 of them should not take 20 pool connections at once.
    let mut results = Vec::with_capacity(queries.len());
    for query in queries {
        let result = match lookup(ctx, vocabulary, &game, &query, limit).await {
            Ok(tags) => TagQueryResult {
                tags,
                query,
                error: None,
            },
            Err(error) => TagQueryResult {
                query,
                tags: Vec::new(),
                error: Some(app_error_message(&error)),
            },
        };
        results.push(result);
    }
    Ok(TagLookupOutput { results })
}

/// Cut `description` to at most [`MAX_DESCRIPTION_CHARS`] characters, ending in an
/// ellipsis when it was cut (the shared [`truncate_chars`] rule).
fn truncate_description(description: &str) -> String {
    truncate_chars(description, MAX_DESCRIPTION_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_refuse_the_whole_call() {
        assert!(validate(&[], None).is_err());
        let many: Vec<String> = (0..21).map(|i| i.to_string()).collect();
        assert!(validate(&many, None).is_err());
        assert!(validate(&["a".repeat(101)], None).is_err());
        assert!(validate(&[" ".into()], None).is_err());
        assert!(validate(&["x".into()], Some(26)).is_err());
        assert!(validate(&["x".into()], Some(0)).is_err());
        let (queries, limit) = validate(&["  squirrel ".into()], None).expect("valid");
        assert_eq!(queries, ["squirrel"]);
        assert_eq!(limit, u64::from(DEFAULT_TAG_LIMIT));
    }

    #[test]
    fn long_descriptions_are_cut_on_a_char_boundary() {
        assert_eq!(truncate_description("short"), "short");
        let exact = "é".repeat(MAX_DESCRIPTION_CHARS);
        assert_eq!(truncate_description(&exact), exact);
        let cut = truncate_description(&"é".repeat(MAX_DESCRIPTION_CHARS + 50));
        assert_eq!(cut.chars().count(), MAX_DESCRIPTION_CHARS);
        assert!(cut.ends_with('…'));

        let summary = TagSummary::from(ArtTagEntry {
            slug: "s".into(),
            label: "S".into(),
            count: 1,
            description: Some("  ".into()),
        });
        assert_eq!(summary.description, None);
        let summary = TagSummary::from(OracleTagEntry {
            slug: "ramp".into(),
            label: "ramp".into(),
            count: 2,
            description: Some(" Puts lands onto the battlefield. ".into()),
        });
        assert_eq!(
            summary.description.as_deref(),
            Some("Puts lands onto the battlefield.")
        );
    }
}
