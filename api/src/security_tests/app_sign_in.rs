//! The packaged app's sign-in (`APP_AUTH_REDIRECT_URIS`): the CLI's browser flow with an
//! allowlisted callback, and a refresh token that lives in JSON bodies instead of the cookie.
//!
//! What must hold: off, nothing differs from before the setting existed; on, a code goes only to
//! an exact callback and comes back with it, a token that arrived in a cookie is never answered
//! in a body (nor the reverse), and a body-held session rotates and dies like any other.

use super::harness::*;
use crate::config::Config;
use sha2::{Digest, Sha256};

const CALLBACK: &str = "app.tcglense.mobile:/auth/callback";
const OTHER_CALLBACK: &str = "https://link.tcglense.test/auth/callback";
const APP_ORIGIN: &str = "capacitor://localhost";
const VERIFIER: &str = "app-pkce-verifier-0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "password123";

async fn app_with_callbacks(callbacks: &[&str]) -> TestApp {
    let mut state = test_state().await;
    state.config = std::sync::Arc::new(Config {
        app_auth_redirect_uris: callbacks.iter().map(|u| u.to_string()).collect(),
        cors_allowed_origins: vec![APP_ORIGIN.to_string()],
        ..(*state.config).clone()
    });
    test_app_over(state)
}

async fn enabled_app() -> TestApp {
    app_with_callbacks(&[CALLBACK, OTHER_CALLBACK]).await
}

/// The same database behind a server configured with other callbacks (a redeploy).
fn redeployed(app: &TestApp, callbacks: &[&str]) -> TestApp {
    let mut state = app.state.clone();
    state.config = std::sync::Arc::new(Config {
        app_auth_redirect_uris: callbacks.iter().map(|u| u.to_string()).collect(),
        ..(*state.config).clone()
    });
    test_app_over(state)
}

async fn try_authorize(
    app: &TestApp,
    access: &str,
    redirect_uri: Value,
) -> (StatusCode, HeaderMap, Value) {
    let challenge = hex::encode(Sha256::digest(VERIFIER.as_bytes()));
    send(
        app,
        json_with_bearer(
            "POST",
            "/api/auth/cli/authorize",
            access,
            json!({ "code_challenge": challenge, "redirect_uri": redirect_uri }),
        ),
    )
    .await
}

async fn authorize(app: &TestApp, access: &str, redirect_uri: Value) -> String {
    let (status, _, body) = try_authorize(app, access, redirect_uri).await;
    assert_eq!(status, StatusCode::CREATED, "authorize: {body:?}");
    body["code"].as_str().expect("code").to_string()
}

/// A request as the app's webview makes it: its own origin, a JSON body, no cookie.
fn from_app(uri: &str, body: Value) -> Request<Body> {
    let mut request = json_post(uri, body);
    request
        .headers_mut()
        .insert(ORIGIN, APP_ORIGIN.parse().unwrap());
    request
}

async fn exchange(app: &TestApp, body: Value) -> (StatusCode, HeaderMap, Value) {
    send(app, from_app("/api/auth/cli/token", body)).await
}

async fn refresh(app: &TestApp, token: &str) -> (StatusCode, HeaderMap, Value) {
    send(
        app,
        from_app("/api/auth/refresh", json!({ "refresh_token": token })),
    )
    .await
}

