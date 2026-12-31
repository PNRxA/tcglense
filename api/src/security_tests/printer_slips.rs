//! Slips (`printers::slips`, `printers::print`'s slip core): the catalog, the
//! preview and the print route — the flag, the credentials (read-only key reads and
//! previews, never prints; a `tcgp_` device token is 401), ownership, every validation
//! refusal, the queue cap, the body cap, the rate classes, and that the device streams the
//! very raster the preview drew. A custom token's art: whose it is, what it refuses, and that
//! one that can't be loaded prints without it.

use base64::Engine;
use sea_orm::{ActiveModelTrait, IntoActiveModel};

use super::harness::*;
use super::printers::{PW, paired_printer, printer_app};
use crate::{
    catalog::images::ImageCache,
    entities::card,
    handlers::catalog::CardFaceImage,
    printers::{
        print::{SlipArtwork, SlipRender, render_slip},
        slips::{CustomSlipInput, SlipArtInput, SlipSpec, custom_slip},
    },
    state::AppState,
};

/// A card with an art crop already in the disk cache (so nothing is fetched). `id` must be
/// unique across tests: the image cache's directory is shared by the process. `shape` edits the
/// row, which starts single-faced with its art on the card itself.
pub(super) async fn seed_art(
    app: &TestApp,
    row: i32,
    id: &str,
    shape: impl FnOnce(card::Model) -> card::Model,
) {
    let model = shape(card::Model {
        external_id: id.into(),
        name: "Garruk's Packleader".into(),
        set_code: "m11".into(),
        collector_number: "174".into(),
        artist: Some("Nils Hamm".into()),
        image_art_crop: Some(art_url(id)),
        ..crate::test_support::card_model(row)
    });
    model
        .into_active_model()
        .insert(&app.state.db)
        .await
        .expect("card");
    image::GrayImage::from_fn(626, 457, |x, y| image::Luma([((x + y) % 256) as u8]))
        .save(art_file(app, id))
        .expect("png");
}

pub(super) fn art_url(id: &str) -> String {
    format!("https://cards.scryfall.io/art_crop/{id}.png")
}

pub(super) fn art_file(app: &TestApp, id: &str) -> std::path::PathBuf {
    let dir = app.state.config.data_dir.join("images/mtg/art_crop");
    std::fs::create_dir_all(&dir).expect("dir");
    dir.join(format!("{id}.png"))
}

async fn key_of(app: &TestApp, session: &str, scope: &str) -> String {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            session,
            json!({ "name": "slips", "scope": scope }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    body["key"].as_str().expect("key").to_string()
}

async fn preview(app: &TestApp, credential: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", "/api/printers/slips/preview", credential, body),
    )
    .await;
    (status, body)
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
            &format!("/api/printers/{printer_id}/slips"),
            credential,
            body,
        ),
    )
    .await;
    (status, body)
}

fn raster_of(body: &Value) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(body["raster"].as_str().expect("raster"))
        .expect("base64")
}

