//! The Comprehensive Rules text file → structured entries. A pure function over `&str`:
//! no I/O, no allocation beyond the result, and no panic on malformed input — a line it
//! can't place is folded into the entry before it (or dropped before the first one), so a
//! surprising future CR degrades into a slightly odd entry rather than a crash at boot.
//! The vendored file itself is pinned by the tests in [`super::mtg`].
//!
//! ## The file's shape
//!
//! ```text
//! Magic: The Gathering Comprehensive Rules        ← title (BOM first, CRLF throughout)
//! These rules are effective as of November 6, 2026.
//! Introduction … Contents                          ← preamble, then a table of contents
//! 1. Game Concepts … Glossary  Credits             ← the TOC (skipped: the same headings recur)
//! 1. Game Concepts                                 ← the body starts after the TOC's "Credits"
//! 100. General
//! 100.1. These Magic rules apply to …
//! 100.1a A two-player game is …
//! Example: …                                       ← stays attached to the rule above it
//!      An indented paragraph …                     ← a continuation of the rule above it
//! Glossary                                         ← term line, then definition line(s),
//! Abandon                                            blank-line separated
//! To turn a face-up ongoing scheme card …
//! Credits                                          ← stop: credits and legal text aren't rules
//! ```
//!
//! Number shapes (see [`parse_number`]): a section `7.`, a rule `702.`, a subrule
//! `702.19.` and a sub-subrule `702.19b`. The current file's known quirks are all
//! tolerated: a stray dot on a lettered subrule (`119.1d.`), a missing dot on a numeric one
//! (`606.5 If …`) and two-letter suffixes (`704.5aa`, the CR skips `l` and `o`).

use super::RuleKind;

/// One numbered entry, in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ParsedEntry {
    /// Canonical number: no trailing dot, lower-case letters (`702.19b`).
    pub number: String,
    pub kind: RuleKind,
    /// The rule's own text, typography kept. An indented continuation paragraph is joined
    /// on with a `\n`.
    pub text: String,
    /// Its `Example:` paragraphs, the `Example: ` prefix dropped.
    pub examples: Vec<String>,
}

/// One glossary entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ParsedGlossary {
    pub term: String,
    /// The definition's lines joined with `\n` (a term with several senses numbers them
    /// `1.` / `2.` on lines of their own).
    pub definition: String,
}

/// Everything the parser extracts.
#[derive(Debug, Default)]
pub(super) struct ParsedRules {
    /// ISO `YYYY-MM-DD`, from "These rules are effective as of November 6, 2026."
    pub effective_date: Option<String>,
    pub entries: Vec<ParsedEntry>,
    pub glossary: Vec<ParsedGlossary>,
}

const EFFECTIVE_PREFIX: &str = "These rules are effective as of ";
const EXAMPLE_PREFIX: &str = "Example: ";

/// Where in the file the line walker is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Title, effective date, introduction.
    Preamble,
    /// The table of contents — every heading the body repeats, so skipped outright.
    Contents,
    Body,
    Glossary,
    /// Credits and the legal footer: not rules.
    Done,
}

/// Parse the whole file. Tolerates a BOM and either line ending.
pub(super) fn parse(text: &str) -> ParsedRules {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = ParsedRules::default();
    let mut state = State::Preamble;
    // Whether the last thing appended to the current entry was an example, so a
    // continuation paragraph joins whatever it follows.
    let mut last_was_example = false;
    // The glossary entry being read: its term and definition lines so far.
    let mut term: Option<(String, Vec<String>)> = None;

    // `str::lines` splits on `\n` and drops a trailing `\r`, so CRLF needs nothing more.
    for raw in text.lines() {
        let blank = raw.trim().is_empty();
        match state {
            State::Preamble => {
                if let Some(rest) = raw.trim().strip_prefix(EFFECTIVE_PREFIX)
                    && out.effective_date.is_none()
                {
                    out.effective_date = parse_effective_date(rest);
                } else if raw.trim() == "Contents" {
                    state = State::Contents;
                } else if matches!(numbered_line(raw), Some((_, RuleKind::Section, _))) {
                    // No table of contents: the body starts at the first section.
                    state = State::Body;
                    body_line(raw, &mut out.entries, &mut last_was_example);
                }
            }
            State::Contents => {
                // The TOC's last line is "Credits"; the body follows it.
                if raw.trim() == "Credits" {
                    state = State::Body;
                }
            }
            State::Body => {
                if raw.trim() == "Glossary" {
                    state = State::Glossary;
                } else if !blank {
                    body_line(raw, &mut out.entries, &mut last_was_example);
                }
            }
            State::Glossary => {
                if blank {
                    flush_term(&mut term, &mut out.glossary);
                } else if let Some((_, lines)) = term.as_mut() {
                    lines.push(raw.trim().to_string());
                } else if raw.trim() == "Credits" {
                    state = State::Done;
                } else {
                    term = Some((raw.trim().to_string(), Vec::new()));
                }
            }
            State::Done => break,
        }
    }
    flush_term(&mut term, &mut out.glossary);
    out
}

