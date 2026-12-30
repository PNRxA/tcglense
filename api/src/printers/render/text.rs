//! Rich-text tokenising and word wrapping for the print layout — pure, with text measurement
//! injected ([`Measurer`]), so it is unit-tested without a font.

use std::sync::LazyLock;

use regex::Regex;

/// A font as the layout reasons about it (CSS-like: `size` is the em in dots).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontSpec {
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
}

impl FontSpec {
    pub const fn new(size: f32, weight: u16) -> Self {
        Self {
            size,
            weight,
            italic: false,
        }
    }
}

/// Width oracle for text runs and mana symbols.
pub trait Measurer {
    fn text(&self, text: &str, font: FontSpec) -> f32;
    /// Advance width of a `{body}` symbol drawn at `size` (glyph disc, or its text fallback).
    fn symbol(&self, body: &str, size: f32) -> f32;
}

/// A run of text in one style, or one `{…}` symbol (its body: `G`, `T`, `2/W`).
#[derive(Debug, Clone, PartialEq)]
pub enum RichRun {
    Text {
        text: String,
        bold: bool,
        italic: bool,
    },
    Symbol {
        body: String,
    },
}

impl RichRun {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text {
            text: text.into(),
            bold: false,
            italic: false,
        }
    }

    fn styled(text: impl Into<String>, bold: bool, italic: bool) -> Self {
        Self::Text {
            text: text.into(),
            bold,
            italic,
        }
    }
}

/// A run placed on a wrapped line at horizontal offset `x`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedRun {
    pub x: f32,
    pub width: f32,
    pub run: RichRun,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WrappedLine {
    pub runs: Vec<PlacedRun>,
    pub width: f32,
}

impl WrappedLine {
    pub fn has_symbol(&self) -> bool {
        self.runs
            .iter()
            .any(|placed| matches!(placed.run, RichRun::Symbol { .. }))
    }
}

/// The concrete font a run is drawn in, given its block's base font.
pub fn run_font(run: &RichRun, base: FontSpec) -> FontSpec {
    match run {
        RichRun::Symbol { .. } => base,
        RichRun::Text { bold, italic, .. } => FontSpec {
            size: base.size,
            weight: if *bold {
                base.weight.max(700)
            } else {
                base.weight
            },
            italic: *italic || base.italic,
        },
    }
}

/// A symbol's disc as a multiple of the font size it is set in: bigger than the text, so the
/// glyph inside still reads on receipt paper (unlike a real card, where it is under the em).
const SYMBOL_RATIO: f32 = 1.24;

/// Size a symbol is drawn at inside text of `font_size`.
pub fn symbol_size(font_size: f32) -> f32 {
    (font_size * SYMBOL_RATIO).round()
}

/// The (whole) font size whose [`symbol_size`] is `size` — for a block sized by its symbols,
/// i.e. the mana cost.
pub fn font_size_for_symbol(size: f32) -> f32 {
    (size / SYMBOL_RATIO).round()
}

fn run_width(run: &RichRun, base: FontSpec, measure: &dyn Measurer) -> f32 {
    match run {
        RichRun::Symbol { body } => measure.symbol(body, symbol_size(base.size)),
        RichRun::Text { text, .. } => measure.text(text, run_font(run, base)),
    }
}

static SYMBOL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{([^{}]+)\}").expect("valid symbol regex"));
// A planeswalker loyalty ability's cost at the start of a paragraph: `+1:`, `−2:`, `0:`, `−X:`.
static LOYALTY_COST_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([+−-]?(?:\d+|X)):\s*").expect("valid loyalty regex"));

