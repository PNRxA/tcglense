//! The SPA shell as a template: the built `index.html`, split once (when the shell is
//! loaded) at the two places a page is injected.
//!
//! * **Head.** The baseline SEO tags `index.html` ships (`<title>`, the description, every
//!   `og:*` / `twitter:*`, and any robots / canonical / JSON-LD a future build adds) are cut
//!   out, and a page's full set is written where the `<title>` was — replaced, never
//!   duplicated, so the client's `usePageMeta` finds exactly one of each and updates it in
//!   place. Everything else in the head (charset, icons, theme colours, the theme script,
//!   Vite's asset tags) is kept byte for byte.
//! * **Body.** A page's plain-text summary goes *inside* `<div id="app">`: Vue's `mount`
//!   clears its container, so the app replaces the summary cleanly once the bundle runs.
//!
//! The scan understands just enough HTML for a file we build ourselves — comments, script
//! bodies (whose text may contain anything), quoted attribute values — and declines (the shell
//! is then served unmodified) when it can't find the head or the mount point.

use super::escape;
use super::pages::{DEFAULT_OG_IMAGE, PageMeta, SITE_DESCRIPTION, SITE_NAME};
use super::structured::absolute_url;

/// The `data-managed` marker the client's `usePageMeta` treats as "a per-page tag it may
/// update or remove" (robots, canonical, `og:url`, the JSON-LD).
const MANAGED: &str = r#" data-managed="seo""#;

/// `<meta name|property>` keys whose tag the injector owns.
const OWNED_META: &[&str] = &[
    "description",
    "robots",
    "og:title",
    "og:description",
    "og:type",
    "og:url",
    "og:image",
    "og:site_name",
    "twitter:card",
    "twitter:title",
    "twitter:description",
    "twitter:image",
];

/// A loaded shell: the raw file plus, when it parsed, the injection split.
#[derive(Debug)]
pub(crate) struct ShellTemplate {
    raw: String,
    /// Byte offset of `</head>` in `raw` (where a 404's robots tag goes), if found.
    head_close: Option<usize>,
    split: Option<Split>,
}

#[derive(Debug)]
struct Split {
    /// Everything up to where the page's head tags go.
    before_head_tags: String,
    /// From there to just inside `<div id="app">` (the baseline tags removed).
    before_summary: String,
    /// The rest of the document.
    after_summary: String,
}

/// A page's rendered head tags and body summary, ready to splice in.
pub(crate) struct Injection {
    pub head: String,
    pub summary: String,
}

impl ShellTemplate {
    pub(crate) fn parse(raw: String) -> Self {
        let head_close = find_ci(&raw, "</head>", 0);
        let split = split(&raw);
        if split.is_none() {
            tracing::warn!(
                "SPA shell has no recognisable <head>/<div id=\"app\">; serving it as is"
            );
        }
        Self {
            raw,
            head_close,
            split,
        }
    }

    /// The shell exactly as built — what every non-covered SPA route is served.
    pub(crate) fn raw(&self) -> &str {
        &self.raw
    }

    /// The shell with a page injected; the plain shell when the template didn't parse.
    pub(crate) fn render(&self, injection: &Injection) -> String {
        match &self.split {
            Some(s) => {
                let mut out = String::with_capacity(
                    self.raw.len() + injection.head.len() + injection.summary.len(),
                );
                out.push_str(&s.before_head_tags);
                out.push_str(&injection.head);
                out.push_str(&s.before_summary);
                out.push_str(&injection.summary);
                out.push_str(&s.after_summary);
                out
            }
            None => self.raw.clone(),
        }
    }

