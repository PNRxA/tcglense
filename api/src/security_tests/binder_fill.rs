//! Filling a linked binder's reserved slots from the collection
//! (`POST /api/binders/{game}/{binder_id}/reservations/fill`) and its dry run on the owner's
//! detail (`summary.fillable_count`, `reserved[].fill_copy`): only **free** copies fill (one
//! already in another linked binder doesn't), a held foil-★ fills its base's gap (and the
//! gap's `fill_copy` names that ★, foil), the filled reservations end and the rest stay, the
//! count and the per-gap copies agree with the real fill before and after, the collection (and its analytics version) never moves, nothing fillable is a `200`
//! with `filled: 0`, a standalone binder is a 422, a foreign binder a 404, a read-only key a
//! 403, and the public read carries no `fillable_count`. A gap reserved by hand
//! (`POST …/reservations`) fills exactly like an import's in a linked binder; in a standalone
//! binder it is never fillable (`fillable_count: 0`, `fill_copy: null`, the fill a 422).
//! A reserved **cover pocket** is a gap like any other: counted, named and filled at its own
//! (negative) position; when copies are scarcer than one printing's gaps, the dry run and the
//! fill both cover them in display order (the cover first, in cover order, then the pages).
//!
//! Drives the real router over the seeded dummy catalog (set `dmu`: printings `0001`–`0013`).

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::binder_import::{dmu, import, insert_folded_star, reserved_positions, set, slot_cards};
use super::binders::{
    PW, adjust, bare, call, collection_version, create_binder, create_key, get_binder, id_of,
    owned, place, set_username, slot_at, slot_positions, user_id,
};
use super::harness::*;
use crate::entities::binder_reservation;
use crate::entities::prelude::BinderReservation;

async fn fill(app: &TestApp, token: &str, binder: i64) -> (StatusCode, Value) {
    bare(
        app,
        "POST",
        &format!("/api/binders/mtg/{binder}/reservations/fill"),
        token,
    )
    .await
}

fn fillable_positions(detail: &Value) -> Vec<i64> {
    fill_copies(detail).into_iter().map(|(p, _)| p).collect()
}

/// Every gap's `fill_copy` that isn't null, `(position, copy)` — and `fillable_count` counts
/// exactly these.
fn fill_copies(detail: &Value) -> Vec<(i64, Value)> {
    let copies: Vec<(i64, Value)> = detail["reserved"]
        .as_array()
        .expect("reserved")
        .iter()
        .filter(|s| !s["fill_copy"].is_null())
        .map(|s| {
            (
                s["position"].as_i64().expect("position"),
                s["fill_copy"].clone(),
            )
        })
        .collect();
    assert_eq!(
        detail["summary"]["fillable_count"].as_i64(),
        Some(i64::try_from(copies.len()).expect("count"))
    );
    copies
}

async fn reservation_rows(app: &TestApp, binder: i64) -> usize {
    BinderReservation::find()
        .filter(binder_reservation::Column::BinderId.eq(i32::try_from(binder).expect("id")))
        .all(&app.state.db)
        .await
        .expect("reservations")
        .len()
}

