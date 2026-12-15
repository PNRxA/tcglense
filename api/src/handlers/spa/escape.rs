//! Output encoding for everything the server writes into the SPA shell.
//!
//! Every interpolated value — a card name, a set name, rules text — is catalog data, and
//! the catalog is fed by third parties (Scryfall, MTGJSON, TCGCSV). So nothing reaches the
//! HTML unencoded: text and attribute values go through [`html`], and the JSON-LD block
//! through [`json_for_script`], which keeps a `</script>` or `<!--` inside a string from
//! ending or hijacking the script element.

use serde_json::Value;

/// HTML-escape for both element text and a double- **or** single-quoted attribute value:
/// `& < > " '` become entities, everything else passes through.
pub(crate) fn html(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Serialise a JSON-LD value for a `<script type="application/ld+json">` body. JSON itself is
/// left intact (a parser reads back exactly `value`), but `<`, `>` and `&` are written as
/// `<` / `>` / `&` so no `</script>`, `<!--` or `<script` can appear in the
/// element's text, and U+2028 / U+2029 as ` ` / ` ` (legal in JSON, historically not
/// in JavaScript source). Those characters can only occur inside JSON strings, where the escape
/// means the same character.
pub(crate) fn json_for_script(value: &Value) -> String {
    // `Value`'s Display never fails; it is compact JSON.
    let raw = value.to_string();
    let mut out = String::with_capacity(raw.len() + 16);
    for c in raw.chars() {
        match c {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn html_escapes_every_markup_character() {
        assert_eq!(
            html(r#""><script>alert('x')</script> & co"#),
            "&quot;&gt;&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; &amp; co"
        );
        assert_eq!(html("plain — text ★"), "plain — text ★");
        // Already-escaped text is escaped again (it is data, not markup).
        assert_eq!(html("&amp;"), "&amp;amp;");
    }

    #[test]
    fn json_ld_cannot_break_out_of_its_script_element() {
        let value = json!({
            "name": "</script><script>alert(1)</script>",
            "x": "<!-- a & b -->",
            "sep": "\u{2028}\u{2029}",
            "quote": "\"",
        });
        let out = json_for_script(&value);
        for needle in [
            "</script", "<script", "<!--", "-->", "&", "<", ">", "\u{2028}", "\u{2029}",
        ] {
            assert!(!out.contains(needle), "{needle:?} survived in {out}");
        }
        // Still the same JSON.
        let back: Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(back, value);
    }
}
