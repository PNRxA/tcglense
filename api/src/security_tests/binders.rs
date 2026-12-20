//! Binders (`/api/binders/{game}/...` + `/api/u/{handle}/binders...`): authentication gating,
//! ownership isolation (a slot has no `user_id`, so every route proves the binder is the
//! caller's — a foreign id is a 404 on every route), read-only-key write gating, the bounds,
//! slot placement / removal / move-and-swap, the **linked** allocation against the collection
//! (refused with the stable `not_in_collection` code, then covered by `add_to_collection`
//! through the collection's own adjust engine — count and analytics version both move), the
//! standalone binder that never touches the collection, the tolerant missing-from-collection
//! read, the card page's containing lookup, and public sharing (private ≡ unknown, no
//! collection-derived field on the public payload).
//!
//! Drives the real router over the seeded dummy catalog.

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::harness::*;
use crate::analytics_cache::HoldingsSurface;
use crate::entities::prelude::User;
use crate::entities::user;

pub(super) const PW: &str = "correct-horse-battery-staple";

pub(super) async fn call(
    app: &TestApp,
    method: &str,
    uri: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let (status, _, out) = send(app, json_with_bearer(method, uri, token, body)).await;
    (status, out)
}

pub(super) async fn bare(
    app: &TestApp,
    method: &str,
    uri: &str,
    token: &str,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    (status, body)
}

/// `n` real card external ids from the seeded catalog.
pub(super) async fn sample_card_ids(app: &Router, n: usize) -> Vec<String> {
    let (status, _, body) = send(app, get("/api/games/mtg/cards?page_size=25")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let data = body["data"].as_array().expect("cards");
    assert!(data.len() >= n, "need {n} seeded cards");
    data.iter()
        .take(n)
        .map(|c| c["id"].as_str().expect("card id").to_string())
        .collect()
}

pub(super) async fn create_binder(app: &TestApp, token: &str, body: Value) -> Value {
    let (status, out) = call(app, "POST", "/api/binders/mtg", token, body).await;
    assert_eq!(status, StatusCode::OK, "create binder failed: {out:?}");
    out
}

pub(super) fn id_of(binder: &Value) -> i64 {
    binder["id"].as_i64().expect("binder id")
}

pub(super) async fn place(
    app: &TestApp,
    token: &str,
    binder: i64,
    items: Value,
    add_to_collection: bool,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/api/binders/mtg/{binder}/cards"),
        token,
        json!({ "items": items, "add_to_collection": add_to_collection }),
    )
    .await
}

