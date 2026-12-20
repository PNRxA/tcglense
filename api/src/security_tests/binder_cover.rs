//! A binder's **cover page** (`cover_slots`, `0..=12` display pockets at the negative
//! positions `-1..=-cover_slots`): the size on create and PATCH (a shrink below a filled pocket
//! refused, nothing changed), placement / removal / move / swap onto and off the cover (the
//! swap's parking spot no longer colliding with pocket `-1`), a cover pocket the binder doesn't
//! have refused, the linked allocation applying to a cover copy exactly like a page slot, the
//! list preview's cover rule, the public read carrying the cover, a foreign binder still a 404,
//! the import and a position-less placement never landing on an unreserved cover pocket (and "full" being about
//! page slots), and the containing lookup listing a negative position.
//!
//! Drives the real router over the seeded dummy catalog.

use sea_orm::{EntityTrait, Set};

use super::binders::{
    PW, bare, call, create_binder, get_binder, id_of, owned, place, sample_card_ids, set_username,
    slot_at, slot_positions,
};
use super::harness::*;
use crate::entities::binder_card;
use crate::entities::prelude::BinderCard;

async fn patch(app: &TestApp, token: &str, id: i64, body: Value) -> (StatusCode, Value) {
    call(app, "PATCH", &format!("/api/binders/mtg/{id}"), token, body).await
}

async fn move_card(app: &TestApp, token: &str, id: i64, from: i64, to: i64) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/api/binders/mtg/{id}/cards/move"),
        token,
        json!({ "from": from, "to": to }),
    )
    .await
}

fn error_of(body: &Value) -> &str {
    body["error"].as_str().unwrap_or("")
}

