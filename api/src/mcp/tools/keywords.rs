//! `search_keywords`: what a rules keyword ("Flying", "Proliferate", "Landfall") does, from
//! the curated glossary behind `GET /api/games/{game}/keywords`
//! ([`crate::catalog::keywords`]). Each query runs the glossary's own name search
//! ([`keywords::search`], the universal search's keyword leg): every word of the query in the
//! keyword's name, names *starting* with the query first, then glossary (name) order. The
//! table is static, so a query cannot fail — there is no per-query `error`.
//!
//! Read-only, the same answer for every caller. Cards *with* a keyword are a different
//! question, answered by `search_cards`' `filter` (`kw:<name>`, the listing's own leaf). A
//! keyword's Comprehensive Rules number (`KeywordEntry::rule`) rides along as `rule` +
//! `rule_url`, the hand-off to `search_rules` ([`super::rules`]).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::keywords::{self, KeywordEntry, KeywordKind};
use crate::mcp::dto::Links;

use super::{
    ToolContext, ToolFailure, check_range, input_schema, read_only, resolve_game, trimmed_queries,
};

pub const NAME: &str = "search_keywords";

/// Most queries in one call.
pub const MAX_QUERIES: usize = 20;
/// Longest query, in characters (after trimming). The longest keyword name is well under it.
pub const MAX_QUERY_CHARS: usize = 100;
/// Keywords per query when the call names no `limit`: the exact keyword leads (a name that
/// starts with the query ranks first), so a few is enough to answer "what does X do".
pub const DEFAULT_KEYWORD_LIMIT: u8 = 3;
/// Most keywords per query.
pub const MAX_KEYWORD_LIMIT: u8 = 25;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchKeywordsInput {
    /// Keyword names to explain (1–20), e.g. ["flying", "ward", "landfall"]. Every word must
    /// appear in the keyword's name, in any order, case-insensitively; names starting with the
    /// query come first. Names only — not the explanation text.
    #[schemars(length(min = 1, max = 20), inner(length(min = 1, max = 100)))]
    pub queries: Vec<String>,
    /// Most keywords to return per query (1–25, default 3).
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
pub struct SearchKeywordsOutput {
    pub results: Vec<KeywordQueryResult>,
}

#[derive(Debug, Serialize)]
pub struct KeywordQueryResult {
    pub query: String,
    pub keywords: Vec<KeywordSummary>,
    /// Whether more keywords matched than were returned.
    pub has_more: bool,
}

/// One glossary entry, as `search_keywords` reports it.
#[derive(Debug, Serialize)]
pub struct KeywordSummary {
    /// Spelled as card text spells it, e.g. "First strike".
    pub name: String,
    /// `ability` (a keyword a card has), `action` (a verb the rules define) or
    /// `ability_word` (a label with no rules meaning of its own).
    pub kind: KeywordKind,
    /// Plain-English explanation — the official reminder text where one exists.
    pub text: String,
    /// The keyword takes a value in card text (`Ward {2}`, `Annihilator 3`); absent when not.
    #[serde(skip_serializing_if = "is_false")]
    pub parameterized: bool,
    /// The keyword's glossary page on the site.
    pub url: String,
    /// The Comprehensive Rules number defining the keyword (`702.19` for Trample) — pass it
    /// to `search_rules` for the full rule text. Absent when no rule is titled with the name
    /// (every ability word, among others).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// That rule's page on the site; absent with `rule`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_url: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl KeywordSummary {
    fn new(links: &Links, game: &str, entry: KeywordEntry) -> Self {
        Self {
            url: links.keyword_page(game, &entry.slug),
            rule_url: entry
                .rule
                .as_deref()
                .map(|number| links.rule_page(game, number)),
            rule: entry.rule,
            name: entry.name,
            kind: entry.kind,
            text: entry.text,
            parameterized: entry.parameterized,
        }
    }
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Explain rules keywords — keyword abilities (Flying, Ward), keyword actions (Scry, \
         Proliferate) and ability words (Landfall) — from TCGLense's curated glossary. Pass \
         one keyword name per query (up to 20); each returns up to `limit` keywords whose \
         name contains every word of the query, names starting with it first (so \"flying\" \
         answers Flying first), each with its kind, plain-English explanation (the official \
         reminder text where one exists), glossary page link and, when the Comprehensive Rules \
         define it, its `rule` number — pass that to search_rules for the full rule text. \
         Names only: the explanations are not searched, so query the keyword itself, not \
         what it does. To find cards that have a keyword, use search_cards with `filter` `kw:<name>` (quote a \
         multi-word name: `kw:\"first strike\"`).",
        input_schema::<SearchKeywordsInput>(),
    )
    .with_title("Search keywords")
    .with_annotations(read_only("Search keywords"))
}

