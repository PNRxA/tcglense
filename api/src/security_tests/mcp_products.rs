//! The MCP server's sealed-product holding tools — `get_product_holdings` /
//! `list_product_holdings` (reads) and `add_products` / `remove_products` (deltas through
//! the sealed-product adjust core) — driven through the real router over the seeded dummy
//! catalog's seven sealed products, and checked against the REST product-holding reads
//! they share their cores with.

use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};

use super::harness::*;
use super::mcp::{call, legacy, mcp_app, structured, token_for, tool_error, user_with_key};
use crate::analytics_cache::HoldingsSurface;
use crate::entities::prelude::{CollectionProductItem, User, WishlistProductItem};
use crate::entities::{collection_product_item, user};

/// Dummy Base Set Collector Booster Box (`dmb`, $249.99).
const COLLECTOR_BOX: &str = "900001";
/// Dummy Base Set Play Booster Pack (`dmb`, $4.49).
const PLAY_PACK: &str = "900002";
/// Dummy Base Set Bundle (`dmb`, $39.99).
const BUNDLE: &str = "900003";
/// Dummy Universe Commander Deck (`dmu`, $44.99) — a deck product with `contains` cards.
const COMMANDER_DECK: &str = "900004";
/// Dummy Secret Lair Drop: Foil Edition (`sld`, foil $49.99).
const SLD_FOIL: &str = "900006";

// ---------- helpers ----------

async fn add(app: &TestApp, key: &str, list: &str, items: Value) -> Value {
    let result = call(
        app,
        key,
        "add_products",
        json!({ "list": list, "items": items }),
    )
    .await;
    structured(&result)
}

async fn remove(app: &TestApp, key: &str, list: &str, items: Value) -> Value {
    let result = call(
        app,
        key,
        "remove_products",
        json!({ "list": list, "items": items }),
    )
    .await;
    structured(&result)
}

async fn product_holdings(app: &TestApp, key: &str, ids: &[&str]) -> Value {
    let result = call(
        app,
        key,
        "get_product_holdings",
        json!({ "product_ids": ids }),
    )
    .await;
    structured(&result)["holdings"].clone()
}

async fn list_holdings(app: &TestApp, key: &str, arguments: Value) -> Value {
    let result = call(app, key, "list_product_holdings", arguments).await;
    structured(&result)
}

