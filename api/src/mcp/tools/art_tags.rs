//! `search_art_tags` / `find_cards_by_art`: find a card the user describes by its artwork
//! ("the one with a squirrel holding a sword"), over the ingested Scryfall Tagger art tags.
//!
//! Two steps, because an assistant cannot guess Tagger's slugs: `search_art_tags` maps the
//! user's words to tags — the `q` lookup core behind `GET /api/games/{game}/art-tags`
//! ([`crate::handlers::catalog::search_art_tags`]) — and `find_cards_by_art` answers the cards
//! whose artwork carries **every** chosen tag
//! ([`crate::handlers::catalog::cards_by_art_tags`], built from the `art:` leaf's own probe),
//! — without a `name`, one example printing per distinct artwork, most popular first; with a
//! `name`, every printing of that card carrying the art, newest first. A slug that is no tag is refused with
//! a pointer back to `search_art_tags` rather than answered with an empty list (an unknown slug
//! matches nothing, which reads as "no such card"). No `COUNT(*)`: `has_more` is one row of
//! over-fetch, and each chosen tag's artwork `count` is echoed so the assistant can judge
//! whether another tag would narrow the result.
//!
//! Both are read-only, over the public catalog.

use std::collections::HashSet;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::catalog::{
    ArtCardsQuery, ArtTagEntry, art_tags_by_slug, cards_by_art_tags, compile_card_filter,
    search_art_tags,
};
use crate::scryfall::search::normalize_slug;

use super::super::dto::CardSummary;
use super::{ToolContext, ToolFailure, app_error_message, input_schema, read_only, resolve_game};

pub const SEARCH_NAME: &str = "search_art_tags";
pub const FIND_NAME: &str = "find_cards_by_art";

/// Most queries in one `search_art_tags` call.
pub const MAX_QUERIES: usize = 20;
/// Longest `search_art_tags` query, in characters (after trimming).
pub const MAX_QUERY_CHARS: usize = 100;
/// Tags per query when the call names no `limit`.
pub const DEFAULT_TAG_LIMIT: u8 = 10;
/// Most tags per query (the REST lookup allows 50; an assistant needs a shortlist).
pub const MAX_TAG_LIMIT: u8 = 25;
/// A tag description longer than this many characters is cut (with an ellipsis):
/// assistants pay per token, and the first sentence carries the meaning.
pub const MAX_DESCRIPTION_CHARS: usize = 200;

/// Most tags one `find_cards_by_art` call may require.
pub const MAX_TAGS: usize = 8;
/// Longest tag, in characters (after trimming).
pub const MAX_TAG_CHARS: usize = 100;
/// Longest `name` narrowing, in characters (after trimming).
pub const MAX_NAME_CHARS: usize = 200;
/// Longest `filter`, in characters (after trimming).
pub const MAX_FILTER_CHARS: usize = 200;
/// Cards returned when the call names no `limit`.
pub const DEFAULT_CARD_LIMIT: u8 = 10;
/// Most cards one call returns.
pub const MAX_CARD_LIMIT: u8 = 25;

// ---------- search_art_tags ----------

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
    /// The slug to pass to find_cards_by_art.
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