#[tokio::test]
async fn a_fill_places_exactly_the_free_copies_into_their_gaps() {
    let app = test_app_with_catalog().await;
    let star = insert_folded_star(&app, 3).await;
    let email = "filler@example.com";
    let (access, _) = register(&app, email, PW).await;
    let user = user_id(&app, email).await;
    adjust(&app, &access, &dmu(2), 1).await;

    // A set import with gaps: only 0002 is owned, so every other printing is reserved.
    let id = id_of(&create_binder(&app, &access, json!({ "name": "Set", "linked": true })).await);
    let (status, out) = import(
        &app,
        &access,
        id,
        json!({ "source": set("dmu"), "leave_gaps": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["binder"]["summary"]["reserved_count"], 12);
    assert_eq!(out["binder"]["summary"]["fillable_count"], 0);
    assert!(fillable_positions(&out["binder"]).is_empty());

    // Later: more of the set arrives — 0004, 0007, 0009 and a foil ★ of 0003 …
    adjust(&app, &access, &dmu(4), 1).await;
    adjust(&app, &access, &dmu(7), 1).await;
    adjust(&app, &access, &dmu(9), 1).await;
    let (status, out) = call(
        &app,
        "POST",
        &format!("/api/collection/mtg/cards/{star}/adjust"),
        &access,
        json!({ "foil_quantity_delta": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // … but the 0009 copy is already in another linked binder, so it isn't free.
    let other =
        id_of(&create_binder(&app, &access, json!({ "name": "Other", "linked": true })).await);
    let (status, out) = place(&app, &access, other, json!([{ "card_id": dmu(9) }]), false).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    // The dry run on the owner's detail: the ★ fills slot 2 (its base's), 0004 slot 3, 0007
    // slot 6; 0009 (slot 8) stays a plain gap.
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(detail["summary"]["fillable_count"], 3);
    assert_eq!(fillable_positions(&detail), [2, 3, 6]);
    assert_eq!(detail["summary"]["reserved_count"], 12);
    // Each gap names the copy the fill will place: slot 2 (reserved for the base 0003) the
    // held ★, in foil — not the base, which isn't held.
    let copies = fill_copies(&detail);
    assert_eq!(
        copies,
        [
            (2, json!({ "card_id": star, "foil": true })),
            (3, json!({ "card_id": dmu(4), "foil": false })),
            (6, json!({ "card_id": dmu(7), "foil": false })),
        ]
    );
    assert!(
        detail["reserved"]
            .as_array()
            .expect("reserved")
            .iter()
            .filter(|s| s["position"] == 8)
            .all(|s| s["fill_copy"].is_null())
    );
    let version = collection_version(&app, user).await;
    let held = [
        owned(&app, &access, &dmu(4)).await,
        owned(&app, &access, &dmu(9)).await,
        owned(&app, &access, &star).await,
    ];

    let (status, out) = fill(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["filled"], 3);
    assert_eq!(out["remaining"], 9);
    assert_eq!(out["positions"], json!([2, 3, 6]));
    let binder = &out["binder"];
    assert_eq!(slot_positions(binder), [1, 2, 3, 6]);
    assert_eq!(slot_cards(binder), [dmu(2), star.clone(), dmu(4), dmu(7)]);
    assert_eq!(slot_at(binder, 2)["foil"], true);
    // … exactly the copies the dry run named.
    for (position, copy) in &copies {
        let slot = slot_at(binder, *position);
        assert_eq!(slot["card"]["id"], copy["card_id"], "slot {position}");
        assert_eq!(slot["foil"], copy["foil"], "slot {position}");
    }
    assert_eq!(reserved_positions(binder), [0, 4, 5, 7, 8, 9, 10, 11, 12]);
    assert_eq!(binder["summary"]["reserved_count"], 9);
    assert_eq!(binder["summary"]["fillable_count"], 0);
    assert_eq!(binder["summary"]["missing_count"], 0);
    assert_eq!(reservation_rows(&app, id).await, 9);

    // The collection never moved: same counts, same analytics version.
    assert_eq!(
        [
            owned(&app, &access, &dmu(4)).await,
            owned(&app, &access, &dmu(9)).await,
            owned(&app, &access, &star).await,
        ],
        held
    );
    assert_eq!(collection_version(&app, user).await, version);
    // The other binder's copy is still there and still covered.
    let other_detail = get_binder(&app, &access, other).await;
    assert_eq!(other_detail["summary"]["card_count"], 1);
    assert_eq!(other_detail["summary"]["missing_count"], 0);

    // Again: nothing left to fill → 200, nothing written.
    let (status, out) = fill(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(
        (out["filled"].as_i64(), out["remaining"].as_i64()),
        (Some(0), Some(9))
    );
    assert_eq!(out["positions"], json!([]));
    assert_eq!(reservation_rows(&app, id).await, 9);

    // One more 0009 arrives: now it is free and fills its gap at slot 8.
    adjust(&app, &access, &dmu(9), 1).await;
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(detail["summary"]["fillable_count"], 1);
    assert_eq!(fillable_positions(&detail), [8]);
    let (status, out) = fill(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([8]));
    assert_eq!(out["remaining"], 8);

    // The public read carries no fill count (and no reservations).
    let handle = set_username(&app, &access, "filler").await;
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/api/binders/mtg/{id}"),
        &access,
        json!({ "is_public": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, public) = send(&app, get(&format!("/api/u/{handle}/binders/{id}"))).await;
    assert_eq!(status, StatusCode::OK, "{public:?}");
    assert!(public["summary"]["fillable_count"].is_null());
    assert_eq!(public["reserved"], json!([]));
}

#[tokio::test]
async fn the_fill_refuses_standalone_foreign_and_read_only_and_is_a_no_op_without_gaps() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "alice@example.com", PW).await;
    let (bob, _) = register(&app, "bob@example.com", PW).await;

    // A linked binder with no reservations: nothing to fill, a 200.
    let linked = id_of(&create_binder(&app, &alice, json!({ "name": "L", "linked": true })).await);
    let (status, out) = fill(&app, &alice, linked).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(
        (out["filled"].as_i64(), out["remaining"].as_i64()),
        (Some(0), Some(0))
    );
    assert_eq!(out["binder"]["summary"]["fillable_count"], 0);

    // Gaps but nothing owned: still a 200 with nothing filled.
    let (status, _) = import(
        &app,
        &alice,
        linked,
        json!({ "source": set("dmu"), "leave_gaps": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, out) = fill(&app, &alice, linked).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(
        (out["filled"].as_i64(), out["remaining"].as_i64()),
        (Some(0), Some(13))
    );

    // A standalone binder never reads the collection: 422, and its detail counts 0.
    let standalone =
        id_of(&create_binder(&app, &alice, json!({ "name": "S", "linked": false })).await);
    let (status, out) = fill(&app, &alice, standalone).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert!(out["code"].is_null());
    assert_eq!(
        get_binder(&app, &alice, standalone).await["summary"]["fillable_count"],
        0
    );

    // Someone else's binder, an unknown one, another game: the one 404.
    adjust(&app, &bob, &dmu(1), 1).await;
    let (status, _) = fill(&app, &bob, linked).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = fill(&app, &alice, 999_999).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = bare(
        &app,
        "POST",
        &format!("/api/binders/nope/{linked}/reservations/fill"),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(reservation_rows(&app, linked).await, 13);

    // A read-only key reads the count but can't fill.
    adjust(&app, &alice, &dmu(1), 1).await;
    let key = create_key(&app, &alice, "read").await;
    assert_eq!(
        get_binder(&app, &key, linked).await["summary"]["fillable_count"],
        1
    );
    let (status, out) = fill(&app, &key, linked).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{out:?}");
    assert_eq!(out["code"], "read_only_credential");
    assert_eq!(reservation_rows(&app, linked).await, 13);
    // The DELETE on the static segment is not a "clear slot `fill`".
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/binders/mtg/{linked}/reservations/fill"),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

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

#[tokio::test]
async fn a_hand_reserved_gap_fills_like_an_imports_in_a_linked_binder_only() {
    let app = test_app_with_catalog().await;
    let star = insert_folded_star(&app, 3).await;
    let email = "handfill@example.com";
    let (access, _) = register(&app, email, PW).await;
    let user = user_id(&app, email).await;
    // Held: one 0005 and a foil ★ of 0003.
    adjust(&app, &access, &dmu(5), 1).await;
    let (status, out) = call(
        &app,
        "POST",
        &format!("/api/collection/mtg/cards/{star}/adjust"),
        &access,
        json!({ "foil_quantity_delta": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    // Linked: gaps reserved by hand (no import) for 0005 at 7 and for the ★ at 2 — which
    // stores its base's grid row, like an import's gap — and for 0006 (not held) at 4.
    let id = id_of(&create_binder(&app, &access, json!({ "name": "Hand", "linked": true })).await);
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(5), "position": 7 },
            { "card_id": star, "position": 2 },
            { "card_id": dmu(6), "position": 4 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // The reserve's own answer already carries the dry run.
    assert_eq!(out["binder"]["summary"]["fillable_count"], 2);
    assert_eq!(
        fill_copies(&out["binder"]),
        [
            (2, json!({ "card_id": star, "foil": true })),
            (7, json!({ "card_id": dmu(5), "foil": false })),
        ]
    );

    // Re-reserving slot 7 for a card not held ends its old gap: one fillable left.
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(8), "position": 7 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(fillable_positions(&out["binder"]), [2]);
    assert_eq!(reservation_rows(&app, id).await, 3);
    // … and back: 0005 again at 7.
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(5), "position": 7 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(fillable_positions(&out["binder"]), [2, 7]);

    let version = collection_version(&app, user).await;
    let (status, out) = fill(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["filled"], 2);
    assert_eq!(out["remaining"], 1);
    assert_eq!(out["positions"], json!([2, 7]));
    let binder = &out["binder"];
    assert_eq!(slot_positions(binder), [2, 7]);
    assert_eq!(slot_cards(binder), [star.clone(), dmu(5)]);
    assert_eq!(slot_at(binder, 2)["foil"], true);
    assert_eq!(reserved_positions(binder), [4]);
    assert_eq!(binder["summary"]["fillable_count"], 0);
    assert_eq!(binder["summary"]["missing_count"], 0);
    assert_eq!(collection_version(&app, user).await, version);
    assert_eq!(owned(&app, &access, &dmu(5)).await, (1, 0));

    // Standalone: a hand-reserved gap for a held, free card is never fillable — the detail
    // counts 0, no `fill_copy`, and the fill is the 422 with the gap kept.
    let standalone =
        id_of(&create_binder(&app, &access, json!({ "name": "S", "linked": false })).await);
    adjust(&app, &access, &dmu(10), 1).await;
    let (status, out) = reserve(&app, &access, standalone, json!([{ "card_id": dmu(10) }])).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["binder"]["summary"]["fillable_count"], 0);
    assert_eq!(out["binder"]["reserved"][0]["fill_copy"], Value::Null);
    let detail = get_binder(&app, &access, standalone).await;
    assert_eq!(detail["summary"]["reserved_count"], 1);
    assert!(fill_copies(&detail).is_empty());
    let (status, out) = fill(&app, &access, standalone).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(reservation_rows(&app, standalone).await, 1);
}

async fn covered_linked_binder(app: &TestApp, token: &str, cover_slots: i64) -> i64 {
    id_of(
        &create_binder(
            app,
            token,
            json!({ "name": "Covered", "linked": true, "cover_slots": cover_slots }),
        )
        .await,
    )
}

#[tokio::test]
async fn a_reserved_cover_pocket_is_a_gap_the_fill_covers_like_a_page_gap() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "coverfill@example.com", PW).await;
    adjust(&app, &access, &dmu(1), 1).await;
    adjust(&app, &access, &dmu(2), 1).await;

    // Cover pocket -2 waits for 0001 (held), -1 for 0003 (not held), page slot 5 for 0002.
    let id = covered_linked_binder(&app, &access, 3).await;
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(1), "position": -2 },
            { "card_id": dmu(3), "position": -1 },
            { "card_id": dmu(2), "position": 5 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    // The dry run counts the cover gap and names its copy.
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(detail["summary"]["reserved_count"], 3);
    assert_eq!(detail["summary"]["fillable_count"], 2);
    assert_eq!(
        fill_copies(&detail),
        [
            (-2, json!({ "card_id": dmu(1), "foil": false })),
            (5, json!({ "card_id": dmu(2), "foil": false })),
        ]
    );

    // The real fill places both — the cover pocket by its own position.
    let (status, out) = fill(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["filled"], 2);
    assert_eq!(out["remaining"], 1);
    assert_eq!(out["positions"], json!([-2, 5]));
    let binder = &out["binder"];
    assert_eq!(slot_positions(binder), [-2, 5]);
    assert_eq!(slot_at(binder, -2)["card"]["id"], dmu(1));
    assert_eq!(slot_at(binder, 5)["card"]["id"], dmu(2));
    assert_eq!(reserved_positions(binder), [-1]);
    assert_eq!(binder["summary"]["fillable_count"], 0);
    assert_eq!(binder["summary"]["missing_count"], 0);
    assert_eq!(reservation_rows(&app, id).await, 1);

    // The public read: the cover copy shows, no reservation and no fill count.
    let handle = set_username(&app, &access, "coverfill").await;
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/api/binders/mtg/{id}"),
        &access,
        json!({ "is_public": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, public) = send(&app, get(&format!("/api/u/{handle}/binders/{id}"))).await;
    assert_eq!(status, StatusCode::OK, "{public:?}");
    assert!(public["summary"]["fillable_count"].is_null());
    assert_eq!(public["reserved"], json!([]));
    assert_eq!(slot_positions(&public), [-2, 5]);
}

#[tokio::test]
async fn scarce_copies_go_to_the_gaps_in_display_order_in_the_dry_run_and_the_fill_alike() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "scarcefill@example.com", PW).await;
    // Two copies of 0004 for four gaps: cover pockets -3 and -1, page slots 2 and 0.
    adjust(&app, &access, &dmu(4), 2).await;
    let id = covered_linked_binder(&app, &access, 3).await;
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(4), "position": 2 },
            { "card_id": dmu(4), "position": -3 },
            { "card_id": dmu(4), "position": 0 },
            { "card_id": dmu(4), "position": -1 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    // Display order — the cover first in cover order (-1, -2, -3), then the pages ascending —
    // so the two copies go to -1 and -3 (listed by position, ascending).
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(fillable_positions(&detail), [-3, -1]);
    let (status, out) = fill(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // The fill answers them in the order it covered them.
    assert_eq!(out["positions"], json!([-1, -3]));
    assert_eq!(slot_positions(&out["binder"]), [-3, -1]);
    assert_eq!(reserved_positions(&out["binder"]), [0, 2]);

    // One more copy: the first page gap, not the later one — dry run and fill alike.
    adjust(&app, &access, &dmu(4), 1).await;
    assert_eq!(
        fillable_positions(&get_binder(&app, &access, id).await),
        [0]
    );
    let (status, out) = fill(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([0]));
    assert_eq!(reserved_positions(&out["binder"]), [2]);
}