#[tokio::test]
async fn the_catalog_lists_every_helper_and_the_custom_limits_and_is_not_swallowed_by_id() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-catalog@example.com", PW).await;
    let read = key_of(&app, &session, "read").await;
    for credential in [&session, &read] {
        let (status, headers, body) =
            send(&app, get_with_bearer("/api/printers/slips", credential)).await;
        // A `{id}` match would be a 405 (no GET on `/api/printers/{id}`) or a path error.
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(cache_control(&headers), Some("no-store"));
        let ids: Vec<&str> = body["helpers"]
            .as_array()
            .expect("helpers")
            .iter()
            .filter_map(|h| h["id"].as_str())
            .collect();
        assert_eq!(
            ids,
            [
                "monarch",
                "initiative",
                "day_night",
                "citys_blessing",
                "ring"
            ]
        );
        assert_eq!(body["helpers"][0]["name"], "The Monarch");
        assert!(body["helpers"][0]["summary"].is_string());
        assert_eq!(
            body["custom"],
            json!({ "name_max": 60, "type_line_max": 60, "text_max": 500, "pt_max": 4 })
        );
    }
    let (status, _, _) = send(&app, get("/api/printers/slips")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_key_previews_and_prints_a_helper_and_a_custom_token_the_device_streams_the_preview() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-print@example.com", PW).await;
    let key = key_of(&app, &session, "read_write").await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.80").await;

    // A helper: preview, then print — the job carries no card and the helper's name.
    let (status, shown) = preview(&app, &key, json!({ "helper": "monarch" })).await;
    assert_eq!(status, StatusCode::OK, "{shown:?}");
    assert_eq!(shown["title"], "The Monarch");
    assert_eq!(shown["width"], json!(384));
    let height = shown["height"].as_u64().expect("height") as usize;
    let previewed = raster_of(&shown);
    assert_eq!(previewed.len(), 48 * height);
    assert_eq!(shown["render"]["layout"], "regular");
    assert_eq!(shown["render"]["art_slots"], json!(0));
    assert_eq!(shown["render"]["missing_art"], json!(0));

    let (status, printed) = print(
        &app,
        &key,
        printer_id,
        json!({ "helper": "monarch", "copies": 3 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{printed:?}");
    assert_eq!(printed["job"]["status"], "queued");
    assert_eq!(printed["job"]["card_id"], Value::Null);
    assert_eq!(printed["job"]["title"], "The Monarch");
    assert_eq!(printed["job"]["copies"], json!(3));
    assert_eq!(printed["job"]["height"], json!(height));
    assert_eq!(printed["render"]["art_slots"], json!(0));

    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/printers/device/jobs/next", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["job"]["copies"], json!(3));
    let uri = format!("/api/printers/device/jobs/{}/raster", body["job"]["id"]);
    let (status, _, bytes) = send_bytes(&app, get_with_bearer(&uri, &token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes.to_vec(), previewed);

    // Day / Night prints both sides: taller than one.
    let (_, both) = preview(&app, &key, json!({ "helper": "day_night" })).await;
    assert!(both["height"].as_u64() > shown["height"].as_u64());

    // A custom token, from a session too; copies default to 1; the P/T box adds height.
    let beast = json!({
        "custom": {
            "name": "Beast",
            "type_line": "Token Creature — Beast",
            "text": "Trample",
            "power": "3",
            "toughness": "3",
        }
    });
    let (status, custom) = preview(&app, &session, beast.clone()).await;
    assert_eq!(status, StatusCode::OK, "{custom:?}");
    assert_eq!(custom["title"], "Beast");
    let (status, printed) = print(&app, &session, printer_id, beast).await;
    assert_eq!(status, StatusCode::CREATED, "{printed:?}");
    assert_eq!(printed["job"]["title"], "Beast");
    assert_eq!(printed["job"]["copies"], json!(1));
    assert_eq!(printed["job"]["card_id"], Value::Null);
    assert_eq!(printed["job"]["height"], custom["height"]);
    let (_, plain) = preview(
        &app,
        &session,
        json!({ "custom": { "name": "Beast", "type_line": "Token Creature — Beast",
                            "text": "Trample" } }),
    )
    .await;
    assert!(custom["height"].as_u64() > plain["height"].as_u64());
}

#[tokio::test]
async fn a_read_only_key_reads_and_previews_but_printing_is_403() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-ro@example.com", PW).await;
    let key = key_of(&app, &session, "read").await;
    let (printer_id, _) = paired_printer(&app, &session, "198.51.100.81").await;
    assert_eq!(
        send(&app, get_with_bearer("/api/printers/slips", &key))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        preview(&app, &key, json!({ "helper": "ring" })).await.0,
        StatusCode::OK
    );
    let (status, body) = print(&app, &key, printer_id, json!({ "helper": "ring" })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "read_only_credential");
    let (_, _, jobs) = send(
        &app,
        get_with_bearer(&format!("/api/printers/{printer_id}/jobs"), &session),
    )
    .await;
    assert_eq!(jobs["jobs"], json!([]));
}

#[tokio::test]
async fn no_credential_and_a_printer_token_are_401() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-401@example.com", PW).await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.82").await;
    let body = json!({ "helper": "monarch" });
    let print_path = format!("/api/printers/{printer_id}/slips");
    assert_eq!(
        send(&app, get("/api/printers/slips")).await.0,
        StatusCode::UNAUTHORIZED
    );
    for path in ["/api/printers/slips/preview", print_path.as_str()] {
        let (status, _, _) = send(&app, json_post(path, body.clone())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        let (status, _, _) = send(&app, json_with_bearer("POST", path, &token, body.clone())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let (status, _, _) = send(&app, get_with_bearer("/api/printers/slips", &token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn every_bad_slip_is_422_and_a_foreign_printer_404_before_anything_queues() {
    let app = printer_app().await;
    let (alice, _) = register(&app, "slips-alice@example.com", PW).await;
    let (mallory, _) = register(&app, "slips-mallory@example.com", PW).await;
    let (printer_id, _) = paired_printer(&app, &alice, "198.51.100.83").await;

    let bad = [
        json!({}),
        json!({ "helper": "monarch", "custom": { "name": "Beast" } }),
        json!({ "helper": "dungeon" }),
        json!({ "helper": "" }),
        json!({ "custom": { "name": "" } }),
        json!({ "custom": { "name": "  \u{202E} " } }),
        json!({ "custom": { "name": "n".repeat(61) } }),
        json!({ "custom": { "name": "Beast", "type_line": "t".repeat(61) } }),
        json!({ "custom": { "name": "Beast", "text": "x".repeat(501) } }),
        json!({ "custom": { "name": "Beast", "power": "3" } }),
        json!({ "custom": { "name": "Beast", "toughness": "3" } }),
        json!({ "custom": { "name": "Beast", "power": "12345", "toughness": "1" } }),
        json!({ "custom": { "name": "Beast", "power": "1 2", "toughness": "1" } }),
        // Within every bound, but hundreds of paragraphs: too long for one strip.
        json!({ "custom": { "name": "Tall", "text": "a\n".repeat(250) } }),
        // A brace body longer than 5 characters (would print as a label wider than the strip).
        json!({ "custom": { "name": "Beast", "text": format!("{{{}}}", "W".repeat(40)) } }),
        // A character the printer's font can't draw (would print as a box).
        json!({ "custom": { "name": "Cat 猫" } }),
        json!({ "custom": { "name": "Beast", "power": "1\t2", "toughness": "1" } }),
    ];
    // Every refusal through the preview (General class); a sample through the print, which
    // shares the core's validation — kept under its Import class's 10 a minute.
    for (index, body) in bad.iter().enumerate() {
        let (status, answer) = preview(&app, &alice, body.clone()).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body} {answer:?}"
        );
        if [0, 1, 2, 9, 13].contains(&index) {
            let (status, answer) = print(&app, &alice, printer_id, body.clone()).await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{body} {answer:?}"
            );
        }
    }
    let (_, answer) = preview(&app, &alice, json!({ "helper": "dungeon" })).await;
    assert!(
        answer.to_string().contains("citys_blessing"),
        "the valid ids are listed: {answer:?}"
    );
    let (_, answer) = preview(
        &app,
        &alice,
        json!({ "custom": { "name": "T", "text": "a\n".repeat(250) } }),
    )
    .await;
    assert!(answer.to_string().contains("too long"), "{answer:?}");
    for copies in [0, 11] {
        let (status, _) = print(
            &app,
            &alice,
            printer_id,
            json!({ "helper": "monarch", "copies": copies }),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "copies {copies}");
    }
    // Another account's printer and an unknown one are 404 (a valid slip).
    for printer in [printer_id, 999_999] {
        let (status, body) = print(&app, &mallory, printer, json!({ "helper": "monarch" })).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
        assert!(body.to_string().contains("printer not found"));
    }
    // A foreign printer is 404 before any render: a slip that passes the shape checks but is
    // too long to render is still the printer's 404, never the render's 422.
    let (status, body) = print(
        &app,
        &mallory,
        printer_id,
        json!({ "custom": { "name": "Tall", "text": "a\n".repeat(250) } }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert!(body.to_string().contains("printer not found"), "{body:?}");
    let (_, answer) = preview(&app, &alice, json!({ "custom": { "name": "Cat 猫" } })).await;
    assert!(answer.to_string().contains("U+732B"), "{answer:?}");
    let (_, answer) = preview(
        &app,
        &alice,
        json!({ "custom": { "name": "B", "text": "Pay {twelve}." } }),
    )
    .await;
    assert!(
        answer.to_string().contains("unsupported symbol {twelve}"),
        "{answer:?}"
    );
    // The order is pinned: the body's shape first (a bad slip on a foreign printer is 422),
    // then the printer.
    let (status, _) = print(&app, &mallory, printer_id, json!({})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (_, _, jobs) = send(
        &app,
        get_with_bearer(&format!("/api/printers/{printer_id}/jobs"), &alice),
    )
    .await;
    assert_eq!(jobs["jobs"], json!([]));
}

#[tokio::test]
async fn the_body_cap_and_the_queue_cap_hold() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-caps@example.com", PW).await;
    let (printer_id, _) = paired_printer(&app, &session, "198.51.100.84").await;
    // Past the 4 KiB small-body cap: refused before the JSON is read.
    let huge = json!({ "custom": { "name": "Beast", "text": "x".repeat(5000) } });
    let (status, _) = preview(&app, &session, huge.clone()).await;
    assert!(
        status.is_client_error() && status != StatusCode::UNPROCESSABLE_ENTITY,
        "{status}"
    );
    let (status, _) = print(&app, &session, printer_id, huge).await;
    assert!(
        status.is_client_error() && status != StatusCode::UNPROCESSABLE_ENTITY,
        "{status}"
    );

    // The shared 20-job cap: queued through the raw route (the print route's own Import
    // bucket is 10 a minute), then the slip print is the 21st.
    for _ in 0..20 {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "POST",
                &format!("/api/printers/{printer_id}/jobs"),
                &session,
                super::printer_jobs::job_body(1),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let (status, body) = print(&app, &session, printer_id, json!({ "helper": "ring" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert!(body.to_string().contains("20 jobs"), "{body:?}");
}

#[tokio::test]
async fn the_print_is_the_import_class_and_the_preview_is_not() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-rl@example.com", PW).await;
    // Unknown printer: each call spends a unit and stops at the 404 — until the Import class
    // (10 a minute) refuses.
    let mut refused = None;
    for sent in 0..20 {
        let (status, _) = print(&app, &session, 999_999, json!({ "helper": "monarch" })).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            refused = Some(sent);
            break;
        }
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let sent = refused.expect("the import class never limited the slip print");
    assert!((10..14).contains(&sent), "refused after {sent}");
    // The preview rides General (not the emptied Import bucket, nor Analytics' 30 a minute).
    for _ in 0..35 {
        let (status, body) = preview(&app, &session, json!({ "helper": "initiative" })).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
    }
}

#[tokio::test]
async fn with_the_flag_off_the_slip_routes_do_not_exist() {
    let app = test_app().await;
    let (session, _) = register(&app, "slips-off@example.com", PW).await;
    for (method, path) in [
        ("GET", "/api/printers/slips"),
        ("POST", "/api/printers/slips/preview"),
        ("POST", "/api/printers/1/slips"),
    ] {
        let (status, _, body) = send(
            &app,
            json_with_bearer(method, path, &session, json!({ "helper": "monarch" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
        assert!(!body.to_string().contains("printer"), "{body:?}");
    }
}

fn with_art(card_id: &str) -> Value {
    json!({ "custom": {
        "name": "Beast", "text": "Trample", "art": { "game": "mtg", "card_id": card_id }
    } })
}

#[tokio::test]
async fn a_custom_token_prints_the_chosen_cards_art_and_the_device_streams_the_preview() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-art@example.com", PW).await;
    let read = key_of(&app, &session, "read").await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.90").await;
    seed_art(&app, 910_001, "slip-art-one", |card| card).await;
    // A card whose faces have their own images and which has none itself: its front face's.
    seed_art(&app, 910_002, "slip-art-dfc", |card| card::Model {
        image_art_crop: None,
        layout: Some("double_faced_token".into()),
        card_faces: Some(
            json!([
                { "name": "Front", "image_art_crop": art_url("slip-art-dfc") },
                { "name": "Back", "image_art_crop": art_url("slip-art-back") }
            ])
            .to_string(),
        ),
        ..card
    })
    .await;

    let (_, plain) = preview(
        &app,
        &read,
        json!({ "custom": { "name": "Beast", "text": "Trample" } }),
    )
    .await;
    let mut rasters = Vec::new();
    for id in ["slip-art-one", "slip-art-dfc"] {
        let (status, shown) = preview(&app, &read, with_art(id)).await;
        assert_eq!(status, StatusCode::OK, "{shown:?}");
        assert_eq!(shown["title"], "Beast");
        assert_eq!(shown["render"]["art_slots"], json!(1), "{id}");
        assert_eq!(shown["render"]["missing_art"], json!(0), "{id}");
        let taller = shown["height"].as_u64().unwrap() - plain["height"].as_u64().unwrap();
        assert!((250..350).contains(&taller), "{id}: {taller}");
        rasters.push(raster_of(&shown));
    }
    assert_eq!(rasters[0], rasters[1], "the same picture, the same credit");

    let mut body = with_art("slip-art-one");
    // The game is the default one when left out.
    body["custom"]["art"]
        .as_object_mut()
        .unwrap()
        .remove("game");
    let (status, printed) = print(&app, &session, printer_id, body).await;
    assert_eq!(status, StatusCode::CREATED, "{printed:?}");
    assert_eq!(printed["render"]["missing_art"], json!(0));
    // It is a slip, not a print of that card.
    assert_eq!(printed["job"]["card_id"], Value::Null);
    let (_, streamed) = super::printer_print::device_takes(&app, &token).await;
    assert_eq!(streamed, rasters[0]);
}

#[tokio::test]
async fn art_that_cannot_be_loaded_prints_without_it_and_is_not_credited() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-noart@example.com", PW).await;
    seed_art(&app, 910_003, "slip-art-broken", |card| card).await;
    std::fs::write(art_file(&app, "slip-art-broken"), b"not an image").expect("broken");
    let (status, shown) = preview(&app, &session, with_art("slip-art-broken")).await;
    assert_eq!(status, StatusCode::OK, "{shown:?}");
    assert_eq!(shown["render"]["art_slots"], json!(1));
    assert_eq!(shown["render"]["missing_art"], json!(1));
    let (_, plain) = preview(
        &app,
        &session,
        json!({ "custom": { "name": "Beast", "text": "Trample" } }),
    )
    .await;
    assert_eq!(shown["raster"], plain["raster"]);
}

#[tokio::test]
async fn bad_art_is_refused_in_order_and_queues_nothing() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-badart@example.com", PW).await;
    let (printer_id, _) = paired_printer(&app, &session, "198.51.100.91").await;
    seed_art(&app, 910_004, "slip-art-none", |card| card::Model {
        image_art_crop: None,
        ..card
    })
    .await;
    let mut other_game = with_art("slip-art-none");
    other_game["custom"]["art"]["game"] = json!("chess");
    for (body, status, said) in [
        (with_art(" "), 422, "card_id must be 1 to 64 characters"),
        (with_art(&"x".repeat(65)), 422, "1 to 64 characters"),
        (with_art("slip-art-unknown"), 404, "card 'slip-art-unknown'"),
        (other_game, 404, "chess"),
        (
            with_art("slip-art-none"),
            422,
            "Garruk's Packleader (M11 #174) has no art",
        ),
    ] {
        for answer in [
            preview(&app, &session, body.clone()).await,
            print(&app, &session, printer_id, body.clone()).await,
        ] {
            assert_eq!(answer.0.as_u16(), status, "{body} {:?}", answer.1);
            assert!(
                answer.1.to_string().contains(said),
                "{said}: {:?}",
                answer.1
            );
        }
    }
    // The printer before the art's card, the shape before the printer.
    let (status, body) = print(&app, &session, 999_999, with_art("slip-art-unknown")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.to_string().contains("printer not found"), "{body:?}");
    let (status, _) = print(&app, &session, 999_999, with_art("")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, _, jobs) = send(
        &app,
        get_with_bearer(&format!("/api/printers/{printer_id}/jobs"), &session),
    )
    .await;
    assert_eq!(jobs["jobs"], json!([]));
}

/// Everything the two cards print is the same but for the credit: whoever painted the picture.
#[tokio::test]
async fn the_artist_is_printed_and_of_two_faces_only_the_front_ones() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-artist@example.com", PW).await;
    let faces = json!([
        { "name": "Front", "image_art_crop": art_url("slip-artist-dfc") },
        { "name": "Back", "image_art_crop": art_url("slip-artist-back") }
    ]);
    let double = |card: card::Model, layout: &str| card::Model {
        artist: Some("Nils Hamm & Rebecca Guay".into()),
        artist_ids: Some("one,two".into()),
        layout: Some(layout.into()),
        ..card
    };
    seed_art(&app, 910_030, "slip-artist-hamm", |card| card).await;
    seed_art(&app, 910_031, "slip-artist-guay", |card| card::Model {
        artist: Some("Rebecca Guay".into()),
        ..card
    })
    .await;
    seed_art(&app, 910_032, "slip-artist-dfc", |card| card::Model {
        image_art_crop: None,
        card_faces: Some(faces.to_string()),
        ..double(card, "transform")
    })
    .await;
    seed_art(&app, 910_033, "slip-artist-split", |card| {
        double(card, "split")
    })
    .await;
    let mut rasters = Vec::new();
    for id in ["hamm", "guay", "dfc", "split"] {
        let (status, shown) = preview(&app, &session, with_art(&format!("slip-artist-{id}"))).await;
        assert_eq!(status, StatusCode::OK, "{shown:?}");
        assert_eq!(shown["render"]["missing_art"], json!(0), "{id}");
        rasters.push(raster_of(&shown));
    }
    let [hamm, guay, dfc, split] = &rasters[..] else {
        panic!("four previews");
    };
    assert_ne!(hamm, guay, "the credit prints");
    // Transform: the front face's picture is its artist's alone. A split card's two artists
    // share the one picture printed.
    assert_eq!(dfc, hamm);
    assert_ne!(split, hamm);
}

/// A state whose image cache keeps nothing (`CDN_MODE`), and a loopback provider that answers
/// each request with the next of `answers` (the last one from then on), counted.
async fn passthrough(
    answers: Vec<(StatusCode, Vec<u8>)>,
) -> (
    AppState,
    std::net::SocketAddr,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let router = axum::Router::new().fallback(move || {
        let n = counter
            .fetch_add(1, Ordering::SeqCst)
            .min(answers.len() - 1);
        let answer = answers[n].clone();
        async move { answer }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await });
    let mut state = test_state().await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    state.images = Arc::new(ImageCache::new(std::env::temp_dir(), client, true));
    (state, addr, hits)
}

fn a_picture() -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::GrayImage::from_fn(626, 457, |x, y| image::Luma([((x + y) % 256) as u8]))
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("png");
    png.into_inner()
}

/// The render as a preview runs it, once the row (whose URL the allow-list would hold to the
/// provider's hosts) has been read.
async fn preview_of(state: &AppState, card_id: &str, url: &str) -> SlipRender {
    let spec = SlipSpec::Custom(
        custom_slip(CustomSlipInput {
            name: "Beast",
            type_line: None,
            text: None,
            power: None,
            toughness: None,
            art: Some(SlipArtInput {
                game: "mtg",
                card_id,
            }),
        })
        .expect("valid"),
    );
    let art = SlipArtwork {
        game: "mtg".into(),
        card: crate::test_support::card_model(1),
        image: CardFaceImage::art_crop_at(card_id, url),
    };
    render_slip(state, &spec, Some(art)).await.expect("renders")
}

#[tokio::test]
async fn previews_of_one_card_fetch_its_crop_once_where_the_image_cache_keeps_nothing() {
    use std::sync::atomic::Ordering;
    let (state, addr, hits) = passthrough(vec![(StatusCode::OK, a_picture())]).await;
    let url = format!("http://{addr}/crop.png?1");
    let first = preview_of(&state, "memo-one", &url).await;
    let second = preview_of(&state, "memo-one", &url).await;
    assert_eq!((first.print.art_slots, first.print.missing_art), (1, 0));
    assert_eq!(first.print.raster, second.print.raster);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    // A new version of the image is a new picture.
    preview_of(&state, "memo-one", &format!("http://{addr}/crop.png?2")).await;
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_crop_that_failed_is_asked_for_again() {
    use std::sync::atomic::Ordering;
    let (state, addr, hits) = passthrough(vec![
        (StatusCode::BAD_GATEWAY, Vec::new()),
        (StatusCode::OK, b"not an image".to_vec()),
        (StatusCode::OK, a_picture()),
    ])
    .await;
    let url = format!("http://{addr}/crop.png");
    for (missing, asked) in [(1, 1), (1, 2), (0, 3), (0, 3)] {
        let shown = preview_of(&state, "memo-failed", &url).await;
        assert_eq!(shown.print.missing_art, missing);
        assert_eq!(hits.load(Ordering::SeqCst), asked);
    }
}

/// An older copy served because its refresh failed prints, but the next preview looks again.
#[tokio::test]
async fn a_stale_copy_of_the_art_is_not_kept() {
    let app = printer_app().await;
    let (session, _) = register(&app, "slips-stale@example.com", PW).await;
    let id = "slip-art-stale";
    // Newer than any file written now.
    let url = format!("{}?4102444800", art_url(id));
    seed_art(&app, 910_040, id, |card| card::Model {
        image_art_crop: Some(url.clone()),
        ..card
    })
    .await;
    let images = &app.state.images;
    images.seed_failed_refresh("mtg", "art_crop", id, &url);
    let (_, old) = preview(&app, &session, with_art(id)).await;
    assert_eq!(old["render"]["missing_art"], json!(0), "{old:?}");
    image::GrayImage::from_pixel(626, 457, image::Luma([90]))
        .save(art_file(&app, id))
        .expect("png");
    let (_, new) = preview(&app, &session, with_art(id)).await;
    assert_ne!(old["raster"], new["raster"]);
}