/// Split one paragraph of rules text into runs: `{…}` symbols become symbol runs,
/// parenthesised reminder text is italic, and a leading planeswalker loyalty cost is bold.
pub fn tokenize_rules(paragraph: &str) -> Vec<RichRun> {
    let mut runs = Vec::new();
    let mut text = paragraph;
    if let Some(cost) = LOYALTY_COST_RE.captures(text) {
        runs.push(RichRun::styled(format!("{}: ", &cost[1]), true, false));
        text = &text[cost[0].len()..];
    }
    // Walk symbols first, then split each text stretch on parentheses, tracking nesting
    // depth across stretches (reminder text often contains symbols: "({T}: Add {G}.)").
    let mut depth = 0usize;
    let mut push_text = |runs: &mut Vec<RichRun>, chunk: &str| {
        let mut start = 0;
        for (i, ch) in chunk.char_indices() {
            if ch == '(' {
                if i > start {
                    runs.push(RichRun::styled(&chunk[start..i], false, depth > 0));
                }
                depth += 1;
                start = i;
            } else if ch == ')' {
                runs.push(RichRun::styled(&chunk[start..=i], false, depth > 0));
                depth = depth.saturating_sub(1);
                start = i + 1;
            }
        }
        if start < chunk.len() {
            runs.push(RichRun::styled(&chunk[start..], false, depth > 0));
        }
    };
    let mut last = 0;
    for m in SYMBOL_RE.captures_iter(text) {
        let whole = m.get(0).expect("match");
        if whole.start() > last {
            push_text(&mut runs, &text[last..whole.start()]);
        }
        runs.push(RichRun::Symbol {
            body: m[1].to_string(),
        });
        last = whole.end();
    }
    if last < text.len() {
        push_text(&mut runs, &text[last..]);
    }
    runs.retain(|run| match run {
        RichRun::Symbol { .. } => true,
        RichRun::Text { text, .. } => !text.is_empty(),
    });
    runs
}

/// A mana cost (`{2}{G}{G}`) as symbol runs; anything outside braces stays text.
pub fn tokenize_cost(cost: &str) -> Vec<RichRun> {
    let mut runs = Vec::new();
    let mut last = 0;
    for m in SYMBOL_RE.captures_iter(cost) {
        let whole = m.get(0).expect("match");
        if whole.start() > last {
            runs.push(RichRun::text(&cost[last..whole.start()]));
        }
        runs.push(RichRun::Symbol {
            body: m[1].to_string(),
        });
        last = whole.end();
    }
    if last < cost.len() {
        runs.push(RichRun::text(&cost[last..]));
    }
    runs.retain(|run| match run {
        RichRun::Symbol { .. } => true,
        RichRun::Text { text, .. } => !text.trim().is_empty(),
    });
    runs
}

/// Total advance width of runs laid end to end.
pub fn measure_runs(runs: &[RichRun], base: FontSpec, measure: &dyn Measurer) -> f32 {
    runs.iter().map(|run| run_width(run, base, measure)).sum()
}

struct Word {
    pieces: Vec<RichRun>,
    /// Width of the whitespace before this word (in the style of that whitespace).
    space_before: f32,
    space_run: Option<RichRun>,
}

/// Break runs into unbreakable words (pieces between whitespace, symbols glued to text).
fn to_words(runs: &[RichRun], base: FontSpec, measure: &dyn Measurer) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut current: Vec<RichRun> = Vec::new();
    let mut pending_space: Option<RichRun> = None;
    let flush =
        |words: &mut Vec<Word>, current: &mut Vec<RichRun>, pending: &mut Option<RichRun>| {
            if current.is_empty() {
                return;
            }
            let first = words.is_empty();
            let space_before = match (&pending, first) {
                (Some(space), false) => run_width(space, base, measure),
                _ => 0.0,
            };
            words.push(Word {
                pieces: std::mem::take(current),
                space_before,
                space_run: if first { None } else { pending.clone() },
            });
            *pending = None;
        };
    for run in runs {
        let RichRun::Text { text, bold, italic } = run else {
            current.push(run.clone());
            continue;
        };
        // `split(/(\s+)/)`: alternating non-space and whitespace stretches.
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let space = rest.starts_with(char::is_whitespace);
            let end = rest
                .char_indices()
                .find(|(_, c)| c.is_whitespace() != space)
                .map_or(rest.len(), |(i, _)| i);
            let (part, tail) = rest.split_at(end);
            if space {
                flush(&mut words, &mut current, &mut pending_space);
                pending_space = Some(RichRun::styled(" ", *bold, *italic));
            } else {
                current.push(RichRun::styled(part, *bold, *italic));
            }
            rest = tail;
        }
    }
    flush(&mut words, &mut current, &mut pending_space);
    words
}