/// One non-blank body line: a new numbered entry, an example, or a continuation.
fn body_line(raw: &str, entries: &mut Vec<ParsedEntry>, last_was_example: &mut bool) {
    if let Some((number, kind, text)) = numbered_line(raw) {
        entries.push(ParsedEntry {
            number,
            kind,
            text: text.to_string(),
            examples: Vec::new(),
        });
        *last_was_example = false;
        return;
    }
    // Neither of the two below can land before the first entry; dropped if they would.
    let Some(entry) = entries.last_mut() else {
        return;
    };
    let line = raw.trim();
    if let Some(example) = line.strip_prefix(EXAMPLE_PREFIX) {
        entry.examples.push(example.trim().to_string());
        *last_was_example = true;
    } else {
        // An indented paragraph (or any line the grammar doesn't place) continues the
        // paragraph before it.
        let target = match entry.examples.last_mut() {
            Some(example) if *last_was_example => example,
            _ => &mut entry.text,
        };
        target.push('\n');
        target.push_str(line);
    }
}

/// A line that opens a numbered entry: `(number, kind, text)`. Indented lines never do,
/// and a section needs its trailing dot (`7. Additional Rules`) so a stray paragraph that
/// happens to start with a digit can't open one.
fn numbered_line(raw: &str) -> Option<(String, RuleKind, &str)> {
    if raw.starts_with(char::is_whitespace) {
        return None;
    }
    let (token, rest) = raw.split_once(' ')?;
    let text = rest.trim();
    if text.is_empty() {
        return None;
    }
    let (number, kind) = parse_number(token)?;
    if kind == RuleKind::Section && !token.ends_with('.') {
        return None;
    }
    Some((number, kind, text))
}

/// Parse a rule number — `7`, `702`, `702.19`, `702.19b`, `704.5aa` — with at most one
/// trailing dot, into its canonical form and kind. Letters must already be lower-case
/// (the lookup lower-cases before calling). Anything else is `None`; cheap by
/// construction (a few byte checks, bounded by the caller's length cap).
pub(super) fn parse_number(token: &str) -> Option<(String, RuleKind)> {
    let s = token.strip_suffix('.').unwrap_or(token);
    let bytes = s.as_bytes();
    if bytes.len() == 1 {
        return (b'1'..=b'9')
            .contains(&bytes[0])
            .then(|| (s.to_string(), RuleKind::Section));
    }
    if bytes.len() < 3 || !bytes[..3].iter().all(u8::is_ascii_digit) || bytes[0] == b'0' {
        return None;
    }
    let rest = &bytes[3..];
    if rest.is_empty() {
        return Some((s.to_string(), RuleKind::Rule));
    }
    let rest = rest.strip_prefix(b".")?;
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    let letters = &rest[digits..];
    if digits == 0 || digits > 3 || letters.len() > 2 || !letters.iter().all(u8::is_ascii_lowercase)
    {
        return None;
    }
    let kind = if letters.is_empty() {
        RuleKind::Subrule
    } else {
        RuleKind::SubSubrule
    };
    Some((s.to_string(), kind))
}

/// The canonical number of an entry's parent: `702.19b` → `702.19` → `702` → `7`; a
/// section has none.
pub(super) fn parent_number(number: &str) -> Option<&str> {
    if number.len() <= 1 {
        return None;
    }
    if number.len() == 3 {
        return Some(&number[..1]);
    }
    let trimmed = number.trim_end_matches(|c: char| c.is_ascii_lowercase());
    if trimmed.len() < number.len() {
        return Some(trimmed);
    }
    number.split_once('.').map(|(rule, _)| rule)
}

