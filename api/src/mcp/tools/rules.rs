//! `search_rules`: the Comprehensive Rules text, by rule number or by words, from the
//! vendored, in-memory rulebook behind `GET /api/games/{game}/rules`
//! ([`crate::catalog::rules`]). Each query is one of two things:
//!
//! - **A rule number** (`702.19b`, `704`, `7`; `rule 702.19b`, `CR 702.19b`, `CR702.19b`,
//!   `rule: 704` and `§702.19b` too, and bracketed, quoted or followed by punctuation as a
//!   pasted number is — `(702.19b)`, `702.19b,` — [`as_rule_number`]'s pre-trim) — the
//!   core's [`Rulebook::lookup`]: the rule, its parents and its subrules, under the core's
//!   own children bound (the whole subtree up to 32 KB of text, else direct children with
//!   `descendants_omitted`). A number-shaped query the rulebook does not hold answers a
//!   per-query `error` — it never falls back to a word search, whose hits for `999.9` would
//!   be rules that merely *mention* the digits, read as an answer to the number asked.
//! - **Words** — the core's [`Rulebook::search`]: every word at a word start, singular and
//!   plural matching each other, headings and glossary terms first.
//!
//! **The per-call text bound.** One lookup can be ≈25 KB (rule `707`, Copying Objects), and
//! a call carries up to [`MAX_QUERIES`] queries, so the results share one budget of
//! [`RESULT_BUDGET_BYTES`] of serialized JSON, spent in query order. A result that does not
//! fit is cut — whole children or hits dropped from the end, never a text mid-sentence —
//! and says so: `truncated: true` with `omitted`, the numbers (or glossary terms) cut, so
//! the assistant can ask for them again; a result with no room at all is its query alone,
//! `truncated`, to be asked again on its own. The top level's `truncated` flags any cut.
//! Everything is paid for inside the budget: the `omitted` lists and the `truncated` flags
//! as a result is cut, and — reserved before each result is fitted — the stub every later
//! query could still shrink to (its query echoed whole, up to ≈1.2 KB once a 200-character
//! query of control characters is JSON-escaped). So `results` never exceeds the budget,
//! and the whole answer is the budget plus the envelope — `MAX_OUTPUT_BYTES`, test-pinned.
//!
//! Read-only, public catalog data, the same answer for every caller (General rate class).
//! The tool returns text to cite; it does not adjudicate, and the CR is not tournament
//! policy.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::rules::search::{self as rules_search, RuleSearch};
use crate::catalog::rules::{
    self, RuleEntry, RuleHit, RuleKind, RuleLookup, RuleRef, Rulebook, RulesSource,
    lookup::normalize_number,
};
use crate::handlers::shared::search_words;
use crate::mcp::dto::{Links, truncate_chars};

use super::{
    ToolContext, ToolFailure, app_error_message, check_range, input_schema, read_only,
    resolve_game, trimmed_queries,
};

pub const NAME: &str = "search_rules";

/// Most queries in one call. Rules answers are text-heavy and share one budget, so fewer
/// than the name-lookup tools' twenty.
pub const MAX_QUERIES: usize = 10;
/// Longest query, in characters (after trimming) — the core search's own cap.
pub const MAX_QUERY_CHARS: usize = rules_search::MAX_QUERY_CHARS;
/// Hits per word query when the call names no `limit`: the heading or glossary term an
/// assistant wants ranks first, so a few is enough.
pub const DEFAULT_HIT_LIMIT: u8 = 5;
/// Most hits per word query.
pub const MAX_HIT_LIMIT: u8 = 20;
/// The serialized JSON the call's `results` may spend, in query order (see the module doc).
pub const RESULT_BUDGET_BYTES: usize = 48 * 1024;
/// The whole answer's ceiling: the budget (which already pays for every stub, see the
/// module doc) plus the envelope (`effective_date`, `source`, the array's commas, the
/// top-level `truncated`). What the tests pin the worst cases to.
#[cfg(test)]
pub const MAX_OUTPUT_BYTES: usize = 52 * 1024;
/// An ancestor that is a sentence rather than a heading (`704.5 The state-based actions
/// are as follows:` above `704.5a`) is cut to this many characters — a citation's
/// context, not its text; look the ancestor up for the whole of it.
pub const MAX_ANCESTOR_CHARS: usize = 150;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchRulesInput {
    /// What to look up (1–10). Each is either a rule number — "702.19b", "704", "7" (a
    /// section) — or words, e.g. ["702.19b", "layers", "state-based actions"]. Words match
    /// the start of words in rule text and glossary terms, in any order, case-insensitively,
    /// singular and plural matching each other.
    #[schemars(length(min = 1, max = 10), inner(length(min = 1, max = 200)))]
    pub queries: Vec<String>,
    /// Most hits to return per word query (1–20, default 5). A rule number answers that
    /// one rule.
    #[schemars(range(min = 1, max = 20))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchRulesOutput {
    /// The date these rules took effect (ISO `YYYY-MM-DD`) — cite it with the rule.
    pub effective_date: String,
    /// The document, its publisher and the official page (the text is Wizards of the
    /// Coast's).
    pub source: RulesSource,
    pub results: Vec<RuleQueryResult>,
    /// Whether the call's text budget cut any result (each cut one says what it omitted).
    #[serde(skip_serializing_if = "is_false")]
    pub truncated: bool,
}