#[tokio::test]
async fn the_cover_size_is_bounded_on_create_and_patch_and_a_shrink_never_hides_a_card() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (access, _) = register(&app, "cover-size@example.com", PW).await;

    // Default: no cover.
    let plain = create_binder(&app, &access, json!({ "name": "P", "linked": false })).await;
    assert_eq!(plain["cover_slots"], 0);
    // Bounds on create.
    for bad in [-1, 13, 1000] {
        let (status, out) = call(
            &app,
            "POST",
            "/api/binders/mtg",
            &access,
            json!({ "name": "x", "linked": false, "cover_slots": bad }),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad} -> {out:?}");
    }
    let binder = create_binder(
        &app,
        &access,
        json!({ "name": "C", "linked": false, "cover_slots": 2 }),
    )
    .await;
    assert_eq!(binder["cover_slots"], 2);
    let id = id_of(&binder);
    // The list header carries it.
    let (_, _, list) = send(&app, get_with_bearer("/api/binders/mtg", &access)).await;
    let header = list["data"]
        .as_array()
        .expect("list")
        .iter()
        .find(|b| b["id"] == id)
        .expect("listed");
    assert_eq!(header["cover_slots"], 2);

    // PATCH bounds; absent leaves it.
    for bad in [-1, 13] {
        let (status, _) = patch(&app, &access, id, json!({ "cover_slots": bad })).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    let (status, out) = patch(&app, &access, id, json!({ "name": "Renamed" })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["cover_slots"], 2);

    // Grow: nothing moves.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": card, "position": -2 }, { "card_id": card, "position": 0 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let (status, out) = patch(&app, &access, id, json!({ "cover_slots": 6 })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["cover_slots"], 6);
    assert_eq!(slot_positions(&out), vec![-2, 0]);

    // Shrinking to 2 keeps pocket 2; shrinking below it is refused and nothing changes — not
    // even a field sent alongside.
    let (status, out) = patch(&app, &access, id, json!({ "cover_slots": 2 })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    for smaller in [1, 0] {
        let (status, out) = patch(
            &app,
            &access,
            id,
            json!({ "cover_slots": smaller, "name": "Should not stick" }),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
        assert!(
            error_of(&out).contains("cover pocket 2") && error_of(&out).contains("still holds"),
            "{out:?}"
        );
    }
    let now = get_binder(&app, &access, id).await;
    assert_eq!(now["cover_slots"], 2);
    assert_eq!(now["name"], "Renamed");
    assert_eq!(slot_positions(&now), vec![-2, 0]);

    // Emptied, the shrink goes through; the page slot is untouched.
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/binders/mtg/{id}/cards/-2"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, out) = patch(&app, &access, id, json!({ "cover_slots": 0 })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["cover_slots"], 0);
    assert_eq!(slot_positions(&out), vec![0]);
}

#[tokio::test]
async fn cards_are_placed_removed_moved_and_swapped_on_the_cover() {
    let app = test_app_with_catalog().await;
    let cards = sample_card_ids(&app, 3).await;
    let (access, _) = register(&app, "cover-slots@example.com", PW).await;
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "C", "linked": false, "cover_slots": 2 }),
        )
        .await,
    );
    let plain = id_of(&create_binder(&app, &access, json!({ "name": "P", "linked": false })).await);

    // A cover pocket lands and reads back at its negative position.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": cards[0], "position": -1 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([-1]));
    assert_eq!(slot_at(&out["binder"], -1)["card"]["id"], cards[0].as_str());
    // A full copy: counted.
    assert_eq!(out["binder"]["summary"]["card_count"], 1);

    // A pocket the binder doesn't have, and any pocket on a binder with no cover: 422.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": cards[1], "position": -3 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert!(error_of(&out).contains("2 cover pockets"), "{out:?}");
    let (status, out) = place(
        &app,
        &access,
        plain,
        json!([{ "card_id": cards[1], "position": -1 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert!(error_of(&out).contains("no cover page"), "{out:?}");
    // Beyond any cover at all: the shape check.
    let (status, _) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": cards[1], "position": -13 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    // A filled pocket: 409, nothing of the batch lands.
    let (status, _) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": cards[1], "position": 3 }, { "card_id": cards[1], "position": -1 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        slot_positions(&get_binder(&app, &access, id).await),
        vec![-1]
    );

    // Page → cover, cover → page.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": cards[1], "position": 4 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let (status, out) = move_card(&app, &access, id, 4, -2).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_positions(&out), vec![-2, -1]);
    assert_eq!(slot_at(&out, -2)["card"]["id"], cards[1].as_str());
    let (status, out) = move_card(&app, &access, id, -2, 7).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_positions(&out), vec![-1, 7]);

    // Swap a cover pocket with a page slot, both ways — the parking spot is not `-1`.
    let (status, out) = move_card(&app, &access, id, -1, 7).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_positions(&out), vec![-1, 7]);
    assert_eq!(slot_at(&out, -1)["card"]["id"], cards[1].as_str());
    assert_eq!(slot_at(&out, 7)["card"]["id"], cards[0].as_str());
    let (status, out) = move_card(&app, &access, id, 7, -1).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_at(&out, -1)["card"]["id"], cards[0].as_str());
    assert_eq!(slot_at(&out, 7)["card"]["id"], cards[1].as_str());
    // Swap two cover pockets.
    let (status, out) = move_card(&app, &access, id, 7, -2).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let (status, out2) = move_card(&app, &access, id, -1, -2).await;
    assert_eq!(status, StatusCode::OK, "{out2:?}");
    assert_eq!(slot_positions(&out2), vec![-2, -1]);
    assert_eq!(
        slot_at(&out2, -1)["card"]["id"],
        slot_at(&out, -2)["card"]["id"]
    );
    // No row ever left parked.
    let rows = BinderCard::find().all(&app.state.db).await.expect("rows");
    assert!(rows.iter().all(|r| r.position != i32::MIN), "{rows:?}");

    // A move to a pocket the binder doesn't have: 422, nothing moved.
    let (status, out) = move_card(&app, &access, id, -1, -3).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(
        slot_positions(&get_binder(&app, &access, id).await),
        vec![-2, -1]
    );

    // Remove a cover pocket; an empty one is a 404.
    let (status, out) = bare(
        &app,
        "DELETE",
        &format!("/api/binders/mtg/{id}/cards/-1"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_positions(&out), vec![-2]);
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/binders/mtg/{id}/cards/-1"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_linked_cover_copy_is_allocated_like_any_slot() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (access, _) = register(&app, "cover-linked@example.com", PW).await;
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "L", "linked": true, "cover_slots": 1 }),
        )
        .await,
    );

    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": card, "position": -1 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(out["code"], "not_in_collection");
    assert_eq!(owned(&app, &access, &card).await, (0, 0));

    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": card, "position": -1, "foil": true }]),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["added_to_collection"], 1);
    assert_eq!(owned(&app, &access, &card).await, (0, 1));
    let slot = slot_at(&out["binder"], -1);
    assert_eq!(slot["missing_from_collection"], false);
    assert_eq!(out["binder"]["summary"]["missing_count"], 0);

    // The cover copy uses the collection's one foil: a page slot of the same copy is refused.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": card, "foil": true }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(out["code"], "not_in_collection");
}

