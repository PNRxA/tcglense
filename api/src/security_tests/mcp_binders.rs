//! The MCP binder tools, driven through the real router over the seeded dummy catalog (set
//! `dmu`: printings `0001`–`0013`; the reprint pair `dummy-dmb-0080` / `dummy-dmu-0013` is one
//! card in two sets): `list_binders` / `get_binder` agreeing with the REST list and detail (the
//! gaps' `fill_copy` and `fillable_count` the route's own, the `at` locators, the paging),
//! `find_binders_with_card` finding a printing other than the one named, `get_buy_list`'s
//! `binder` source answering the REST gaps' shopping list, and the two gap writes —
//! `fill_binder_gaps` and `add_binder_gaps_to_wish_list` — whose previews write nothing and
//! answer what the real call then does, refused for a read-only credential, a foreign binder the
//! one "binder not found" on every tool, and the `Import` class charged (previews included)
//! against the very bucket the REST routes drain.

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};

use super::binder_import::{dmu, import, set};
use super::binders::{
    adjust, bare, create_binder, get_binder as rest_detail, id_of, place, user_id,
};
use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};
use crate::entities::prelude::{BinderCard, BinderReservation, WishlistItem};
use crate::entities::{binder_card, binder_reservation, wishlist_item};

const RELIC_DMB: &str = "dummy-dmb-0080";
const RELIC_DMU: &str = "dummy-dmu-0013";

