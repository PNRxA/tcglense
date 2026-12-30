//! The SPA's route table, as the server sees it.
//!
//! The API answers a document request for a path the SPA has **no** route for with a real
//! `404` (the SPA shell still renders its not-found view), and a covered catalog URL with its
//! page's head tags. Both need the client router's route list on this side: [`ROUTES`] mirrors
//! every `path:` in `web/src/router/index.ts`, and `the_route_table_mirrors_the_spa_router`
//! parses that file and fails on any difference — so a new SPA route can't silently become a
//! server 404, and a removed one can't keep answering 200.
//!
//! Matching follows vue-router's defaults: a `:param` is one non-empty segment, static
//! segments compare case-insensitively, one trailing slash is optional, and where several
//! patterns match, the one with a static segment earliest wins (`/sealed/:game/products` beats
//! `/sealed/:game/:id`) — the same precedence vue-router's ranking gives these flat routes.

use super::text::percent_decode;

/// What the server does with a matched route: render a covered catalog page's head from the
/// catalog (each variant names the loader in `super::load`), or serve the shell as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Home,
    Card,
    Set,
    SealedProduct,
    SealedSet,
    Precon,
    KeywordHub,
    KeywordIndex,
    Keyword,
    RulesHub,
    Rules,
    Rule,
    ReleasesHub,
    Releases,
    PreconStats,
    CommanderStats,
    /// A route the SPA renders entirely client-side (authed pages, tools, `/u/…`, OAuth
    /// consent, `/docs`, the catalog pages not covered above): today's shell, `200`.
    ShellOnly,
}

