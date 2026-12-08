//! Diagnostics for a definitive upstream "not available" (`4xx`) answer, captured while
//! the provider's response is still in hand: the URL, status, `server` header, the edge's
//! cache/node headers and a short sanitised body snippet — the part that actually says
//! *why* (e.g. a WAF's "Sorry, you have been blocked …").
//!
//! Level policy ([`is_routine_unavailable`]): the TCGplayer product CDN `403`/`404`ing a
//! product with no art is routine and stays at **debug** (issue #214), and so does Scryfall
//! refusing a `/png/` rendition (it ends PNG hotlinking on 1 January 2027; the proxy falls
//! back to `large`). Anything else — a Scryfall host refusing art the catalog says exists,
//! or an unusual TCGplayer status — is abnormal and logs at **warn**. When the line would
//! be routine and debug is off for this module, nothing is captured at all
//! ([`wants_detail`]), so the common case reads no body. The line is emitted only when the provider was actually
//! asked (the miss is then negatively cached), so it fires once per asset per negative-cache
//! window, never once per view.

use std::time::Duration;

use reqwest::{Response, StatusCode, header};

/// Read at most this much of an error body — never buffer an unbounded one.
const BODY_PREFIX_BYTES: usize = 512;
/// Keep at most this many characters of the cleaned snippet.
const SNIPPET_CHARS: usize = 200;
/// Cap on one logged header value.
const HEADER_VALUE_CHARS: usize = 100;
/// Bound on reading the body prefix: a stalled error body must not hold the request.
const BODY_READ_TIMEOUT: Duration = Duration::from_secs(2);

/// What a definitive-`4xx` response looked like (see the module docs).
pub(super) struct UnavailableDetail {
    url: String,
    status: StatusCode,
    server: String,
    edge_headers: String,
    snippet: String,
}

impl UnavailableDetail {
    /// Capture the diagnostics from `response` (consuming at most [`BODY_PREFIX_BYTES`] of
    /// its body). `url` is the public provider CDN URL that was requested.
    pub(super) async fn capture(url: &str, response: Response) -> Self {
        let status = response.status();
        let headers = response.headers();
        let server = headers
            .get(header::SERVER)
            .map(|v| clean_header(v.as_bytes()))
            .unwrap_or_default();
        let edge_headers = headers
            .iter()
            .filter(|(name, _)| {
                let name = name.as_str();
                name.starts_with("scyfall-")
                    || name.starts_with("scryfall-")
                    || name == "cf-ray"
                    || name == "cf-cache-status"
            })
            .map(|(name, value)| format!("{name}={}", clean_header(value.as_bytes())))
            .collect::<Vec<_>>()
            .join("; ");
        let prefix = read_prefix(response, BODY_PREFIX_BYTES).await;
        Self {
            url: url.to_string(),
            status,
            server,
            edge_headers,
            snippet: sanitize_snippet(&prefix),
        }
    }

    /// Emit the line at the level [`is_routine_unavailable`] picks.
    pub(super) fn log(&self) {
        let parsed = reqwest::Url::parse(&self.url).ok();
        let host = parsed
            .as_ref()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default();
        let routine = parsed
            .as_ref()
            .is_some_and(|u| is_routine_unavailable(u, self.status));
        macro_rules! emit {
            ($level:ident) => {
                tracing::$level!(
                    url = %self.url,
                    host = %host,
                    status = self.status.as_u16(),
                    server = %self.server,
                    edge_headers = %self.edge_headers,
                    body = %self.snippet,
                    "image unavailable upstream (definitive 4xx; negatively cached)"
                )
            };
        }
        if routine {
            emit!(debug);
        } else {
            emit!(warn);
        }
    }
}

/// Whether a definitive `4xx` from `host` is routine (debug) rather than abnormal (warn):
/// only the TCGplayer product CDN's `403`/`404` for a product with no art is routine.
pub(super) fn is_routine_unavailable(url: &reqwest::Url, status: StatusCode) -> bool {
    let host = url.host_str().unwrap_or_default();
    let tcgplayer_no_art = host.eq_ignore_ascii_case("tcgplayer-cdn.tcgplayer.com")
        && matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND);
    // Scryfall's PNG rendition is going away for hotlinking-style use; the card-image
    // handler already serves `large` instead, so a refusal there is expected, not news.
    let scryfall_png = host.eq_ignore_ascii_case("cards.scryfall.io")
        && url.path().starts_with("/png/")
        && (status.is_client_error() || status.is_redirection());
    tcgplayer_no_art || scryfall_png
}

/// Whether to capture [`UnavailableDetail`] for a definitive refusal of `url`: always for
/// a warn-level line; for a routine (debug) one only when debug is enabled for **this**
/// module — the same target [`UnavailableDetail::log`] emits on — so the common TCGplayer
/// no-art `403` reads no body and logs nothing at the default level.
pub(super) fn wants_detail(url: &str, status: StatusCode) -> bool {
    let routine = reqwest::Url::parse(url)
        .ok()
        .is_some_and(|u| is_routine_unavailable(&u, status));
    !routine || tracing::enabled!(tracing::Level::DEBUG)
}

