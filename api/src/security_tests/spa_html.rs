//! Server-rendered SPA documents (`handlers::spa`), driven through the real router.
//!
//! Pins: a covered catalog URL's HTML carries that page's own title / description / canonical /
//! JSON-LD and a summary inside `#app`; catalog text is escaped in every context (hostile
//! names seeded into the card, set and product rows can't break out of an attribute, the
//! `<title>`, the summary or the JSON-LD `<script>`); the response ignores `Host`, cookies and
//! `Authorization`; unknown paths and catalog URLs naming nothing are `404` + `noindex` (still
//! the shell), while SPA-only routes stay `200` and real static files are still files; and the
//! split-deploy mode (`WEB_SHELL_URL`) serves the same documents from a fetched shell, or `503`
//! when it can't get one.

use std::fs;
use std::path::PathBuf;

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};

use super::harness::*;
use crate::entities::{card, card_set, precon_deck, product};
use crate::handlers::spa::{DOCUMENT_CACHE, DOCUMENT_MARKER};
use crate::{build_router, config::Config, state::AppState};

/// A shell shaped like the built `index.html`: baseline SEO tags to be replaced, a theme
/// script and Vite asset tags to be kept.
const SHELL: &str = r##"<!DOCTYPE html>
<html lang="en">
  <head>
    <meta charset="UTF-8">
    <title>TCGLense</title>
    <meta name="description" content="Baseline description.">
    <meta name="theme-color" content="#b9186d">
    <meta property="og:site_name" content="TCGLense">
    <meta property="og:type" content="website">
    <meta property="og:title" content="TCGLense">
    <meta property="og:description" content="Baseline description.">
    <meta property="og:image" content="https://sitemap.test/og-image.png">
    <meta name="twitter:card" content="summary_large_image">
    <meta name="twitter:title" content="TCGLense">
    <meta name="twitter:description" content="Baseline description.">
    <meta name="twitter:image" content="https://sitemap.test/og-image.png">
    <script>;(function () { document.documentElement.classList.toggle('dark', false) })()</script>
    <script type="module" crossorigin src="/assets/index-abc.js"></script>
  </head>
  <body>
    <div id="app"></div>
  </body>
</html>
"##;

/// A name that tries every break-out: attribute quotes, a tag, a script close, a comment
/// open, an ampersand and the JS line separators.
const HOSTILE: &str = "\"'><script>alert(1)</script></script><!-- & \u{2028}x";

fn make_web_root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tcglense-spa-html-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("assets")).expect("create web root");
    fs::write(dir.join("index.html"), SHELL).expect("write index.html");
    fs::write(dir.join("assets/index-abc.js"), "console.log('spa')").expect("write asset");
    fs::write(dir.join("robots.txt"), "User-agent: *").expect("write robots.txt");
    dir
}

async fn state_with(web_root: Option<PathBuf>, web_shell_url: Option<String>) -> AppState {
    let db = crate::test_support::migrated_memory_db().await;
    crate::catalog::seed_all(&db).await;
    let config = Config {
        web_root,
        web_shell_url,
        public_site_url: "https://sitemap.test".to_string(),
        data_dir: std::env::temp_dir().join("tcglense-security-tests"),
        ..crate::test_support::test_config()
    };
    let http = reqwest::Client::builder().build().expect("http client");
    let image_http = reqwest::Client::builder().build().expect("image client");
    AppState::new(config, db, http, image_http, None).expect("assemble app state")
}

/// The seeded rows the tests address: a card, its set, a sealed product, a precon.
struct Seeded {
    card_id: String,
    set_code: String,
    product_id: String,
    product_set: String,
    precon_slug: Option<String>,
}