pub fn search_tool() -> Tool {
    Tool::new(
        SEARCH_NAME,
        "Look up Scryfall Tagger art tags — community labels for what a card's artwork \
         depicts (creatures, objects, scenes, colours) — so you can find a card the user \
         describes by its art. Pass one word or short phrase per thing in the artwork (up to \
         20 queries); each returns up to `limit` tags whose slug or label contains it, \
         starts-with matches first, then the most common. `count` is how many distinct \
         artworks carry the tag. Use singular base words (\"squirrel\", not \"squirrels\"; \
         \"sword\", not \"swords\"): tags are singular and matching is by substring, so an \
         empty `tags` list for a query means try a shorter or singular form, not that no such \
         art exists. Then pass the chosen slugs to find_cards_by_art.",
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

pub async fn run_search(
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

// ---------- find_cards_by_art ----------

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct FindCardsByArtInput {
    /// Art-tag slugs from search_art_tags (1–8). The artwork must carry **all** of them.
    #[schemars(length(min = 1, max = 8), inner(length(min = 1, max = 100)))]
    pub tags: Vec<String>,
    /// Optional words the card's name must contain (every word, any order), e.g. "sol ring"
    /// with tags ["hand"]. With a name, every matching printing that carries the art is
    /// listed, newest first (not one per artwork).
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// Optional extra criteria in the site's Scryfall-style search syntax, e.g. `set:tla`,
    /// `t:fish`, `c:blue`, `r:mythic`, `year>=2020`, `a:"rebecca guay"`, `o:flying`.
    /// `set:` takes an exact set code, not a set name. Put name words in
    /// `name`, not here (bare words here match the name but keep one result per artwork).
    /// `order:`/`direction:`/`unique:` are refused.
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub filter: Option<String>,
    /// Most cards to return (1–25, default 10).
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
pub struct FindCardsByArtOutput {
    /// Without `name`: each artwork once, as one example printing of it, most popular card
    /// first. With `name`: every matching printing carrying the art, newest first.
    pub cards: Vec<CardSummary>,
    /// Whether more matched than were returned.
    pub has_more: bool,
    /// The tags the search required, in the order given, with how many artworks carry
    /// each — a large `count` on every tag means adding another tag would narrow.
    pub tags: Vec<TagEcho>,
}

#[derive(Debug, Serialize)]
pub struct TagEcho {
    pub slug: String,
    pub label: String,
    pub count: i32,
}

pub fn find_tool() -> Tool {
    Tool::new(
        FIND_NAME,
        "Find cards whose artwork depicts ALL of the given art tags (slugs from \
         search_art_tags; community Tagger labels for what the art shows). Tags are \
         hierarchy-expanded, so a parent tag like `animal` also matches artworks tagged \
         `squirrel`; a multi-faced card is matched by its front-face art only. Without \
         `name`, each artwork is shown once, as one example printing of it, most popular \
         first — call again with that card's `name` to list every printing carrying that \
         art. With `name`, every matching printing is listed, newest first. Narrow with \
         `filter`, in search syntax such as `set:tla`, `t:fish` or `c:blue` (`set:` takes an \
         exact set code, not a set name). `has_more` says more matched — add a tag, a \
         `filter` or a `name` to narrow; the echoed tag counts \
         show how broad each tag is. An unknown slug is an error: look it up with \
         search_art_tags.",
        input_schema::<FindCardsByArtInput>(),
    )
    .with_title("Find cards by art")
    .with_annotations(read_only("Find cards by art"))
}

/// A validated `find_cards_by_art` call.
#[derive(Debug, PartialEq)]
struct FindRequest {
    /// Normalised, de-duplicated slugs, in the order given.
    tags: Vec<String>,
    name: Option<String>,
    filter: Option<String>,
    limit: usize,
}

/// A trimmed optional text input: blank is absent, over `max` characters refuses the call.
fn optional_text(
    value: Option<&str>,
    field: &str,
    max: usize,
) -> Result<Option<String>, ToolFailure> {
    let value = value.map(str::trim).filter(|value| !value.is_empty());
    if value.is_some_and(|value| value.chars().count() > max) {
        return Err(ToolFailure::new(format!(
            "{field} must be at most {max} characters"
        )));
    }
    Ok(value.map(str::to_string))
}

/// Validate (and normalise) the input before any query runs: an out-of-range call is
/// rejected whole. Each tag is spelled the way the `art:` filter reads it
/// ([`normalize_slug`]: lower-cased, whitespace runs → one hyphen), then de-duplicated.
fn validate_find(input: &FindCardsByArtInput) -> Result<FindRequest, ToolFailure> {
    if input.tags.is_empty() || input.tags.len() > MAX_TAGS {
        return Err(ToolFailure::new(format!(
            "tags must contain between 1 and {MAX_TAGS} entries"
        )));
    }
    let mut seen = HashSet::new();
    let mut tags = Vec::with_capacity(input.tags.len());
    for tag in &input.tags {
        let chars = tag.trim().chars().count();
        let slug = normalize_slug(tag);
        if chars > MAX_TAG_CHARS || slug.is_empty() {
            return Err(ToolFailure::new(format!(
                "each tag must be 1 to {MAX_TAG_CHARS} characters"
            )));
        }
        if seen.insert(slug.clone()) {
            tags.push(slug);
        }
    }
    let name = optional_text(input.name.as_deref(), "name", MAX_NAME_CHARS)?;
    let filter = optional_text(input.filter.as_deref(), "filter", MAX_FILTER_CHARS)?;
    let limit = input.limit.unwrap_or(DEFAULT_CARD_LIMIT);
    if !(1..=MAX_CARD_LIMIT).contains(&limit) {
        return Err(ToolFailure::new(format!(
            "limit must be between 1 and {MAX_CARD_LIMIT}"
        )));
    }
    Ok(FindRequest {
        tags,
        name,
        filter,
        limit: usize::from(limit),
    })
}

pub async fn run_find(
    ctx: &ToolContext<'_>,
    input: FindCardsByArtInput,
) -> Result<FindCardsByArtOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let request = validate_find(&input)?;
    // The filter compiles in Rust before any query runs; a malformed one is the listing's
    // own 422 message.
    let filter = request
        .filter
        .as_deref()
        .map(|filter| compile_card_filter(&game, filter, ctx.state.dialect()))
        .transpose()?;

    // Every slug must be a real tag: an unknown one would silently match nothing. One
    // batched read, which is also the metadata the result echoes.
    let known = art_tags_by_slug(ctx.state, &game, request.tags.clone()).await?;
    let unknown: Vec<&str> = request
        .tags
        .iter()
        .filter(|slug| !known.iter().any(|tag| &tag.slug == *slug))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        return Err(ToolFailure::new(format!(
            "unknown art tag{}: {}. These are not Tagger art-tag slugs — call \
             search_art_tags with words describing the artwork to find the right slugs.",
            if unknown.len() == 1 { "" } else { "s" },
            unknown.join(", ")
        )));
    }

    let group = cards_by_art_tags(
        ctx.state,
        &game,
        ArtCardsQuery {
            slugs: &request.tags,
            name: request.name.as_deref(),
            filter,
            limit: request.limit,
        },
    )
    .await?;

    // Echo in the order given (the core reads them rarest first).
    let tags = request
        .tags
        .iter()
        .filter_map(|slug| known.iter().find(|tag| &tag.slug == slug))
        .map(|tag| TagEcho {
            slug: tag.slug.clone(),
            label: tag.label.clone(),
            count: tag.count,
        })
        .collect();
    Ok(FindCardsByArtOutput {
        cards: group
            .data
            .into_iter()
            .map(|card| ctx.links.summary(&game, card))
            .collect(),
        has_more: group.has_more,
        tags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(tags: &[&str]) -> FindCardsByArtInput {
        FindCardsByArtInput {
            tags: tags.iter().map(|t| t.to_string()).collect(),
            name: None,
            filter: None,
            limit: None,
            game: None,
        }
    }

    #[test]
    fn tags_are_normalised_like_the_art_filter_and_deduplicated() {
        let request =
            validate_find(&find(&["Squirrel", "  glowing   rune ", "squirrel"])).expect("valid");
        assert_eq!(request.tags, ["squirrel", "glowing-rune"]);
        // The same normaliser the `art:` leaf uses, not a copy.
        assert_eq!(
            request.tags[1],
            crate::scryfall::search::normalize_slug("Glowing Rune")
        );
        assert_eq!(request.limit, usize::from(DEFAULT_CARD_LIMIT));
        assert_eq!(request.name, None);
    }

    #[test]
    fn find_caps_refuse_the_whole_call() {
        assert!(validate_find(&find(&[])).is_err());
        let nine: Vec<String> = (0..9).map(|i| format!("t{i}")).collect();
        let nine: Vec<&str> = nine.iter().map(String::as_str).collect();
        assert!(validate_find(&find(&nine)).is_err());
        assert!(validate_find(&find(&["   "])).is_err());
        assert!(validate_find(&find(&[&"a".repeat(101)])).is_err());

        let mut input = find(&["squirrel"]);
        input.limit = Some(26);
        assert!(validate_find(&input).is_err());
        input.limit = Some(0);
        assert!(validate_find(&input).is_err());
        input.limit = Some(25);
        input.name = Some("x".repeat(201));
        assert!(validate_find(&input).is_err());
        // A blank name is no name.
        input.name = Some("   ".to_string());
        assert_eq!(validate_find(&input).expect("valid").name, None);

        input.filter = Some("f".repeat(201));
        assert!(validate_find(&input).is_err());
        input.filter = Some("  ".to_string());
        assert_eq!(validate_find(&input).expect("valid").filter, None);
        input.filter = Some("  set:tla  ".to_string());
        assert_eq!(
            validate_find(&input).expect("valid").filter.as_deref(),
            Some("set:tla")
        );
    }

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