/// Every SPA route path (vue-router syntax) and how the server treats it. Keep in step with
/// `web/src/router/index.ts` — the test below enforces it.
pub(crate) const ROUTES: &[(&str, Page)] = &[
    ("/", Page::Home),
    ("/cards", Page::ShellOnly),
    ("/cards/:game", Page::ShellOnly),
    ("/cards/:game/cards", Page::ShellOnly),
    ("/cards/:game/cards/:id", Page::Card),
    ("/cards/:game/sets/:code", Page::Set),
    ("/sealed", Page::ShellOnly),
    ("/sealed/:game", Page::ShellOnly),
    ("/sealed/:game/products", Page::ShellOnly),
    ("/sealed/:game/sets/:code", Page::SealedSet),
    ("/sealed/:game/:id", Page::SealedProduct),
    ("/collection", Page::ShellOnly),
    ("/collection/:game", Page::ShellOnly),
    ("/collection/:game/set-progress", Page::ShellOnly),
    ("/collection/:game/cards", Page::ShellOnly),
    ("/collection/:game/sets/:code", Page::ShellOnly),
    ("/collection/:game/products", Page::ShellOnly),
    ("/collection/:game/products/sets/:code", Page::ShellOnly),
    ("/scan", Page::ShellOnly),
    ("/wishlist", Page::ShellOnly),
    ("/wishlist/:game", Page::ShellOnly),
    ("/wishlist/:game/cards", Page::ShellOnly),
    ("/wishlist/:game/sets/:code", Page::ShellOnly),
    ("/wishlist/:game/products", Page::ShellOnly),
    ("/wishlist/:game/products/sets/:code", Page::ShellOnly),
    ("/decks", Page::ShellOnly),
    ("/decks/:game", Page::ShellOnly),
    ("/decks/:game/needed", Page::ShellOnly),
    ("/decks/:game/shared", Page::ShellOnly),
    ("/precons", Page::ShellOnly),
    ("/decks/:game/precons", Page::ShellOnly),
    ("/decks/:game/precons/all", Page::ShellOnly),
    ("/decks/:game/precons/sets/:code", Page::ShellOnly),
    ("/decks/:game/precons/:slug", Page::Precon),
    ("/decks/:game/:id", Page::ShellOnly),
    ("/u/:handle", Page::ShellOnly),
    ("/u/:handle/:game", Page::ShellOnly),
    ("/u/:handle/:game/cards", Page::ShellOnly),
    ("/u/:handle/:game/sets/:code", Page::ShellOnly),
    ("/u/:handle/:game/products", Page::ShellOnly),
    ("/u/:handle/:game/products/sets/:code", Page::ShellOnly),
    ("/u/:handle/wishlist/:game", Page::ShellOnly),
    ("/u/:handle/wishlist/:game/cards", Page::ShellOnly),
    ("/u/:handle/wishlist/:game/sets/:code", Page::ShellOnly),
    ("/u/:handle/wishlist/:game/products", Page::ShellOnly),
    (
        "/u/:handle/wishlist/:game/products/sets/:code",
        Page::ShellOnly,
    ),
    ("/u/:handle/decks/:id", Page::ShellOnly),
    ("/u/:handle/binders/:id", Page::ShellOnly),
    ("/binders", Page::ShellOnly),
    ("/binders/:game", Page::ShellOnly),
    ("/binders/:game/:id", Page::ShellOnly),
    ("/docs", Page::ShellOnly),
    ("/keywords", Page::KeywordHub),
    ("/keywords/:game", Page::KeywordIndex),
    ("/keywords/:game/:slug", Page::Keyword),
    ("/rules", Page::RulesHub),
    ("/rules/:game", Page::Rules),
    ("/rules/:game/:number", Page::Rule),
    ("/releases", Page::ReleasesHub),
    ("/releases/:game", Page::Releases),
    // Public and indexable, but served as the plain shell for now (no server head yet).
    ("/trends", Page::ShellOnly),
    ("/trends/:game", Page::ShellOnly),
    ("/stats", Page::ShellOnly),
    ("/stats/:game", Page::ShellOnly),
    ("/stats/:game/timeline", Page::ShellOnly),
    ("/stats/:game/records", Page::ShellOnly),
    ("/stats/:game/color-pie", Page::ShellOnly),
    ("/stats/:game/function-tags", Page::ShellOnly),
    ("/stats/:game/tags/function", Page::ShellOnly),
    ("/stats/:game/tags/art", Page::ShellOnly),
    ("/stats/:game/reprints", Page::ShellOnly),
    ("/stats/:game/artists", Page::ShellOnly),
    // The stats hub's two pages with a server head (their siblings above are shell-only).
    ("/stats/:game/precons", Page::PreconStats),
    ("/stats/:game/commander", Page::CommanderStats),
    ("/tools", Page::ShellOnly),
    ("/tools/:game", Page::ShellOnly),
    ("/tools/:game/life", Page::ShellOnly),
    ("/tools/:game/life/decks", Page::ShellOnly),
    ("/tools/:game/life/stats", Page::ShellOnly),
    ("/tools/:game/life/:sessionId", Page::ShellOnly),
    ("/tools/:game/leagues", Page::ShellOnly),
    ("/tools/:game/leagues/:leagueId", Page::ShellOnly),
    ("/tools/:game/play", Page::ShellOnly),
    ("/tools/:game/play/:code", Page::ShellOnly),
    ("/terms", Page::ShellOnly),
    ("/privacy", Page::ShellOnly),
    ("/profile", Page::ShellOnly),
    ("/integrations", Page::ShellOnly),
    ("/settings", Page::ShellOnly),
    ("/alerts", Page::ShellOnly),
    ("/printers", Page::ShellOnly),
    ("/printers/pair", Page::ShellOnly),
    ("/life-devices", Page::ShellOnly),
    ("/life-devices/pair", Page::ShellOnly),
    ("/card-displays", Page::ShellOnly),
    ("/card-displays/pair", Page::ShellOnly),
    ("/login", Page::ShellOnly),
    ("/cli-login", Page::ShellOnly),
    ("/oauth/authorize", Page::ShellOnly),
    ("/register", Page::ShellOnly),
    ("/complete-registration", Page::ShellOnly),
    ("/forgot-password", Page::ShellOnly),
    ("/reset-password", Page::ShellOnly),
    ("/verify-email", Page::ShellOnly),
];

/// The longest path the matcher looks at. Every real route is far shorter (the longest has
/// six segments of catalog ids); anything past this is answered as an unknown path without
/// being split or decoded.
pub(crate) const MAX_PATH_BYTES: usize = 512;
/// The most segments any route has, plus slack.
const MAX_SEGMENTS: usize = 8;

/// A matched route: its page kind and its params, percent-decoded, in pattern order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RouteMatch {
    pub page: Page,
    pub pattern: &'static str,
    pub params: Vec<String>,
}

