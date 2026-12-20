//! Reserving binder slots by hand (`POST /api/binders/{game}/{binder_id}/reservations`): the
//! same `binder_reservations` row an import leaves, so everything a gap does applies — this
//! suite pins the route itself: ownership (a foreign/other-game binder 404), read-only keys
//! (403 `read_only_credential`), the batch bounds and all-or-nothing, a filled slot 409, a
//! reserved slot replaced (one row), position-less = the lowest slot neither filled nor
//! reserved, linked and standalone alike, the collection never touched, the grid row stored
//! (a foil-★ reserves its base), the public read never showing a manual gap, and a later
//! placement ending it.
//!
//! Drives the real router over the seeded dummy catalog (set `dmu`, `0001`–`0013`).

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::binder_import::{dmu, insert_folded_star, reserved_card_at, reserved_positions};
use super::binders::{
    PW, call, create_binder, create_key, get_binder, id_of, owned, place, set_username,
};
use super::harness::*;
use crate::entities::binder_reservation;
use crate::entities::prelude::BinderReservation;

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

async fn reservation_rows(app: &TestApp, binder: i64) -> Vec<binder_reservation::Model> {
    BinderReservation::find()
        .filter(binder_reservation::Column::BinderId.eq(i32::try_from(binder).expect("id")))
        .all(&app.state.db)
        .await
        .expect("reservations")
}

#[tokio::test]
async fn a_gap_is_reserved_by_hand_in_a_linked_or_standalone_binder() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "reserve@example.com", PW).await;
    for linked in [true, false] {
        let id =
            id_of(&create_binder(&app, &access, json!({ "name": "R", "linked": linked })).await);
        let (status, out) = reserve(
            &app,
            &access,
            id,
            json!([{ "card_id": dmu(1), "position": 4 }, { "card_id": dmu(2) }]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{out:?}");
        assert_eq!(out["positions"], json!([4, 0]));
        assert!(out.get("added_to_collection").is_none(), "{out:?}");
        let binder = &out["binder"];
        assert_eq!(reserved_positions(binder), [0, 4]);
        assert_eq!(reserved_card_at(binder, 4), dmu(1));
        assert_eq!(reserved_card_at(binder, 0), dmu(2));
        // A reservation is not a copy.
        assert_eq!(binder["summary"]["card_count"], 0);
        assert_eq!(binder["summary"]["reserved_count"], 2);
        assert_eq!(binder["slots"], json!([]));
    }
    // Reserving never touches the collection, linked or not.
    assert_eq!(owned(&app, &access, &dmu(1)).await, (0, 0));
    assert_eq!(owned(&app, &access, &dmu(2)).await, (0, 0));
}

#[tokio::test]
async fn a_position_less_gap_skips_filled_and_reserved_slots() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "lowest@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "L", "linked": false })).await);
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(1), "position": 0 }, { "card_id": dmu(2), "position": 2 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(3), "position": 1 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // 0 and 2 filled, 1 reserved, 4 claimed by an explicit item later in the request.
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(4) },
            { "card_id": dmu(5) },
            { "card_id": dmu(6), "position": 4 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([3, 5, 4]));
    assert_eq!(reserved_positions(&out["binder"]), [1, 3, 4, 5]);
    // The same card may hold several gaps (a playset).
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(7) }, { "card_id": dmu(7) }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([6, 7]));
}

#[tokio::test]
async fn a_filled_slot_is_refused_and_a_reserved_slot_is_replaced() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "replace@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "P", "linked": false })).await);
    let (status, _) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(1), "position": 0 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // A filled slot is a 409 — and the whole request writes nothing.
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(2), "position": 3 }, { "card_id": dmu(3), "position": 0 }]),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{out:?}");
    assert!(reservation_rows(&app, id).await.is_empty());

    // A reserved slot is re-reserved for the new card: still one row.
    let (status, _) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(2), "position": 3 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(9), "position": 3 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([3]));
    assert_eq!(reserved_card_at(&out["binder"], 3), dmu(9));
    assert_eq!(reservation_rows(&app, id).await.len(), 1);
}

