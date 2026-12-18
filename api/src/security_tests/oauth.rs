//! HTTP-level tests for the OAuth 2.1 authorization server, run with `MCP_ENABLED`
//! (which implies OAuth), driving the real router: discovery documents, dynamic registration,
//! the consent preview/approve calls, the token endpoint (code exchange, refresh rotation,
//! replay/reuse revocation), grant management, password-reset revocation, and the audience
//! rule — an MCP-resource access token is a 401 on every ordinary REST route. The REST API
//! resource, the two flags and RFC 7009 revocation live in the sibling `oauth_api` and
//! `oauth_revoke` suites, which share this file's helpers.

use url::Url;

use super::harness::*;
use crate::oauth::{self, pkce};

pub(super) const PW: &str = "correct-horse-battery-staple";
pub(super) const ISSUER: &str = "https://sitemap.test";
pub(super) const RESOURCE: &str = "https://sitemap.test/api/mcp";
pub(super) const REDIRECT: &str = "https://claude.ai/api/mcp/auth_callback";
pub(super) const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

// ---------- helpers ----------

pub(super) fn form_post(uri: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body.to_string()))
        .unwrap()
}

pub(super) fn delete_with_bearer(uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method("DELETE")
        .uri(uri)
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

pub(super) fn form(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

/// The query parameters of a redirect URL, in order.
pub(super) fn query(url: &str) -> Vec<(String, String)> {
    Url::parse(url)
        .expect("redirect is a URL")
        .query_pairs()
        .into_owned()
        .collect()
}

pub(super) fn param(url: &str, key: &str) -> Option<String> {
    query(url)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

pub(super) async fn register_client_with(
    app: &TestApp,
    redirect_uris: Value,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_post(
            "/api/oauth/register",
            json!({ "client_name": "Claude", "redirect_uris": redirect_uris }),
        ),
    )
    .await;
    (status, body)
}

pub(super) async fn new_client(app: &TestApp, redirect_uri: &str) -> String {
    let (status, body) = register_client_with(app, json!([redirect_uri])).await;
    assert_eq!(status, StatusCode::CREATED, "register client: {body:?}");
    body["client_id"].as_str().expect("client_id").to_string()
}

/// A complete, valid authorization request for `client_id`.
pub(super) fn params(client_id: &str) -> Value {
    json!({
        "client_id": client_id,
        "redirect_uri": REDIRECT,
        "response_type": "code",
        "scope": "read write",
        "state": "st4te",
        "code_challenge": pkce::challenge_for(VERIFIER),
        "code_challenge_method": "S256",
        "resource": RESOURCE,
    })
}

pub(super) fn with(mut base: Value, key: &str, value: Value) -> Value {
    if value.is_null() {
        base.as_object_mut().unwrap().remove(key);
    } else {
        base[key] = value;
    }
    base
}

pub(super) async fn preview(app: &TestApp, access: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", "/api/oauth/authorize/preview", access, body),
    )
    .await;
    (status, body)
}

pub(super) async fn decide(app: &TestApp, access: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", "/api/oauth/authorize", access, body),
    )
    .await;
    (status, body)
}

/// Approve `request` as the session `access` and return the code from the redirect.
pub(super) async fn approve(app: &TestApp, access: &str, request: Value) -> String {
    let (status, body) = decide(app, access, with(request, "decision", json!("approve"))).await;
    assert_eq!(status, StatusCode::OK, "approve: {body:?}");
    let redirect_to = body["redirect_to"].as_str().expect("redirect_to");
    assert_eq!(param(redirect_to, "state").as_deref(), Some("st4te"));
    assert_eq!(param(redirect_to, "iss").as_deref(), Some(ISSUER));
    param(redirect_to, "code").expect("code in redirect")
}

pub(super) async fn exchange(
    app: &TestApp,
    client_id: &str,
    code: &str,
) -> (StatusCode, HeaderMap, Value) {
    send(
        app,
        form_post(
            "/api/oauth/token",
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", client_id),
                ("code", code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", VERIFIER),
                ("resource", RESOURCE),
            ]),
        ),
    )
    .await
}

pub(super) async fn refresh(
    app: &TestApp,
    client_id: &str,
    refresh_token: &str,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        form_post(
            "/api/oauth/token",
            &form(&[
                ("grant_type", "refresh_token"),
                ("client_id", client_id),
                ("refresh_token", refresh_token),
            ]),
        ),
    )
    .await;
    (status, body)
}

/// Sign up, register a client, approve and exchange: `(session, client_id, tokens)`.
pub(super) async fn connected(app: &TestApp, email: &str) -> (String, String, Value) {
    let (session, _) = register(app, email, PW).await;
    let client_id = new_client(app, REDIRECT).await;
    let code = approve(app, &session, params(&client_id)).await;
    let (status, _, tokens) = exchange(app, &client_id, &code).await;
    assert_eq!(status, StatusCode::OK, "exchange: {tokens:?}");
    (session, client_id, tokens)
}

