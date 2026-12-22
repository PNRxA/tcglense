//! Visual card scanner (`POST /api/games/{game}/scan`): auth gating, `no-store`,
//! fingerprint validation, the empty-index and beyond-radius paths, and a real match
//! round-trip — all driving the real router in-process over the seeded catalog.

use super::harness::*;
use crate::catalog::fingerprints;
use crate::entities::{card, prelude::Card};
use sea_orm::EntityTrait;

/// The scanner algo version in the test config (see `test_support::test_config`).
const ALGO_VERSION: i32 = 1;

fn scan_body(fingerprint: &[u8]) -> Value {
    json!({ "fingerprints": [fingerprint] })
}

/// One real seeded card external id.
async fn one_card_id(app: &Router) -> String {
    let (status, _, body) = send(app, get("/api/games/mtg/cards?page_size=1")).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "listing seeded cards failed: {body:?}"
    );
    body["data"][0]["id"].as_str().expect("card id").to_string()
}

/// Insert a front-face fingerprint for `external_id` and load it into the live match index
/// (the in-process harness never runs `tasks::start`, so the index starts empty).
async fn index_card(app: &TestApp, external_id: &str, hash: &[u8]) {
    index_face(app, external_id, 0, hash).await;
}

/// [`index_card`] for one face of a printing.
async fn index_face(app: &TestApp, external_id: &str, face_index: i32, hash: &[u8]) {
    fingerprints::upsert(
        &app.state.db,
        "mtg",
        external_id,
        face_index,
        ALGO_VERSION,
        hash,
        "small",
        "test-source-hash",
    )
    .await
    .expect("insert fingerprint");
    let index = fingerprints::load_index(&app.state.db, ALGO_VERSION)
        .await
        .expect("load index");
    app.state.set_fingerprint_index(index);
}

/// A hash `bits` (≤ 256) away from all-zero.
fn hash_at(bits: usize) -> [u8; 32] {
    let mut hash = [0u8; 32];
    for bit in 0..bits {
        hash[bit / 8] |= 1 << (bit % 8);
    }
    hash
}

/// Insert printing `number` of set `hnt`, of the card `oracle`, fingerprinted `distance`
/// bits from the all-zero scan (`None` = not fingerprinted). Returns its external id.
async fn hint_printing(
    app: &TestApp,
    number: &str,
    oracle: Option<&str>,
    distance: Option<usize>,
) -> String {
    let id = 900_000 + app_card_count(app).await;
    let model = card::Model {
        external_id: format!("hint-{number}"),
        set_code: "hnt".into(),
        collector_number: number.into(),
        oracle_id: oracle.map(str::to_string),
        ..crate::test_support::card_model(id)
    };
    let external_id = model.external_id.clone();
    Card::insert(card::ActiveModel::from(model))
        .exec(&app.state.db)
        .await
        .expect("insert card");
    if let Some(distance) = distance {
        index_card(app, &external_id, &hash_at(distance)).await;
    }
    external_id
}

async fn app_card_count(app: &TestApp) -> i32 {
    use sea_orm::PaginatorTrait;
    Card::find().count(&app.state.db).await.expect("count") as i32
}

/// Scan the all-zero hash with extra body fields; returns `(id, distance)` in order.
async fn scan_with(app: &TestApp, token: &str, extra: Value) -> Vec<(String, u64)> {
    let mut body = scan_body(&[0u8; 32]);
    for (key, value) in extra.as_object().expect("object") {
        body[key] = value.clone();
    }
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", "/api/games/mtg/scan", token, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["data"]
        .as_array()
        .expect("data array")
        .iter()
        .map(|m| {
            (
                m["card"]["id"].as_str().expect("id").to_string(),
                m["distance"].as_u64().expect("distance"),
            )
        })
        .collect()
}

#[tokio::test]
async fn scan_requires_authentication() {
    let app = test_app_with_catalog().await;
    // No bearer token -> 401, and the response must never be shared-cached.
    let (status, headers, _) = send(
        &app,
        json_post("/api/games/mtg/scan", scan_body(&[0u8; 32])),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));
}

