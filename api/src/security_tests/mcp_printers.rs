//! The MCP printer tools beyond `print_card` (whose suite is `printer_print`): `print_slip`,
//! `print_test_page`, `list_print_jobs` and `cancel_print_job` — each happy path through to what
//! the device takes, the write scope, ownership (foreign ≡ unknown), the slip's shape refusals,
//! the undeclared-argument guard at both levels, and the rate class each one charges.

use super::harness::*;
use super::mcp::{call, legacy, structured, tool_error};
use super::printer_print::{CARD, device_takes, key_of, print_app};
use super::printer_slips::seed_art;
use super::printers::{PW, paired_printer};

const WRITES: [&str; 4] = [
    "print_card",
    "print_slip",
    "print_test_page",
    "cancel_print_job",
];

/// An account with one paired printer: `(session, key, printer_id, device token)`.
async fn printer_user(app: &TestApp, email: &str, ip: &str) -> (String, String, i64, String) {
    let (session, _) = register(app, email, PW).await;
    let key = key_of(app, &session, "read_write").await;
    let (printer_id, token) = paired_printer(app, &session, ip).await;
    (session, key, printer_id, token)
}

/// The printer's jobs as the REST listing shows them.
async fn rest_jobs(app: &TestApp, credential: &str, printer_id: i64) -> Vec<Value> {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/printers/{printer_id}/jobs"), credential),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["jobs"].as_array().expect("jobs").clone()
}