/// A REST read as the session.
async fn rest_get(app: &TestApp, session: &str, path: &str) -> Value {
    let (status, _, body) = send(app, get_with_bearer(path, session)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
    body
}

/// The REST batch counts (`POST …/products/owned` or `…/products/counts`) as the session.
async fn rest_counts(app: &TestApp, session: &str, path: &str, ids: &[&str]) -> Value {
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", path, session, json!({ "ids": ids })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
    body["data"].clone()
}

/// `{ quantity, foil_quantity }` from a REST counts map (absent = zeros).
fn counts_of(data: &Value, id: &str) -> Value {
    if data[id].is_null() {
        json!({ "quantity": 0, "foil_quantity": 0 })
    } else {
        data[id].clone()
    }
}

/// The ids, in order, of a REST product-holding page or an MCP `products` list.
fn rest_ids(page: &Value) -> Vec<String> {
    page["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|e| e["product"]["id"].as_str().unwrap().to_string())
        .collect()
}

fn mcp_ids(out: &Value) -> Vec<String> {
    out["products"]
        .as_array()
        .expect("products")
        .iter()
        .map(|e| e["product"]["id"].as_str().unwrap().to_string())
        .collect()
}

async fn user_id(app: &TestApp, email: &str) -> i32 {
    User::find()
        .filter(user::Column::Email.eq(email))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("user")
        .id
}

async fn collection_rows(app: &TestApp) -> u64 {
    CollectionProductItem::find()
        .count(&app.state.db)
        .await
        .unwrap()
}

async fn wishlist_rows(app: &TestApp) -> u64 {
    WishlistProductItem::find()
        .count(&app.state.db)
        .await
        .unwrap()
}

// ---------- tests ----------

#[tokio::test]
async fn add_products_moves_the_right_list_and_bucket_and_matches_the_rest_reads() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-prod-add@example.com", "read_write").await;

    // Two regular boxes and one foil Secret Lair to the collection (the default list).
    let result = call(
        &app,
        &key,
        "add_products",
        json!({ "items": [
            { "product_id": COLLECTOR_BOX, "quantity": 2 },
            { "product_id": SLD_FOIL, "foil": true },
        ] }),
    )
    .await;
    let out = structured(&result);
    assert_eq!(out["list"], "collection");
    assert!(out["note"].as_str().unwrap().contains("sealed copies"));
    let first = &out["items"][0];
    assert_eq!(first["product_id"], COLLECTOR_BOX);
    assert_eq!(
        first["product"]["name"],
        "Dummy Base Set Collector Booster Box"
    );
    assert_eq!(first["product"]["set_code"], "dmb");
    assert_eq!(
        first["product"]["url"],
        "https://sitemap.test/sealed/mtg/900001"
    );
    assert_eq!(
        (first["quantity"].clone(), first["foil_quantity"].clone()),
        (json!(2), json!(0))
    );
    // No "changed" flag: as with the card tools, the resulting counts are the answer.
    assert!(first.get("changed").is_none(), "{first}");
    assert!(first.get("error").is_none());
    assert_eq!(out["items"][1]["quantity"], 0);
    assert_eq!(out["items"][1]["foil_quantity"], 1);

    // Adding again accumulates (a delta, never a set).
    let out = add(
        &app,
        &key,
        "collection",
        json!([{ "product_id": COLLECTOR_BOX, "quantity": 3 }]),
    )
    .await;
    assert_eq!(out["items"][0]["quantity"], 5);

    // The wish list is its own list.
    let out = add(
        &app,
        &key,
        "wishlist",
        json!([
            { "product_id": PLAY_PACK, "quantity": 4 },
            { "product_id": COLLECTOR_BOX, "quantity": 1, "foil": true },
        ]),
    )
    .await;
    assert_eq!(out["list"], "wishlist");
    assert_eq!(out["items"][0]["quantity"], 4);
    assert_eq!(out["items"][1]["foil_quantity"], 1);

    // The REST single reads agree with the tool's resulting counts.
    let one = rest_get(&app, &session, "/api/collection/mtg/products/900001").await;
    assert_eq!(one, json!({ "quantity": 5, "foil_quantity": 0 }));
    let one = rest_get(&app, &session, "/api/wishlist/mtg/products/900002").await;
    assert_eq!(one, json!({ "quantity": 4, "foil_quantity": 0 }));

    // get_product_holdings is the REST batch counts of both lists, unknown ids as zero.
    let ids = [
        COLLECTOR_BOX,
        SLD_FOIL,
        PLAY_PACK,
        BUNDLE,
        "no-such-product",
    ];
    let owned = rest_counts(&app, &session, "/api/collection/mtg/products/owned", &ids).await;
    let wanted = rest_counts(&app, &session, "/api/wishlist/mtg/products/counts", &ids).await;
    let held = product_holdings(&app, &key, &ids).await;
    let held = held.as_array().unwrap();
    assert_eq!(held.len(), ids.len());
    for (entry, id) in held.iter().zip(ids) {
        assert_eq!(entry["product_id"], id);
        assert_eq!(entry["collection"], counts_of(&owned, id), "{id}");
        assert_eq!(entry["wishlist"], counts_of(&wanted, id), "{id}");
    }
    assert_eq!(
        held[0],
        json!({ "product_id": COLLECTOR_BOX,
                "collection": { "quantity": 5, "foil_quantity": 0 },
                "wishlist": { "quantity": 0, "foil_quantity": 1 } })
    );
    assert_eq!(held[1]["collection"]["foil_quantity"], 1);
    assert_eq!(held[2]["wishlist"]["quantity"], 4);
    assert_eq!(held[4]["collection"]["quantity"], 0);

    // Duplicates and padding are folded, in the order given.
    let held = product_holdings(&app, &key, &[" 900001 ", COLLECTOR_BOX]).await;
    assert_eq!(held.as_array().unwrap().len(), 1);
    assert_eq!(held[0]["product_id"], COLLECTOR_BOX);
}

#[tokio::test]
async fn remove_products_saturates_at_zero_and_both_zero_removes_the_row() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-prod-remove@example.com", "read_write").await;
    add(
        &app,
        &key,
        "collection",
        json!([
            { "product_id": SLD_FOIL, "quantity": 1 },
            { "product_id": SLD_FOIL, "quantity": 2, "foil": true },
        ]),
    )
    .await;
    add(
        &app,
        &key,
        "wishlist",
        json!([{ "product_id": SLD_FOIL, "quantity": 3 }]),
    )
    .await;

    // Removing five regular copies of one leaves zero, without an error; foils kept.
    let out = remove(
        &app,
        &key,
        "collection",
        json!([{ "product_id": SLD_FOIL, "quantity": 5 }]),
    )
    .await;
    let item = &out["items"][0];
    assert_eq!(
        (item["quantity"].clone(), item["foil_quantity"].clone()),
        (json!(0), json!(2))
    );
    assert!(item.get("error").is_none());

    // Removing regular copies from a row holding only foils moves no count: the answer is
    // the unchanged counts, nothing suggesting a copy was removed.
    let out = remove(
        &app,
        &key,
        "collection",
        json!([{ "product_id": SLD_FOIL, "quantity": 1 }]),
    )
    .await;
    let item = &out["items"][0];
    assert_eq!(
        (item["quantity"].clone(), item["foil_quantity"].clone()),
        (json!(0), json!(2))
    );
    assert!(item.get("changed").is_none(), "{item}");

    // Removing the last foils leaves both zero: the row is gone.
    let out = remove(
        &app,
        &key,
        "collection",
        json!([{ "product_id": SLD_FOIL, "quantity": 2, "foil": true }]),
    )
    .await;
    assert_eq!(out["items"][0]["quantity"], 0);
    assert_eq!(out["items"][0]["foil_quantity"], 0);
    let rows = CollectionProductItem::find()
        .filter(collection_product_item::Column::Game.eq("mtg"))
        .count(&app.state.db)
        .await
        .unwrap();
    assert_eq!(rows, 0, "both zero deletes the row");
    let page = rest_get(&app, &session, "/api/collection/mtg/products").await;
    assert_eq!(page["total"], 0);

    // A removal of a product the list does not hold writes nothing and says so: 0/0.
    let out = remove(
        &app,
        &key,
        "collection",
        json!([{ "product_id": SLD_FOIL }]),
    )
    .await;
    assert_eq!(out["items"][0]["quantity"], 0);
    assert_eq!(out["items"][0]["foil_quantity"], 0);
    assert_eq!(collection_rows(&app).await, 0);

    // The wish list was untouched by collection removals.
    let held = product_holdings(&app, &key, &[SLD_FOIL]).await;
    assert_eq!(
        held[0]["wishlist"],
        json!({ "quantity": 3, "foil_quantity": 0 })
    );
    let out = remove(
        &app,
        &key,
        "wishlist",
        json!([{ "product_id": SLD_FOIL, "quantity": 100 }]),
    )
    .await;
    assert_eq!(out["list"], "wishlist");
    assert_eq!(out["items"][0]["quantity"], 0);
    assert_eq!(wishlist_rows(&app).await, 0);
}

