//! Binder imports (`POST /api/binders/{game}/{binder_id}/import`, the dry run at
//! `…/import/preview`, create-with-import) and the reserved slots they leave
//! (`…/reservations`): ownership (a foreign binder is a 404 on every new route), read-only
//! keys, a set laid out into a linked binder by what the collection holds (with gaps and
//! without, the allocation across linked binders respected, a held foil-★ covering its base),
//! `fill: "all"` refused with `not_in_collection` then covered by `add_to_collection`, a
//! standalone binder's whole set, a product's fixed contents (a booster refused), the
//! orders, appending after existing slots, the slot cap, the dry run agreeing with the real
//! import and writing nothing, an atomic create-with-import, and every way a reservation
//! ends — plus the public read never showing one.
//!
//! Drives the real router over the seeded dummy catalog: set `dmu` (13 printings, `0001`–
//! `0013`), `slz`/`sld` (6 each), product `900004` (a commander deck guaranteeing `dmu`
//! `0001`, `0002`, `0013`) and `900002` (a play booster, no fixed list).

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter};

use super::binders::{
    PW, adjust, bare, call, create_binder, create_key, get_binder, id_of, owned, place,
    set_username, slot_positions,
};
use super::harness::*;
use crate::entities::prelude::{BinderReservation, Card};
use crate::entities::{binder_reservation, card};
use crate::handlers::shared::type_line::primary_type;

pub(super) fn dmu(n: i32) -> String {
    format!("dummy-dmu-{n:04}")
}

pub(super) async fn import(
    app: &TestApp,
    token: &str,
    binder: i64,
    body: Value,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/api/binders/mtg/{binder}/import"),
        token,
        body,
    )
    .await
}

async fn preview(app: &TestApp, token: &str, body: Value) -> (StatusCode, Value) {
    call(app, "POST", "/api/binders/mtg/import/preview", token, body).await
}

pub(super) fn set(code: &str) -> Value {
    json!({ "kind": "set", "code": code })
}

pub(super) fn reserved_positions(detail: &Value) -> Vec<i64> {
    detail["reserved"]
        .as_array()
        .expect("reserved")
        .iter()
        .map(|s| s["position"].as_i64().expect("position"))
        .collect()
}

pub(super) fn slot_cards(detail: &Value) -> Vec<String> {
    detail["slots"]
        .as_array()
        .expect("slots")
        .iter()
        .map(|s| s["card"]["id"].as_str().expect("card id").to_string())
        .collect()
}

pub(super) fn reserved_card_at(detail: &Value, position: i64) -> String {
    detail["reserved"]
        .as_array()
        .expect("reserved")
        .iter()
        .find(|s| s["position"] == position)
        .unwrap_or_else(|| panic!("no reservation at {position}: {detail:?}"))["card"]["id"]
        .as_str()
        .expect("card id")
        .to_string()
}