/// Match a request path against [`ROUTES`]; `None` is a path the SPA would answer with its
/// not-found view.
pub(crate) fn match_path(path: &str) -> Option<RouteMatch> {
    if path.len() > MAX_PATH_BYTES || !path.starts_with('/') {
        return None;
    }
    // vue-router's non-strict mode: one trailing slash is optional (`/cards/` = `/cards`).
    let trimmed = if path.len() > 1 {
        path.strip_suffix('/').unwrap_or(path)
    } else {
        path
    };
    let segments: Vec<&str> = if trimmed == "/" {
        Vec::new()
    } else {
        trimmed[1..].split('/').collect()
    };
    if segments.len() > MAX_SEGMENTS || segments.iter().any(|s| s.is_empty()) {
        return None;
    }

    let mut best: Option<(Vec<bool>, &'static str, Page)> = None;
    for (pattern, page) in ROUTES {
        let parts = pattern_segments(pattern);
        if parts.len() != segments.len() {
            continue;
        }
        let fits = parts
            .iter()
            .zip(&segments)
            .all(|(part, seg)| part.starts_with(':') || part.eq_ignore_ascii_case(seg));
        if !fits {
            continue;
        }
        // Static-first ranking: compare the per-segment "is static" vectors lexicographically.
        let score: Vec<bool> = parts.iter().map(|p| !p.starts_with(':')).collect();
        if best.as_ref().is_none_or(|(s, _, _)| score > *s) {
            best = Some((score, pattern, *page));
        }
    }
    let (_, pattern, page) = best?;
    let mut params = Vec::new();
    for (part, seg) in pattern_segments(pattern).iter().zip(&segments) {
        if part.starts_with(':') {
            params.push(percent_decode(seg)?);
        }
    }
    Some(RouteMatch {
        page,
        pattern,
        params,
    })
}

fn pattern_segments(pattern: &str) -> Vec<&str> {
    if pattern == "/" {
        Vec::new()
    } else {
        pattern[1..].split('/').collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Every route `path:` inside the `routes: [ … ]` array of `web/src/router/index.ts`,
    /// minus the catch-all. Refuses shapes this reader doesn't model (nested `children`,
    /// `alias`, `redirect`, a `path:` whose value isn't a plain string literal) rather than
    /// silently missing their paths.
    fn spa_router_paths() -> BTreeSet<String> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/src/router/index.ts");
        let source = std::fs::read_to_string(path).expect("read web/src/router/index.ts");
        router_paths(&source)
    }

    /// [`spa_router_paths`] over a router module's source text.
    fn router_paths(source: &str) -> BTreeSet<String> {
        let start = source
            .find("routes: [")
            .expect("`routes: [` in the SPA router")
            + 8;
        // Walk to the matching `]`, skipping string literals and comments (both carry
        // brackets in this file).
        let bytes = source.as_bytes();
        let (mut depth, mut i) = (0i32, start);
        let end = loop {
            assert!(i < bytes.len(), "unterminated routes array");
            match bytes[i] {
                b'/' if bytes.get(i + 1) == Some(&b'/') => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    continue;
                }
                b'/' if bytes.get(i + 1) == Some(&b'*') => {
                    i += 2;
                    while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                        i += 1;
                    }
                    i += 2;
                    continue;
                }
                quote @ (b'\'' | b'"' | b'`') => {
                    i += 1;
                    while i < bytes.len() && bytes[i] != quote {
                        if bytes[i] == b'\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                }
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        break i;
                    }
                }
                _ => {}
            }
            i += 1;
        };
        let block = &source[start..=end];
        for unsupported in ["children:", "alias:", "redirect:"] {
            assert!(
                !block.contains(unsupported),
                "the SPA router now uses `{unsupported}`: teach this parser (and `ROUTES`) \
                 about it before relying on the route-table test"
            );
        }
        // Every `path:` key must hold a plain string literal: a template literal, a constant or
        // any other expression is a path this reader can't see, so it fails here instead of
        // silently dropping out of the comparison.
        let key = regex::Regex::new(r"(?:^|[^A-Za-z0-9_$.])path\s*:").expect("path key regex");
        let literal = regex::Regex::new(r#"^\s*(?:'([^'\\\n]*)'|"([^"\\\n]*)")"#)
            .expect("path literal regex");
        let mut paths = BTreeSet::new();
        let mut opaque = Vec::new();
        for key_match in key.find_iter(block) {
            let rest = &block[key_match.end()..];
            match literal.captures(rest) {
                Some(c) => {
                    let value = c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str());
                    paths.insert(value.to_string());
                }
                None => opaque.push(rest.lines().next().unwrap_or_default().trim().to_string()),
            }
        }
        assert!(
            opaque.is_empty(),
            "the SPA router has `path:` values that aren't plain string literals — this test \
             can't compare them with ROUTES: {opaque:?}"
        );
        paths.retain(|p| !p.contains("pathMatch"));
        paths
    }

    #[test]
    fn the_router_reader_takes_only_plain_string_paths() {
        let plain = "const routes = [];\nexport default createRouter({ routes: [\n  { path: '/a', \
                     name: 'a' },\n  { path: \"/b/:id\" },\n  { path: '/:pathMatch(.*)*' },\n] })";
        assert_eq!(
            router_paths(plain),
            BTreeSet::from(["/a".to_string(), "/b/:id".to_string()])
        );
        for opaque in [
            "{ path: `/cards/${GAME}` }",
            "{ path: CARDS_PATH }",
            "{ path:\n  base }",
        ] {
            let source = format!("x({{ routes: [ {{ path: '/ok' }}, {opaque} ] }})");
            let outcome = std::panic::catch_unwind(|| router_paths(&source));
            assert!(outcome.is_err(), "{opaque} must fail the reader");
        }
    }

    #[test]
    fn the_route_table_mirrors_the_spa_router() {
        let spa = spa_router_paths();
        assert!(spa.len() > 50, "parser found too few routes: {spa:?}");
        let ours: BTreeSet<String> = ROUTES.iter().map(|(p, _)| (*p).to_string()).collect();
        let missing: Vec<_> = spa.difference(&ours).collect();
        let stale: Vec<_> = ours.difference(&spa).collect();
        assert!(
            missing.is_empty() && stale.is_empty(),
            "handlers/spa/routes.rs ROUTES drifted from web/src/router/index.ts.\n\
             In the SPA but not here (the API would 404 them): {missing:?}\n\
             Here but not in the SPA (the API would 200 a dead URL): {stale:?}"
        );
        assert_eq!(ROUTES.len(), ours.len(), "duplicate pattern in ROUTES");
    }

    #[test]
    fn static_segments_outrank_params() {
        let m = match_path("/sealed/mtg/products").expect("match");
        assert_eq!(m.pattern, "/sealed/:game/products");
        let m = match_path("/sealed/mtg/12345").expect("match");
        assert_eq!(
            (m.page, m.params.clone()),
            (Page::SealedProduct, vec!["mtg".into(), "12345".into()])
        );
        let m = match_path("/decks/mtg/precons/all").expect("match");
        assert_eq!(m.page, Page::ShellOnly);
        let m = match_path("/decks/mtg/precons/turtle-power").expect("match");
        assert_eq!(m.page, Page::Precon);
        let m = match_path("/tools/mtg/life/decks").expect("match");
        assert_eq!(m.pattern, "/tools/:game/life/decks");
        let m = match_path("/u/alice-0001/wishlist/mtg").expect("match");
        assert_eq!(m.pattern, "/u/:handle/wishlist/:game");
    }

    #[test]
    fn matching_follows_vue_router_defaults() {
        assert_eq!(match_path("/").map(|m| m.page), Some(Page::Home));
        // Optional trailing slash, case-insensitive statics, decoded params.
        assert_eq!(match_path("/LOGIN/").map(|m| m.page), Some(Page::ShellOnly));
        let m = match_path("/keywords/mtg/First%20Strike").expect("match");
        assert_eq!(
            m.params,
            vec!["mtg".to_string(), "First Strike".to_string()]
        );
        let m = match_path("/rules/mtg/702.19b").expect("match");
        assert_eq!((m.page, m.params[1].as_str()), (Page::Rule, "702.19b"));
        // Misses: unknown roots, extra or empty segments, oversize paths.
        assert_eq!(match_path("/nope"), None);
        assert_eq!(match_path("/cards/mtg/cards/x/y"), None);
        assert_eq!(match_path("/cards//sets"), None);
        assert_eq!(match_path("/favicon.ico"), None);
        assert_eq!(
            match_path(&format!("/{}", "a".repeat(MAX_PATH_BYTES))),
            None
        );
        assert_eq!(match_path("relative"), None);
    }
}