/// Up to `limit` bytes of the body, reading chunk by chunk (never the whole body) within
/// [`BODY_READ_TIMEOUT`]. A read error or timeout just ends the prefix early.
async fn read_prefix(mut response: Response, limit: usize) -> Vec<u8> {
    let mut buf = Vec::new();
    let read = async {
        while buf.len() < limit {
            match response.chunk().await {
                Ok(Some(chunk)) => buf.extend_from_slice(&chunk),
                _ => break,
            }
        }
    };
    let _ = tokio::time::timeout(BODY_READ_TIMEOUT, read).await;
    buf.truncate(limit);
    buf
}

/// A body prefix made log-safe: lossy UTF-8, HTML tags dropped (crudely: anything between
/// `<` and `>`), control characters → spaces, whitespace collapsed, and at most
/// [`SNIPPET_CHARS`] characters (cut on a char boundary, marked with `…`).
pub(super) fn sanitize_snippet(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut stripped = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => {
                in_tag = true;
                stripped.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            c if c.is_control() => stripped.push(' '),
            c => stripped.push(c),
        }
    }
    truncate_chars(
        &stripped.split_whitespace().collect::<Vec<_>>().join(" "),
        SNIPPET_CHARS,
    )
}

fn clean_header(value: &[u8]) -> String {
    let text: String = String::from_utf8_lossy(value)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    truncate_chars(text.trim(), HEADER_VALUE_CHARS)
}

fn truncate_chars(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;

    use super::{
        SNIPPET_CHARS, is_routine_unavailable, read_prefix, sanitize_snippet, wants_detail,
    };

    fn routine(url: &str, status: StatusCode) -> bool {
        is_routine_unavailable(&reqwest::Url::parse(url).expect("url"), status)
    }

    const TCG: &str = "https://tcgplayer-cdn.tcgplayer.com/product/1_in_1000x1000.jpg";

    #[test]
    fn level_policy_quiets_only_tcgplayer_missing_art_and_scryfall_png() {
        assert!(
            !routine(
                "https://cards.scryfall.io/large/front/a/b/x.jpg?1",
                StatusCode::FORBIDDEN
            ),
            "a Scryfall art 403 is abnormal → warn"
        );
        assert!(!routine(
            "https://svgs.scryfall.io/sets/dsk.svg",
            StatusCode::NOT_FOUND
        ));
        assert!(
            routine(
                "https://cards.scryfall.io/png/front/a/b/x.png?1",
                StatusCode::FORBIDDEN
            ),
            "a refused PNG is expected after the cutoff (the proxy falls back) → debug"
        );
        assert!(
            !routine(
                "https://cards.scryfall.io/large/png/x.jpg",
                StatusCode::FORBIDDEN
            ),
            "only a /png/ path prefix counts"
        );
        assert!(
            routine(TCG, StatusCode::FORBIDDEN),
            "TCGplayer 403 = product with no art → debug"
        );
        assert!(routine(TCG, StatusCode::NOT_FOUND));
        assert!(
            !routine(TCG, StatusCode::UNAUTHORIZED),
            "any other TCGplayer status → warn"
        );
        assert!(!routine(TCG, StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS));
    }

    #[test]
    fn a_warn_level_refusal_always_captures_detail() {
        // With debug off (no subscriber), a routine line captures nothing; a warn-level
        // one still does.
        let none = tracing::subscriber::NoSubscriber::default();
        tracing::subscriber::with_default(none, || {
            assert!(wants_detail(
                "https://cards.scryfall.io/large/front/a/b/x.jpg",
                StatusCode::FORBIDDEN
            ));
            assert!(!wants_detail(TCG, StatusCode::FORBIDDEN));
        });
    }

    #[test]
    fn snippet_strips_tags_controls_and_collapses_whitespace() {
        let html = b"<html><head><title>Attention Required!</title></head>\n<body>\t<h1>Sorry, \
                     you have been blocked</h1>\r\n<p>You are unable to access r2.dev</p>\x07</body>";
        assert_eq!(
            sanitize_snippet(html),
            "Attention Required! Sorry, you have been blocked You are unable to access r2.dev"
        );
    }

    #[test]
    fn snippet_truncates_on_a_char_boundary() {
        // 300 three-byte chars: the cut lands mid-way and must not split one.
        let long = "€".repeat(300);
        let snippet = sanitize_snippet(long.as_bytes());
        assert_eq!(
            snippet.chars().count(),
            SNIPPET_CHARS + 1,
            "200 chars + the ellipsis"
        );
        assert!(snippet.ends_with('…'));
        assert!(snippet.starts_with("€€€"));

        // A prefix cut mid-character (as the 512-byte read can) degrades to U+FFFD, no panic.
        let cut = &"é".as_bytes()[..1];
        assert_eq!(sanitize_snippet(cut), "\u{FFFD}");
        assert_eq!(sanitize_snippet(b""), "");
    }

    #[tokio::test]
    async fn only_a_bounded_prefix_of_a_large_body_is_read() {
        let body = "x".repeat(64 * 1024);
        let app = axum::Router::new().fallback(move || {
            let body = body.clone();
            async move { (axum::http::StatusCode::FORBIDDEN, body) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let response = reqwest::get(format!("http://{addr}/"))
            .await
            .expect("response");
        let prefix = read_prefix(response, 512).await;
        assert_eq!(prefix.len(), 512);
        let snippet = sanitize_snippet(&prefix);
        assert_eq!(snippet.chars().count(), SNIPPET_CHARS + 1);
    }
}
