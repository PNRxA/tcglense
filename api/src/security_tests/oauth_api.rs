//! HTTP-level tests for the OAuth authorization server's second protected resource — the
//! REST API itself (`{PUBLIC_SITE_URL}/api`) — and the two flags that gate it: an
//! API-audience access token is a delegated credential with API-key semantics on every REST
//! route (scope is the extractor, session-only routes refuse it), an MCP-audience token
//! stays a 401 there, refresh keeps the audience, revoking the grant kills the token, and a
//! user's session, API keys and OAuth tokens share one per-user rate-limit bucket.

use super::harness::*;
use super::oauth::{
    PW, REDIRECT, VERIFIER, access_of, approve, assert_oauth_error, delete_with_bearer, form,
    form_post, new_client, param, params, preview, refresh_of, with,
};

const API_RESOURCE: &str = "https://sitemap.test/api";
const MCP_RESOURCE: &str = "https://sitemap.test/api/mcp";
const DUMMY_CARD: &str = "/api/collection/mtg/cards/dummy-dmb-0001";

// ---------- helpers ----------

/// Exchange `code` at the token endpoint, naming `resource`.
async fn exchange_for(
    app: &TestApp,
    client_id: &str,
    code: &str,
    resource: &str,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        form_post(
            "/api/oauth/token",
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", client_id),
                ("code", code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", VERIFIER),
                ("resource", resource),
            ]),
        ),
    )
    .await;
    (status, body)
}

/// Approve a `scope` grant for `resource` as `session` and exchange it:
/// `(client_id, tokens)`.
async fn grant_for(app: &TestApp, session: &str, scope: &str, resource: &str) -> (String, Value) {
    let client_id = new_client(app, REDIRECT).await;
    let request = with(
        with(params(&client_id), "scope", json!(scope)),
        "resource",
        json!(resource),
    );
    let code = approve(app, session, request).await;
    let (status, tokens) = exchange_for(app, &client_id, &code, resource).await;
    assert_eq!(status, StatusCode::OK, "exchange: {tokens:?}");
    (client_id, tokens)
}

fn write_card(token: &str) -> Request<Body> {
    json_with_bearer(
        "PUT",
        DUMMY_CARD,
        token,
        json!({ "quantity": 1, "foil_quantity": 0 }),
    )
}

async fn status_of(app: &TestApp, request: Request<Body>) -> StatusCode {
    send(app, request).await.0
}

// ---------- flags + discovery ----------