fn same_style(a: &RichRun, b: &RichRun) -> bool {
    match (a, b) {
        (
            RichRun::Text {
                bold: ab,
                italic: ai,
                ..
            },
            RichRun::Text {
                bold: bb,
                italic: bi,
                ..
            },
        ) => ab == bb && ai == bi,
        _ => false,
    }
}

/// Split a word wider than a whole line into line-sized chunks, character by character.
fn split_long_word(
    word: Word,
    max_width: f32,
    base: FontSpec,
    measure: &dyn Measurer,
) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut chunk: Vec<RichRun> = Vec::new();
    let mut chunk_width = 0.0f32;
    let push = |out: &mut Vec<Word>, chunk: &mut Vec<RichRun>, chunk_width: &mut f32| {
        if !chunk.is_empty() {
            out.push(Word {
                pieces: std::mem::take(chunk),
                space_before: 0.0,
                space_run: None,
            });
        }
        *chunk_width = 0.0;
    };
    for piece in &word.pieces {
        let RichRun::Text { text, bold, italic } = piece else {
            let w = run_width(piece, base, measure);
            if chunk_width + w > max_width && !chunk.is_empty() {
                push(&mut out, &mut chunk, &mut chunk_width);
            }
            chunk.push(piece.clone());
            chunk_width += w;
            continue;
        };
        for ch in text.chars() {
            let run = RichRun::styled(ch.to_string(), *bold, *italic);
            let w = run_width(&run, base, measure);
            if chunk_width + w > max_width && !chunk.is_empty() {
                push(&mut out, &mut chunk, &mut chunk_width);
            }
            match chunk.last_mut() {
                Some(prev @ RichRun::Text { .. }) if same_style(prev, &run) => {
                    if let RichRun::Text { text, .. } = prev {
                        text.push(ch);
                    }
                }
                _ => chunk.push(run),
            }
            chunk_width += w;
        }
    }
    push(&mut out, &mut chunk, &mut chunk_width);
    if let Some(first) = out.first_mut() {
        first.space_before = word.space_before;
        first.space_run = word.space_run;
    }
    out
}

/// Greedy word wrap of rich runs into lines no wider than `max_width`. Breaks only at
/// whitespace; a single word wider than a line is split by characters. Adjacent same-style
/// text on a line is merged back into one run.
pub fn wrap_rich(
    runs: &[RichRun],
    max_width: f32,
    base: FontSpec,
    measure: &dyn Measurer,
) -> Vec<WrappedLine> {
    let words: Vec<Word> = to_words(runs, base, measure)
        .into_iter()
        .flat_map(|word| {
            if measure_runs(&word.pieces, base, measure) > max_width {
                split_long_word(word, max_width, base, measure)
            } else {
                vec![word]
            }
        })
        .collect();
    let mut lines = Vec::new();
    let mut line: Vec<PlacedRun> = Vec::new();
    let mut x = 0.0f32;
    let push_line = |lines: &mut Vec<WrappedLine>, line: &mut Vec<PlacedRun>, x: &mut f32| {
        if !line.is_empty() {
            lines.push(WrappedLine {
                runs: merge_runs(std::mem::take(line), base, measure),
                width: *x,
            });
        }
        *x = 0.0;
    };
    for word in words {
        let width = measure_runs(&word.pieces, base, measure);
        if !line.is_empty() && x + word.space_before + width > max_width {
            push_line(&mut lines, &mut line, &mut x);
        }
        if !line.is_empty()
            && let Some(space) = &word.space_run
        {
            line.push(PlacedRun {
                x,
                width: word.space_before,
                run: space.clone(),
            });
            x += word.space_before;
        }
        for piece in word.pieces {
            let w = run_width(&piece, base, measure);
            line.push(PlacedRun {
                x,
                width: w,
                run: piece,
            });
            x += w;
        }
    }
    push_line(&mut lines, &mut line, &mut x);
    lines
}