/// "November 6, 2026." → `2026-11-06`.
fn parse_effective_date(rest: &str) -> Option<String> {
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
    let rest = rest.trim().trim_end_matches('.');
    let (month, rest) = rest.split_once(' ')?;
    let (day, year) = rest.split_once(',')?;
    let month = MONTHS.iter().position(|m| *m == month)? + 1;
    let day: u32 = day.trim().parse().ok().filter(|d| (1..=31).contains(d))?;
    let year: u32 = year
        .trim()
        .parse()
        .ok()
        .filter(|y| (1993..=9999).contains(y))?;
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

fn flush_term(term: &mut Option<(String, Vec<String>)>, glossary: &mut Vec<ParsedGlossary>) {
    if let Some((term, lines)) = term.take()
        && !lines.is_empty()
    {
        glossary.push(ParsedGlossary {
            term,
            definition: lines.join("\n"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_parse_with_their_kinds_and_quirks() {
        let n = parse_number;
        assert_eq!(n("7."), Some(("7".into(), RuleKind::Section)));
        assert_eq!(n("702."), Some(("702".into(), RuleKind::Rule)));
        assert_eq!(n("702.19."), Some(("702.19".into(), RuleKind::Subrule)));
        assert_eq!(n("606.5"), Some(("606.5".into(), RuleKind::Subrule)));
        assert_eq!(n("702.19b"), Some(("702.19b".into(), RuleKind::SubSubrule)));
        assert_eq!(n("119.1d."), Some(("119.1d".into(), RuleKind::SubSubrule)));
        assert_eq!(n("704.5aa"), Some(("704.5aa".into(), RuleKind::SubSubrule)));
        for bad in [
            "",
            "0",
            "0.",
            "10",
            "70",
            "7020",
            "702..",
            "702.x",
            "702.19B",
            "702.19abc",
            "702.1234",
            "702.19b.c",
            "abc",
            "1.2",
            "ab.1",
            "012",
        ] {
            assert_eq!(n(bad), None, "{bad:?} should not parse");
        }
    }

    #[test]
    fn parents_walk_up_one_level() {
        assert_eq!(parent_number("702.19b"), Some("702.19"));
        assert_eq!(parent_number("704.5aa"), Some("704.5"));
        assert_eq!(parent_number("702.19"), Some("702"));
        assert_eq!(parent_number("702"), Some("7"));
        assert_eq!(parent_number("7"), None);
    }

    #[test]
    fn a_small_document_parses_end_to_end() {
        let doc = "\u{feff}Title\r\n\r\nThese rules are effective as of February 7, 2025.\r\n\r\n\
                   Contents\r\n1. Game Concepts\r\n100. General\r\nGlossary\r\nCredits\r\n\r\n\
                   1. Game Concepts\r\n\r\n100. General\r\n\r\n100.1. A rule.\r\n\
                   Example: One.\r\nExample: Two.\r\n\r\n100.1a A subrule.\r\n     More text.\r\n\
                   stray line\r\n\r\nGlossary\r\n\r\nAbility\r\n1. Text.\r\n2. More.\r\n\r\n\
                   Termless\r\n\r\nZone\r\nA place.\r\n \r\nCredits\r\n\r\nDesigner\r\n";
        let parsed = parse(doc);
        assert_eq!(parsed.effective_date.as_deref(), Some("2025-02-07"));
        let numbers: Vec<&str> = parsed.entries.iter().map(|e| e.number.as_str()).collect();
        assert_eq!(numbers, ["1", "100", "100.1", "100.1a"]);
        assert_eq!(parsed.entries[2].examples, ["One.", "Two."]);
        assert_eq!(parsed.entries[3].text, "A subrule.\nMore text.\nstray line");
        let terms: Vec<&str> = parsed.glossary.iter().map(|g| g.term.as_str()).collect();
        // A term with no definition is dropped; credits are never read.
        assert_eq!(terms, ["Ability", "Zone"]);
        assert_eq!(parsed.glossary[0].definition, "1. Text.\n2. More.");
    }

    #[test]
    fn garbage_never_panics() {
        for doc in [
            "",
            "\u{feff}",
            "Contents",
            "Contents\nCredits\n     x\n9",
            "Glossary\n\n",
        ] {
            let parsed = parse(doc);
            assert!(parsed.entries.is_empty());
        }
    }
}