#[tokio::test]
async fn list_product_holdings_matches_the_rest_list_and_summary() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-prod-list@example.com", "read_write").await;
    // One call per product so the recency order is deterministic (most recent first).
    for (id, foil) in [
        (COLLECTOR_BOX, false),
        (PLAY_PACK, false),
        (BUNDLE, true),
        (COMMANDER_DECK, false),
    ] {
        add(
            &app,
            &key,
            "collection",
            json!([{ "product_id": id, "quantity": 2, "foil": foil }]),
        )
        .await;
    }
    add(
        &app,
        &key,
        "wishlist",
        json!([{ "product_id": SLD_FOIL, "quantity": 1 }]),
    )
    .await;

    // The whole first page and the summary are the REST list's and summary's.
    let out = list_holdings(&app, &key, json!({})).await;
    let rest = rest_get(&app, &session, "/api/collection/mtg/products?page_size=10").await;
    assert_eq!(out["list"], "collection");
    assert_eq!(mcp_ids(&out), rest_ids(&rest));
    assert_eq!(out["total"], rest["total"]);
    assert_eq!(out["page"], 1);
    assert_eq!(out["has_more"], false);
    for (mine, theirs) in out["products"]
        .as_array()
        .unwrap()
        .iter()
        .zip(rest["data"].as_array().unwrap())
    {
        assert_eq!(mine["quantity"], theirs["quantity"]);
        assert_eq!(mine["foil_quantity"], theirs["foil_quantity"]);
        assert_eq!(mine["product"]["name"], theirs["product"]["name"]);
        assert_eq!(mine["product"]["usd"], theirs["product"]["prices"]["usd"]);
    }
    let summary = rest_get(&app, &session, "/api/collection/mtg/products/summary").await;
    assert_eq!(out["summary"], summary);
    assert_eq!(out["summary"]["unique_products"], 4);
    assert_eq!(out["summary"]["total_products"], 8);
    assert!(out["note"].as_str().unwrap().contains("never the cards"));

    // Paging: 1-based, against the REST pages of the same size.
    let first = list_holdings(&app, &key, json!({ "limit": 3 })).await;
    assert_eq!(first["has_more"], true);
    assert_eq!(first["total"], 4);
    let second = list_holdings(&app, &key, json!({ "limit": 3, "page": 2 })).await;
    let rest = rest_get(
        &app,
        &session,
        "/api/collection/mtg/products?page=2&page_size=3",
    )
    .await;
    assert_eq!(mcp_ids(&second), rest_ids(&rest));
    assert_eq!(mcp_ids(&second).len(), 1);
    assert_eq!(second["has_more"], false);
    let past = list_holdings(&app, &key, json!({ "limit": 3, "page": 9 })).await;
    assert!(mcp_ids(&past).is_empty());

    // The set filter is the REST `?set=` (a code in any case), the summary stays the
    // whole list's.
    let out = list_holdings(&app, &key, json!({ "set": "DMU" })).await;
    let rest = rest_get(&app, &session, "/api/collection/mtg/products?set=dmu").await;
    assert_eq!(mcp_ids(&out), rest_ids(&rest));
    assert_eq!(mcp_ids(&out), [COMMANDER_DECK]);
    assert_eq!(out["total"], 1);
    assert_eq!(out["summary"], summary);

    // The name query: every word, any order, case-insensitive; combined with the set.
    let out = list_holdings(&app, &key, json!({ "query": "BOOSTER base" })).await;
    let mut ids = mcp_ids(&out);
    ids.sort();
    assert_eq!(ids, [COLLECTOR_BOX, PLAY_PACK]);
    let out = list_holdings(&app, &key, json!({ "query": "bundle", "set": "dmb" })).await;
    assert_eq!(mcp_ids(&out), [BUNDLE]);
    assert_eq!(out["products"][0]["foil_quantity"], 2);
    let out = list_holdings(&app, &key, json!({ "query": "bundle", "set": "dmu" })).await;
    assert!(mcp_ids(&out).is_empty());
    assert_eq!(out["total"], 0);

    // The wish list is its own list, with its own summary.
    let out = list_holdings(&app, &key, json!({ "list": "wishlist" })).await;
    let rest = rest_get(&app, &session, "/api/wishlist/mtg/products").await;
    assert_eq!(mcp_ids(&out), rest_ids(&rest));
    assert_eq!(mcp_ids(&out), [SLD_FOIL]);
    let summary = rest_get(&app, &session, "/api/wishlist/mtg/products/summary").await;
    assert_eq!(out["summary"], summary);
    assert_eq!(out["summary"]["unique_products"], 1);
}