/// How a query was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchedAs {
    /// A rule number: `rule`, `ancestors`, `children`.
    Number,
    /// Words: `total`, `hits`, `has_more`.
    Words,
}

/// One query's answer.
#[derive(Debug, Clone, Serialize)]
pub struct RuleQueryResult {
    pub query: String,
    pub matched_as: MatchedAs,
    /// The rule asked for (a number query).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<RuleText>,
    /// Its parents, outermost (the section) first (a number query).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ancestors: Vec<RuleCite>,
    /// Its subrules in document order: every descendant when they are small enough,
    /// otherwise the direct children only (see `descendants_omitted`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<RuleText>,
    /// `children` holds direct children only; one with a `child_count` has subrules of
    /// its own — look its number up for them.
    #[serde(skip_serializing_if = "is_false")]
    pub descendants_omitted: bool,
    /// How many entries matched in all (a word query).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    /// The best matches, best first (a word query).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hits: Option<Vec<RuleHitSummary>>,
    /// More entries matched than `limit` returned.
    #[serde(skip_serializing_if = "is_false")]
    pub has_more: bool,
    /// Why this query has no answer (the others still ran).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The call's text budget cut this result; `omitted` lists what is missing.
    #[serde(skip_serializing_if = "is_false")]
    pub truncated: bool,
    /// The rule numbers (or glossary terms) the budget cut — ask for them again.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub omitted: Vec<String>,
}

/// A numbered rule's text, to quote and cite.
#[derive(Debug, Clone, Serialize)]
pub struct RuleText {
    pub number: String,
    pub kind: RuleKind,
    /// `text` is a title (`Trample`) rather than a rule.
    #[serde(skip_serializing_if = "is_false")]
    pub heading: bool,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<String>,
    /// Subrules not shown here (look the number up for them).
    #[serde(skip_serializing_if = "is_zero")]
    pub child_count: u32,
    /// The rule's page on the site (the rule asked for, not each child).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// An ancestor, enough to cite a rule in context: a heading's title, or a sentence's
/// opening ([`MAX_ANCESTOR_CHARS`]).
#[derive(Debug, Clone, Serialize)]
pub struct RuleCite {
    pub number: String,
    pub text: String,
}

/// One word-search hit: a numbered rule or a glossary term.
#[derive(Debug, Clone, Serialize)]
pub struct RuleHitSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    /// The glossary term (a glossary hit has no number).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
    pub kind: RuleKind,
    #[serde(skip_serializing_if = "is_false")]
    pub heading: bool,
    /// The rule's text (a heading's title) or the glossary definition.
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<String>,
    /// The hit's parents, outermost (the section) first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ancestors: Vec<RuleCite>,
    /// Subrules under the hit — look its number up for them.
    #[serde(skip_serializing_if = "is_zero")]
    pub child_count: u32,
    /// The rule's page on the site; for a glossary term (it has no page), the rules page
    /// searching for it, where it ranks first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl RuleCite {
    fn new(reference: RuleRef) -> Self {
        Self {
            text: if reference.heading {
                reference.text
            } else {
                truncate_chars(&reference.text, MAX_ANCESTOR_CHARS)
            },
            number: reference.number,
        }
    }
}

impl RuleText {
    /// An entry as served; `keep_child_count` only where the subtree is not inlined.
    fn new(entry: RuleEntry, keep_child_count: bool, url: Option<String>) -> Self {
        Self {
            number: entry.number,
            kind: entry.kind,
            heading: entry.heading,
            text: entry.text,
            examples: entry.examples,
            child_count: if keep_child_count {
                entry.child_count
            } else {
                0
            },
            url,
        }
    }
}

