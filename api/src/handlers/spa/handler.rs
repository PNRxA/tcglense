//! The document handler: answers every SPA page request the API serves (the combined image's
//! fallback for paths no file matches, and — with `WEB_SHELL_URL` — the documents a split
//! deploy's Caddy forwards).
//!
//! | Request | Answer |
//! |---|---|
//! | a covered catalog URL that resolves | `200`, the shell with the page's head + summary |
//! | a covered URL naming nothing (unknown game/id/code/slug/keyword/rule) | `404`, shell + `noindex` |
//! | any other SPA route | `200`, the shell as built |
//! | a path the SPA has no route for | `404`, shell + `noindex` (the SPA renders its not-found view) |
//! | …that looks like a file (`/assets/x.js`, `/favicon.png`) | `404`, plain text |
//! | anything, when no shell can be loaded | `503` (the edge then serves its own `index.html`) |
//!
//! The response is a pure function of the URL: no cookie, `Authorization` or `Host` is read
//! (absolute URLs come from `PUBLIC_SITE_URL`), so it is safe for a shared cache. A successful
//! page is `public, no-cache` with a weak `ETag` (revalidation is a cheap `304`, and a deploy's
//! new asset hashes are never masked by a cached shell); a `404` / `503` is `no-store`. Every
//! answer but the `503` carries [`DOCUMENT_MARKER`], which is how a split deploy's Caddy tells a
//! document from an API that doesn't serve them (it then falls back to its local shell).
//!
//! The catalog reads are bounded twice: a semaphore caps concurrent renders at half the DB
//! pool (at least 1, at most 16 — [`render_permits`]; past it a render waits its turn) and one
//! timeout caps the wait plus the reads (a request still queued at the deadline never touches
//! the DB). Both, and any read
//! error, fail open to the plain shell — a degraded page, never an error page.

use std::sync::Arc;
use std::time::Duration;

use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use tokio::sync::Semaphore;

use super::load::{self, Outcome};
use super::routes::{self, MAX_PATH_BYTES, Page};
use super::shell::{ShellOrigin, ShellSource};
use super::template::{Injection, ShellTemplate, head_tags};
use crate::handlers::cache::{if_none_match_matches, weak_etag};
use crate::state::AppState;

/// Response header on every document answer (see the module docs). Lower-case, as HTTP/2
/// sends it; Caddy's `header` response matcher is case-insensitive.
pub(crate) const DOCUMENT_MARKER: &str = "x-tcglense-document";

/// The most concurrent page renders (catalog reads) per process, however large the pool.
/// Past the cap a request gets the plain shell at once — a crawl burst can't queue up on the
/// DB pool behind page metadata.
const MAX_CONCURRENT_RENDERS: usize = 16;

/// The render cap for a pool of `max_connections`: half the pool, at least 1, at most
/// [`MAX_CONCURRENT_RENDERS`] — so renders can never hold more than half the connections and
/// the API's own requests always have the rest. SQLite's single-connection pool → 1; the
/// default Postgres pool of 10 → 5.
pub(crate) fn render_permits(max_connections: u32) -> usize {
    crate::db::half_pool(max_connections).min(MAX_CONCURRENT_RENDERS)
}
/// Upper bound on one page's catalog reads before the plain shell is served instead.
const RENDER_TIMEOUT: Duration = Duration::from_secs(3);

/// `Cache-Control` of a successful document: cacheable, but revalidated on every use (the
/// shell names the current deploy's hashed assets).
pub(crate) const DOCUMENT_CACHE: &str = "public, no-cache";

/// The SPA document service's process-wide state: the shell source and the render permits.
pub struct SpaDocuments {
    shell: ShellSource,
    permits: Semaphore,
}

impl SpaDocuments {
    /// From the config: `WEB_ROOT`'s `index.html` when set, else `WEB_SHELL_URL`, else `None`
    /// (the API serves no documents). `max_connections` is the DB pool's size, which bounds
    /// the concurrent renders ([`render_permits`]).
    pub(crate) fn from_config(
        config: &crate::config::Config,
        max_connections: u32,
    ) -> Option<Arc<Self>> {
        let origin = match (&config.web_root, &config.web_shell_url) {
            (Some(root), _) => ShellOrigin::Disk(root.join("index.html")),
            (None, Some(url)) => ShellOrigin::Remote(url.clone()),
            (None, None) => return None,
        };
        Some(Arc::new(Self {
            shell: ShellSource::new(origin),
            permits: Semaphore::new(render_permits(max_connections)),
        }))
    }
}

/// A path whose last segment has a file extension (`app.js`, `favicon.png`) — a request for
/// a static file that doesn't exist, answered with a plain 404 rather than the HTML shell.
/// Only consulted for paths that match no SPA route (rule numbers like `702.19b` do match).
fn looks_like_file(path: &str) -> bool {
    let last = path.rsplit('/').next().unwrap_or("");
    match last.rsplit_once('.') {
        Some((stem, ext)) => {
            !stem.is_empty()
                && (1..=16).contains(&ext.len())
                && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        }
        None => false,
    }
}

fn marker() -> (HeaderName, HeaderValue) {
    (
        HeaderName::from_static(DOCUMENT_MARKER),
        HeaderValue::from_static("1"),
    )
}

fn plain_not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            marker(),
        ],
        "Not Found",
    )
        .into_response()
}

fn shell_unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        "The page shell is unavailable.",
    )
        .into_response()
}