#[tokio::test]
async fn a_collection_write_invalidates_the_collection_analytics() {
    let app = mcp_app().await;
    let email = "mcp-prod-analytics@example.com";
    let (session, key) = user_with_key(&app, email, "read_write").await;
    let user = user_id(&app, email).await;
    let body_key = |surface| {
        let app = &app;
        async move {
            app.state
                .analytics_cache
                .surface_body_key(surface, user, "mtg", "value-history", "")
                .await
                .expect("in-memory analytics cache")
        }
    };

    // An empty collection's value history (now cached) is empty.
    let history = rest_get(&app, &session, "/api/collection/mtg/value-history").await;
    assert!(
        history["data"].as_array().unwrap().is_empty(),
        "{history:?}"
    );

    // A wish-list product write owes no collection bump, like the wish-list PUT; neither
    // does a removal that writes nothing.
    let collection = body_key(HoldingsSurface::Collection).await;
    add(
        &app,
        &key,
        "wishlist",
        json!([{ "product_id": COLLECTOR_BOX }]),
    )
    .await;
    remove(
        &app,
        &key,
        "collection",
        json!([{ "product_id": COLLECTOR_BOX }]),
    )
    .await;
    assert_eq!(body_key(HoldingsSurface::Collection).await, collection);

    // A collection write orphans the cached analytics, so the next read sees the box.
    add(
        &app,
        &key,
        "collection",
        json!([{ "product_id": COLLECTOR_BOX }]),
    )
    .await;
    assert_ne!(body_key(HoldingsSurface::Collection).await, collection);
    let history = rest_get(&app, &session, "/api/collection/mtg/value-history").await;
    let points = history["data"].as_array().unwrap();
    assert!(
        !points.is_empty(),
        "the sealed holding is valued: {history:?}"
    );
}