    /// The shell for a `404`: unchanged but for a `noindex, nofollow` robots tag (managed, so
    /// the client's not-found view keeps it) before `</head>`.
    pub(crate) fn render_not_found(&self) -> String {
        let tag = format!(r#"<meta name="robots" content="noindex, nofollow"{MANAGED}>"#);
        match self.head_close {
            Some(at) => {
                let mut out = String::with_capacity(self.raw.len() + tag.len() + 4);
                out.push_str(&self.raw[..at]);
                out.push_str("  ");
                out.push_str(&tag);
                out.push_str("\n  ");
                out.push_str(&self.raw[at..]);
                out
            }
            None => self.raw.clone(),
        }
    }
}

/// Render a page's head tags — the same set, values and defaults `usePageMeta` applies
/// (`lib/seo.ts`): a suffixed title, the site description and banner as fallbacks, `og:title`
/// / `twitter:title` without the suffix, `og:url` = the canonical.
pub(crate) fn head_tags(meta: &PageMeta, origin: &str) -> String {
    let description = meta
        .description
        .as_deref()
        .filter(|d| !d.is_empty())
        .unwrap_or(SITE_DESCRIPTION);
    let canonical = meta
        .canonical_path
        .as_deref()
        .and_then(|p| absolute_url(origin, p));
    let image = meta
        .image
        .as_deref()
        .and_then(|i| absolute_url(origin, i))
        .or_else(|| absolute_url(origin, DEFAULT_OG_IMAGE));
    let og_type = meta
        .og_type
        .as_deref()
        .filter(|t| !t.is_empty())
        .unwrap_or("website");
    let short_title = meta
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .unwrap_or(SITE_NAME);
    let robots = if meta.noindex {
        "noindex, nofollow"
    } else {
        "index, follow"
    };

    let e = escape::html;
    let mut tags: Vec<String> = vec![
        format!("<title>{}</title>", e(&meta.document_title())),
        format!(r#"<meta name="description" content="{}">"#, e(description)),
        format!(r#"<meta name="robots" content="{robots}"{MANAGED}>"#),
    ];
    if let Some(url) = &canonical {
        tags.push(format!(
            r#"<link rel="canonical" href="{}"{MANAGED}>"#,
            e(url)
        ));
    }
    tags.push(format!(
        r#"<meta property="og:site_name" content="{SITE_NAME}">"#
    ));
    tags.push(format!(
        r#"<meta property="og:type" content="{}">"#,
        e(og_type)
    ));
    tags.push(format!(
        r#"<meta property="og:title" content="{}">"#,
        e(short_title)
    ));
    tags.push(format!(
        r#"<meta property="og:description" content="{}">"#,
        e(description)
    ));
    if let Some(url) = &canonical {
        tags.push(format!(
            r#"<meta property="og:url" content="{}"{MANAGED}>"#,
            e(url)
        ));
    }
    if let Some(image) = &image {
        tags.push(format!(
            r#"<meta property="og:image" content="{}">"#,
            e(image)
        ));
    }
    let card = if image.is_some() {
        "summary_large_image"
    } else {
        "summary"
    };
    tags.push(format!(r#"<meta name="twitter:card" content="{card}">"#));
    tags.push(format!(
        r#"<meta name="twitter:title" content="{}">"#,
        e(short_title)
    ));
    tags.push(format!(
        r#"<meta name="twitter:description" content="{}">"#,
        e(description)
    ));
    if let Some(image) = &image {
        tags.push(format!(
            r#"<meta name="twitter:image" content="{}">"#,
            e(image)
        ));
    }
    if let Some(ld) = &meta.json_ld {
        tags.push(format!(
            r#"<script type="application/ld+json"{MANAGED}>{}</script>"#,
            escape::json_for_script(ld)
        ));
    }
    let mut out = String::new();
    for (i, tag) in tags.iter().enumerate() {
        if i > 0 {
            out.push_str("\n    ");
        }
        out.push_str(tag);
    }
    out.push('\n');
    out.push_str("    ");
    out
}

/// Split `raw` at the head-tag insertion point and inside `<div id="app">`, with the owned
/// baseline tags removed. `None` when the head or the mount point can't be found.
fn split(raw: &str) -> Option<Split> {
    let head_open = find_ci(raw, "<head", 0)?;
    let head_body = raw[head_open..].find('>')? + head_open + 1;
    let head_close = find_ci(raw, "</head>", head_body)?;

    // Walk the head, collecting the byte ranges of the owned tags.
    let mut removals: Vec<(usize, usize)> = Vec::new();
    let mut i = head_body;
    while i < head_close {
        let Some(rel) = raw[i..head_close].find('<') else {
            break;
        };
        let at = i + rel;
        let rest = &raw[at..];
        if rest.starts_with("<!--") {
            i = raw[at..].find("-->").map_or(head_close, |p| at + p + 3);
            continue;
        }
        let tag_end = tag_end(raw, at)?;
        let name = tag_name(&raw[at + 1..tag_end]);
        match name.as_str() {
            "title" => {
                let close = find_ci(raw, "</title>", tag_end)?;
                removals.push((at, close + "</title>".len()));
                i = close + "</title>".len();
            }
            "script" => {
                let close = find_ci(raw, "</script", tag_end)?;
                let close_end = raw[close..].find('>')? + close + 1;
                let attrs = attrs(&raw[at..tag_end]);
                if attr(&attrs, "type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("application/ld+json"))
                {
                    removals.push((at, close_end));
                }
                i = close_end;
            }
            "meta" => {
                let attrs = attrs(&raw[at..tag_end]);
                let key = attr(&attrs, "name").or_else(|| attr(&attrs, "property"));
                if key.is_some_and(|k| OWNED_META.iter().any(|o| o.eq_ignore_ascii_case(k))) {
                    removals.push((at, tag_end));
                }
                i = tag_end;
            }
            "link" => {
                let attrs = attrs(&raw[at..tag_end]);
                if attr(&attrs, "rel").is_some_and(|r| r.eq_ignore_ascii_case("canonical")) {
                    removals.push((at, tag_end));
                }
                i = tag_end;
            }
            _ => i = tag_end,
        }
    }

    // The mount point: the end of `<div id="app">`'s opening tag.
    let app = find_app_div(raw, head_close)?;

    let insert_at = removals.first().map_or(head_close, |(start, _)| *start);
    let before_head_tags = raw[..insert_at].to_string();
    let mut before_summary = String::new();
    let mut cursor = insert_at;
    for (start, end) in &removals {
        before_summary.push_str(&raw[cursor..*start]);
        // Drop the removed tag's trailing line break + the next line's indent with it.
        cursor = *end + raw[*end..].len() - raw[*end..].trim_start().len();
    }
    // Whatever preceded the first owned tag on its line already indents the injected block.
    before_summary.push_str(&raw[cursor..app]);
    Some(Split {
        before_head_tags,
        before_summary,
        after_summary: raw[app..].to_string(),
    })
}

/// The byte offset just past `<div id="app" …>` (the first such opening tag after `from`).
fn find_app_div(raw: &str, from: usize) -> Option<usize> {
    let mut i = from;
    loop {
        let at = find_ci(raw, "<div", i)?;
        let end = tag_end(raw, at)?;
        if attr(&attrs(&raw[at..end]), "id") == Some("app") {
            return Some(end);
        }
        i = end;
    }
}

/// The offset just past the `>` closing the tag opening at `at`, honouring quoted values.
fn tag_end(raw: &str, at: usize) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mut quote: Option<u8> = None;
    for (offset, &b) in bytes[at..].iter().enumerate() {
        match (quote, b) {
            (Some(q), b) if b == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'>') => return Some(at + offset + 1),
            _ => {}
        }
    }
    None
}

/// The lower-cased element name of a tag's inside (`meta name=…` → `meta`).
fn tag_name(inside: &str) -> String {
    inside
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

/// A tag's attributes as `(lower-cased name, value)` pairs; a bare attribute has value `""`.
fn attrs(tag: &str) -> Vec<(String, String)> {
    let inner = tag
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim_end_matches('/');
    let bytes = inner.as_bytes();
    let mut i = inner
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(inner.len());
    let mut out = Vec::new();
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        if name_start == i {
            break;
        }
        let name = inner[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                let start = i + 1;
                let end = inner[start..]
                    .find(char::from(q))
                    .map_or(inner.len(), |p| start + p);
                value = inner[start..end].to_string();
                i = (end + 1).min(bytes.len());
            } else {
                let start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = inner[start..i].to_string();
            }
        }
        out.push((name, value));
    }
    out
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// Case-insensitive ASCII `find` from `from`.
fn find_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    let hay = haystack.as_bytes();
    let needle = needle.as_bytes();
    if from > hay.len() || needle.len() > hay.len() {
        return None;
    }
    (from..=hay.len() - needle.len())
        .find(|&i| hay[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of the built `index.html` (Vite's asset tags, the absolute og:image the
    /// build writes, the theme script, comments that mention tag names).
    pub(super) const SHELL: &str = r##"<!DOCTYPE html>
<html lang="en">
  <head>
    <meta charset="UTF-8">
    <link rel="icon" href="/favicon.ico" sizes="32x32">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>TCGLense</title>
    <!--
      Baseline tags. A <meta name=description> inside a comment is not a tag.
    -->
    <meta
      name="description"
      content="Baseline description with a > inside"
    >
    <meta name="theme-color" content="#b9186d">
    <meta property="og:site_name" content="TCGLense">
    <meta property="og:type" content="website">
    <meta property="og:title" content="TCGLense">
    <meta property="og:image" content="https://tcglense.test/og-image.png">
    <meta name="twitter:card" content="summary_large_image">
    <meta name="twitter:image" content="https://tcglense.test/og-image.png">
    <script>
      ;(function () { var s = '<meta name=description content=x>'; })()
    </script>
    <script type="module" crossorigin src="/assets/index-abc.js"></script>
    <link rel="stylesheet" crossorigin href="/assets/index-abc.css">
  </head>
  <body>
    <div id="app"></div>
  </body>
</html>
"##;

    fn page() -> PageMeta {
        PageMeta {
            title: Some("Fire // Ice · Apocalypse".into()),
            description: Some("A \"quoted\" <b>description</b> & more".into()),
            canonical_path: Some("/cards/mtg/cards/abc".into()),
            image: None,
            og_type: Some("product".into()),
            noindex: false,
            json_ld: Some(serde_json::json!({ "name": "</script><!--" })),
        }
    }

    fn count(haystack: &str, needle: &str) -> usize {
        haystack.matches(needle).count()
    }

    #[test]
    fn baseline_tags_are_replaced_not_duplicated() {
        let shell = ShellTemplate::parse(SHELL.to_string());
        let html = shell.render(&Injection {
            head: head_tags(&page(), "https://site.test"),
            summary: "<main><h1>Fire</h1></main>".into(),
        });
        for (needle, n) in [
            ("<title>", 1),
            (r#"<meta name="description""#, 1),
            (r#"<meta name="robots""#, 1),
            (r#"<link rel="canonical""#, 1),
            (r#"property="og:title""#, 1),
            (r#"property="og:type""#, 1),
            (r#"property="og:url""#, 1),
            (r#"property="og:image""#, 1),
            (r#"property="og:site_name""#, 1),
            (r#"name="twitter:card""#, 1),
            (r#"name="twitter:image""#, 1),
            (r#"type="application/ld+json""#, 1),
        ] {
            assert_eq!(count(&html, needle), n, "{needle} in\n{html}");
        }
        // Kept: everything that isn't an SEO tag, the comment and the theme script verbatim.
        for kept in [
            r#"<meta charset="UTF-8">"#,
            r##"<meta name="theme-color" content="#b9186d">"##,
            "A <meta name=description> inside a comment is not a tag.",
            "var s = '<meta name=description content=x>'",
            r#"<script type="module" crossorigin src="/assets/index-abc.js"></script>"#,
            r#"<link rel="stylesheet" crossorigin href="/assets/index-abc.css">"#,
        ] {
            assert!(html.contains(kept), "lost {kept:?}:\n{html}");
        }
        assert!(html.contains(r#"<div id="app"><main><h1>Fire</h1></main></div>"#));
        assert!(html.contains("<title>Fire // Ice · Apocalypse · TCGLense</title>"));
        assert!(html.contains(
            r#"<link rel="canonical" href="https://site.test/cards/mtg/cards/abc" data-managed="seo">"#
        ));
        assert!(html.contains(
            r#"content="A &quot;quoted&quot; &lt;b&gt;description&lt;/b&gt; &amp; more""#
        ));
        // The default banner stands in for a page without an image.
        assert!(
            html.contains(r#"<meta property="og:image" content="https://site.test/og-image.png">"#)
        );
        assert!(!html.contains("</script><!--"));
        assert!(!html.contains("Baseline description"));
    }

    #[test]
    fn not_found_adds_only_a_managed_noindex() {
        let shell = ShellTemplate::parse(SHELL.to_string());
        let html = shell.render_not_found();
        assert_eq!(
            html.replace(
                "  <meta name=\"robots\" content=\"noindex, nofollow\" data-managed=\"seo\">\n  ",
                ""
            ),
            SHELL
        );
        assert_eq!(count(&html, "noindex, nofollow"), 1);
    }

    #[test]
    fn an_unrecognisable_shell_is_served_as_is() {
        let shell = ShellTemplate::parse("<html><body>no head</body></html>".into());
        let injected = shell.render(&Injection {
            head: head_tags(&page(), "https://site.test"),
            summary: "<p>x</p>".into(),
        });
        assert_eq!(injected, "<html><body>no head</body></html>");
        assert_eq!(shell.raw(), "<html><body>no head</body></html>");
    }

    #[test]
    fn attribute_parsing_handles_quotes_and_bare_attributes() {
        let parsed = attrs(r#"<script type='application/ld+json' async data-x=y>"#);
        assert_eq!(attr(&parsed, "type"), Some("application/ld+json"));
        assert_eq!(attr(&parsed, "async"), Some(""));
        assert_eq!(attr(&parsed, "data-x"), Some("y"));
    }
}
