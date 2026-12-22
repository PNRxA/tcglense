//! Card displays (`CARD_DISPLAYS_ENABLED`): the flag, pairing (the shared device flow, kind
//! `card_display`), the `tcge_` credential's confinement to the frame routes (and every other
//! credential's exclusion from them), the cross-kind boundaries with the printer and the life
//! counter, session-only management, the cap, and the password-reset sweep. What a display
//! shows — send, state, raster, ack, preview — is `super::card_display_frames`.

use super::harness::*;
use super::life_devices::{open_pairing as open_life_pairing, paired_device, reset_password};
use super::printers::{open_pairing as open_printer_pairing, paired_printer};
use crate::{config::Config, state::AppState};

pub(super) const PW: &str = "password123";

/// The panel every test device describes, as a query.
pub(super) const PANEL: &str = "width=800&height=480&bits=1&rotation=90";

/// An app with every device kind on (and optionally MCP), trusting `X-Forwarded-For` so the
/// per-IP classes can be driven.
pub(super) async fn display_app_with(mcp_enabled: bool) -> TestApp {
    let db = crate::test_support::migrated_memory_db().await;
    let config = Config {
        data_dir: std::env::temp_dir().join("tcglense-security-tests"),
        public_site_url: "https://sitemap.test".to_string(),
        trust_proxy_headers: true,
        printers_enabled: true,
        life_devices_enabled: true,
        card_displays_enabled: true,
        mcp_enabled,
        ..crate::test_support::test_config()
    };
    let http = reqwest::Client::builder().build().expect("http");
    let image_http = reqwest::Client::builder().build().expect("http");
    let state = AppState::new(config, db, http, image_http, None).expect("state");
    test_app_over(state)
}

pub(super) async fn display_app() -> TestApp {
    display_app_with(false).await
}

/// Send `method path` with `credential` and answer `(status, body)`.
pub(super) async fn call(
    app: &TestApp,
    method: &str,
    path: &str,
    credential: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = if method == "GET" {
        get_with_bearer(path, credential)
    } else {
        json_with_bearer(method, path, credential, body)
    };
    let (status, _, body) = send(app, request).await;
    (status, body)
}

