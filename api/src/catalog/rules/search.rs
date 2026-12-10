//! The rules search: every word of the query, anywhere in an entry, headings first.
//!
//! **The match** is the every-word rule the keyword glossary and the universal search
//! use — every whitespace-separated word (split and capped by the shared
//! [`crate::handlers::shared::search_words`], so past 32 words is the same `422`), in any
//! order, case-insensitively — with two refinements prose needs and names don't:
//!
//! - a word matches at the **start of a word** in the text, not anywhere inside one, or
//!   `layers` would find every `players` (≈1,500 lines) before the layer rules; and
//! - singular and plural match each other: a plural also matches its singular (`layers`
//!   → `layer`, `abilities` → `ability`), and a singular ending in a consonant + `y` also
//!   matches its `-ies` plural (`ability` → `abilities`, `copy` → `copies`), so the natural
//!   question finds the rule whichever number it says it in. Every other regular plural
//!   (`layers`, `phases`, `costs`) already starts with its singular, so the word-start
//!   match covers that direction on its own.
//!
//! Both sides are [`fold`]ed: lower-cased, curly quotes and apostrophes straightened and
//! en/em dashes made `-`, so `can't` finds the CR's `can’t`. The served text keeps the
//! CR's own typography.
//!
//! **The ranking**, best first, each tier in document order (numbered entries, then the
//! glossary): the rule whose number *is* the query (`702.19b`); a heading or glossary term
//! equal to the query; one starting with it; one containing every word; then every other
//! entry whose text or examples contain every word. So `state-based actions` answers
//! `704. State-Based Actions` and the glossary's own term before the rules that mention
//! them, and `layers` the glossary's `Layer` before the `613.1` layer rules.
//!
//! **Bounds.** The query is at most [`MAX_QUERY_CHARS`] characters (a `422` past it) and the
//! answer at most [`MAX_SEARCH_LIMIT`] hits, plus the `total` that matched. A hit's text is
//! never truncated: the longest entry in the file is ≈3.2 KB.

use serde::Serialize;

use super::{RuleKind, RuleRef, Rulebook, count};
use crate::error::AppError;
use crate::handlers::shared::search_words;

/// Hits a search answers when the caller names no `limit`.
pub const DEFAULT_SEARCH_LIMIT: usize = 10;
/// The most hits a search answers. Like the tag lookups': a browse page's filter box wants
/// a fuller page than an autocomplete.
pub const MAX_SEARCH_LIMIT: usize = 50;
/// The longest query, in characters (after trimming). Far past any real question; the
/// guard keeps the per-entry scan cheap.
pub const MAX_QUERY_CHARS: usize = 200;

/// One search hit: a numbered entry, or a glossary term.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RuleHit {
    /// The rule number (`702.19b`); `null` for a glossary term.
    pub number: Option<String>,
    /// The glossary term (`Layer`); `null` for a numbered entry.
    pub term: Option<String>,
    pub kind: RuleKind,
    /// The rule's text (a heading's title) or the glossary definition, CR typography kept.
    pub text: String,
    /// Whether `text` is a title rather than a rule (see `RuleEntry::heading`).
    pub heading: bool,
    /// The rule's `Example:` paragraphs, prefix dropped. Empty for a glossary term.
    pub examples: Vec<String>,
    /// The entry's parents, outermost (the section) first. Empty for a section and for a
    /// glossary term.
    pub ancestors: Vec<RuleRef>,
    /// How many direct children (subrules) the entry has; `0` for a glossary term.
    pub child_count: u32,
}

/// A search's answer: how many entries matched, and the best `limit` of them.
#[derive(Debug, Clone)]
pub struct RuleSearch {
    pub total: usize,
    pub hits: Vec<RuleHit>,
}

/// Ranking tiers, best first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    Number,
    Exact,
    Prefix,
    HeadingWords,
    Body,
}

/// Where a hit lives: a numbered entry, or a glossary entry.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Entry(usize),
    Glossary(usize),
}

impl Rulebook {
    /// Search the rules for `term`: the best `limit` hits (at most [`MAX_SEARCH_LIMIT`])
    /// and the total that matched. A blank term answers nothing; past
    /// [`MAX_QUERY_CHARS`] characters or 32 words is a `Validation` error (`422`).
    pub fn search(&self, term: &str, limit: usize) -> Result<RuleSearch, AppError> {
        let mut matched = self.matches(term)?;
        // Tier first, then document order (every entry, then the glossary).
        matched.sort_unstable();
        let total = matched.len();
        let hits = matched
            .into_iter()
            .take(limit.min(MAX_SEARCH_LIMIT))
            .map(|(_, slot)| self.hit(slot))
            .collect();
        Ok(RuleSearch { total, hits })
    }