/// Seed the dummy catalog, then rename one card, its set and one product to [`HOSTILE`].
async fn seeded(state: &AppState) -> Seeded {
    let row = card::Entity::find()
        .filter(card::Column::Game.eq("mtg"))
        .order_by_asc(card::Column::Id)
        .one(&state.db)
        .await
        .expect("query cards")
        .expect("the dummy catalog has cards");
    let card_id = row.external_id.clone();
    let set_code = row.set_code.clone();
    let mut active: card::ActiveModel = row.into();
    active.name = Set(format!("Card {HOSTILE}"));
    // A card row carries its set's name too (the listing reads it without a join).
    active.set_name = Set(format!("Set {HOSTILE}"));
    active.update(&state.db).await.expect("rename card");

    let set = card_set::Entity::find()
        .filter(card_set::Column::Game.eq("mtg"))
        .filter(card_set::Column::Code.eq(set_code.as_str()))
        .one(&state.db)
        .await
        .expect("query sets")
        .expect("the card's set");
    let mut active: card_set::ActiveModel = set.into();
    active.name = Set(format!("Set {HOSTILE}"));
    active.update(&state.db).await.expect("rename set");

    let product_row = product::Entity::find()
        .filter(product::Column::Game.eq("mtg"))
        .filter(product::Column::SetCode.ne(""))
        .order_by_asc(product::Column::Id)
        .one(&state.db)
        .await
        .expect("query products")
        .expect("the dummy catalog has products");
    let product_id = product_row.external_id.clone();
    let product_set = product_row.set_code.clone();
    let mut active: product::ActiveModel = product_row.into();
    active.name = Set(format!("Box {HOSTILE}"));
    active.update(&state.db).await.expect("rename product");

    let precon_slug = precon_deck::Entity::find()
        .filter(precon_deck::Column::Game.eq("mtg"))
        .one(&state.db)
        .await
        .expect("query precons")
        .map(|p| p.slug);

    Seeded {
        card_id,
        set_code,
        product_id,
        product_set,
        precon_slug,
    }
}

