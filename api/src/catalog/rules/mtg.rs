//! Magic: The Gathering's Comprehensive Rules, vendored verbatim.
//!
//! `mtg/comprehensive-rules.txt` is the official file exactly as Wizards publishes it
//! (UTF-8 with a BOM, CRLF line endings — a sibling `.gitattributes` keeps git from
//! normalising them), linked from [`SOURCE`]'s page. Replace it with
//! `scripts/update-comprehensive-rules.sh`, never by hand-editing: an update should be a
//! re-download, and the tests below pin what the parser must still find in it.

use std::sync::LazyLock;

use super::{Rulebook, RulesSource};

/// The vendored rules file.
const TEXT: &str = include_str!("mtg/comprehensive-rules.txt");

/// The attribution every MTG rules response carries.
pub const SOURCE: RulesSource = RulesSource {
    name: "Magic: The Gathering Comprehensive Rules",
    publisher: "Wizards of the Coast",
    url: "https://magic.wizards.com/en/rules",
};

/// Parsed and indexed on first read (~90 ms in an unoptimised test build); nothing forces
/// it at boot.
pub(super) static RULEBOOK: LazyLock<Rulebook> = LazyLock::new(|| Rulebook::build(TEXT, SOURCE));

/// The effective date of the vendored file, ISO `YYYY-MM-DD` — the one deliberate pin every
/// Rust test that names the date reads, so an update (`scripts/update-comprehensive-rules.sh`)
/// is a conscious bump of this line, checked against the file's own "effective as of" line
/// by `the_vendored_file_parses_whole`.
#[cfg(test)]
pub(crate) const VENDORED_EFFECTIVE_DATE: &str = "2026-11-06";

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::{RuleKind, parse, rulebook};
    use super::*;

    fn book() -> &'static Rulebook {
        rulebook(crate::scryfall::GAME).expect("mtg has rules")
    }

    #[test]
    fn the_vendored_file_parses_whole() {
        let parsed = parse::parse(TEXT);
        // The date pin: bump `VENDORED_EFFECTIVE_DATE` with every update of the file.
        assert_eq!(
            parsed.effective_date.as_deref(),
            Some(VENDORED_EFFECTIVE_DATE),
            "the vendored file's effective date changed: bump VENDORED_EFFECTIVE_DATE in \
             api/src/catalog/rules/mtg.rs to match it"
        );
        assert_eq!(book().effective_date(), VENDORED_EFFECTIVE_DATE);

        // Lower bounds, not exact counts: an update adds rules, it doesn't halve them.
        assert!(parsed.entries.len() > 3000, "{}", parsed.entries.len());
        assert!(parsed.glossary.len() > 500, "{}", parsed.glossary.len());

        let mut seen = HashSet::new();
        for entry in &parsed.entries {
            assert!(
                seen.insert(entry.number.as_str()),
                "duplicate rule number {}",
                entry.number
            );
            assert!(
                !entry.text.trim().is_empty(),
                "{} has no text",
                entry.number
            );
            for example in &entry.examples {
                assert!(
                    !example.trim().is_empty(),
                    "{} has an empty example",
                    entry.number
                );
            }
        }
        for term in &parsed.glossary {
            assert!(!term.term.trim().is_empty());
            assert!(
                !term.definition.trim().is_empty(),
                "{} undefined",
                term.term
            );
            // The credits never leak into the glossary.
            assert_ne!(term.term, "Credits");
        }
    }

    /// The date pin is a real ISO date, and it is the one the file states in words.
    #[test]
    fn the_date_pin_matches_the_files_own_line() {
        let bytes = VENDORED_EFFECTIVE_DATE.as_bytes();
        let iso = bytes.len() == 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes
                .iter()
                .enumerate()
                .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
        assert!(
            iso,
            "VENDORED_EFFECTIVE_DATE {VENDORED_EFFECTIVE_DATE:?} is not YYYY-MM-DD"
        );
        let month: usize = VENDORED_EFFECTIVE_DATE[5..7].parse().unwrap();
        let day: u32 = VENDORED_EFFECTIVE_DATE[8..].parse().unwrap();
        let year = &VENDORED_EFFECTIVE_DATE[..4];
        const MONTHS: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        assert!((1..=12).contains(&month) && (1..=31).contains(&day));
        let line = format!(
            "These rules are effective as of {} {day}, {year}.",
            MONTHS[month - 1]
        );
        assert!(
            TEXT.lines().any(|l| l.trim() == line),
            "the vendored file has no line {line:?}: bump VENDORED_EFFECTIVE_DATE in \
             api/src/catalog/rules/mtg.rs to the file's own effective date"
        );
    }

    /// Whole-file structure: the parser never fails, so these are what notice a new CR
    /// whose shape it silently mis-reads (a line glued onto the entry above it, an entry
    /// filed parentless, a glossary block dropped).
    #[test]
    fn the_vendored_file_has_the_structure_the_parser_assumes() {
        let parsed = parse::parse(TEXT);

        // (a) Every entry's parent exists, and precedes it.
        let mut seen: HashSet<&str> = HashSet::new();
        for entry in &parsed.entries {
            if let Some(parent) = parse::parent_number(&entry.number) {
                assert!(
                    seen.contains(parent),
                    "{}'s parent {parent} is missing or comes after it — look at the lines \
                     around {} in the file: a parent the parser didn't recognise as a number \
                     was glued onto the entry before it",
                    entry.number,
                    entry.number
                );
            } else {
                assert_eq!(
                    entry.kind,
                    RuleKind::Section,
                    "{} has no parent",
                    entry.number
                );
            }
            seen.insert(&entry.number);
        }

        // (b) The entries with an indented continuation paragraph are exactly the known ones.
        // A new one means a line the grammar didn't place was joined on: read it in the file
        // and add it here only if it really is a continuation.
        let continued: HashSet<&str> = parsed
            .entries
            .iter()
            .filter(|e| e.text.contains('\n') || e.examples.iter().any(|x| x.contains('\n')))
            .map(|e| e.number.as_str())
            .collect();
        assert_eq!(
            continued,
            HashSet::from(["205.4c", "509.1b"]),
            "the set of entries with a joined continuation line changed — check each new one \
             in the vendored file"
        );

        // (c) No joined line is an example or a numbered rule the parser missed.
        for entry in &parsed.entries {
            for line in std::iter::once(&entry.text)
                .chain(&entry.examples)
                .flat_map(|t| t.split('\n'))
            {
                assert!(
                    !line.starts_with("Example"),
                    "{} holds an `Example` line the parser didn't split off: {line:?} (a new \
                     example prefix spelling?)",
                    entry.number
                );
                assert!(
                    !looks_numbered(line),
                    "{} holds a line that looks like a rule of its own: {line:?} (a new number \
                     shape parse::parse_number doesn't accept?)",
                    entry.number
                );
            }
        }

        // (d) Every blank-line-separated block between the body's `Glossary` and `Credits`
        // lines became a glossary term.
        let lines: Vec<&str> = TEXT.lines().map(str::trim).collect();
        let toc_end = lines.iter().position(|l| *l == "Credits").expect("the TOC");
        let glossary = toc_end
            + lines[toc_end..]
                .iter()
                .position(|l| *l == "Glossary")
                .expect("the body's Glossary line");
        let credits = glossary
            + lines[glossary..]
                .iter()
                .position(|l| *l == "Credits")
                .expect("the body's Credits line");
        let blocks = lines[glossary + 1..credits]
            .split(|l| l.is_empty())
            .filter(|block| !block.is_empty())
            .count();
        assert_eq!(
            parsed.glossary.len(),
            blocks,
            "the glossary has {blocks} blocks but {} terms parsed — a block was dropped (a \
             term with no definition line?) or split",
            parsed.glossary.len()
        );
    }

    /// A line opening like a rule number: three ASCII digits, optionally `.digits` and
    /// letters, an optional dot, then whitespace or the end (`702.19b `, `100.1. `, `702.`).
    fn looks_numbered(line: &str) -> bool {
        let bytes = line.as_bytes();
        if bytes.len() < 3 || !bytes[..3].iter().all(u8::is_ascii_digit) {
            return false;
        }
        let mut at = 3;
        if bytes.get(at) == Some(&b'.') && bytes.get(at + 1).is_some_and(u8::is_ascii_digit) {
            at += 1;
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            while bytes.get(at).is_some_and(u8::is_ascii_alphabetic) {
                at += 1;
            }
        }
        if bytes.get(at) == Some(&b'.') {
            at += 1;
        }
        bytes.get(at).is_none_or(u8::is_ascii_whitespace)
    }

    #[test]
    fn every_section_is_present_with_its_rules() {
        let contents = book().contents();
        let numbers: Vec<&str> = contents.iter().map(|s| s.number.as_str()).collect();
        assert_eq!(numbers, ["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
        assert_eq!(contents[0].text, "Game Concepts");
        for section in &contents {
            assert!(
                !section.rules.is_empty(),
                "section {} is empty",
                section.number
            );
            for rule in &section.rules {
                assert!(rule.number.starts_with(&section.number));
                assert_eq!(rule.number.len(), 3);
            }
        }
        // The table of contents is skipped, not parsed into the body twice.
        assert_eq!(book().numbers().filter(|n| *n == "100").count(), 1);
    }

    #[test]
    fn the_glossary_parsed() {
        let parsed = parse::parse(TEXT);
        let terms: HashSet<&str> = parsed.glossary.iter().map(|g| g.term.as_str()).collect();
        for term in ["Ability", "Layer", "Trample", "Zone-Change Triggers"] {
            assert!(terms.contains(term), "glossary lacks {term}");
        }
        let ability = parsed
            .glossary
            .iter()
            .find(|g| g.term == "Ability")
            .unwrap();
        assert!(
            ability.definition.starts_with("1. "),
            "{:?}",
            ability.definition
        );
        assert!(
            ability.definition.contains("\n2. "),
            "{:?}",
            ability.definition
        );
    }

    #[test]
    fn the_files_quirks_parse_to_the_right_numbers() {
        let book = book();
        for (number, starts) in [
            ("119.1d", "In a two-player Brawl game"),
            ("606.5", "If the total cost to activate a loyalty ability"),
            (
                "704.5aa",
                "If a player controls a permanent with start your engines!",
            ),
        ] {
            let rule = book
                .lookup(number)
                .unwrap_or_else(|| panic!("{number} missing"));
            assert_eq!(rule.rule.number, number);
            assert!(
                rule.rule.text.starts_with(starts),
                "{number}: {}",
                rule.rule.text
            );
        }
        assert_eq!(
            book.lookup("704.5aa").unwrap().rule.kind,
            RuleKind::SubSubrule
        );
        // The two indented paragraphs join the rule above them.
        let basic = book.lookup("205.4c").unwrap().rule;
        assert!(
            basic
                .text
                .contains("\nCards printed in sets prior to the Eighth Edition")
        );
        let restriction = book.lookup("509.1b").unwrap().rule;
        assert!(
            restriction
                .text
                .contains("\nA restriction may be created by an evasion")
        );
        assert_eq!(restriction.examples.len(), 1);
    }

    #[test]
    fn examples_stay_attached_to_their_rule() {
        let rule = book().lookup("613.6").unwrap().rule;
        assert!(rule.examples.len() >= 2, "{:?}", rule.examples);
        assert!(rule.examples.iter().all(|e| !e.starts_with("Example:")));
        assert!(!rule.text.contains("Example:"));
    }

    #[test]
    fn headings_are_titles_not_sentences() {
        let book = book();
        let heading = |n: &str| book.lookup(n).unwrap().rule.heading;
        for title in ["7", "702", "702.19", "701.22", "205.3", "903.12", "702.179"] {
            assert!(heading(title), "{title} should be a heading");
        }
        for sentence in ["100.1", "100.1a", "106.12", "704.5aa"] {
            assert!(!heading(sentence), "{sentence} should not be a heading");
        }
        assert_eq!(book.lookup("702.19").unwrap().rule.text, "Trample");
    }

    #[test]
    fn lookup_answers_a_subrule_with_its_parents() {
        let found = book().lookup("702.19b").expect("702.19b");
        assert_eq!(found.rule.number, "702.19b");
        let chain: Vec<&str> = found.ancestors.iter().map(|a| a.number.as_str()).collect();
        assert_eq!(chain, ["7", "702", "702.19"]);
        assert_eq!(found.ancestors[2].text, "Trample");
        assert_eq!(found.previous.as_deref(), Some("702.19a"));
        assert_eq!(found.next.as_deref(), Some("702.19c"));
        assert!(found.children.is_empty());
        assert_eq!(found.effective_date, VENDORED_EFFECTIVE_DATE);
        assert_eq!(found.source.publisher, "Wizards of the Coast");
    }

    #[test]
    fn lookup_tolerates_spelling_and_refuses_junk() {
        let book = book();
        for spelled in ["702.19B", " 702.19b. ", "702.19b."] {
            assert_eq!(book.lookup(spelled).unwrap().rule.number, "702.19b");
        }
        for junk in [
            "",
            "702.19z",
            "999",
            "0",
            "702.19bb.",
            "trample",
            "7022",
            "1".repeat(40).as_str(),
        ] {
            assert!(book.lookup(junk).is_none(), "{junk:?} should be no rule");
        }
    }

    #[test]
    fn lookup_bounds_its_children() {
        let book = book();
        // A small rule answers its whole subtree, in document order.
        let trample = book.lookup("702.19").unwrap();
        assert!(!trample.descendants_omitted);
        assert_eq!(trample.children.first().unwrap().number, "702.19a");
        assert!(
            trample
                .children
                .iter()
                .all(|c| c.number.starts_with("702.19"))
        );
        let general = book.lookup("100").unwrap();
        assert!(general.children.iter().any(|c| c.number == "100.1a"));
        assert!(!general.descendants_omitted);
        // A huge one answers its direct children, which carry their own counts.
        let keywords = book.lookup("702").unwrap();
        assert!(keywords.descendants_omitted);
        assert!(keywords.children.len() > 150);
        assert!(
            keywords
                .children
                .iter()
                .all(|c| c.kind == RuleKind::Subrule)
        );
        // `702.1` (a sentence) aside, each child is a keyword's heading.
        assert!(keywords.children.iter().filter(|c| c.heading).count() > 150);
        assert!(keywords.children.iter().any(|c| c.child_count > 0));
        // A section is a table-of-contents node: its rules, never their bodies.
        let section = book.lookup("4").unwrap();
        assert!(section.descendants_omitted);
        assert!(section.children.iter().all(|c| c.kind == RuleKind::Rule));
        assert!(section.ancestors.is_empty());
        assert_eq!(book.lookup("1").unwrap().previous, None);
    }

    /// Every rule's lookup, serialised, stays under this.
    const LOOKUP_RESPONSE_MAX_BYTES: usize = 64 * 1024;

    #[test]
    fn every_lookup_stays_under_the_byte_cap() {
        let book = book();
        let mut largest = (0, String::new());
        for number in book.numbers() {
            let found = book
                .lookup(number)
                .unwrap_or_else(|| panic!("{number} unresolvable"));
            assert_eq!(found.rule.number, number);
            let bytes = serde_json::to_vec(&found).unwrap().len();
            if bytes > largest.0 {
                largest = (bytes, number.to_string());
            }
        }
        assert!(
            largest.0 <= LOOKUP_RESPONSE_MAX_BYTES,
            "rule {} answers {} bytes",
            largest.1,
            largest.0
        );
        eprintln!("largest lookup: rule {} at {} bytes", largest.1, largest.0);
    }

    fn hit_labels(term: &str, limit: usize) -> Vec<String> {
        book()
            .search(term, limit)
            .unwrap()
            .hits
            .into_iter()
            .map(|hit| hit.number.or(hit.term).unwrap())
            .collect()
    }

    #[test]
    fn search_ranks_headings_and_terms_first() {
        let sba = hit_labels("state-based actions", 5);
        assert_eq!(sba[0], "704", "{sba:?}");
        assert_eq!(sba[1], "State-Based Actions", "{sba:?}");
        // Spelled without the hyphen, the same heading leads.
        assert_eq!(hit_labels("state based actions", 1), ["704"]);

        let layers = hit_labels("layers", 10);
        assert_eq!(layers[0], "Layer", "{layers:?}");
        assert!(
            layers[1..].iter().any(|n| n.starts_with("613.1")),
            "{layers:?}"
        );
        assert!(
            !layers.iter().any(|n| n.starts_with("102")),
            "`players` is not `layers`: {layers:?}"
        );

        let trample = hit_labels("trample", 3);
        assert_eq!(trample[0], "702.19", "{trample:?}");
    }

    /// A singular query finds the heading that says it in the `-ies` plural, among the
    /// heading-tier hits — ahead of every body hit.
    #[test]
    fn a_singular_query_finds_its_plural_heading() {
        for (query, number) in [("triggered ability", "603"), ("activated ability", "602")] {
            let hits = book().search(query, 50).unwrap().hits;
            let at = hits
                .iter()
                .position(|h| h.number.as_deref() == Some(number))
                .unwrap_or_else(|| panic!("{query:?} misses {number}"));
            println!("{query:?}: {number} at rank {}", at + 1);
            // Everything ranked above it is a heading or a glossary term, never body text.
            assert!(
                hits[..at]
                    .iter()
                    .all(|h| h.heading || h.kind == RuleKind::Glossary),
                "{query:?}: a body hit outranks {number}"
            );
        }
    }

    #[test]
    fn search_answers_a_rule_number_first() {
        let hits = book().search("702.19b", 5).unwrap();
        assert_eq!(hits.hits[0].number.as_deref(), Some("702.19b"));
        let chain: Vec<&str> = hits.hits[0]
            .ancestors
            .iter()
            .map(|a| a.number.as_str())
            .collect();
        assert_eq!(chain, ["7", "702", "702.19"]);
    }

    #[test]
    fn search_folds_typography_and_counts_every_match() {
        let book = book();
        let straight = book.search("can't be countered", 50).unwrap();
        assert!(straight.total > 0);
        assert!(
            straight
                .hits
                .iter()
                .any(|h| h.text.contains("can’t be countered"))
        );
        let curly = book.search("can’t be countered", 50).unwrap();
        assert_eq!(straight.total, curly.total);

        let cut = book.search("creature", 3).unwrap();
        assert_eq!(cut.hits.len(), 3);
        assert!(cut.total > 100);
        // The limit is capped, never an error.
        assert_eq!(book.search("creature", 10_000).unwrap().hits.len(), 50);
        assert_eq!(book.search("   ", 10).unwrap().total, 0);
        assert_eq!(book.search("zzqx nonsense", 10).unwrap().total, 0);
    }

    #[test]
    fn search_refuses_an_overlong_query() {
        let book = book();
        let long = "a".repeat(super::super::search::MAX_QUERY_CHARS + 1);
        assert!(book.search(&long, 10).is_err());
        let wordy = vec!["a"; 33].join(" ");
        assert!(book.search(&wordy, 10).is_err());
    }

    #[test]
    fn keyword_rules_resolve_by_heading() {
        let book = book();
        assert_eq!(book.keyword_rule("Trample"), Some("702.19"));
        assert_eq!(book.keyword_rule("scry"), Some("701.22"));
        assert_eq!(book.keyword_rule("Landfall"), None);
        // A heading naming two keywords answers for either.
        assert_eq!(book.keyword_rule("Untap"), Some("701.26"));
        assert_eq!(book.keyword_rule("Nightbound"), Some("702.145"));
        // `Rule` and `Section` headings never answer, only 701/702 subrules.
        assert_eq!(book.keyword_rule("General"), None);
    }

    #[test]
    #[ignore = "timing probe: cargo test parse_timing -- --ignored --nocapture"]
    fn parse_timing() {
        let start = std::time::Instant::now();
        let book = Rulebook::build(TEXT, SOURCE);
        eprintln!(
            "parsed {} entries + {} terms in {:?}",
            book.entry_count(),
            book.glossary_count(),
            start.elapsed()
        );
        for term in [
            "creature",
            "layers",
            "priority",
            "replacement effects",
            "state-based actions",
        ] {
            let start = std::time::Instant::now();
            let found = book.search(term, 8).unwrap();
            let labels: Vec<String> = found
                .hits
                .into_iter()
                .map(|h| h.number.or(h.term).unwrap())
                .collect();
            eprintln!(
                "`{term}` in {:?}: {} total, {labels:?}",
                start.elapsed(),
                found.total
            );
        }
    }
}