    /// Every entry and glossary term matching `term`, with its tier, unsorted.
    fn matches(&self, term: &str) -> Result<Vec<(Tier, Slot)>, AppError> {
        let term = term.trim();
        if term.chars().count() > MAX_QUERY_CHARS {
            return Err(AppError::Validation(format!(
                "rules search accepts at most {MAX_QUERY_CHARS} characters"
            )));
        }
        let words: Vec<String> = search_words(term)?
            .into_iter()
            .map(|word| clean_word(&fold(word)))
            .filter(|word| !word.is_empty())
            .collect();
        let number_hit = self.index_of(term);
        if words.is_empty() && number_hit.is_none() {
            return Ok(Vec::new());
        }
        let query_phrase = phrase(&fold(term));

        let mut matched: Vec<(Tier, Slot)> = Vec::new();
        for (index, node) in self.entries.iter().enumerate() {
            let tier = if number_hit == Some(index) {
                Some(Tier::Number)
            } else if node.heading {
                heading_tier(&node.text, &query_phrase, &words)
                    .or_else(|| every_word(&node.haystack, &words).then_some(Tier::Body))
            } else {
                every_word(&node.haystack, &words).then_some(Tier::Body)
            };
            if let Some(tier) = tier {
                matched.push((tier, Slot::Entry(index)));
            }
        }
        for (index, entry) in self.glossary.iter().enumerate() {
            let tier = heading_tier(&entry.term, &query_phrase, &words)
                .or_else(|| every_word(&entry.haystack, &words).then_some(Tier::Body));
            if let Some(tier) = tier {
                matched.push((tier, Slot::Glossary(index)));
            }
        }
        Ok(matched)
    }

    fn hit(&self, slot: Slot) -> RuleHit {
        match slot {
            Slot::Entry(index) => {
                let node = &self.entries[index];
                RuleHit {
                    number: Some(node.number.clone()),
                    term: None,
                    kind: node.kind,
                    text: node.text.clone(),
                    heading: node.heading,
                    examples: node.examples.clone(),
                    ancestors: self.ancestors(index),
                    child_count: count(node.children.len()),
                }
            }
            Slot::Glossary(index) => {
                let entry = &self.glossary[index];
                RuleHit {
                    number: None,
                    term: Some(entry.term.clone()),
                    kind: RuleKind::Glossary,
                    text: entry.definition.clone(),
                    heading: false,
                    examples: Vec::new(),
                    ancestors: Vec::new(),
                    child_count: 0,
                }
            }
        }
    }
}

/// How a heading (or glossary term) ranks against the query, if it matches on its own.
fn heading_tier(title: &str, query_phrase: &str, words: &[String]) -> Option<Tier> {
    let title_phrase = phrase(&fold(title));
    if title_phrase.is_empty() || query_phrase.is_empty() {
        return None;
    }
    if title_phrase == query_phrase {
        Some(Tier::Exact)
    } else if title_phrase.starts_with(query_phrase) {
        Some(Tier::Prefix)
    } else if every_word(&fold(title), words) {
        Some(Tier::HeadingWords)
    } else {
        None
    }
}

/// Fold text for matching: lower-case, curly quotes and apostrophes straightened, the
/// dash family (hyphens, en/em dashes, minus) made `-`. Applied to both the query and
/// the text, so `can't` matches `can’t` and `state—based` `state-based`.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' => out.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' => out.push('"'),
            '\u{2010}'..='\u{2015}' | '\u{2212}' => out.push('-'),
            _ => out.extend(ch.to_lowercase()),
        }
    }
    out
}

/// A query word with the quoting and sentence punctuation around it dropped (`"trample",`
/// → `trample`); inner punctuation (`can't`, `702.19b`, `+1/+1`) stays.
fn clean_word(word: &str) -> String {
    word.trim_matches('"')
        .trim_end_matches([',', '.', ';', ':', '?', '!', ')'])
        .trim_start_matches('(')
        .trim_matches('"')
        .to_string()
}

/// Every query word found at a word start in `haystack` (or its singular, for a plural;
/// or its `-ies` plural, for a singular in consonant + `y`).
fn every_word(haystack: &str, words: &[String]) -> bool {
    !words.is_empty()
        && words.iter().all(|word| {
            word_start_match(haystack, word)
                || singular(word).is_some_and(|stem| word_start_match(haystack, &stem))
                || plural_ies(word).is_some_and(|plural| word_start_match(haystack, &plural))
        })
}

/// `needle` occurs in `haystack` at the start of a word: at the very start, or after a
/// character that isn't a letter or digit. A needle that itself starts with punctuation
/// (`+1/+1`, `{t}`) may match anywhere.
fn word_start_match(haystack: &str, needle: &str) -> bool {
    let anchored = needle.starts_with(char::is_alphanumeric);
    haystack.match_indices(needle).any(|(at, _)| {
        !anchored
            || haystack[..at]
                .chars()
                .next_back()
                .is_none_or(|before| !before.is_alphanumeric())
    })
}