/// Sign the app in; returns its `(access, refresh)` tokens.
async fn app_session(app: &TestApp, access: &str) -> (String, String) {
    let code = authorize(app, access, json!(CALLBACK)).await;
    let (status, headers, body) = exchange(
        app,
        json!({ "code": code, "code_verifier": VERIFIER, "redirect_uri": CALLBACK }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "exchange: {body:?}");
    assert_body_mode(&headers);
    session_tokens(&body)
}

fn session_tokens(body: &Value) -> (String, String) {
    let field = |name: &str| body[name].as_str().expect(name).to_string();
    (field("access_token"), field("refresh_token"))
}

/// What every body-mode answer carries: no cookie either way, never cached.
fn assert_body_mode(headers: &HeaderMap) {
    assert!(headers.get(SET_COOKIE).is_none(), "{headers:?}");
    assert_eq!(cache_control(headers), Some("no-store"));
}

/// A POST with both a refresh cookie and a JSON body.
fn with_cookie(uri: &str, cookie: &str, body: Value) -> Request<Body> {
    let mut request = json_post(uri, body);
    request.headers_mut().insert(
        COOKIE,
        format!("tcglense_refresh={cookie}").parse().unwrap(),
    );
    request
}

fn keys(body: &Value) -> Vec<&str> {
    body.as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect()
}

// ---------- The setting off ----------

#[tokio::test]
async fn off_no_callback_can_be_authorized() {
    let app = test_app().await;
    let (access, _) = register(&app, "off@example.com", PASSWORD).await;
    for uri in [CALLBACK, "http://127.0.0.1:4000/callback", ""] {
        let (status, _, body) = try_authorize(&app, &access, json!(uri)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri:?}");
        assert!(body.get("code").is_none());
    }
    // `null` is absence: the CLI's request.
    authorize(&app, &access, Value::Null).await;

    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["app_auth_redirect_uris"], json!([]));
}