impl RuleHitSummary {
    fn new(links: &Links, game: &str, hit: RuleHit) -> Self {
        Self {
            url: match (hit.number.as_deref(), hit.term.as_deref()) {
                (Some(number), _) => Some(links.rule_page(game, number)),
                (None, Some(term)) => Some(links.rules_search_page(game, term)),
                (None, None) => None,
            },
            number: hit.number,
            term: hit.term,
            kind: hit.kind,
            heading: hit.heading,
            text: hit.text,
            examples: hit.examples,
            ancestors: hit.ancestors.into_iter().map(RuleCite::new).collect(),
            child_count: hit.child_count,
        }
    }

    /// What `omitted` names this hit by: its number, or a glossary hit's term.
    fn key(&self) -> String {
        self.number
            .clone()
            .or_else(|| self.term.clone())
            .unwrap_or_default()
    }
}

impl RuleQueryResult {
    fn new(query: String, matched_as: MatchedAs) -> Self {
        Self {
            query,
            matched_as,
            rule: None,
            ancestors: Vec::new(),
            children: Vec::new(),
            descendants_omitted: false,
            total: None,
            hits: None,
            has_more: false,
            error: None,
            truncated: false,
            omitted: Vec::new(),
        }
    }

    fn from_lookup(query: String, links: &Links, game: &str, found: RuleLookup) -> Self {
        let deeper = found.descendants_omitted;
        let url = Some(links.rule_page(game, &found.rule.number));
        Self {
            rule: Some(RuleText::new(found.rule, true, url)),
            ancestors: found.ancestors.into_iter().map(RuleCite::new).collect(),
            children: found
                .children
                .into_iter()
                .map(|child| RuleText::new(child, deeper, None))
                .collect(),
            descendants_omitted: deeper,
            ..Self::new(query, MatchedAs::Number)
        }
    }

    fn from_search(query: String, links: &Links, game: &str, found: RuleSearch) -> Self {
        let hits: Vec<RuleHitSummary> = found
            .hits
            .into_iter()
            .map(|hit| RuleHitSummary::new(links, game, hit))
            .collect();
        Self {
            total: Some(found.total),
            has_more: found.total > hits.len(),
            hits: Some(hits),
            ..Self::new(query, MatchedAs::Words)
        }
    }
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Read the Magic: The Gathering Comprehensive Rules — the official rulebook (layers, \
         priority, the stack, replacement effects, state-based actions, combat, every keyword's \
         full rule). Each query (up to 10) is either a rule number (\"702.19b\", \"704\", \"7\" \
         for a section), which returns that rule with its parent rules and its subrules (a big \
         rule lists its subrules' numbers and headings — look one up for its text), or words, \
         which return up to `limit` matching rules and glossary terms: every word must start a \
         word in the rule text or glossary term, in any order, singular and plural matching \
         each other (\"ability\" finds \"abilities\"), and headings and glossary terms \
         matching the words rank first (so \"state-based actions\" answers rule 704 first). \
         The rule asked for and every hit carry a link to its page (a glossary term's is the \
         rules page searching for it); subrules listed under a rule carry their number only. \
         The answer carries the rules' `effective_date` and source: when you answer a rules question from it, quote \
         or paraphrase the rule text and cite the rule numbers and that effective date. A \
         number that is not in the rules answers an `error` for that query — it is never \
         searched as words. One call returns at most about 50 KB of rule text: a result cut \
         to fit says `truncated` and lists the `omitted` numbers to ask for again (with none \
         listed, ask that query again on its own). This tool \
         returns the rules' text; it does not rule on a game situation — you reason from the \
         text. The Comprehensive Rules do not cover tournament policy (the Magic Tournament \
         Rules and Infraction Procedure Guide are not included). A card's own rulings come \
         from get_card with `include: [\"rulings\"]`; a keyword's reminder text from \
         search_keywords (whose `rule` number can be looked up here).",
        input_schema::<SearchRulesInput>(),
    )
    .with_title("Search the Comprehensive Rules")
    .with_annotations(read_only("Search the Comprehensive Rules"))
}

/// Validate the input before any query runs: an out-of-range call is rejected whole — the
/// count, each query's length, each word query's word cap (the core search's own), `limit`.
fn validate(input: &SearchRulesInput) -> Result<(Vec<String>, usize), ToolFailure> {
    if input.queries.is_empty() || input.queries.len() > MAX_QUERIES {
        return Err(ToolFailure::new(format!(
            "queries must contain between 1 and {MAX_QUERIES} entries"
        )));
    }
    let queries = trimmed_queries(&input.queries, MAX_QUERY_CHARS)?;
    for query in &queries {
        search_words(query).map_err(|e| ToolFailure::new(app_error_message(&e)))?;
    }
    let limit = check_range(
        "limit",
        input.limit.unwrap_or(DEFAULT_HIT_LIMIT),
        MAX_HIT_LIMIT,
    )?;
    Ok((queries, usize::from(limit)))
}