#[tokio::test]
async fn mcp_print_slip_queues_the_rest_previews_raster_for_a_custom_token_and_a_helper() {
    let app = print_app(true).await;
    let (session, key, printer_id, token) =
        printer_user(&app, "slip-mcp@example.com", "198.51.100.70").await;
    let custom = json!({
        "name": "Beast",
        "type_line": "Token Creature — Beast",
        "text": "Trample\n{T}: Add {G}.",
        "power": "3",
        "toughness": "3"
    });
    for (slip, title, copies) in [
        (json!({ "custom": custom }), "Beast", 2),
        (json!({ "helper": "day_night" }), "Day / Night", 1),
    ] {
        let (status, _, shown) = send(
            &app,
            json_with_bearer(
                "POST",
                "/api/printers/slips/preview",
                &session,
                slip.clone(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{shown:?}");
        let mut args = slip;
        args["printer_id"] = json!(printer_id);
        if copies != 1 {
            args["copies"] = json!(copies);
        }
        let printed = structured(&call(&app, &key, "print_slip", args).await);
        assert_eq!(printed["status"], "queued");
        assert_eq!(printed["title"], title);
        assert_eq!(printed["copies"], json!(copies));
        assert_eq!(printed["layout"], shown["render"]["layout"]);
        let height = shown["height"].as_u64().expect("height") as usize;
        assert_eq!(printed["length_mm"], json!(height.div_ceil(8)));

        let (job, bytes) = device_takes(&app, &token).await;
        assert_eq!(job["id"], printed["job_id"]);
        assert_eq!(job["copies"], json!(copies));
        use base64::Engine;
        assert_eq!(
            base64::engine::general_purpose::STANDARD.encode(bytes),
            shown["raster"].as_str().expect("raster")
        );
    }
}

/// The model picks a card with search_cards and passes its `id` on: the REST preview's raster.
#[tokio::test]
async fn mcp_print_slip_prints_a_found_cards_art() {
    let app = print_app(true).await;
    let (session, key, printer_id, token) =
        printer_user(&app, "slip-mcp-art@example.com", "198.51.100.79").await;
    seed_art(&app, 910_010, "slip-art-mcp", |card| card).await;
    let found = structured(
        &call(
            &app,
            &key,
            "search_cards",
            json!({ "filter": "packleader unique:art" }),
        )
        .await,
    );
    let found = &found["results"][0]["cards"][0];
    // What the user is shown to confirm the art by.
    assert_eq!(found["set_code"], "m11");
    assert_eq!(found["collector_number"], "174");
    let custom = |field: &str, art: Value| {
        let mut custom = json!({ "name": "Beast", "text": "Trample" });
        custom[field] = art;
        custom
    };
    let (_, _, shown) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/printers/slips/preview",
            &session,
            json!({ "custom": custom("art", json!({ "card_id": "slip-art-mcp" })) }),
        ),
    )
    .await;
    let args = json!({
        "printer_id": printer_id,
        "custom": custom("art_card_id", found["id"].clone())
    });
    let printed = structured(&call(&app, &key, "print_slip", args).await);
    assert_eq!(printed["status"], "queued");
    assert!(printed.get("missing_art").is_none(), "{printed:?}");
    let (_, bytes) = device_takes(&app, &token).await;
    use base64::Engine;
    assert_eq!(
        base64::engine::general_purpose::STANDARD.encode(bytes),
        shown["raster"].as_str().expect("raster")
    );

    // Art that can't be loaded is told; art that isn't there refuses the print.
    let file = app
        .state
        .config
        .data_dir
        .join("images/mtg/art_crop/slip-art-mcp.png");
    std::fs::write(file, b"not an image").expect("broken");
    let args = json!({
        "printer_id": printer_id,
        "custom": custom("art_card_id", json!("slip-art-mcp"))
    });
    let printed = structured(&call(&app, &key, "print_slip", args).await);
    assert_eq!(printed["missing_art"], json!(1));
    for (id, said) in [(CARD, "has no art"), ("nope", "card 'nope' not found")] {
        let args = json!({
            "printer_id": printer_id, "custom": custom("art_card_id", json!(id))
        });
        let message = tool_error(&call(&app, &key, "print_slip", args).await);
        assert!(message.contains(said), "{message}");
    }
}

#[tokio::test]
async fn mcp_print_slip_refuses_every_bad_slip_and_queues_nothing() {
    let app = print_app(true).await;
    let (session, key, printer_id, _) =
        printer_user(&app, "slip-mcp-bad@example.com", "198.51.100.71").await;
    // Refused by shape, before the Import class is charged: more of them than its 10 a minute.
    for (args, said) in [
        (json!({}), "exactly one of helper or custom"),
        (
            json!({ "helper": "ring", "custom": { "name": "Beast" } }),
            "exactly one of helper or custom",
        ),
        (json!({ "helper": "dungeon" }), "citys_blessing"),
        (
            json!({ "custom": { "name": " " } }),
            "name must not be empty",
        ),
        (
            json!({ "custom": { "name": "n".repeat(61) } }),
            "at most 60 characters",
        ),
        (
            json!({ "custom": { "name": "Beast", "type_line": "t".repeat(61) } }),
            "at most 60 characters",
        ),
        (
            json!({ "custom": { "name": "Beast", "text": "x".repeat(501) } }),
            "at most 500 characters",
        ),
        (
            json!({ "custom": { "name": "Beast", "power": "12345", "toughness": "1" } }),
            "at most 4 characters",
        ),
        (
            json!({ "custom": { "name": "Beast", "power": "3" } }),
            "both power and toughness",
        ),
        (json!({ "custom": { "name": "猫" } }), "can't print"),
        (
            json!({ "custom": { "name": "Beast", "art_card_id": "x".repeat(65) } }),
            "1 to 64 characters",
        ),
        (json!({ "helper": "ring", "copies": 0 }), "between 1 and 10"),
        (
            json!({ "helper": "ring", "copies": 11 }),
            "between 1 and 10",
        ),
    ] {
        let mut args = args;
        args["printer_id"] = json!(printer_id);
        let message = tool_error(&call(&app, &key, "print_slip", args.clone()).await);
        assert!(message.contains(said), "{args}: {message}");
    }
    // Within every bound but too long for one strip: refused whole, never cut.
    let message = tool_error(
        &call(
            &app,
            &key,
            "print_slip",
            json!({
                "printer_id": printer_id,
                "custom": { "name": "T", "text": "a\n".repeat(250) }
            }),
        )
        .await,
    );
    assert!(message.contains("too long"), "{message}");

    // The guard: a stray top-level key or a preview is refused by the dispatch …
    for (stray, said) in [
        ("preview", "has no preview"),
        ("helpr", "does not take `helpr`"),
    ] {
        let mut args = json!({ "printer_id": printer_id, "helper": "ring" });
        args[stray] = json!(true);
        let message = tool_error(&call(&app, &key, "print_slip", args).await);
        assert!(message.contains(said), "{message}");
    }
    // … and one inside the custom token by its closed shape.
    let (_, _, body) = send(
        &app,
        legacy(
            &key,
            "tools/call",
            json!({ "name": "print_slip", "arguments": {
                "printer_id": printer_id, "custom": { "name": "Beast", "subtype": "Beast" }
            } }),
        ),
    )
    .await;
    assert_eq!(body["error"]["code"], json!(-32602), "{body:?}");
    assert!(body["error"]["message"].to_string().contains("subtype"));

    assert!(rest_jobs(&app, &session, printer_id).await.is_empty());
}

#[tokio::test]
async fn mcp_test_pages_list_and_cancel_like_their_routes() {
    let app = print_app(true).await;
    let (session, key, printer_id, token) =
        printer_user(&app, "jobs-mcp@example.com", "198.51.100.72").await;
    let on_printer = json!({ "printer_id": printer_id });
    let none = structured(&call(&app, &key, "list_print_jobs", on_printer.clone()).await);
    assert_eq!(none["jobs"], json!([]));

    let test = structured(&call(&app, &key, "print_test_page", on_printer.clone()).await);
    assert_eq!(test["title"], "Test print");
    assert_eq!(test["status"], "queued");
    assert!(test.get("layout").is_none(), "{test:?}");
    let card = structured(
        &call(
            &app,
            &key,
            "print_card",
            json!({ "printer_id": printer_id, "card_id": CARD }),
        )
        .await,
    );

    // Newest first, the REST listing's own rows — and never a raster.
    let listed = structured(&call(&app, &key, "list_print_jobs", on_printer.clone()).await);
    assert!(!listed.to_string().contains("raster"));
    let jobs = listed["jobs"].as_array().expect("jobs");
    let rest = rest_jobs(&app, &session, printer_id).await;
    assert_eq!(jobs.len(), 2);
    for (job, row) in jobs.iter().zip(&rest) {
        assert_eq!(job["job_id"], row["id"]);
        for field in ["title", "status", "copies", "created_at"] {
            assert_eq!(job[field], row[field], "{field}");
        }
    }
    assert_eq!(jobs[0]["job_id"], card["job_id"]);
    assert_eq!(jobs[0]["card_id"], CARD);
    assert!(jobs[1].get("card_id").is_none());

    // The queued card is cancelled; the device takes the test page, which then can't be.
    let args = json!({ "printer_id": printer_id, "job_id": card["job_id"] });
    let canceled = structured(&call(&app, &key, "cancel_print_job", args.clone()).await);
    assert_eq!(canceled["status"], "canceled");
    assert_eq!(canceled["job_id"], card["job_id"]);
    let (job, _) = device_takes(&app, &token).await;
    assert_eq!(job["id"], test["job_id"]);
    for job_id in [&card["job_id"], &test["job_id"]] {
        let args = json!({ "printer_id": printer_id, "job_id": job_id });
        let message = tool_error(&call(&app, &key, "cancel_print_job", args).await);
        assert!(message.contains("no longer waiting"), "{message}");
    }
    let listed = structured(&call(&app, &key, "list_print_jobs", on_printer).await);
    assert_eq!(listed["jobs"][0]["status"], "canceled");
    assert_eq!(listed["jobs"][1]["status"], "sent");
}

#[tokio::test]
async fn mcp_foreign_and_unknown_printers_and_jobs_are_one_not_found() {
    let app = print_app(true).await;
    let (alice, alice_key, printer_id, _) =
        printer_user(&app, "own-mcp-alice@example.com", "198.51.100.73").await;
    let (_, mallory_key, mallory_printer, _) =
        printer_user(&app, "own-mcp-mallory@example.com", "198.51.100.74").await;
    let job = structured(
        &call(
            &app,
            &alice_key,
            "print_test_page",
            json!({ "printer_id": printer_id }),
        )
        .await,
    )["job_id"]
        .clone();
    for printer in [printer_id, 999_999] {
        for (tool, args) in [
            ("print_test_page", json!({})),
            ("list_print_jobs", json!({})),
            ("print_slip", json!({ "helper": "monarch" })),
        ] {
            let mut args = args;
            args["printer_id"] = json!(printer);
            let message = tool_error(&call(&app, &mallory_key, tool, args).await);
            assert_eq!(message, "printer not found", "{tool} {printer}");
        }
    }
    // Her job through its printer, through Mallory's own, and one that never was.
    for (printer, job_id) in [
        (json!(printer_id), job.clone()),
        (json!(mallory_printer), job.clone()),
        (json!(mallory_printer), json!(999_999)),
        (json!(999_999), json!(999_999)),
    ] {
        let args = json!({ "printer_id": printer, "job_id": job_id });
        let message = tool_error(&call(&app, &mallory_key, "cancel_print_job", args).await);
        assert_eq!(message, "job not found");
    }
    for (tool, args) in [
        ("print_test_page", json!({ "printer_id": 0 })),
        ("list_print_jobs", json!({ "printer_id": -1 })),
        (
            "cancel_print_job",
            json!({ "printer_id": 1, "job_id": i64::MAX }),
        ),
    ] {
        let message = tool_error(&call(&app, &mallory_key, tool, args).await);
        assert!(message.contains("must be a positive integer"), "{message}");
    }
    let jobs = rest_jobs(&app, &alice, printer_id).await;
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["status"], "queued");
}

