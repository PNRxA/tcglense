//! What a card display shows (`CARD_DISPLAYS_ENABLED`): sending and clearing a card, the state
//! poll (the panel report, the version, the long poll and what wakes it), the raster read and
//! its refusals, acks, and the preview — which is byte for byte what the device streams.

use std::time::{Duration, Instant};

use base64::Engine;
use sea_orm::{ActiveModelTrait, Set};

use super::card_displays::{PANEL, PW, call, display_app, paired_display};
use super::harness::*;
use super::life_devices::reset_password;
use crate::entities::card;

/// Insert a card whose `large` image is already in the disk cache (so nothing is fetched): a
/// solid image of luminance `grey`. `id` must be unique across tests — the image cache's
/// directory and the render memo are shared by the process.
async fn seed_card(app: &TestApp, id: &str, grey: u8) {
    let row = crate::test_support::insert_card(&app.state.db, id).await;
    card::ActiveModel {
        id: Set(row),
        image_large: Set(Some(format!("https://cards.scryfall.io/large/{id}.png"))),
        ..Default::default()
    }
    .update(&app.state.db)
    .await
    .expect("image url");
    let dir = app.state.config.data_dir.join("images/mtg/large");
    std::fs::create_dir_all(&dir).expect("dir");
    image::GrayImage::from_pixel(60, 84, image::Luma([grey]))
        .save(dir.join(format!("{id}.png")))
        .expect("png");
}

fn card_path(id: i64) -> String {
    format!("/api/card-displays/{id}/card")
}

