//! A **cover pocket is just a pocket**: reserving one by hand. The manual reserve takes a cover
//! position only when it is given explicitly, bound by the binder's own `cover_slots` under
//! the write lock (no cover / beyond it = `422`), a filled pocket `409`, a reserved one
//! re-reserved; a position-less reserve never reaches the cover. A position-less placement
//! fills a pocket reserved for its printing — cover pockets first in cover order (`-1`, `-2`,
//! …), then page gaps ascending — but never an unreserved pocket; an explicit placement or a
//! move onto a reserved pocket ends the reservation; a reserved pocket is cleared by position
//! (`DELETE …/reservations/-1`), blocks a cover shrink (worded as a reservation), never shows
//! on the public read, and never confuses the import (which still starts at slot `0`).
//!
//! Drives the real router over the seeded dummy catalog (set `dmu`, `0001`–`0013`).

use super::binder_import::{dmu, reserved_card_at, reserved_positions};
use super::binders::{PW, bare, call, create_binder, get_binder, id_of, place, set_username};
use super::harness::*;

async fn reserve(app: &TestApp, token: &str, binder: i64, items: Value) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/api/binders/mtg/{binder}/reservations"),
        token,
        json!({ "items": items }),
    )
    .await
}

async fn covered_binder(app: &TestApp, token: &str, cover_slots: i64) -> i64 {
    id_of(
        &create_binder(
            app,
            token,
            json!({ "name": "Cover", "linked": false, "cover_slots": cover_slots }),
        )
        .await,
    )
}

fn error_of(body: &Value) -> &str {
    body["error"].as_str().unwrap_or("")
}

#[tokio::test]
async fn a_cover_pocket_is_reserved_only_by_explicit_position_within_the_binders_cover() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "cover-reserve@example.com", PW).await;

    // No cover: a negative position is refused, and nothing is written.
    let plain = covered_binder(&app, &access, 0).await;
    let (status, out) = reserve(
        &app,
        &access,
        plain,
        json!([{ "card_id": dmu(1), "position": -1 }]),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert!(error_of(&out).contains("no cover page"), "{out:?}");
    assert!(get_binder(&app, &access, plain).await["reserved"] == json!([]));

    let id = covered_binder(&app, &access, 2).await;
    // Beyond this binder's cover, and beyond any cover (the shape check), are 422 — all or
    // nothing, so the valid item alongside isn't written either.
    for bad in [-3, -13] {
        let (status, out) = reserve(
            &app,
            &access,
            id,
            json!([{ "card_id": dmu(1), "position": -1 }, { "card_id": dmu(2), "position": bad }]),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {out:?}");
    }
    assert_eq!(get_binder(&app, &access, id).await["reserved"], json!([]));

    // An explicit cover pocket is reserved; a position-less item still takes page slot 0.
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(1), "position": -1 }, { "card_id": dmu(2) }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([-1, 0]));
    assert_eq!(reserved_positions(&out["binder"]), [-1, 0]);
    assert_eq!(out["binder"]["summary"]["reserved_count"], 2);
    assert_eq!(out["binder"]["summary"]["card_count"], 0);

    // Re-reserving the reserved pocket replaces it (one row, the new card).
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(3), "position": -1 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(reserved_positions(&out["binder"]), [-1, 0]);
    assert_eq!(reserved_card_at(&out["binder"], -1), dmu(3));

    // A filled cover pocket is the same 409 as a filled page slot.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(4), "position": -2 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(5), "position": -2 }]),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{out:?}");

    // Cleared by its (negative) position; a second clear is the 404.
    let path = format!("/api/binders/mtg/{id}/reservations/-1");
    let (status, out) = bare(&app, "DELETE", &path, &access).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(reserved_positions(&out), [0]);
    let (status, _) = bare(&app, "DELETE", &path, &access).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_position_less_reserve_never_reaches_the_cover() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "cover-reserve-free@example.com", PW).await;
    let id = covered_binder(&app, &access, 3).await;
    // The whole cover is empty, yet the gaps go to the page slots, from 0.
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(1) }, { "card_id": dmu(2) }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([0, 1]));
    assert_eq!(reserved_positions(&out["binder"]), [0, 1]);
}

