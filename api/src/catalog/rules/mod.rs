//! The Comprehensive Rules: the rulebook behind every keyword, layer and state-based
//! action, searchable and addressable by rule number (issue #761).
//!
//! Served over `GET /api/games/{game}/rules` (the table of contents, or a search with
//! `?q=`) and `GET /api/games/{game}/rules/{number}` (one rule with its parents and
//! subrules) — [`crate::handlers::catalog::list_rules`] / [`crate::handlers::catalog::get_rule`].
//! The keyword glossary links each keyword to its own rule through
//! [`Rulebook::keyword_rule`].
//!
//! Adding a game = a `mod` beside [`mtg`] and one arm in [`rulebook`].
//!
//! ## Vendored, not ingested
//!
//! Wizards publishes the CR as one dated text file a handful of times a year, at a URL that
//! changes with every release. Like the keyword glossary ([`crate::catalog::keywords`]) it
//! belongs to the deploy, not the DB: the file is committed verbatim beside [`mtg`],
//! embedded with `include_str!`, and parsed once into an in-memory [`Rulebook`] the first
//! time anything reads it — no table, no migration, no sync pass, no outbound host, and a
//! fresh self-host answers in full before its first catalog sync. Updating it is a PR made
//! by `scripts/update-comprehensive-rules.sh` (see `docs/operations.md`).
//!
//! ## Files
//!
//! - [`parse`] — the pure text → entries parser (BOM, CRLF and the file's numbering quirks).
//! - this file — the wire types and the [`Rulebook`] index built from a parse.
//! - [`lookup`] — one rule by number, bounded; the table of contents.
//! - [`search`] — the word search over entries and the glossary.

pub mod lookup;
pub mod mtg;
mod parse;
pub mod search;

use std::collections::HashMap;

use serde::Serialize;

pub use lookup::RuleLookup;
pub use search::RuleHit;

/// The level of a Comprehensive Rules entry, read off its number's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum RuleKind {
    /// One of the nine sections: `7` ("Additional Rules").
    Section,
    /// A three-digit rule: `702` ("Keyword Abilities").
    Rule,
    /// A numbered subrule: `702.19` ("Trample"), `100.1` (a sentence).
    Subrule,
    /// A lettered subrule: `702.19b`, `704.5aa`.
    SubSubrule,
    /// A glossary term (it has no number).
    Glossary,
}

/// Who wrote the rules and where the authoritative copy lives — carried on every rules
/// response, because the text is Wizards of the Coast's, not ours.
#[derive(Debug, Clone, Copy, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RulesSource {
    /// The document's name, e.g. "Magic: The Gathering Comprehensive Rules".
    #[schema(value_type = String)]
    pub name: &'static str,
    /// Its publisher, e.g. "Wizards of the Coast".
    #[schema(value_type = String)]
    pub publisher: &'static str,
    /// The official page the current file is published on.
    #[schema(value_type = String)]
    pub url: &'static str,
}

/// One numbered entry, as the lookup serves it (the entry itself and its children).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RuleEntry {
    /// The rule number, canonical: no trailing dot, lower-case letters (`702.19b`).
    pub number: String,
    pub kind: RuleKind,
    /// The rule's text with the CR's own typography (curly quotes, em dashes). For a
    /// heading this is the title (`Trample`); an indented continuation paragraph is
    /// joined on with `\n`.
    pub text: String,
    /// Whether [`Self::text`] is a title rather than a rule: always for a section and a
    /// three-digit rule; for a numbered subrule when it titles its lettered children
    /// (`702.19 Trample`, `205.3 Subtypes`).
    pub heading: bool,
    /// The rule's `Example:` paragraphs, prefix dropped, in order. Often empty.
    pub examples: Vec<String>,
    /// How many direct children (subrules) the entry has.
    pub child_count: u32,
}

/// A pointer to an ancestor rule: enough to render a breadcrumb or cite it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RuleRef {
    pub number: String,
    pub kind: RuleKind,
    /// Its text — the title for a heading, the full sentence otherwise.
    pub text: String,
    pub heading: bool,
}

/// A three-digit rule in the table of contents.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RuleHeading {
    /// `702`.
    pub number: String,
    /// `Keyword Abilities`.
    pub text: String,
}

/// A section of the table of contents with its three-digit rules.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RulesSection {
    /// `7`.
    pub number: String,
    /// `Additional Rules`.
    pub text: String,
    pub rules: Vec<RuleHeading>,
}

/// One indexed numbered entry: the parse plus its place in the tree and its search keys.
struct Node {
    number: String,
    kind: RuleKind,
    text: String,
    heading: bool,
    examples: Vec<String>,
    parent: Option<usize>,
    children: Vec<usize>,
    /// Text + example bytes of every descendant (not the entry itself).
    subtree_bytes: usize,
    /// [`search::fold`]ed text + examples — what a body search scans.
    haystack: String,
}

/// One indexed glossary entry.
struct GlossaryNode {
    term: String,
    definition: String,
    /// [`search::fold`]ed term + definition.
    haystack: String,
}

/// A game's parsed, indexed rulebook. Built once per process (see [`rulebook`]) and read
/// through [`Self::lookup`], [`Self::search`], [`Self::contents`] and
/// [`Self::keyword_rule`].
pub struct Rulebook {
    effective_date: String,
    source: RulesSource,
    /// Numbered entries in document order (a pre-order walk of the tree).
    entries: Vec<Node>,
    glossary: Vec<GlossaryNode>,
    /// Canonical number → index into `entries`. The first occurrence wins on a duplicate
    /// (the vendored file has none — a test pins that).
    by_number: HashMap<String, usize>,
}

