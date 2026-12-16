//! JavaScript-compatible string helpers for the server-side page metadata.
//!
//! The head tags the API renders must be byte-identical to what `web/src/lib/pageMeta.ts`
//! produces in the browser, and that module measures and cuts strings the JavaScript way:
//! `.length` / `.slice` / `.lastIndexOf` count **UTF-16 code units**, `\s` is ECMAScript's
//! whitespace set (not Rust's `char::is_whitespace`), and a price is formatted by
//! `Number#toLocaleString('en-US')` / `Number#toFixed(2)`. Everything here reproduces one of
//! those exactly, so the Rust port in [`super::structured`] / [`super::pages`] can be a line-by-
//! line transliteration. The golden fixture (`web/src/lib/__tests__/fixtures/`) pins the result.

/// ECMAScript's `\s`: WhiteSpace + LineTerminator. Differs from [`char::is_whitespace`] in two
/// places — it includes U+FEFF and excludes U+0085 — which matters for catalog text.
pub(crate) fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// `s.length` — the UTF-16 code-unit count.
pub(crate) fn js_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `s.slice(0, end)` in UTF-16 code units. A cut through a surrogate pair keeps nothing of
/// that character (JavaScript would keep a lone high surrogate, which no serialiser emits
/// faithfully either; the fixture never cuts one).
pub(crate) fn js_slice_to(s: &str, end: usize) -> String {
    let mut units = 0;
    let mut out = String::new();
    for c in s.chars() {
        let width = c.len_utf16();
        if units + width > end {
            break;
        }
        units += width;
        out.push(c);
    }
    out
}

/// `s.lastIndexOf(' ')` in UTF-16 code units, `None` for -1.
pub(crate) fn js_last_space(s: &str) -> Option<usize> {
    let mut units = 0;
    let mut found = None;
    for c in s.chars() {
        if c == ' ' {
            found = Some(units);
        }
        units += c.len_utf16();
    }
    found
}

