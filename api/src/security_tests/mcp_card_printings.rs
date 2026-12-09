//! The MCP server's `change_card_printings` tool, driven through the real router over the
//! seeded dummy catalog's reprint pair (`dummy-dmb-0080` / `dummy-dmu-0013`, one card in two
//! sets): every copy or a partial count of one finish moved through the holdings move core,
//! a merge into a row already held, the per-item refusals (never saturating), the wish list
//! as its own surface (its cached breakdown follows the move), the per-item transaction, the
//! caller's own rows only, the read-only refusal and the whole-call caps — every result
//! checked against the REST read.

use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::harness::*;
use super::mcp::{WHITE_SENTINEL, call, mcp_app, structured, tool_error, user_with_key};
use crate::entities::card;
use crate::entities::collection_item::MAX_CARD_QUANTITY;
use crate::entities::prelude::Card;

/// The reprint pair: one gameplay card, two printings.
const RELIC_DMB: &str = "dummy-dmb-0080";
const RELIC_DMU: &str = "dummy-dmu-0013";
const TOOL: &str = "change_card_printings";

/// One `change_card_printings` call: the raw result.
async fn change(app: &TestApp, key: &str, arguments: Value) -> Value {
    call(app, key, TOOL, arguments).await
}

/// Set one card's held counts on `list` ("collection" / "wishlist") through the REST `PUT`.
async fn put_counts(app: &TestApp, session: &str, list: &str, id: &str, q: i64, f: i64) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/{list}/mtg/cards/{id}"),
            session,
            json!({ "quantity": q, "foil_quantity": f }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

/// One card's held counts on `list`, as REST reads them: `(quantity, foil_quantity)`.
async fn rest(app: &TestApp, session: &str, list: &str, id: &str) -> (i64, i64) {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/{list}/mtg/cards/{id}"), session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    (
        body["quantity"].as_i64().unwrap(),
        body["foil_quantity"].as_i64().unwrap(),
    )
}

/// A `{quantity, foil_quantity}` counts object as a pair.
fn counts(value: &Value) -> (i64, i64) {
    (
        value["quantity"].as_i64().expect("quantity"),
        value["foil_quantity"].as_i64().expect("foil_quantity"),
    )
}

/// The item's error message, asserting it failed with every outcome field `null`.
fn failed(item: &Value) -> String {
    assert!(item["moved"].is_null(), "{item:?}");
    assert!(item["from_counts"].is_null(), "{item:?}");
    assert!(item["to_counts"].is_null(), "{item:?}");
    item["error"].as_str().expect("error").to_string()
}

/// How many distinct cards the user `session` holds on `list`, via REST.
async fn row_count(app: &TestApp, session: &str, list: &str) -> i64 {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/{list}/mtg/summary"), session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["unique_cards"].as_i64().unwrap()
}

#[tokio::test]
async fn every_copy_moves_by_default_and_a_foil_move_empties_the_source() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-cprint-all@example.com", "read_write").await;
    put_counts(&app, &session, "collection", RELIC_DMB, 3, 2).await;

    // Quantity omitted: every regular copy; the foils stay on the source row.
    let out = structured(
        &change(
            &app,
            &key,
            json!({ "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }] }),
        )
        .await,
    );
    assert_eq!(out["list"], "collection");
    let item = &out["items"][0];
    assert!(item.get("error").is_none(), "{item:?}");
    assert_eq!(item["card_id"], RELIC_DMB);
    assert_eq!(item["new_card_id"], RELIC_DMU);
    assert_eq!(item["foil"], false);
    assert_eq!(item["moved"], 3);
    assert_eq!(counts(&item["from_counts"]), (0, 2));
    assert_eq!(counts(&item["to_counts"]), (3, 0));
    assert_eq!(item["from"]["id"], RELIC_DMB);
    assert_eq!(item["from"]["set_code"], "dmb");
    assert_eq!(item["to"]["id"], RELIC_DMU);
    assert_eq!(item["to"]["set_code"], "dmu");
    assert_eq!(item["from"]["name"], item["to"]["name"]);
    assert_eq!(rest(&app, &session, "collection", RELIC_DMB).await, (0, 2));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMU).await, (3, 0));

    // A foil item takes the foils; the source row, now empty, is deleted.
    let out = structured(
        &change(
            &app,
            &key,
            json!({ "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "foil": true }] }),
        )
        .await,
    );
    let item = &out["items"][0];
    assert_eq!(item["foil"], true);
    assert_eq!(item["moved"], 2);
    assert_eq!(counts(&item["from_counts"]), (0, 0));
    assert_eq!(counts(&item["to_counts"]), (3, 2));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMB).await, (0, 0));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMU).await, (3, 2));
    assert_eq!(row_count(&app, &session, "collection").await, 1);
}

