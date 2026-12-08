//! `search_art_tags`: map the words a user describes a card's artwork with ("the one with a
//! squirrel holding a sword") to Scryfall Tagger art-tag slugs, through the `q` lookup core
//! behind `GET /api/games/{game}/art-tags` ([`crate::handlers::catalog::search_art_tags`]).
//!
//! An assistant cannot guess Tagger's slugs, so this is the vocabulary step; the cards come
//! from `search_cards` with the chosen slugs as `art:<slug>` in its `filter` (the listing's
//! own grammar). Read-only, over the public catalog.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::catalog::{ArtTagEntry, search_art_tags};

use super::{ToolContext, ToolFailure, app_error_message, input_schema, read_only, resolve_game};

pub const NAME: &str = "search_art_tags";

/// Most queries in one call.
pub const MAX_QUERIES: usize = 20;
/// Longest query, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 100;
/// Tags per query when the call names no `limit`.
pub const DEFAULT_TAG_LIMIT: u8 = 10;
/// Most tags per query (the REST lookup allows 50; an assistant needs a shortlist).
pub const MAX_TAG_LIMIT: u8 = 25;
/// A tag description longer than this many characters is cut (with an ellipsis):
/// assistants pay per token, and the first sentence carries the meaning.
pub const MAX_DESCRIPTION_CHARS: usize = 200;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchArtTagsInput {
    /// One word or short phrase per thing depicted in the artwork (1–20), e.g. ["squirrel",
    /// "sword"]. Use singular base words ("squirrel", not "squirrels"): each matches tags
    /// whose slug or label contains it, case-insensitively, and tags are singular. An empty
    /// `tags` list means try a shorter or singular form, not that no such art exists.
    #[schemars(length(min = 1, max = 20), inner(length(min = 1, max = 100)))]
    pub queries: Vec<String>,
    /// Most tags to return per query (1–25, default 10).
    #[schemars(range(min = 1, max = 25))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchArtTagsOutput {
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

/// One art tag, as `search_art_tags` reports it.
#[derive(Debug, Serialize)]
pub struct TagSummary {
    /// The slug, used as `art:<slug>` in search_cards' `filter`.
    pub slug: String,
    pub label: String,
    /// Distinct artworks carrying the tag (hierarchy-expanded).
    pub count: i32,
    /// The community description, cut to [`MAX_DESCRIPTION_CHARS`]; absent when none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl From<ArtTagEntry> for TagSummary {
    fn from(entry: ArtTagEntry) -> Self {
        Self {
            slug: entry.slug,
            label: entry.label,
            count: entry.count,
            description: entry
                .description
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(truncate_description),
        }
    }
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Look up Scryfall Tagger art tags — community labels for what a card's artwork \
         depicts (creatures, objects, scenes, colours) — so you can find a card the user \
         describes by its art. Pass one word or short phrase per thing in the artwork (up to \
         20 queries); each returns up to `limit` tags whose slug or label contains it, \
         starts-with matches first, then the most common. `count` is how many distinct \
         artworks carry the tag. Use singular base words (\"squirrel\", not \"squirrels\"; \
         \"sword\", not \"swords\"): tags are singular and matching is by substring, so an \
         empty `tags` list for a query means try a shorter or singular form, not that no such \
         art exists. Then use a returned slug as `art:<slug>` in search_cards' `filter` \
         (several `art:` terms = all must be depicted; tags are hierarchy-expanded, so \
         `art:animal` also matches artworks tagged squirrel; a multi-faced card is matched \
         by its front-face art only).",
        input_schema::<SearchArtTagsInput>(),
    )
    .with_title("Search art tags")
    .with_annotations(read_only("Search art tags"))
}

/// Validate the input before any query runs: an out-of-range call is rejected whole.
fn validate_search(input: &SearchArtTagsInput) -> Result<(Vec<String>, u64), ToolFailure> {
    if input.queries.is_empty() || input.queries.len() > MAX_QUERIES {
        return Err(ToolFailure::new(format!(
            "queries must contain between 1 and {MAX_QUERIES} entries"
        )));
    }
    let mut queries = Vec::with_capacity(input.queries.len());
    for query in &input.queries {
        let query = query.trim();
        let chars = query.chars().count();
        if chars == 0 || chars > MAX_QUERY_CHARS {
            return Err(ToolFailure::new(format!(
                "each query must be 1 to {MAX_QUERY_CHARS} characters"
            )));
        }
        queries.push(query.to_string());
    }
    let limit = input.limit.unwrap_or(DEFAULT_TAG_LIMIT);
    if !(1..=MAX_TAG_LIMIT).contains(&limit) {
        return Err(ToolFailure::new(format!(
            "limit must be between 1 and {MAX_TAG_LIMIT}"
        )));
    }
    Ok((queries, u64::from(limit)))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: SearchArtTagsInput,
) -> Result<SearchArtTagsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (queries, limit) = validate_search(&input)?;
    // Sequential on purpose, like search_cards: each query is one bounded read of a small
    // table, and 20 of them should not take 20 pool connections at once.
    let mut results = Vec::with_capacity(queries.len());
    for query in queries {
        let result = match search_art_tags(ctx.state, &game, &query, limit).await {
            Ok(tags) => TagQueryResult {
                tags: tags.into_iter().map(TagSummary::from).collect(),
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
    Ok(SearchArtTagsOutput { results })
}

/// Cut `description` to at most [`MAX_DESCRIPTION_CHARS`] characters, ending in an
/// ellipsis when it was cut (on a char boundary, never mid-codepoint).
fn truncate_description(description: &str) -> String {
    if description.chars().count() <= MAX_DESCRIPTION_CHARS {
        return description.to_string();
    }
    let kept: String = description
        .chars()
        .take(MAX_DESCRIPTION_CHARS - 1)
        .collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_caps_refuse_the_whole_call() {
        let input = |queries: Vec<String>, limit| SearchArtTagsInput {
            queries,
            limit,
            game: None,
        };
        assert!(validate_search(&input(vec![], None)).is_err());
        assert!(validate_search(&input((0..21).map(|i| i.to_string()).collect(), None)).is_err());
        assert!(validate_search(&input(vec!["a".repeat(101)], None)).is_err());
        assert!(validate_search(&input(vec![" ".into()], None)).is_err());
        assert!(validate_search(&input(vec!["x".into()], Some(26))).is_err());
        let (queries, limit) =
            validate_search(&input(vec!["  squirrel ".into()], None)).expect("valid");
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
    }
}
