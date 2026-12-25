//! CORS contract (plus the public health probe).

use super::harness::*;
use crate::config::Config;

const DEV: &str = "http://localhost:5173";
const APP: &str = "capacitor://localhost";

/// The real router with `CORS_ALLOWED_ORIGINS` naming the app's webview origins, MCP on.
async fn app_with_origins() -> TestApp {
    let mut state = test_state().await;
    state.config = std::sync::Arc::new(Config {
        cors_allowed_origins: vec![APP.to_string(), "https://localhost".to_string()],
        mcp_enabled: true,
        ..(*state.config).clone()
    });
    test_app_over(state)
}

fn from_origin(method: &str, uri: &str, origin: Option<&str>) -> Request<Body> {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(origin) = origin {
        request = request.header(ORIGIN, origin);
    }
    if method == "OPTIONS" {
        request = request
            .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .header("access-control-request-headers", "authorization");
    }
    request.body(Body::empty()).unwrap()
}

/// Every CORS header (and `Vary`) on the answer, in name order.
async fn cors_headers(
    app: &TestApp,
    method: &str,
    uri: &str,
    origin: Option<&str>,
) -> Vec<(String, String)> {
    let (_, headers, _) = send_text(app, from_origin(method, uri, origin)).await;
    let mut found: Vec<(String, String)> = headers
        .iter()
        .filter(|(name, _)| name.as_str().starts_with("access-control-") || *name == "vary")
        .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_string()))
        .collect();
    found.sort();
    found
}

fn value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

const ALLOW_ORIGIN: &str = "access-control-allow-origin";
const ALLOW_CREDENTIALS: &str = "access-control-allow-credentials";

/// With nothing configured the headers are the ones sent before `CORS_ALLOWED_ORIGINS` existed:
/// a constant, whatever the request's origin (a browser rejects it for any page but the dev one).
#[tokio::test]
async fn unconfigured_cors_headers_are_unchanged() {
    let app = test_app().await;
    let pairs = |list: &[(&str, &str)]| {
        list.iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect::<Vec<_>>()
    };
    for origin in [Some(DEV), Some(APP), Some("https://evil.example.com"), None] {
        assert_eq!(
            cors_headers(&app, "GET", "/api/health", origin).await,
            pairs(&[(ALLOW_CREDENTIALS, "true"), (ALLOW_ORIGIN, DEV),]),
            "{origin:?}"
        );
        assert_eq!(
            cors_headers(&app, "OPTIONS", "/api/auth/login", origin).await,
            pairs(&[
                (ALLOW_CREDENTIALS, "true"),
                (
                    "access-control-allow-headers",
                    "authorization,content-type,x-play-seat"
                ),
                (
                    "access-control-allow-methods",
                    "GET,POST,PUT,DELETE,OPTIONS"
                ),
                (ALLOW_ORIGIN, DEV),
            ]),
            "{origin:?}"
        );
    }
}

#[tokio::test]
async fn a_configured_origin_is_allowed_without_credentials() {
    let app = app_with_origins().await;
    for origin in [APP, "https://localhost"] {
        // A preflight, a plain read, the cookie-authenticated refresh and an error answer.
        for (method, uri) in [
            ("OPTIONS", "/api/auth/login"),
            ("GET", "/api/health"),
            ("POST", "/api/auth/refresh"),
            ("GET", "/api/collection/mtg"),
            ("GET", "/api/no-such-route"),
        ] {
            let headers = cors_headers(&app, method, uri, Some(origin)).await;
            assert_eq!(value(&headers, ALLOW_ORIGIN), Some(origin), "{uri}");
            assert_eq!(value(&headers, ALLOW_CREDENTIALS), None, "{uri}");
            assert_eq!(value(&headers, "vary"), Some("origin"), "{uri}");
        }
        let (status, headers, _) = send_text(
            &app,
            from_origin("OPTIONS", "/api/auth/login", Some(origin)),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers["access-control-allow-headers"],
            "authorization,content-type,x-play-seat"
        );
        assert_eq!(
            headers["access-control-allow-methods"],
            "GET,POST,PUT,DELETE,OPTIONS,PATCH"
        );
        assert_eq!(headers["access-control-max-age"], "600");
    }
}

#[tokio::test]
async fn configured_origins_leave_the_dev_origin_credentialed_and_others_with_nothing() {
    let app = app_with_origins().await;
    for (method, uri) in [("OPTIONS", "/api/auth/refresh"), ("GET", "/api/health")] {
        let headers = cors_headers(&app, method, uri, Some(DEV)).await;
        assert_eq!(value(&headers, ALLOW_ORIGIN), Some(DEV));
        assert_eq!(value(&headers, ALLOW_CREDENTIALS), Some("true"));

        for origin in [
            None,
            Some("null"),
            Some("https://evil.example.com"),
            Some("http://localhost"),
            Some("capacitor://localhost.evil.example"),
            Some("https://localhost:8443"),
        ] {
            let headers = cors_headers(&app, method, uri, origin).await;
            assert_eq!(value(&headers, ALLOW_ORIGIN), None, "{origin:?}");
            assert_eq!(value(&headers, ALLOW_CREDENTIALS), None, "{origin:?}");
            // Still marked, so a cache never replays this header-less answer to the app.
            assert_eq!(value(&headers, "vary"), Some("origin"), "{origin:?}");
        }
    }
}

