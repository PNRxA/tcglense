//! Server-rendered prints (`printers::print`, `printers::render`) through every door: the REST
//! print, preview and test-print routes for a session, an API key and an OAuth app; the MCP
//! `list_printers` / `print_card` tools (the other printer tools: `mcp_printers`); the write-scope, ownership, flag and rate-class
//! rules — and that what a door queues is exactly the raster the device then streams.

use base64::Engine;

use super::harness::*;
use super::mcp::{call, legacy, structured, token_for, tool_error};
use super::printers::{PW, paired_printer, printer_app_with};

/// A seeded dummy card (text only: the dummy catalog has no images).
pub(super) const CARD: &str = "dummy-dmb-0001";

/// A printer app with the dummy catalog (and MCP when asked).
pub(super) async fn print_app(mcp: bool) -> TestApp {
    let app = printer_app_with(mcp).await;
    crate::catalog::seed_all(&app.state.db).await;
    app
}

pub(super) async fn key_of(app: &TestApp, session: &str, scope: &str) -> String {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            session,
            json!({ "name": "printing", "scope": scope }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    body["key"].as_str().expect("key").to_string()
}

async fn print(
    app: &TestApp,
    credential: &str,
    printer_id: i64,
    body: Value,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/printers/{printer_id}/print"),
            credential,
            body,
        ),
    )
    .await;
    (status, body)
}

async fn preview(app: &TestApp, credential: &str, card: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/printers/preview?card_id={card}"), credential),
    )
    .await;
    (status, body)
}

