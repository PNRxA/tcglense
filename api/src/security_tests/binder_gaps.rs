//! A binder's **gaps to buy** — every reserved slot whose card still exists, minus (linked
//! only) the gaps the collection can fill right now — through both readers: the shopping list
//! (`GET …/reservations/buy-list`, the shared `BuyList` rows, one row per reserved printing
//! with its gap count, regular copies, no products) and the wish-list add
//! (`POST …/reservations/wishlist`, "raise to at least", regular + foil already wanted counted,
//! idempotent, the wish list's analytics version bumped only when a copy was added, the binder
//! untouched); a foreign binder is the one 404 on both, a read-only key reads the list but
//! can't write. And the placement's `reserved_only` flag: a copy lands only on a gap reserved
//! for it (`no_reserved_gap` otherwise, nothing written), never with an explicit position.
//!
//! Drives the real router over the seeded dummy catalog (set `dmu`: printings `0001`–`0013`).

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::binder_import::{dmu, import, insert_folded_star, reserved_positions, set};
use super::binders::{
    PW, adjust, bare, call, create_binder, create_key, get_binder, id_of, owned, place,
    slot_positions, user_id,
};
use super::harness::*;
use crate::analytics_cache::HoldingsSurface;
use crate::entities::prelude::{Card, WishlistItem};
use crate::entities::{card, wishlist_item};

async fn buy_list(app: &TestApp, token: &str, binder: i64) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        get_with_bearer(
            &format!("/api/binders/mtg/{binder}/reservations/buy-list"),
            token,
        ),
    )
    .await;
    (status, body)
}

async fn to_wishlist(app: &TestApp, token: &str, binder: i64) -> (StatusCode, Value) {
    bare(
        app,
        "POST",
        &format!("/api/binders/mtg/{binder}/reservations/wishlist"),
        token,
    )
    .await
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

/// `(card_id, quantity, foil_quantity)` of every buy-list row, in order.
fn rows(list: &Value) -> Vec<(String, i64, i64)> {
    list["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .map(|row| {
            (
                row["card_id"].as_str().expect("card id").to_string(),
                row["quantity"].as_i64().expect("quantity"),
                row["foil_quantity"].as_i64().expect("foil"),
            )
        })
        .collect()
}

/// The wish list's stored `(quantity, foil_quantity)` of a printing, `None` when not wanted.
async fn wanted(app: &TestApp, user: i32, external_id: &str) -> Option<(i32, i32)> {
    let card = Card::find()
        .filter(card::Column::ExternalId.eq(external_id))
        .one(&app.state.db)
        .await
        .expect("card")
        .expect("card exists");
    WishlistItem::find()
        .filter(wishlist_item::Column::UserId.eq(user))
        .filter(wishlist_item::Column::CardId.eq(card.id))
        .one(&app.state.db)
        .await
        .expect("wish row")
        .map(|row| (row.quantity, row.foil_quantity))
}

async fn wishlist_rows(app: &TestApp, user: i32) -> usize {
    WishlistItem::find()
        .filter(wishlist_item::Column::UserId.eq(user))
        .all(&app.state.db)
        .await
        .expect("wish rows")
        .len()
}

/// The wish list's analytics holdings version (the prefix of a body key).
async fn wishlist_version(app: &TestApp, user: i32) -> String {
    let key = app
        .state
        .analytics_cache
        .surface_body_key(HoldingsSurface::Wishlist, user, "mtg", "breakdown", "")
        .await
        .expect("in-memory analytics cache");
    key.rsplit_once(':').expect("dated key").0.to_owned()
}