/// The app's origins are for the first-party REST API: MCP and the OAuth endpoints other
/// people's clients call stay closed to pages, while the SPA's own consent calls work.
#[tokio::test]
async fn configured_origins_do_not_reach_mcp_or_the_oauth_client_endpoints() {
    let app = app_with_origins().await;
    for uri in [
        "/api/mcp",
        "/api/oauth/register",
        "/api/oauth/token",
        "/api/oauth/revoke",
        "/.well-known/oauth-authorization-server",
        "/.well-known/oauth-protected-resource/api/mcp",
    ] {
        for method in ["OPTIONS", "GET", "POST"] {
            let headers = cors_headers(&app, method, uri, Some(APP)).await;
            assert_eq!(value(&headers, ALLOW_ORIGIN), None, "{method} {uri}");
            assert_eq!(value(&headers, ALLOW_CREDENTIALS), None, "{method} {uri}");
        }
        let headers = cors_headers(&app, "OPTIONS", uri, Some(DEV)).await;
        assert_eq!(value(&headers, ALLOW_ORIGIN), Some(DEV), "{uri}");
    }
    let headers = cors_headers(&app, "OPTIONS", "/api/oauth/authorize", Some(APP)).await;
    assert_eq!(value(&headers, ALLOW_ORIGIN), Some(APP));
}

/// A drained instance still answers the app's `/api/config`, so it must stay readable there.
#[tokio::test]
async fn configured_origins_apply_during_maintenance() {
    let mut state = test_state().await;
    state.config = std::sync::Arc::new(Config {
        cors_allowed_origins: vec![APP.to_string()],
        maintenance_mode: true,
        ..(*state.config).clone()
    });
    let app = test_app_over(state);
    for uri in ["/api/config", "/api/games"] {
        let headers = cors_headers(&app, "GET", uri, Some(APP)).await;
        assert_eq!(value(&headers, ALLOW_ORIGIN), Some(APP), "{uri}");
        assert_eq!(value(&headers, ALLOW_CREDENTIALS), None, "{uri}");
    }
}

#[tokio::test]
async fn cors_preflight_allows_dev_origin_with_credentials() {
    let app = test_app().await;
    let (status, headers, _) = send(
        &app,
        Request::builder()
            .method("OPTIONS")
            .uri("/api/auth/login")
            .header(ORIGIN, "http://localhost:5173")
            .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert!(status.is_success(), "preflight status was {status}");
    let allow_origin = headers
        .get(ACCESS_CONTROL_ALLOW_ORIGIN)
        .and_then(|v| v.to_str().ok());
    // Echoes the explicit origin (never the wildcard, which is illegal with creds).
    assert_eq!(allow_origin, Some("http://localhost:5173"));
    assert_ne!(allow_origin, Some("*"));
    assert_eq!(
        headers
            .get(ACCESS_CONTROL_ALLOW_CREDENTIALS)
            .and_then(|v| v.to_str().ok()),
        Some("true")
    );
}

#[tokio::test]
async fn cors_does_not_authorize_foreign_or_near_miss_origins() {
    let app = test_app().await;
    // A near-miss (right host, wrong port) and a look-alike host prove the
    // allow-list is an exact match, not a prefix/substring one.
    for origin in [
        "https://evil.example.com",
        "http://localhost:5174",
        "http://localhost.evil.com",
    ] {
        let (_, headers, _) = send(
            &app,
            Request::builder()
                .method("GET")
                .uri("/api/health")
                .header(ORIGIN, origin)
                .body(Body::empty())
                .unwrap(),
        )
        .await;

        // The allow-list is a single pinned origin, so `Access-Control-Allow-Origin`
        // is ALWAYS that exact value — never the requesting (foreign) origin and
        // never `*`. The browser compares its origin to this header and blocks the
        // cross-origin response on the mismatch. Asserting it stays pinned also
        // catches a regression to `mirror_request` or a widened allow-list (either
        // would echo the foreign origin here).
        let allow_origin = headers
            .get(ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|v| v.to_str().ok());
        assert_eq!(
            allow_origin,
            Some("http://localhost:5173"),
            "ACAO must stay pinned to the one allowed origin for {origin}"
        );
        assert_ne!(
            allow_origin,
            Some(origin),
            "must never echo the foreign origin"
        );
        assert_ne!(allow_origin, Some("*"));
    }
}

#[tokio::test]
async fn health_is_public() {
    let app = test_app().await;
    let (status, _, body) = send(&app, get("/api/health")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
}