/// `s.replace(/\s+/g, ' ')`.
pub(crate) fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = false;
    for c in s.chars() {
        if is_js_space(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// `s.trim()`.
pub(crate) fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// `s.charAt(0).toUpperCase() + s.slice(1)` (the `capitalize` in `structuredData.ts`). The
/// first character is upper-cased whole — identical to the JavaScript for every BMP letter,
/// which is all a rarity or a product-type slug ever holds.
pub(crate) fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `text.replace(/\{([^{}]+)\}/g, '$1')` — `stripManaBraces` in `lib/mana.ts`.
pub(crate) fn strip_mana_braces(text: &str) -> String {
    replace_braced(text, |c| c != '{' && c != '}')
}

/// `cost.replace(/\{([^}]+)\}/g, '$1')` — `manaCostPlain` in `structuredData.ts` (note the
/// laxer class: a `{` may sit inside the braces).
pub(crate) fn strip_cost_braces(text: &str) -> String {
    replace_braced(text, |c| c != '}')
}

/// Replace every `{X}` (X = one or more chars accepted by `inner`) with `X`, scanning left to
/// right the way a global regex does: a `{` that doesn't open a match is kept verbatim and the
/// scan moves on one character.
fn replace_braced(text: &str, inner: impl Fn(char) -> bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' {
            let mut j = i + 1;
            while j < chars.len() && inner(chars[j]) {
                j += 1;
            }
            if j > i + 1 && j < chars.len() && chars[j] == '}' {
                out.extend(&chars[i + 1..j]);
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `clipText` in `lib/rules.ts`: collapse whitespace and trim, then — past `max` code units —
/// cut at the last word boundary that fits (dropping a trailing `,;:.`) and add an ellipsis.
pub(crate) fn clip_text(text: &str, max: usize) -> String {
    let flat = collapse_ws(text);
    let flat = js_trim(&flat);
    if js_len(flat) <= max {
        return flat.to_string();
    }
    let clipped = js_slice_to(flat, max - 1);
    let cut = match js_last_space(&clipped) {
        Some(at) if at > 0 => js_slice_to(&clipped, at),
        _ => clipped,
    };
    let cut = cut
        .strip_suffix([',', ';', ':', '.'])
        .map(str::to_string)
        .unwrap_or(cut);
    format!("{cut}…")
}

/// `Number(raw)` for the decimal strings prices travel as: trimmed, then parsed. `None` is
/// JavaScript's `NaN` for anything unparseable. (Hex/binary literals, which `Number` also
/// accepts, never occur in a price column.)
pub(crate) fn js_number(raw: &str) -> Option<f64> {
    let trimmed = js_trim(raw);
    if trimmed.is_empty() {
        // `Number('  ')` is 0; callers have already rejected the empty string itself.
        return Some(0.0);
    }
    trimmed.parse::<f64>().ok()
}

/// A non-negative decimal string (`int[.frac]`, as Rust prints an `f64` without an exponent)
/// rounded half up to 2 places — half away from zero once the caller re-applies the sign — as
/// `(integer digits, two fraction digits)`.
fn round_decimal_2dp(decimal: &str) -> (String, String) {
    let (int_part, frac_part) = decimal.split_once('.').unwrap_or((decimal, ""));
    let frac: Vec<u8> = frac_part.bytes().collect();
    let digit = |i: usize| frac.get(i).map_or(0, |b| b - b'0');
    // Round up when the third decimal is 5 or more.
    let round_up = digit(2) >= 5;
    let mut digits: Vec<u8> = int_part.bytes().map(|b| b - b'0').collect();
    digits.push(digit(0));
    digits.push(digit(1));
    if round_up {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, 1);
                break;
            }
            i -= 1;
            if digits[i] == 9 {
                digits[i] = 0;
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let split = digits.len() - 2;
    let int: String = digits[..split]
        .iter()
        .map(|d| char::from(b'0' + d))
        .collect();
    let frac: String = digits[split..]
        .iter()
        .map(|d| char::from(b'0' + d))
        .collect();
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() { "0" } else { int };
    (int.to_string(), frac)
}

/// `|n|` rounded half away from zero to 2 places from the decimal digits `digits_of` gives for
/// it, as `(integer digits, two fraction digits)`. The sign is the caller's: JavaScript keeps
/// it even when the result is zero (`(-0.001).toFixed(2)` is `-0.00`).
fn round_2dp(n: f64, digits_of: impl Fn(f64) -> String) -> (String, String) {
    round_decimal_2dp(&digits_of(n.abs()))
}

/// `n.toFixed(2)` for a finite, positive price. `toFixed` rounds the double's **exact** binary
/// expansion (Rust prints every digit of an `f64` for a large enough precision), picking the
/// larger of two equally near results on a true tie — so `1.005` (exactly
/// 1.00499999999999989…) is `1.00` and `2.675` is `2.67`.
pub(crate) fn to_fixed_2(n: f64) -> String {
    let (int, frac) = round_2dp(n, |x| format!("{x:.1100}"));
    // `toFixed`: a sign for `n < 0` (so never for `-0`).
    format!("{}{int}.{frac}", if n < 0.0 { "-" } else { "" })
}

/// `` `$${n.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}` ``
/// — a thousands-grouped, 2-dp en-US amount. Unlike `toFixed`, `Intl.NumberFormat` (ICU in
/// V8) rounds the **shortest round-trip decimal** of the double (what `String(n)` prints), half
/// away from zero (`halfExpand`): `1.005` → `$1.01`, `2.675` → `$2.68`, `0.285` → `$0.29`. Rust's
/// `Display` for `f64` prints exactly that shortest decimal, never in exponent form, so it is
/// the digit source here.
pub(crate) fn en_us_dollars(n: f64) -> String {
    let (int, frac) = round_2dp(n, |x| format!("{x}"));
    // ICU: a sign for any negative input, `-0` and values rounding to zero included.
    let negative = n.is_sign_negative();
    let mut grouped = String::with_capacity(int.len() + int.len() / 3);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("${}{grouped}.{frac}", if negative { "-" } else { "" })
}

/// `encodeURIComponent` — everything but `A–Z a–z 0–9 - _ . ! ~ * ' ( )` percent-encoded as
/// UTF-8. (The game ids and catalog ids it wraps are ASCII-safe in practice; this keeps a
/// surprising one from breaking the URL rather than trusting that.)
pub(crate) fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Percent-decode one path segment the way vue-router decodes a route param, `None` when the
/// result isn't UTF-8 (vue-router would keep the raw text; such a URL never names a catalog
/// entity, so the caller treats it as a miss).
pub(crate) fn percent_decode(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(hi * 16 + lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_measures_match_javascript() {
        assert_eq!(js_len("abc"), 3);
        // 🔥 is one char but two UTF-16 units, as in `'🔥'.length === 2`.
        assert_eq!(js_len("🔥a"), 3);
        assert_eq!(js_slice_to("🔥abc", 3), "🔥a");
        assert_eq!(js_slice_to("🔥abc", 1), "");
        assert_eq!(js_last_space("🔥 a b"), Some(4));
        assert_eq!(js_last_space("nospace"), None);
    }

    #[test]
    fn whitespace_is_ecmascripts_set() {
        assert_eq!(collapse_ws("a \u{2028}\u{2029}\u{FEFF}\tb"), "a b");
        // NEL is whitespace to Rust but not to `\s`.
        assert_eq!(collapse_ws("a\u{0085}b"), "a\u{0085}b");
        assert_eq!(js_trim("\u{FEFF} x \u{00A0}"), "x");
    }

    #[test]
    fn brace_stripping_matches_both_regexes() {
        assert_eq!(strip_mana_braces("{T}: Add {G}{G}."), "T: Add GG.");
        assert_eq!(strip_mana_braces("{W/U} {} {a{b}"), "W/U {} {ab");
        assert_eq!(strip_cost_braces("{2}{W}{U}"), "2WU");
        // The laxer cost class swallows an inner `{`.
        assert_eq!(strip_cost_braces("{{1}"), "{1");
        assert_eq!(strip_cost_braces("{unclosed"), "{unclosed");
    }

    #[test]
    fn clip_text_cuts_at_a_word_boundary() {
        assert_eq!(clip_text("  short   text ", 48), "short text");
        assert_eq!(clip_text("one two three four", 10), "one two…");
        assert_eq!(clip_text("one, two three", 6), "one…");
        assert_eq!(clip_text("abcdefghij", 5), "abcd…");
    }

    #[test]
    fn prices_format_like_the_browser() {
        // Every expectation below is Node 22's (V8 + ICU) own output for the same double.
        assert_eq!(en_us_dollars(1234.5), "$1,234.50");
        assert_eq!(en_us_dollars(0.1), "$0.10");
        assert_eq!(en_us_dollars(1_234_567.891), "$1,234,567.89");
        assert_eq!(en_us_dollars(999.995), "$1,000.00");
        assert_eq!(en_us_dollars(0.125), "$0.13"); // an exact tie rounds away from zero
        assert_eq!(en_us_dollars(999.999), "$1,000.00");
        assert_eq!(en_us_dollars(12_345.675), "$12,345.68");
        assert_eq!(en_us_dollars(0.0025), "$0.00");
        assert_eq!(en_us_dollars(1e-7), "$0.00");
        assert_eq!(en_us_dollars(1e21), "$1,000,000,000,000,000,000,000.00");
        assert_eq!(
            en_us_dollars(123_456_789_012_345_680.0),
            "$123,456,789,012,345,680.00"
        );
    }

    #[test]
    fn intl_rounds_the_shortest_decimal_while_to_fixed_rounds_the_exact_double() {
        // `toLocaleString` judges the tie on the decimal `String(n)` prints; `toFixed` on the
        // binary value, which for these sits just below the tie.
        for (n, intl, fixed) in [
            (1.005, "$1.01", "1.00"),
            (2.675, "$2.68", "2.67"),
            (0.285, "$0.29", "0.28"),
            (1.015, "$1.02", "1.01"),
            (1.025, "$1.03", "1.02"),
            (0.995, "$1.00", "0.99"),
            (0.015, "$0.02", "0.01"),
            (8.345, "$8.35", "8.35"),
            (0.005, "$0.01", "0.01"),
            (1.00500000000001, "$1.01", "1.01"),
        ] {
            assert_eq!(en_us_dollars(n), intl, "{n}.toLocaleString");
            assert_eq!(to_fixed_2(n), fixed, "{n}.toFixed(2)");
        }
        assert_eq!(to_fixed_2(12.0), "12.00");
        assert_eq!(to_fixed_2(999.995), "1000.00"); // 999.99500000000000455… exactly
        assert_eq!(en_us_dollars(-1.005), "$-1.01");
        assert_eq!(en_us_dollars(-0.001), "$-0.00");
        assert_eq!(en_us_dollars(-0.0), "$-0.00");
        assert_eq!(to_fixed_2(-0.001), "-0.00");
        assert_eq!(to_fixed_2(-0.0), "0.00");
        assert_eq!(js_number(" 12.5 "), Some(12.5));
        assert_eq!(js_number("abc"), None);
    }

    #[test]
    fn uri_component_and_percent_decoding() {
        assert_eq!(encode_uri_component("mtg"), "mtg");
        assert_eq!(encode_uri_component("a b/c&é"), "a%20b%2Fc%26%C3%A9");
        assert_eq!(
            percent_decode("First%20Strike").as_deref(),
            Some("First Strike")
        );
        assert_eq!(percent_decode("100%").as_deref(), Some("100%"));
        assert_eq!(percent_decode("%FF"), None);
    }
}
