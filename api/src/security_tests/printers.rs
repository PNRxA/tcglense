//! Thermal token printers (`PRINTERS_ENABLED`): the flag, pairing (single use, expiry,
//! the exactly-once token), the `tcgp_` credential's confinement to the device routes (and
//! every other credential's exclusion from them), session-only management, foreign ids,
//! the per-account cap, the password-reset sweep and the device classes' per-IP limits.
//! The print queue itself is `super::printer_jobs`.

use chrono::{Duration, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, sea_query::Expr};

use super::harness::*;
use crate::{
    config::Config,
    entities::{prelude::PrinterPairing, printer_pairing},
    state::AppState,
};

pub(super) const PW: &str = "password123";

/// An app with printers on (and optionally MCP, which implies OAuth), trusting
/// `X-Forwarded-For` so the per-IP classes can be driven.
pub(super) async fn printer_app_with(mcp_enabled: bool) -> TestApp {
    let db = crate::test_support::migrated_memory_db().await;
    let config = Config {
        data_dir: std::env::temp_dir().join("tcglense-security-tests"),
        public_site_url: "https://sitemap.test".to_string(),
        trust_proxy_headers: true,
        printers_enabled: true,
        mcp_enabled,
        ..crate::test_support::test_config()
    };
    let http = reqwest::Client::builder().build().expect("http");
    let image_http = reqwest::Client::builder().build().expect("http");
    let state = AppState::new(config, db, http, image_http, None).expect("state");
    test_app_over(state)
}

pub(super) async fn printer_app() -> TestApp {
    printer_app_with(false).await
}

/// `POST /pair` from its own address (so tests never share a per-IP bucket by accident):
/// `(device_secret, user_code)`.
pub(super) async fn open_pairing(app: &TestApp, ip: &str) -> (String, String) {
    let (status, _, body) = send(
        app,
        json_post_from(
            "/api/printers/device/pair",
            ip,
            json!({ "model": "atom-printer", "firmware": "0.1.0" }),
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
            "/api/printers/device/token",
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
            "/api/printers/pairing/approve",
            session,
            json!({ "code": code, "name": name }),
        ),
    )
    .await;
    (status, body)
}

