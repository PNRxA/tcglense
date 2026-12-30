//! Life-counter devices (`LIFE_DEVICES_ENABLED`): the flag, pairing (the shared device flow,
//! kind `life_counter`), the `tcgd_` credential's confinement to the life-device game routes
//! (and every other credential's exclusion from them), the cross-kind boundaries with the
//! printer (codes, secrets, tokens, ids never cross), session-only management, the cap, and
//! the password-reset sweep. The game routes themselves are `super::life_device_games`.

use super::harness::*;
use super::printers::{
    approve as approve_printer, open_pairing as open_printer_pairing, paired_printer,
    poll_token as poll_printer_token,
};
use crate::{config::Config, state::AppState};

pub(super) const PW: &str = "password123";

/// An app with life devices **and** printers on (and optionally MCP), trusting
/// `X-Forwarded-For` so the per-IP classes can be driven.
pub(super) async fn device_app_with(mcp_enabled: bool) -> TestApp {
    let db = crate::test_support::migrated_memory_db().await;
    let config = Config {
        data_dir: std::env::temp_dir().join("tcglense-security-tests"),
        public_site_url: "https://sitemap.test".to_string(),
        trust_proxy_headers: true,
        printers_enabled: true,
        life_devices_enabled: true,
        mcp_enabled,
        ..crate::test_support::test_config()
    };
    let http = reqwest::Client::builder().build().expect("http");
    let image_http = reqwest::Client::builder().build().expect("http");
    let state = AppState::new(config, db, http, image_http, None).expect("state");
    test_app_over(state)
}

pub(super) async fn device_app() -> TestApp {
    device_app_with(false).await
}

/// `POST /pair` from its own address: `(device_secret, user_code)`.
pub(super) async fn open_pairing(app: &TestApp, ip: &str) -> (String, String) {
    let (status, _, body) = send(
        app,
        json_post_from(
            "/api/life-devices/device/pair",
            ip,
            json!({ "model": "m5dial", "firmware": "0.1.0" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    (
        body["device_secret"].as_str().expect("secret").to_string(),
        body["user_code"].as_str().expect("code").to_string(),
    )
}

pub(super) async fn poll_token(app: &TestApp, secret: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_post(
            "/api/life-devices/device/token",
            json!({ "device_secret": secret }),
        ),
    )
    .await;
    (status, body)
}

pub(super) async fn approve(
    app: &TestApp,
    session: &str,
    code: &str,
    name: &str,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/life-devices/pairing/approve",
            session,
            json!({ "code": code, "name": name }),
        ),
    )
    .await;
    (status, body)
}

/// Pair a life counter to `session`'s account end to end: `(device_id, token)`.
pub(super) async fn paired_device(app: &TestApp, session: &str, ip: &str) -> (i64, String) {
    let (secret, code) = open_pairing(app, ip).await;
    let (status, body) = approve(app, session, &code, "Kitchen table").await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let (status, body) = poll_token(app, &secret).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "approved");
    (
        body["device_id"].as_i64().expect("id"),
        body["token"].as_str().expect("token").to_string(),
    )
}