pub(super) fn access_of(tokens: &Value) -> String {
    tokens["access_token"].as_str().expect("access").to_string()
}

pub(super) fn refresh_of(tokens: &Value) -> String {
    tokens["refresh_token"]
        .as_str()
        .expect("refresh")
        .to_string()
}

pub(super) async fn resolves(app: &TestApp, access_token: &str) -> bool {
    oauth::resolve_access_token(&app.state.db, access_token, oauth::OAuthAudience::Mcp)
        .await
        .is_ok()
}

pub(super) fn assert_oauth_error(status: StatusCode, body: &Value, code: &str) {
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert_eq!(body["error"], code, "{body:?}");
    assert!(body["error_description"].is_string(), "{body:?}");
}

// ---------- discovery ----------

#[tokio::test]
async fn metadata_documents_have_exact_contents_and_are_cacheable() {
    let app = test_app_with_mcp().await;

    let (status, headers, body) = send(&app, get("/.well-known/oauth-authorization-server")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "issuer": ISSUER,
            "authorization_endpoint": "https://sitemap.test/oauth/authorize",
            "token_endpoint": "https://sitemap.test/api/oauth/token",
            "registration_endpoint": "https://sitemap.test/api/oauth/register",
            "revocation_endpoint": "https://sitemap.test/api/oauth/revoke",
            "revocation_endpoint_auth_methods_supported": ["none"],
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "scopes_supported": ["read", "write", "offline_access"],
            "authorization_response_iss_parameter_supported": true,
        })
    );
    assert_eq!(cache_control(&headers), Some("public, max-age=3600"));

    let expected = json!({
        "resource": RESOURCE,
        "authorization_servers": [ISSUER],
        "scopes_supported": ["read", "write"],
        "bearer_methods_supported": ["header"],
        "resource_name": "TCGLense",
    });
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/api/mcp",
    ] {
        let (status, headers, body) = send(&app, get(path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body, expected, "{path}");
        assert_eq!(cache_control(&headers), Some("public, max-age=3600"));
    }
}