#[tokio::test]
async fn off_a_body_token_is_ignored() {
    let app = test_app().await;
    let (_, token) = register(&app, "off-body@example.com", PASSWORD).await;

    let (status, headers, body) = refresh(&app, &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        body,
        json!({ "error": "missing refresh token", "code": "refresh_missing" })
    );
    assert!(refresh_token_from(&headers).is_none());

    let (status, _, _) = send(
        &app,
        json_post("/api/auth/logout", json!({ "refresh_token": token })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Neither call touched the session, and the cookie beside a body is the one that counts.
    let (status, headers, body) = send(
        &app,
        with_cookie(
            "/api/auth/refresh",
            &token,
            json!({ "refresh_token": "ignored" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(refresh_token_from(&headers).is_some());
    assert_eq!(keys(&body), ["access_token", "user"]);
}

/// The CLI's exchange and the SPA's refresh, with the setting off and on: same cookie, same body.
#[tokio::test]
async fn the_cli_and_the_website_are_unchanged_either_way() {
    for app in [test_app().await, enabled_app().await] {
        let (access, _) = register(&app, "cli@example.com", PASSWORD).await;
        let code = authorize(&app, &access, Value::Null).await;
        let (status, headers, body) = send(
            &app,
            json_post(
                "/api/auth/cli/token",
                json!({ "code": code, "code_verifier": VERIFIER }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(keys(&body), ["access_token", "user"]);
        let mut cookie = refresh_token_from(&headers).expect("the CLI reads its cookie");

        // No body at all; then an empty one labelled JSON, which is what the SPA really sends;
        // then bodies that name no token.
        for (content_type, payload) in [
            (None, ""),
            (Some("application/json"), ""),
            (Some("application/json"), "{}"),
            (Some("application/json"), "{\"refresh_token\":null}"),
            (Some("application/json"), "not json"),
            (Some("application/json"), "[]"),
            (Some("text/plain"), "{\"refresh_token\":\"x\"}"),
        ] {
            let mut request = post_with_cookie("/api/auth/refresh", &cookie);
            if let Some(value) = content_type {
                request
                    .headers_mut()
                    .insert(CONTENT_TYPE, value.parse().unwrap());
            }
            *request.body_mut() = Body::from(payload);
            let (status, headers, body) = send(&app, request).await;
            assert_eq!(status, StatusCode::OK, "{content_type:?} {payload:?}");
            assert_eq!(keys(&body), ["access_token", "user"], "{payload:?}");
            cookie = refresh_token_from(&headers).expect("rotated cookie");
            assert!(!body.to_string().contains(&cookie));
        }

        let mut request = post_with_cookie("/api/auth/logout", &cookie);
        request
            .headers_mut()
            .insert(CONTENT_TYPE, "application/json".parse().unwrap());
        let (status, headers, _) = send(&app, request).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(refresh_cookie_cleared(&headers));
        let (status, headers, _) = send(&app, post_with_cookie("/api/auth/refresh", &cookie)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(refresh_cookie_cleared(&headers));
    }
}

// ---------- The app's session ----------

#[tokio::test]
async fn the_full_flow_never_touches_a_cookie() {
    let app = enabled_app().await;
    let (access, _) = register(&app, "flow@example.com", PASSWORD).await;

    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(
        config["app_auth_redirect_uris"],
        json!([CALLBACK, OTHER_CALLBACK])
    );

    let code = authorize(&app, &access, json!(CALLBACK)).await;
    let (status, headers, body) = exchange(
        &app,
        json!({ "code": code, "code_verifier": VERIFIER, "redirect_uri": CALLBACK }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_body_mode(&headers);
    // Readable by the app's origin, without credentials.
    assert_eq!(headers[ACCESS_CONTROL_ALLOW_ORIGIN], APP_ORIGIN);
    assert!(headers.get(ACCESS_CONTROL_ALLOW_CREDENTIALS).is_none());
    assert_eq!(keys(&body), ["access_token", "refresh_token", "user"]);
    assert_eq!(body["user"]["email"], "flow@example.com");
    let (app_access, t1) = session_tokens(&body);

    // A full session: it reaches a session-only route, which an OAuth token can't.
    let (status, _, _) = send(&app, get_with_bearer("/api/auth/api-keys", &app_access)).await;
    assert_eq!(status, StatusCode::OK);

    let (status, headers, body) = refresh(&app, &t1).await;
    assert_eq!(status, StatusCode::OK);
    assert_body_mode(&headers);
    assert_eq!(headers[ACCESS_CONTROL_ALLOW_ORIGIN], APP_ORIGIN);
    assert!(headers.get(ACCESS_CONTROL_ALLOW_CREDENTIALS).is_none());
    assert_eq!(keys(&body), ["access_token", "refresh_token", "user"]);
    let (_, t2) = session_tokens(&body);
    assert_ne!(t1, t2);

    let (status, headers, _) = send(
        &app,
        from_app("/api/auth/logout", json!({ "refresh_token": t2 })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_body_mode(&headers);
    assert_eq!(headers[ACCESS_CONTROL_ALLOW_ORIGIN], APP_ORIGIN);
    let (status, headers, _) = refresh(&app, &t2).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_body_mode(&headers);
}

/// The webview preflights each of these calls (JSON content type), so all three must pass.
#[tokio::test]
async fn the_apps_preflights_are_answered_without_credentials() {
    let app = enabled_app().await;
    for uri in [
        "/api/auth/cli/token",
        "/api/auth/refresh",
        "/api/auth/logout",
    ] {
        let (status, headers, _) = send(
            &app,
            Request::builder()
                .method("OPTIONS")
                .uri(uri)
                .header(ORIGIN, APP_ORIGIN)
                .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
                .header("access-control-request-headers", "content-type")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert_eq!(headers[ACCESS_CONTROL_ALLOW_ORIGIN], APP_ORIGIN, "{uri}");
        assert!(headers.get(ACCESS_CONTROL_ALLOW_CREDENTIALS).is_none());
    }
}

/// The cookie path's rules (`security_tests::refresh`), through the body.
#[tokio::test]
async fn body_rotation_is_single_use_and_reuse_burns_the_family() {
    let app = enabled_app().await;
    let (access, browser) = register(&app, "reuse@example.com", PASSWORD).await;
    let (_, t1) = app_session(&app, &access).await;
    let (_, _, body) = refresh(&app, &t1).await;
    let (_, t2) = session_tokens(&body);

    // The successor is live: a double submit, answered 401 but burning nothing.
    let (status, headers, body) = refresh(&app, &t1).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        body,
        json!({ "error": "refresh token superseded", "code": "refresh_superseded" })
    );
    assert_body_mode(&headers);
    let (status, _, body) = refresh(&app, &t2).await;
    assert_eq!(status, StatusCode::OK);
    let (_, t3) = session_tokens(&body);

    // The successor is spent: theft. The family dies, the browser's own session doesn't.
    let (status, headers, body) = refresh(&app, &t1).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        body,
        json!({ "error": "invalid refresh token", "code": "refresh_invalid" })
    );
    assert_body_mode(&headers);
    let (status, _, _) = refresh(&app, &t3).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = send(&app, post_with_cookie("/api/auth/refresh", &browser)).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_body_token_wins_over_a_cookie_and_neither_becomes_the_other() {
    let app = enabled_app().await;
    let (access, cookie) = register(&app, "both@example.com", PASSWORD).await;
    let (_, in_body) = app_session(&app, &access).await;

    let (status, headers, body) = send(
        &app,
        with_cookie(
            "/api/auth/refresh",
            &cookie,
            json!({ "refresh_token": in_body }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_body_mode(&headers);
    let (_, in_body) = session_tokens(&body);

    // An unusable body token fails there: the cookie beside it is neither spent nor cleared.
    for bad in [json!("nonsense"), json!(""), json!(5), json!({})] {
        let (status, headers, body) = send(
            &app,
            with_cookie(
                "/api/auth/refresh",
                &cookie,
                json!({ "refresh_token": bad }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            body,
            json!({ "error": "invalid refresh token", "code": "refresh_invalid" })
        );
        assert_body_mode(&headers);
    }

    let (status, headers, _) = send(
        &app,
        with_cookie(
            "/api/auth/logout",
            &cookie,
            json!({ "refresh_token": in_body }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_body_mode(&headers);
    let (status, _, _) = refresh(&app, &in_body).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The cookie's session outlived all of it, and is answered with a cookie alone.
    let (status, headers, body) = send(&app, post_with_cookie("/api/auth/refresh", &cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(refresh_token_from(&headers).is_some());
    assert_eq!(keys(&body), ["access_token", "user"]);
}

// ---------- The code ----------

#[tokio::test]
async fn only_an_exact_callback_can_be_authorized() {
    let app = enabled_app().await;
    let (access, _) = register(&app, "exact@example.com", PASSWORD).await;
    for near_miss in [
        "app.tcglense.mobile:/auth/callback/",
        "app.tcglense.mobile:/auth/Callback",
        "APP.tcglense.mobile:/auth/callback",
        "app.tcglense.mobile:/auth/callback?x=1",
        "app.tcglense.mobile:/auth/callback#x",
        "app.tcglense.mobile:/auth",
        "app.tcglense.mobile://auth/callback",
        " app.tcglense.mobile:/auth/callback",
        "app.tcglense.mobile:/auth/callback,https://link.tcglense.test/auth/callback",
        "app.tcglense.mobile.evil:/auth/callback",
        "http://link.tcglense.test/auth/callback",
        "https://link.tcglense.test/auth/callback/../x",
        "https://evil.example/auth/callback",
        "http://127.0.0.1:4000/callback",
        "javascript:alert(1)",
        "",
    ] {
        let (status, _, body) = try_authorize(&app, &access, json!(near_miss)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{near_miss:?}");
        assert!(body.get("code").is_none());
    }
    authorize(&app, &access, json!(OTHER_CALLBACK)).await;

    // Session-only, like the CLI's.
    let (_, _, key) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &access,
            json!({ "name": "k", "scope": "read_write" }),
        ),
    )
    .await;
    let (status, _, _) =
        try_authorize(&app, key["key"].as_str().expect("key"), json!(CALLBACK)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_exchange_must_repeat_the_callback_or_lose_the_code() {
    let app = enabled_app().await;
    let (access, _) = register(&app, "binding@example.com", PASSWORD).await;
    // A code for the app presented without it (or with another), and a CLI code presented as
    // the app's, which would otherwise be a way to choose where the refresh token goes.
    for (bound, presented) in [
        (json!(CALLBACK), Value::Null),
        (json!(CALLBACK), json!("")),
        (json!(CALLBACK), json!(OTHER_CALLBACK)),
        (
            json!(CALLBACK),
            json!("app.tcglense.mobile:/auth/callback/"),
        ),
        (Value::Null, json!(CALLBACK)),
    ] {
        let code = authorize(&app, &access, bound.clone()).await;
        let mismatched =
            json!({ "code": code, "code_verifier": VERIFIER, "redirect_uri": presented });
        let (status, headers, body) = exchange(&app, mismatched).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{bound} {presented}");
        assert_eq!(body, json!({ "error": "invalid or expired code" }));
        assert!(headers.get(SET_COOKIE).is_none());

        let correct = json!({ "code": code, "code_verifier": VERIFIER, "redirect_uri": bound });
        let (status, _, _) = exchange(&app, correct).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "the code must be spent");
    }
}

#[tokio::test]
async fn an_app_code_needs_its_verifier_and_works_once() {
    let app = enabled_app().await;
    let (access, _) = register(&app, "pkce@example.com", PASSWORD).await;
    let code = authorize(&app, &access, json!(CALLBACK)).await;
    let with_verifier = |verifier: &str| json!({ "code": code, "code_verifier": verifier, "redirect_uri": CALLBACK });

    // Whoever intercepted the callback has the code and not the verifier: refused, and unable
    // to spoil the code for the app that has it.
    for wrong in ["", "wrong", &hex::encode(Sha256::digest(VERIFIER))] {
        let (status, _, body) = exchange(&app, with_verifier(wrong)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body, json!({ "error": "invalid or expired code" }));
    }
    let (status, _, _) = exchange(&app, with_verifier(VERIFIER)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = exchange(&app, with_verifier(VERIFIER)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// Taking a callback out of the setting stops the codes already on their way to it; turning the
/// app off stops its sessions refreshing too, without ending them.
#[tokio::test]
async fn removing_a_callback_kills_its_codes_in_flight() {
    let app = enabled_app().await;
    let (access, _) = register(&app, "delisted@example.com", PASSWORD).await;
    for left in [&[OTHER_CALLBACK][..], &[]] {
        let code = authorize(&app, &access, json!(CALLBACK)).await;
        let (status, headers, _) = exchange(
            &redeployed(&app, left),
            json!({ "code": code, "code_verifier": VERIFIER, "redirect_uri": CALLBACK }),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{left:?}");
        assert!(headers.get(SET_COOKIE).is_none());
    }

    let (_, token) = app_session(&app, &access).await;
    let (status, _, _) = refresh(&redeployed(&app, &[]), &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = refresh(&app, &token).await;
    assert_eq!(status, StatusCode::OK);
}

// ---------- Recovery ----------

#[tokio::test]
async fn a_password_reset_ends_a_body_held_session_and_a_code_in_flight() {
    let app = enabled_app().await;
    let (access, _) = register(&app, "reset-app@example.com", PASSWORD).await;
    let (app_access, token) = app_session(&app, &access).await;
    let code = authorize(&app, &access, json!(CALLBACK)).await;

    let (status, _, _) = send(
        &app,
        json_post(
            "/api/auth/forgot-password",
            json!({ "email": "reset-app@example.com" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let reset = latest_email_token(&app, "reset-app@example.com").await;
    let (status, _, _) = send(
        &app,
        json_post(
            "/api/auth/reset-password",
            json!({ "token": reset, "password": "newpassword456" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, headers, _) = refresh(&app, &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_body_mode(&headers);
    let (status, _, _) = send(&app, get_with_bearer("/api/auth/me", &app_access)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, body) = exchange(
        &app,
        json!({ "code": code, "code_verifier": VERIFIER, "redirect_uri": CALLBACK }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.get("refresh_token").is_none());
}

#[tokio::test]
async fn deleting_the_account_ends_a_body_held_session_and_a_code_in_flight() {
    let app = enabled_app().await;
    let (access, _) = register(&app, "delete-app@example.com", PASSWORD).await;
    let (app_access, token) = app_session(&app, &access).await;
    let code = authorize(&app, &access, json!(CALLBACK)).await;

    // From the app itself, as the stores require.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/account/delete",
            &app_access,
            json!({ "password": PASSWORD }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, headers, _) = refresh(&app, &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_body_mode(&headers);
    let (status, _, _) = exchange(
        &app,
        json!({ "code": code, "code_verifier": VERIFIER, "redirect_uri": CALLBACK }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