async fn send_card(app: &TestApp, session: &str, id: i64, card: &str) -> Value {
    let (status, body) = call(
        app,
        "PUT",
        &card_path(id),
        session,
        json!({ "game": "mtg", "card_id": card }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

/// The device's state poll, with `extra` query after the panel.
async fn poll(app: &TestApp, token: &str, extra: &str) -> Value {
    let uri = format!("/api/card-displays/device/state?{PANEL}{extra}");
    let (status, body) = call(app, "GET", &uri, token, json!(null)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

async fn raster(
    app: &TestApp,
    token: &str,
    version: &str,
    query: &str,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let uri = format!("/api/card-displays/device/frames/{version}/raster{query}");
    let (status, headers, bytes) = send_bytes(app, get_with_bearer(&uri, token)).await;
    (status, headers, bytes.to_vec())
}

async fn ack(app: &TestApp, token: &str, version: &str, body: Value) -> StatusCode {
    let uri = format!("/api/card-displays/device/frames/{version}/ack");
    call(app, "POST", &uri, token, body).await.0
}

async fn info(app: &TestApp, session: &str) -> Value {
    let (status, list) = call(app, "GET", "/api/card-displays", session, json!(null)).await;
    assert_eq!(status, StatusCode::OK);
    list["displays"][0].clone()
}

fn version(state: &Value) -> String {
    let version = state["version"].as_str().expect("version");
    assert_eq!(version.len(), 16);
    version.to_string()
}

#[tokio::test]
async fn a_sent_card_is_polled_fetched_and_acknowledged() {
    let app = display_app().await;
    seed_card(&app, "cdf-happy", 0).await;
    let (session, _) = register(&app, "cdf-happy@example.com", PW).await;
    let (id, token) = paired_display(&app, &session, "198.51.105.1").await;

    let idle = poll(&app, &token, "&battery=81").await;
    assert_eq!(idle["frame"], json!(null));
    assert_eq!(idle["next_check_seconds"], json!(900));
    let polled = info(&app, &session).await;
    assert_eq!(polled["online"], json!(true));
    assert_eq!(polled["battery_percent"], json!(81));
    assert_eq!(
        polled["panel"],
        json!({ "width": 800, "height": 480, "bits": 1, "rotation": 90 })
    );
    assert_eq!(polled["current"], json!(null));

    let sent = send_card(&app, &session, id, "cdf-happy").await;
    let current = &sent["current"];
    assert_eq!(current["game"], "mtg");
    assert_eq!(current["card_id"], "cdf-happy");
    assert_eq!(current["face"], json!(0));
    assert_eq!(current["name"], "Card cdf-happy");
    assert_eq!(current["set_code"], "tst");
    assert_eq!(current["collector_number"], "1");
    assert!(current["sent_at"].is_string());
    assert_eq!(sent["shown"], json!(null));

    let state = poll(&app, &token, &format!("&have={}", version(&idle))).await;
    assert_ne!(state["version"], idle["version"]);
    assert_eq!(state["version"], current["version"]);
    assert_eq!(
        state["frame"],
        json!({ "width": 800, "height": 480, "bits": 1, "size": 48_000 })
    );
    let version = version(&state);

    let (status, headers, whole) = raster(&app, &token, &version, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type(&headers), Some("application/octet-stream"));
    assert_eq!(headers.get("content-length").unwrap(), "48000");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(whole.len(), 48_000);
    // A black 5:7 card upright on 480 × 800: 480 × 672, so 64 white rows above and below —
    // turned clockwise, 64 white columns (8 bytes) at each end of every native row.
    for row in whole.chunks(100) {
        assert!(row[..8].iter().chain(&row[92..]).all(|b| *b == 0));
        assert!(row[8..92].iter().all(|b| *b == 0xFF));
    }

    // Chunked, the way firmware reads it.
    let mut chunked = Vec::new();
    while chunked.len() < whole.len() {
        let query = format!("?offset={}", chunked.len());
        let (status, _, chunk) = raster(&app, &token, &version, &query).await;
        assert_eq!(status, StatusCode::OK);
        assert!(chunk.len() <= 16_384);
        chunked.extend(chunk);
    }
    assert_eq!(chunked, whole);
    let (_, _, bounded) = raster(&app, &token, &version, "?limit=99999").await;
    assert_eq!(bounded.len(), 16_384);
    let (status, headers, _) = raster(&app, &token, &version, "?offset=48000").await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(headers.get("content-range").unwrap(), "bytes */48000");

    // The preview is the same raster.
    let (status, preview) = call(
        &app,
        "GET",
        &format!("/api/card-displays/{id}/preview"),
        &session,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(preview["raster"].as_str().unwrap())
            .unwrap(),
        whole
    );
    for (field, value) in [
        ("width", 800),
        ("height", 480),
        ("bits", 1),
        ("rotation", 90),
        ("upright_width", 480),
        ("upright_height", 800),
    ] {
        assert_eq!(preview[field], json!(value), "{field}");
    }

    // Acks: bad bodies refused, a stale one accepted but not recorded, the current one is.
    for bad in [
        json!({ "status": "printed" }),
        json!({ "status": "failed", "detail": "x".repeat(201) }),
    ] {
        assert_eq!(
            ack(&app, &token, &version, bad).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let stale = "0123456789abcdef";
    assert_eq!(
        ack(&app, &token, stale, json!({ "status": "shown" })).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(info(&app, &session).await["shown"], json!(null));
    let failed = json!({ "status": "failed", "detail": "panel busy" });
    assert_eq!(
        ack(&app, &token, &version, failed).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(info(&app, &session).await["shown"]["detail"], "panel busy");
    for _ in 0..2 {
        assert_eq!(
            ack(&app, &token, &version, json!({ "status": "shown" })).await,
            StatusCode::NO_CONTENT
        );
    }
    let shown = info(&app, &session).await;
    assert_eq!(shown["shown"]["version"], shown["current"]["version"]);
    assert_eq!(shown["shown"]["status"], "shown");
    assert_eq!(shown["shown"]["detail"], json!(null));
}

#[tokio::test]
async fn the_latest_card_wins_and_a_clear_is_a_version_of_its_own() {
    let app = display_app().await;
    seed_card(&app, "cdf-first", 0).await;
    seed_card(&app, "cdf-second", 255).await;
    let (session, _) = register(&app, "cdf-latest@example.com", PW).await;
    let (id, token) = paired_display(&app, &session, "198.51.105.2").await;

    // Two cards sent while it sleeps: it only ever learns of the second.
    send_card(&app, &session, id, "cdf-first").await;
    let first = version(&poll(&app, &token, "").await);
    send_card(&app, &session, id, "cdf-second").await;
    let second = version(&poll(&app, &token, "").await);
    assert_ne!(first, second);
    assert_eq!(
        raster(&app, &token, &first, "").await.0,
        StatusCode::NOT_FOUND
    );
    let (status, _, white) = raster(&app, &token, &second, "").await;
    assert_eq!(status, StatusCode::OK);
    assert!(white.iter().all(|b| *b == 0));

    // Sending the same card again is a new version (it asks for a redraw).
    send_card(&app, &session, id, "cdf-second").await;
    let again = version(&poll(&app, &token, "").await);
    assert_ne!(second, again);

    // A panel change is one too, and the frame follows the panel.
    let uri = "/api/card-displays/device/state?width=300&height=401&bits=2";
    let (_, other) = call(&app, "GET", uri, &token, json!(null)).await;
    assert_ne!(version(&other), again);
    assert_eq!(
        other["frame"],
        json!({ "width": 300, "height": 401, "bits": 2, "size": 75 * 401 })
    );
    let (_, _, bytes) = raster(&app, &token, &version(&other), "").await;
    assert_eq!(bytes.len(), 75 * 401);

    let (status, cleared) = call(&app, "DELETE", &card_path(id), &session, json!(null)).await;
    assert_eq!(status, StatusCode::OK, "{cleared:?}");
    assert_eq!(cleared["current"], json!(null));
    let empty = poll(&app, &token, "").await;
    assert_eq!(empty["frame"], json!(null));
    assert_ne!(version(&empty), again);
    assert_eq!(
        raster(&app, &token, &version(&empty), "").await.0,
        StatusCode::NOT_FOUND
    );
    // Clearing again changes nothing.
    let (status, _) = call(&app, "DELETE", &card_path(id), &session, json!(null)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(version(&poll(&app, &token, "").await), version(&empty));
}

#[tokio::test]
async fn a_bad_panel_is_422_and_a_bad_battery_is_ignored() {
    let app = display_app().await;
    let (session, _) = register(&app, "cdf-panel@example.com", PW).await;
    let (_, token) = paired_display(&app, &session, "198.51.105.3").await;
    for query in [
        "",
        "height=480&bits=1",
        "width=800&bits=1",
        "width=800&height=480",
        "width=63&height=480&bits=1",
        "width=1601&height=480&bits=1",
        "width=1600&height=1600&bits=1",
        "width=wide&height=480&bits=1",
        "width=800&height=480&bits=4",
        "width=800&height=480&bits=1&rotation=45",
        "width=800&height=480&bits=1&rotation=up",
    ] {
        let uri = format!("/api/card-displays/device/state?{query}");
        assert_eq!(
            call(&app, "GET", &uri, &token, json!(null)).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{query}"
        );
    }
    let before = info(&app, &session).await;
    assert_eq!(before["panel"], json!(null));
    assert_eq!(
        before["last_seen_at"],
        json!(null),
        "a refused poll is not a check-in"
    );
    poll(&app, &token, "&battery=40").await;
    for ignored in ["&battery=101", "&battery=-1", "&battery=full", ""] {
        poll(&app, &token, ignored).await;
        assert_eq!(
            info(&app, &session).await["battery_percent"],
            json!(40),
            "{ignored}"
        );
    }
}

#[tokio::test]
async fn a_send_is_refused_for_a_bad_card_face_or_image() {
    let app = display_app().await;
    seed_card(&app, "cdf-faces", 128).await;
    crate::test_support::insert_card(&app.state.db, "cdf-imageless").await;
    let (session, _) = register(&app, "cdf-refuse@example.com", PW).await;
    let (id, token) = paired_display(&app, &session, "198.51.105.4").await;
    let idle = version(&poll(&app, &token, "").await);

    for (body, status) in [
        (
            json!({ "game": "mtg", "card_id": "nope" }),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({ "game": "nope", "card_id": "cdf-faces" }),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({ "game": "mtg", "card_id": " " }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "card_id": "cdf-faces" }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "game": "mtg", "card_id": "cdf-faces", "face": 1 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "game": "mtg", "card_id": "cdf-faces", "face": -1 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (answered, answer) = call(&app, "PUT", &card_path(id), &session, body.clone()).await;
        assert_eq!(answered, status, "{body}: {answer:?}");
        assert!(answer.get("code").is_none(), "{body}: {answer:?}");
    }
    let imageless = json!({ "game": "mtg", "card_id": "cdf-imageless" });
    let (status, answer) = call(&app, "PUT", &card_path(id), &session, imageless).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(answer["code"], "no_image");
    assert_eq!(version(&poll(&app, &token, "").await), idle);
}

#[tokio::test]
async fn an_image_that_cannot_be_had_is_a_503_and_never_remembered() {
    let app = display_app().await;
    seed_card(&app, "cdf-gone", 0).await;
    let file = app
        .state
        .config
        .data_dir
        .join("images/mtg/large/cdf-gone.png");
    let png = std::fs::read(&file).unwrap();
    let (session, _) = register(&app, "cdf-gone@example.com", PW).await;
    let (id, token) = paired_display(&app, &session, "198.51.105.5").await;
    let preview = format!("/api/card-displays/{id}/preview");
    let (status, _) = call(&app, "GET", &preview, &session, json!(null)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "nothing to show yet");

    send_card(&app, &session, id, "cdf-gone").await;
    let current = version(&poll(&app, &token, "").await);
    // Bytes that don't decode.
    std::fs::write(&file, b"not an image").unwrap();
    for _ in 0..2 {
        assert_eq!(
            raster(&app, &token, &current, "").await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        let (status, _) = call(&app, "GET", &preview, &session, json!(null)).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }
    // Refused upstream (remembered by the image cache, so nothing is fetched).
    std::fs::remove_file(&file).unwrap();
    let url = "https://cards.scryfall.io/large/cdf-gone.png";
    app.state
        .images
        .seed_unavailable("mtg", "large", "cdf-gone", url);
    assert_eq!(
        raster(&app, &token, &current, "").await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    // Back again: the same version now draws.
    std::fs::write(&file, png).unwrap();
    assert_eq!(raster(&app, &token, &current, "").await.0, StatusCode::OK);

    // The catalog dropping the card is "not now" to the device, never a 404 (which would tell
    // it to poll again for this very version); the page still names it by id.
    use sea_orm::EntityTrait;
    crate::entities::prelude::Card::delete_many()
        .exec(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        raster(&app, &token, &current, "").await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let listed = info(&app, &session).await;
    assert_eq!(listed["current"]["name"], "cdf-gone");
    assert_eq!(listed["current"]["set_code"], "");
}

#[tokio::test]
async fn a_raster_of_a_stale_image_is_served_but_never_pinned() {
    let app = display_app().await;
    let id = "cdf-stale";
    seed_card(&app, id, 0).await;
    let dir = app.state.config.data_dir.join("images/mtg/large");
    let file = dir.join(format!("{id}.png"));
    let url = format!("https://cards.scryfall.io/large/{id}.png?1700000000");
    use sea_orm::{EntityTrait, sea_query::Expr};
    crate::entities::prelude::Card::update_many()
        .col_expr(card::Column::ImageLarge, Expr::value(url.as_str()))
        .exec(&app.state.db)
        .await
        .unwrap();
    // The stored copy predates the URL's version, and refreshing it has just failed.
    let stamp = |secs| {
        let time = std::time::UNIX_EPOCH + Duration::from_secs(secs);
        let handle = std::fs::File::options().write(true).open(&file).unwrap();
        handle.set_modified(time).unwrap();
    };
    stamp(1_600_000_000);
    app.state
        .images
        .seed_failed_refresh("mtg", "large", id, &url);

    let (session, _) = register(&app, "cdf-stale@example.com", PW).await;
    let (display, token) = paired_display(&app, &session, "198.51.105.7").await;
    send_card(&app, &session, display, id).await;
    let current = version(&poll(&app, &token, "").await);
    let (status, _, old) = raster(&app, &token, &current, "").await;
    assert_eq!(status, StatusCode::OK, "an old image beats none");

    // The image cache recovers: the same version now draws the current image…
    app.state.images.forget_failures();
    image::GrayImage::from_pixel(60, 84, image::Luma([255]))
        .save(&file)
        .unwrap();
    stamp(1_700_000_000);
    let (status, _, new) = raster(&app, &token, &current, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(new, old, "the stale render was not kept");
    // …and that render is the one kept.
    std::fs::remove_file(&file).unwrap();
    app.state.images.seed_unavailable("mtg", "large", id, &url);
    let (status, _, kept) = raster(&app, &token, &current, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(kept, new);
}

#[tokio::test]
async fn a_preview_names_a_card_and_needs_no_check_in() {
    let app = display_app().await;
    seed_card(&app, "cdf-preview", 0).await;
    let (session, _) = register(&app, "cdf-preview@example.com", PW).await;
    let (id, _) = paired_display(&app, &session, "198.51.105.6").await;
    let preview = |query: &str| format!("/api/card-displays/{id}/preview{query}");
    let (status, body) = call(
        &app,
        "GET",
        &preview("?game=mtg&card_id=cdf-preview&face=0"),
        &session,
        json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    // The default panel.
    for (field, value) in [
        ("width", 480),
        ("height", 800),
        ("bits", 1),
        ("rotation", 0),
    ] {
        assert_eq!(body[field], json!(value), "{field}");
    }
    // It sends nothing.
    assert_eq!(info(&app, &session).await["current"], json!(null));
    for (query, status) in [
        ("?card_id=nope", StatusCode::NOT_FOUND),
        (
            "?card_id=cdf-preview&face=3",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        ("?face=0", StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        assert_eq!(
            call(&app, "GET", &preview(query), &session, json!(null))
                .await
                .0,
            status,
            "{query}"
        );
    }
}

fn spawn_poll(
    app: &TestApp,
    token: &str,
    have: &str,
) -> tokio::task::JoinHandle<(StatusCode, HeaderMap, Value)> {
    let router = app.router.clone();
    let uri = format!("/api/card-displays/device/state?{PANEL}&have={have}&wait=20");
    let token = token.to_string();
    tokio::spawn(async move { send(&router, get_with_bearer(&uri, &token)).await })
}

/// The poll's answer, asserting it was woken rather than found by the 5 s re-check.
async fn woken(
    poll: tokio::task::JoinHandle<(StatusCode, HeaderMap, Value)>,
    since: Instant,
) -> (StatusCode, Value) {
    let (status, _, body) = tokio::time::timeout(Duration::from_secs(10), poll)
        .await
        .expect("woken before the wait ran out")
        .expect("poll task");
    assert!(
        since.elapsed() < Duration::from_secs(3),
        "{:?}",
        since.elapsed()
    );
    (status, body)
}

#[tokio::test]
async fn the_long_poll_waits_on_its_own_version_and_wakes_on_send_clear_and_unpair() {
    let app = display_app().await;
    seed_card(&app, "cdf-poll", 0).await;
    let (session, _) = register(&app, "cdf-poll@example.com", PW).await;
    let (id, token) = paired_display(&app, &session, "198.51.105.7").await;

    let started = Instant::now();
    let idle = version(&poll(&app, &token, "&wait=25").await);
    poll(&app, &token, "&wait=25&have=0000000000000000").await;
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "answers at once"
    );
    // Unchanged for the whole wait: the same version, no sooner than asked.
    let started = Instant::now();
    let same = poll(&app, &token, &format!("&wait=1&have={idle}")).await;
    assert_eq!(version(&same), idle);
    assert!(started.elapsed() >= Duration::from_millis(900));

    let waiting = spawn_poll(&app, &token, &idle);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!waiting.is_finished());
    let started = Instant::now();
    send_card(&app, &session, id, "cdf-poll").await;
    let (status, sent) = woken(waiting, started).await;
    assert_eq!(status, StatusCode::OK);
    assert!(sent["frame"].is_object());

    let waiting = spawn_poll(&app, &token, &version(&sent));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    call(&app, "DELETE", &card_path(id), &session, json!(null)).await;
    let (status, cleared) = woken(waiting, started).await;
    assert_eq!((status, &cleared["frame"]), (StatusCode::OK, &json!(null)));

    let waiting = spawn_poll(&app, &token, &version(&cleared));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    let path = format!("/api/card-displays/{id}");
    call(&app, "DELETE", &path, &session, json!(null)).await;
    assert_eq!(woken(waiting, started).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_password_reset_ends_a_waiting_poll() {
    let app = display_app().await;
    let (session, _) = register(&app, "cdf-reset@example.com", PW).await;
    let (_, token) = paired_display(&app, &session, "198.51.105.8").await;
    let idle = version(&poll(&app, &token, "").await);
    let waiting = spawn_poll(&app, &token, &idle);
    tokio::time::sleep(Duration::from_millis(200)).await;
    reset_password(&app, "cdf-reset@example.com").await;
    let (status, _, _) = tokio::time::timeout(Duration::from_secs(4), waiting)
        .await
        .expect("woken before the first re-check")
        .expect("poll task");
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn previews_are_metered_as_analytics_and_sends_are_not() {
    let app = display_app().await;
    seed_card(&app, "cdf-meter", 0).await;
    let (session, _) = register(&app, "cdf-meter@example.com", PW).await;
    let (id, _) = paired_display(&app, &session, "198.51.105.9").await;
    send_card(&app, &session, id, "cdf-meter").await;
    let preview = format!("/api/card-displays/{id}/preview");
    let mut limited = false;
    for _ in 0..40 {
        let (status, _) = call(&app, "GET", &preview, &session, json!(null)).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited);
    send_card(&app, &session, id, "cdf-meter").await;
}