/// `POST /pair` from its own address: `(device_secret, user_code)`.
async fn open_pairing(app: &TestApp, ip: &str) -> (String, String) {
    let (status, _, body) = send(
        app,
        json_post_from(
            "/api/card-displays/device/pair",
            ip,
            json!({ "model": "xteink-x4-pro", "firmware": "0.1.0" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    (
        body["device_secret"].as_str().expect("secret").to_string(),
        body["user_code"].as_str().expect("code").to_string(),
    )
}

async fn poll_token(app: &TestApp, kind_base: &str, secret: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_post(
            &format!("{kind_base}/device/token"),
            json!({ "device_secret": secret }),
        ),
    )
    .await;
    (status, body)
}

async fn approve(
    app: &TestApp,
    kind_base: &str,
    session: &str,
    code: &str,
    name: &str,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("{kind_base}/pairing/approve"),
        session,
        json!({ "code": code, "name": name }),
    )
    .await
}

const DISPLAYS: &str = "/api/card-displays";
const PRINTERS: &str = "/api/printers";
const LIFE: &str = "/api/life-devices";

/// Pair a card display to `session`'s account end to end: `(device_id, token)`.
pub(super) async fn paired_display(app: &TestApp, session: &str, ip: &str) -> (i64, String) {
    let (secret, code) = open_pairing(app, ip).await;
    let (status, body) = approve(app, DISPLAYS, session, &code, "Desk display").await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let (status, body) = poll_token(app, DISPLAYS, &secret).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    (
        body["device_id"].as_i64().expect("id"),
        body["token"].as_str().expect("token").to_string(),
    )
}

pub(super) async fn api_key(app: &TestApp, session: &str) -> String {
    let (status, body) = call(
        app,
        "POST",
        "/api/auth/api-keys",
        session,
        json!({ "name": "k", "scope": "read_write" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    body["key"].as_str().expect("key").to_string()
}

/// The three frame routes.
fn frame_routes() -> Vec<(&'static str, String, Value)> {
    vec![
        (
            "GET",
            format!("{DISPLAYS}/device/state?{PANEL}"),
            json!(null),
        ),
        (
            "GET",
            format!("{DISPLAYS}/device/frames/0123456789abcdef/raster"),
            json!(null),
        ),
        (
            "POST",
            format!("{DISPLAYS}/device/frames/0123456789abcdef/ack"),
            json!({ "status": "shown" }),
        ),
    ]
}

/// Every signed-in route, for display `id`.
fn user_routes(id: i64) -> Vec<(&'static str, String, Value)> {
    vec![
        ("GET", DISPLAYS.to_string(), json!(null)),
        (
            "POST",
            format!("{DISPLAYS}/pairing/preview"),
            json!({ "code": "ABCD-EFGH" }),
        ),
        (
            "POST",
            format!("{DISPLAYS}/pairing/approve"),
            json!({ "code": "ABCD-EFGH", "name": "x" }),
        ),
        ("PATCH", format!("{DISPLAYS}/{id}"), json!({ "name": "x" })),
        (
            "PUT",
            format!("{DISPLAYS}/{id}/card"),
            json!({ "game": "mtg", "card_id": "x" }),
        ),
        ("DELETE", format!("{DISPLAYS}/{id}/card"), json!(null)),
        ("GET", format!("{DISPLAYS}/{id}/preview"), json!(null)),
        ("DELETE", format!("{DISPLAYS}/{id}"), json!(null)),
    ]
}

#[tokio::test]
async fn with_the_flag_off_nothing_exists_and_a_display_token_is_a_plain_401() {
    let app = test_app().await;
    let (session, _) = register(&app, "cd-off@example.com", PW).await;
    for path in ["pair", "token"] {
        let (status, _, _) = send(
            &app,
            json_post(
                &format!("{DISPLAYS}/device/{path}"),
                json!({ "device_secret": "x" }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    for (method, path, body) in frame_routes().into_iter().chain(user_routes(1)) {
        assert_eq!(
            call(&app, method, &path, &session, body).await.0,
            StatusCode::NOT_FOUND,
            "{method} {path}"
        );
    }
    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["card_displays_enabled"], json!(false));

    let fake = format!("tcge_{}", "a".repeat(64));
    let (status, _, _) = send(&app, get_with_bearer("/api/auth/me", &fake)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn pairing_is_previewed_approved_once_and_its_token_is_delivered_exactly_once() {
    let app = display_app().await;
    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["card_displays_enabled"], json!(true));
    let (session, _) = register(&app, "cd-pair@example.com", PW).await;

    let (status, headers, opened) = send(
        &app,
        json_post_from(
            "/api/card-displays/device/pair",
            "198.51.103.1",
            json!({ "model": "xteink-x4-pro", "firmware": "0.1.0" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{opened:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    let secret = opened["device_secret"].as_str().unwrap();
    let code = opened["user_code"].as_str().unwrap();
    assert_eq!(secret.len(), 64);
    assert_eq!(
        opened["verification_url"],
        json!(format!(
            "https://sitemap.test/card-displays/pair?code={code}"
        ))
    );
    assert_eq!(opened["expires_in"], json!(600));
    assert_eq!(opened["interval"], json!(5));
    assert_eq!(
        poll_token(&app, DISPLAYS, secret).await,
        (StatusCode::OK, json!({ "status": "pending" }))
    );

    let (status, preview) = call(
        &app,
        "POST",
        "/api/card-displays/pairing/preview",
        &session,
        json!({ "code": code.to_lowercase() }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    assert_eq!(preview["model"], "xteink-x4-pro");

    let (status, display) = approve(&app, DISPLAYS, &session, code, " Desk\u{202E} display ").await;
    assert_eq!(status, StatusCode::CREATED, "{display:?}");
    assert_eq!(display["name"], "Desk display");
    for unset in [
        "last_seen_at",
        "panel",
        "battery_percent",
        "current",
        "shown",
    ] {
        assert_eq!(display[unset], json!(null), "{unset}");
    }
    assert_eq!(display["online"], json!(false));
    let (status, _) = approve(&app, DISPLAYS, &session, code, "Again").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = poll_token(&app, DISPLAYS, secret).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "approved");
    assert_eq!(body["device_id"], display["id"]);
    assert_eq!(body["name"], "Desk display");
    let token = body["token"].as_str().unwrap();
    assert!(token.starts_with("tcge_"));
    assert_eq!(token.len(), 69);
    let (status, _) = poll_token(&app, DISPLAYS, secret).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (_, list) = call(&app, "GET", DISPLAYS, &session, json!(null)).await;
    assert_eq!(list["displays"][0], display);
    assert!(!list.to_string().contains("token"));
}

#[tokio::test]
async fn codes_secrets_tokens_and_ids_never_cross_kinds() {
    let app = display_app().await;
    let (session, _) = register(&app, "cd-kinds@example.com", PW).await;
    let (display_secret, display_code) = open_pairing(&app, "198.51.103.10").await;
    let (printer_secret, printer_code) = open_printer_pairing(&app, "198.51.103.11").await;
    let (life_secret, life_code) = open_life_pairing(&app, "198.51.103.12").await;

    let kinds = [
        (DISPLAYS, &display_secret, &display_code),
        (PRINTERS, &printer_secret, &printer_code),
        (LIFE, &life_secret, &life_code),
    ];
    for (page, ..) in kinds {
        for (own, secret, code) in kinds {
            if own == page {
                continue;
            }
            for step in ["preview", "approve"] {
                let path = format!("{page}/pairing/{step}");
                let body = json!({ "code": code, "name": "x" });
                assert_eq!(
                    call(&app, "POST", &path, &session, body).await.0,
                    StatusCode::NOT_FOUND,
                    "{own}'s code on {path}"
                );
            }
            assert_eq!(
                poll_token(&app, page, secret).await.0,
                StatusCode::UNAUTHORIZED,
                "{own}'s secret on {page}"
            );
        }
    }
    // Each still pairs on its own page afterwards.
    let mut paired = Vec::new();
    for (own, secret, code) in kinds {
        let (status, body) = approve(&app, own, &session, code, "Mine").await;
        assert_eq!(status, StatusCode::CREATED, "{own}: {body:?}");
        let (status, token) = poll_token(&app, own, secret).await;
        assert_eq!(status, StatusCode::OK, "{own}");
        paired.push((own, body["id"].as_i64().unwrap(), token["token"].clone()));
    }
    let token = |i: usize| paired[i].2.as_str().unwrap();
    for path in [
        format!("{PRINTERS}/device/jobs/next"),
        format!("{LIFE}/device/games"),
    ] {
        let (status, _, _) = send(&app, get_with_bearer(&path, token(0))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    for other in [1, 2] {
        for (method, path, body) in frame_routes() {
            assert_eq!(
                call(&app, method, &path, token(other), body).await.0,
                StatusCode::UNAUTHORIZED,
                "{method} {path}"
            );
        }
    }
    // An id of one kind is a 404 on another's management routes, and lists stay apart.
    let display_id = paired[0].1;
    for (method, path) in [
        ("DELETE", format!("{PRINTERS}/{display_id}")),
        ("DELETE", format!("{LIFE}/{display_id}")),
        ("DELETE", format!("{DISPLAYS}/{}", paired[1].1)),
        ("DELETE", format!("{DISPLAYS}/{}/card", paired[2].1)),
    ] {
        assert_eq!(
            call(&app, method, &path, &session, json!(null)).await.0,
            StatusCode::NOT_FOUND,
            "{method} {path}"
        );
    }
    let (_, list) = call(&app, "GET", DISPLAYS, &session, json!(null)).await;
    assert_eq!(list["displays"].as_array().unwrap().len(), 1);
    assert_eq!(list["displays"][0]["id"], json!(display_id));
}

#[tokio::test]
async fn a_display_token_is_a_plain_401_everywhere_but_its_frame_routes() {
    let app = display_app_with(true).await;
    let (session, _) = register(&app, "cd-confine@example.com", PW).await;
    let (id, token) = paired_display(&app, &session, "198.51.103.20").await;
    for path in ["/api/auth/me", "/api/collection/mtg", PRINTERS, LIFE] {
        let (status, _, _) = send(&app, get_with_bearer(path, &token)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    for (method, path, body) in user_routes(id) {
        assert_eq!(
            call(&app, method, &path, &token, body).await.0,
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
    }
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
async fn the_frame_routes_refuse_every_other_credential() {
    let app = display_app_with(true).await;
    let (session, _) = register(&app, "cd-creds@example.com", PW).await;
    let key = api_key(&app, &session).await;
    let (_, api_token) =
        super::mcp::token_for(&app, &session, "read write", super::mcp::API_RESOURCE).await;
    let (_, mcp_token) =
        super::mcp::token_for(&app, &session, "read write", "https://sitemap.test/api/mcp").await;
    let bogus = format!("tcge_{}", "0".repeat(64));
    for credential in [&session, &key, &api_token, &mcp_token, &bogus] {
        for (method, path, body) in frame_routes() {
            assert_eq!(
                call(&app, method, &path, credential, body).await.0,
                StatusCode::UNAUTHORIZED,
                "{method} {path}"
            );
        }
    }
    let (status, _, _) = send(&app, get(&format!("{DISPLAYS}/device/state?{PANEL}"))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_delegated_credential_never_reaches_a_user_route() {
    let app = display_app_with(true).await;
    let (session, _) = register(&app, "cd-keyed@example.com", PW).await;
    let key = api_key(&app, &session).await;
    let (_, api_token) =
        super::mcp::token_for(&app, &session, "read write", super::mcp::API_RESOURCE).await;
    let (id, _) = paired_display(&app, &session, "198.51.103.30").await;
    for credential in [&key, &api_token] {
        for (method, path, body) in user_routes(id) {
            let (status, body) = call(&app, method, &path, credential, body).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
            assert_eq!(body["code"], "session_required", "{method} {path}");
        }
    }
    let (_, list) = call(&app, "GET", DISPLAYS, &session, json!(null)).await;
    assert_eq!(list["displays"][0]["name"], "Desk display");
}

#[tokio::test]
async fn management_is_per_account_and_unpairing_kills_the_token() {
    let app = display_app().await;
    crate::test_support::insert_card(&app.state.db, "x").await;
    let (alice, _) = register(&app, "cd-alice@example.com", PW).await;
    let (mallory, _) = register(&app, "cd-mallory@example.com", PW).await;
    let (id, token) = paired_display(&app, &alice, "198.51.103.40").await;

    let (_, list) = call(&app, "GET", DISPLAYS, &mallory, json!(null)).await;
    assert_eq!(list, json!({ "displays": [] }));
    // The five routes that name a display, on someone else's: 404 before anything else (the
    // card sent has no image, which would be a 422 on one's own).
    for (method, path, body) in user_routes(id).split_off(3) {
        assert_eq!(
            call(&app, method, &path, &mallory, body).await.0,
            StatusCode::NOT_FOUND,
            "{method} {path}"
        );
    }
    let path = format!("{DISPLAYS}/{id}");
    let (status, renamed) = call(&app, "PATCH", &path, &alice, json!({ "name": " Den " })).await;
    assert_eq!((status, &renamed["name"]), (StatusCode::OK, &json!("Den")));

    let state = format!("{DISPLAYS}/device/state?{PANEL}");
    assert_eq!(
        call(&app, "GET", &state, &token, json!(null)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, "DELETE", &path, &alice, json!(null)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, "GET", &state, &token, json!(null)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(state_rows(&app).await, 0);
    assert_eq!(
        call(&app, "DELETE", &path, &alice, json!(null)).await.0,
        StatusCode::NOT_FOUND
    );
}

async fn state_rows(app: &TestApp) -> u64 {
    use sea_orm::{EntityTrait, PaginatorTrait};
    crate::entities::prelude::CardDisplayState::find()
        .count(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_account_holds_twelve_card_displays_whatever_its_other_devices() {
    let app = display_app().await;
    let (session, _) = register(&app, "cd-cap@example.com", PW).await;
    paired_printer(&app, &session, "198.51.103.50").await;
    paired_device(&app, &session, "198.51.103.51").await;
    for i in 0..12 {
        let (_, code) = open_pairing(&app, &format!("198.51.104.{}", 1 + i)).await;
        let (status, body) = approve(&app, DISPLAYS, &session, &code, "Shelf").await;
        assert_eq!(status, StatusCode::CREATED, "{i}: {body:?}");
    }
    let (_, code) = open_pairing(&app, "198.51.104.50").await;
    let (status, body) = approve(&app, DISPLAYS, &session, &code, "One too many").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["error"],
        json!("you already have the maximum of 12 card displays; unpair one first")
    );
}

#[tokio::test]
async fn a_password_reset_unpairs_the_displays() {
    let app = display_app().await;
    let (session, _) = register(&app, "cd-reset@example.com", PW).await;
    let (_, token) = paired_display(&app, &session, "198.51.103.60").await;
    let state = format!("{DISPLAYS}/device/state?{PANEL}");
    assert_eq!(
        call(&app, "GET", &state, &token, json!(null)).await.0,
        StatusCode::OK
    );
    assert_eq!(state_rows(&app).await, 1);

    reset_password(&app, "cd-reset@example.com").await;

    assert_eq!(
        call(&app, "GET", &state, &token, json!(null)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(state_rows(&app).await, 0);
    let (fresh, _) = login(&app, "cd-reset@example.com", "new-password-456").await;
    let (_, list) = call(&app, "GET", DISPLAYS, &fresh, json!(null)).await;
    assert_eq!(list, json!({ "displays": [] }));
}

#[tokio::test]
async fn the_pair_route_is_limited_per_ip_apart_from_the_other_kinds() {
    let app = display_app().await;
    for _ in 0..10 {
        open_pairing(&app, "203.0.113.170").await;
    }
    let (status, headers, _) = send(
        &app,
        json_post_from("/api/card-displays/device/pair", "203.0.113.170", json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.get("retry-after").is_some());
    open_printer_pairing(&app, "203.0.113.170").await;
}