#[tokio::test]
async fn a_position_less_placement_fills_its_reserved_cover_pockets_first_in_cover_order() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "cover-fill@example.com", PW).await;
    let id = covered_binder(&app, &access, 3).await;
    // Reserved out of display order on purpose: a page gap, then pocket 2, then pocket 1.
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(1), "position": 5 },
            { "card_id": dmu(1), "position": -2 },
            { "card_id": dmu(1), "position": -1 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    // Display order: pocket 1 (-1), pocket 2 (-2), then the page gap. A card with no gap goes
    // to the lowest free page slot — never the unreserved pocket -3.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(1) },
            { "card_id": dmu(2) },
            { "card_id": dmu(1) },
            { "card_id": dmu(1) },
        ]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([-1, 0, -2, 5]));
    assert_eq!(out["binder"]["reserved"], json!([]));
    assert_eq!(out["binder"]["summary"]["card_count"], 4);
}

#[tokio::test]
async fn a_card_placed_or_moved_onto_a_reserved_cover_pocket_ends_the_reservation() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "cover-land@example.com", PW).await;
    let id = covered_binder(&app, &access, 2).await;
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(1), "position": -1 },
            { "card_id": dmu(2), "position": -2 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    // An explicit placement of another card on pocket 1 takes it.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(9), "position": -1 }, { "card_id": dmu(8), "position": 3 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(reserved_positions(&out["binder"]), [-2]);

    // A move onto pocket 2 takes it too.
    let (status, out) = call(
        &app,
        "POST",
        &format!("/api/binders/mtg/{id}/cards/move"),
        &access,
        json!({ "from": 3, "to": -2 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["reserved"], json!([]));
    assert_eq!(out["summary"]["reserved_count"], 0);
}

#[tokio::test]
async fn a_reserved_cover_pocket_blocks_a_shrink_and_stays_off_the_public_read() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "cover-shrink@example.com", PW).await;
    let handle = set_username(&app, &access, "pocketer").await;
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "S", "linked": true, "cover_slots": 2, "is_public": true }),
        )
        .await,
    );
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(1), "position": -2 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    // The public read carries the cover but never the gap.
    let (status, _, public) = send(&app, get(&format!("/api/u/{handle}/binders/{id}"))).await;
    assert_eq!(status, StatusCode::OK, "{public:?}");
    assert_eq!(public["cover_slots"], 2);
    assert_eq!(public["reserved"], json!([]));
    assert!(public["summary"]["reserved_count"].is_null());

    // Shrinking below the reserved pocket is refused — worded as a reservation to clear.
    let patch = format!("/api/binders/mtg/{id}");
    let (status, out) = call(&app, "PATCH", &patch, &access, json!({ "cover_slots": 1 })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    let message = error_of(&out);
    assert!(
        message.contains("cover pocket 2") && message.contains("still reserved — clear it"),
        "{out:?}"
    );
    assert_eq!(get_binder(&app, &access, id).await["cover_slots"], 2);

    // Cleared, the shrink goes through.
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/binders/mtg/{id}/reservations/-2"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, out) = call(&app, "PATCH", &patch, &access, json!({ "cover_slots": 1 })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["cover_slots"], 1);
}

#[tokio::test]
async fn the_import_ignores_a_reserved_cover_pocket() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "cover-import-gap@example.com", PW).await;
    let id = covered_binder(&app, &access, 2).await;
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": "dummy-slz-0001", "position": -1 },
            { "card_id": dmu(1), "position": -2 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    for start in ["next_page", "next_slot"] {
        let (status, plan) = call(
            &app,
            "POST",
            "/api/binders/mtg/import/preview",
            &access,
            json!({ "import": { "source": { "kind": "set", "code": "slz" }, "start": start }, "binder_id": id }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan:?}");
        assert_eq!(plan["start_position"], 0, "{start}: {plan:?}");
        assert_eq!(plan["fits"], true, "{plan:?}");
    }
    let (status, out) = call(
        &app,
        "POST",
        &format!("/api/binders/mtg/{id}/import"),
        &access,
        json!({ "source": { "kind": "set", "code": "slz" } }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let binder = &out["binder"];
    assert_eq!(out["plan"]["start_position"], 0);
    // Every imported copy is on the page slots; both cover gaps are untouched.
    let positions: Vec<i64> = binder["slots"]
        .as_array()
        .expect("slots")
        .iter()
        .map(|s| s["position"].as_i64().expect("position"))
        .collect();
    assert!(!positions.is_empty());
    assert!(positions.iter().all(|p| *p >= 0), "{positions:?}");
    assert_eq!(reserved_positions(binder), [-2, -1]);
}