/// The singular of a plural-looking word, if it looks like one: `abilities` → `ability`,
/// `layers` → `layer`, `player's` → `player`; `pass`, `its` and `as` are left alone.
fn singular(word: &str) -> Option<String> {
    if let Some(stem) = word.strip_suffix("'s") {
        return (!stem.is_empty()).then(|| stem.to_string());
    }
    if word.len() > 4
        && let Some(stem) = word.strip_suffix("ies")
    {
        return Some(format!("{stem}y"));
    }
    if word.len() > 3 && word.ends_with('s') && !word.ends_with("ss") {
        return Some(word[..word.len() - 1].to_string());
    }
    None
}

/// The `-ies` plural of a singular ending in a consonant + `y`: `ability` → `abilities`,
/// `copy` → `copies`, `library` → `libraries`; `play`, `any` and `ally's` are left alone.
/// The one regular plural a singular is not a prefix of (`layer` already starts `layers`).
fn plural_ies(word: &str) -> Option<String> {
    let stem = word.strip_suffix('y')?;
    let before = stem.chars().next_back()?;
    (word.len() > 3 && before.is_ascii_alphabetic() && !"aeiou".contains(before))
        .then(|| format!("{stem}ies"))
}

/// A folded title or query as comparable words: split on everything but letters, digits
/// and apostrophes, each word singularised, joined by single spaces. `State-Based
/// Actions` and `state based actions` are both `state based action`.
fn phrase(folded: &str) -> String {
    folded
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|word| word.trim_matches('\''))
        .filter(|word| !word.is_empty())
        .map(|word| singular(word).unwrap_or_else(|| word.to_string()))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_straightens_typography() {
        assert_eq!(fold("Can’t “Trample” — Ok"), "can't \"trample\" - ok");
    }

    #[test]
    fn words_match_at_word_starts_only() {
        assert!(word_start_match("each player", "play"));
        assert!(!word_start_match("players", "layers"));
        assert!(word_start_match("state-based", "based"));
        assert!(word_start_match("gets +1/+1", "+1/+1"));
    }

    #[test]
    fn plurals_fold_to_their_singulars() {
        assert_eq!(singular("layers").as_deref(), Some("layer"));
        assert_eq!(singular("abilities").as_deref(), Some("ability"));
        assert_eq!(singular("player's").as_deref(), Some("player"));
        assert_eq!(singular("pass"), None);
        assert_eq!(singular("its"), None);
        assert_eq!(phrase("state-based actions"), "state based action");
        assert_eq!(
            phrase(&fold("Handling Triggered Abilities")),
            "handling triggered ability"
        );
    }

    #[test]
    fn singulars_in_y_fold_to_their_ies_plurals() {
        assert_eq!(plural_ies("ability").as_deref(), Some("abilities"));
        assert_eq!(plural_ies("copy").as_deref(), Some("copies"));
        assert_eq!(plural_ies("library").as_deref(), Some("libraries"));
        assert_eq!(plural_ies("play"), None);
        assert_eq!(plural_ies("any"), None);
        assert_eq!(plural_ies("layer"), None);
        let words = |q: &str| vec![q.to_string()];
        assert!(every_word(
            "handling triggered abilities",
            &words("ability")
        ));
        assert!(every_word(
            "handling triggered abilities",
            &words("abilities")
        ));
        assert!(every_word("an ability", &words("abilities")));
        assert!(!every_word("an ability", &words("abilitie")));
    }

    fn vendored() -> &'static Rulebook {
        crate::catalog::rules::rulebook(crate::scryfall::GAME).expect("mtg has rules")
    }

    /// Every slot a query matches, in a stable order, tiers dropped.
    fn matched_slots(term: &str) -> Vec<Slot> {
        let mut slots: Vec<Slot> = vendored()
            .matches(term)
            .expect("a valid query")
            .into_iter()
            .map(|(_, slot)| slot)
            .collect();
        slots.sort_unstable();
        slots
    }

    /// The fold is symmetric: the singular and the plural find the same entries.
    #[test]
    fn a_singular_and_its_plural_match_the_same_entries() {
        for (singular, plural) in [
            ("ability", "abilities"),
            ("triggered ability", "triggered abilities"),
            ("copy", "copies"),
            ("library", "libraries"),
            ("layer", "layers"),
            ("phase", "phases"),
            ("cost", "costs"),
        ] {
            let one = matched_slots(singular);
            let many = matched_slots(plural);
            println!("{singular:?}: {} · {plural:?}: {}", one.len(), many.len());
            assert!(!one.is_empty(), "{singular:?} matches nothing");
            assert!(
                one == many,
                "{singular:?} and {plural:?} match different entries"
            );
        }
    }
}