/// Characters a rule number is quoted or bracketed with, before it.
const NUMBER_OPENERS: &[char] = &['(', '[', '{', '"', '\'', '“', '‘', '«'];
/// Characters that close a quoted or bracketed rule number, or end the sentence it was
/// pasted from, after it.
const NUMBER_CLOSERS: &[char] = &[
    ')', ']', '}', '"', '\'', '”', '’', '»', ',', ';', ':', '.', '!', '?',
];
/// What may sit between a `rule` / `CR` prefix (or nothing) and the number: a colon or dot,
/// a section or number sign, an opening bracket or quote, and spaces.
const NUMBER_LEADERS: &[char] = &[':', '.', '§', '#'];

/// The canonical rule number a query asks for, if it is shaped like one: `702.19b`,
/// `702.19B.`, with a leading `rule` / `CR` (`rule 704`, `CR 702.19b`, `rule: 704`,
/// `CR702.19b`) or `§` (`§702.19b`), and the brackets, quotes and trailing punctuation a
/// number is pasted with (`(702.19b)`, `"704"`, `702.19b,`). This is only a pre-trim of that
/// wrapping: whether what is left is a rule number is still [`normalize_number`]'s call — the
/// one parser the REST route reads too — so a word query that merely contains digits
/// (`draw 2 cards`, `20 life`) stays a word search, and a number-shaped one the rulebook
/// lacks is a "no such rule" answer, never a word search.
fn as_rule_number(query: &str) -> Option<String> {
    let lower = query.to_ascii_lowercase();
    let wrapped = lower
        .trim_start_matches(|c: char| c.is_whitespace() || NUMBER_OPENERS.contains(&c))
        .trim_end_matches(|c: char| c.is_whitespace() || NUMBER_CLOSERS.contains(&c));
    let unprefixed = ["rule", "cr"]
        .iter()
        .find_map(|prefix| wrapped.strip_prefix(prefix))
        .unwrap_or(wrapped);
    let bare = unprefixed.trim_start_matches(|c: char| {
        c.is_whitespace() || NUMBER_LEADERS.contains(&c) || NUMBER_OPENERS.contains(&c)
    });
    normalize_number(bare)
}

/// One query's full answer, before the budget.
fn answer(
    book: &Rulebook,
    links: &Links,
    game: &str,
    query: String,
    limit: usize,
) -> Result<RuleQueryResult, ToolFailure> {
    if let Some(number) = as_rule_number(&query) {
        return Ok(match book.lookup(&number) {
            Some(found) => RuleQueryResult::from_lookup(query, links, game, found),
            None => RuleQueryResult {
                error: Some(format!(
                    "there is no rule {number} in the Comprehensive Rules (effective {}); \
                     check the number, or search with words instead",
                    book.effective_date()
                )),
                ..RuleQueryResult::new(query, MatchedAs::Number)
            },
        });
    }
    let found = book.search(&query, limit)?;
    Ok(RuleQueryResult::from_search(query, links, game, found))
}

/// The serialized size of a value — what the budget counts.
fn json_len<T: Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
}

/// The bytes one element adds to a JSON array: itself and a separating comma.
fn element_len<T: Serialize>(value: &T) -> usize {
    json_len(value).saturating_add(1)
}

/// Fit `result` into `remaining` bytes. A result that fits is kept whole; otherwise it keeps
/// its rule (a number query) and as many leading children or hits as fit beside the list of
/// the rest's numbers (`omitted`); when not even that fits, it is a stub — its query alone,
/// `truncated`, to be asked again on its own. Returns the result and the bytes it spends:
/// at most `remaining`, but for a stub, whose bytes [`answer_all`] reserves beforehand.
fn fit(mut result: RuleQueryResult, remaining: usize) -> (RuleQueryResult, usize) {
    let whole = json_len(&result);
    if whole <= remaining {
        return (result, whole);
    }
    let kept = match result.matched_as {
        MatchedAs::Number => {
            let children = std::mem::take(&mut result.children);
            result.omitted = children.iter().map(|c| c.number.clone()).collect();
            keep_leading(&mut result, children, remaining, |r, c| r.children.push(c))
        }
        MatchedAs::Words => {
            let hits = result.hits.take().unwrap_or_default();
            result.omitted = hits.iter().map(RuleHitSummary::key).collect();
            result.hits = Some(Vec::new());
            keep_leading(&mut result, hits, remaining, |r, h| {
                if let Some(hits) = r.hits.as_mut() {
                    hits.push(h);
                }
            })
        }
    };
    result = match kept {
        Some(_) => RuleQueryResult {
            truncated: !result.omitted.is_empty(),
            ..result
        },
        None => stub(result),
    };
    let spent = json_len(&result);
    (result, spent)
}