async fn combined_app(name: &str) -> (Router, Seeded) {
    let state = state_with(Some(make_web_root(name)), None).await;
    let seeded = seeded(&state).await;
    (build_router(state), seeded)
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

/// The page's JSON-LD block, parsed.
fn json_ld(html: &str) -> Value {
    let open = r#"<script type="application/ld+json" data-managed="seo">"#;
    let start = html.find(open).expect("a JSON-LD block") + open.len();
    let end = start
        + html[start..]
            .find("</script>")
            .expect("closed JSON-LD block");
    serde_json::from_str(&html[start..end]).expect("JSON-LD parses")
}

/// No markup from the catalog survived unescaped, and every tag the shell owns appears once.
fn assert_safe_page(html: &str) {
    assert!(!html.contains("<script>alert"), "unescaped script:\n{html}");
    assert!(!html.contains("<!-- &"), "unescaped comment open:\n{html}");
    // Inside the JSON-LD, the line separators are `\u2028` escapes, never the raw character.
    if let Some(at) = html.find("ld+json") {
        let block = &html[at..at + html[at..].find("</script>").unwrap_or(0)];
        assert!(
            !block.contains('\u{2028}'),
            "raw U+2028 in JSON-LD:\n{block}"
        );
    }
    // Script elements open and close in pairs: nothing closed one early.
    assert_eq!(count(html, "<script"), count(html, "</script>"), "{html}");
    for (tag, n) in [
        ("<title>", 1),
        (r#"<meta name="description""#, 1),
        (r#"<meta name="robots""#, 1),
        (r#"<link rel="canonical""#, 1),
        (r#"property="og:title""#, 1),
        (r#"property="og:url""#, 1),
        (r#"property="og:image""#, 1),
        (r#"name="twitter:title""#, 1),
        (r#"type="application/ld+json""#, 1),
    ] {
        assert_eq!(count(html, tag), n, "{tag}:\n{html}");
    }
    // The shell's own assets and theme script are untouched.
    assert!(
        html.contains(r#"<script type="module" crossorigin src="/assets/index-abc.js"></script>"#)
    );
    assert!(html.contains("classList.toggle('dark', false)"));
    assert!(!html.contains("Baseline description."));
}

#[tokio::test]
async fn a_card_page_carries_its_own_escaped_head_and_summary() {
    let (app, seeded) = combined_app("card").await;
    let path = format!("/cards/mtg/cards/{}", seeded.card_id);
    let (status, headers, html) = send_text(&app, get(&path)).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert_eq!(content_type(&headers), Some("text/html; charset=utf-8"));
    assert_eq!(cache_control(&headers), Some(DOCUMENT_CACHE));
    assert!(headers.get("etag").is_some());
    assert_eq!(
        headers.get(DOCUMENT_MARKER).and_then(|v| v.to_str().ok()),
        Some("1")
    );
    assert_safe_page(&html);

    let escaped =
        "Card &quot;&#39;&gt;&lt;script&gt;alert(1)&lt;/script&gt;&lt;/script&gt;&lt;!-- &amp;";
    assert!(html.contains(&format!("<title>{escaped}")), "{html}");
    assert!(html.contains(&format!(
        r#"<link rel="canonical" href="https://sitemap.test{path}" data-managed="seo">"#
    )));
    assert!(html.contains(&format!(
        r#"<meta property="og:url" content="https://sitemap.test{path}" data-managed="seo">"#
    )));
    assert!(html.contains(r#"<meta name="robots" content="index, follow" data-managed="seo">"#));
    assert!(html.contains(r#"<meta property="og:type" content="product">"#));
    // The summary sits inside the mount point, escaped too.
    assert!(html.contains(r#"<div id="app"><main class="#), "{html}");
    assert!(
        html.contains(&format!(r#"tracking-tight">{escaped}"#)),
        "{html}"
    );
    // The JSON-LD is valid and reads back the exact hostile name.
    let ld = json_ld(&html);
    let graph = ld["@graph"].as_array().expect("@graph");
    let crumbs = graph
        .iter()
        .find(|n| n["@type"] == "BreadcrumbList")
        .expect("breadcrumbs");
    let items = crumbs["itemListElement"].as_array().expect("items");
    assert_eq!(
        items.last().expect("terminal crumb")["name"],
        format!("Card {HOSTILE}")
    );
    assert_eq!(items[2]["name"], format!("Set {HOSTILE}"));
}

#[tokio::test]
async fn set_and_product_pages_carry_their_own_heads() {
    let (app, seeded) = combined_app("set-product").await;

    let path = format!("/cards/mtg/sets/{}", seeded.set_code);
    let (status, _headers, html) = send_text(&app, get(&path)).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(
        html.contains("<title>Set &quot;&#39;&gt;&lt;script&gt;"),
        "{html}"
    );
    assert!(html.contains(&format!(r#"href="https://sitemap.test{path}""#)));
    assert!(html.contains("Browse cards from Set &quot;"));
    // A set page has no JSON-LD: none is emitted (and the baseline one, if any, is gone).
    assert_eq!(count(&html, "application/ld+json"), 0);
    assert!(!html.contains("<script>alert"));

    let path = format!("/sealed/mtg/{}", seeded.product_id);
    let (status, _headers, html) = send_text(&app, get(&path)).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert_safe_page(&html);
    assert!(
        html.contains("<title>Box &quot;&#39;&gt;&lt;script&gt;"),
        "{html}"
    );
    assert!(html.contains(&format!(r#"href="https://sitemap.test{path}""#)));
    let ld = json_ld(&html);
    let crumbs = ld["@graph"]
        .as_array()
        .expect("@graph")
        .iter()
        .find(|n| n["@type"] == "BreadcrumbList")
        .cloned()
        .expect("breadcrumbs");
    assert_eq!(
        crumbs["itemListElement"][2]["name"],
        format!("Box {HOSTILE}")
    );

    let path = format!("/sealed/mtg/sets/{}", seeded.product_set);
    let (status, _headers, html) = send_text(&app, get(&path)).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(
        html.contains("sealed products — Magic: The Gathering · TCGLense</title>"),
        "{html}"
    );
    let lower_html = html;

    // The code is matched case-insensitively, like `load_set` and the listing's `?set=`: the
    // upper-cased URL is the same page, named the same, with the lowercase code's canonical.
    let upper = seeded.product_set.to_uppercase();
    assert_ne!(
        upper, seeded.product_set,
        "the seeded set code is lowercase"
    );
    let (status, _headers, html) = send_text(&app, get(&format!("/sealed/mtg/sets/{upper}"))).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    let title = |h: &str| {
        h[h.find("<title>").expect("title")..h.find("</title>").expect("/title")].to_string()
    };
    assert_eq!(title(&html), title(&lower_html));
    assert!(
        html.contains(&format!(
            r#"<link rel="canonical" href="https://sitemap.test{path}" data-managed="seo">"#
        )),
        "{html}"
    );
}

#[tokio::test]
async fn glossary_rules_precon_and_hub_pages_render() {
    let (app, seeded) = combined_app("other-pages").await;
    for (path, title) in [
        ("/", "<title>TCGLense</title>"),
        (
            "/keywords",
            "<title>Trading card game keyword glossaries · TCGLense</title>",
        ),
        (
            "/keywords/mtg",
            "<title>Magic: The Gathering keyword glossary · TCGLense</title>",
        ),
        (
            "/keywords/mtg/vigilance",
            "<title>Vigilance — Magic: The Gathering keyword ability",
        ),
        // A non-canonical spelling resolves (the client redirects); the canonical is the slug.
        (
            "/keywords/mtg/Vigilance",
            "<title>Vigilance — Magic: The Gathering keyword ability",
        ),
        (
            "/rules",
            "<title>Trading card game Comprehensive Rules · TCGLense</title>",
        ),
        (
            "/rules/mtg",
            "<title>Magic: The Gathering Comprehensive Rules · TCGLense</title>",
        ),
        (
            "/rules/mtg/702.19",
            "<title>702.19 Trample — Comprehensive Rules · TCGLense</title>",
        ),
        ("/releases", "<title>Release calendar · TCGLense</title>"),
        (
            "/releases/mtg",
            "<title>Magic: The Gathering release calendar · TCGLense</title>",
        ),
    ] {
        let (status, _headers, html) = send_text(&app, get(path)).await;
        assert_eq!(status, StatusCode::OK, "{path}: {html}");
        assert!(html.contains(title), "{path}: expected {title}\n{html}");
        assert_eq!(count(&html, "<title>"), 1, "{path}");
    }
    let (_, _, html) = send_text(&app, get("/keywords/mtg/Vigilance")).await;
    assert!(html.contains(r#"href="https://sitemap.test/keywords/mtg/vigilance""#));

    if let Some(slug) = seeded.precon_slug {
        let path = format!("/decks/mtg/precons/{slug}");
        let (status, _headers, html) = send_text(&app, get(&path)).await;
        assert_eq!(status, StatusCode::OK, "{html}");
        assert!(
            html.contains(&format!(r#"href="https://sitemap.test{path}""#)),
            "{html}"
        );
        assert!(html.contains("The full decklist for"));
    }

    // A rules search is the client's to title: the plain shell.
    let (status, _headers, html) = send_text(&app, get("/rules/mtg?q=trample")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(html, SHELL);
}

#[tokio::test]
async fn unknown_entities_and_paths_are_real_404s_with_noindex() {
    let (app, _seeded) = combined_app("not-found").await;
    for path in [
        "/definitely-not-a-route",
        "/cards/mtg/cards/x/y",
        "/cards/mtg/cards/00000000-0000-0000-0000-000000000000",
        "/cards/zzz/cards/abc",
        "/cards/mtg/sets/nosuchset",
        "/sealed/mtg/999999999",
        "/sealed/mtg/sets/nosuchset",
        "/decks/mtg/precons/no-such-precon",
        "/keywords/mtg/no-such-keyword",
        "/keywords/zzz",
        "/rules/mtg/9999",
        "/rules/zzz",
        "/releases/zzz",
    ] {
        let (status, headers, html) = send_text(&app, get(path)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{path}");
        assert_eq!(
            content_type(&headers),
            Some("text/html; charset=utf-8"),
            "{path}"
        );
        assert!(
            html.contains(r#"<meta name="robots" content="noindex, nofollow" data-managed="seo">"#),
            "{path}: {html}"
        );
        assert!(
            html.contains(r#"<div id="app"></div>"#),
            "{path}: the SPA still mounts"
        );
        assert_eq!(count(&html, r#"name="robots""#), 1, "{path}");
    }
}

#[tokio::test]
async fn spa_only_routes_stay_200_and_files_stay_files() {
    let (app, _seeded) = combined_app("spa-only").await;
    for path in [
        "/login",
        "/collection",
        "/collection/mtg/sets/abc",
        "/tools/mtg/life",
        "/u/someone-0001",
        "/oauth/authorize?client_id=x",
        "/docs",
        "/cards/mtg/cards",
        "/settings/",
    ] {
        let (status, headers, html) = send_text(&app, get(path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(cache_control(&headers), Some(DOCUMENT_CACHE), "{path}");
        assert_eq!(html, SHELL, "{path}: today's shell, untouched");
    }
    let (status, headers, body) = send_text(&app, get("/assets/index-abc.js")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        cache_control(&headers),
        Some("public, max-age=31536000, immutable")
    );
    assert!(body.contains("console.log"));
    let (status, _headers, body) = send_text(&app, get("/robots.txt")).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "User-agent: *"));
    // A missing file is a plain 404, never the HTML shell.
    for path in ["/assets/gone-123.js", "/favicon-missing.png"] {
        let (status, headers, body) = send_text(&app, get(path)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(
            content_type(&headers),
            Some("text/plain; charset=utf-8"),
            "{path}"
        );
        assert!(!body.contains("id=\"app\""), "{path}");
    }
    // `/api/*` keeps its JSON 404.
    let (status, _headers, body) = send(&app, get("/api/not-a-route")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.get("error").is_some());
    // A document is read-only — and so is a real file: any other method reaches the document
    // handler (not `ServeDir`'s bare 405), so it carries `Allow` and the marker.
    for path in [
        "/login",
        "/cards/mtg/cards",
        "/assets/index-abc.js",
        "/nope",
    ] {
        assert_method_not_allowed(&app, path).await;
    }
}

/// A `POST` to `path` is the document handler's `405`: `Allow: GET, HEAD` and the marker.
async fn assert_method_not_allowed(app: &Router, path: &str) {
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .body(Body::empty())
        .unwrap();
    let (status, headers, _body) = send_text(app, request).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{path}");
    assert_eq!(
        headers.get("allow").and_then(|v| v.to_str().ok()),
        Some("GET, HEAD"),
        "{path}"
    );
    assert_eq!(
        headers.get(DOCUMENT_MARKER).and_then(|v| v.to_str().ok()),
        Some("1"),
        "{path}"
    );
}

#[tokio::test]
async fn the_document_ignores_host_cookies_and_authorization() {
    let (app, seeded) = combined_app("visitor-independent").await;
    let path = format!("/cards/mtg/cards/{}", seeded.card_id);
    let (_, plain_headers, plain) = send_text(&app, get(&path)).await;
    let request = Request::builder()
        .method("GET")
        .uri(&path)
        .header("host", "evil.example")
        .header("x-forwarded-host", "evil.example")
        .header(COOKIE, "tcglense_refresh=abc; theme=dark")
        .header(AUTHORIZATION, "Bearer tcgl_not_a_real_key")
        .body(Body::empty())
        .unwrap();
    let (status, headers, html) = send_text(&app, request).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(html, plain, "the same bytes for every visitor");
    assert_eq!(headers.get("etag"), plain_headers.get("etag"));
    assert!(!html.contains("evil.example"));
    assert!(
        headers.get("vary").is_none() || !headers["vary"].to_str().unwrap_or("").contains("ookie")
    );

    // A revalidation with the ETag is a bodyless 304.
    let etag = plain_headers["etag"].to_str().expect("etag").to_string();
    let request = Request::builder()
        .method("GET")
        .uri(&path)
        .header("if-none-match", &etag)
        .body(Body::empty())
        .unwrap();
    let (status, headers, body) = send_text(&app, request).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(headers["etag"].to_str().ok(), Some(etag.as_str()));
}

/// Serve `body` at `/index.html` on a loopback port (the split deploy's web server).
async fn shell_server(body: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind shell server");
    let addr = listener.local_addr().expect("local addr");
    let app = axum::Router::new().route(
        "/index.html",
        axum::routing::get(move || async move { ([("content-type", "text/html")], body) }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}/index.html")
}

#[tokio::test]
async fn split_deploys_serve_documents_from_a_fetched_shell() {
    let url = shell_server(SHELL).await;
    let state = state_with(None, Some(url)).await;
    let seeded = seeded(&state).await;
    let app = build_router(state);

    let path = format!("/cards/mtg/cards/{}", seeded.card_id);
    let (status, headers, html) = send_text(&app, get(&path)).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert_eq!(
        headers.get(DOCUMENT_MARKER).and_then(|v| v.to_str().ok()),
        Some("1")
    );
    assert_safe_page(&html);
    let (status, _headers, html) = send_text(&app, get("/login")).await;
    assert_eq!((status, html.as_str()), (StatusCode::OK, SHELL));
    let (status, _headers, html) = send_text(&app, get("/nope")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(html.contains("noindex, nofollow"));
    for path in ["/login", "/cards/mtg/cards", "/nope"] {
        assert_method_not_allowed(&app, path).await;
    }
    // The API still answers its own routes, and an unknown API path stays JSON.
    let (status, _headers, _body) = send(&app, get("/api/health")).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _headers, body) = send(&app, get("/api/nope")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.get("error").is_some());
}

#[tokio::test]
async fn an_unreachable_shell_is_a_503_without_the_marker() {
    // Port 9 on loopback refuses at once: no shell can be fetched.
    let state = state_with(None, Some("http://127.0.0.1:9/index.html".into())).await;
    let app = build_router(state);
    let (status, headers, _body) = send_text(&app, get("/cards/mtg")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(cache_control(&headers), Some("no-store"));
    // No marker: the edge falls back to its own index.html.
    assert!(headers.get(DOCUMENT_MARKER).is_none());
}

#[tokio::test]
async fn without_spa_serving_unmatched_paths_stay_the_routers_404() {
    let state = state_with(None, None).await;
    let app = build_router(state);
    let (status, headers, body) = send_text(&app, get("/cards/mtg")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert!(body.is_empty());
    assert!(headers.get(DOCUMENT_MARKER).is_none());
}