#[tokio::test]
async fn oauth_enabled_alone_serves_the_api_resource_but_not_the_mcp_documents() {
    let app = test_app_with_oauth_flags(true, false).await;

    let (status, headers, body) = send(&app, get("/.well-known/oauth-authorization-server")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["issuer"], "https://sitemap.test");
    assert_eq!(
        body["revocation_endpoint"],
        "https://sitemap.test/api/oauth/revoke"
    );
    assert_eq!(cache_control(&headers), Some("public, max-age=3600"));

    let (status, headers, body) =
        send(&app, get("/.well-known/oauth-protected-resource/api")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "resource": API_RESOURCE,
            "authorization_servers": ["https://sitemap.test"],
            "scopes_supported": ["read", "write"],
            "bearer_methods_supported": ["header"],
            "resource_name": "TCGLense API",
        })
    );
    assert_eq!(cache_control(&headers), Some("public, max-age=3600"));

    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/api/mcp",
    ] {
        let (status, _, _) = send(&app, get(path)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }

    // The rest of the authorization server is on.
    let (session, _) = register(&app, "oauth-only@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;
    let (status, body) = preview(&app, &session, params(&client_id)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, _, _) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn mcp_enabled_alone_serves_every_document() {
    let app = test_app_with_oauth_flags(false, true).await;
    for (path, resource) in [
        ("/.well-known/oauth-protected-resource", MCP_RESOURCE),
        (
            "/.well-known/oauth-protected-resource/api/mcp",
            MCP_RESOURCE,
        ),
        ("/.well-known/oauth-protected-resource/api", API_RESOURCE),
    ] {
        let (status, _, body) = send(&app, get(path)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body["resource"], resource, "{path}");
    }
    let (status, _, _) = send(&app, get("/.well-known/oauth-authorization-server")).await;
    assert_eq!(status, StatusCode::OK);
}

// ---------- the requested resource ----------

#[tokio::test]
async fn the_resource_picks_the_audience_and_defaults_by_flag() {
    // OAuth only: no resource → the API; the MCP resource is not a target.
    let app = test_app_with_oauth_flags(true, false).await;
    let (session, _) = register(&app, "aud-oauth@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;
    for requested in [
        Value::Null,
        json!(API_RESOURCE),
        json!("https://SITEMAP.test/api/"),
    ] {
        let (status, body) = preview(
            &app,
            &session,
            with(params(&client_id), "resource", requested.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{requested}: {body:?}");
        assert_eq!(body["kind"], "consent", "{requested}");
        assert_eq!(body["resource"], API_RESOURCE, "{requested}");
        assert_eq!(body["resource_kind"], "api", "{requested}");
    }
    for bad in [
        MCP_RESOURCE,
        "https://sitemap.test/",
        "https://sitemap.test/api/collection",
        "https://evil.example/api",
    ] {
        let (_, body) = preview(
            &app,
            &session,
            with(params(&client_id), "resource", json!(bad)),
        )
        .await;
        assert_eq!(body["kind"], "redirect", "{bad}: {body:?}");
        assert_eq!(body["error"], "invalid_target", "{bad}: {body:?}");
        assert_eq!(body["error_description"], "unknown resource", "{bad}");
        let to = body["redirect_to"].as_str().unwrap();
        assert_eq!(
            param(to, "error").as_deref(),
            Some("invalid_target"),
            "{bad}"
        );
    }

    // MCP on: no resource → the MCP endpoint; either resource may be named.
    let app = test_app_with_oauth_flags(false, true).await;
    let (session, _) = register(&app, "aud-mcp@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;
    for (requested, kind, resource) in [
        (Value::Null, "mcp", MCP_RESOURCE),
        (json!(MCP_RESOURCE), "mcp", MCP_RESOURCE),
        (json!(API_RESOURCE), "api", API_RESOURCE),
    ] {
        let (_, body) = preview(
            &app,
            &session,
            with(params(&client_id), "resource", requested.clone()),
        )
        .await;
        assert_eq!(body["resource_kind"], kind, "{requested}: {body:?}");
        assert_eq!(body["resource"], resource, "{requested}");
    }
    let (_, body) = preview(
        &app,
        &session,
        with(
            params(&client_id),
            "resource",
            json!("https://sitemap.test/api/x"),
        ),
    )
    .await;
    let to = body["redirect_to"].as_str().expect("redirect");
    assert_eq!(param(to, "error").as_deref(), Some("invalid_target"));
}

// ---------- REST acceptance ----------

#[tokio::test]
async fn an_api_token_reads_and_writes_per_its_grant_scope() {
    let app = test_app_with_oauth_flags(true, false).await;
    crate::catalog::seed_all(&app.state.db).await;
    let (session, _) = register(&app, "api-scope@example.com", PW).await;
    let (_, read) = grant_for(&app, &session, "read", API_RESOURCE).await;
    let (_, rw) = grant_for(&app, &session, "read write", API_RESOURCE).await;
    let read = access_of(&read);
    let rw = access_of(&rw);

    for token in [&read, &rw] {
        for path in ["/api/collection/mtg", "/api/wishlist/mtg", "/api/auth/me"] {
            let (status, _, body) = send(&app, get_with_bearer(path, token)).await;
            assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
        }
    }

    // A `read` grant is authenticated but not permitted to write (403, naming the fix)...
    let (status, _, body) = send(&app, write_card(&read)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    assert!(
        body["error"].as_str().unwrap().contains("re-authorise"),
        "{body:?}"
    );
    assert_eq!(body["code"], "read_only_credential", "{body:?}");
    // ...while a `read write` grant writes, and the write is the user's own.
    let (status, _, body) = send(&app, write_card(&rw)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (_, _, body) = send(&app, get_with_bearer(DUMMY_CARD, &session)).await;
    assert_eq!(body["quantity"], 1, "{body:?}");

    // Using the token stamps the grant's last-used time.
    let (_, _, body) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    let grants = body["data"].as_array().expect("grants");
    assert_eq!(grants.len(), 2);
    assert!(grants.iter().all(|g| g["resource_kind"] == "api"));
    assert!(grants.iter().all(|g| g["last_used_at"].is_string()));
}

#[tokio::test]
async fn an_api_token_is_refused_by_every_session_only_route() {
    let app = test_app_with_oauth_flags(true, false).await;
    let (session, _) = register(&app, "api-session-only@example.com", PW).await;
    let (client_id, tokens) = grant_for(&app, &session, "read write", API_RESOURCE).await;
    let token = access_of(&tokens);
    let (_, _, body) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    let grant_id = body["data"][0]["id"].as_i64().expect("grant id");

    let approve_body = with(params(&client_id), "decision", json!("approve"));
    let requests = vec![
        get_with_bearer("/api/auth/api-keys", &token),
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &token,
            json!({ "name": "minted", "scope": "read_write" }),
        ),
        json_with_bearer(
            "POST",
            "/api/oauth/authorize/preview",
            &token,
            params(&client_id),
        ),
        json_with_bearer("POST", "/api/oauth/authorize", &token, approve_body),
        get_with_bearer("/api/auth/oauth-grants", &token),
        delete_with_bearer(&format!("/api/auth/oauth-grants/{grant_id}"), &token),
        get_with_bearer("/api/alerts", &token),
        // The channel settings, big-move subscription included, stay session-only too.
        get_with_bearer("/api/alerts/channels", &token),
        json_with_bearer(
            "PUT",
            "/api/alerts/channels",
            &token,
            json!({ "collection_move_enabled": true, "collection_move_percent": 10 }),
        ),
    ];
    for request in requests {
        let label = format!("{} {}", request.method(), request.uri());
        let (status, _, body) = send(&app, request).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{label}: {body:?}");
        assert_eq!(body["code"], "session_required", "{label}: {body:?}");
        assert!(body.get("redirect_to").is_none(), "{label}");
    }

    // Nothing was minted or revoked by those attempts.
    let (_, _, body) = send(&app, get_with_bearer("/api/auth/api-keys", &session)).await;
    assert_eq!(body["data"], json!([]), "{body:?}");
    let (status, _, _) = send(&app, get_with_bearer("/api/collection/mtg", &token)).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn each_audience_is_refused_at_the_other_and_refresh_keeps_it() {
    let app = test_app_with_oauth_flags(true, true).await;
    let (session, _) = register(&app, "two-audiences@example.com", PW).await;
    let (_, mcp) = grant_for(&app, &session, "read write", MCP_RESOURCE).await;
    let (api_client, api) = grant_for(&app, &session, "read write", API_RESOURCE).await;

    // The MCP token is a 401 on REST (as before); the API token is accepted.
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/collection/mtg", &access_of(&mcp)),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/collection/mtg", &access_of(&api)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // At the resolver the MCP endpoint will use, the API token is refused.
    for (tokens, audience, ok) in [
        (&api, crate::oauth::OAuthAudience::Mcp, false),
        (&mcp, crate::oauth::OAuthAudience::Mcp, true),
    ] {
        let resolved =
            crate::oauth::resolve_access_token(&app.state.db, &access_of(tokens), audience).await;
        assert_eq!(resolved.is_ok(), ok);
    }

    // A refresh restating the API resource works and the new token is still an API token;
    // naming the MCP resource is `invalid_target`.
    let refresh = |resource: &'static str, token: String| {
        let client = api_client.clone();
        let app = &app;
        async move {
            let mut pairs = vec![
                ("grant_type", "refresh_token".to_string()),
                ("client_id", client),
                ("refresh_token", token),
            ];
            if !resource.is_empty() {
                pairs.push(("resource", resource.to_string()));
            }
            let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let (status, _, body) = send(app, form_post("/api/oauth/token", &form(&pairs))).await;
            (status, body)
        }
    };
    let (status, body) = refresh(MCP_RESOURCE, refresh_of(&api)).await;
    assert_oauth_error(status, &body, "invalid_target");
    let (status, rotated) = refresh(API_RESOURCE, refresh_of(&api)).await;
    assert_eq!(status, StatusCode::OK, "{rotated:?}");
    let (status, rotated) = refresh("", refresh_of(&rotated)).await;
    assert_eq!(status, StatusCode::OK, "{rotated:?}");
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/collection/mtg", &access_of(&rotated)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        crate::oauth::resolve_access_token(
            &app.state.db,
            &access_of(&rotated),
            crate::oauth::OAuthAudience::Mcp
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn revoking_the_grant_from_the_list_kills_the_token_on_rest() {
    let app = test_app_with_oauth_flags(true, false).await;
    let (session, _) = register(&app, "api-revoke-list@example.com", PW).await;
    let (_, tokens) = grant_for(&app, &session, "read", API_RESOURCE).await;
    let token = access_of(&tokens);
    assert_eq!(
        status_of(&app, get_with_bearer("/api/collection/mtg", &token)).await,
        StatusCode::OK
    );
    let (_, _, body) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    let id = body["data"][0]["id"].as_i64().expect("grant id");
    assert_eq!(
        status_of(
            &app,
            delete_with_bearer(&format!("/api/auth/oauth-grants/{id}"), &session)
        )
        .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        status_of(&app, get_with_bearer("/api/collection/mtg", &token)).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn an_api_token_cannot_take_a_play_seat() {
    let app = test_app_with_oauth_flags(true, false).await;
    let (session, _) = register(&app, "api-play@example.com", PW).await;
    let (_, tokens) = grant_for(&app, &session, "read write", API_RESOURCE).await;
    let token = access_of(&tokens);
    // The host's lobby (`SessionUser`) and a guest-facing read (`MaybeUser`, which answers
    // 403 before it even looks the room up): neither takes a delegated credential.
    for path in [
        "/api/tools/mtg/play/rooms",
        "/api/tools/mtg/play/rooms/ABCDEF",
    ] {
        let (status, _, body) = send(&app, get_with_bearer(path, &token)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body:?}");
    }
}

// ---------- per-user rate limiting ----------

#[tokio::test]
async fn a_session_an_api_key_and_an_oauth_token_share_one_per_user_bucket() {
    let app = test_app_with_oauth_flags(true, false).await;
    let (session, _) = register(&app, "rl-oauth@example.com", PW).await;
    let (_, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &session,
            json!({ "name": "rl", "scope": "read" }),
        ),
    )
    .await;
    let key = body["key"].as_str().expect("key").to_string();
    let (_, tokens) = grant_for(&app, &session, "read", API_RESOURCE).await;
    let token = access_of(&tokens);

    // The analytics class allows a burst of 30 per user and refills one cell every 2 s.
    // Rotate the three credentials: with a bucket each they would get 90 requests before a
    // 429, so a first 429 soon after 30 proves they share one. Keep rotating until every
    // credential has seen a 429 (a refilled cell may let the odd request through between
    // them), bounding when the first lands instead of pinning it to request 31.
    const PATH: &str = "/api/collection/mtg/value-history";
    let credentials = [&session, &key, &token];
    let (mut sent, mut first_429, mut limited) = (0usize, None, [false; 3]);
    while !limited.iter().all(|seen| *seen) {
        let which = sent % credentials.len();
        let (status, headers, body) = send(&app, get_with_bearer(PATH, credentials[which])).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            assert!(headers.get("retry-after").is_some());
            first_429.get_or_insert(sent);
            limited[which] = true;
        } else {
            assert_eq!(status, StatusCode::OK, "request {sent}: {body:?}");
        }
        sent += 1;
        assert!(sent < 60, "the three credentials do not share a bucket");
    }
    let first_429 = first_429.expect("limited");
    assert!(first_429 >= 30, "limited after only {first_429} requests");
    assert!(
        first_429 < 45,
        "the three credentials do not share a bucket"
    );

    // An MCP-shaped or unknown `tcgo_` token keys on no one: a 401, never a 429.
    let (status, _, _) = send(
        &app,
        get_with_bearer(PATH, &format!("tcgo_{}", "0".repeat(64))),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn public_config_advertises_mcp_only_when_mcp_is_enabled() {
    // The SPA's "Connected apps" card shows the MCP URL off these fields alone: OAuth on
    // with MCP off must answer `false` / `null`, and the shipped default (both off) too.
    // `oauth_enabled` (the card's loading state) follows `Config::oauth_enabled`.
    for (oauth_enabled, mcp_enabled) in [(false, false), (true, false), (false, true), (true, true)]
    {
        let app = test_app_with_oauth_flags(oauth_enabled, mcp_enabled).await;
        let (status, _, body) = send(&app, get("/api/config")).await;
        assert_eq!(status, StatusCode::OK);
        // `MCP_ENABLED` implies the authorization server, so either flag turns this on.
        assert_eq!(
            body["oauth_enabled"],
            oauth_enabled || mcp_enabled,
            "OAUTH_ENABLED={oauth_enabled} MCP_ENABLED={mcp_enabled}: {body}"
        );
        assert_eq!(
            body["mcp_enabled"], mcp_enabled,
            "OAUTH_ENABLED={oauth_enabled} MCP_ENABLED={mcp_enabled}: {body}"
        );
        // The canonical URL — the MCP resource metadata's `resource` — only with MCP on.
        let expected = if mcp_enabled {
            json!("https://sitemap.test/api/mcp")
        } else {
            Value::Null
        };
        assert_eq!(body["mcp_url"], expected, "{body}");
    }
}