/// Move items from the front of `items` into `result` (via `push`) while the result —
/// with every not-yet-kept item's key still listed in `omitted` — stays within
/// `remaining`. `None` when the result does not fit even with none kept.
fn keep_leading<T: Serialize>(
    result: &mut RuleQueryResult,
    items: Vec<T>,
    remaining: usize,
    push: impl Fn(&mut RuleQueryResult, T),
) -> Option<usize> {
    // Room for the `"children":[]` / first-element framing the empty result lacks.
    const FRAMING: usize = 16;
    // A cut result says so: count its `"truncated":true` from the start (`fit` clears it
    // again if nothing ends up omitted).
    result.truncated = true;
    let mut used = json_len(result).saturating_add(FRAMING);
    if used > remaining {
        return None;
    }
    let mut kept = 0;
    for item in items {
        let key_len = result.omitted.first().map_or(0, element_len);
        let cost = element_len(&item);
        if used.saturating_add(cost).saturating_sub(key_len) > remaining {
            break;
        }
        used = used.saturating_add(cost).saturating_sub(key_len);
        result.omitted.remove(0);
        push(result, item);
        kept += 1;
    }
    Some(kept)
}

/// A result cut to its query alone: ask it again, on its own.
fn stub(result: RuleQueryResult) -> RuleQueryResult {
    RuleQueryResult {
        truncated: true,
        ..RuleQueryResult::new(result.query, result.matched_as)
    }
}

/// The bytes `query`'s stub spends — what [`answer_all`] reserves for a query still to come.
fn stub_len(query: &str) -> usize {
    // A number query's stub and a words one's differ only in `matched_as`; take the longer.
    json_len(&stub(RuleQueryResult::new(
        query.to_string(),
        MatchedAs::Number,
    )))
}