async fn want(app: &TestApp, token: &str, card: &str, body: Value) {
    let (status, out) = call(
        app,
        "POST",
        &format!("/api/wishlist/mtg/cards/{card}/adjust"),
        token,
        body,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
}

#[tokio::test]
async fn the_buy_list_is_the_gaps_the_collection_cant_fill_folded_per_printing() {
    let app = test_app_with_catalog().await;
    let star = insert_folded_star(&app, 3).await;
    let (access, _) = register(&app, "gapbuyer@example.com", PW).await;
    adjust(&app, &access, &dmu(2), 1).await;

    // Linked, a set import with gaps: 0002 is placed (slot 1), every other printing reserved
    // at slot n - 1.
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

    // Every gap is one to buy, in the order the binder reads.
    let (status, list) = buy_list(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    let expected: Vec<(String, i64, i64)> = (1..=13)
        .filter(|n| *n != 2)
        .map(|n| (dmu(n), 1, 0))
        .collect();
    assert_eq!(rows(&list), expected);
    assert_eq!(list["products"], json!([]));
    assert_eq!(list["total_cards"], 12);
    assert_eq!(list["total_products"], 0);
    assert_eq!(list["truncated"], false);
    assert!(list["cards"][0].get("tcgplayer_id").is_some());

    // Two more gaps for 0005 (a page slot past the set and a second one) fold into its row.
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(5), "position": 20 }, { "card_id": dmu(5) }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // Now the collection gets a 0004 and a foil ★ of 0003: those two gaps are fillable
    // (their `fill_copy`), so they leave the list.
    adjust(&app, &access, &dmu(4), 1).await;
    let (status, out) = call(
        &app,
        "POST",
        &format!("/api/collection/mtg/cards/{star}/adjust"),
        &access,
        json!({ "foil_quantity_delta": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(detail["summary"]["fillable_count"], 2);

    let (status, list) = buy_list(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    let listed = rows(&list);
    assert_eq!(listed.len(), 10);
    assert!(
        listed
            .iter()
            .all(|(card, ..)| *card != dmu(3) && *card != dmu(4))
    );
    assert!(listed.contains(&(dmu(5), 3, 0)), "{listed:?}");
    assert_eq!(list["total_cards"], 10);

    // A standalone binder never reads the collection: a gap for a held card is still to buy.
    let standalone =
        id_of(&create_binder(&app, &access, json!({ "name": "S", "linked": false })).await);
    let (status, out) = reserve(
        &app,
        &access,
        standalone,
        json!([
            { "card_id": dmu(6), "position": 4 },
            { "card_id": dmu(4), "position": 2 },
            { "card_id": dmu(4), "position": 9 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let (status, list) = buy_list(&app, &access, standalone).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    assert_eq!(rows(&list), [(dmu(4), 2, 0), (dmu(6), 1, 0)]);

    // No gaps: an empty list.
    let empty = id_of(&create_binder(&app, &access, json!({ "name": "E", "linked": true })).await);
    let (status, list) = buy_list(&app, &access, empty).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    assert_eq!(list["cards"], json!([]));
    assert_eq!(list["total_cards"], 0);
}

#[tokio::test]
async fn both_gap_routes_refuse_a_foreign_binder_and_the_write_a_read_only_key() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "gapalice@example.com", PW).await;
    let (bob, _) = register(&app, "gapbob@example.com", PW).await;
    let bob_id = user_id(&app, "gapbob@example.com").await;
    let id = id_of(&create_binder(&app, &alice, json!({ "name": "A", "linked": false })).await);
    let (status, _) = reserve(&app, &alice, id, json!([{ "card_id": dmu(1) }])).await;
    assert_eq!(status, StatusCode::OK);

    // Someone else's binder, an unknown one, another game: the one 404, nothing written.
    assert_eq!(buy_list(&app, &bob, id).await.0, StatusCode::NOT_FOUND);
    assert_eq!(to_wishlist(&app, &bob, id).await.0, StatusCode::NOT_FOUND);
    assert_eq!(wishlist_rows(&app, bob_id).await, 0);
    assert_eq!(
        buy_list(&app, &alice, 999_999).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        to_wishlist(&app, &alice, 999_999).await.0,
        StatusCode::NOT_FOUND
    );
    let (status, _) = bare(
        &app,
        "POST",
        &format!("/api/binders/nope/{id}/reservations/wishlist"),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        &app,
        get_with_bearer(
            &format!("/api/binders/nope/{id}/reservations/buy-list"),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Unauthenticated: 401.
    let (status, _, _) = send(
        &app,
        get(&format!("/api/binders/mtg/{id}/reservations/buy-list")),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A read-only key reads the list but can't add to the wish list.
    let alice_id = user_id(&app, "gapalice@example.com").await;
    let key = create_key(&app, &alice, "read").await;
    let (status, list) = buy_list(&app, &key, id).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    assert_eq!(rows(&list), [(dmu(1), 1, 0)]);
    let (status, out) = to_wishlist(&app, &key, id).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{out:?}");
    assert_eq!(out["code"], "read_only_credential");
    assert_eq!(wishlist_rows(&app, alice_id).await, 0);

    // The static segments are not a "clear slot `buy-list`/`wishlist`".
    for segment in ["buy-list", "wishlist"] {
        let (status, _) = bare(
            &app,
            "DELETE",
            &format!("/api/binders/mtg/{id}/reservations/{segment}"),
            &alice,
        )
        .await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{segment}");
    }
}

#[tokio::test]
async fn the_wish_list_is_raised_to_at_least_the_gaps_once() {
    let app = test_app_with_catalog().await;
    let email = "gapwisher@example.com";
    let (access, _) = register(&app, email, PW).await;
    let user = user_id(&app, email).await;
    adjust(&app, &access, &dmu(7), 1).await;

    // Linked binder, gaps by hand: 0001 ×1, 0003 ×2, 0005 ×3, 0007 ×1 (held and free, so
    // fillable — not to buy).
    let id = id_of(&create_binder(&app, &access, json!({ "name": "W", "linked": true })).await);
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(1) },
            { "card_id": dmu(3) },
            { "card_id": dmu(3) },
            { "card_id": dmu(5) },
            { "card_id": dmu(5) },
            { "card_id": dmu(5) },
            { "card_id": dmu(7) },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let updated_at = get_binder(&app, &access, id).await["updated_at"].clone();

    // Already wanted: one foil 0001 (covers its gap) and one regular 0003 (one of two).
    want(&app, &access, &dmu(1), json!({ "foil_quantity_delta": 1 })).await;
    want(&app, &access, &dmu(3), json!({ "quantity_delta": 1 })).await;
    let version = wishlist_version(&app, user).await;

    let (status, out) = to_wishlist(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(
        out,
        json!({ "added": 4, "cards_added": 2, "already_wanted": 2, "skipped_fillable": 1 })
    );
    assert_eq!(wanted(&app, user, &dmu(1)).await, Some((0, 1)));
    assert_eq!(wanted(&app, user, &dmu(3)).await, Some((2, 0)));
    assert_eq!(wanted(&app, user, &dmu(5)).await, Some((3, 0)));
    assert_eq!(wanted(&app, user, &dmu(7)).await, None);
    // The wish list's own side effect was paid; the binder and collection didn't move.
    let bumped = wishlist_version(&app, user).await;
    assert_ne!(bumped, version);
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(detail["updated_at"], updated_at);
    assert_eq!(detail["summary"]["reserved_count"], 7);
    assert_eq!(owned(&app, &access, &dmu(7)).await, (1, 0));

    // Again: everything already wanted — nothing added, nothing bumped.
    let (status, out) = to_wishlist(&app, &access, id).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(
        out,
        json!({ "added": 0, "cards_added": 0, "already_wanted": 6, "skipped_fillable": 1 })
    );
    assert_eq!(wanted(&app, user, &dmu(5)).await, Some((3, 0)));
    assert_eq!(wishlist_version(&app, user).await, bumped);

    // A binder with no gaps: zeros, nothing written.
    let empty = id_of(&create_binder(&app, &access, json!({ "name": "E", "linked": false })).await);
    let (status, out) = to_wishlist(&app, &access, empty).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(
        out,
        json!({ "added": 0, "cards_added": 0, "already_wanted": 0, "skipped_fillable": 0 })
    );
    assert_eq!(wishlist_rows(&app, user).await, 3);
}

async fn place_reserved(
    app: &TestApp,
    token: &str,
    binder: i64,
    items: Value,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/api/binders/mtg/{binder}/cards"),
        token,
        json!({ "items": items, "reserved_only": true }),
    )
    .await
}

#[tokio::test]
async fn a_reserved_only_placement_lands_on_its_gap_or_places_nothing() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "gapscanner@example.com", PW).await;

    // Standalone, a cover of 2: gaps for 0001 at page slot 5 and cover pocket -2, for 0002 at 8.
    let id = id_of(
        &create_binder(
            &app,
            &access,
            json!({ "name": "Scan", "linked": false, "cover_slots": 2 }),
        )
        .await,
    );
    let (status, out) = reserve(
        &app,
        &access,
        id,
        json!([
            { "card_id": dmu(1), "position": 5 },
            { "card_id": dmu(1), "position": -2 },
            { "card_id": dmu(2), "position": 8 },
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    // A copy with no gap waiting (0003): the coded 422, nothing placed — not slot 0.
    let (status, out) = place_reserved(&app, &access, id, json!([{ "card_id": dmu(3) }])).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(out["code"], "no_reserved_gap");
    // All or nothing: a good item beside a bad one places neither.
    let (status, out) = place_reserved(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(2) }, { "card_id": dmu(4) }]),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(out["code"], "no_reserved_gap");
    // An explicit position with the flag: a plain 422 (no code), before anything is read.
    let (status, out) = place_reserved(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(1), "position": 5 }]),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert!(out["code"].is_null(), "{out:?}");
    let detail = get_binder(&app, &access, id).await;
    assert!(slot_positions(&detail).is_empty());
    assert_eq!(reserved_positions(&detail), [-2, 5, 8]);

    // Two 0001s and a 0002: the cover gap first, then the page gap, then 0002's.
    let (status, out) = place_reserved(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(1) }, { "card_id": dmu(1), "foil": true }, { "card_id": dmu(2) }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([-2, 5, 8]));
    assert_eq!(reserved_positions(&out["binder"]), Vec::<i64>::new());
    // Every gap claimed: one more 0001 has none left.
    let (status, out) = place_reserved(&app, &access, id, json!([{ "card_id": dmu(1) }])).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(out["code"], "no_reserved_gap");
    // Without the flag the same copy takes the lowest free page slot, as before.
    let (status, out) = place(&app, &access, id, json!([{ "card_id": dmu(1) }]), false).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([0]));

    // Linked: the gap is found, but the collection check still applies.
    let linked = id_of(&create_binder(&app, &access, json!({ "name": "L", "linked": true })).await);
    let (status, _) = reserve(
        &app,
        &access,
        linked,
        json!([{ "card_id": dmu(6), "position": 3 }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, out) = place_reserved(&app, &access, linked, json!([{ "card_id": dmu(6) }])).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(out["code"], "not_in_collection");
    adjust(&app, &access, &dmu(6), 1).await;
    let (status, out) = place_reserved(&app, &access, linked, json!([{ "card_id": dmu(6) }])).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["positions"], json!([3]));
}