#[tokio::test]
async fn scan_rejects_a_wrong_length_fingerprint() {
    // The length check fires before the index check, so no index is needed: a 16-byte
    // fingerprint (half a hash) is a 422, never a 500 or a silent mismatch.
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    let (status, headers, body) = send(
        &app,
        json_with_bearer("POST", "/api/games/mtg/scan", &token, scan_body(&[0u8; 16])),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
}

#[tokio::test]
async fn scan_rejects_an_empty_fingerprint_list() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/games/mtg/scan",
            &token,
            json!({ "fingerprints": [] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
}

#[tokio::test]
async fn scan_matches_across_variant_fingerprints() {
    // The client sends several variant hashes of one card; the card's distance is the
    // mean of its four closest, so a far variant beside four exact ones still answers 0.
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    let id = one_card_id(&app).await;
    let hash = [0x5Au8; 32];
    index_card(&app, &id, &hash).await;

    let far = [0xFFu8; 32];
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/games/mtg/scan",
            &token,
            json!({ "fingerprints": [far, hash, hash, hash, hash] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let data = body["data"].as_array().expect("data array");
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["card"]["id"].as_str().unwrap(), id);
    assert_eq!(data[0]["distance"].as_u64().unwrap(), 0);
}

#[tokio::test]
async fn scan_without_an_index_is_404() {
    // A valid, well-formed request but no fingerprint index built/imported yet: a 404
    // that is distinct from "matched nothing" (an empty 200), so the client can tell
    // "scanner unavailable here" apart from "card not recognised".
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    let (status, headers, body) = send(
        &app,
        json_with_bearer("POST", "/api/games/mtg/scan", &token, scan_body(&[0u8; 32])),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    // The stable code is what tells it from every other 404 — an unknown game's has none.
    assert_eq!(body["code"], "scanner_unavailable", "{body:?}");
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/games/nope/scan",
            &token,
            scan_body(&[0u8; 32]),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert!(body.get("code").is_none(), "{body:?}");
}

#[tokio::test]
async fn scan_matches_the_indexed_card() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    let id = one_card_id(&app).await;

    let hash = [0xA5u8; 32];
    index_card(&app, &id, &hash).await;

    // The exact hash -> distance 0, and the top (only) match is that card, in the full
    // catalog `Card` shape.
    let (status, headers, body) = send(
        &app,
        json_with_bearer("POST", "/api/games/mtg/scan", &token, scan_body(&hash)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    let data = body["data"].as_array().expect("data array");
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["card"]["id"].as_str().unwrap(), id);
    assert_eq!(data[0]["distance"].as_u64().unwrap(), 0);
}

#[tokio::test]
async fn scan_returns_no_match_beyond_the_radius() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    let id = one_card_id(&app).await;
    index_card(&app, &id, &[0x00u8; 32]).await;

    // A hash the full 256 bits away (all ones vs all zeros) is far beyond the confidence
    // radius, so it resolves to no match (an empty 200) rather than a distant false hit.
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/games/mtg/scan",
            &token,
            scan_body(&[0xFFu8; 32]),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(body["data"].as_array().expect("data array").is_empty());
}

#[tokio::test]
async fn scan_reports_which_face_matched() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    let id = one_card_id(&app).await;
    index_face(&app, &id, 0, &[0x00u8; 32]).await;
    index_face(&app, &id, 1, &[0xFFu8; 32]).await;

    for (hash, face) in [([0x00u8; 32], 0), ([0xFFu8; 32], 1)] {
        let (status, _, body) = send(
            &app,
            json_with_bearer("POST", "/api/games/mtg/scan", &token, scan_body(&hash)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        let data = body["data"].as_array().expect("data array");
        assert_eq!(data.len(), 1, "one match per printing, whichever face");
        assert_eq!(data[0]["face_index"].as_i64(), Some(face));
        assert_eq!(data[0]["distance"].as_u64(), Some(0));
    }
}

#[tokio::test]
async fn a_set_line_hint_surfaces_the_printing_top_k_cut_off() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    let first = hint_printing(&app, "1", Some("ora"), Some(1)).await;
    let second = hint_printing(&app, "2", Some("ora"), Some(2)).await;
    let named = hint_printing(&app, "33a", Some("ora"), Some(40)).await;
    hint_printing(&app, "4", Some("ora"), Some(20)).await;

    let plain = vec![(first, 1), (second, 2)];
    // No hint, half a hint, a blank one or one naming nothing: the plain ranking.
    for extra in [
        json!({ "top_k": 2 }),
        json!({ "top_k": 2, "set_code": "hnt" }),
        json!({ "top_k": 2, "collector_number": "33a" }),
        json!({ "top_k": 2, "set_code": " ", "collector_number": "33a" }),
        json!({ "top_k": 2, "set_code": "hnt", "collector_number": "999" }),
        json!({ "top_k": 2, "set_code": "zzz", "collector_number": "33a" }),
    ] {
        assert_eq!(
            scan_with(&app, &token, extra.clone()).await,
            plain,
            "{extra}"
        );
    }
    // Named in any case, padded or not: one extra match, last, at its true distance —
    // although other printings of the card are listed and a nearer one was cut off too.
    let mut hinted = plain.clone();
    hinted.push((named, 40));
    for number in ["33a", "033A"] {
        let extra = json!({ "top_k": 2, "set_code": "HNT", "collector_number": number });
        assert_eq!(scan_with(&app, &token, extra).await, hinted, "{number}");
    }
    // Already listed: nothing is repeated.
    let extra = json!({ "top_k": 2, "set_code": "hnt", "collector_number": "2" });
    assert_eq!(scan_with(&app, &token, extra).await, plain);
}

#[tokio::test]
async fn a_set_line_hint_never_adds_a_card_without_visual_support() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    // The two best matches are another card's; 96 is the test config's radius.
    let first = hint_printing(&app, "1", Some("other"), Some(1)).await;
    let second = hint_printing(&app, "2", None, Some(2)).await;
    hint_printing(&app, "10", Some("ora"), Some(97)).await;
    hint_printing(&app, "11", Some("ora"), None).await;
    hint_printing(&app, "12", None, None).await;
    let plain = vec![(first, 1), (second, 2)];
    let hint = |number: &str| json!({ "top_k": 2, "set_code": "hnt", "collector_number": number });

    // Beyond the radius, not fingerprinted, and not fingerprinted with no oracle id.
    for number in ["10", "11", "12"] {
        assert_eq!(
            scan_with(&app, &token, hint(number)).await,
            plain,
            "{number}"
        );
    }

    // Once a sibling is within the radius, naming either unsupported printing offers the
    // closest one that is — never the named printing itself.
    let sibling = hint_printing(&app, "20", Some("ora"), Some(50)).await;
    hint_printing(&app, "21", Some("ora"), Some(60)).await;
    let mut with_sibling = plain.clone();
    with_sibling.push((sibling, 50));
    for number in ["10", "11"] {
        assert_eq!(
            scan_with(&app, &token, hint(number)).await,
            with_sibling,
            "{number}"
        );
    }

    // A card already represented in the list isn't padded with a further printing.
    hint_printing(&app, "30", Some("other"), None).await;
    hint_printing(&app, "31", Some("other"), Some(5)).await;
    assert_eq!(scan_with(&app, &token, hint("30")).await, plain);
}

#[tokio::test]
async fn a_malformed_set_line_hint_is_422() {
    // Refused as validation, before the index check: this app has no index (a 404 otherwise).
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    for (field, value) in [
        ("set_code", "x".repeat(17)),
        ("collector_number", "9".repeat(17)),
        ("collector_number", "1\u{0}2".to_string()),
    ] {
        let mut body = scan_body(&[0u8; 32]);
        body[field] = json!(value);
        let (status, _, body) = send(
            &app,
            json_with_bearer("POST", "/api/games/mtg/scan", &token, body),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}: {body:?}"
        );
    }
}

#[tokio::test]
async fn printing_fingerprints_score_the_matches_without_reordering_them() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "scanner@example.com", "password123").await;
    let near = hint_printing(&app, "1", Some("o"), Some(10)).await;
    let far = hint_printing(&app, "2", Some("o"), Some(20)).await;
    let send_scan = async |extra: Value| {
        let mut body = scan_body(&[0u8; 32]);
        for (key, value) in extra.as_object().expect("object") {
            body[key] = value.clone();
        }
        let request = json_with_bearer("POST", "/api/games/mtg/scan", &token, body);
        let (status, _, body) = send(&app, request).await;
        (status, body)
    };

    // The printing hashes sit on the farther match, yet the ranking stays as it was.
    let (status, scored) =
        send_scan(json!({ "printing_fingerprints": [hash_at(20), hash_at(20), hash_at(200)] }))
            .await;
    assert_eq!(status, StatusCode::OK, "{scored:?}");
    let rows = |body: &Value| -> Vec<(String, u64, Option<u64>)> {
        let row = |m: &Value| {
            (
                m["card"]["id"].as_str().unwrap().to_string(),
                m["distance"].as_u64().unwrap(),
                m.get("printing_distance").map(|d| d.as_u64().unwrap()),
            )
        };
        body["data"].as_array().unwrap().iter().map(row).collect()
    };
    assert_eq!(
        rows(&scored),
        [(near.clone(), 10, Some(10)), (far.clone(), 20, Some(0))]
    );

    // Not sent (or empty): the same answer, without the field.
    for extra in [json!({}), json!({ "printing_fingerprints": [] })] {
        let (_, plain) = send_scan(extra).await;
        assert_eq!(
            rows(&plain),
            [(near.clone(), 10, None), (far.clone(), 20, None)]
        );
    }

    let full = vec![vec![0u8; 32]; 16];
    let (status, _) = send_scan(json!({ "printing_fingerprints": full })).await;
    assert_eq!(status, StatusCode::OK);
    for bad in [vec![vec![0u8; 32]; 17], vec![vec![0u8; 16]]] {
        let (status, body) = send_scan(json!({ "printing_fingerprints": bad })).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    }
}