#[tokio::test]
async fn the_import_routes_prove_ownership_and_refuse_read_only_keys() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "alice@example.com", PW).await;
    let (bob, _) = register(&app, "bob@example.com", PW).await;
    let id = id_of(&create_binder(&app, &alice, json!({ "name": "A", "linked": false })).await);
    let (status, _) = import(
        &app,
        &alice,
        id,
        json!({ "source": set("dmu"), "leave_gaps": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let base = format!("/api/binders/mtg/{id}");
    for (method, uri, body) in [
        (
            "POST",
            format!("{base}/import"),
            Some(json!({ "source": set("slz") })),
        ),
        ("DELETE", format!("{base}/reservations"), None),
        ("DELETE", format!("{base}/reservations/0"), None),
    ] {
        let (status, _) = match body {
            Some(body) => call(&app, method, &uri, &bob, body).await,
            None => bare(&app, method, &uri, &bob).await,
        };
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}");
    }
    let (status, _) = preview(
        &app,
        &bob,
        json!({ "import": { "source": set("slz") }, "binder_id": id }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A read-only key may plan but never write.
    let key = create_key(&app, &alice, "read").await;
    let (status, out) = import(&app, &key, id, json!({ "source": set("slz") })).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{out:?}");
    assert_eq!(out["code"], "read_only_credential");
    for uri in [
        format!("{base}/reservations"),
        format!("{base}/reservations/0"),
    ] {
        let (status, _) = bare(&app, "DELETE", &uri, &key).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
    }
    let (status, _) = call(
        &app,
        "POST",
        "/api/binders/mtg",
        &key,
        json!({ "name": "x", "linked": false, "import": { "source": set("slz") } }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, out) = preview(
        &app,
        &key,
        json!({ "import": { "source": set("slz") }, "binder_id": id }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // Nothing moved: the standalone set import is still all there is.
    assert_eq!(
        get_binder(&app, &alice, id).await["summary"]["card_count"],
        13
    );
}

#[tokio::test]
async fn a_linked_set_import_places_what_is_owned_with_or_without_gaps_across_binders() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "owner@example.com", PW).await;
    adjust(&app, &access, &dmu(2), 1).await;
    adjust(&app, &access, &dmu(5), 1).await;

    let first =
        id_of(&create_binder(&app, &access, json!({ "name": "Set", "linked": true })).await);
    let (status, out) = import(
        &app,
        &access,
        first,
        json!({ "source": set("dmu"), "leave_gaps": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let plan = &out["plan"];
    assert_eq!(plan["source_name"], "Dummy Universe");
    assert_eq!(
        (
            plan["total"].as_i64(),
            plan["placed"].as_i64(),
            plan["reserved"].as_i64()
        ),
        (Some(13), Some(2), Some(11))
    );
    assert_eq!(plan["uncovered"], 0);
    assert_eq!(plan["start_position"], 0);
    assert_eq!(out["added_to_collection"], 0);
    let detail = &out["binder"];
    // Collector order: 0002 at slot 1 and 0005 at slot 4, every other printing a gap.
    assert_eq!(slot_positions(detail), [1, 4]);
    assert_eq!(slot_cards(detail), [dmu(2), dmu(5)]);
    assert_eq!(
        reserved_positions(detail),
        [0, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12]
    );
    assert_eq!(reserved_card_at(detail, 0), dmu(1));
    assert_eq!(reserved_card_at(detail, 12), dmu(13));
    // A reservation is not a copy.
    assert_eq!(detail["summary"]["card_count"], 2);
    assert_eq!(detail["summary"]["reserved_count"], 11);
    assert_eq!(detail["summary"]["missing_count"], 0);
    // The collection is untouched.
    assert_eq!(owned(&app, &access, &dmu(2)).await, (1, 0));

    // A second linked binder: every owned copy is already allocated → nothing to import.
    let second =
        id_of(&create_binder(&app, &access, json!({ "name": "Two", "linked": true })).await);
    let (status, out) = import(&app, &access, second, json!({ "source": set("dmu") })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert!(out["code"].is_null());
    // One more copy of 0002: the packed import (no gaps) takes exactly it, at slot 0.
    adjust(&app, &access, &dmu(2), 1).await;
    let (status, out) = import(&app, &access, second, json!({ "source": set("dmu") })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["plan"]["placed"], 1);
    assert_eq!(out["plan"]["reserved"], 0);
    assert_eq!(slot_positions(&out["binder"]), [0]);
    assert_eq!(slot_cards(&out["binder"]), [dmu(2)]);
    assert!(reserved_positions(&out["binder"]).is_empty());
}

#[tokio::test]
async fn fill_all_on_a_linked_binder_refuses_then_adds_exactly_the_uncovered_copies() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "all@example.com", PW).await;
    adjust(&app, &access, &dmu(3), 1).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "All", "linked": true })).await);
    let body = json!({ "source": set("dmu"), "fill": "all" });

    let (status, out) = import(&app, &access, id, body.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(out["code"], "not_in_collection");
    assert!(
        out["error"]
            .as_str()
            .unwrap_or("")
            .contains("12 of these copies")
    );
    assert_eq!(
        get_binder(&app, &access, id).await["summary"]["card_count"],
        0
    );
    assert_eq!(owned(&app, &access, &dmu(1)).await, (0, 0));

    let mut with_add = body.clone();
    with_add["add_to_collection"] = json!(true);
    let (status, out) = import(&app, &access, id, with_add).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["added_to_collection"], 12);
    assert_eq!(out["plan"]["uncovered"], 12);
    assert_eq!(out["plan"]["placed"], 13);
    assert_eq!(out["binder"]["summary"]["card_count"], 13);
    assert_eq!(out["binder"]["summary"]["missing_count"], 0);
    // The owned copy wasn't charged again; every other printing gained exactly one.
    assert_eq!(owned(&app, &access, &dmu(3)).await, (1, 0));
    assert_eq!(owned(&app, &access, &dmu(1)).await, (1, 0));
    assert_eq!(owned(&app, &access, &dmu(13)).await, (1, 0));

    // add_to_collection with fill "owned" is a plain 422.
    let (status, out) = import(
        &app,
        &access,
        id,
        json!({ "source": set("slz"), "fill": "owned", "add_to_collection": true }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(out["code"].is_null());
}

#[tokio::test]
async fn a_standalone_binder_takes_a_whole_set_and_never_reads_the_collection() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "standalone@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "Buy", "linked": false })).await);
    for refused in [
        json!({ "source": set("dmu"), "fill": "owned" }),
        json!({ "source": set("dmu"), "add_to_collection": true }),
        json!({ "source": set("dmu"), "surprise": 1 }),
        json!({ "source": { "kind": "set", "code": "dmu", "extra": 1 } }),
        json!({ "source": { "kind": "deck", "id": "1" } }),
        json!({ "source": set("dmu"), "order": "price" }),
    ] {
        let (status, _) = import(&app, &access, id, refused.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    }
    let (status, _) = import(&app, &access, id, json!({ "source": set("nope") })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, out) = import(&app, &access, id, json!({ "source": set("DMU") })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["plan"]["placed"], 13);
    assert_eq!(out["added_to_collection"], 0);
    let expected: Vec<String> = (1..=13).map(dmu).collect();
    assert_eq!(slot_cards(&out["binder"]), expected);
    assert_eq!(
        slot_positions(&out["binder"]),
        (0..13).collect::<Vec<i64>>()
    );
    assert_eq!(owned(&app, &access, &dmu(1)).await, (0, 0));
}

/// Insert a foil-★ printing folded onto `dmu(n)` (as the catalog's fold would) and return its
/// external id.
pub(super) async fn insert_folded_star(app: &TestApp, n: i32) -> String {
    let base = Card::find()
        .filter(card::Column::ExternalId.eq(dmu(n)))
        .one(&app.state.db)
        .await
        .expect("base query")
        .expect("base card");
    let external = format!("{}-star", dmu(n));
    card::Model {
        id: 900_000 + n,
        external_id: external.clone(),
        collector_number: format!("{n}★"),
        collector_number_int: Some(n),
        set_code: "dmu".into(),
        set_name: base.set_name.clone(),
        name: base.name.clone(),
        type_line: base.type_line.clone(),
        finishes: Some("foil".into()),
        folded_onto_id: Some(base.id),
        ..crate::test_support::card_model(900_000 + n)
    }
    .into_active_model()
    .insert(&app.state.db)
    .await
    .expect("insert star");
    external
}

#[tokio::test]
async fn a_held_foil_star_covers_its_base_entry_and_fills_its_reserved_slot() {
    let app = test_app_with_catalog().await;
    let star = insert_folded_star(&app, 3).await;
    let (access, _) = register(&app, "star@example.com", PW).await;
    let (status, out) = call(
        &app,
        "POST",
        &format!("/api/collection/mtg/cards/{star}/adjust"),
        &access,
        json!({ "foil_quantity_delta": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    let id = id_of(&create_binder(&app, &access, json!({ "name": "S", "linked": true })).await);
    let (status, out) = import(
        &app,
        &access,
        id,
        json!({ "source": set("dmu"), "leave_gaps": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // Still 13 entries (the folded ★ is not a printing of its own); the ★ fills slot 2.
    assert_eq!(out["plan"]["total"], 13);
    assert_eq!(slot_positions(&out["binder"]), [2]);
    assert_eq!(slot_cards(&out["binder"]), std::slice::from_ref(&star));
    assert_eq!(out["binder"]["slots"][0]["foil"], true);
    assert_eq!(out["binder"]["summary"]["missing_count"], 0);

    // Another owner who holds nothing gets every printing as a gap; placing the ★ without a
    // position then takes its base's reserved slot.
    let (second, _) = register(&app, "star2@example.com", PW).await;
    let linked = id_of(&create_binder(&app, &second, json!({ "name": "L", "linked": true })).await);
    let (status, out) = import(
        &app,
        &second,
        linked,
        json!({ "source": set("dmu"), "leave_gaps": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["plan"]["reserved"], 13);
    let (status, out) = place(
        &app,
        &second,
        linked,
        json!([{ "card_id": star, "foil": true }]),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([2]));
    assert!(!reserved_positions(&out["binder"]).contains(&2));
}

#[tokio::test]
async fn a_product_imports_its_guaranteed_cards_and_a_booster_is_refused() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "product@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "P", "linked": false })).await);

    let product = |id: &str| json!({ "source": { "kind": "product", "id": id } });
    let (status, out) = import(&app, &access, id, product("900002")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert!(
        out["error"]
            .as_str()
            .unwrap_or("")
            .contains("no fixed card list")
    );
    let (status, _) = import(&app, &access, id, product("999999")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, out) = import(&app, &access, id, product("900004")).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["plan"]["source_name"], "Dummy Universe Commander Deck");
    assert_eq!(out["plan"]["total"], 3);
    assert_eq!(slot_cards(&out["binder"]), [dmu(1), dmu(2), dmu(13)]);

    // The bundle guarantees its two direct cards and the five lands packed in its unlisted
    // land pack — never its booster pool or the land pack's "may be" card.
    let (status, out) = preview(
        &app,
        &access,
        json!({ "import": product("900003"), "linked": false }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["total"], 7);
}

#[tokio::test]
async fn name_and_type_orders_sort_the_slots() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "order@example.com", PW).await;

    let by_name =
        id_of(&create_binder(&app, &access, json!({ "name": "N", "linked": false })).await);
    let (status, out) = import(
        &app,
        &access,
        by_name,
        json!({ "source": set("dmb"), "order": "name" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let names: Vec<String> = out["binder"]["slots"]
        .as_array()
        .expect("slots")
        .iter()
        .map(|s| s["card"]["name"].as_str().expect("name").to_lowercase())
        .collect();
    assert!(names.len() > 20);
    assert!(names.windows(2).all(|w| w[0] <= w[1]), "{names:?}");

    let by_type =
        id_of(&create_binder(&app, &access, json!({ "name": "T", "linked": false })).await);
    let (status, out) = import(
        &app,
        &access,
        by_type,
        json!({ "source": set("dmb"), "order": "type" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    const ORDER: [&str; 8] = [
        "creature",
        "planeswalker",
        "battle",
        "instant",
        "sorcery",
        "artifact",
        "enchantment",
        "land",
    ];
    let keys: Vec<(usize, String, String)> = out["binder"]["slots"]
        .as_array()
        .expect("slots")
        .iter()
        .map(|s| {
            let line = s["card"]["type_line"].as_str();
            let bucket = match primary_type(line).map(str::to_ascii_lowercase) {
                Some(t) => match ORDER.iter().position(|o| *o == t) {
                    Some(rank) => (rank, String::new()),
                    None => (ORDER.len(), t),
                },
                None => (ORDER.len() + 1, String::new()),
            };
            let name = s["card"]["name"].as_str().expect("name").to_lowercase();
            (bucket.0, bucket.1, name)
        })
        .collect();
    assert!(keys.windows(2).all(|w| w[0] <= w[1]), "{keys:?}");
    // More than one bucket, so the order actually did something.
    assert!(
        keys.first().map(|k| k.0) != keys.last().map(|k| k.0),
        "{keys:?}"
    );
}

#[tokio::test]
async fn an_import_appends_after_the_last_taken_slot_and_never_overflows() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "append@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "A", "linked": false })).await);
    let (status, _) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(1), "position": 4 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Default next_page on a 3 × 3 binder: page 0 holds slot 4, so the import starts at 9.
    let (status, out) = import(&app, &access, id, json!({ "source": set("slz") })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["plan"]["start_position"], 9);
    assert_eq!(slot_positions(&out["binder"]), [4, 9, 10, 11, 12, 13, 14]);
    // next_slot: right after the last taken slot.
    let (status, out) = import(
        &app,
        &access,
        id,
        json!({ "source": set("sld"), "start": "next_slot" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["plan"]["start_position"], 15);
    assert_eq!(out["binder"]["summary"]["card_count"], 13);

    // Near the cap: a copy at 1075, then a 13-printing import from 1076 needs 13 of 4.
    let (status, _) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(2), "position": 1075 }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body = json!({ "source": set("dmu"), "start": "next_slot" });
    let (status, plan) = preview(&app, &access, json!({ "import": body, "binder_id": id })).await;
    assert_eq!(status, StatusCode::OK, "{plan:?}");
    assert_eq!(plan["fits"], false);
    assert_eq!(
        (
            plan["start_position"].as_i64(),
            plan["slots_needed"].as_i64(),
            plan["slots_available"].as_i64()
        ),
        (Some(1076), Some(13), Some(4))
    );
    let (status, out) = import(&app, &access, id, body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert!(out["error"].as_str().unwrap_or("").contains("13 slots"));
    // Nothing written, nothing truncated.
    assert_eq!(
        get_binder(&app, &access, id).await["summary"]["card_count"],
        14
    );
}

#[tokio::test]
async fn the_preview_is_the_import_and_writes_nothing() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "preview@example.com", PW).await;
    adjust(&app, &access, &dmu(7), 2).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "P", "linked": true })).await);
    let before = get_binder(&app, &access, id).await;

    for spec in [
        json!({ "source": set("dmu"), "leave_gaps": true }),
        json!({ "source": set("dmu") }),
        json!({ "source": set("dmu"), "fill": "all" }),
    ] {
        let (status, plan) = preview(
            &app,
            &access,
            json!({ "import": spec.clone(), "binder_id": id }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan:?}");
        if spec["fill"] == "all" {
            assert_eq!(plan["uncovered"], 12);
            assert_eq!(plan["placed"], 13);
        }
    }
    // The dry run wrote nothing — not even the binder's timestamp.
    assert_eq!(get_binder(&app, &access, id).await, before);
    assert_eq!(owned(&app, &access, &dmu(1)).await, (0, 0));

    // The real import carries out exactly the plan the dry run reported.
    let spec = json!({ "source": set("dmu"), "leave_gaps": true, "order": "name" });
    let (_, planned) = preview(
        &app,
        &access,
        json!({ "import": spec.clone(), "binder_id": id }),
    )
    .await;
    let (status, out) = import(&app, &access, id, spec).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["plan"], planned);

    // A new binder's plan: `linked` + shape; exactly one of binder_id / linked.
    let (status, plan) = preview(
        &app,
        &access,
        json!({ "import": { "source": set("dmu") }, "linked": false, "rows": 2, "cols": 2 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{plan:?}");
    assert_eq!(
        (plan["placed"].as_i64(), plan["start_position"].as_i64()),
        (Some(13), Some(0))
    );
    for bad in [
        json!({ "import": { "source": set("dmu") } }),
        json!({ "import": { "source": set("dmu") }, "binder_id": id, "linked": true }),
        json!({ "import": { "source": set("dmu") }, "binder_id": id, "rows": 2 }),
        json!({ "import": { "source": set("dmu") }, "linked": true, "rows": 9 }),
        json!({ "import": { "source": set("dmu"), "fill": "owned" }, "linked": false }),
        json!({ "import": { "source": set("dmu"), "add_to_collection": true }, "linked": true }),
    ] {
        let (status, _) = preview(&app, &access, bad.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
}

async fn binder_count(app: &TestApp, token: &str) -> Option<usize> {
    let (_, _, list) = send(app, get_with_bearer("/api/binders/mtg", token)).await;
    list["data"].as_array().map(Vec::len)
}

#[tokio::test]
async fn create_with_import_is_one_transaction() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "create@example.com", PW).await;
    for (body, status) in [
        (
            json!({ "name": "x", "linked": true, "import": { "source": set("dmu"), "fill": "all" } }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "name": "x", "linked": false, "import": { "source": { "kind": "product", "id": "900002" } } }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "name": "x", "linked": false, "import": { "source": set("nope") } }),
            StatusCode::NOT_FOUND,
        ),
        (
            json!({ "name": "x", "linked": true, "import": { "source": set("dmu") } }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (got, out) = call(&app, "POST", "/api/binders/mtg", &access, body.clone()).await;
        assert_eq!(got, status, "{body} -> {out:?}");
    }
    assert_eq!(binder_count(&app, &access).await, Some(0));

    let (status, out) = call(
        &app,
        "POST",
        "/api/binders/mtg",
        &access,
        json!({
            "name": "Universe",
            "linked": true,
            "import": { "source": set("dmu"), "fill": "all", "add_to_collection": true },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["summary"]["card_count"], 13);
    assert_eq!(out["summary"]["missing_count"], 0);
    assert_eq!(owned(&app, &access, &dmu(4)).await, (1, 0));
    assert_eq!(binder_count(&app, &access).await, Some(1));
}

#[tokio::test]
async fn reservations_end_when_a_card_lands_and_are_owner_only() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "gaps@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "G", "linked": true })).await);
    // Nothing owned: every printing is a gap.
    let (status, out) = import(
        &app,
        &access,
        id,
        json!({ "source": set("dmu"), "leave_gaps": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(
        reserved_positions(&out["binder"]),
        (0..13).collect::<Vec<i64>>()
    );

    // The public read never carries a reservation.
    let handle = set_username(&app, &access, "gapper").await;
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

    // An explicit placement of any card on a reserved slot takes it.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": "dummy-dmb-0001", "position": 5 }]),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert!(!reserved_positions(&out["binder"]).contains(&5));
    // A position-less placement of a reserved printing takes its slot…
    let (status, out) = place(&app, &access, id, json!([{ "card_id": dmu(8) }]), true).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([7]));
    // …and of any other card skips every reserved slot.
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": "dummy-dmb-0002" }]),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([13]));
    // A move onto a reserved slot takes it.
    let (status, out) = call(
        &app,
        "POST",
        &format!("/api/binders/mtg/{id}/cards/move"),
        &access,
        json!({ "from": 13, "to": 0 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(reserved_positions(&out), [1, 2, 3, 4, 6, 8, 9, 10, 11, 12]);
    assert_eq!(out["summary"]["reserved_count"], 10);
    assert_eq!(out["summary"]["card_count"], 3);

    // Clear one, then (again) a 404; clear all.
    let base = format!("/api/binders/mtg/{id}/reservations");
    let (status, out) = bare(&app, "DELETE", &format!("{base}/1"), &access).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert!(!reserved_positions(&out).contains(&1));
    let (status, _) = bare(&app, "DELETE", &format!("{base}/1"), &access).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, out) = bare(&app, "DELETE", &base, &access).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["reserved"], json!([]));
    assert_eq!(out["summary"]["card_count"], 3);

    // Deleting the binder takes its reservations with it.
    let (status, _) = import(
        &app,
        &access,
        id,
        json!({ "source": set("slz"), "leave_gaps": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = bare(&app, "DELETE", &format!("/api/binders/mtg/{id}"), &access).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let left = BinderReservation::find()
        .filter(binder_reservation::Column::BinderId.eq(i32::try_from(id).expect("id")))
        .all(&app.state.db)
        .await
        .expect("reservations");
    assert!(left.is_empty());
}