pub(super) async fn get_binder(app: &TestApp, token: &str, binder: i64) -> Value {
    let (status, _, out) = send(
        app,
        get_with_bearer(&format!("/api/binders/mtg/{binder}"), token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    out
}

/// The collection's `(quantity, foil_quantity)` for a card.
pub(super) async fn owned(app: &TestApp, token: &str, card: &str) -> (i64, i64) {
    let (status, _, out) = send(
        app,
        get_with_bearer(&format!("/api/collection/mtg/cards/{card}"), token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    (
        out["quantity"].as_i64().expect("quantity"),
        out["foil_quantity"].as_i64().expect("foil_quantity"),
    )
}

pub(super) async fn adjust(app: &TestApp, token: &str, card: &str, delta: i64) {
    let (status, out) = call(
        app,
        "POST",
        &format!("/api/collection/mtg/cards/{card}/adjust"),
        token,
        json!({ "quantity_delta": delta }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
}

pub(super) async fn user_id(app: &TestApp, email: &str) -> i32 {
    User::find()
        .filter(user::Column::Email.eq(email))
        .one(&app.state.db)
        .await
        .expect("user query")
        .expect("user row")
        .id
}

/// The collection analytics key (its versioned part) — moves exactly when the collection's
/// holdings version is bumped.
pub(super) async fn collection_version(app: &TestApp, user: i32) -> String {
    let key = app
        .state
        .analytics_cache
        .surface_body_key(
            HoldingsSurface::Collection,
            user,
            "mtg",
            "value-history",
            "",
        )
        .await
        .expect("in-memory analytics cache");
    key.rsplit_once(':').expect("dated key").0.to_owned()
}

pub(super) async fn create_key(app: &TestApp, access: &str, scope: &str) -> String {
    let (status, body) = call(
        app,
        "POST",
        "/api/auth/api-keys",
        access,
        json!({ "name": "k", "scope": scope }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    body["key"].as_str().expect("key").to_string()
}

pub(super) async fn set_username(app: &TestApp, token: &str, name: &str) -> String {
    let (status, out) = call(
        app,
        "PUT",
        "/api/auth/username",
        token,
        json!({ "username": name }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    out["handle"].as_str().expect("handle").to_string()
}

pub(super) fn slot_positions(detail: &Value) -> Vec<i64> {
    detail["slots"]
        .as_array()
        .expect("slots")
        .iter()
        .map(|s| s["position"].as_i64().expect("position"))
        .collect()
}

pub(super) fn slot_at(detail: &Value, position: i64) -> &Value {
    detail["slots"]
        .as_array()
        .expect("slots")
        .iter()
        .find(|s| s["position"] == position)
        .unwrap_or_else(|| panic!("no slot {position}: {detail:?}"))
}

#[tokio::test]
async fn binders_require_authentication_and_are_never_cached() {
    let app = test_app_with_catalog().await;
    for uri in [
        "/api/binders/mtg",
        "/api/binders/mtg/1",
        "/api/binders/mtg/containing/x",
    ] {
        let (status, headers, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{uri}");
    }
    let (access, _) = register(&app, "cache@example.com", PW).await;
    let (status, headers, body) = send(&app, get_with_bearer("/api/binders/mtg", &access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(body["data"].as_array().map(Vec::len), Some(0));
}

#[tokio::test]
async fn a_binder_is_created_with_defaults_patched_and_deleted_and_linked_is_fixed() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "maker@example.com", PW).await;

    let binder = create_binder(
        &app,
        &access,
        json!({ "name": "  Trades ", "linked": true }),
    )
    .await;
    assert_eq!(binder["name"], "Trades");
    assert_eq!(binder["rows"], 3);
    assert_eq!(binder["cols"], 3);
    assert_eq!(binder["color"], "#64748b");
    assert_eq!(binder["linked"], true);
    assert_eq!(binder["is_public"], false);
    assert_eq!(binder["summary"]["card_count"], 0);
    assert_eq!(binder["summary"]["missing_count"], 0);
    assert!(binder["summary"]["value_usd"].is_null());
    let id = id_of(&binder);

    // Bounds on create.
    for bad in [
        json!({ "name": "", "linked": false }),
        json!({ "name": "x".repeat(201), "linked": false }),
        json!({ "name": "x", "linked": false, "rows": 0 }),
        json!({ "name": "x", "linked": false, "cols": 7 }),
        json!({ "name": "x", "linked": false, "color": "red" }),
        json!({ "name": "x", "linked": false, "color": "#12345" }),
        json!({ "name": "x" }),
        json!({ "name": "x", "linked": false, "surprise": 1 }),
    ] {
        let (status, out) = call(&app, "POST", "/api/binders/mtg", &access, bad.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad} -> {out:?}");
    }

    // PATCH: colour normalised, shape changed, description set then cleared.
    let (status, out) = call(
        &app,
        "PATCH",
        &format!("/api/binders/mtg/{id}"),
        &access,
        json!({ "color": "#1F6FEB", "rows": 4, "cols": 2, "description": "rares" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["color"], "#1f6feb");
    assert_eq!(out["rows"], 4);
    assert_eq!(out["cols"], 2);
    assert_eq!(out["description"], "rares");
    let (_, out) = call(
        &app,
        "PATCH",
        &format!("/api/binders/mtg/{id}"),
        &access,
        json!({ "description": "  " }),
    )
    .await;
    assert!(out["description"].is_null());

    // `linked` is not patchable.
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/api/binders/mtg/{id}"),
        &access,
        json!({ "linked": false }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(get_binder(&app, &access, id).await["linked"], true);

    // The list carries it; delete removes it.
    let (_, _, list) = send(&app, get_with_bearer("/api/binders/mtg", &access)).await;
    assert_eq!(list["data"].as_array().map(Vec::len), Some(1));
    let (status, _) = bare(&app, "DELETE", &format!("/api/binders/mtg/{id}"), &access).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/binders/mtg/{id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_foreign_binder_is_a_404_on_every_route() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (alice, _) = register(&app, "alice@example.com", PW).await;
    let (bob, _) = register(&app, "bob@example.com", PW).await;
    let binder = create_binder(&app, &alice, json!({ "name": "Mine", "linked": false })).await;
    let id = id_of(&binder);
    let (status, _) = place(&app, &alice, id, json!([{ "card_id": card }]), false).await;
    assert_eq!(status, StatusCode::OK);

    let base = format!("/api/binders/mtg/{id}");
    let (status, _, _) = send(&app, get_with_bearer(&base, &bob)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for (method, uri, body) in [
        ("PATCH", base.clone(), Some(json!({ "name": "hijack" }))),
        (
            "POST",
            format!("{base}/cards"),
            Some(json!({ "items": [{ "card_id": card }] })),
        ),
        (
            "POST",
            format!("{base}/cards/move"),
            Some(json!({ "from": 0, "to": 1 })),
        ),
        ("DELETE", format!("{base}/cards/0"), None),
        ("DELETE", base.clone(), None),
    ] {
        let (status, _) = match body {
            Some(body) => call(&app, method, &uri, &bob, body).await,
            None => bare(&app, method, &uri, &bob).await,
        };
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}");
    }
    // Bob's containing lookup doesn't see Alice's binder, and hers is untouched.
    let (_, _, refs) = send(
        &app,
        get_with_bearer(&format!("/api/binders/mtg/containing/{card}"), &bob),
    )
    .await;
    assert_eq!(refs["data"].as_array().map(Vec::len), Some(0));
    let mine = get_binder(&app, &alice, id).await;
    assert_eq!(mine["name"], "Mine");
    assert_eq!(slot_positions(&mine), vec![0]);
    // Another game's path is a 404 too (a binder is per game).
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/binders/nope/{id}"), &alice),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_read_only_key_reads_binders_but_cannot_change_them() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (access, _) = register(&app, "keyholder@example.com", PW).await;
    let binder = create_binder(&app, &access, json!({ "name": "B", "linked": false })).await;
    let id = id_of(&binder);
    place(&app, &access, id, json!([{ "card_id": card }]), false).await;
    let read_only = create_key(&app, &access, "read").await;

    for uri in [
        "/api/binders/mtg".to_string(),
        format!("/api/binders/mtg/{id}"),
        format!("/api/binders/mtg/containing/{card}"),
    ] {
        let (status, _, _) = send(&app, get_with_bearer(&uri, &read_only)).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
    }
    let base = format!("/api/binders/mtg/{id}");
    for (method, uri, body) in [
        (
            "POST",
            "/api/binders/mtg".to_string(),
            Some(json!({ "name": "x", "linked": false })),
        ),
        ("PATCH", base.clone(), Some(json!({ "name": "x" }))),
        (
            "POST",
            format!("{base}/cards"),
            Some(json!({ "items": [{ "card_id": card }] })),
        ),
        (
            "POST",
            format!("{base}/cards/move"),
            Some(json!({ "from": 0, "to": 1 })),
        ),
        ("DELETE", format!("{base}/cards/0"), None),
        ("DELETE", base.clone(), None),
    ] {
        let (status, out) = match body {
            Some(body) => call(&app, method, &uri, &read_only, body).await,
            None => bare(&app, method, &uri, &read_only).await,
        };
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}");
        assert_eq!(out["code"], "read_only_credential");
    }
    assert_eq!(
        slot_positions(&get_binder(&app, &access, id).await),
        vec![0]
    );
}

#[tokio::test]
async fn slots_fill_lowest_first_refuse_a_filled_slot_and_move_or_swap() {
    let app = test_app_with_catalog().await;
    let cards = sample_card_ids(&app, 3).await;
    let (access, _) = register(&app, "slots@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "S", "linked": false })).await);

    // An explicit slot and two free ones: the free ones take the lowest slots the explicit
    // item doesn't claim, in request order.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([
            { "card_id": cards[0] },
            { "card_id": cards[1], "position": 2, "foil": true },
            { "card_id": cards[2] },
        ]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([0, 2, 1]));
    assert_eq!(out["added_to_collection"], 0);
    assert_eq!(slot_positions(&out["binder"]), vec![0, 1, 2]);
    assert_eq!(slot_at(&out["binder"], 2)["foil"], true);
    assert_eq!(slot_at(&out["binder"], 2)["card"]["id"], cards[1].as_str());

    // A filled slot is a 409; nothing of the batch lands.
    let (status, _) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": cards[0], "position": 5 }, { "card_id": cards[0], "position": 1 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        slot_positions(&get_binder(&app, &access, id).await),
        vec![0, 1, 2]
    );

    // Bounds: empty, oversized, out of range, repeated, unknown card.
    let too_many: Vec<Value> = (0..101).map(|_| json!({ "card_id": cards[0] })).collect();
    for (items, want) in [
        (json!([]), StatusCode::UNPROCESSABLE_ENTITY),
        (json!(too_many), StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!([{ "card_id": cards[0], "position": 1080 }]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!([{ "card_id": cards[0], "position": -1 }]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!([{ "card_id": cards[0], "position": 9 }, { "card_id": cards[1], "position": 9 }]),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!([{ "card_id": "no-such-card" }]),
            StatusCode::NOT_FOUND,
        ),
    ] {
        let (status, out) = place(&app, &access, id, items, false).await;
        assert_eq!(status, want, "{out:?}");
    }

    // Move into an empty slot, then swap two filled ones.
    let (status, out) = call(
        &app,
        "POST",
        &format!("/api/binders/mtg/{id}/cards/move"),
        &access,
        json!({ "from": 0, "to": 10 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_positions(&out), vec![1, 2, 10]);
    assert_eq!(slot_at(&out, 10)["card"]["id"], cards[0].as_str());
    let (status, out) = call(
        &app,
        "POST",
        &format!("/api/binders/mtg/{id}/cards/move"),
        &access,
        json!({ "from": 10, "to": 2 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_positions(&out), vec![1, 2, 10]);
    assert_eq!(slot_at(&out, 2)["card"]["id"], cards[0].as_str());
    assert_eq!(slot_at(&out, 10)["card"]["id"], cards[1].as_str());
    assert_eq!(slot_at(&out, 10)["foil"], true);
    for (body, want) in [
        (json!({ "from": 5, "to": 6 }), StatusCode::NOT_FOUND),
        (
            json!({ "from": 1, "to": 1 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "from": 1, "to": 1080 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (status, _) = call(
            &app,
            "POST",
            &format!("/api/binders/mtg/{id}/cards/move"),
            &access,
            body,
        )
        .await;
        assert_eq!(status, want);
    }

    // Remove a slot; an empty slot is a 404.
    let (status, out) = bare(
        &app,
        "DELETE",
        &format!("/api/binders/mtg/{id}/cards/1"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(slot_positions(&out), vec![2, 10]);
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/binders/mtg/{id}/cards/1"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The next free slot is now the lowest gap.
    let (_, out) = place(&app, &access, id, json!([{ "card_id": cards[0] }]), false).await;
    assert_eq!(out["positions"], json!([0]));
}

#[tokio::test]
async fn a_linked_binder_takes_only_owned_copies_unless_told_to_add_them() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let email = "linked@example.com";
    let (access, _) = register(&app, email, PW).await;
    let uid = user_id(&app, email).await;
    let first = id_of(&create_binder(&app, &access, json!({ "name": "A", "linked": true })).await);
    let second = id_of(&create_binder(&app, &access, json!({ "name": "B", "linked": true })).await);

    // Not owned: refused with the stable code, nothing written anywhere.
    let version = collection_version(&app, uid).await;
    let (status, out) = place(&app, &access, first, json!([{ "card_id": card }]), false).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(out["code"], "not_in_collection", "{out:?}");
    assert_eq!(owned(&app, &access, &card).await, (0, 0));
    assert!(slot_positions(&get_binder(&app, &access, first).await).is_empty());
    assert_eq!(collection_version(&app, uid).await, version);

    // Opted in: exactly the uncovered copy is added, through the adjust engine (analytics
    // version bumped).
    let (status, out) = place(&app, &access, first, json!([{ "card_id": card }]), true).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["added_to_collection"], 1);
    assert_eq!(out["binder"]["slots"][0]["missing_from_collection"], false);
    assert_eq!(owned(&app, &access, &card).await, (1, 0));
    assert_ne!(collection_version(&app, uid).await, version);

    // The one owned copy is allocated: a second copy — in another linked binder — is refused.
    let (status, out) = place(&app, &access, second, json!([{ "card_id": card }]), false).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(out["code"], "not_in_collection");
    // Own a second copy: now it is covered without adding anything.
    adjust(&app, &access, &card, 1).await;
    let (status, out) = place(&app, &access, second, json!([{ "card_id": card }]), true).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["added_to_collection"], 0);
    assert_eq!(owned(&app, &access, &card).await, (2, 0));

    // A foil copy is its own finish: not covered by the regular copies.
    let (status, out) = place(
        &app,
        &access,
        second,
        json!([{ "card_id": card, "foil": true }, { "card_id": card, "foil": true }]),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["added_to_collection"], 2);
    assert_eq!(owned(&app, &access, &card).await, (2, 2));

    // The collection shrinks: nothing is deleted; coverage goes newest first, so the oldest
    // regular copy (the first binder's) reads missing.
    adjust(&app, &access, &card, -1).await;
    let a = get_binder(&app, &access, first).await;
    let b = get_binder(&app, &access, second).await;
    assert_eq!(slot_at(&a, 0)["missing_from_collection"], true);
    assert_eq!(slot_at(&b, 0)["missing_from_collection"], false);
    assert_eq!(a["summary"]["missing_count"], 1);
    assert_eq!(b["summary"]["missing_count"], 0);

    // Removing a slot never touches the collection.
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/binders/mtg/{second}/cards/0"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(owned(&app, &access, &card).await, (1, 2));
    // One regular copy owned, one allocated: everything is covered again.
    assert_eq!(
        get_binder(&app, &access, first).await["summary"]["missing_count"],
        0
    );
    assert_eq!(
        get_binder(&app, &access, second).await["summary"]["missing_count"],
        0
    );
}

#[tokio::test]
async fn adding_a_copy_to_an_over_allocated_card_covers_exactly_the_new_slot() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (access, _) = register(&app, "overallocated@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "O", "linked": true })).await);

    // Own three, place three (positions 0, 1, 2 in placement order).
    adjust(&app, &access, &card, 3).await;
    let items = json!([{ "card_id": card }, { "card_id": card }, { "card_id": card }]);
    let (status, out) = place(&app, &access, id, items, false).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([0, 1, 2]));

    // The collection shrinks to one: the two oldest copies read missing.
    adjust(&app, &access, &card, -2).await;
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(detail["summary"]["missing_count"], 2);
    let flags = |d: &Value| -> Vec<bool> {
        (0..4)
            .filter_map(|p| {
                d["slots"]
                    .as_array()
                    .expect("slots")
                    .iter()
                    .find(|s| s["position"] == p)
                    .map(|s| s["missing_from_collection"].as_bool().expect("flag"))
            })
            .collect()
    };
    assert_eq!(flags(&detail), vec![true, true, false]);

    // Place one more with add_to_collection: exactly its own uncovered copy is added (the
    // older shortfall is never charged), it reads covered, and no older slot's flag moves.
    let (status, out) = place(&app, &access, id, json!([{ "card_id": card }]), true).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([3]));
    assert_eq!(out["added_to_collection"], 1);
    assert_eq!(owned(&app, &access, &card).await, (2, 0));
    let binder = &out["binder"];
    assert_eq!(binder["summary"]["missing_count"], 2);
    assert_eq!(flags(binder), vec![true, true, false, false]);
    assert_eq!(slot_at(binder, 3)["missing_from_collection"], false);
    // The response agrees with a fresh read.
    assert_eq!(flags(&get_binder(&app, &access, id).await), flags(binder));
}

#[tokio::test]
async fn a_standalone_binder_never_touches_the_collection() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let email = "standalone@example.com";
    let (access, _) = register(&app, email, PW).await;
    let uid = user_id(&app, email).await;
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "Buy list", "linked": false }),
        )
        .await,
    );
    let version = collection_version(&app, uid).await;

    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": card }, { "card_id": card }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["added_to_collection"], 0);
    assert_eq!(out["binder"]["summary"]["missing_count"], 0);
    assert_eq!(out["binder"]["slots"][0]["missing_from_collection"], false);
    assert_eq!(owned(&app, &access, &card).await, (0, 0));
    assert_eq!(collection_version(&app, uid).await, version);

    // `add_to_collection` is meaningless here: refused, nothing placed.
    let (status, _) = place(&app, &access, id, json!([{ "card_id": card }]), true).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        slot_positions(&get_binder(&app, &access, id).await),
        vec![0, 1]
    );
    assert_eq!(owned(&app, &access, &card).await, (0, 0));

    // A standalone binder's copies don't count against a linked binder's allocation.
    adjust(&app, &access, &card, 1).await;
    let linked = id_of(&create_binder(&app, &access, json!({ "name": "L", "linked": true })).await);
    let (status, out) = place(&app, &access, linked, json!([{ "card_id": card }]), false).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
}

#[tokio::test]
async fn the_containing_lookup_names_the_binders_slots_and_finishes() {
    let app = test_app_with_catalog().await;
    let cards = sample_card_ids(&app, 2).await;
    let (access, _) = register(&app, "finder@example.com", PW).await;
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "Pages", "linked": false, "color": "#AA0000", "rows": 2, "cols": 2 }),
        )
        .await,
    );
    place(
        &app,
        &access,
        id,
        json!([
            { "card_id": cards[0], "position": 5 },
            { "card_id": cards[0], "position": 1, "foil": true },
            { "card_id": cards[1] },
        ]),
        false,
    )
    .await;
    let (status, _, out) = send(
        &app,
        get_with_bearer(
            &format!("/api/binders/mtg/containing/{}", cards[0]),
            &access,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let refs = out["data"].as_array().expect("refs");
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0]["binder_id"], id);
    assert_eq!(refs[0]["name"], "Pages");
    assert_eq!(refs[0]["color"], "#aa0000");
    assert_eq!(refs[0]["rows"], 2);
    assert_eq!(refs[0]["cols"], 2);
    assert_eq!(refs[0]["quantity"], 1);
    assert_eq!(refs[0]["foil_quantity"], 1);
    assert_eq!(refs[0]["positions"], json!([1, 5]));

    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/binders/mtg/containing/no-such-card", &access),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_public_binder_is_shared_by_handle_without_collection_data() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (access, _) = register(&app, "sharer@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "Haves", "linked": true })).await);
    place(&app, &access, id, json!([{ "card_id": card }]), true).await;

    // Publishing needs a username, on create and on patch.
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/api/binders/mtg/{id}"),
        &access,
        json!({ "is_public": true }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        &app,
        "POST",
        "/api/binders/mtg",
        &access,
        json!({ "name": "x", "linked": false, "is_public": true }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let handle = set_username(&app, &access, "sharer").await;
    // Private ≡ unknown: the same 404, never CDN-pinned; and nothing public yet → the profile
    // 404s too.
    for uri in [
        format!("/api/u/{handle}/binders/{id}"),
        format!("/api/u/{handle}/binders"),
        format!("/api/u/nobody-0001/binders/{id}"),
        format!("/api/u/{handle}"),
    ] {
        let (status, headers, _) = send(&app, get(&uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{uri}");
    }

    let (status, out) = call(
        &app,
        "PATCH",
        &format!("/api/binders/mtg/{id}"),
        &access,
        json!({ "is_public": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["is_public"], true);
    assert_eq!(out["handle"], handle.as_str());

    let (status, headers, body) = send(&app, get(&format!("/api/u/{handle}/binders/{id}"))).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let cc = cache_control(&headers).unwrap_or("");
    assert!(cc.contains("public") && cc.contains("s-maxage"), "{cc}");
    assert_eq!(body["handle"], handle.as_str());
    assert_eq!(body["slots"].as_array().map(Vec::len), Some(1));
    // No collection-derived field, and no PII.
    assert!(body["slots"][0]["missing_from_collection"].is_null());
    assert!(body["summary"]["missing_count"].is_null());
    assert!(body["summary"]["reserved_count"].is_null());
    assert!(body["summary"]["reserved_value_usd"].is_null());
    assert!(body["summary"]["reserved_unpriced_count"].is_null());
    assert!(body["summary"]["fillable_count"].is_null());
    assert!(!body.to_string().contains("sharer@example.com"));

    let (status, _, list) = send(&app, get(&format!("/api/u/{handle}/binders"))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["data"].as_array().map(Vec::len), Some(1));
    assert_eq!(list["data"][0]["card_count"], 1);
    // A user whose only public thing is a binder still has a profile.
    let (status, _, _) = send(&app, get(&format!("/api/u/{handle}"))).await;
    assert_eq!(status, StatusCode::OK);

    // Another user's private binder by this handle is the same 404.
    let (other, _) = register(&app, "other@example.com", PW).await;
    let other_id =
        id_of(&create_binder(&app, &other, json!({ "name": "o", "linked": false })).await);
    let (status, _, _) = send(&app, get(&format!("/api/u/{handle}/binders/{other_id}"))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Back to private → 404 again.
    call(
        &app,
        "PATCH",
        &format!("/api/binders/mtg/{id}"),
        &access,
        json!({ "is_public": false }),
    )
    .await;
    let (status, _, _) = send(&app, get(&format!("/api/u/{handle}/binders/{id}"))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_binder_list_counts_values_and_previews_its_first_slots() {
    let app = test_app_with_catalog().await;
    let cards = sample_card_ids(&app, 6).await;
    let (access, _) = register(&app, "lister@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "L", "linked": false })).await);
    let items: Vec<Value> = cards
        .iter()
        .enumerate()
        .map(|(i, c)| json!({ "card_id": c, "position": 10 - i as i64 }))
        .collect();
    let (status, out) = place(&app, &access, id, json!(items), false).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let detail = &out["binder"];

    let (_, _, list) = send(&app, get_with_bearer("/api/binders/mtg", &access)).await;
    let header = &list["data"][0];
    assert_eq!(header["card_count"], 6);
    assert_eq!(header["value_usd"], detail["summary"]["value_usd"]);
    let preview: Vec<i64> = header["preview"]
        .as_array()
        .expect("preview")
        .iter()
        .map(|p| p["position"].as_i64().expect("position"))
        .collect();
    assert_eq!(preview, vec![5, 6, 7, 8]);
}

/// Set a card's two USD prices directly (the seeded catalog's are arbitrary).
async fn set_prices(app: &TestApp, external_id: &str, usd: Option<&str>, usd_foil: Option<&str>) {
    use crate::entities::card;
    use crate::entities::prelude::Card;
    use sea_orm::sea_query::Expr;
    Card::update_many()
        .col_expr(card::Column::PriceUsd, Expr::value(usd.map(str::to_owned)))
        .col_expr(
            card::Column::PriceUsdFoil,
            Expr::value(usd_foil.map(str::to_owned)),
        )
        .filter(card::Column::ExternalId.eq(external_id))
        .exec(&app.state.db)
        .await
        .expect("set prices");
}

#[tokio::test]
async fn the_list_header_aggregates_agree_with_the_detail_summary() {
    use crate::entities::binder_card;
    use sea_orm::{ActiveModelTrait, Set};

    let app = test_app_with_catalog().await;
    let cards = sample_card_ids(&app, 2).await;
    let (priced, unpriced) = (&cards[0], &cards[1]);
    set_prices(&app, priced, Some("1.50"), Some("4.25")).await;
    set_prices(&app, unpriced, None, None).await;
    let (access, _) = register(&app, "aggregates@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "Agg", "linked": false })).await);

    // Three regular copies of the priced card (duplicates), one foil, two unpriced copies.
    let items = json!([
        { "card_id": priced, "position": 3 },
        { "card_id": priced, "position": 4 },
        { "card_id": priced, "position": 9 },
        { "card_id": priced, "foil": true, "position": 5 },
        { "card_id": unpriced, "position": 1 },
        { "card_id": unpriced, "foil": true, "position": 7 },
    ]);
    let (status, out) = place(&app, &access, id, items, false).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // An orphaned slot at the very front: a copy, valued nothing, never previewed.
    binder_card::ActiveModel {
        binder_id: Set(i32::try_from(id).expect("id")),
        position: Set(0),
        card_id: Set(i32::MAX),
        foil: Set(false),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    }
    .insert(&app.state.db)
    .await
    .expect("orphan slot");

    let detail = get_binder(&app, &access, id).await;
    let (_, _, list) = send(&app, get_with_bearer("/api/binders/mtg", &access)).await;
    let header = &list["data"][0];
    assert_eq!(header["id"], id);
    assert_eq!(header["card_count"], 7);
    assert_eq!(header["card_count"], detail["summary"]["card_count"]);
    // 3 × 1.50 + 4.25 = 8.75; the unpriced copies and the orphan add nothing.
    assert_eq!(header["value_usd"], "8.75");
    assert_eq!(header["value_usd"], detail["summary"]["value_usd"]);
    assert_eq!(detail["summary"]["unpriced_count"], 3);
    let preview: Vec<(i64, bool)> = header["preview"]
        .as_array()
        .expect("preview")
        .iter()
        .map(|p| {
            (
                p["position"].as_i64().expect("position"),
                p["foil"].as_bool().expect("foil"),
            )
        })
        .collect();
    assert_eq!(preview, vec![(1, false), (3, false), (4, false), (5, true)]);

    // Only unpriced copies: the value is null, never "0.00" — same as the detail.
    let bare_id =
        id_of(&create_binder(&app, &access, json!({ "name": "Bare", "linked": false })).await);
    let (status, _) = place(
        &app,
        &access,
        bare_id,
        json!([{ "card_id": unpriced }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, list) = send(&app, get_with_bearer("/api/binders/mtg", &access)).await;
    let header = list["data"]
        .as_array()
        .expect("list")
        .iter()
        .find(|b| b["id"] == bare_id)
        .expect("bare binder listed");
    assert_eq!(header["card_count"], 1);
    assert!(header["value_usd"].is_null(), "{header:?}");
    assert!(get_binder(&app, &access, bare_id).await["summary"]["value_usd"].is_null());
}
