//! The MCP `get_shared_cards` tool and the `demand` input of `get_needed_cards` /
//! `get_buy_list` (issue #762, part 1), driven through the real router over the seeded dummy
//! catalog: each answering exactly what its REST twin answers (`…/shared-cards`, `…/needed`,
//! `…/needed/buy-list` with `demand=max`), the scope arguments and their refusals, isolation
//! (another user's deck or folder is "not found"), paging, and `get_shared_cards` charging
//! the REST route's Analytics class against the very bucket it drains — after its argument
//! checks, so a malformed call spends nothing.

use super::harness::*;
use super::mcp::{BLUE_DRAKE, WHITE_SENTINEL, call, legacy, mcp_app, structured, tool_error};
use super::mcp_decks::{deck_user, new_deck};

/// A card neither the decks below hold nor the user owns.
const OTHER_CARD: &str = "dummy-dmb-0005";

/// Add `items` to a deck over MCP, asserting every item applied.
async fn add_items(app: &TestApp, key: &str, deck_id: i64, items: Value) {
    let added = structured(
        &call(
            app,
            key,
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": items }),
        )
        .await,
    );
    for item in added["items"].as_array().expect("items") {
        assert!(item.get("error").is_none_or(Value::is_null), "{item:?}");
    }
}

/// Three decks and a collection: the Sentinel in all three (two in the first, one in the
/// second's sideboard, one in the third's maybeboard — which never counts), the Drake in two,
/// one of each owned. Returns the deck ids.
async fn contended_decks(app: &TestApp, key: &str) -> [i64; 3] {
    let first = new_deck(app, key, json!({ "name": "First" })).await;
    let second = new_deck(app, key, json!({ "name": "Second" })).await;
    let third = new_deck(app, key, json!({ "name": "Third" })).await;
    add_items(
        app,
        key,
        first,
        json!([
            { "card_id": WHITE_SENTINEL, "quantity": 2 },
            { "card_id": BLUE_DRAKE },
            { "card_id": OTHER_CARD }
        ]),
    )
    .await;
    add_items(
        app,
        key,
        second,
        json!([
            { "card_id": WHITE_SENTINEL, "section": "Sideboard" },
            { "card_id": BLUE_DRAKE, "foil": true },
            { "card_id": OTHER_CARD }
        ]),
    )
    .await;
    add_items(
        app,
        key,
        third,
        json!([{ "card_id": WHITE_SENTINEL, "section": "Maybeboard" }]),
    )
    .await;
    structured(
        &call(
            app,
            key,
            "add_cards",
            json!({ "items": [{ "card_id": WHITE_SENTINEL }, { "card_id": BLUE_DRAKE }] }),
        )
        .await,
    );
    [first, second, third]
}

/// `(card id, owned, required, short_by)` per entry (REST `data` or the tool's `cards`).
fn shared_rows(rows: &Value) -> Vec<(String, i64, i64, i64)> {
    rows.as_array()
        .expect("rows")
        .iter()
        .map(|row| {
            (
                row["card"]["id"].as_str().expect("id").to_string(),
                row["owned"].as_i64().expect("owned"),
                row["required"].as_i64().expect("required"),
                row["short_by"].as_i64().expect("short_by"),
            )
        })
        .collect()
}

async fn rest_get(app: &TestApp, session: &str, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(app, get_with_bearer(uri, session)).await;
    (status, body)
}