/// Pair a printer to `session`'s account end to end: `(printer_id, token)`.
pub(super) async fn paired_printer(app: &TestApp, session: &str, ip: &str) -> (i64, String) {
    let (secret, code) = open_pairing(app, ip).await;
    let (status, body) = approve(app, session, &code, "Desk printer").await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let (status, body) = poll_token(app, &secret).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "approved");
    (
        body["printer_id"].as_i64().expect("id"),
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

#[tokio::test]
async fn with_the_flag_off_nothing_exists_and_a_printer_token_is_a_plain_401() {
    let app = test_app().await;
    let (session, _) = register(&app, "off@example.com", PW).await;

    let (status, _, _) = send(&app, json_post("/api/printers/device/pair", json!({}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for path in ["/api/printers", "/api/printers/device/jobs/next"] {
        let (status, _, _) = send(&app, get_with_bearer(path, &session)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["printers_enabled"], json!(false));

    let fake = format!("tcgp_{}", "a".repeat(64));
    let (status, _, _) = send(&app, get_with_bearer("/api/auth/me", &fake)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn pairing_is_previewed_approved_once_and_its_token_is_delivered_exactly_once() {
    let app = printer_app().await;
    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["printers_enabled"], json!(true));
    let (session, _) = register(&app, "pair@example.com", PW).await;

    let (status, _, opened) = send(
        &app,
        json_post_from(
            "/api/printers/device/pair",
            "198.51.100.1",
            json!({ "model": "atom\u{202E}-printer\n", "firmware": "0.1.0" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{opened:?}");
    let secret = opened["device_secret"].as_str().unwrap().to_string();
    let code = opened["user_code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 9);
    assert_eq!(&code[4..5], "-");
    assert_eq!(
        opened["verification_url"],
        json!(format!("https://sitemap.test/printers/pair?code={code}"))
    );
    assert_eq!(opened["expires_in"], json!(600));
    assert_eq!(opened["interval"], json!(5));

    // Pending until approved.
    let (status, body) = poll_token(&app, &secret).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "status": "pending" }))
    );

    // The preview tolerates case, spaces and a missing dash; control/bidi were stripped.
    let typed = code.to_lowercase().replace('-', " ");
    let (status, _, preview) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/printers/pairing/preview",
            &session,
            json!({ "code": typed }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    assert_eq!(preview["model"], json!("atom-printer"));
    assert_eq!(preview["firmware"], json!("0.1.0"));

    // A bad name is a 422 and does not spend the code.
    let (status, _) = approve(&app, &session, &code, " \u{200E}\n").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = approve(&app, &session, &code, &"x".repeat(41)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, printer) = approve(&app, &session, &code, " Desk\u{202E} printer ").await;
    assert_eq!(status, StatusCode::CREATED, "{printer:?}");
    assert_eq!(printer["name"], json!("Desk printer"));
    assert_eq!(printer["online"], json!(false));
    assert!(printer.get("token_hash").is_none());

    // Single use: a second approval and a preview now are the generic 404.
    let (status, _) = approve(&app, &session, &code, "Again").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/printers/pairing/preview",
            &session,
            json!({ "code": code }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The token, exactly once; the next poll is a 401.
    let (status, body) = poll_token(&app, &secret).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "approved");
    assert_eq!(body["printer_id"], printer["id"]);
    assert_eq!(body["name"], json!("Desk printer"));
    let token = body["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("tcgp_"));
    let (status, _) = poll_token(&app, &secret).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The token works on the device routes and shows the printer online.
    let (status, _, next) = send(
        &app,
        get_with_bearer("/api/printers/device/jobs/next", &token),
    )
    .await;
    assert_eq!((status, next), (StatusCode::OK, json!({ "job": null })));
    let (_, _, list) = send(&app, get_with_bearer("/api/printers", &session)).await;
    assert_eq!(list["printers"].as_array().unwrap().len(), 1);
    assert_eq!(list["printers"][0]["online"], json!(true));
    assert_eq!(list["printers"][0]["model"], json!("atom-printer"));
}

#[tokio::test]
async fn unknown_malformed_and_expired_codes_and_secrets_are_refused_generically() {
    let app = printer_app().await;
    let (session, _) = register(&app, "expire@example.com", PW).await;

    for code in ["", "ABCD-EFGH", "ABCD-EFG0", "nonsense"] {
        let (status, body) = approve(&app, &session, code, "Name").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{code}: {body:?}");
    }
    let (status, _) = poll_token(&app, "not-a-secret").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // An expired pairing: preview/approve 404, token poll 401.
    let (secret, code) = open_pairing(&app, "198.51.100.2").await;
    PrinterPairing::update_many()
        .col_expr(
            printer_pairing::Column::ExpiresAt,
            Expr::value(Utc::now() - Duration::seconds(1)),
        )
        .filter(printer_pairing::Column::Id.gt(0))
        .exec(&app.state.db)
        .await
        .unwrap();
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/printers/pairing/preview",
            &session,
            json!({ "code": code }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = approve(&app, &session, &code, "Late").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = poll_token(&app, &secret).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Device-reported fields are bounded.
    let (status, _, _) = send(
        &app,
        json_post_from(
            "/api/printers/device/pair",
            "198.51.100.3",
            json!({ "model": "m".repeat(41) }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_printer_token_is_a_plain_401_everywhere_but_the_device_routes() {
    let app = printer_app_with(true).await;
    let (session, _) = register(&app, "confine@example.com", PW).await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.4").await;

    // REST: an AuthUser read, a WritableUser write, a SessionUser route, the printer
    // management routes themselves.
    for path in [
        "/api/auth/me",
        "/api/collection/mtg",
        "/api/auth/api-keys",
        "/api/printers",
        &format!("/api/printers/{printer_id}/jobs"),
    ] {
        let (status, _, _) = send(&app, get_with_bearer(path, &token)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/collection/mtg/cards/dummy-dmb-0001",
            &token,
            json!({ "quantity": 1, "foil_quantity": 0 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/printers/{printer_id}"),
            &token,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // MCP: a 401 like any unknown credential.
    let request = super::mcp::mcp_request(
        Some(&token),
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }),
        &[("mcp-protocol-version", super::mcp::LEGACY)],
    );
    let (status, _, _) = send(&app, request).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn device_routes_refuse_every_other_credential() {
    let app = printer_app_with(true).await;
    let (session, _) = register(&app, "creds@example.com", PW).await;
    let key = api_key(&app, &session).await;
    let (_, api_token) =
        super::mcp::token_for(&app, &session, "read write", super::mcp::API_RESOURCE).await;
    let (_, mcp_token) =
        super::mcp::token_for(&app, &session, "read write", "https://sitemap.test/api/mcp").await;
    let bogus = format!("tcgp_{}", "0".repeat(64));

    for credential in [&session, &key, &api_token, &mcp_token, &bogus] {
        for path in [
            "/api/printers/device/jobs/next",
            "/api/printers/device/jobs/1/raster",
        ] {
            let (status, _, _) = send(&app, get_with_bearer(path, credential)).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        }
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "POST",
                "/api/printers/device/jobs/1/ack",
                credential,
                json!({ "status": "printed" }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _, _) = send(&app, get("/api/printers/device/jobs/next")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_api_key_can_neither_pair_nor_manage_nor_print() {
    let app = printer_app().await;
    let (session, _) = register(&app, "keyed@example.com", PW).await;
    let key = api_key(&app, &session).await;
    let (printer_id, _) = paired_printer(&app, &session, "198.51.100.5").await;
    let (_, code) = open_pairing(&app, "198.51.100.6").await;

    let (status, body) = approve(&app, &key, &code, "Sneaky").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    assert_eq!(body["code"], "session_required");
    for (method, path, body) in [
        (
            "POST",
            "/api/printers/pairing/preview".to_string(),
            json!({ "code": code }),
        ),
        ("GET", "/api/printers".to_string(), json!(null)),
        (
            "PATCH",
            format!("/api/printers/{printer_id}"),
            json!({ "name": "x" }),
        ),
        ("DELETE", format!("/api/printers/{printer_id}"), json!(null)),
        (
            "GET",
            format!("/api/printers/{printer_id}/jobs"),
            json!(null),
        ),
        (
            "POST",
            format!("/api/printers/{printer_id}/jobs"),
            super::printer_jobs::job_body(1),
        ),
    ] {
        let (status, _, _) = send(&app, json_with_bearer(method, &path, &key, body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    // The code was not spent by the refused approval.
    let (status, _) = approve(&app, &session, &code, "Mine").await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn another_accounts_printer_is_a_404_and_unpairing_kills_the_token() {
    let app = printer_app().await;
    let (alice, _) = register(&app, "alice-p@example.com", PW).await;
    let (mallory, _) = register(&app, "mallory-p@example.com", PW).await;
    let (printer_id, token) = paired_printer(&app, &alice, "198.51.100.7").await;

    for (method, path, body) in [
        (
            "PATCH",
            format!("/api/printers/{printer_id}"),
            json!({ "name": "mine" }),
        ),
        ("DELETE", format!("/api/printers/{printer_id}"), json!(null)),
        (
            "GET",
            format!("/api/printers/{printer_id}/jobs"),
            json!(null),
        ),
        (
            "POST",
            format!("/api/printers/{printer_id}/jobs"),
            super::printer_jobs::job_body(1),
        ),
        (
            "DELETE",
            format!("/api/printers/{printer_id}/jobs/1"),
            json!(null),
        ),
        (
            "PATCH",
            "/api/printers/999999".to_string(),
            json!({ "name": "x" }),
        ),
    ] {
        let (status, _, _) = send(&app, json_with_bearer(method, &path, &mallory, body)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    let (_, _, list) = send(&app, get_with_bearer("/api/printers", &mallory)).await;
    assert_eq!(list, json!({ "printers": [] }));

    // The owner renames, then unpairs: the token is dead at once.
    let (status, _, renamed) = send(
        &app,
        json_with_bearer(
            "PATCH",
            &format!("/api/printers/{printer_id}"),
            &alice,
            json!({ "name": "Shop counter" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["name"], json!("Shop counter"));
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/printers/{printer_id}"),
            &alice,
            json!(null),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/printers/device/jobs/next", &token),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_account_holds_at_most_five_printers() {
    let app = printer_app().await;
    let (session, _) = register(&app, "cap@example.com", PW).await;
    for i in 0..5 {
        let (_, code) = open_pairing(&app, &format!("198.51.100.{}", 20 + i)).await;
        let (status, _) = approve(&app, &session, &code, &format!("P{i}")).await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let (_, code) = open_pairing(&app, "198.51.100.30").await;
    let (status, _) = approve(&app, &session, &code, "Sixth").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // Refused at the cap, the code is still approvable once there is room.
    let (_, _, list) = send(&app, get_with_bearer("/api/printers", &session)).await;
    let first = list["printers"][0]["id"].as_i64().unwrap();
    send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/printers/{first}"),
            &session,
            json!(null),
        ),
    )
    .await;
    let (status, _) = approve(&app, &session, &code, "Sixth").await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn a_password_reset_unpairs_every_printer_and_spends_uncollected_pairings() {
    let app = printer_app().await;
    let (session, _) = register(&app, "reset-p@example.com", PW).await;
    let (_, token) = paired_printer(&app, &session, "198.51.100.40").await;
    // Approved but not yet collected by the device.
    let (pending_secret, code) = open_pairing(&app, "198.51.100.41").await;
    let (status, _) = approve(&app, &session, &code, "Pending").await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, _) = send(
        &app,
        json_post(
            "/api/auth/forgot-password",
            json!({ "email": "reset-p@example.com" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let reset_token = latest_email_token(&app, "reset-p@example.com").await;
    let (status, _, body) = send(
        &app,
        json_post(
            "/api/auth/reset-password",
            json!({ "token": reset_token, "password": "new-password-456" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");

    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/printers/device/jobs/next", &token),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = poll_token(&app, &pending_secret).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (fresh, _) = login(&app, "reset-p@example.com", "new-password-456").await;
    let (_, _, list) = send(&app, get_with_bearer("/api/printers", &fresh)).await;
    assert_eq!(list, json!({ "printers": [] }));
}

#[tokio::test]
async fn a_password_reset_ends_a_waiting_long_poll_at_once() {
    let app = printer_app().await;
    let (session, _) = register(&app, "reset-poll@example.com", PW).await;
    let (_, token) = paired_printer(&app, &session, "198.51.100.42").await;

    let (status, _, _) = send(
        &app,
        json_post(
            "/api/auth/forgot-password",
            json!({ "email": "reset-poll@example.com" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let reset_token = latest_email_token(&app, "reset-poll@example.com").await;
    // A 20 s wait; the poll otherwise re-checks only every 5 s.
    let router = app.router.clone();
    let poll_token = token.clone();
    let poll = tokio::spawn(async move {
        send(
            &router,
            get_with_bearer("/api/printers/device/jobs/next?wait=20", &poll_token),
        )
        .await
    });
    let started = std::time::Instant::now();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    let (status, _, body) = send(
        &app,
        json_post(
            "/api/auth/reset-password",
            json!({ "token": reset_token, "password": "new-password-456" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");

    let (status, _, _) = tokio::time::timeout(std::time::Duration::from_secs(5), poll)
        .await
        .expect("woken well before the wait")
        .expect("poll task");
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Before the poll's first 5 s re-check: the reset woke it.
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
}

#[tokio::test]
async fn the_device_classes_are_limited_per_ip_with_retry_after() {
    let app = printer_app().await;
    for _ in 0..10 {
        open_pairing(&app, "203.0.113.50").await;
    }
    let (status, headers, _) = send(
        &app,
        json_post_from("/api/printers/device/pair", "203.0.113.50", json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.get("retry-after").is_some());
    // Another address is unaffected.
    open_pairing(&app, "203.0.113.51").await;

    // The signed-in claim has its own per-IP class on top of the per-user bucket.
    let (session, _) = register(&app, "guess@example.com", PW).await;
    let guess = |ip: &'static str| {
        let mut request = json_with_bearer(
            "POST",
            "/api/printers/pairing/preview",
            &session,
            json!({ "code": "ABCD-EFGH" }),
        );
        request
            .headers_mut()
            .insert("x-forwarded-for", ip.parse().unwrap());
        request
    };
    for _ in 0..30 {
        let (status, _, _) = send(&app, guess("203.0.113.60")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, _, _) = send(&app, guess("203.0.113.60")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}