impl Rulebook {
    /// Parse and index a rules file. Never panics; an unparseable effective date becomes
    /// an empty string (the vendored file's is test-pinned).
    fn build(text: &str, source: RulesSource) -> Self {
        let parsed = parse::parse(text);
        let mut entries: Vec<Node> = Vec::with_capacity(parsed.entries.len());
        let mut by_number = HashMap::with_capacity(parsed.entries.len());
        for entry in parsed.entries {
            let index = entries.len();
            // Parents always precede their children, so the lookup sees them already.
            let parent = parse::parent_number(&entry.number)
                .and_then(|number| by_number.get(number).copied());
            by_number.entry(entry.number.clone()).or_insert(index);
            if let Some(parent) = parent {
                entries[parent].children.push(index);
            }
            let haystack = search::fold(&searchable(&entry.text, &entry.examples));
            entries.push(Node {
                number: entry.number,
                kind: entry.kind,
                text: entry.text,
                heading: false,
                examples: entry.examples,
                parent,
                children: Vec::new(),
                subtree_bytes: 0,
                haystack,
            });
        }
        // Children come after parents, so a reverse sweep sees every subtree complete.
        for index in (0..entries.len()).rev() {
            let node = &entries[index];
            let own = node.text.len() + node.examples.iter().map(String::len).sum::<usize>();
            let total = own + node.subtree_bytes;
            if let Some(parent) = node.parent {
                entries[parent].subtree_bytes += total;
            }
        }
        for node in &mut entries {
            node.heading = is_heading(node.kind, &node.text, !node.children.is_empty());
        }
        let glossary = parsed
            .glossary
            .into_iter()
            .map(|entry| GlossaryNode {
                haystack: search::fold(&format!("{}\n{}", entry.term, entry.definition)),
                term: entry.term,
                definition: entry.definition,
            })
            .collect();
        Rulebook {
            effective_date: parsed.effective_date.unwrap_or_default(),
            source,
            entries,
            glossary,
            by_number,
        }
    }

    /// The date the rules took effect, ISO `YYYY-MM-DD` (`2026-11-06`).
    pub fn effective_date(&self) -> &str {
        &self.effective_date
    }

    /// The attribution every response carries.
    pub fn source(&self) -> RulesSource {
        self.source
    }

    /// The `701.x` / `702.x` rule whose heading **is** this keyword name (`Trample` →
    /// `702.19`, `Scry` → `701.22`), matched case-insensitively with curly apostrophes
    /// folded — what links a glossary keyword to its rule. A heading naming two keywords
    /// answers for either (`701.26 Tap and Untap`, `702.145 Daybound and Nightbound`).
    /// `None` for a name with no rule of its own (every ability word, for one) — a variant
    /// filed under its parent's heading (Landcycling under Cycling) is not guessed at.
    pub fn keyword_rule(&self, name: &str) -> Option<&str> {
        let wanted = search::fold(name.trim());
        self.entries
            .iter()
            .find(|node| {
                node.heading
                    && node.kind == RuleKind::Subrule
                    && (node.number.starts_with("701.") || node.number.starts_with("702."))
                    && {
                        let heading = search::fold(&node.text);
                        heading == wanted || heading.split(" and ").any(|part| part == wanted)
                    }
            })
            .map(|node| node.number.as_str())
    }

    fn entry(&self, index: usize) -> RuleEntry {
        let node = &self.entries[index];
        RuleEntry {
            number: node.number.clone(),
            kind: node.kind,
            text: node.text.clone(),
            heading: node.heading,
            examples: node.examples.clone(),
            child_count: count(node.children.len()),
        }
    }

    fn reference(&self, index: usize) -> RuleRef {
        let node = &self.entries[index];
        RuleRef {
            number: node.number.clone(),
            kind: node.kind,
            text: node.text.clone(),
            heading: node.heading,
        }
    }

    /// The ancestor chain of an entry, outermost (the section) first.
    fn ancestors(&self, index: usize) -> Vec<RuleRef> {
        let mut chain = Vec::new();
        let mut cursor = self.entries[index].parent;
        while let Some(parent) = cursor {
            chain.push(self.reference(parent));
            cursor = self.entries[parent].parent;
        }
        chain.reverse();
        chain
    }
}

/// What a search scans for an entry: its text, then each example.
fn searchable(text: &str, examples: &[String]) -> String {
    let mut out = text.to_string();
    for example in examples {
        out.push('\n');
        out.push_str(example);
    }
    out
}

/// Whether an entry's text titles it. Sections and three-digit rules always do. A
/// numbered subrule does when it has children and doesn't read as a sentence — its text,
/// closing quotes and brackets aside, ends in neither `.` nor `:` (`702.19 Trample`,
/// `205.3 Subtypes`, `702.179 Start your engines!`; never `100.1 These Magic rules …`).
/// A lettered subrule never does.
fn is_heading(kind: RuleKind, text: &str, has_children: bool) -> bool {
    match kind {
        RuleKind::Section | RuleKind::Rule => true,
        RuleKind::Subrule => {
            has_children
                && !text
                    .trim_end()
                    .trim_end_matches(['\u{201D}', '\u{2019}', '"', '\'', ')', ']'])
                    .ends_with(['.', ':'])
        }
        RuleKind::SubSubrule | RuleKind::Glossary => false,
    }
}

/// A count for the wire. The rulebook is a few thousand entries, so this never saturates.
fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The rulebook for a game, parsed on first read. `None` for a game with no rules
/// vendored — the endpoints answer that with the same `404` as an unknown game.
pub fn rulebook(game: &str) -> Option<&'static Rulebook> {
    match game {
        crate::scryfall::GAME => Some(&mtg::RULEBOOK),
        _ => None,
    }
}