#[tokio::test]
async fn a_bad_batch_is_refused_whole() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "bounds@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "B", "linked": true })).await);
    let too_many: Vec<Value> = (0..101).map(|_| json!({ "card_id": dmu(1) })).collect();
    for (items, expected) in [
        (json!([]), StatusCode::UNPROCESSABLE_ENTITY),
        (json!(too_many), StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!([{ "card_id": dmu(1), "position": 2 }, { "card_id": dmu(2), "position": 2 }]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!([{ "card_id": dmu(1), "position": 1080 }]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!([{ "card_id": dmu(1), "position": -1 }]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        // One unknown card refuses the whole batch.
        (
            json!([{ "card_id": dmu(1) }, { "card_id": "no-such-card" }]),
            StatusCode::NOT_FOUND,
        ),
        // A finish is not a gap's field.
        (
            json!([{ "card_id": dmu(1), "foil": true }]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (status, out) = reserve(&app, &access, id, items.clone()).await;
        assert_eq!(status, expected, "{items:?} -> {out:?}");
    }
    let (_, out) = reserve(&app, &access, id, json!([{ "card_id": "no-such-card" }])).await;
    assert_eq!(out["error"], "card 'no-such-card' not found", "{out:?}");
    assert!(reservation_rows(&app, id).await.is_empty());
}

#[tokio::test]
async fn reserving_proves_ownership_and_refuses_read_only_keys() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "alice@example.com", PW).await;
    let (bob, _) = register(&app, "bob@example.com", PW).await;
    let id = id_of(&create_binder(&app, &alice, json!({ "name": "A", "linked": false })).await);
    let item = json!([{ "card_id": dmu(1) }]);

    let (status, _) = reserve(&app, &bob, id, item.clone()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/binders/nope/{id}/reservations"),
        &alice,
        json!({ "items": item }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let key = create_key(&app, &alice, "read").await;
    let (status, out) = reserve(&app, &key, id, item.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{out:?}");
    assert_eq!(out["code"], "read_only_credential");
    assert!(reservation_rows(&app, id).await.is_empty());
}

#[tokio::test]
async fn a_manual_gap_is_owner_only_and_ends_when_a_card_lands() {
    let app = test_app_with_catalog().await;
    let star = insert_folded_star(&app, 3).await;
    let (access, _) = register(&app, "manual@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "M", "linked": true })).await);
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(1), "position": 0 },
            // A foil-★ reserves its base's grid row, like an import's gap.
            { "card_id": star, "position": 1 },
            { "card_id": dmu(5), "position": 2 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(reserved_card_at(&out["binder"], 1), dmu(3));

    // The public read never carries a reservation.
    let handle = set_username(&app, &access, "reserver").await;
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
    assert_eq!(public["reserved"], json!([]));
    assert!(public["summary"]["reserved_count"].is_null());
    assert!(public["summary"]["reserved_value_usd"].is_null());
    assert!(public["summary"]["reserved_unpriced_count"].is_null());
    assert_eq!(public["summary"]["card_count"], 0);

    // A position-less placement of the reserved card lands in its gap…
    let (status, out) = place(&app, &access, id, json!([{ "card_id": dmu(1) }]), true).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([0]));
    // …and of the ★ in its base's gap.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": star, "foil": true }]),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([1]));
    // An explicit placement of another card on a gap ends it too.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(9), "position": 2 }]),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["binder"]["reserved"], json!([]));
    assert!(reservation_rows(&app, id).await.is_empty());
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(detail["summary"]["card_count"], 3);
    assert_eq!(detail["summary"]["reserved_count"], 0);
}

#[tokio::test]
async fn a_binder_whose_free_slots_are_all_reserved_is_full() {
    use sea_orm::ActiveValue::Set;
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "full@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "F", "linked": false })).await);
    let (status, out) = reserve(&app, &access, id, json!([{ "card_id": dmu(1) }])).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let card_id = reservation_rows(&app, id).await[0].card_id;
    let binder_id = i32::try_from(id).expect("id");
    let rows: Vec<binder_reservation::ActiveModel> = (1..1080)
        .map(|position| binder_reservation::ActiveModel {
            binder_id: Set(binder_id),
            position: Set(position),
            card_id: Set(card_id),
            created_at: Set(chrono::Utc::now()),
            ..Default::default()
        })
        .collect();
    for chunk in rows.chunks(200) {
        BinderReservation::insert_many(chunk.to_vec())
            .exec(&app.state.db)
            .await
            .expect("insert reservations");
    }
    let (status, out) = reserve(&app, &access, id, json!([{ "card_id": dmu(2) }])).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    // An explicit position may still replace one.
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(2), "position": 1079 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(reservation_rows(&app, id).await.len(), 1080);
}