#[tokio::test]
async fn adding_a_product_does_not_add_its_cards() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-prod-cards@example.com", "read_write").await;

    let result = call(
        &app,
        &key,
        "get_product",
        json!({ "product_id": COMMANDER_DECK }),
    )
    .await;
    let product = structured(&result);
    let card_ids: Vec<String> = product["cards"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    assert!(!card_ids.is_empty(), "the deck product has contents");

    add(
        &app,
        &key,
        "collection",
        json!([{ "product_id": COMMANDER_DECK, "quantity": 2 }]),
    )
    .await;
    let result = call(&app, &key, "get_holdings", json!({ "card_ids": card_ids })).await;
    for held in structured(&result)["holdings"].as_array().unwrap() {
        assert_eq!(
            held["collection"],
            json!({ "quantity": 0, "foil_quantity": 0 }),
            "{held:?}"
        );
    }
    let held = product_holdings(&app, &key, &[COMMANDER_DECK]).await;
    assert_eq!(held[0]["collection"]["quantity"], 2);

    // Both descriptions say so, and point at the tools that do add cards.
    let (_, _, body) = send(&app, legacy(&key, "tools/list", json!({}))).await;
    for name in ["add_products", "remove_products"] {
        let tool = body["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .expect(name);
        let description = tool["description"].as_str().unwrap();
        assert!(description.contains("never the cards inside"), "{name}");
        assert!(description.contains("add_cards"), "{name}");
        assert!(description.contains("add_deck_to_collection"), "{name}");
        assert!(description.contains("explicit confirmation"), "{name}");
        assert!(description.contains("which list"), "{name}");
    }
}

#[tokio::test]
async fn one_unknown_product_is_a_per_item_error_and_the_rest_apply() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-prod-unknown@example.com", "read_write").await;
    let out = add(
        &app,
        &key,
        "collection",
        json!([
            { "product_id": "no-such-product" },
            { "product_id": PLAY_PACK },
        ]),
    )
    .await;
    let bad = &out["items"][0];
    assert!(bad["product"].is_null());
    assert!(bad["quantity"].is_null());
    assert!(
        bad["error"]
            .as_str()
            .unwrap()
            .contains("unknown product_id")
    );
    assert_eq!(out["items"][1]["quantity"], 1);
    assert!(out["items"][1].get("error").is_none());
    assert_eq!(collection_rows(&app).await, 1);
}