fn merge_runs(runs: Vec<PlacedRun>, base: FontSpec, measure: &dyn Measurer) -> Vec<PlacedRun> {
    let mut out: Vec<PlacedRun> = Vec::new();
    for placed in runs {
        if let Some(prev) = out.last_mut()
            && same_style(&prev.run, &placed.run)
            && let (RichRun::Text { text: a, .. }, RichRun::Text { text: b, .. }) =
                (&mut prev.run, &placed.run)
        {
            a.push_str(b);
            prev.width = run_width(&prev.run, base, measure);
            continue;
        }
        out.push(placed);
    }
    // A style change can leave a lone space run; drop trailing whitespace-only runs.
    while matches!(out.last(), Some(PlacedRun { run: RichRun::Text { text, .. }, .. }) if text.trim().is_empty())
    {
        out.pop();
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fixed-advance measurer: every character is `size / 2` wide (bold a touch wider), a
    /// symbol is its size plus 2 — enough to pin the wrap without a font.
    pub(crate) struct Mono;

    impl Measurer for Mono {
        fn text(&self, text: &str, font: FontSpec) -> f32 {
            let per = if font.weight >= 700 { 0.55 } else { 0.5 };
            text.chars().count() as f32 * font.size * per
        }
        fn symbol(&self, _body: &str, size: f32) -> f32 {
            size + 2.0
        }
    }

    const BASE: FontSpec = FontSpec::new(20.0, 500);

    fn texts(line: &WrappedLine) -> Vec<String> {
        line.runs
            .iter()
            .map(|p| match &p.run {
                RichRun::Text { text, .. } => text.clone(),
                RichRun::Symbol { body } => format!("{{{body}}}"),
            })
            .collect()
    }

    #[test]
    fn rules_text_splits_symbols_reminder_text_and_a_loyalty_cost() {
        let runs = tokenize_rules("+1: Draw a card. ({T}: Add {G}.)");
        assert_eq!(
            runs,
            vec![
                RichRun::styled("+1: ", true, false),
                RichRun::styled("Draw a card. ", false, false),
                RichRun::styled("(", false, true),
                RichRun::Symbol { body: "T".into() },
                RichRun::styled(": Add ", false, true),
                RichRun::Symbol { body: "G".into() },
                RichRun::styled(".)", false, true),
            ]
        );
        assert_eq!(
            tokenize_rules("−X: Destroy it.")[0],
            RichRun::styled("−X: ", true, false)
        );
    }

    #[test]
    fn a_cost_is_symbols_with_stray_text_kept() {
        assert_eq!(
            tokenize_cost("{2}{G/U} // {W}"),
            vec![
                RichRun::Symbol { body: "2".into() },
                RichRun::Symbol { body: "G/U".into() },
                RichRun::text(" // "),
                RichRun::Symbol { body: "W".into() },
            ]
        );
    }

    #[test]
    fn a_symbol_is_bigger_than_the_text_it_is_set_in() {
        for size in 12..40 {
            let size = size as f32;
            assert!(symbol_size(size) > size, "{size}");
        }
        assert_eq!(symbol_size(21.0), 26.0);
        assert_eq!(symbol_size(18.0), 22.0);
    }

    #[test]
    fn wrapping_breaks_at_spaces_and_merges_same_style_runs() {
        // 10 dots a character: "Flying, vigilance" is 170 wide.
        let lines = wrap_rich(
            &tokenize_rules("Flying, vigilance and haste"),
            130.0,
            BASE,
            &Mono,
        );
        let got: Vec<Vec<String>> = lines.iter().map(texts).collect();
        assert_eq!(
            got,
            vec![
                vec!["Flying,".to_string()],
                vec!["vigilance and".to_string()],
                vec!["haste".to_string()],
            ]
        );
        assert_eq!(lines[1].width, 130.0);
    }

    #[test]
    fn a_word_wider_than_the_line_is_split_by_characters() {
        let lines = wrap_rich(&[RichRun::text("abcdefghij")], 35.0, BASE, &Mono);
        let got: Vec<Vec<String>> = lines.iter().map(texts).collect();
        assert_eq!(
            got,
            vec![
                vec!["abc".to_string()],
                vec!["def".into()],
                vec!["ghi".into()],
                vec!["j".into()]
            ]
        );
    }

    #[test]
    fn symbols_stay_glued_to_their_word() {
        let lines = wrap_rich(&tokenize_rules("Pay {2}{G}: go"), 70.0, BASE, &Mono);
        let got: Vec<Vec<String>> = lines.iter().map(texts).collect();
        assert_eq!(
            got,
            vec![
                vec!["Pay".to_string()],
                vec!["{2}".to_string(), "{G}".into(), ":".into()],
                vec!["go".to_string()],
            ]
        );
    }
}