/// Validate the input before any query runs: an out-of-range call is rejected whole.
fn validate_search(input: &SearchKeywordsInput) -> Result<(Vec<String>, usize), ToolFailure> {
    if input.queries.is_empty() || input.queries.len() > MAX_QUERIES {
        return Err(ToolFailure::new(format!(
            "queries must contain between 1 and {MAX_QUERIES} entries"
        )));
    }
    let queries = trimmed_queries(&input.queries, MAX_QUERY_CHARS)?;
    let limit = check_range(
        "limit",
        input.limit.unwrap_or(DEFAULT_KEYWORD_LIMIT),
        MAX_KEYWORD_LIMIT,
    )?;
    Ok((queries, usize::from(limit)))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: SearchKeywordsInput,
) -> Result<SearchKeywordsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (queries, limit) = validate_search(&input)?;
    let results = queries
        .into_iter()
        .map(|query| {
            let (hits, has_more) = keywords::search(&game, &query, limit);
            KeywordQueryResult {
                keywords: hits
                    .into_iter()
                    .map(|entry| KeywordSummary::new(ctx.links, &game, entry))
                    .collect(),
                has_more,
                query,
            }
        })
        .collect();
    Ok(SearchKeywordsOutput { results })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_caps_refuse_the_whole_call() {
        let input = |queries: Vec<String>, limit| SearchKeywordsInput {
            queries,
            limit,
            game: None,
        };
        assert!(validate_search(&input(vec![], None)).is_err());
        assert!(validate_search(&input((0..21).map(|i| i.to_string()).collect(), None)).is_err());
        assert!(validate_search(&input(vec!["a".repeat(101)], None)).is_err());
        assert!(validate_search(&input(vec![" ".into()], None)).is_err());
        assert!(validate_search(&input(vec!["x".into()], Some(0))).is_err());
        assert!(validate_search(&input(vec!["x".into()], Some(26))).is_err());
        let (queries, limit) =
            validate_search(&input(vec!["  flying ".into()], None)).expect("valid");
        assert_eq!(queries, ["flying"]);
        assert_eq!(limit, usize::from(DEFAULT_KEYWORD_LIMIT));
    }

    #[test]
    fn a_summary_links_the_glossary_page_and_omits_a_false_flag() {
        let links = Links::new("https://cards.example");
        let (hits, _) = keywords::search("mtg", "first strike", 1);
        let entry = hits
            .into_iter()
            .next()
            .expect("First strike is in the glossary");
        let summary = KeywordSummary::new(&links, "mtg", entry);
        assert_eq!(summary.name, "First strike");
        assert_eq!(
            summary.url,
            "https://cards.example/keywords/mtg/first-strike"
        );
        let json = serde_json::to_value(&summary).expect("serializes");
        assert_eq!(json["kind"], "ability");
        assert!(json.get("parameterized").is_none());
        assert_eq!(json["rule"], "702.7");
        assert_eq!(json["rule_url"], "https://cards.example/rules/mtg/702.7");
    }

    #[test]
    fn a_keyword_with_no_rule_of_its_own_omits_both_rule_fields() {
        let links = Links::new("https://cards.example");
        let (hits, _) = keywords::search("mtg", "landfall", 1);
        let entry = hits
            .into_iter()
            .next()
            .expect("Landfall is in the glossary");
        assert_eq!(entry.kind, KeywordKind::AbilityWord);
        let json = serde_json::to_value(KeywordSummary::new(&links, "mtg", entry)).expect("json");
        assert!(json.get("rule").is_none());
        assert!(json.get("rule_url").is_none());
    }
}