#[tokio::test]
async fn get_shared_cards_answers_the_rest_read_paged_and_scoped() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-shared@example.com").await;
    let [first, second, third] = contended_decks(&app, &key).await;

    let all = structured(&call(&app, &key, "get_shared_cards", json!({})).await);
    let (status, rest) = rest_get(&app, &session, "/api/decks/mtg/shared-cards").await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(shared_rows(&all["cards"]), shared_rows(&rest["data"]));
    assert_eq!(all["totals"], rest["totals"]);
    assert_eq!(all["scope"], json!({ "deck_count": 3, "folder": null }));
    assert_eq!(
        (&all["total"], &all["has_more"]),
        (&json!(2), &json!(false))
    );
    // The Sentinel: 2 + 1 (sideboard) wanted, the maybeboard copy never; one held. The
    // Drake: one regular and one foil copy wanted, one held. The unowned card is absent.
    let rows = shared_rows(&all["cards"]);
    assert!(
        rows.contains(&(WHITE_SENTINEL.to_string(), 1, 3, 2)),
        "{rows:?}"
    );
    assert!(
        rows.contains(&(BLUE_DRAKE.to_string(), 1, 2, 1)),
        "{rows:?}"
    );
    let sentinel = all["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["card"]["id"] == WHITE_SENTINEL)
        .unwrap();
    assert_eq!(sentinel["deck_count"], 2);
    assert_eq!(
        sentinel["decks"],
        json!([
            { "deck_id": first, "name": "First", "quantity": 2 },
            { "deck_id": second, "name": "Second", "quantity": 1 }
        ])
    );

    // Paged one card at a time, the pages are the list.
    let mut paged = Vec::new();
    for page in 1..=2 {
        let one = structured(
            &call(
                &app,
                &key,
                "get_shared_cards",
                json!({ "limit": 1, "page": page }),
            )
            .await,
        );
        assert_eq!(one["has_more"], page < 2);
        assert_eq!(one["totals"], all["totals"]);
        paged.extend(shared_rows(&one["cards"]));
    }
    assert_eq!(paged, shared_rows(&all["cards"]));

    // Scoped to decks: the REST answer. The third deck's only copy is in its maybeboard,
    // so it and the first contend for nothing.
    for (arguments, uri) in [
        (
            json!({ "deck_ids": [first, second] }),
            format!("/api/decks/mtg/shared-cards?deck_ids={first},{second}"),
        ),
        (
            json!({ "deck_ids": [first, third] }),
            format!("/api/decks/mtg/shared-cards?deck_ids={first},{third}"),
        ),
    ] {
        let ours = structured(&call(&app, &key, "get_shared_cards", arguments).await);
        let (_, theirs) = rest_get(&app, &session, &uri).await;
        assert_eq!(
            shared_rows(&ours["cards"]),
            shared_rows(&theirs["data"]),
            "{uri}"
        );
        assert_eq!(ours["scope"]["deck_count"], theirs["deck_count"], "{uri}");
    }
    let none = structured(
        &call(
            &app,
            &key,
            "get_shared_cards",
            json!({ "deck_ids": [first, third] }),
        )
        .await,
    );
    assert_eq!(none["cards"], json!([]));

    // Scoped to a folder.
    let folder = structured(
        &call(&app, &key, "create_deck_folder", json!({ "name": "Pod" })).await,
    )["folder_id"]
        .as_i64()
        .unwrap();
    for deck_id in [first, second] {
        structured(
            &call(
                &app,
                &key,
                "move_deck_to_folder",
                json!({ "deck_id": deck_id, "folder_id": folder }),
            )
            .await,
        );
    }
    let filed = structured(
        &call(
            &app,
            &key,
            "get_shared_cards",
            json!({ "folder_id": folder }),
        )
        .await,
    );
    assert_eq!(
        filed["scope"],
        json!({ "deck_count": 2, "folder": { "folder_id": folder, "name": "Pod" } })
    );
    assert_eq!(shared_rows(&filed["cards"]), shared_rows(&all["cards"]));

    // Another user's deck or folder is "not found"; their own answer is empty.
    let (_, stranger) = deck_user(&app, "mcp-shared-stranger@example.com").await;
    for (arguments, expected) in [
        (json!({ "deck_ids": [first] }), "deck not found"),
        (json!({ "deck_ids": [999_999] }), "deck not found"),
        (json!({ "folder_id": folder }), "folder not found"),
    ] {
        let message =
            tool_error(&call(&app, &stranger, "get_shared_cards", arguments.clone()).await);
        assert_eq!(message, expected, "{arguments}");
    }
    let theirs = structured(&call(&app, &stranger, "get_shared_cards", json!({})).await);
    assert_eq!(theirs["cards"], json!([]));
    assert_eq!(theirs["scope"]["deck_count"], 0);
}