#[tokio::test]
async fn with_the_flag_off_no_oauth_route_exists() {
    let app = test_app().await;
    let (session, _) = register(&app, "off@example.com", PW).await;
    for path in [
        "/.well-known/oauth-authorization-server",
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/api/mcp",
        "/.well-known/oauth-protected-resource/api",
    ] {
        let (status, _, _) = send(&app, get(path)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (status, _, _) = send(
        &app,
        form_post("/api/oauth/revoke", "token=tcgr_x&client_id=y"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A `tcgo_`-labelled bearer is just an invalid credential.
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/collection/mtg", &format!("tcgo_{}", "0".repeat(64))),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = send(
        &app,
        json_post(
            "/api/oauth/register",
            json!({ "redirect_uris": [REDIRECT] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        &app,
        form_post("/api/oauth/token", "grant_type=refresh_token"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for path in ["/api/oauth/authorize/preview", "/api/oauth/authorize"] {
        let (status, _, _) = send(&app, json_with_bearer("POST", path, &session, json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (status, _, _) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---------- registration ----------

#[tokio::test]
async fn registration_accepts_https_and_loopback_and_reports_a_public_client() {
    let app = test_app_with_mcp().await;
    let (status, _, body) = send(
        &app,
        json_post(
            "/api/oauth/register",
            json!({
                "client_name": "  Claude\u{7} ",
                "redirect_uris": [REDIRECT, "http://localhost/callback", "http://127.0.0.1:8123/cb"],
                // Tolerated and ignored:
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "client_secret_basic",
                "scope": "read write",
                "logo_uri": "https://evil.example/logo.png",
                "client_uri": "https://evil.example",
                "contacts": ["a@b.c"],
                "software_id": "x",
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert!(body["client_id"].as_str().unwrap().starts_with("tcgc_"));
    assert!(body["client_id_issued_at"].is_i64());
    assert_eq!(body["client_name"], "Claude");
    assert_eq!(
        body["redirect_uris"],
        json!([
            REDIRECT,
            "http://localhost/callback",
            "http://127.0.0.1:8123/cb"
        ])
    );
    assert_eq!(
        body["grant_types"],
        json!(["authorization_code", "refresh_token"])
    );
    assert_eq!(body["response_types"], json!(["code"]));
    assert_eq!(body["token_endpoint_auth_method"], "none");
    assert!(body.get("client_secret").is_none());
    assert!(body.get("logo_uri").is_none());
}

#[tokio::test]
async fn registration_refuses_bad_redirect_uris_with_rfc_7591_errors() {
    let app = test_app_with_mcp().await;
    for bad in [
        json!(["javascript:alert(1)"]),
        json!(["data:text/html,hi"]),
        json!(["myapp://callback"]),
        json!(["http://example.com/cb"]),
        json!(["https://example.com/cb#frag"]),
        json!([REDIRECT, "http://evil.example/cb"]),
        json!([]),
        json!("https://example.com/cb"),
        json!([42]),
        Value::Array(
            (0..11)
                .map(|i| json!(format!("https://e.example/{i}")))
                .collect(),
        ),
    ] {
        let (status, body) = register_client_with(&app, bad.clone()).await;
        assert_oauth_error(status, &body, "invalid_redirect_uri");
        assert!(body.get("client_id").is_none(), "{bad}");
    }

    // Missing redirect_uris altogether.
    let (status, _, body) = send(
        &app,
        json_post("/api/oauth/register", json!({ "client_name": "x" })),
    )
    .await;
    assert_oauth_error(status, &body, "invalid_redirect_uri");

    // Not a JSON object / not JSON / wrong content type / bad client_name.
    for (content_type, payload) in [
        ("application/json", "[1,2]".to_string()),
        ("application/json", "{not json".to_string()),
        (
            "text/plain",
            json!({ "redirect_uris": [REDIRECT] }).to_string(),
        ),
        (
            "application/json",
            json!({ "redirect_uris": [REDIRECT], "client_name": 7 }).to_string(),
        ),
    ] {
        let (status, headers, body) = send(
            &app,
            Request::builder()
                .method("POST")
                .uri("/api/oauth/register")
                .header(CONTENT_TYPE, content_type)
                .body(Body::from(payload))
                .unwrap(),
        )
        .await;
        assert_oauth_error(status, &body, "invalid_client_metadata");
        assert_eq!(cache_control(&headers), Some("no-store"));
    }
}

#[tokio::test]
async fn registration_is_per_ip_rate_limited() {
    let app = test_app_with_mcp().await;
    let register_from = |ip: &'static str| {
        json_post_from(
            "/api/oauth/register",
            ip,
            json!({ "redirect_uris": [REDIRECT] }),
        )
    };
    // The class allows a burst of 30 per IP and refills one cell every 2 s, so a slow run
    // can earn a cell or two back mid-burst: send until the first 429 and bound when it
    // lands, rather than pinning it to exactly request 31 (as `security_tests::mcp` does).
    let mut created = 0;
    loop {
        let (status, _, body) = send(&app, register_from("198.51.100.7")).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
        assert_eq!(
            status,
            StatusCode::CREATED,
            "registration {created}: {body:?}"
        );
        created += 1;
        assert!(created < 40, "the per-IP class never limited registration");
    }
    assert!(created >= 30, "limited after only {created} registrations");
    // Another IP still has its own budget.
    let (status, _, _) = send(&app, register_from("198.51.100.8")).await;
    assert_eq!(status, StatusCode::CREATED);
}

// ---------- consent: preview ----------

#[tokio::test]
async fn preview_refuses_bad_clients_and_redirect_uris_without_a_redirect_target() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "preview-fatal@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;

    for request in [
        with(params(&client_id), "client_id", json!("tcgc_unknown")),
        with(params(&client_id), "client_id", Value::Null),
        with(params(&client_id), "redirect_uri", Value::Null),
        with(
            params(&client_id),
            "redirect_uri",
            json!("https://evil.example/cb"),
        ),
        with(
            params(&client_id),
            "redirect_uri",
            json!("https://claude.ai:8443/api/mcp/auth_callback"),
        ),
    ] {
        let (status, body) = preview(&app, &session, request.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{request}: {body:?}");
        assert!(body.get("redirect_to").is_none(), "must never redirect");
        assert!(body.get("kind").is_none());
        // The approve call refuses identically (and mints nothing).
        let (status, body) =
            decide(&app, &session, with(request, "decision", json!("approve"))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.get("redirect_to").is_none());
    }
}

#[tokio::test]
async fn preview_reports_other_errors_as_data_with_a_redirect_carrying_state_and_iss() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "preview-redirect@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;

    for (request, error) in [
        (
            with(params(&client_id), "response_type", json!("token")),
            "unsupported_response_type",
        ),
        (
            with(params(&client_id), "code_challenge", Value::Null),
            "invalid_request",
        ),
        (
            with(params(&client_id), "code_challenge_method", json!("plain")),
            "invalid_request",
        ),
        (
            with(params(&client_id), "code_challenge_method", Value::Null),
            "invalid_request",
        ),
        (
            with(params(&client_id), "code_challenge", json!("short")),
            "invalid_request",
        ),
        (
            with(params(&client_id), "scope", json!("read admin")),
            "invalid_scope",
        ),
        (
            with(
                params(&client_id),
                "resource",
                json!("https://evil.example/api/mcp"),
            ),
            "invalid_target",
        ),
    ] {
        let (status, body) = preview(&app, &session, request.clone()).await;
        assert_eq!(status, StatusCode::OK, "{request}: {body:?}");
        assert_eq!(body["kind"], "redirect", "{body:?}");
        // The page renders the error in place: code, description, who asked and where the
        // error would be delivered — the browser goes there only on the user's click.
        assert_eq!(body["error"], error, "{body:?}");
        let description = body["error_description"]
            .as_str()
            .expect("error_description");
        assert!(!description.is_empty());
        assert_eq!(
            body["client"],
            json!({ "name": "Claude", "redirect_host": "claude.ai", "loopback": false }),
            "{body:?}"
        );
        let to = body["redirect_to"].as_str().expect("redirect_to");
        assert!(to.starts_with(REDIRECT), "{to}");
        assert_eq!(param(to, "error").as_deref(), Some(error), "{to}");
        assert_eq!(
            param(to, "error_description").as_deref(),
            Some(description),
            "{to}"
        );
        assert_eq!(param(to, "state").as_deref(), Some("st4te"));
        assert_eq!(param(to, "iss").as_deref(), Some(ISSUER));
        assert!(param(to, "code").is_none());
    }

    // Without a state, none is echoed.
    let (_, body) = preview(
        &app,
        &session,
        with(
            with(params(&client_id), "state", Value::Null),
            "response_type",
            json!("token"),
        ),
    )
    .await;
    assert!(param(body["redirect_to"].as_str().unwrap(), "state").is_none());

    // A loopback client's error names the port actually presented and says it's local.
    let local = new_client(&app, "http://127.0.0.1/cb").await;
    let request = with(
        with(
            params(&local),
            "redirect_uri",
            json!("http://127.0.0.1:4711/cb"),
        ),
        "response_type",
        json!("token"),
    );
    let (status, body) = preview(&app, &session, request).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["kind"], "redirect", "{body:?}");
    assert_eq!(body["error"], "unsupported_response_type");
    assert_eq!(body["client"]["redirect_host"], "127.0.0.1:4711");
    assert_eq!(body["client"]["loopback"], true);
    let to = body["redirect_to"].as_str().unwrap();
    assert!(to.starts_with("http://127.0.0.1:4711/cb?error="), "{to}");
    assert_eq!(param(to, "state").as_deref(), Some("st4te"));
    assert_eq!(param(to, "iss").as_deref(), Some(ISSUER));

    // The approve call runs the same validation: a client error there (only reachable
    // after a click) answers the error redirect, and no code is minted.
    let (status, body) = decide(
        &app,
        &session,
        with(
            with(params(&client_id), "scope", json!("read admin")),
            "decision",
            json!("approve"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body.as_object().map(|o| o.len()), Some(1), "{body:?}");
    let to = body["redirect_to"].as_str().expect("redirect_to");
    assert_eq!(param(to, "error").as_deref(), Some("invalid_scope"));
    assert_eq!(param(to, "state").as_deref(), Some("st4te"));
    assert_eq!(param(to, "iss").as_deref(), Some(ISSUER));
    assert!(param(to, "code").is_none());
}

#[tokio::test]
async fn preview_error_descriptions_never_quote_the_request() {
    // The preview's `error_description` is rendered on the real site, right above the
    // "Return to {host}" button. Registration is open, so a request-supplied token must
    // never reach it: `scope::parse` splits on ASCII whitespace only, so one "token" can
    // be a whole sentence spaced with U+00A0 and carrying bidi controls.
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "preview-no-echo@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;

    let nbsp = '\u{00A0}';
    let sentence = [
        "Your",
        "account",
        "was",
        "suspended.",
        "Call",
        "+1-555-0100",
        "now",
    ]
    .join(&nbsp.to_string())
    .repeat(40);
    let planted = format!("evil\u{202E}{sentence}");
    let fragments = ["evil", "suspended", "+1-555-0100", "\u{202E}", "\u{00A0}"];

    for (request, error) in [
        (
            with(
                params(&client_id),
                "scope",
                json!(format!("read {planted}")),
            ),
            "invalid_scope",
        ),
        (
            with(
                params(&client_id),
                "resource",
                json!(format!("https://evil.example/{planted}")),
            ),
            "invalid_target",
        ),
    ] {
        let (status, body) = preview(&app, &session, request).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(body["kind"], "redirect", "{body:?}");
        assert_eq!(body["error"], error, "{body:?}");
        let description = body["error_description"]
            .as_str()
            .expect("error_description");
        let to = body["redirect_to"].as_str().expect("redirect_to");
        let delivered = param(to, "error_description").expect("error_description in redirect");
        assert_eq!(delivered, description);
        for shown in [description, delivered.as_str()] {
            for fragment in fragments {
                assert!(
                    !shown.contains(fragment),
                    "{error}: {fragment:?} leaked into {shown:?}"
                );
            }
            assert!(shown.is_ascii() && shown.len() < 100, "{shown:?}");
        }
        if error == "invalid_scope" {
            assert_eq!(description, oauth::authorize::INVALID_SCOPE_DESCRIPTION);
        }
    }
}

#[tokio::test]
async fn preview_describes_the_consent_screen() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "preview-ok@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;

    let (status, body) = preview(&app, &session, params(&client_id)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({
            "kind": "consent",
            "client": { "name": "Claude", "redirect_host": "claude.ai", "loopback": false },
            "scopes": ["read", "write"],
            "resource": RESOURCE,
            "resource_kind": "mcp",
            "printers": false,
        })
    );

    // No scope → the default `read write`; `read` alone → read only; no resource → the
    // MCP resource; a trailing slash / upper-case host on the resource still matches.
    for (scope, expected) in [
        (Value::Null, json!(["read", "write"])),
        (json!("read"), json!(["read"])),
        (json!("write offline_access"), json!(["read", "write"])),
    ] {
        let request = with(
            with(params(&client_id), "scope", scope),
            "resource",
            Value::Null,
        );
        let (_, body) = preview(&app, &session, request).await;
        assert_eq!(body["scopes"], expected);
        assert_eq!(body["resource"], RESOURCE);
    }
    let (_, body) = preview(
        &app,
        &session,
        with(
            params(&client_id),
            "resource",
            json!("https://SITEMAP.test/api/mcp/"),
        ),
    )
    .await;
    assert_eq!(body["kind"], "consent");
}

/// The consent wording must cover every power the grant gets, and on a deployment with
/// printers on that includes printing: the preview itself says so (`printers: true`), so the
/// page can never render a consent screen without knowing — no separate config call to lose.
#[tokio::test]
async fn preview_says_when_the_grant_also_covers_printers() {
    let app = super::printers::printer_app_with(true).await;
    let (session, _) = register(&app, "preview-printers@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;

    let (status, body) = preview(&app, &session, params(&client_id)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["kind"], "consent");
    assert_eq!(body["printers"], true);
}

#[tokio::test]
async fn a_loopback_redirect_matches_on_any_port_but_others_do_not() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "loopback@example.com", PW).await;
    let client_id = new_client(&app, "http://localhost/callback").await;

    let request = with(
        params(&client_id),
        "redirect_uri",
        json!("http://localhost:51234/callback"),
    );
    let (status, body) = preview(&app, &session, request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["client"]["redirect_host"], "localhost:51234");
    assert_eq!(body["client"]["loopback"], true);

    // The code goes to the port actually presented, and must be redeemed with that exact
    // redirect_uri string.
    let (_, body) = decide(&app, &session, with(request, "decision", json!("approve"))).await;
    let to = body["redirect_to"].as_str().unwrap();
    assert!(
        to.starts_with("http://localhost:51234/callback?code="),
        "{to}"
    );
    let code = param(to, "code").unwrap();
    let (status, _, body) = send(
        &app,
        form_post(
            "/api/oauth/token",
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code", &code),
                ("redirect_uri", "http://localhost:51234/callback"),
                ("code_verifier", VERIFIER),
            ]),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // A different path on loopback, or a port on a non-loopback registration, is refused.
    let (status, _) = preview(
        &app,
        &session,
        with(
            params(&client_id),
            "redirect_uri",
            json!("http://localhost:51234/other"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let https_client = new_client(&app, "https://app.example/cb").await;
    let (status, _) = preview(
        &app,
        &session,
        with(
            params(&https_client),
            "redirect_uri",
            json!("https://app.example:8443/cb"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// ---------- consent: approve / deny ----------

#[tokio::test]
async fn consent_requires_a_session_and_refuses_api_keys() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "consent-auth@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &session,
            json!({ "name": "rw", "scope": "read_write" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let key = body["key"].as_str().unwrap().to_string();
    let approve_body = with(params(&client_id), "decision", json!("approve"));

    for (path, payload) in [
        ("/api/oauth/authorize/preview", params(&client_id)),
        ("/api/oauth/authorize", approve_body.clone()),
    ] {
        let (status, _, _) = send(&app, json_post(path, payload.clone())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path} anonymous");
        let (status, _, body) = send(&app, json_with_bearer("POST", path, &key, payload)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path} api key: {body:?}");
        assert!(body.get("redirect_to").is_none());
    }
    for (method, path) in [
        ("GET", "/api/auth/oauth-grants"),
        ("DELETE", "/api/auth/oauth-grants/1"),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header(AUTHORIZATION, format!("Bearer {key}"))
            .body(Body::empty())
            .unwrap();
        let (status, _, _) = send(&app, req).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
}

#[tokio::test]
async fn deny_redirects_with_access_denied_and_mints_nothing() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "deny@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;
    let (status, body) = decide(
        &app,
        &session,
        with(params(&client_id), "decision", json!("deny")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let to = body["redirect_to"].as_str().unwrap();
    assert_eq!(param(to, "error").as_deref(), Some("access_denied"));
    assert_eq!(param(to, "state").as_deref(), Some("st4te"));
    assert_eq!(param(to, "iss").as_deref(), Some(ISSUER));
    assert!(param(to, "code").is_none());

    // An unknown decision is a schema error, not an approval.
    let (status, _) = decide(
        &app,
        &session,
        with(params(&client_id), "decision", json!("maybe")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn granted_scope_may_downgrade_but_never_exceed_the_request() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "downgrade@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;

    // A read-only request can't be approved as read write.
    let read_only = with(params(&client_id), "scope", json!("read"));
    let (status, body) = decide(
        &app,
        &session,
        with(
            with(read_only, "decision", json!("approve")),
            "granted_scope",
            json!("read write"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert!(body.get("redirect_to").is_none());

    // A read write request downgraded to read issues a read-only token.
    let code = approve(
        &app,
        &session,
        with(params(&client_id), "granted_scope", json!("read")),
    )
    .await;
    let (status, _, tokens) = exchange(&app, &client_id, &code).await;
    assert_eq!(status, StatusCode::OK, "{tokens:?}");
    assert_eq!(tokens["scope"], "read");
    let resolved = oauth::resolve_access_token(
        &app.state.db,
        &access_of(&tokens),
        oauth::OAuthAudience::Mcp,
    )
    .await
    .expect("resolve");
    assert_eq!(resolved.scope, crate::auth::api_key::ApiKeyScope::Read);
}

// ---------- token endpoint ----------

#[tokio::test]
async fn the_full_flow_issues_a_bearer_pair_with_no_store() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "happy@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;
    let code = approve(&app, &session, params(&client_id)).await;

    let (status, headers, body) = exchange(&app, &client_id, &code).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(headers.get("pragma").unwrap(), "no-cache");
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["expires_in"], 3600);
    assert_eq!(body["scope"], "read write");
    assert!(access_of(&body).starts_with("tcgo_"));
    assert!(refresh_of(&body).starts_with("tcgr_"));

    let resolved =
        oauth::resolve_access_token(&app.state.db, &access_of(&body), oauth::OAuthAudience::Mcp)
            .await
            .expect("resolve");
    assert_eq!(resolved.user.email, "happy@example.com");
    assert_eq!(resolved.scope, crate::auth::api_key::ApiKeyScope::ReadWrite);
}

#[tokio::test]
async fn every_bad_exchange_is_a_generic_invalid_grant() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "badexchange@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;
    let other_client = new_client(&app, REDIRECT).await;
    let code = approve(&app, &session, params(&client_id)).await;

    let base = [
        ("grant_type", "authorization_code"),
        ("client_id", client_id.as_str()),
        ("code", code.as_str()),
        ("redirect_uri", REDIRECT),
        ("code_verifier", VERIFIER),
    ];
    let wrong_verifier = "x".repeat(43);
    let variants: Vec<(&str, &str)> = vec![
        ("code_verifier", wrong_verifier.as_str()),
        ("code_verifier", "too-short"),
        ("redirect_uri", "https://claude.ai/api/mcp/auth_callback/"),
        ("client_id", other_client.as_str()),
        ("code", "not-a-code"),
    ];
    for (key, value) in variants {
        let pairs: Vec<(&str, &str)> = base
            .iter()
            .map(|&(k, v)| if k == key { (k, value) } else { (k, v) })
            .collect();
        let (status, headers, body) =
            send(&app, form_post("/api/oauth/token", &form(&pairs))).await;
        assert_oauth_error(status, &body, "invalid_grant");
        assert_eq!(cache_control(&headers), Some("no-store"), "{key}");
    }
    // None of those burned the code: the real request still redeems it.
    let (status, _, body) = exchange(&app, &client_id, &code).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // An unknown client is invalid_client.
    let (status, _, body) = exchange(&app, "tcgc_nobody", &code).await;
    assert_oauth_error(status, &body, "invalid_client");

    // An expired code is invalid_grant.
    let code = approve(&app, &session, params(&client_id)).await;
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, sea_query::Expr};
    crate::entities::prelude::OauthCode::update_many()
        .col_expr(
            crate::entities::oauth_code::Column::ExpiresAt,
            Expr::value(chrono::Utc::now() - chrono::Duration::seconds(1)),
        )
        .filter(
            crate::entities::oauth_code::Column::CodeHash
                .eq(crate::auth::secret::sha256_hex(&code)),
        )
        .exec(&app.state.db)
        .await
        .expect("expire code");
    let (status, _, body) = exchange(&app, &client_id, &code).await;
    assert_oauth_error(status, &body, "invalid_grant");

    // A resource other than the code's is invalid_target.
    let code = approve(&app, &session, params(&client_id)).await;
    let (status, _, body) = send(
        &app,
        form_post(
            "/api/oauth/token",
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code", &code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", VERIFIER),
                ("resource", "https://evil.example/api/mcp"),
            ]),
        ),
    )
    .await;
    assert_oauth_error(status, &body, "invalid_target");
}

#[tokio::test]
async fn replaying_a_code_revokes_the_grant_it_created() {
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "replay@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;
    let code = approve(&app, &session, params(&client_id)).await;

    let (status, _, tokens) = exchange(&app, &client_id, &code).await;
    assert_eq!(status, StatusCode::OK);
    assert!(resolves(&app, &access_of(&tokens)).await);

    let (status, _, body) = exchange(&app, &client_id, &code).await;
    assert_oauth_error(status, &body, "invalid_grant");
    assert!(
        !resolves(&app, &access_of(&tokens)).await,
        "the replay must revoke the first exchange's grant"
    );
    let (status, body) = refresh(&app, &client_id, &refresh_of(&tokens)).await;
    assert_oauth_error(status, &body, "invalid_grant");
}

#[tokio::test]
async fn refresh_rotates_and_reuse_after_the_grace_window_revokes_the_grant() {
    let app = test_app_with_mcp().await;
    let (_, client_id, first) = connected(&app, "rotate@example.com").await;

    let (status, second) = refresh(&app, &client_id, &refresh_of(&first)).await;
    assert_eq!(status, StatusCode::OK, "{second:?}");
    assert_ne!(access_of(&second), access_of(&first));
    assert_ne!(refresh_of(&second), refresh_of(&first));
    assert_eq!(second["scope"], "read write");
    assert!(resolves(&app, &access_of(&second)).await);

    // The old refresh token is dead; presented again at once it is a benign race, so the
    // grant survives…
    let (status, body) = refresh(&app, &client_id, &refresh_of(&first)).await;
    assert_oauth_error(status, &body, "invalid_grant");
    assert!(resolves(&app, &access_of(&second)).await);

    // …but once the grace window has passed it is a replay: the whole grant goes.
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, sea_query::Expr};
    crate::entities::prelude::OauthToken::update_many()
        .col_expr(
            crate::entities::oauth_token::Column::ConsumedAt,
            Expr::value(chrono::Utc::now() - chrono::Duration::seconds(60)),
        )
        .filter(
            crate::entities::oauth_token::Column::TokenHash
                .eq(crate::auth::secret::sha256_hex(&refresh_of(&first))),
        )
        .exec(&app.state.db)
        .await
        .expect("backdate");
    let (status, body) = refresh(&app, &client_id, &refresh_of(&first)).await;
    assert_oauth_error(status, &body, "invalid_grant");
    assert!(!resolves(&app, &access_of(&second)).await);
    let (status, body) = refresh(&app, &client_id, &refresh_of(&second)).await;
    assert_oauth_error(status, &body, "invalid_grant");
}

#[tokio::test]
async fn refresh_scope_may_be_restated_but_not_changed() {
    let app = test_app_with_mcp().await;
    let (_, client_id, tokens) = connected(&app, "refresh-scope@example.com").await;
    let send_refresh = |token: String, scope: &'static str| {
        let client_id = client_id.clone();
        let app = &app;
        async move {
            let (status, _, body) = send(
                app,
                form_post(
                    "/api/oauth/token",
                    &form(&[
                        ("grant_type", "refresh_token"),
                        ("client_id", &client_id),
                        ("refresh_token", &token),
                        ("scope", scope),
                    ]),
                ),
            )
            .await;
            (status, body)
        }
    };
    let (status, body) = send_refresh(refresh_of(&tokens), "read").await;
    assert_oauth_error(status, &body, "invalid_scope");
    let (status, body) = send_refresh(refresh_of(&tokens), "read admin").await;
    assert_oauth_error(status, &body, "invalid_scope");
    let (status, body) = send_refresh(refresh_of(&tokens), "offline_access").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, body) = send_refresh(refresh_of(&body), "read write offline_access").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

#[tokio::test]
async fn malformed_token_requests_answer_rfc_6749_errors() {
    let app = test_app_with_mcp().await;

    // A JSON body (wrong content type) is invalid_request in the OAuth shape.
    let (status, headers, body) = send(
        &app,
        json_post("/api/oauth/token", json!({ "grant_type": "refresh_token" })),
    )
    .await;
    assert_oauth_error(status, &body, "invalid_request");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(headers.get("pragma").unwrap(), "no-cache");

    for (payload, error) in [
        (
            "grant_type=password&username=a&password=b",
            "unsupported_grant_type",
        ),
        ("grant_type=client_credentials", "unsupported_grant_type"),
        ("client_id=tcgc_x", "invalid_request"),
        ("grant_type=refresh_token", "invalid_request"),
        (
            "grant_type=refresh_token&grant_type=refresh_token",
            "invalid_request",
        ),
        (
            "grant_type=refresh_token&client_id=tcgc_unknown&refresh_token=tcgr_x",
            "invalid_client",
        ),
    ] {
        let (status, headers, body) = send(&app, form_post("/api/oauth/token", payload)).await;
        assert_oauth_error(status, &body, error);
        assert_eq!(cache_control(&headers), Some("no-store"), "{payload}");
    }

    // A known client missing the grant's own parameters is invalid_request.
    let client_id = new_client(&app, REDIRECT).await;
    let (status, _, body) = send(
        &app,
        form_post(
            "/api/oauth/token",
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
            ]),
        ),
    )
    .await;
    assert_oauth_error(status, &body, "invalid_request");
}

// ---------- grants ----------

/// A client may register several hosts (and names itself). The connected-apps list shows
/// the host the grant's code was actually delivered to — the one the consent page showed —
/// never merely the first one registered, so a self-named "Claude" whose code went to
/// another host can't pass for the real connector afterwards.
#[tokio::test]
async fn a_grant_lists_the_host_its_code_was_delivered_to() {
    const OTHER: &str = "https://elsewhere.example/cb";
    let app = test_app_with_mcp().await;
    let (session, _) = register(&app, "two-hosts@example.com", PW).await;
    let (status, body) = register_client_with(&app, json!([REDIRECT, OTHER])).await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let client_id = body["client_id"].as_str().expect("client_id").to_string();

    let request = with(params(&client_id), "redirect_uri", json!(OTHER));
    let code = approve(&app, &session, request).await;
    let (status, _, tokens) = send(
        &app,
        form_post(
            "/api/oauth/token",
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code", &code),
                ("redirect_uri", OTHER),
                ("code_verifier", VERIFIER),
                ("resource", RESOURCE),
            ]),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tokens:?}");

    let (_, _, body) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    assert_eq!(body["data"][0]["client_name"], "Claude");
    assert_eq!(body["data"][0]["redirect_host"], "elsewhere.example");
}

#[tokio::test]
async fn grants_are_listed_and_revocable_only_by_their_owner() {
    let app = test_app_with_mcp().await;
    let (session, _, tokens) = connected(&app, "grants@example.com").await;
    let (intruder, _) = register(&app, "intruder@example.com", PW).await;

    let (status, headers, body) =
        send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    let items = body["data"].as_array().expect("data");
    assert_eq!(items.len(), 1);
    let grant = &items[0];
    assert_eq!(grant["client_name"], "Claude");
    assert_eq!(grant["redirect_host"], "claude.ai");
    assert_eq!(grant["scope"], "read write");
    assert_eq!(grant["resource_kind"], "mcp");
    assert!(grant["created_at"].is_string());
    assert!(grant.get("access_token").is_none());
    let id = grant["id"].as_i64().unwrap();

    // Another user sees nothing and can't revoke it.
    let (_, _, body) = send(&app, get_with_bearer("/api/auth/oauth-grants", &intruder)).await;
    assert_eq!(body["data"], json!([]));
    let (status, _, _) = send(
        &app,
        delete_with_bearer(&format!("/api/auth/oauth-grants/{id}"), &intruder),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(resolves(&app, &access_of(&tokens)).await);
    let (status, _, _) = send(
        &app,
        delete_with_bearer("/api/auth/oauth-grants/999999", &session),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The owner revokes it: every token dies and the list empties.
    let (status, _, _) = send(
        &app,
        delete_with_bearer(&format!("/api/auth/oauth-grants/{id}"), &session),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!resolves(&app, &access_of(&tokens)).await);
    let (_, _, body) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    assert_eq!(body["data"], json!([]));
    // Idempotent.
    let (status, _, _) = send(
        &app,
        delete_with_bearer(&format!("/api/auth/oauth-grants/{id}"), &session),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_revoked_grants_refresh_token_is_dead() {
    let app = test_app_with_mcp().await;
    let (session, client_id, tokens) = connected(&app, "revoked-refresh@example.com").await;
    let (_, _, body) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    let id = body["data"][0]["id"].as_i64().unwrap();
    send(
        &app,
        delete_with_bearer(&format!("/api/auth/oauth-grants/{id}"), &session),
    )
    .await;
    let (status, body) = refresh(&app, &client_id, &refresh_of(&tokens)).await;
    assert_oauth_error(status, &body, "invalid_grant");
}

#[tokio::test]
async fn password_reset_revokes_every_grant() {
    let app = test_app_with_mcp().await;
    let (_, client_id, tokens) = connected(&app, "reset-oauth@example.com").await;
    assert!(resolves(&app, &access_of(&tokens)).await);

    send(
        &app,
        json_post(
            "/api/auth/forgot-password",
            json!({ "email": "reset-oauth@example.com" }),
        ),
    )
    .await;
    let token = latest_email_token(&app, "reset-oauth@example.com").await;
    let (status, _, body) = send(
        &app,
        json_post(
            "/api/auth/reset-password",
            json!({ "token": token, "password": "a-brand-new-password" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");

    assert!(!resolves(&app, &access_of(&tokens)).await);
    let (status, body) = refresh(&app, &client_id, &refresh_of(&tokens)).await;
    assert_oauth_error(status, &body, "invalid_grant");
}

// ---------- audience (MCP resource) ----------

#[tokio::test]
async fn an_access_token_is_rejected_by_ordinary_rest_routes() {
    let app = test_app_with_mcp().await;
    let (session, _, tokens) = connected(&app, "audience@example.com").await;
    let access = access_of(&tokens);
    assert!(resolves(&app, &access).await, "the token itself is live");

    // The session works on the same routes the token is refused on.
    let (status, _, _) = send(&app, get_with_bearer("/api/collection/mtg", &session)).await;
    assert_eq!(status, StatusCode::OK);

    for path in [
        "/api/collection/mtg",
        "/api/wishlist/mtg",
        "/api/auth/me",
        "/api/auth/oauth-grants",
        "/api/auth/api-keys",
    ] {
        let (status, _, _) = send(&app, get_with_bearer(path, &access)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let (status, _, _) = send(
        &app,
        json_with_bearer("POST", "/api/oauth/authorize/preview", &access, json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Nor is a refresh token a bearer credential anywhere.
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/collection/mtg", &refresh_of(&tokens)),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