#[tokio::test]
async fn a_partial_quantity_merges_into_a_held_row_and_items_apply_in_order() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-cprint-part@example.com", "read_write").await;
    put_counts(&app, &session, "collection", RELIC_DMB, 4, 0).await;
    put_counts(&app, &session, "collection", RELIC_DMU, 1, 1).await;

    let out = structured(
        &change(
            &app,
            &key,
            json!({ "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "quantity": 3 }] }),
        )
        .await,
    );
    let item = &out["items"][0];
    assert_eq!(item["moved"], 3);
    assert_eq!(counts(&item["from_counts"]), (1, 0));
    assert_eq!(counts(&item["to_counts"]), (4, 1));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMB).await, (1, 0));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMU).await, (4, 1));

    // In order: A→B then B→C (here back to A) both see the earlier item's result.
    let out = structured(
        &change(
            &app,
            &key,
            json!({ "items": [
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU },
                { "card_id": RELIC_DMU, "new_card_id": RELIC_DMB, "quantity": 5 }
            ] }),
        )
        .await,
    );
    assert_eq!(out["items"][0]["moved"], 1);
    assert_eq!(counts(&out["items"][0]["to_counts"]), (5, 1));
    assert_eq!(out["items"][1]["moved"], 5);
    assert_eq!(counts(&out["items"][1]["from_counts"]), (0, 1));
    assert_eq!(counts(&out["items"][1]["to_counts"]), (5, 0));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMB).await, (5, 0));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMU).await, (0, 1));
}

#[tokio::test]
async fn refusals_are_per_item_and_never_saturate() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-cprint-refuse@example.com", "read_write").await;
    put_counts(&app, &session, "collection", RELIC_DMB, 2, 0).await;
    put_counts(&app, &session, "collection", WHITE_SENTINEL, 1, 0).await;

    let out = structured(
        &change(
            &app,
            &key,
            json!({ "items": [
                // A different card.
                { "card_id": WHITE_SENTINEL, "new_card_id": RELIC_DMU },
                // Not held in that finish.
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "foil": true },
                // Not held at all.
                { "card_id": RELIC_DMU, "new_card_id": RELIC_DMB },
                // More than held: refused, never "moved two".
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "quantity": 3 },
                // The same printing.
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMB },
                // Unknown ids, either side.
                { "card_id": "dummy-nope-9999", "new_card_id": RELIC_DMU },
                { "card_id": RELIC_DMB, "new_card_id": "dummy-nope-9999" },
                // ... and a good item still applies.
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "quantity": 1 }
            ] }),
        )
        .await,
    );
    let items = out["items"].as_array().unwrap();
    assert_eq!(items.len(), 8);
    let expected = [
        "another printing of the same card",
        "no foil copies of this printing are held",
        "no copies of this printing are held",
        "only 2 regular copies of this printing are held",
        "must be a different printing",
        "unknown card_id",
        "unknown new_card_id",
    ];
    for (item, phrase) in items.iter().zip(expected) {
        let error = failed(item);
        assert!(error.contains(phrase), "{phrase}: {error}");
    }
    // An unknown id leaves its summary null; a known one is still named.
    assert!(items[5]["from"].is_null() && items[5]["to"]["id"] == RELIC_DMU);
    assert!(items[6]["to"].is_null() && items[6]["from"]["id"] == RELIC_DMB);
    assert_eq!(items[0]["from"]["id"], WHITE_SENTINEL);

    let good = &items[7];
    assert!(good.get("error").is_none(), "{good:?}");
    assert_eq!(good["moved"], 1);
    assert_eq!(rest(&app, &session, "collection", RELIC_DMB).await, (1, 0));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMU).await, (1, 0));
    assert_eq!(
        rest(&app, &session, "collection", WHITE_SENTINEL).await,
        (1, 0)
    );
}