#[tokio::test]
async fn the_list_preview_shows_the_filled_cover_in_order_else_the_first_page_slots() {
    let app = test_app_with_catalog().await;
    let cards = sample_card_ids(&app, 6).await;
    let (access, _) = register(&app, "cover-preview@example.com", PW).await;
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "V", "linked": false, "cover_slots": 4 }),
        )
        .await,
    );
    let items: Vec<Value> = cards
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, c)| json!({ "card_id": c, "position": i as i64 }))
        .collect();
    let (status, out) = place(&app, &access, id, json!(items), false).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    let preview = |list: &Value| -> Vec<i64> {
        list["data"][0]["preview"]
            .as_array()
            .expect("preview")
            .iter()
            .map(|p| p["position"].as_i64().expect("position"))
            .collect()
    };
    // Empty cover: the first four page slots.
    let (_, _, list) = send(&app, get_with_bearer("/api/binders/mtg", &access)).await;
    assert_eq!(preview(&list), vec![0, 1, 2, 3]);

    // Filled pockets -3 and -1 (and -4): every filled pocket, in cover order.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([
            { "card_id": cards[5], "position": -3 },
            { "card_id": cards[0], "position": -1 },
            { "card_id": cards[1], "position": -4 },
        ]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let (_, _, list) = send(&app, get_with_bearer("/api/binders/mtg", &access)).await;
    assert_eq!(preview(&list), vec![-1, -3, -4]);
    assert_eq!(list["data"][0]["card_count"], 8);
    assert_eq!(
        list["data"][0]["preview"][0]["card"]["id"],
        cards[0].as_str()
    );
    // The detail lists the cover first (ascending, so the last pocket first).
    assert_eq!(
        slot_positions(&get_binder(&app, &access, id).await),
        vec![-4, -3, -1, 0, 1, 2, 3, 4]
    );
}