#[tokio::test]
async fn get_shared_cards_refuses_bad_scopes_before_spending_the_analytics_budget() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-shared-rate@example.com").await;

    // Malformed calls fail their argument checks before the charge.
    for _ in 0..12 {
        for (arguments, expected) in [
            (json!({ "deck_ids": [1], "folder_id": 1 }), "not both"),
            (json!({ "deck_ids": [] }), "at least one deck"),
            (json!({ "deck_ids": [0] }), "positive integer"),
            (json!({ "folder_id": 0 }), "positive integer"),
            (json!({ "limit": 101 }), "limit"),
        ] {
            let message =
                tool_error(&call(&app, &key, "get_shared_cards", arguments.clone()).await);
            assert!(message.contains(expected), "{arguments}: {message}");
            assert!(!message.contains("rate limited"), "{message}");
        }
    }
    // The Analytics class: a burst of 30 (a refilled cell may let one or two more through).
    let mut passed = 0;
    let refusal = loop {
        let result = call(&app, &key, "get_shared_cards", json!({})).await;
        if result["isError"] == true {
            break tool_error(&result);
        }
        structured(&result);
        passed += 1;
        assert!(passed < 40, "the Analytics class never limited the tool");
    };
    assert!((30..=32).contains(&passed), "{passed}: {refusal}");
    assert!(refusal.contains("rate limited"), "{refusal}");
    assert!(refusal.contains("nothing was read"), "{refusal}");
    assert!(refusal.contains("get_shared_cards"), "{refusal}");
    // The REST route shares the bucket; a General-class tool still answers.
    let (status, _) = rest_get(&app, &session, "/api/decks/mtg/shared-cards").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    structured(&call(&app, &key, "get_needed_cards", json!({})).await);
}

#[tokio::test]
async fn needed_and_buy_list_tools_take_the_demand_mode() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-demand@example.com").await;
    let [first, second, _] = contended_decks(&app, &key).await;

    let (status, rest) = rest_get(&app, &session, "/api/decks/mtg/needed?demand=max").await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    let max = structured(&call(&app, &key, "get_needed_cards", json!({ "demand": "max" })).await);
    assert_eq!(max["demand"], "max");
    assert_eq!(max["totals"], rest["totals"]);
    let ids = |rows: &Value, card: &str| -> Vec<(String, i64, i64)> {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r[card]["id"].as_str().unwrap().to_string(),
                    r["needed"].as_i64().unwrap(),
                    r["required"].as_i64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(ids(&max["cards"], "card"), ids(&rest["data"], "card"));
    // Sentinel: the first deck's 2, one held -> 1 (sum would be 2). Drake: covered by
    // moving the held copy. The unowned card: each deck wants one -> 1 (sum would be 2).
    let mut rows = ids(&max["cards"], "card");
    rows.sort();
    let mut expected = vec![
        (WHITE_SENTINEL.to_string(), 1, 2),
        (OTHER_CARD.to_string(), 1, 1),
    ];
    expected.sort();
    assert_eq!(rows, expected);
    let sum = structured(&call(&app, &key, "get_needed_cards", json!({})).await);
    assert_eq!(sum["demand"], "sum");
    assert_eq!(sum["totals"]["copies"], 5, "{sum:?}");

    // Scoped: the deck on its own.
    let scoped = structured(
        &call(
            &app,
            &key,
            "get_needed_cards",
            json!({ "demand": "max", "deck_id": second }),
        )
        .await,
    );
    let (_, rest_scoped) = rest_get(
        &app,
        &session,
        &format!("/api/decks/mtg/needed?demand=max&deck_id={second}"),
    )
    .await;
    assert_eq!(
        ids(&scoped["cards"], "card"),
        ids(&rest_scoped["data"], "card")
    );
    assert_eq!(
        ids(&scoped["cards"], "card"),
        [(OTHER_CARD.to_string(), 1, 1)]
    );

    // The buy list: the same `max` shortfall as the REST buy list.
    let buy = structured(
        &call(
            &app,
            &key,
            "get_buy_list",
            json!({ "source": "decks", "demand": "max", "deck_id": first }),
        )
        .await,
    );
    let (_, rest_buy) = rest_get(
        &app,
        &session,
        &format!("/api/decks/mtg/needed/buy-list?demand=max&deck_id={first}"),
    )
    .await;
    assert_eq!(buy["cards"].as_array().unwrap().len(), 2, "{buy:?}");
    for (ours, theirs) in buy["cards"]
        .as_array()
        .unwrap()
        .iter()
        .zip(rest_buy["cards"].as_array().unwrap())
    {
        assert_eq!(ours["card_id"], theirs["card_id"]);
        assert_eq!(ours["quantity"], theirs["quantity"]);
    }
    // `demand` is the decks' argument only; an unknown value is refused.
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_buy_list",
            json!({ "source": "wishlist", "demand": "max" }),
        )
        .await,
    );
    assert!(message.contains("for source \"decks\""), "{message}");
    // An unknown value fails argument parsing: a JSON-RPC invalid-params error.
    let (status, _, body) = send(
        &app,
        legacy(
            &key,
            "tools/call",
            json!({ "name": "get_needed_cards", "arguments": { "demand": "min" } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.get("error").is_some() || body["result"]["isError"] == true,
        "{body:?}"
    );
}