/// Answer every query against `book`, sharing [`RESULT_BUDGET_BYTES`] in query order. Before
/// each result is fitted, the stubs of the queries after it are set aside, so a later query
/// that gets no room still has the bytes to say so and `results` stays within the budget.
fn answer_all(
    book: &Rulebook,
    links: &Links,
    game: &str,
    queries: Vec<String>,
    limit: usize,
) -> Result<SearchRulesOutput, ToolFailure> {
    let stubs: Vec<usize> = queries.iter().map(|q| stub_len(q)).collect();
    let mut remaining = RESULT_BUDGET_BYTES;
    let mut results = Vec::with_capacity(queries.len());
    for (index, query) in queries.into_iter().enumerate() {
        let reserved: usize = stubs[index + 1..].iter().sum();
        let (result, spent) = fit(
            answer(book, links, game, query, limit)?,
            remaining.saturating_sub(reserved),
        );
        remaining = remaining.saturating_sub(spent);
        results.push(result);
    }
    Ok(SearchRulesOutput {
        effective_date: book.effective_date().to_string(),
        source: book.source(),
        truncated: results.iter().any(|r| r.truncated),
        results,
    })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: SearchRulesInput,
) -> Result<SearchRulesOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (queries, limit) = validate(&input)?;
    let book = rules::rulebook(&game).ok_or_else(|| {
        ToolFailure::new(format!(
            "there are no Comprehensive Rules for game '{game}'"
        ))
    })?;
    answer_all(book, ctx.links, &game, queries, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> &'static Rulebook {
        rules::rulebook("mtg").expect("the vendored rulebook")
    }

    fn links() -> Links {
        Links::new("https://cards.example")
    }

    fn ask(queries: &[&str], limit: usize) -> SearchRulesOutput {
        let queries = queries.iter().map(|q| q.to_string()).collect();
        answer_all(book(), &links(), "mtg", queries, limit).expect("answers")
    }

    fn input(queries: Vec<String>, limit: Option<u8>) -> SearchRulesInput {
        SearchRulesInput {
            queries,
            limit,
            game: None,
        }
    }

    #[test]
    fn caps_refuse_the_whole_call() {
        assert!(validate(&input(vec![], None)).is_err());
        let eleven = (0..11).map(|i| i.to_string()).collect();
        assert!(validate(&input(eleven, None)).is_err());
        assert!(validate(&input(vec!["a".repeat(201)], None)).is_err());
        assert!(validate(&input(vec![" ".into()], None)).is_err());
        let words = vec!["a ".repeat(33)];
        let failure = validate(&input(words, None)).expect_err("33 words");
        assert!(failure.0.contains("32 words"), "{}", failure.0);
        assert!(validate(&input(vec!["x".into()], Some(0))).is_err());
        assert!(validate(&input(vec!["x".into()], Some(21))).is_err());
        let (queries, limit) = validate(&input(vec!["  layers ".into()], None)).expect("valid");
        assert_eq!(queries, ["layers"]);
        assert_eq!(limit, usize::from(DEFAULT_HIT_LIMIT));
    }

    #[test]
    fn a_query_is_a_rule_number_with_or_without_a_prefix() {
        assert_eq!(as_rule_number("702.19B.").as_deref(), Some("702.19b"));
        assert_eq!(as_rule_number("rule 704").as_deref(), Some("704"));
        assert_eq!(as_rule_number("CR 7").as_deref(), Some("7"));
        assert_eq!(as_rule_number("layers"), None);
        assert_eq!(as_rule_number("702.19b trample"), None);
        assert_eq!(as_rule_number("12"), None);
    }

    #[test]
    fn a_rule_number_pasted_with_punctuation_is_still_a_number() {
        for (query, number) in [
            ("702.19b,", "702.19b"),
            ("702.19b;", "702.19b"),
            ("702.19b:", "702.19b"),
            ("702.19b).", "702.19b"),
            ("(702.19b)", "702.19b"),
            ("[702.19b]", "702.19b"),
            ("\"702.19b\"", "702.19b"),
            ("'704'", "704"),
            ("“702.19b”", "702.19b"),
            ("CR702.19b", "702.19b"),
            ("cr. 702.19b", "702.19b"),
            ("CR: 702.19B", "702.19b"),
            ("rule: 704", "704"),
            ("Rule704.", "704"),
            ("rule #704", "704"),
            ("§702.19b", "702.19b"),
            ("§ 704", "704"),
            ("(CR 702.19b)", "702.19b"),
            ("rule (702.19b)", "702.19b"),
            ("  7.  ", "7"),
        ] {
            assert_eq!(as_rule_number(query).as_deref(), Some(number), "{query}");
        }
        // Words that merely hold digits, or begin like a prefix, stay word searches.
        for query in [
            "draw 2 cards",
            "20 life",
            "(20)",
            "rules",
            "crew",
            "creature",
            "rule",
            "cr",
            "§",
            "702.19b trample",
            "rule 702.19b, 702.19c",
            "layer 7",
            "1,000",
        ] {
            assert_eq!(as_rule_number(query), None, "{query}");
        }
    }

    #[test]
    fn a_punctuated_number_takes_the_number_path_never_the_word_search() {
        // Found: the rule itself, as the bare number answers it.
        let bare = ask(&["702.19b"], 5);
        for query in [
            "702.19b,",
            "(702.19b)",
            "CR702.19b",
            "§702.19b",
            "rule: 702.19b",
        ] {
            let out = ask(&[query], 5);
            let result = &out.results[0];
            assert_eq!(result.matched_as, MatchedAs::Number, "{query}");
            assert_eq!(result.query, query);
            assert_eq!(
                result.rule.as_ref().map(|r| &r.number),
                bare.results[0].rule.as_ref().map(|r| &r.number),
                "{query}"
            );
            assert!(result.hits.is_none(), "{query}");
        }
        // Not in the rulebook: the per-query "no such rule", still never a word search.
        let out = ask(&["(999.9z),"], 5);
        let result = &out.results[0];
        assert_eq!(result.matched_as, MatchedAs::Number);
        assert!(result.rule.is_none() && result.hits.is_none());
        assert!(
            result
                .error
                .as_deref()
                .is_some_and(|e| e.contains("there is no rule 999.9z")),
            "{:?}",
            result.error
        );
        // A word query holding digits is still a word search.
        let out = ask(&["20 life"], 5);
        assert_ne!(out.results[0].matched_as, MatchedAs::Number);
    }

    #[test]
    fn a_number_answers_the_rule_its_parents_and_its_subrules() {
        let out = ask(&["702.19"], 5);
        assert_eq!(out.effective_date, book().effective_date());
        let result = &out.results[0];
        assert_eq!(result.matched_as, MatchedAs::Number);
        let rule = result.rule.as_ref().expect("the rule");
        assert_eq!(rule.text, "Trample");
        assert_eq!(
            rule.url.as_deref(),
            Some("https://cards.example/rules/mtg/702.19")
        );
        let chain: Vec<&str> = result.ancestors.iter().map(|a| a.number.as_str()).collect();
        assert_eq!(chain, ["7", "702"]);
        assert!(result.children.iter().any(|c| c.number == "702.19b"));
        assert!(result.children.iter().all(|c| c.url.is_none()));
        assert!(!result.truncated && !out.truncated);
    }

    #[test]
    fn a_number_the_rules_lack_is_an_error_never_a_word_search() {
        let out = ask(&["999.9", "layers"], 5);
        let miss = &out.results[0];
        assert_eq!(miss.matched_as, MatchedAs::Number);
        assert!(miss.rule.is_none() && miss.hits.is_none());
        assert!(
            miss.error
                .as_deref()
                .is_some_and(|e| e.contains("no rule 999.9"))
        );
        assert!(out.results[1].hits.as_ref().is_some_and(|h| !h.is_empty()));
    }

    #[test]
    fn a_big_rule_lists_its_children_with_their_counts() {
        let out = ask(&["702"], 5);
        let result = &out.results[0];
        assert!(result.descendants_omitted);
        let trample = result
            .children
            .iter()
            .find(|c| c.number == "702.19")
            .expect("Trample's heading");
        assert!(trample.child_count > 0, "a child says it has subrules");
    }

    #[test]
    fn a_word_hit_carries_its_citation_context() {
        let out = ask(&["state-based actions"], 5);
        let hits = out.results[0].hits.as_ref().expect("hits");
        assert_eq!(hits[0].number.as_deref(), Some("704"));
        let json = serde_json::to_value(&out).expect("json");
        // Empty / false fields are skipped.
        let first = &json["results"][0];
        assert!(first.get("rule").is_none());
        assert!(first.get("truncated").is_none());
        assert!(json.get("truncated").is_none());
        assert_eq!(json["source"]["publisher"], "Wizards of the Coast");
    }

    #[test]
    fn the_budget_bounds_the_worst_case_and_says_what_it_cut() {
        // The biggest answers in the file, as many times as a call allows, and a mix.
        let long_words = "layer ".repeat(32);
        // The longest stub echoes: a 200-character query JSON-escapes to ≈1.2 KB of control
        // characters (`\u0001`, six bytes each) or 800 bytes of emoji, behind big answers.
        let control = "\u{1}".repeat(MAX_QUERY_CHARS);
        let emoji = "\u{1F600}".repeat(MAX_QUERY_CHARS);
        let behind = |echo: &str| {
            let mut queries = vec!["707"; 3];
            queries.extend(vec![echo; MAX_QUERIES - 3]);
            queries.iter().map(|q| q.to_string()).collect::<Vec<_>>()
        };
        let worst: [Vec<String>; 11] = [
            vec!["707".into(); MAX_QUERIES],
            vec!["702".into(); MAX_QUERIES],
            vec!["701".into(); MAX_QUERIES],
            vec!["creature".into(); MAX_QUERIES],
            vec!["layers".into(); MAX_QUERIES],
            vec![long_words.trim().into(); MAX_QUERIES],
            [
                "707", "702", "701", "layers", "creature", "613", "704", "7", "100", "601",
            ]
            .map(String::from)
            .to_vec(),
            behind(&control),
            behind(&emoji),
            vec![control.clone(); MAX_QUERIES],
            vec![emoji.clone(); MAX_QUERIES],
        ];
        for queries in worst {
            let queries: Vec<&str> = queries.iter().map(String::as_str).collect();
            let out = ask(&queries, usize::from(MAX_HIT_LIMIT));
            let size = json_len(&out);
            let results: usize = out.results.iter().map(json_len).sum();
            println!(
                "{:?}…: {size} bytes ({results} in results)",
                queries[0].chars().take(8).collect::<String>()
            );
            assert!(size <= MAX_OUTPUT_BYTES, "{queries:?}: {size} bytes");
            // Every stub is paid for inside the budget.
            assert!(
                results <= RESULT_BUDGET_BYTES,
                "{queries:?}: results {results} bytes"
            );
            if !out.truncated {
                // An all-small call (every echo query matches nothing) is never cut.
                continue;
            }
            // The first answer is always whole (the largest is ≈25 KB).
            assert!(!out.results[0].truncated, "{queries:?}");
            // Every cut says so.
            for result in out.results.iter().filter(|r| r.truncated) {
                let stub = result.rule.is_none() && result.hits.is_none();
                assert!(stub || !result.omitted.is_empty(), "{queries:?}");
            }
        }
    }

    #[test]
    fn a_cut_word_search_keeps_its_best_hits_and_names_the_rest() {
        let result = answer(book(), &links(), "mtg", "creature".into(), 20).expect("answers");
        let whole = json_len(&result);
        let (cut, spent) = fit(result, whole / 2);
        assert!(spent <= whole / 2, "{spent} > {}", whole / 2);
        assert!(cut.truncated);
        let kept = cut.hits.as_ref().expect("hits").len();
        assert!(kept > 0 && kept < 20, "{kept}");
        assert_eq!(kept + cut.omitted.len(), 20);
        assert_eq!(cut.total.map(|t| t > 20), Some(true));
    }

    /// A cut result is charged everything it serializes — its `truncated` flag included —
    /// at budgets from its stub's size up to its whole size. Every `SWEEP_STRIDE`th byte,
    /// not every byte (≈ 2 ms a fit in a debug build): an uncounted field of `n ≥ stride`
    /// bytes overflows over a run of `n` consecutive budgets below each cut point, which a
    /// stride that size still lands in (the 17-byte `,"truncated":true` did).
    #[test]
    fn a_cut_result_never_spends_past_its_budget() {
        const SWEEP_STRIDE: usize = 8;
        for (query, limit) in [("707", 5), ("creature", 20)] {
            let full = answer(book(), &links(), "mtg", query.into(), limit).unwrap();
            let whole = json_len(&full);
            let floor = stub_len(query);
            let mut cuts = 0;
            for remaining in (floor..whole).step_by(SWEEP_STRIDE) {
                let (cut, spent) = fit(full.clone(), remaining);
                assert_eq!(spent, json_len(&cut));
                let stub = cut.rule.is_none() && cut.hits.is_none();
                if !stub {
                    cuts += 1;
                    assert!(
                        spent <= remaining,
                        "{query}: {spent} bytes spent of {remaining}"
                    );
                }
            }
            assert!(cuts > 0, "{query}: never cut, only stubbed");
        }
    }

    #[test]
    fn a_result_with_no_room_is_its_query_alone() {
        let result = answer(book(), &links(), "mtg", "707".into(), 5).expect("answers");
        let (cut, spent) = fit(result, 0);
        assert!(cut.truncated && cut.rule.is_none() && cut.children.is_empty());
        assert!(cut.omitted.is_empty());
        assert_eq!(cut.query, "707");
        assert_eq!(spent, json_len(&cut));
    }

    #[test]
    fn a_cut_rule_keeps_its_text_and_leading_children() {
        let result = answer(book(), &links(), "mtg", "707".into(), 5).expect("answers");
        let children = result.children.len();
        let (cut, spent) = fit(result, 8 * 1024);
        assert!(spent <= 8 * 1024, "{spent}");
        assert!(cut.truncated && cut.rule.is_some());
        assert!(!cut.children.is_empty());
        assert_eq!(cut.children.len() + cut.omitted.len(), children);
        // `omitted` continues where `children` stops.
        assert_ne!(cut.children.last().map(|c| &c.number), cut.omitted.first());
    }

    /// The description and the server instructions say what grounds an answer: cite the
    /// numbers and the effective date; tournament policy is not in the CR; rulings and
    /// reminder text live in their own tools.
    #[test]
    fn the_description_and_instructions_say_how_to_cite() {
        let description = tool().description.unwrap_or_default().to_string();
        for phrase in [
            "cite the rule numbers and that effective date",
            "do not cover tournament policy",
            "Magic Tournament Rules and Infraction Procedure Guide",
            "does not rule on a game situation",
            "get_card with `include: [\"rulings\"]`",
            "search_keywords",
            "never searched as words",
            "about 50 KB",
        ] {
            assert!(description.contains(phrase), "{phrase}");
        }
        assert!(description.contains("A card's own rulings come from get_card"));
        let instructions = crate::mcp::server::INSTRUCTIONS;
        assert!(instructions.contains("search_rules for rules questions"));
        assert!(instructions.contains("cite the rule numbers and its effective_date"));
    }

    /// The measurements behind the caps (run with `--nocapture` to read them).
    #[test]
    fn measure_the_largest_answers() {
        let mut largest = (String::new(), 0);
        for number in book().numbers().map(str::to_string).collect::<Vec<_>>() {
            let result = answer(book(), &links(), "mtg", number.clone(), 5).expect("answers");
            let size = json_len(&result);
            if size > largest.1 {
                largest = (number, size);
            }
        }
        println!(
            "largest single rule answer: {} at {} bytes",
            largest.0, largest.1
        );
        assert!(
            largest.1 <= RESULT_BUDGET_BYTES,
            "one query always fits whole"
        );
        for words in ["creature", "player", "the", "layers", "state-based actions"] {
            let result = answer(book(), &links(), "mtg", words.into(), 20).expect("answers");
            println!("{words:?} × 20 hits: {} bytes", json_len(&result));
        }
    }
}
