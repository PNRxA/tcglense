//! The short plain-HTML summary of a page that goes inside `<div id="app">`.
//!
//! What a crawler (or a reader before the bundle runs) sees of the page's content: a heading,
//! a sentence or two, and at most a short list of links — semantic, small, and gone the moment
//! Vue mounts over it. Server-only: the SPA renders the real page, so nothing here has a client
//! twin to keep in step (unlike the head tags).
//!
//! Styled only with utility classes the SPA's own views already use (so they are in the built
//! stylesheet) — no inline `style`, which a stricter CSP would refuse. Every string is
//! HTML-escaped through [`super::escape::html`].

use super::escape::html;

/// Utility classes on the summary's wrapper, heading and secondary text — all used by SPA
/// views, so they exist in the built CSS (the pre-mount flash reads as a plain page, not raw
/// browser defaults).
const MAIN_CLASS: &str = "mx-auto max-w-page px-4 py-10";
const H1_CLASS: &str = "text-2xl font-semibold tracking-tight";
const P_CLASS: &str = "text-muted-foreground mt-2";
const LIST_CLASS: &str = "mt-4 space-y-1 text-sm";

/// The longest list a summary carries — enough to be useful, small enough to stay a summary.
pub(crate) const MAX_ITEMS: usize = 20;

/// One list entry: text, optionally a link (a root-relative path).
#[derive(Debug, Clone)]
pub(crate) struct Item {
    pub text: String,
    pub href: Option<String>,
}

impl Item {
    pub(crate) fn link(text: impl Into<String>, href: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            href: Some(href.into()),
        }
    }

    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            href: None,
        }
    }
}

/// A page's summary: a heading, paragraphs, and an optional (capped) list.
#[derive(Debug, Clone, Default)]
pub(crate) struct Summary {
    pub heading: String,
    pub paragraphs: Vec<String>,
    pub items: Vec<Item>,
}

impl Summary {
    pub(crate) fn new(heading: impl Into<String>) -> Self {
        Self {
            heading: heading.into(),
            ..Self::default()
        }
    }

    pub(crate) fn para(mut self, text: impl Into<String>) -> Self {
        let text = text.into();
        if !text.trim().is_empty() {
            self.paragraphs.push(text);
        }
        self
    }

    pub(crate) fn item(mut self, item: Item) -> Self {
        if self.items.len() < MAX_ITEMS {
            self.items.push(item);
        }
        self
    }

    pub(crate) fn items(mut self, items: impl IntoIterator<Item = Item>) -> Self {
        for item in items {
            self = self.item(item);
        }
        self
    }

    /// The summary as HTML.
    pub(crate) fn render(&self) -> String {
        let mut out = format!(
            r#"<main class="{MAIN_CLASS}"><h1 class="{H1_CLASS}">{}</h1>"#,
            html(&self.heading)
        );
        for p in &self.paragraphs {
            out.push_str(&format!(r#"<p class="{P_CLASS}">{}</p>"#, html(p)));
        }
        if !self.items.is_empty() {
            out.push_str(&format!(r#"<ul class="{LIST_CLASS}">"#));
            for item in &self.items {
                match &item.href {
                    Some(href) => out.push_str(&format!(
                        r#"<li><a href="{}">{}</a></li>"#,
                        html(href),
                        html(&item.text)
                    )),
                    None => out.push_str(&format!("<li>{}</li>", html(&item.text))),
                }
            }
            out.push_str("</ul>");
        }
        out.push_str("</main>");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_escaped_semantic_markup() {
        let html = Summary::new("<b>Fire</b> & \"Ice\"")
            .para("It's </main><script>alert(1)</script>")
            .para("   ")
            .item(Item::link("Set \"x\"", "/cards/mtg/sets/a\"b"))
            .item(Item::text("1× <Thing>"))
            .render();
        assert_eq!(
            html,
            "<main class=\"mx-auto max-w-page px-4 py-10\">\
             <h1 class=\"text-2xl font-semibold tracking-tight\">&lt;b&gt;Fire&lt;/b&gt; &amp; &quot;Ice&quot;</h1>\
             <p class=\"text-muted-foreground mt-2\">It&#39;s &lt;/main&gt;&lt;script&gt;alert(1)&lt;/script&gt;</p>\
             <ul class=\"mt-4 space-y-1 text-sm\">\
             <li><a href=\"/cards/mtg/sets/a&quot;b\">Set &quot;x&quot;</a></li>\
             <li>1× &lt;Thing&gt;</li></ul></main>"
        );
    }

    #[test]
    fn lists_are_capped() {
        let s = Summary::new("x").items((0..100).map(|i| Item::text(i.to_string())));
        assert_eq!(s.items.len(), MAX_ITEMS);
    }
}