/// Claim the device's next job and fetch its raster: `(job, bytes)`.
pub(super) async fn device_takes(app: &TestApp, token: &str) -> (Value, Vec<u8>) {
    let (status, _, body) = send(
        app,
        get_with_bearer("/api/printers/device/jobs/next", token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let job = body["job"].clone();
    let uri = format!("/api/printers/device/jobs/{}/raster", job["id"]);
    let (status, _, bytes) = send_bytes(app, get_with_bearer(&uri, token)).await;
    assert_eq!(status, StatusCode::OK);
    (job, bytes.to_vec())
}

#[tokio::test]
async fn an_api_key_lists_previews_prints_and_cancels_and_the_device_gets_the_preview() {
    let app = print_app(false).await;
    let (session, _) = register(&app, "print-key@example.com", PW).await;
    let key = key_of(&app, &session, "read_write").await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.60").await;

    let (status, _, list) = send(&app, get_with_bearer("/api/printers", &key)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["printers"][0]["id"], json!(printer_id));
    assert!(list.to_string().find("token").is_none());

    // The preview is the exact raster a print queues.
    let (status, shown) = preview(&app, &key, CARD).await;
    assert_eq!(status, StatusCode::OK, "{shown:?}");
    assert_eq!(shown["width"], json!(384));
    let height = shown["height"].as_u64().expect("height") as usize;
    let previewed = base64::engine::general_purpose::STANDARD
        .decode(shown["raster"].as_str().expect("raster"))
        .expect("base64");
    assert_eq!(previewed.len(), 48 * height);
    assert_eq!(shown["render"]["layout"], "regular");
    assert_eq!(shown["render"]["art_slots"], json!(0));

    let (status, printed) = print(
        &app,
        &key,
        printer_id,
        json!({ "card_id": CARD, "copies": 2 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{printed:?}");
    assert_eq!(printed["job"]["status"], "queued");
    assert_eq!(printed["job"]["card_id"], CARD);
    assert_eq!(printed["job"]["copies"], json!(2));
    assert_eq!(printed["job"]["height"], json!(height));
    assert_eq!(printed["render"]["missing_art"], json!(0));
    assert!(printed["job"].get("raster").is_none());

    let (job, bytes) = device_takes(&app, &token).await;
    assert_eq!(job["height"], json!(height));
    assert_eq!(job["copies"], json!(2));
    assert_eq!(bytes.len(), 48 * height);
    assert_eq!(bytes, previewed);

    // Listing jobs, a test print, and cancelling a queued one all work with the key.
    let (status, test) = {
        let (s, _, b) = send(
            &app,
            json_with_bearer(
                "POST",
                &format!("/api/printers/{printer_id}/test-print"),
                &key,
                json!(null),
            ),
        )
        .await;
        (s, b)
    };
    assert_eq!(status, StatusCode::CREATED, "{test:?}");
    assert_eq!(test["title"], "Test print");
    let (status, _, jobs) = send(
        &app,
        get_with_bearer(&format!("/api/printers/{printer_id}/jobs"), &key),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(jobs["jobs"].as_array().map(Vec::len), Some(2));
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/printers/{printer_id}/jobs/{}", test["id"]),
            &key,
            json!(null),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // And a raw raster of the key's own.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/printers/{printer_id}/jobs"),
            &key,
            super::printer_jobs::job_body(3),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn a_read_only_key_reads_and_previews_but_every_print_is_403() {
    let app = print_app(false).await;
    let (session, _) = register(&app, "print-ro@example.com", PW).await;
    let key = key_of(&app, &session, "read").await;
    let (printer_id, _) = paired_printer(&app, &session, "198.51.100.61").await;

    assert_eq!(
        send(&app, get_with_bearer("/api/printers", &key)).await.0,
        StatusCode::OK
    );
    assert_eq!(preview(&app, &key, CARD).await.0, StatusCode::OK);
    for (method, path, body) in [
        (
            "POST",
            format!("/api/printers/{printer_id}/print"),
            json!({ "card_id": CARD }),
        ),
        (
            "POST",
            format!("/api/printers/{printer_id}/test-print"),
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
    ] {
        let (status, _, body) = send(&app, json_with_bearer(method, &path, &key, body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(body["code"], "read_only_credential", "{method} {path}");
    }
    let (_, _, jobs) = send(
        &app,
        get_with_bearer(&format!("/api/printers/{printer_id}/jobs"), &session),
    )
    .await;
    assert_eq!(jobs["jobs"], json!([]));
}

#[tokio::test]
async fn an_oauth_api_token_prints_an_mcp_token_is_401_and_neither_manages_a_printer() {
    let app = print_app(true).await;
    let (session, _) = register(&app, "print-oauth@example.com", PW).await;
    let (printer_id, _) = paired_printer(&app, &session, "198.51.100.62").await;
    let (_, api_token) = token_for(&app, &session, "read write", super::mcp::API_RESOURCE).await;
    let (_, mcp_token) =
        token_for(&app, &session, "read write", "https://sitemap.test/api/mcp").await;
    let key = key_of(&app, &session, "read_write").await;

    let (status, body) = print(&app, &api_token, printer_id, json!({ "card_id": CARD })).await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let (status, _) = print(&app, &mcp_token, printer_id, json!({ "card_id": CARD })).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A delegated credential never pairs, renames or unpairs a device.
    let (_, code) = super::printers::open_pairing(&app, "198.51.100.63").await;
    for credential in [&key, &api_token] {
        for (method, path, body) in [
            (
                "POST",
                "/api/printers/pairing/preview".to_string(),
                json!({ "code": code }),
            ),
            (
                "POST",
                "/api/printers/pairing/approve".to_string(),
                json!({ "code": code, "name": "x" }),
            ),
            (
                "PATCH",
                format!("/api/printers/{printer_id}"),
                json!({ "name": "x" }),
            ),
            ("DELETE", format!("/api/printers/{printer_id}"), json!(null)),
        ] {
            let (status, _, body) =
                send(&app, json_with_bearer(method, &path, credential, body)).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
            assert_eq!(body["code"], "session_required", "{method} {path}");
        }
    }
}

#[tokio::test]
async fn foreign_printers_unknown_cards_and_bad_copies_are_refused_before_anything_queues() {
    let app = print_app(false).await;
    let (alice, _) = register(&app, "print-alice@example.com", PW).await;
    let (mallory, _) = register(&app, "print-mallory@example.com", PW).await;
    let (printer_id, _) = paired_printer(&app, &alice, "198.51.100.64").await;

    for (credential, printer, body, expected) in [
        (
            &mallory,
            printer_id,
            json!({ "card_id": CARD }),
            StatusCode::NOT_FOUND,
        ),
        (
            &mallory,
            999_999,
            json!({ "card_id": CARD }),
            StatusCode::NOT_FOUND,
        ),
        (
            &alice,
            printer_id,
            json!({ "card_id": "no-such-card" }),
            StatusCode::NOT_FOUND,
        ),
        (
            &alice,
            printer_id,
            json!({ "card_id": CARD, "game": "nope" }),
            StatusCode::NOT_FOUND,
        ),
        (
            &alice,
            printer_id,
            json!({ "card_id": CARD, "copies": 11 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            &alice,
            printer_id,
            json!({ "card_id": CARD, "copies": 0 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            &alice,
            printer_id,
            json!({ "card_id": "x".repeat(65) }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (status, body) = print(&app, credential, printer, body).await;
        assert_eq!(status, expected, "{body:?}");
    }
    for (credential, printer) in [(&mallory, printer_id), (&mallory, 999_999)] {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "POST",
                &format!("/api/printers/{printer}/test-print"),
                credential,
                json!(null),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert_eq!(
        preview(&app, &alice, "no-such-card").await.0,
        StatusCode::NOT_FOUND
    );
    let (_, _, jobs) = send(
        &app,
        get_with_bearer(&format!("/api/printers/{printer_id}/jobs"), &alice),
    )
    .await;
    assert_eq!(jobs["jobs"], json!([]));
}

#[tokio::test]
async fn a_double_faced_card_prints_both_faces() {
    use crate::entities::{card, prelude::Card};
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

    let app = print_app(false).await;
    let (session, _) = register(&app, "print-dfc@example.com", PW).await;
    let dfc = Card::find()
        .filter(card::Column::Layout.eq("transform"))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("a transform card");
    let (_, single) = preview(&app, &session, CARD).await;
    let (status, both) = preview(&app, &session, &dfc.external_id).await;
    assert_eq!(status, StatusCode::OK, "{both:?}");
    assert!(both["height"].as_u64() > single["height"].as_u64());
}

#[tokio::test]
async fn with_the_flag_off_the_print_routes_and_tools_do_not_exist() {
    let app = test_app_with_mcp().await;
    crate::catalog::seed_all(&app.state.db).await;
    let (session, _) = register(&app, "print-off@example.com", PW).await;
    let key = key_of(&app, &session, "read_write").await;
    // The user has no printer, so a registered `/print` would 404 too — with the handler's
    // "printer not found". With the flag off it must be the router's own unmatched 404: the
    // very answer a path that never existed gets.
    for (method, path) in [
        ("GET", "/api/printers/preview?card_id=dummy-dmb-0001"),
        ("POST", "/api/printers/1/print"),
        ("POST", "/api/printers/1/test-print"),
    ] {
        let (status, headers, body) = send(
            &app,
            json_with_bearer(method, path, &key, json!({ "card_id": CARD })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
        let (unknown_status, unknown_headers, unknown_body) = send(
            &app,
            json_with_bearer(
                method,
                "/api/printers-never-a-route",
                &key,
                json!({ "card_id": CARD }),
            ),
        )
        .await;
        assert_eq!(unknown_status, StatusCode::NOT_FOUND);
        assert_eq!(body, unknown_body, "{method} {path}");
        assert_eq!(
            headers.get("cache-control"),
            unknown_headers.get("cache-control"),
            "{method} {path}"
        );
        assert!(
            !body.to_string().contains("printer"),
            "{method} {path}: {body:?}"
        );
    }
    // The control: with the flag on, the same printer-less user's print is the handler's
    // 404, which the assertion above tells apart from the router's.
    let on = print_app(false).await;
    let (on_session, _) = register(&on, "print-on@example.com", PW).await;
    for path in ["/api/printers/1/print", "/api/printers/1/test-print"] {
        let (status, _, body) = send(
            &on,
            json_with_bearer("POST", path, &on_session, json!({ "card_id": CARD })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(
            body.to_string().contains("printer not found"),
            "{path}: {body:?}"
        );
    }
    let (_, _, listed) = send(&app, legacy(&key, "tools/list", json!({}))).await;
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for name in crate::mcp::tools::printers::NAMES {
        assert!(!names.contains(&name), "{name}");
    }
    assert_eq!(names.len(), 105);
    for name in crate::mcp::tools::printers::NAMES {
        let (status, _, body) = send(
            &app,
            legacy(
                &key,
                "tools/call",
                json!({ "name": name, "arguments": { "printer_id": 1, "card_id": CARD } }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{name}");
        assert!(
            body["error"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("unknown tool")),
            "{name}: {body:?}"
        );
    }
}

#[tokio::test]
async fn mcp_print_card_queues_the_raster_the_device_then_streams() {
    let app = print_app(true).await;
    let (session, _) = register(&app, "print-mcp@example.com", PW).await;
    let key = key_of(&app, &session, "read_write").await;

    let empty = structured(&call(&app, &key, "list_printers", json!({})).await);
    assert_eq!(empty["printers"], json!([]));
    assert!(
        empty["note"]
            .as_str()
            .is_some_and(|n| n.contains("/printers"))
    );

    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.65").await;
    let listed = structured(&call(&app, &key, "list_printers", json!({})).await);
    assert_eq!(listed["printers"][0]["printer_id"], json!(printer_id));
    assert_eq!(listed["printers"][0]["queued_jobs"], json!(0));
    assert!(listed.to_string().find("token").is_none());

    let printed = structured(
        &call(
            &app,
            &key,
            "print_card",
            json!({ "printer_id": printer_id, "card_id": CARD, "copies": 3 }),
        )
        .await,
    );
    assert_eq!(printed["status"], "queued");
    assert_eq!(printed["copies"], json!(3));
    assert_eq!(printed["card"]["card_id"], CARD);
    assert_eq!(printed["layout"], "regular");
    let listed = structured(&call(&app, &key, "list_printers", json!({})).await);
    assert_eq!(listed["printers"][0]["queued_jobs"], json!(1));

    let (job, bytes) = device_takes(&app, &token).await;
    assert_eq!(job["id"], printed["job_id"]);
    assert_eq!(job["copies"], json!(3));
    let height = job["height"].as_u64().expect("height") as usize;
    assert_eq!(bytes.len(), 48 * height);
    assert_eq!(printed["length_mm"], json!(height.div_ceil(8)));
}

#[tokio::test]
async fn mcp_print_card_needs_write_scope_and_its_declared_arguments() {
    let app = print_app(true).await;
    let (session, _) = register(&app, "print-mcp-ro@example.com", PW).await;
    let read = key_of(&app, &session, "read").await;
    let write = key_of(&app, &session, "read_write").await;
    let (printer_id, _) = paired_printer(&app, &session, "198.51.100.66").await;
    let args = json!({ "printer_id": printer_id, "card_id": CARD });

    // `list_printers` is a read: a read-only key lists the printer.
    let listed = structured(&call(&app, &read, "list_printers", json!({})).await);
    assert_eq!(listed["printers"][0]["printer_id"], json!(printer_id));
    let message = tool_error(&call(&app, &read, "print_card", args.clone()).await);
    assert!(message.contains("read-only"), "{message}");
    let mut with_preview = args.clone();
    with_preview["preview"] = json!(true);
    let message = tool_error(&call(&app, &write, "print_card", with_preview).await);
    assert!(message.contains("has no preview"), "{message}");
    let mut misspelled = args.clone();
    misspelled["copys"] = json!(2);
    let message = tool_error(&call(&app, &write, "print_card", misspelled).await);
    assert!(message.contains("does not take `copys`"), "{message}");
    // Another account's printer is the core's 404.
    let (other, _) = register(&app, "print-mcp-other@example.com", PW).await;
    let other_key = key_of(&app, &other, "read_write").await;
    let message = tool_error(&call(&app, &other_key, "print_card", args).await);
    assert!(message.contains("printer not found"), "{message}");

    let (_, _, jobs) = send(
        &app,
        get_with_bearer(&format!("/api/printers/{printer_id}/jobs"), &session),
    )
    .await;
    assert_eq!(jobs["jobs"], json!([]));
}

#[tokio::test]
async fn mcp_print_card_charges_the_print_routes_import_class() {
    let app = print_app(true).await;
    let (session, _) = register(&app, "print-mcp-rl@example.com", PW).await;
    let key = key_of(&app, &session, "read_write").await;
    let (printer_id, _) = paired_printer(&app, &session, "198.51.100.67").await;

    // An unknown printer passes the shape checks, so each call spends a unit and stops at the
    // core's 404 — until the Import class (10 a minute) refuses before any DB work.
    let mut refused = None;
    for sent in 0..20 {
        let message = tool_error(
            &call(
                &app,
                &key,
                "print_card",
                json!({ "printer_id": 999_999, "card_id": CARD }),
            )
            .await,
        );
        if message.contains("rate limited") {
            refused = Some((sent, message));
            break;
        }
        assert!(message.contains("printer not found"), "{message}");
    }
    let (sent, message) = refused.expect("the import class never limited the tool");
    assert!((10..14).contains(&sent), "refused after {sent}");
    assert!(message.contains("10 calls a minute"), "{message}");
    assert!(message.contains("nothing was printed"), "{message}");
    // The REST print shares the empty bucket.
    let (status, _) = print(&app, &session, printer_id, json!({ "card_id": CARD })).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}