#[tokio::test]
async fn input_caps_are_enforced_and_nothing_is_written() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-prod-caps@example.com", "read_write").await;

    for tool in ["add_products", "remove_products"] {
        let items: Vec<Value> = (0..51)
            .map(|_| json!({ "product_id": PLAY_PACK }))
            .collect();
        let result = call(&app, &key, tool, json!({ "items": items })).await;
        assert!(tool_error(&result).contains("between 1 and 50"), "{tool}");
        let result = call(&app, &key, tool, json!({ "items": [] })).await;
        assert!(tool_error(&result).contains("between 1 and 50"), "{tool}");
        // One bad item refuses the whole call, the valid one before it included.
        for bad in [
            json!({ "product_id": PLAY_PACK, "quantity": 0 }),
            json!({ "product_id": PLAY_PACK, "quantity": 101 }),
            json!({ "product_id": "9".repeat(201) }),
            json!({ "product_id": "   " }),
        ] {
            let result = call(
                &app,
                &key,
                tool,
                json!({ "items": [{ "product_id": BUNDLE }, bad] }),
            )
            .await;
            let message = tool_error(&result);
            assert!(
                message.contains("quantity")
                    || message.contains("200 characters")
                    || message.contains("needs a product_id"),
                "{tool}: {message}"
            );
        }
        let result = call(
            &app,
            &key,
            tool,
            json!({ "items": [{ "product_id": BUNDLE }], "game": "pokemon" }),
        )
        .await;
        assert!(tool_error(&result).contains("unknown game"), "{tool}");
    }
    assert_eq!(
        collection_rows(&app).await,
        0,
        "a refused call writes nothing"
    );

    // A negative quantity or an unknown list does not deserialise: -32602.
    for arguments in [
        json!({ "items": [{ "product_id": BUNDLE, "quantity": -1 }] }),
        json!({ "list": "binder", "items": [{ "product_id": BUNDLE }] }),
    ] {
        let (status, _, body) = send(
            &app,
            legacy(
                &key,
                "tools/call",
                json!({ "name": "add_products", "arguments": arguments }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["error"]["code"], -32602, "{body:?}");
    }
    let (_, _, body) = send(
        &app,
        legacy(
            &key,
            "tools/call",
            json!({ "name": "list_product_holdings", "arguments": { "list": "binder" } }),
        ),
    )
    .await;
    assert_eq!(body["error"]["code"], -32602, "{body:?}");
    assert_eq!(collection_rows(&app).await, 0);

    // A result over the per-holding maximum is the item's error, with nothing written.
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/collection/mtg/products/900003",
            &session,
            json!({ "quantity": 1_000_000, "foil_quantity": 0 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let out = add(
        &app,
        &key,
        "collection",
        json!([
            { "product_id": BUNDLE },
            { "product_id": PLAY_PACK },
        ]),
    )
    .await;
    assert!(
        out["items"][0]["error"]
            .as_str()
            .unwrap()
            .contains("would exceed"),
        "{out:?}"
    );
    assert!(out["items"][0]["quantity"].is_null());
    assert_eq!(out["items"][1]["quantity"], 1);
    let one = rest_get(&app, &session, "/api/collection/mtg/products/900003").await;
    assert_eq!(one["quantity"], 1_000_000);

    // The reads' caps.
    let ids: Vec<String> = (0..101).map(|i| format!("id{i}")).collect();
    let result = call(
        &app,
        &key,
        "get_product_holdings",
        json!({ "product_ids": ids }),
    )
    .await;
    assert!(tool_error(&result).contains("between 1 and 100"));
    let result = call(
        &app,
        &key,
        "get_product_holdings",
        json!({ "product_ids": [] }),
    )
    .await;
    assert!(tool_error(&result).contains("between 1 and 100"));
    let result = call(
        &app,
        &key,
        "get_product_holdings",
        json!({ "product_ids": ["9".repeat(201)] }),
    )
    .await;
    assert!(tool_error(&result).contains("200 characters"));
    for (arguments, message) in [
        (json!({ "limit": 0 }), "limit"),
        (json!({ "limit": 26 }), "limit"),
        (json!({ "page": 0 }), "page"),
        (json!({ "page": 10_001 }), "page"),
        (json!({ "query": "q".repeat(201) }), "200 characters"),
        (json!({ "set": "s".repeat(21) }), "20 characters"),
        (json!({ "game": "pokemon" }), "unknown game"),
    ] {
        let result = call(&app, &key, "list_product_holdings", arguments.clone()).await;
        assert!(tool_error(&result).contains(message), "{arguments}");
    }
}

#[tokio::test]
async fn another_users_product_holdings_are_invisible_and_untouched() {
    let app = mcp_app().await;
    let (bob_session, bob) = user_with_key(&app, "mcp-prod-bob@example.com", "read_write").await;
    let (_, alice) = user_with_key(&app, "mcp-prod-alice@example.com", "read_write").await;

    add(
        &app,
        &bob,
        "collection",
        json!([{ "product_id": COLLECTOR_BOX, "quantity": 3 }]),
    )
    .await;
    add(
        &app,
        &bob,
        "wishlist",
        json!([{ "product_id": PLAY_PACK, "quantity": 2, "foil": true }]),
    )
    .await;

    // Alice sees none of Bob's holdings, in either read.
    let held = product_holdings(&app, &alice, &[COLLECTOR_BOX, PLAY_PACK]).await;
    for entry in held.as_array().unwrap() {
        assert_eq!(
            entry["collection"],
            json!({ "quantity": 0, "foil_quantity": 0 })
        );
        assert_eq!(
            entry["wishlist"],
            json!({ "quantity": 0, "foil_quantity": 0 })
        );
    }
    for list in ["collection", "wishlist"] {
        let out = list_holdings(&app, &alice, json!({ "list": list })).await;
        assert!(mcp_ids(&out).is_empty(), "{list}: {out:?}");
        assert_eq!(out["total"], 0);
        assert_eq!(out["summary"]["unique_products"], 0);
        assert_eq!(out["summary"]["total_products"], 0);
    }

    // Alice removing "her" copies cannot reach Bob's; her add is her own row.
    let out = remove(
        &app,
        &alice,
        "collection",
        json!([{ "product_id": COLLECTOR_BOX, "quantity": 3 }]),
    )
    .await;
    assert_eq!(out["items"][0]["quantity"], 0);
    assert_eq!(out["items"][0]["foil_quantity"], 0);
    remove(
        &app,
        &alice,
        "wishlist",
        json!([{ "product_id": PLAY_PACK, "quantity": 2, "foil": true }]),
    )
    .await;
    add(
        &app,
        &alice,
        "collection",
        json!([{ "product_id": COLLECTOR_BOX }]),
    )
    .await;
    let held = product_holdings(&app, &bob, &[COLLECTOR_BOX, PLAY_PACK]).await;
    assert_eq!(held[0]["collection"]["quantity"], 3);
    assert_eq!(held[1]["wishlist"]["foil_quantity"], 2);
    let summary = rest_get(&app, &bob_session, "/api/collection/mtg/products/summary").await;
    assert_eq!(summary["total_products"], 3);
    let held = product_holdings(&app, &alice, &[COLLECTOR_BOX]).await;
    assert_eq!(held[0]["collection"]["quantity"], 1);
}

#[tokio::test]
async fn read_only_credentials_can_read_product_holdings_but_never_write() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-prod-ro@example.com", "read").await;
    let (_, token) = token_for(&app, &session, "read", "https://sitemap.test/api/mcp").await;
    // Something to read, written through the session.
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/collection/mtg/products/900001",
            &session,
            json!({ "quantity": 2, "foil_quantity": 0 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    for (credential, hint) in [(&key, "read_write API key"), (&token, "reconnect")] {
        let held = product_holdings(&app, credential, &[COLLECTOR_BOX]).await;
        assert_eq!(held[0]["collection"]["quantity"], 2);
        let out = list_holdings(&app, credential, json!({})).await;
        assert_eq!(mcp_ids(&out), [COLLECTOR_BOX]);

        for tool in ["add_products", "remove_products"] {
            for list in ["collection", "wishlist"] {
                let result = call(
                    &app,
                    credential,
                    tool,
                    json!({ "list": list, "items": [{ "product_id": COLLECTOR_BOX }] }),
                )
                .await;
                let message = tool_error(&result);
                assert!(message.contains("read-only"), "{tool}: {message}");
                assert!(message.contains("nothing was changed"), "{tool}: {message}");
                assert!(message.contains(hint), "{tool}: {message}");
            }
        }
    }
    let one = rest_get(&app, &session, "/api/collection/mtg/products/900001").await;
    assert_eq!(one, json!({ "quantity": 2, "foil_quantity": 0 }));
    assert_eq!(collection_rows(&app).await, 1);
    assert_eq!(wishlist_rows(&app).await, 0);
}