/// A linked 3 × 3 binder holding the whole `dmu` set: `0002` (owned) placed at slot 1, every
/// other printing a gap at slot `n - 1`. Returns its id.
async fn set_binder(app: &TestApp, session: &str, name: &str) -> i64 {
    adjust(app, session, &dmu(2), 1).await;
    let id = id_of(&create_binder(app, session, json!({ "name": name, "linked": true })).await);
    let (status, out) = import(
        app,
        session,
        id,
        json!({ "source": set("dmu"), "leave_gaps": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["binder"]["summary"]["reserved_count"], 12);
    id
}

/// Every slot and reservation row of a binder — what a refused call or a preview must leave
/// exactly as it was.
async fn binder_rows(app: &TestApp, binder: i64) -> String {
    let id = i32::try_from(binder).expect("id");
    format!(
        "{:?}\n{:?}",
        BinderCard::find()
            .filter(binder_card::Column::BinderId.eq(id))
            .all(&app.state.db)
            .await
            .unwrap(),
        BinderReservation::find()
            .filter(binder_reservation::Column::BinderId.eq(id))
            .all(&app.state.db)
            .await
            .unwrap(),
    )
}

async fn wishlist(app: &TestApp, user: i32) -> String {
    format!(
        "{:?}",
        WishlistItem::find()
            .filter(wishlist_item::Column::UserId.eq(user))
            .all(&app.state.db)
            .await
            .unwrap()
    )
}

fn ids(items: &Value) -> Vec<String> {
    items
        .as_array()
        .expect("items")
        .iter()
        .map(|row| row["id"].as_str().expect("card id").to_string())
        .collect()
}

#[tokio::test]
async fn list_and_get_binder_answer_the_rest_list_and_detail() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-binders@example.com", "read_write").await;
    let id = set_binder(&app, &session, "Dominaria United").await;
    // Now a free 0004 is held: its gap (slot 3) is the one the fill would cover.
    adjust(&app, &session, &dmu(4), 1).await;

    let listed = structured(&call(&app, &key, "list_binders", json!({})).await);
    assert_eq!(listed["total"], 1);
    let row = &listed["binders"][0];
    assert_eq!(row["binder_id"], id);
    assert_eq!(row["name"], "Dominaria United");
    assert_eq!(row["linked"], true);
    assert_eq!(row["card_count"], 1);
    assert_eq!(
        (row["rows"].clone(), row["cols"].clone()),
        (json!(3), json!(3))
    );
    assert_eq!(row["url"], format!("https://sitemap.test/binders/mtg/{id}"));

    let rest = rest_detail(&app, &session, id).await;
    let got = structured(&call(&app, &key, "get_binder", json!({ "binder_id": id })).await);
    // The summary is the route's own, every collection-derived figure included.
    assert_eq!(got["summary"], rest["summary"]);
    assert_eq!(got["summary"]["fillable_count"], 1);
    assert_eq!(got["binder"]["binder_id"], id);
    assert_eq!(got["cards"]["total"], 1);
    let card = &got["cards"]["items"][0];
    assert_eq!(card["id"], dmu(2));
    assert_eq!(card["at"], "page 1, pocket 2");
    assert_eq!(card["foil"], false);
    assert!(card.get("missing_from_collection").is_none(), "{card:?}");
    // Every gap, in reading order, with the route's own dry run.
    assert_eq!(got["gaps"]["total"], 12);
    let gaps = got["gaps"]["items"].as_array().expect("gaps");
    let expected: Vec<String> = (1..=13).filter(|n| *n != 2).map(dmu).collect();
    assert_eq!(ids(&got["gaps"]["items"]), expected);
    assert_eq!(gaps[0]["at"], "page 1, pocket 1");
    assert_eq!(gaps[11]["at"], "page 2, pocket 4");
    for gap in gaps {
        let fillable = gap["id"] == dmu(4);
        assert_eq!(gap["fill_copy"].is_object(), fillable, "{gap:?}");
    }
    assert!(got.get("unknown_cards").is_none() && got.get("unknown_gaps").is_none());

    // `show` picks the lists; `page` / `limit` page each with exact totals.
    let only_gaps = structured(
        &call(
            &app,
            &key,
            "get_binder",
            json!({ "binder_id": id, "show": "gaps", "limit": 5, "page": 3 }),
        )
        .await,
    );
    assert!(only_gaps.get("cards").is_none(), "{only_gaps:?}");
    assert_eq!(only_gaps["gaps"]["total"], 12);
    assert_eq!(only_gaps["gaps"]["has_more"], false);
    assert_eq!(ids(&only_gaps["gaps"]["items"]), [dmu(12), dmu(13)]);
    let only_cards = structured(
        &call(
            &app,
            &key,
            "get_binder",
            json!({ "binder_id": id, "show": "cards" }),
        )
        .await,
    );
    assert!(only_cards.get("gaps").is_none(), "{only_cards:?}");
    for (arguments, expected) in [
        (
            json!({ "binder_id": 0 }),
            "binder_id must be a positive integer",
        ),
        (
            json!({ "binder_id": id, "limit": 251 }),
            "limit must be between 1 and 250",
        ),
        (
            json!({ "binder_id": id, "page": 0 }),
            "page must be between 1",
        ),
    ] {
        let message = tool_error(&call(&app, &key, "get_binder", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
}

#[tokio::test]
async fn orphaned_slots_and_gaps_are_counted_off_the_details_own_rows() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-binder-orphans@example.com", "read_write").await;
    let id = set_binder(&app, &session, "Orphans").await;
    let binder_id = i32::try_from(id).expect("id");
    // One slot and two reservations whose catalog card is gone (no card has id `i32::MAX`).
    binder_card::ActiveModel {
        binder_id: Set(binder_id),
        position: Set(20),
        card_id: Set(i32::MAX),
        foil: Set(false),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    }
    .insert(&app.state.db)
    .await
    .expect("orphan slot");
    for position in [21, 22] {
        binder_reservation::ActiveModel {
            binder_id: Set(binder_id),
            position: Set(position),
            card_id: Set(i32::MAX),
            created_at: Set(chrono::Utc::now()),
            ..Default::default()
        }
        .insert(&app.state.db)
        .await
        .expect("orphan reservation");
    }

    let got = structured(&call(&app, &key, "get_binder", json!({ "binder_id": id })).await);
    // Counted, never listed: the listed totals are the live cards and gaps alone.
    assert_eq!(got["unknown_cards"], 1, "{got:?}");
    assert_eq!(got["unknown_gaps"], 2, "{got:?}");
    assert_eq!(got["cards"]["total"], 1);
    assert_eq!(got["gaps"]["total"], 12);
    // The summary is still the route's own (the orphan gaps out of `reserved_count`).
    let rest = rest_detail(&app, &session, id).await;
    assert_eq!(got["summary"], rest["summary"]);
    assert_eq!(rest["summary"]["reserved_count"], 12);
}

#[tokio::test]
async fn find_binders_with_card_finds_any_printing_and_says_where() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-binder-find@example.com", "read_write").await;
    let standalone =
        id_of(&create_binder(&app, &session, json!({ "name": "Relics", "linked": false })).await);
    // The dmu printing twice (one foil, the second on page 2), and nothing of the dmb one.
    let (status, out) = place(
        &app,
        &session,
        standalone,
        json!([
            { "card_id": RELIC_DMU, "position": 4 },
            { "card_id": RELIC_DMU, "position": 9, "foil": true },
        ]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // Another user's binder holding it is never listed.
    let (stranger, _) = user_with_key(&app, "mcp-binder-find-2@example.com", "read").await;
    let theirs = id_of(
        &create_binder(
            &app,
            &stranger,
            json!({ "name": "Theirs", "linked": false }),
        )
        .await,
    );
    let (status, _) = place(
        &app,
        &stranger,
        theirs,
        json!([{ "card_id": RELIC_DMU }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Asked by the other printing: found all the same.
    let found = structured(
        &call(
            &app,
            &key,
            "find_binders_with_card",
            json!({ "card_id": RELIC_DMB }),
        )
        .await,
    );
    assert_eq!(found["card"]["id"], RELIC_DMB);
    assert_eq!(found["total"], 1);
    let binder = &found["binders"][0];
    assert_eq!(binder["binder_id"], standalone);
    assert_eq!(
        (binder["quantity"].clone(), binder["foil_quantity"].clone()),
        (json!(1), json!(1))
    );
    let printing = &binder["printings"][0];
    assert_eq!(printing["card_id"], RELIC_DMU);
    assert_eq!(printing["set_code"], "dmu");
    assert_eq!(
        printing["at"],
        json!(["page 1, pocket 5", "page 2, pocket 1 (foil)"])
    );
    // The REST route still matches the exact printing only.
    let (status, _, rest) = send(
        &app,
        get_with_bearer(
            &format!("/api/binders/mtg/containing/{RELIC_DMB}"),
            &session,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest["data"], json!([]));
    let (status, _, rest) = send(
        &app,
        get_with_bearer(
            &format!("/api/binders/mtg/containing/{RELIC_DMU}"),
            &session,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest["data"][0]["positions"], json!([4, 9]));

    // A card no binder holds is an empty list; an unknown one its "not found".
    let none = structured(
        &call(
            &app,
            &key,
            "find_binders_with_card",
            json!({ "card_id": dmu(1) }),
        )
        .await,
    );
    assert_eq!(
        (none["binders"].clone(), none["total"].clone()),
        (json!([]), json!(0))
    );
    let message = tool_error(
        &call(
            &app,
            &key,
            "find_binders_with_card",
            json!({ "card_id": "no-such-card" }),
        )
        .await,
    );
    assert!(message.contains("not found"), "{message}");
}

#[tokio::test]
async fn the_binder_buy_list_is_the_rest_gaps_list_and_takes_only_its_binder() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-binder-buy@example.com", "read_write").await;
    let id = set_binder(&app, &session, "Buy").await;
    adjust(&app, &session, &dmu(4), 1).await;

    let (status, _, rest) = send(
        &app,
        get_with_bearer(
            &format!("/api/binders/mtg/{id}/reservations/buy-list"),
            &session,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    let list = structured(
        &call(
            &app,
            &key,
            "get_buy_list",
            json!({ "source": "binder", "binder_id": id }),
        )
        .await,
    );
    assert_eq!(list["source"], "binder");
    let mcp_rows: Vec<(Value, Value)> = list["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["card_id"].clone(), r["quantity"].clone()))
        .collect();
    let rest_rows: Vec<(Value, Value)> = rest["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["card_id"].clone(), r["quantity"].clone()))
        .collect();
    assert_eq!(mcp_rows, rest_rows);
    // The fillable gap (0004) is not one to buy.
    assert_eq!(list["total_cards"], 11);
    assert!(!mcp_rows.iter().any(|(id, _)| *id == dmu(4)));
    assert!(list["tcgplayer_mass_entry"]["url"].is_string());

    for (arguments, expected) in [
        (json!({ "source": "binder" }), "needs binder_id"),
        (
            json!({ "source": "wishlist", "binder_id": id }),
            "binder_id is for source",
        ),
        (
            json!({ "source": "binder", "binder_id": id, "deck_id": 1 }),
            "takes only binder_id",
        ),
    ] {
        let message = tool_error(&call(&app, &key, "get_buy_list", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
}

#[tokio::test]
async fn a_fill_previews_then_places_the_free_copies_and_refuses_a_standalone_binder() {
    let app = mcp_app().await;
    let email = "mcp-binder-fill@example.com";
    let (session, key) = user_with_key(&app, email, "read_write").await;
    let id = set_binder(&app, &session, "Fill").await;
    adjust(&app, &session, &dmu(4), 1).await;
    adjust(&app, &session, &dmu(9), 1).await;

    let before = binder_rows(&app, id).await;
    let preview = structured(
        &call(
            &app,
            &key,
            "fill_binder_gaps",
            json!({ "binder_id": id, "preview": true }),
        )
        .await,
    );
    assert_eq!(preview["preview"], true);
    assert_eq!(preview["filled"], 2);
    assert_eq!(preview["remaining"], 10);
    assert_eq!(ids(&preview["placed"]), [dmu(4), dmu(9)]);
    assert_eq!(preview["placed"][0]["at"], "page 1, pocket 4");
    assert_eq!(preview["placed"][1]["at"], "page 1, pocket 9");
    assert_eq!(preview["binder"]["binder_id"], id);
    // Nothing written: every slot and gap as it was, the detail's dry run unchanged.
    assert_eq!(binder_rows(&app, id).await, before);
    assert_eq!(
        rest_detail(&app, &session, id).await["summary"]["fillable_count"],
        2
    );

    let real = structured(&call(&app, &key, "fill_binder_gaps", json!({ "binder_id": id })).await);
    assert!(real.get("preview").is_none(), "{real:?}");
    assert_eq!(real["filled"], preview["filled"]);
    assert_eq!(real["remaining"], preview["remaining"]);
    assert_eq!(real["placed"], preview["placed"]);
    let detail = rest_detail(&app, &session, id).await;
    assert_eq!(detail["summary"]["card_count"], 3);
    assert_eq!(detail["summary"]["reserved_count"], 10);
    assert_eq!(detail["summary"]["fillable_count"], 0);
    // The collection is untouched (a fill adds nothing).
    assert_eq!(super::binders::owned(&app, &session, &dmu(4)).await, (1, 0));

    // Nothing left to fill: a no-op, nothing written.
    let after = binder_rows(&app, id).await;
    let again = structured(&call(&app, &key, "fill_binder_gaps", json!({ "binder_id": id })).await);
    assert_eq!(
        (again["filled"].clone(), again["placed"].clone()),
        (json!(0), json!([]))
    );
    assert_eq!(binder_rows(&app, id).await, after);

    // A standalone binder is the core's refusal, preview or not.
    let standalone =
        id_of(&create_binder(&app, &session, json!({ "name": "S", "linked": false })).await);
    for preview in [true, false] {
        let message = tool_error(
            &call(
                &app,
                &key,
                "fill_binder_gaps",
                json!({ "binder_id": standalone, "preview": preview }),
            )
            .await,
        );
        assert!(message.contains("standalone binder"), "{message}");
    }
}

#[tokio::test]
async fn the_wish_list_add_previews_then_raises_the_wish_list_once() {
    let app = mcp_app().await;
    let email = "mcp-binder-wish@example.com";
    let (session, key) = user_with_key(&app, email, "read_write").await;
    let user = user_id(&app, email).await;
    let id = set_binder(&app, &session, "Wish").await;
    adjust(&app, &session, &dmu(4), 1).await;

    let before = wishlist(&app, user).await;
    let rows_before = binder_rows(&app, id).await;
    let preview = structured(
        &call(
            &app,
            &key,
            "add_binder_gaps_to_wish_list",
            json!({ "binder_id": id, "preview": true }),
        )
        .await,
    );
    assert_eq!(preview["preview"], true);
    assert_eq!(preview["binder"]["name"], "Wish");
    assert_eq!(preview["added"], 11);
    assert_eq!(preview["cards_added"], 11);
    assert_eq!(preview["already_wanted"], 0);
    assert_eq!(preview["skipped_fillable"], 1);
    assert_eq!(wishlist(&app, user).await, before);
    assert_eq!(binder_rows(&app, id).await, rows_before);

    let real = structured(
        &call(
            &app,
            &key,
            "add_binder_gaps_to_wish_list",
            json!({ "binder_id": id }),
        )
        .await,
    );
    assert!(real.get("preview").is_none(), "{real:?}");
    for field in ["added", "cards_added", "already_wanted", "skipped_fillable"] {
        assert_eq!(real[field], preview[field], "{field}");
    }
    assert_ne!(wishlist(&app, user).await, before);
    assert_eq!(binder_rows(&app, id).await, rows_before);
    // Raised to at least the gaps: a second call (and its preview) adds nothing.
    let again = structured(
        &call(
            &app,
            &key,
            "add_binder_gaps_to_wish_list",
            json!({ "binder_id": id }),
        )
        .await,
    );
    assert_eq!(
        (again["added"].clone(), again["already_wanted"].clone()),
        (json!(0), json!(11))
    );
}

#[tokio::test]
async fn a_foreign_binder_is_not_found_everywhere_and_a_read_only_key_writes_nothing() {
    let app = mcp_app().await;
    let (alice, _) = user_with_key(&app, "mcp-binder-alice@example.com", "read_write").await;
    let alice_id = user_id(&app, "mcp-binder-alice@example.com").await;
    let id = set_binder(&app, &alice, "Alice's").await;
    adjust(&app, &alice, &dmu(4), 1).await;
    let (_, bob) = user_with_key(&app, "mcp-binder-bob@example.com", "read_write").await;
    let bob_id = user_id(&app, "mcp-binder-bob@example.com").await;
    let rows = binder_rows(&app, id).await;

    for (tool, arguments) in [
        ("get_binder", json!({ "binder_id": id })),
        (
            "get_buy_list",
            json!({ "source": "binder", "binder_id": id }),
        ),
        ("fill_binder_gaps", json!({ "binder_id": id })),
        (
            "fill_binder_gaps",
            json!({ "binder_id": id, "preview": true }),
        ),
        ("add_binder_gaps_to_wish_list", json!({ "binder_id": id })),
        (
            "add_binder_gaps_to_wish_list",
            json!({ "binder_id": id, "preview": true }),
        ),
        ("get_binder", json!({ "binder_id": 999_999 })),
    ] {
        let message = tool_error(&call(&app, &bob, tool, arguments.clone()).await);
        assert_eq!(message, "binder not found", "{tool} {arguments}");
    }
    // Bob's list never shows Alice's binder; nothing of hers moved, nothing of his was wished.
    let listed = structured(&call(&app, &bob, "list_binders", json!({})).await);
    assert_eq!(listed["total"], 0);
    assert_eq!(binder_rows(&app, id).await, rows);
    assert_eq!(wishlist(&app, bob_id).await, "[]");

    // A read-only key reads her binder but both writes — previews too — are refused first.
    let (status, body) = super::binders::call(
        &app,
        "POST",
        "/api/auth/api-keys",
        &alice,
        json!({ "name": "ro", "scope": "read" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let read_key = body["key"].as_str().expect("key").to_string();
    structured(&call(&app, &read_key, "get_binder", json!({ "binder_id": id })).await);
    let wished = wishlist(&app, alice_id).await;
    for tool in ["fill_binder_gaps", "add_binder_gaps_to_wish_list"] {
        for preview in [true, false] {
            let message = tool_error(
                &call(
                    &app,
                    &read_key,
                    tool,
                    json!({ "binder_id": id, "preview": preview }),
                )
                .await,
            );
            assert!(message.contains("read-only"), "{tool}: {message}");
        }
    }
    assert_eq!(binder_rows(&app, id).await, rows);
    assert_eq!(wishlist(&app, alice_id).await, wished);
}

#[tokio::test]
async fn both_gap_writes_charge_the_import_class_the_rest_routes_drain() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-binder-rate@example.com", "read_write").await;
    let id = id_of(&create_binder(&app, &session, json!({ "name": "Rate", "linked": true })).await);

    // Previews charge it too: they do the same work.
    let mut passed = 0;
    let refusal = loop {
        let result = call(
            &app,
            &key,
            "fill_binder_gaps",
            json!({ "binder_id": id, "preview": true }),
        )
        .await;
        if result["isError"] == true {
            break tool_error(&result);
        }
        passed += 1;
        assert!(passed < 20, "the Import class never limited the fill");
    };
    assert!(passed >= 10, "refused after only {passed} fills: {refusal}");
    assert!(refusal.contains("rate limited"), "{refusal}");
    assert!(refusal.contains("nothing was placed"), "{refusal}");
    // The one budget: the wish-list add is refused, and so are the REST import-class routes.
    let message = tool_error(
        &call(
            &app,
            &key,
            "add_binder_gaps_to_wish_list",
            json!({ "binder_id": id }),
        )
        .await,
    );
    assert!(message.contains("rate limited"), "{message}");
    assert!(message.contains("nothing was added"), "{message}");
    let (status, _) = bare(
        &app,
        "POST",
        &format!("/api/binders/mtg/{id}/reservations/fill"),
        &session,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    // The General-class reads still answer.
    structured(&call(&app, &key, "get_binder", json!({ "binder_id": id })).await);
    structured(&call(&app, &key, "list_binders", json!({})).await);
}
