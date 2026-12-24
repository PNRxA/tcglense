//! The thermal printers' print queue: enqueue validation (geometry, size, encoding, the
//! queue cap), the at-most-once claim, the TTL enforced in the claim itself, the raster
//! read (whole, chunked, 416), acks, cancel, and a printer reaching only its own jobs.

use base64::Engine;
use chrono::{Duration, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, sea_query::Expr};

use super::harness::*;
use super::printers::{PW, paired_printer, printer_app};
use crate::entities::{
    paired_device,
    prelude::{PairedDevice, PrintJob},
    print_job,
};

/// A deterministic raster of `height` rows.
fn raster(height: usize) -> Vec<u8> {
    (0..48 * height).map(|i| (i * 7 % 251) as u8).collect()
}

/// A valid enqueue body of `height` rows.
pub(super) fn job_body(height: usize) -> Value {
    json!({
        "title": "Treasure token",
        "card_id": "dummy-dmb-0001",
        "width": 384,
        "height": height,
        "copies": 2,
        "raster": base64::engine::general_purpose::STANDARD.encode(raster(height)),
    })
}

async fn enqueue(
    app: &TestApp,
    session: &str,
    printer_id: i64,
    body: Value,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/printers/{printer_id}/jobs"),
            session,
            body,
        ),
    )
    .await;
    (status, body)
}

async fn next(app: &TestApp, token: &str) -> Value {
    let (status, _, body) = send(
        app,
        get_with_bearer("/api/printers/device/jobs/next", token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["job"].clone()
}

async fn ack(app: &TestApp, token: &str, job_id: i64, body: Value) -> StatusCode {
    send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/printers/device/jobs/{job_id}/ack"),
            token,
            body,
        ),
    )
    .await
    .0
}

async fn jobs(app: &TestApp, session: &str, printer_id: i64) -> Value {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/printers/{printer_id}/jobs"), session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["jobs"].clone()
}

