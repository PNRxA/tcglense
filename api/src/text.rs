//! Display-safety predicates for untrusted text — one definition of "a character that must
//! not survive into text we show or hand on", shared by every place that cleans
//! caller-supplied text (an OAuth client's self-reported name, an MCP prompt's arguments).

/// Whether `c` is a Unicode bidirectional formatting control: the Arabic letter mark,
/// the LRM/RLM marks, the embeddings/overrides (U+202A–U+202E) and the isolates
/// (U+2066–U+2069). They are category Cf, so [`char::is_control`] (Cc only) misses them —
/// and an unterminated override in text rendered inline would visually reorder the text
/// after it.
pub fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Whether `c` is stripped from untrusted display text: a control character (Cc — newlines,
/// tabs and escapes included) or a bidi control ([`is_bidi_control`]). Other invisible
/// format characters (e.g. U+200B) are kept: they cannot reorder the surrounding text.
pub fn is_stripped_from_display(c: char) -> bool {
    c.is_control() || is_bidi_control(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_and_bidi_controls_are_stripped_but_text_is_kept() {
        for c in [
            '\n', '\r', '\t', '\u{0}', '\u{7}', '\u{1b}', '\u{7f}', '\u{85}', '\u{061C}',
            '\u{200E}', '\u{200F}', '\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}',
        ] {
            assert!(is_stripped_from_display(c), "{:?}", c);
        }
        for c in ['a', ' ', 'é', '\u{00A0}', '\u{200B}', '★', '"'] {
            assert!(!is_stripped_from_display(c), "{:?}", c);
        }
        assert!(!is_bidi_control('\n'));
    }
}