/// The user's wish-list breakdown, as REST reads it (analytics-cached per surface).
async fn wish_breakdown(app: &TestApp, session: &str) -> Value {
    let (status, _, body) =
        send(app, get_with_bearer("/api/wishlist/mtg/breakdown", session)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

#[tokio::test]
async fn the_wish_list_is_its_own_surface_and_its_cached_breakdown_follows() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-cprint-wish@example.com", "read_write").await;
    // Price the two printings apart, so the breakdown's value tells them apart.
    for (id, price) in [(RELIC_DMB, "1.00"), (RELIC_DMU, "5.00")] {
        Card::update_many()
            .col_expr(card::Column::PriceUsd, Expr::value(price))
            .filter(card::Column::ExternalId.eq(id))
            .exec(&app.state.db)
            .await
            .unwrap();
    }
    put_counts(&app, &session, "wishlist", RELIC_DMB, 2, 0).await;
    put_counts(&app, &session, "collection", RELIC_DMB, 3, 0).await;

    let before = wish_breakdown(&app, &session).await;
    assert_eq!(before["summary"]["total_value_usd"], "2.00");
    assert_eq!(before["top"][0]["card"]["id"], RELIC_DMB);

    let out = structured(
        &change(
            &app,
            &key,
            json!({ "list": "wishlist",
                    "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }] }),
        )
        .await,
    );
    assert_eq!(out["list"], "wishlist");
    assert_eq!(out["items"][0]["moved"], 2);
    assert_eq!(rest(&app, &session, "wishlist", RELIC_DMB).await, (0, 0));
    assert_eq!(rest(&app, &session, "wishlist", RELIC_DMU).await, (2, 0));
    // The collection is another list: untouched.
    assert_eq!(rest(&app, &session, "collection", RELIC_DMB).await, (3, 0));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMU).await, (0, 0));

    // The cached wish-list breakdown was orphaned by the move, not served stale.
    let after = wish_breakdown(&app, &session).await;
    assert_eq!(after["summary"]["total_value_usd"], "10.00");
    assert_eq!(after["top"][0]["card"]["id"], RELIC_DMU);
}

#[tokio::test]
async fn each_item_is_atomic_a_target_over_the_maximum_keeps_the_source() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-cprint-max@example.com", "read_write").await;
    put_counts(&app, &session, "collection", RELIC_DMB, 2, 0).await;
    put_counts(
        &app,
        &session,
        "collection",
        RELIC_DMU,
        i64::from(MAX_CARD_QUANTITY),
        0,
    )
    .await;

    let out = structured(
        &change(
            &app,
            &key,
            json!({ "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "quantity": 1 }] }),
        )
        .await,
    );
    let error = failed(&out["items"][0]);
    assert!(error.contains("would exceed"), "{error}");
    assert_eq!(rest(&app, &session, "collection", RELIC_DMB).await, (2, 0));
    assert_eq!(
        rest(&app, &session, "collection", RELIC_DMU).await,
        (i64::from(MAX_CARD_QUANTITY), 0)
    );
}

#[tokio::test]
async fn only_the_callers_own_copies_move() {
    let app = mcp_app().await;
    let (bob, _) = user_with_key(&app, "mcp-cprint-bob@example.com", "read_write").await;
    let (alice, alice_key) =
        user_with_key(&app, "mcp-cprint-alice@example.com", "read_write").await;
    put_counts(&app, &bob, "collection", RELIC_DMB, 4, 1).await;

    let out = structured(
        &change(
            &app,
            &alice_key,
            json!({ "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }] }),
        )
        .await,
    );
    let error = failed(&out["items"][0]);
    assert!(
        error.contains("no copies of this printing are held"),
        "{error}"
    );
    assert_eq!(rest(&app, &bob, "collection", RELIC_DMB).await, (4, 1));
    assert_eq!(rest(&app, &bob, "collection", RELIC_DMU).await, (0, 0));
    assert_eq!(row_count(&app, &alice, "collection").await, 0);
}

#[tokio::test]
async fn a_read_only_key_is_refused_and_nothing_changes() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-cprint-ro@example.com", "read").await;
    put_counts(&app, &session, "collection", RELIC_DMB, 2, 0).await;

    let message = tool_error(
        &change(
            &app,
            &key,
            json!({ "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }] }),
        )
        .await,
    );
    assert!(message.contains("read-only"), "{message}");
    assert_eq!(rest(&app, &session, "collection", RELIC_DMB).await, (2, 0));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMU).await, (0, 0));
}

#[tokio::test]
async fn shape_problems_refuse_the_whole_call_before_any_write() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-cprint-caps@example.com", "read_write").await;
    put_counts(&app, &session, "collection", RELIC_DMB, 5, 0).await;

    let good = json!({ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "quantity": 1 });
    let too_many: Vec<Value> = (0..51).map(|_| good.clone()).collect();
    for (items, phrase) in [
        (json!(too_many), "between 1 and 50"),
        (json!([]), "between 1 and 50"),
        (
            json!([good, { "card_id": " ", "new_card_id": RELIC_DMU }]),
            "card_id",
        ),
        (
            json!([good, { "card_id": RELIC_DMB, "new_card_id": "" }]),
            "new_card_id",
        ),
        (
            json!([good, { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "quantity": 0 }]),
            "quantity",
        ),
        (
            json!([good, { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "quantity": 101 }]),
            "quantity",
        ),
    ] {
        let message = tool_error(&change(&app, &key, json!({ "items": items })).await);
        assert!(message.contains(phrase), "{phrase}: {message}");
    }
    // The good item that rode along with every refused call never applied.
    assert_eq!(rest(&app, &session, "collection", RELIC_DMB).await, (5, 0));
    assert_eq!(rest(&app, &session, "collection", RELIC_DMU).await, (0, 0));
}