#[tokio::test]
async fn the_public_read_carries_the_cover_and_a_foreign_cover_is_a_404() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (alice, _) = register(&app, "cover-alice@example.com", PW).await;
    let (bob, _) = register(&app, "cover-bob@example.com", PW).await;
    let handle = set_username(&app, &alice, "coverer").await;
    let id = id_of(
        &create_binder(
            &app,
            &alice,
            json!({ "name": "Show", "linked": false, "cover_slots": 3, "is_public": true }),
        )
        .await,
    );
    let (status, _) = place(
        &app,
        &alice,
        id,
        json!([{ "card_id": card, "position": -2 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, body) = send(&app, get(&format!("/api/u/{handle}/binders/{id}"))).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["cover_slots"], 3);
    assert_eq!(slot_positions(&body), vec![-2]);
    let (status, _, list) = send(&app, get(&format!("/api/u/{handle}/binders"))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["data"][0]["cover_slots"], 3);
    assert_eq!(list["data"][0]["preview"][0]["position"], -2);

    // Bob can't touch her cover through any route.
    let base = format!("/api/binders/mtg/{id}");
    let (status, _) = call(
        &app,
        "POST",
        &format!("{base}/cards"),
        &bob,
        json!({ "items": [{ "card_id": card, "position": -1 }] }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = move_card(&app, &bob, id, -2, -1).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = bare(&app, "DELETE", &format!("{base}/cards/-2"), &bob).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = patch(&app, &bob, id, json!({ "cover_slots": 0 })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        slot_positions(&get_binder(&app, &alice, id).await),
        vec![-2]
    );
}

#[tokio::test]
async fn neither_an_import_nor_a_position_less_placement_lands_on_the_cover() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (access, _) = register(&app, "cover-import@example.com", PW).await;
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "I", "linked": false, "cover_slots": 2 }),
        )
        .await,
    );

    // A position-less copy with an empty cover lands at page slot 0.
    let (status, out) = place(&app, &access, id, json!([{ "card_id": card }]), false).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([0]));
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/binders/mtg/{id}/cards/0"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Only cover cards: the import still starts at slot 0 (next_page and next_slot alike).
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": "dummy-dmu-0001", "position": -1 }, { "card_id": "dummy-dmu-0002", "position": -2 }]),
        false,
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
    assert_eq!(out["plan"]["start_position"], 0);
    assert_eq!(
        slot_positions(&out["binder"]),
        vec![-2, -1, 0, 1, 2, 3, 4, 5]
    );
}

#[tokio::test]
async fn a_full_binder_is_about_its_page_slots_and_never_spills_onto_the_cover() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (access, _) = register(&app, "cover-full@example.com", PW).await;
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "F", "linked": false, "cover_slots": 12 }),
        )
        .await,
    );
    // Every page slot filled directly (orphan rows are copies like any other).
    let binder_id = i32::try_from(id).expect("id");
    let rows: Vec<binder_card::ActiveModel> = (0..crate::handlers::binders::MAX_BINDER_SLOTS)
        .map(|position| binder_card::ActiveModel {
            binder_id: Set(binder_id),
            position: Set(position),
            card_id: Set(i32::MAX),
            foil: Set(false),
            created_at: Set(chrono::Utc::now()),
            ..Default::default()
        })
        .collect();
    for chunk in rows.chunks(500) {
        BinderCard::insert_many(chunk.to_vec())
            .exec(&app.state.db)
            .await
            .expect("fill pages");
    }

    // The cover is empty, yet a position-less copy has nowhere to go.
    let (status, out) = place(&app, &access, id, json!([{ "card_id": card }]), false).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert!(error_of(&out).contains("full"), "{out:?}");
    // An explicit pocket still takes it — 1,080 + 12 rows at most.
    let items: Vec<Value> = (1..=12)
        .map(|i| json!({ "card_id": card, "position": -i }))
        .collect();
    let (status, out) = place(&app, &access, id, json!(items), false).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["binder"]["summary"]["card_count"], 1_092);
}

#[tokio::test]
async fn the_containing_lookup_lists_a_cover_position() {
    let app = test_app_with_catalog().await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let (access, _) = register(&app, "cover-find@example.com", PW).await;
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "Find", "linked": false, "cover_slots": 2 }),
        )
        .await,
    );
    place(
        &app,
        &access,
        id,
        json!([{ "card_id": card, "position": 3 }, { "card_id": card, "position": -1, "foil": true }]),
        false,
    )
    .await;
    let (status, _, out) = send(
        &app,
        get_with_bearer(&format!("/api/binders/mtg/containing/{card}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let refs = out["data"].as_array().expect("refs");
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0]["cover_slots"], 2);
    assert_eq!(refs[0]["positions"], json!([-1, 3]));
    assert_eq!(refs[0]["quantity"], 1);
    assert_eq!(refs[0]["foil_quantity"], 1);
}