/// An HTML document response. A `200` gets the `ETag` (and a matching `If-None-Match` a
/// bodyless `304`); anything else is `no-store`.
fn document(status: StatusCode, html: String, if_none_match: Option<&str>) -> Response {
    let html_type = HeaderValue::from_static("text/html; charset=utf-8");
    if status != StatusCode::OK {
        return (
            status,
            [
                (header::CONTENT_TYPE, html_type),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
                marker(),
            ],
            html,
        )
            .into_response();
    }
    let etag = weak_etag(html.as_bytes());
    let Ok(etag_value) = HeaderValue::from_str(&etag) else {
        return (status, [(header::CONTENT_TYPE, html_type), marker()], html).into_response();
    };
    let cache = HeaderValue::from_static(DOCUMENT_CACHE);
    if if_none_match.is_some_and(|inm| if_none_match_matches(inm, &etag)) {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        let headers = response.headers_mut();
        headers.insert(header::ETAG, etag_value);
        headers.insert(header::CACHE_CONTROL, cache);
        let (name, value) = marker();
        headers.insert(name, value);
        return response;
    }
    (
        status,
        [
            (header::CONTENT_TYPE, html_type),
            (header::CACHE_CONTROL, cache),
            (header::ETAG, etag_value),
            marker(),
        ],
        html,
    )
        .into_response()
}

/// Serve one SPA document request (see the module docs).
pub async fn serve_document(State(state): State<AppState>, request: Request) -> Response {
    let Some(spa) = state.spa.clone() else {
        // Not wired without a shell source; a defensive answer all the same.
        return plain_not_found();
    };
    let method = request.method();
    if method != Method::GET && method != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [
                (header::ALLOW, HeaderValue::from_static("GET, HEAD")),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
                marker(),
            ],
        )
            .into_response();
    }
    let path = request.uri().path().to_owned();
    let query = request.uri().query().map(str::to_owned);
    // The one request header read: a conditional revalidation (never cookies, auth or Host).
    let if_none_match = request
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    drop(request);

    let route = if path.len() <= MAX_PATH_BYTES {
        routes::match_path(&path)
    } else {
        None
    };
    if route.is_none() && looks_like_file(&path) {
        return plain_not_found();
    }

    let Some(shell) = spa.shell.get(&state.http).await else {
        return shell_unavailable();
    };
    let inm = if_none_match.as_deref();

    let Some(route) = route else {
        return document(StatusCode::NOT_FOUND, shell.render_not_found(), inm);
    };
    if route.page == Page::ShellOnly {
        return document(StatusCode::OK, shell.raw().to_string(), inm);
    }

    // A covered page: bounded catalog reads, failing open to the plain shell.
    // The wait for a permit is inside the timeout: a small pool (SQLite's single connection
    // gives one permit) must queue a concurrent crawler for the few milliseconds a render
    // takes, not hand it the generic shell — while a real backlog still fails open at the
    // deadline without ever touching the DB.
    let origin = state.config.public_site_url.as_str();
    let outcome = tokio::time::timeout(RENDER_TIMEOUT, async {
        let _permit = spa.permits.acquire().await.map_err(|_| {
            crate::error::AppError::Internal("the render permits were closed".to_string())
        })?;
        load::resolve(&state, origin, &route, query.as_deref()).await
    })
    .await;
    match outcome {
        Ok(Ok(Outcome::Page(meta, summary))) => {
            document(StatusCode::OK, render(&shell, &meta, &summary, origin), inm)
        }
        Ok(Ok(Outcome::NotFound)) => document(StatusCode::NOT_FOUND, shell.render_not_found(), inm),
        Ok(Ok(Outcome::Shell)) => document(StatusCode::OK, shell.raw().to_string(), inm),
        Ok(Err(e)) => {
            tracing::warn!(path = %path, error = %e, "page metadata lookup failed; serving the plain shell");
            document(StatusCode::OK, shell.raw().to_string(), inm)
        }
        Err(_) => {
            tracing::warn!(path = %path, "page metadata lookup timed out; serving the plain shell");
            document(StatusCode::OK, shell.raw().to_string(), inm)
        }
    }
}

fn render(
    shell: &ShellTemplate,
    meta: &super::pages::PageMeta,
    summary: &super::summary::Summary,
    origin: &str,
) -> String {
    shell.render(&Injection {
        head: head_tags(meta, origin),
        summary: summary.render(),
    })
}

#[cfg(test)]
mod tests {
    use super::{MAX_CONCURRENT_RENDERS, looks_like_file, render_permits};

    #[test]
    fn renders_never_take_more_than_half_the_pool() {
        assert_eq!(render_permits(0), 1);
        assert_eq!(render_permits(1), 1); // SQLite's single connection
        assert_eq!(render_permits(10), 5); // the default Postgres pool
        assert_eq!(render_permits(33), MAX_CONCURRENT_RENDERS);
        assert_eq!(render_permits(u32::MAX), MAX_CONCURRENT_RENDERS);
    }

    #[test]
    fn file_like_paths() {
        for path in [
            "/assets/index-abc.js",
            "/favicon.png",
            "/x/site.webmanifest",
            "/a.b",
        ] {
            assert!(looks_like_file(path), "{path}");
        }
        for path in [
            "/",
            "/cards",
            "/.well-known",
            "/rules/mtg/702.19b.",
            "/a.has-dash",
        ] {
            assert!(!looks_like_file(path), "{path}");
        }
    }
}