#[tokio::test]
async fn every_print_write_needs_write_scope() {
    let app = print_app(true).await;
    let (session, key, printer_id, _) =
        printer_user(&app, "ro-mcp@example.com", "198.51.100.75").await;
    let read = key_of(&app, &session, "read").await;
    let queued = structured(
        &call(
            &app,
            &key,
            "print_test_page",
            json!({ "printer_id": printer_id }),
        )
        .await,
    );
    for tool in WRITES {
        let args = json!({
            "printer_id": printer_id, "card_id": CARD, "helper": "ring",
            "job_id": queued["job_id"]
        });
        let message = tool_error(&call(&app, &read, tool, args).await);
        assert!(message.contains("read-only"), "{tool}: {message}");
        assert!(message.contains("nothing was changed"), "{tool}: {message}");
    }
    // The reads answer, and nothing was queued or cancelled.
    structured(&call(&app, &read, "list_printers", json!({})).await);
    let listed = structured(
        &call(
            &app,
            &read,
            "list_print_jobs",
            json!({ "printer_id": printer_id }),
        )
        .await,
    );
    assert_eq!(listed["jobs"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["jobs"][0]["status"], "queued");
}

#[tokio::test]
async fn mcp_print_slip_charges_the_import_class_and_the_general_tools_nothing() {
    let app = print_app(true).await;
    let (session, key, printer_id, _) =
        printer_user(&app, "rl-mcp@example.com", "198.51.100.76").await;
    // Their routes are General, so none of these drains the Import class (10 a minute).
    for _ in 0..12 {
        let args = json!({ "printer_id": 999_999, "job_id": 1 });
        for tool in ["list_print_jobs", "cancel_print_job", "print_test_page"] {
            let mut args = args.clone();
            if tool != "cancel_print_job" {
                args = json!({ "printer_id": 999_999 });
            }
            let message = tool_error(&call(&app, &key, tool, args).await);
            assert!(message.contains("not found"), "{tool}: {message}");
        }
    }
    let mut refused = None;
    for sent in 0..20 {
        let args = json!({ "printer_id": 999_999, "helper": "monarch" });
        let message = tool_error(&call(&app, &key, "print_slip", args).await);
        if message.contains("rate limited") {
            refused = Some((sent, message));
            break;
        }
        assert!(message.contains("printer not found"), "{message}");
    }
    let (sent, message) = refused.expect("the import class never limited the tool");
    assert!((10..14).contains(&sent), "refused after {sent}");
    assert!(message.contains("nothing was printed"), "{message}");
    // The REST slip print shares the empty bucket; the General tools still work.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/printers/{printer_id}/slips"),
            &session,
            json!({ "helper": "monarch" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    structured(
        &call(
            &app,
            &key,
            "print_test_page",
            json!({ "printer_id": printer_id }),
        )
        .await,
    );
}