#[tokio::test]
async fn a_job_is_queued_claimed_once_streamed_and_acknowledged() {
    let app = printer_app().await;
    let (session, _) = register(&app, "jobs@example.com", PW).await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.80").await;

    let height = 620;
    let (status, job) = enqueue(&app, &session, printer_id, job_body(height)).await;
    assert_eq!(status, StatusCode::CREATED, "{job:?}");
    assert_eq!(job["status"], "queued");
    assert_eq!(job["copies"], json!(2));
    assert_eq!(job["height"], json!(620));
    assert_eq!(job["card_id"], json!("dummy-dmb-0001"));
    assert!(job.get("raster").is_none());
    let job_id = job["id"].as_i64().unwrap();

    // Claimed exactly once.
    let claimed = next(&app, &token).await;
    assert_eq!(
        claimed,
        json!({ "id": job_id, "width": 384, "height": 620, "size": 29760, "copies": 2 })
    );
    assert_eq!(next(&app, &token).await, Value::Null);
    assert_eq!(jobs(&app, &session, printer_id).await[0]["status"], "sent");

    // The whole raster, byte for byte, with a Content-Length.
    let uri = format!("/api/printers/device/jobs/{job_id}/raster");
    let (status, headers, bytes) = send_bytes(&app, get_with_bearer(&uri, &token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, raster(height));
    assert_eq!(content_type(&headers), Some("application/octet-stream"));
    assert_eq!(headers.get("content-length").unwrap(), "29760");
    assert!(cache_control(&headers).is_some_and(|v| v.contains("no-store")));

    // Chunked: the limit is capped at 16 KiB; the last chunk is the remainder.
    let mut streamed = Vec::new();
    let mut offset = 0;
    while offset < 29760 {
        let (status, headers, chunk) = send_bytes(
            &app,
            get_with_bearer(&format!("{uri}?offset={offset}&limit=100000"), &token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(chunk.len() <= 16384);
        assert_eq!(
            headers.get("content-length").unwrap(),
            &chunk.len().to_string()
        );
        offset += chunk.len();
        streamed.extend(chunk);
    }
    assert_eq!(streamed, raster(height));
    let (status, headers, _) = send_bytes(
        &app,
        get_with_bearer(&format!("{uri}?offset=29760"), &token),
    )
    .await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(headers.get("content-range").unwrap(), "bytes */29760");

    // Ack: a bad status is a 422, an over-long detail too; then printed, repeatable.
    assert_eq!(
        ack(&app, &token, job_id, json!({ "status": "lost" })).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        ack(
            &app,
            &token,
            job_id,
            json!({ "status": "printed", "detail": "d".repeat(201) })
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let done = json!({ "status": "printed", "detail": "ok" });
    assert_eq!(
        ack(&app, &token, job_id, done.clone()).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        ack(&app, &token, job_id, done).await,
        StatusCode::NO_CONTENT
    );
    // A different terminal status after the fact is not this job's state: 404.
    assert_eq!(
        ack(&app, &token, job_id, json!({ "status": "failed" })).await,
        StatusCode::NOT_FOUND
    );
    // The raster is dropped once the job is finished.
    let (status, _, _) = send_bytes(&app, get_with_bearer(&uri, &token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let stored = PrintJob::find_by_id(job_id as i32)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert!(stored.raster.is_none());

    let listed = jobs(&app, &session, printer_id).await;
    assert_eq!(listed[0]["status"], "printed");
    assert_eq!(listed[0]["detail"], "ok");
    assert!(listed[0]["finished_at"].is_string());
}

#[tokio::test]
async fn enqueue_validates_geometry_size_encoding_copies_title_and_the_queue_cap() {
    let app = printer_app().await;
    let (session, _) = register(&app, "validate@example.com", PW).await;
    let (printer_id, _) = paired_printer(&app, &session, "198.51.100.81").await;

    let with = |key: &str, value: Value| {
        let mut body = job_body(2);
        body[key] = value;
        body
    };
    for body in [
        with("width", json!(383)),
        with("width", json!(576)),
        with("height", json!(0)),
        with("height", json!(1601)),
        with("height", json!(3)),
        with("raster", json!("@@not-base64@@")),
        with(
            "raster",
            json!(base64::engine::general_purpose::STANDARD.encode([0u8; 97])),
        ),
        with("copies", json!(0)),
        with("copies", json!(11)),
        with("title", json!("  ")),
        with("title", json!("t".repeat(101))),
        with("card_id", json!("c".repeat(65))),
    ] {
        let (status, body) = enqueue(&app, &session, printer_id, body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    }

    // A body past the route's 128 KiB cap is refused before it is parsed.
    let (status, _) = enqueue(
        &app,
        &session,
        printer_id,
        with("raster", json!("A".repeat(140 * 1024))),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The tallest raster fits the route's body cap.
    let (status, body) = enqueue(&app, &session, printer_id, job_body(1600)).await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    // Copies default to 1.
    let mut body = job_body(1);
    body.as_object_mut().unwrap().remove("copies");
    body.as_object_mut().unwrap().remove("card_id");
    let (status, job) = enqueue(&app, &session, printer_id, body).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(job["copies"], json!(1));
    assert_eq!(job["card_id"], Value::Null);

    for _ in 2..20 {
        let (status, _) = enqueue(&app, &session, printer_id, job_body(1)).await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let (status, _) = enqueue(&app, &session, printer_id, job_body(1)).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the 21st queued job"
    );
}

#[tokio::test]
async fn an_expired_job_is_never_delivered_and_a_queued_one_can_be_canceled() {
    let app = printer_app().await;
    let (session, _) = register(&app, "ttl@example.com", PW).await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.82").await;

    let (_, stale) = enqueue(&app, &session, printer_id, job_body(1)).await;
    let stale_id = stale["id"].as_i64().unwrap() as i32;
    PrintJob::update_many()
        .col_expr(
            print_job::Column::CreatedAt,
            Expr::value(Utc::now() - Duration::minutes(11)),
        )
        .filter(print_job::Column::Id.eq(stale_id))
        .exec(&app.state.db)
        .await
        .unwrap();
    // Not delivered, even though no prune has run; shown expired; not cancelable.
    assert_eq!(next(&app, &token).await, Value::Null);
    assert_eq!(
        jobs(&app, &session, printer_id).await[0]["status"],
        "expired"
    );
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/printers/{printer_id}/jobs/{stale_id}"),
            &session,
            json!(null),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The prune rewrites it and drops the bytes.
    crate::devices::prune::run(&app.state.db).await.unwrap();
    let row = PrintJob::find_by_id(stale_id)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.status, "expired");
    assert!(row.raster.is_none());

    // A live job canceled while queued is never delivered.
    let (_, live) = enqueue(&app, &session, printer_id, job_body(1)).await;
    let live_id = live["id"].as_i64().unwrap();
    let cancel = format!("/api/printers/{printer_id}/jobs/{live_id}");
    let (status, _, _) = send(
        &app,
        json_with_bearer("DELETE", &cancel, &session, json!(null)),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(next(&app, &token).await, Value::Null);
    let (status, _, _) = send(
        &app,
        json_with_bearer("DELETE", &cancel, &session, json!(null)),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        jobs(&app, &session, printer_id).await[0]["status"],
        "canceled"
    );
}

#[tokio::test]
async fn jobs_are_delivered_oldest_first_and_a_printer_reaches_only_its_own() {
    let app = printer_app().await;
    let (alice, _) = register(&app, "own-a@example.com", PW).await;
    let (bob, _) = register(&app, "own-b@example.com", PW).await;
    let (alice_printer, alice_token) = paired_printer(&app, &alice, "198.51.100.83").await;
    let (_, bob_token) = paired_printer(&app, &bob, "198.51.100.84").await;

    let (_, first) = enqueue(&app, &alice, alice_printer, job_body(1)).await;
    let (_, second) = enqueue(&app, &alice, alice_printer, job_body(2)).await;

    // Bob's printer sees nothing of Alice's queue.
    assert_eq!(next(&app, &bob_token).await, Value::Null);
    let claimed = next(&app, &alice_token).await;
    assert_eq!(claimed["id"], first["id"]);
    let job_id = claimed["id"].as_i64().unwrap();

    // …and can neither read nor ack her claimed job.
    let uri = format!("/api/printers/device/jobs/{job_id}/raster");
    let (status, _, _) = send_bytes(&app, get_with_bearer(&uri, &bob_token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        ack(&app, &bob_token, job_id, json!({ "status": "printed" })).await,
        StatusCode::NOT_FOUND
    );
    // A queued (unclaimed) job's raster is not readable even by its own printer.
    let queued = format!("/api/printers/device/jobs/{}/raster", second["id"]);
    let (status, _, _) = send_bytes(&app, get_with_bearer(&queued, &alice_token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(next(&app, &alice_token).await["id"], second["id"]);
}

#[tokio::test]
async fn a_claimed_jobs_raster_is_not_served_past_its_ttl_even_before_the_prune() {
    let app = printer_app().await;
    let (session, _) = register(&app, "sent-ttl@example.com", PW).await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.86").await;

    let (_, job) = enqueue(&app, &session, printer_id, job_body(1)).await;
    let job_id = next(&app, &token).await["id"].as_i64().unwrap();
    assert_eq!(job["id"].as_i64(), Some(job_id));
    let uri = format!("/api/printers/device/jobs/{job_id}/raster");
    let (status, _, _) = send_bytes(&app, get_with_bearer(&uri, &token)).await;
    assert_eq!(status, StatusCode::OK);

    // Claimed longer ago than SENT_RASTER_TTL: a 404 at once, though the bytes are still
    // stored (no prune has run).
    PrintJob::update_many()
        .col_expr(
            print_job::Column::SentAt,
            Expr::value(Utc::now() - crate::printers::SENT_RASTER_TTL - Duration::seconds(1)),
        )
        .filter(print_job::Column::Id.eq(job_id as i32))
        .exec(&app.state.db)
        .await
        .unwrap();
    let row = PrintJob::find_by_id(job_id as i32)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert!(row.raster.is_some());
    let (status, _, _) = send_bytes(&app, get_with_bearer(&uri, &token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_long_poll_is_woken_by_an_enqueue_and_bounded_by_its_wait() {
    let app = printer_app().await;
    let (session, _) = register(&app, "poll@example.com", PW).await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.85").await;

    // An empty wait of 1 s ends with no job.
    let started = std::time::Instant::now();
    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/printers/device/jobs/next?wait=1", &token),
    )
    .await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "job": null })));
    assert!(started.elapsed() >= std::time::Duration::from_millis(900));

    // A 20 s wait ends as soon as a job lands.
    let router = app.router.clone();
    let poll_token = token.clone();
    let poll = tokio::spawn(async move {
        send(
            &router,
            get_with_bearer("/api/printers/device/jobs/next?wait=20", &poll_token),
        )
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let started = std::time::Instant::now();
    let (_, job) = enqueue(&app, &session, printer_id, job_body(1)).await;
    let (status, _, body) = tokio::time::timeout(std::time::Duration::from_secs(5), poll)
        .await
        .expect("woken well before the wait")
        .expect("poll task");
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["job"]["id"], job["id"]);
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
}

#[tokio::test]
async fn raster_reads_and_acks_keep_the_printer_seen() {
    let app = printer_app().await;
    let (session, _) = register(&app, "seen-print@example.com", PW).await;
    let (printer_id, token) = paired_printer(&app, &session, "198.51.100.87").await;

    let (_, job) = enqueue(&app, &session, printer_id, job_body(1)).await;
    let job_id = next(&app, &token).await["id"].as_i64().unwrap();
    assert_eq!(job["id"].as_i64(), Some(job_id));

    let age_offline = || async {
        PairedDevice::update_many()
            .col_expr(
                paired_device::Column::LastSeenAt,
                Expr::value(Utc::now() - Duration::seconds(crate::devices::ONLINE_WINDOW_SECS + 5)),
            )
            .filter(paired_device::Column::Id.eq(printer_id as i32))
            .exec(&app.state.db)
            .await
            .unwrap();
    };
    let is_online = || async {
        let (status, _, body) = send(&app, get_with_bearer("/api/printers", &session)).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        body["printers"][0]["online"].as_bool().unwrap()
    };

    // Downloading the raster refreshes last_seen_at.
    age_offline().await;
    assert!(!is_online().await);
    let uri = format!("/api/printers/device/jobs/{job_id}/raster");
    let (status, _, _) = send_bytes(&app, get_with_bearer(&uri, &token)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(is_online().await);

    // Acknowledging after a slow print refreshes last_seen_at too.
    age_offline().await;
    assert!(!is_online().await);
    assert_eq!(
        ack(&app, &token, job_id, json!({ "status": "printed" })).await,
        StatusCode::NO_CONTENT
    );
    assert!(is_online().await);
}