async fn api_key(app: &TestApp, session: &str) -> String {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            session,
            json!({ "name": "k", "scope": "read_write" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    body["key"].as_str().expect("key").to_string()
}

/// Reset `email`'s password through the real routes.
pub(super) async fn reset_password(app: &TestApp, email: &str) {
    let (status, _, _) = send(
        app,
        json_post("/api/auth/forgot-password", json!({ "email": email })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let reset_token = latest_email_token(app, email).await;
    let (status, _, body) = send(
        app,
        json_post(
            "/api/auth/reset-password",
            json!({ "token": reset_token, "password": "new-password-456" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");
}

/// The four game routes, as `(method, path, body)` for game 1 / seat 1.
fn game_routes() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        ("GET", "/api/life-devices/device/games", json!(null)),
        (
            "POST",
            "/api/life-devices/device/games",
            json!({ "player_count": 2 }),
        ),
        ("GET", "/api/life-devices/device/games/1", json!(null)),
        (
            "POST",
            "/api/life-devices/device/games/1/players/1/life",
            json!({ "delta": -1, "change_id": "abcdefgh-1" }),
        ),
    ]
}

async fn call(
    app: &TestApp,
    method: &str,
    path: &str,
    credential: &str,
    body: Value,
) -> StatusCode {
    let request = if method == "GET" {
        get_with_bearer(path, credential)
    } else {
        json_with_bearer(method, path, credential, body)
    };
    send(app, request).await.0
}

#[tokio::test]
async fn with_the_flag_off_nothing_exists_and_a_device_token_is_a_plain_401() {
    let app = test_app().await;
    let (session, _) = register(&app, "ld-off@example.com", PW).await;

    let (status, _, _) = send(&app, json_post("/api/life-devices/device/pair", json!({}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        &app,
        json_post(
            "/api/life-devices/device/token",
            json!({ "device_secret": "x" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for (method, path, body) in game_routes() {
        assert_eq!(
            call(&app, method, path, &session, body).await,
            StatusCode::NOT_FOUND,
            "{method} {path}"
        );
    }
    for (method, path, body) in [
        ("GET", "/api/life-devices", json!(null)),
        (
            "POST",
            "/api/life-devices/pairing/preview",
            json!({ "code": "ABCD-EFGH" }),
        ),
        (
            "POST",
            "/api/life-devices/pairing/approve",
            json!({ "code": "ABCD-EFGH", "name": "x" }),
        ),
        ("PATCH", "/api/life-devices/1", json!({ "name": "x" })),
        ("DELETE", "/api/life-devices/1", json!(null)),
    ] {
        assert_eq!(
            call(&app, method, path, &session, body).await,
            StatusCode::NOT_FOUND,
            "{method} {path}"
        );
    }
    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["life_devices_enabled"], json!(false));

    let fake = format!("tcgd_{}", "a".repeat(64));
    for path in ["/api/auth/me", "/api/tools/mtg/life/sessions"] {
        let (status, _, _) = send(&app, get_with_bearer(path, &fake)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[tokio::test]
async fn pairing_is_previewed_approved_once_and_its_token_is_delivered_exactly_once() {
    let app = device_app().await;
    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["life_devices_enabled"], json!(true));
    let (session, _) = register(&app, "ld-pair@example.com", PW).await;

    let (status, _, opened) = send(
        &app,
        json_post_from(
            "/api/life-devices/device/pair",
            "198.51.100.101",
            json!({ "model": "m5\u{202E}dial\n", "firmware": "0.1.0" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{opened:?}");
    let secret = opened["device_secret"].as_str().unwrap().to_string();
    let code = opened["user_code"].as_str().unwrap().to_string();
    assert_eq!(secret.len(), 64);
    assert_eq!(code.len(), 9);
    assert_eq!(
        opened["verification_url"],
        json!(format!(
            "https://sitemap.test/life-devices/pair?code={code}"
        ))
    );
    assert_eq!(opened["expires_in"], json!(600));
    assert_eq!(opened["interval"], json!(5));

    let (status, body) = poll_token(&app, &secret).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "status": "pending" }))
    );

    let (status, _, preview) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/life-devices/pairing/preview",
            &session,
            json!({ "code": code.to_lowercase().replace('-', " ") }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    assert_eq!(preview["model"], json!("m5dial"));

    // A bad name is a 422 and never spends the code.
    let (status, _) = approve(&app, &session, &code, &"x".repeat(41)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, device) = approve(&app, &session, &code, " Kitchen\u{202E} table ").await;
    assert_eq!(status, StatusCode::CREATED, "{device:?}");
    assert_eq!(device["name"], json!("Kitchen table"));
    assert_eq!(device["online"], json!(false));
    assert_eq!(device["last_seen_at"], json!(null));
    assert!(device.get("token_hash").is_none());
    let (status, _) = approve(&app, &session, &code, "Again").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = poll_token(&app, &secret).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "approved");
    assert_eq!(body["device_id"], device["id"]);
    assert_eq!(body["name"], json!("Kitchen table"));
    assert!(body.get("printer_id").is_none());
    let token = body["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("tcgd_"));
    assert_eq!(token.len(), 69);
    let (status, _) = poll_token(&app, &secret).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The token works and shows the device online.
    let (status, _, games) = send(
        &app,
        get_with_bearer("/api/life-devices/device/games", &token),
    )
    .await;
    let none = json!({ "games": [], "voice_print": false });
    assert_eq!((status, games), (StatusCode::OK, none));
    let (_, _, list) = send(&app, get_with_bearer("/api/life-devices", &session)).await;
    assert_eq!(list["devices"].as_array().unwrap().len(), 1);
    assert_eq!(list["devices"][0]["online"], json!(true));
    assert_eq!(list["devices"][0]["model"], json!("m5dial"));
}

#[tokio::test]
async fn codes_secrets_tokens_and_ids_never_cross_kinds() {
    let app = device_app().await;
    let (session, _) = register(&app, "ld-kinds@example.com", PW).await;

    // A printer's code on the life page (and vice versa) is the generic 404 — and stays
    // approvable on its own page.
    let (printer_secret, printer_code) = open_printer_pairing(&app, "198.51.100.110").await;
    let (life_secret, life_code) = open_pairing(&app, "198.51.100.111").await;
    for path in [
        "/api/life-devices/pairing/preview",
        "/api/life-devices/pairing/approve",
    ] {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "POST",
                path,
                &session,
                json!({ "code": printer_code, "name": "x" }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    for path in [
        "/api/printers/pairing/preview",
        "/api/printers/pairing/approve",
    ] {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "POST",
                path,
                &session,
                json!({ "code": life_code, "name": "x" }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (status, _) = approve_printer(&app, &session, &printer_code, "Desk").await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = approve(&app, &session, &life_code, "Table").await;
    assert_eq!(status, StatusCode::CREATED);

    // Each secret is a 401 on the other kind's token route (and is not spent by it).
    let (status, _) = poll_token(&app, &printer_secret).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = poll_printer_token(&app, &life_secret).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, printer) = poll_printer_token(&app, &printer_secret).await;
    assert_eq!(status, StatusCode::OK);
    let (status, life) = poll_token(&app, &life_secret).await;
    assert_eq!(status, StatusCode::OK);
    let printer_token = printer["token"].as_str().unwrap();
    let printer_id = printer["printer_id"].as_i64().unwrap();
    let life_token = life["token"].as_str().unwrap();
    let life_id = life["device_id"].as_i64().unwrap();
    assert_ne!(printer_id, life_id);

    // Tokens: each is a 401 on the other's device routes.
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/printers/device/jobs/next", life_token),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for (method, path, body) in game_routes() {
        assert_eq!(
            call(&app, method, path, printer_token, body).await,
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
    }

    // Lists and ids stay per kind.
    let (_, _, printers) = send(&app, get_with_bearer("/api/printers", &session)).await;
    assert_eq!(printers["printers"].as_array().unwrap().len(), 1);
    assert_eq!(printers["printers"][0]["id"], json!(printer_id));
    let (_, _, devices) = send(&app, get_with_bearer("/api/life-devices", &session)).await;
    assert_eq!(devices["devices"].as_array().unwrap().len(), 1);
    assert_eq!(devices["devices"][0]["id"], json!(life_id));
    for (method, path, body) in [
        ("DELETE", format!("/api/printers/{life_id}"), json!(null)),
        (
            "PATCH",
            format!("/api/printers/{life_id}"),
            json!({ "name": "x" }),
        ),
        (
            "DELETE",
            format!("/api/life-devices/{printer_id}"),
            json!(null),
        ),
        (
            "PATCH",
            format!("/api/life-devices/{printer_id}"),
            json!({ "name": "x" }),
        ),
    ] {
        assert_eq!(
            call(&app, method, &path, &session, body).await,
            StatusCode::NOT_FOUND,
            "{method} {path}"
        );
    }
}

#[tokio::test]
async fn a_device_token_is_a_plain_401_everywhere_but_its_game_routes() {
    let app = device_app_with(true).await;
    let (session, _) = register(&app, "ld-confine@example.com", PW).await;
    let (device_id, token) = paired_device(&app, &session, "198.51.100.120").await;

    for path in [
        "/api/auth/me",
        "/api/collection/mtg",
        "/api/tools/mtg/life/sessions",
        "/api/auth/api-keys",
        "/api/life-devices",
        "/api/printers",
    ] {
        let (status, _, _) = send(&app, get_with_bearer(path, &token)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    for (method, path, body) in [
        (
            "POST",
            "/api/tools/mtg/life/sessions".to_string(),
            json!({ "players": [{}] }),
        ),
        (
            "DELETE",
            format!("/api/life-devices/{device_id}"),
            json!(null),
        ),
    ] {
        assert_eq!(
            call(&app, method, &path, &token, body).await,
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
    }

    // MCP: a 401 with the challenge, like any unknown credential.
    let request = super::mcp::mcp_request(
        Some(&token),
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }),
        &[("mcp-protocol-version", super::mcp::LEGACY)],
    );
    let (status, headers, _) = send(&app, request).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(headers.get("www-authenticate").is_some());
}

#[tokio::test]
async fn the_game_routes_refuse_every_other_credential() {
    let app = device_app_with(true).await;
    let (session, _) = register(&app, "ld-creds@example.com", PW).await;
    let key = api_key(&app, &session).await;
    let (_, api_token) =
        super::mcp::token_for(&app, &session, "read write", super::mcp::API_RESOURCE).await;
    let (_, mcp_token) =
        super::mcp::token_for(&app, &session, "read write", "https://sitemap.test/api/mcp").await;
    let (_, printer_token) = paired_printer(&app, &session, "198.51.100.121").await;
    let bogus = format!("tcgd_{}", "0".repeat(64));

    for credential in [
        &session,
        &key,
        &api_token,
        &mcp_token,
        &printer_token,
        &bogus,
    ] {
        for (method, path, body) in game_routes() {
            assert_eq!(
                call(&app, method, path, credential, body).await,
                StatusCode::UNAUTHORIZED,
                "{method} {path}"
            );
        }
    }
    let (status, _, _) = send(&app, get("/api/life-devices/device/games")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_delegated_credential_never_sees_or_manages_a_device() {
    let app = device_app().await;
    let (session, _) = register(&app, "ld-keyed@example.com", PW).await;
    let key = api_key(&app, &session).await;
    let (device_id, _) = paired_device(&app, &session, "198.51.100.122").await;
    let (_, code) = open_pairing(&app, "198.51.100.123").await;

    for (method, path, body) in [
        ("GET", "/api/life-devices".to_string(), json!(null)),
        (
            "POST",
            "/api/life-devices/pairing/preview".to_string(),
            json!({ "code": code }),
        ),
        (
            "POST",
            "/api/life-devices/pairing/approve".to_string(),
            json!({ "code": code, "name": "Sneaky" }),
        ),
        (
            "PATCH",
            format!("/api/life-devices/{device_id}"),
            json!({ "name": "x" }),
        ),
        (
            "DELETE",
            format!("/api/life-devices/{device_id}"),
            json!(null),
        ),
    ] {
        let request = if method == "GET" {
            get_with_bearer(&path, &key)
        } else {
            json_with_bearer(method, &path, &key, body)
        };
        let (status, _, body) = send(&app, request).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(body["code"], "session_required", "{method} {path}");
    }
    let (status, _) = approve(&app, &session, &code, "Mine").await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn management_is_per_account_and_unpairing_kills_the_token() {
    let app = device_app().await;
    let (alice, _) = register(&app, "ld-alice@example.com", PW).await;
    let (mallory, _) = register(&app, "ld-mallory@example.com", PW).await;
    let (device_id, token) = paired_device(&app, &alice, "198.51.100.124").await;

    let (_, _, list) = send(&app, get_with_bearer("/api/life-devices", &mallory)).await;
    assert_eq!(list, json!({ "devices": [] }));
    for (method, body) in [
        ("PATCH", json!({ "name": "Mine now" })),
        ("DELETE", json!(null)),
    ] {
        let path = format!("/api/life-devices/{device_id}");
        assert_eq!(
            call(&app, method, &path, &mallory, body).await,
            StatusCode::NOT_FOUND
        );
    }
    let (status, _, renamed) = send(
        &app,
        json_with_bearer(
            "PATCH",
            &format!("/api/life-devices/{device_id}"),
            &alice,
            json!({ "name": " Den " }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["name"], json!("Den"));

    let path = format!("/api/life-devices/{device_id}");
    assert_eq!(
        call(&app, "DELETE", &path, &alice, json!(null)).await,
        StatusCode::NO_CONTENT
    );
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/life-devices/device/games", &token),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        call(&app, "DELETE", &path, &alice, json!(null)).await,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn an_account_holds_twelve_life_counters_whatever_its_printers() {
    let app = device_app().await;
    let (session, _) = register(&app, "ld-cap@example.com", PW).await;
    for i in 0..5 {
        paired_printer(&app, &session, &format!("198.51.100.{}", 130 + i)).await;
    }
    for i in 0..12 {
        let (_, code) = open_pairing(&app, &format!("198.51.101.{}", 1 + i)).await;
        let (status, body) = approve(&app, &session, &code, "Table").await;
        assert_eq!(status, StatusCode::CREATED, "{i}: {body:?}");
    }
    let (_, code) = open_pairing(&app, "198.51.101.50").await;
    let (status, body) = approve(&app, &session, &code, "One too many").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"],
        json!("you already have the maximum of 12 life counters; unpair one first")
    );
}

#[tokio::test]
async fn a_password_reset_unpairs_every_device_of_every_kind() {
    let app = device_app().await;
    let (session, _) = register(&app, "ld-reset@example.com", PW).await;
    let (_, token) = paired_device(&app, &session, "198.51.100.140").await;
    let (_, printer_token) = paired_printer(&app, &session, "198.51.100.141").await;
    let (pending_secret, code) = open_pairing(&app, "198.51.100.142").await;
    let (status, _) = approve(&app, &session, &code, "Pending").await;
    assert_eq!(status, StatusCode::CREATED);

    // A remembered change_id, so the sweep has one to drop.
    let (status, _, created) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/life-devices/device/games",
            &token,
            json!({ "player_count": 2 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let game = &created["game"];
    let path = format!(
        "/api/life-devices/device/games/{}/players/{}/life",
        game["id"], game["players"][0]["id"]
    );
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            &path,
            &token,
            json!({ "delta": -2, "change_id": "reset-change-1" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    reset_password(&app, "ld-reset@example.com").await;

    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/life-devices/device/games", &token),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/printers/device/jobs/next", &printer_token),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = poll_token(&app, &pending_secret).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (fresh, _) = login(&app, "ld-reset@example.com", "new-password-456").await;
    let (_, _, list) = send(&app, get_with_bearer("/api/life-devices", &fresh)).await;
    assert_eq!(list, json!({ "devices": [] }));
    use sea_orm::{EntityTrait, PaginatorTrait};
    let remembered = crate::entities::prelude::LifeDeviceChange::find()
        .count(&app.state.db)
        .await
        .unwrap();
    assert_eq!(remembered, 0);
    // The games are the account's, untouched.
    let (_, _, sessions) = send(
        &app,
        get_with_bearer("/api/tools/mtg/life/sessions", &fresh),
    )
    .await;
    assert_eq!(sessions["data"].as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn the_device_classes_are_limited_per_ip_with_retry_after() {
    let app = device_app().await;
    for _ in 0..10 {
        open_pairing(&app, "203.0.113.150").await;
    }
    let (status, headers, _) = send(
        &app,
        json_post_from("/api/life-devices/device/pair", "203.0.113.150", json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.get("retry-after").is_some());
    // The printer's own class is separate.
    open_printer_pairing(&app, "203.0.113.150").await;
}
