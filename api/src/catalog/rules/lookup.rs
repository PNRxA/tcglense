//! One rule by number, and the table of contents.
//!
//! ## The children bound
//!
//! A rule's subtree ranges from nothing to the whole of section 7 (≈1,600 entries,
//! ≈420 KB of text). [`Rulebook::lookup`] answers **every descendant**, in document order,
//! while the descendants' text and examples total at most [`FULL_SUBTREE_MAX_BYTES`] — and
//! otherwise **direct children only**, each carrying its own `child_count`, with
//! [`RuleLookup::descendants_omitted`] set. A section always answers direct children only:
//! it is the table of contents' node, and its rules are what a reader picks from.
//!
//! Measured against the 2026-11-06 file: every three-digit rule but two fits whole (the
//! largest, `707` Copying Objects, is ≈23 KB; `100` is ≈5 KB) — so `702.19` answers all of
//! Trample's lettered subrules and `100` its whole subtree. The two that don't are `701`
//! Keyword Actions (≈78 KB, 72 headings) and `702` Keyword Abilities (≈187 KB: 196
//! headings over 578 subrules), which answer their headings. A test walks every number in
//! the vendored file and pins the serialized answer under `LOOKUP_RESPONSE_MAX_BYTES`.

use serde::Serialize;

use super::RuleHeading;
use super::{RuleEntry, RuleKind, RuleRef, Rulebook, RulesSection, RulesSource, parse};

/// The most descendant text (rule text + examples, in bytes) a lookup inlines whole.
pub const FULL_SUBTREE_MAX_BYTES: usize = 32 * 1024;

/// Longest input [`Rulebook::lookup`] will even try to parse (`704.5aa.` is 8); anything
/// longer is no rule number.
const MAX_NUMBER_LEN: usize = 16;

/// One rule, its place in the document and its subrules — the body of
/// `GET /api/games/{game}/rules/{number}`.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct RuleLookup {
    /// The date these rules took effect, ISO `YYYY-MM-DD`.
    pub effective_date: String,
    /// Attribution: the document, its publisher and the official page.
    pub source: RulesSource,
    /// The rule asked for.
    pub rule: RuleEntry,
    /// Its parents, outermost first: section → rule → subrule. Empty for a section.
    pub ancestors: Vec<RuleRef>,
    /// The entry before this one in document order (any level), for "previous" navigation.
    pub previous: Option<String>,
    /// The entry after this one in document order (any level).
    pub next: Option<String>,
    /// Every descendant in document order when the subtree is small; otherwise (and for a
    /// section, always) the direct children only — see `descendants_omitted`.
    pub children: Vec<RuleEntry>,
    /// `true` when `children` holds direct children only and at least one of them has
    /// children of its own (its `child_count`), reachable by looking that child up.
    pub descendants_omitted: bool,
}

/// Canonicalise a caller's rule number: surrounding whitespace and one trailing dot
/// dropped, letters lower-cased. `None` for anything that isn't one (cheaply: long input
/// is refused before it is looked at).
pub fn normalize_number(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_NUMBER_LEN {
        return None;
    }
    parse::parse_number(&trimmed.to_ascii_lowercase()).map(|(number, _)| number)
}

impl Rulebook {
    /// The entry index for a caller's rule number, if the rulebook has it.
    pub(super) fn index_of(&self, raw: &str) -> Option<usize> {
        let number = normalize_number(raw)?;
        self.by_number.get(&number).copied()
    }

    /// Look a rule up by number — `7`, `702`, `702.19`, `702.19b`; a trailing dot,
    /// surrounding whitespace and an upper-case letter are tolerated. `None` when it isn't
    /// a rule number or the rulebook has no such rule (the endpoint's one `404`).
    pub fn lookup(&self, number: &str) -> Option<RuleLookup> {
        let index = self.index_of(number)?;
        let node = &self.entries[index];
        let whole = node.kind != RuleKind::Section && node.subtree_bytes <= FULL_SUBTREE_MAX_BYTES;
        let (children, descendants_omitted) = if whole {
            let mut all = Vec::new();
            self.collect_descendants(index, &mut all);
            (all, false)
        } else {
            let direct: Vec<RuleEntry> = node.children.iter().map(|&c| self.entry(c)).collect();
            let deeper = direct.iter().any(|child| child.child_count > 0);
            (direct, deeper)
        };
        Some(RuleLookup {
            effective_date: self.effective_date.clone(),
            source: self.source,
            rule: self.entry(index),
            ancestors: self.ancestors(index),
            previous: index.checked_sub(1).map(|i| self.entries[i].number.clone()),
            next: self.entries.get(index + 1).map(|n| n.number.clone()),
            children,
            descendants_omitted,
        })
    }

    /// Pre-order walk of `index`'s subtree (excluding itself) — document order.
    fn collect_descendants(&self, index: usize, out: &mut Vec<RuleEntry>) {
        for &child in &self.entries[index].children {
            out.push(self.entry(child));
            self.collect_descendants(child, out);
        }
    }

    /// The table of contents: each section with its three-digit rules, in order.
    pub fn contents(&self) -> Vec<RulesSection> {
        self.entries
            .iter()
            .filter(|node| node.kind == RuleKind::Section)
            .map(|section| RulesSection {
                number: section.number.clone(),
                text: section.text.clone(),
                rules: section
                    .children
                    .iter()
                    .map(|&c| RuleHeading {
                        number: self.entries[c].number.clone(),
                        text: self.entries[c].text.clone(),
                    })
                    .collect(),
            })
            .collect()
    }

    /// How many numbered entries the rulebook holds (a test and docs aid).
    #[cfg(test)]
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// Every rule number in document order.
    #[cfg(test)]
    pub fn numbers(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|node| node.number.as_str())
    }

    /// How many glossary terms the rulebook holds.
    #[cfg(test)]
    pub fn glossary_count(&self) -> usize {
        self.glossary.len()
    }
}
