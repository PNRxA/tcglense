//! The MCP server's `add_deck_to_collection` tool, driven through the real router over the
//! seeded dummy catalog: a deck's (maybeboards skipped) — the user's own, or another user's
//! public deck by `handle` — or a precon's cards into the
//! collection through the REST add-to-collection cores — additive and not idempotent, the
//! collection REST reads agreeing with every summary, the wish list and the deck untouched,
//! the exactly-one-source validation, isolation between users, the read-only refusal, and the
//! `Import` rate class charged against the very bucket the REST routes drain.

use std::collections::BTreeMap;

use super::harness::*;
use super::mcp::{BLUE_DRAKE, WHITE_SENTINEL, call, mcp_app, structured, tool_error};
use super::mcp_decks::{COMMANDER_SLUG, deck_user, new_deck, rest_deck};

const TOOL: &str = "add_deck_to_collection";
/// The sideboard card of [`build_deck`].
const SIDE_CARD: &str = "dummy-dmb-0004";
/// The maybeboard card of [`build_deck`]: never added.
const MAYBE_CARD: &str = "dummy-dmb-0006";

/// A deck built over MCP: 2 Sentinels in the deck proper and 1 in the sideboard, a foil
/// Drake, a sideboard card, and a card in the maybeboard. Adding it to the collection is
/// Sentinel 3 regular, Drake 1 foil, the sideboard card 1 regular — and no maybeboard card.
async fn build_deck(app: &TestApp, key: &str, name: &str) -> i64 {
    let deck_id = new_deck(app, key, json!({ "name": name })).await;
    let added = structured(
        &call(
            app,
            key,
            "add_deck_cards",
            json!({
                "deck_id": deck_id,
                "items": [
                    { "card_id": WHITE_SENTINEL, "quantity": 2 },
                    { "card_id": WHITE_SENTINEL, "section": "Sideboard" },
                    { "card_id": BLUE_DRAKE, "foil": true },
                    { "card_id": SIDE_CARD, "section": "Sideboard" },
                    { "card_id": MAYBE_CARD, "section": "Maybeboard" }
                ]
            }),
        )
        .await,
    );
    for item in added["items"].as_array().expect("items") {
        assert!(item.get("error").is_none_or(Value::is_null), "{item:?}");
    }
    deck_id
}

/// What [`build_deck`]'s deck adds, per card: `(regular, foil)`.
fn deck_expected(times: i64) -> BTreeMap<String, (i64, i64)> {
    BTreeMap::from([
        (WHITE_SENTINEL.to_string(), (3 * times, 0)),
        (BLUE_DRAKE.to_string(), (0, times)),
        (SIDE_CARD.to_string(), (times, 0)),
    ])
}

/// The whole collection as REST lists it: card id -> `(regular, foil)`.
async fn rest_collection(app: &TestApp, session: &str) -> BTreeMap<String, (i64, i64)> {
    let (status, _, list) = send(
        app,
        get_with_bearer("/api/collection/mtg?page_size=200", session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    let rows = list["data"].as_array().expect("data");
    assert_eq!(list["total"].as_u64(), Some(rows.len() as u64), "{list:?}");
    rows.iter()
        .map(|row| {
            (
                row["card"]["id"].as_str().expect("card id").to_string(),
                (
                    row["quantity"].as_i64().expect("quantity"),
                    row["foil_quantity"].as_i64().expect("foil_quantity"),
                ),
            )
        })
        .collect()
}

/// One card's owned counts through the collection entry read: `(regular, foil)`.
async fn owned(app: &TestApp, session: &str, card: &str) -> (i64, i64) {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/collection/mtg/cards/{card}"), session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    (
        body["quantity"].as_i64().expect("quantity"),
        body["foil_quantity"].as_i64().expect("foil_quantity"),
    )
}

/// The wish list's size as REST lists it.
async fn wishlist_total(app: &TestApp, session: &str) -> u64 {
    let (status, _, list) = send(app, get_with_bearer("/api/wishlist/mtg", session)).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    list["total"].as_u64().expect("total")
}

/// A precon's cards (from `get_precon` over MCP), folded per printing: `(regular, foil)`.
async fn precon_expected(
    app: &TestApp,
    key: &str,
    slug: &str,
) -> (String, BTreeMap<String, (i64, i64)>) {
    let precon = structured(&call(app, key, "get_precon", json!({ "slug": slug })).await);
    assert_eq!(precon["truncated"], false);
    let mut expected: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for row in precon["cards"].as_array().expect("cards") {
        // `get_precon` flattens the card line into the row.
        let id = row["id"].as_str().expect("card id").to_string();
        let quantity = row["quantity"].as_i64().expect("quantity");
        let entry = expected.entry(id).or_default();
        if row["foil"] == true {
            entry.1 += quantity;
        } else {
            entry.0 += quantity;
        }
    }
    // `get_precon` flattens the precon summary into its output too.
    let name = precon["name"].as_str().expect("name").to_string();
    (name, expected)
}

/// The summary a REST add-to-collection answers, in the tool's names.
fn as_tool_summary(rest: &Value) -> Value {
    let regular = rest["regular_copies"].as_i64().expect("regular");
    let foil = rest["foil_copies"].as_i64().expect("foil");
    json!({
        "distinct_cards": rest["cards"],
        "regular_copies": regular,
        "foil_copies": foil,
        "total_copies": regular + foil,
        "skipped_cards": rest["skipped_cards"],
    })
}

/// A REST add-to-collection `POST`: `(status, body)`.
async fn rest_add(app: &TestApp, session: &str, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(app, json_with_bearer("POST", uri, session, json!({}))).await;
    (status, body)
}

#[tokio::test]
async fn a_deck_goes_into_the_collection_without_its_maybeboard_and_twice_is_double() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-d2c@example.com").await;
    let deck_id = build_deck(&app, &key, "To collect").await;
    let (_, deck_before) = rest_deck(&app, &session, deck_id).await;

    let first = structured(&call(&app, &key, TOOL, json!({ "deck_id": deck_id })).await);
    assert_eq!(
        first["source"],
        json!({
            "kind": "deck",
            "deck_id": deck_id,
            "name": "To collect",
            // The deck tools' one `DeckRef`: the deck's copies, maybeboard excluded.
            "card_count": 5,
            "url": format!("https://sitemap.test/decks/mtg/{deck_id}"),
        })
    );
    assert_eq!(
        first["added_to_collection"],
        json!({
            "distinct_cards": 3,
            "regular_copies": 4,
            "foil_copies": 1,
            "total_copies": 5,
            "skipped_cards": 0,
        })
    );
    // Exactly the deck proper + sideboard, each in its finish's bucket; no maybeboard card.
    assert_eq!(rest_collection(&app, &session).await, deck_expected(1));
    assert_eq!(owned(&app, &session, MAYBE_CARD).await, (0, 0));
    let held = structured(
        &call(
            &app,
            &key,
            "get_holdings",
            json!({ "card_ids": [WHITE_SENTINEL, BLUE_DRAKE, MAYBE_CARD] }),
        )
        .await,
    );
    assert_eq!(held["holdings"][0]["collection"]["quantity"], 3);
    assert_eq!(held["holdings"][1]["collection"]["foil_quantity"], 1);
    assert_eq!(held["holdings"][1]["collection"]["quantity"], 0);
    assert_eq!(held["holdings"][2]["collection"]["quantity"], 0);

    // Not idempotent: a second call adds everything again. A blank `precon` (a client
    // filling an unused optional with "") counts as absent, so this is the deck again.
    let second = structured(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "deck_id": deck_id, "precon": "" }),
        )
        .await,
    );
    assert_eq!(second["source"], first["source"]);
    assert_eq!(second["added_to_collection"], first["added_to_collection"]);
    assert_eq!(rest_collection(&app, &session).await, deck_expected(2));

    // The wish list and the deck are untouched.
    assert_eq!(wishlist_total(&app, &session).await, 0);
    let (_, deck_after) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(deck_after, deck_before);

    // A second user doing the same through REST ends up with the same collection and the
    // same summary.
    let (other_session, other_key) = deck_user(&app, "mcp-d2c-rest@example.com").await;
    let other_deck = build_deck(&app, &other_key, "To collect").await;
    let (status, rest) = rest_add(
        &app,
        &other_session,
        &format!("/api/decks/mtg/{other_deck}/collection"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(as_tool_summary(&rest), first["added_to_collection"]);
    assert_eq!(
        rest_collection(&app, &other_session).await,
        deck_expected(1)
    );
}

#[tokio::test]
async fn a_precon_goes_into_the_collection_as_its_page_lists_it() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-p2c@example.com").await;
    let (name, expected) = precon_expected(&app, &key, COMMANDER_SLUG).await;
    assert!(!expected.is_empty());

    let added = structured(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "precon": format!("  {COMMANDER_SLUG} ") }),
        )
        .await,
    );
    assert_eq!(
        added["source"],
        json!({
            "kind": "precon",
            "slug": COMMANDER_SLUG,
            "name": name,
            "url": format!("https://sitemap.test/decks/mtg/precons/{COMMANDER_SLUG}"),
        })
    );
    let regular: i64 = expected.values().map(|c| c.0).sum();
    let foil: i64 = expected.values().map(|c| c.1).sum();
    assert_eq!(
        added["added_to_collection"],
        json!({
            "distinct_cards": expected.len(),
            "regular_copies": regular,
            "foil_copies": foil,
            "total_copies": regular + foil,
            "skipped_cards": 0,
        })
    );
    for (id, counts) in &expected {
        assert_eq!(owned(&app, &session, id).await, *counts, "{id}");
    }

    // The REST route, for a second user: the same summary and the same holdings.
    let (other, _) = deck_user(&app, "mcp-p2c-rest@example.com").await;
    let (status, rest) = rest_add(
        &app,
        &other,
        &format!("/api/decks/mtg/precons/{COMMANDER_SLUG}/collection"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(as_tool_summary(&rest), added["added_to_collection"]);
    assert_eq!(
        rest_collection(&app, &other).await,
        rest_collection(&app, &session).await
    );

    // Not idempotent here either; the wish list is untouched.
    structured(&call(&app, &key, TOOL, json!({ "precon": COMMANDER_SLUG })).await);
    for (id, (regular, foil)) in &expected {
        assert_eq!(
            owned(&app, &session, id).await,
            (regular * 2, foil * 2),
            "{id}"
        );
    }
    assert_eq!(wishlist_total(&app, &session).await, 0);
}

/// Give the user a handle and publish `deck_id`: the handle.
async fn publish(app: &TestApp, session: &str, username: &str, deck_id: i64) -> String {
    let (status, _, user) = send(
        app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            session,
            json!({ "username": username }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{user:?}");
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            session,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    user["handle"].as_str().expect("handle").to_string()
}

#[tokio::test]
async fn another_users_public_deck_goes_into_the_callers_collection_by_handle() {
    let app = mcp_app().await;
    let (alice_session, alice) = deck_user(&app, "mcp-d2c-pub-alice@example.com").await;
    let (bob_session, bob) = deck_user(&app, "mcp-d2c-pub-bob@example.com").await;
    let public = build_deck(&app, &alice, "Shared list").await;
    let private = build_deck(&app, &alice, "Private list").await;
    let handle = publish(&app, &alice_session, "alicelist", public).await;
    let (_, deck_before) = rest_deck(&app, &alice_session, public).await;

    let added = structured(
        &call(
            &app,
            &bob,
            TOOL,
            json!({ "deck_id": public, "handle": format!(" {handle} ") }),
        )
        .await,
    );
    assert_eq!(
        added["source"],
        json!({
            "kind": "public_deck",
            "deck_id": public,
            "name": "Shared list",
            "handle": handle,
            "card_count": 5,
            "url": format!("https://sitemap.test/u/{handle}/decks/{public}"),
        })
    );
    assert_eq!(
        added["added_to_collection"],
        json!({
            "distinct_cards": 3,
            "regular_copies": 4,
            "foil_copies": 1,
            "total_copies": 5,
            "skipped_cards": 0,
        })
    );
    // Bob's collection, never Alice's; her deck is untouched.
    assert_eq!(rest_collection(&app, &bob_session).await, deck_expected(1));
    assert!(rest_collection(&app, &alice_session).await.is_empty());
    let (_, deck_after) = rest_deck(&app, &alice_session, public).await;
    assert_eq!(deck_after, deck_before);

    // The REST public route answers the same summary for a third user.
    let (carol_session, _) = deck_user(&app, "mcp-d2c-pub-carol@example.com").await;
    let (status, rest) = rest_add(
        &app,
        &carol_session,
        &format!("/api/u/{handle}/decks/{public}/collection"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(as_tool_summary(&rest), added["added_to_collection"]);

    // A private deck, an unknown handle, the wrong handle, a handle alone or beside a precon:
    // refused, nothing written.
    for (arguments, expected) in [
        (
            json!({ "deck_id": private, "handle": handle }),
            "deck not found",
        ),
        (
            json!({ "deck_id": public, "handle": "nobody-9999" }),
            "deck not found",
        ),
        (
            json!({ "deck_id": 999_999, "handle": handle }),
            "deck not found",
        ),
        (json!({ "handle": handle }), "with that deck's deck_id"),
        (
            json!({ "handle": handle, "precon": COMMANDER_SLUG }),
            "with that deck's deck_id",
        ),
        (
            json!({ "deck_id": public, "handle": handle, "precon": COMMANDER_SLUG }),
            "exactly one",
        ),
        (
            json!({ "deck_id": public, "handle": "h".repeat(26) }),
            "handle must be at most 25 characters",
        ),
    ] {
        let message = tool_error(&call(&app, &bob, TOOL, arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
    assert_eq!(rest_collection(&app, &bob_session).await, deck_expected(1));

    // A read-only credential is refused with a handle too.
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &bob_session,
            json!({ "name": "ro", "scope": "read" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let read_key = body["key"].as_str().expect("key");
    let message = tool_error(
        &call(
            &app,
            read_key,
            TOOL,
            json!({ "deck_id": public, "handle": handle }),
        )
        .await,
    );
    assert!(message.contains("read-only"), "{message}");
    assert_eq!(rest_collection(&app, &bob_session).await, deck_expected(1));
}

#[tokio::test]
async fn bad_arguments_are_refused_and_nothing_is_written() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-d2c-bad@example.com").await;
    let deck_id = build_deck(&app, &key, "Full").await;
    let empty = new_deck(&app, &key, json!({ "name": "Empty" })).await;
    let maybe_only = new_deck(&app, &key, json!({ "name": "Maybe only" })).await;
    structured(
        &call(
            &app,
            &key,
            "add_deck_cards",
            json!({
                "deck_id": maybe_only,
                "items": [{ "card_id": MAYBE_CARD, "section": "Maybeboard" }]
            }),
        )
        .await,
    );

    let cases = [
        (
            json!({ "deck_id": deck_id, "precon": COMMANDER_SLUG }),
            "exactly one",
        ),
        (json!({}), "exactly one"),
        (json!({ "deck_id": 0 }), "positive integer"),
        (json!({ "deck_id": -4 }), "positive integer"),
        (json!({ "deck_id": 4_294_967_296_i64 }), "positive integer"),
        (json!({ "precon": "   " }), "exactly one"),
        (json!({ "precon": "" }), "exactly one"),
        (json!({ "precon": "x".repeat(201) }), "at most 200"),
        (
            json!({ "precon": "no-such-precon" }),
            "preconstructed deck not found",
        ),
        (json!({ "deck_id": empty }), "maybeboards don't count"),
        (json!({ "deck_id": maybe_only }), "maybeboards don't count"),
        (json!({ "deck_id": 999_999 }), "deck not found"),
        (
            json!({ "deck_id": deck_id, "game": "pokemon" }),
            "unknown game",
        ),
    ];
    for (arguments, expected) in cases {
        let message = tool_error(&call(&app, &key, TOOL, arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
    assert!(rest_collection(&app, &session).await.is_empty());
    assert_eq!(wishlist_total(&app, &session).await, 0);
}

#[tokio::test]
async fn another_users_deck_is_not_found_and_nothing_changes() {
    let app = mcp_app().await;
    let (alice_session, alice) = deck_user(&app, "mcp-d2c-alice@example.com").await;
    let (bob_session, bob) = deck_user(&app, "mcp-d2c-bob@example.com").await;
    let alices = build_deck(&app, &alice, "Alice's").await;

    let message = tool_error(&call(&app, &bob, TOOL, json!({ "deck_id": alices })).await);
    assert!(message.contains("deck not found"), "{message}");
    assert!(rest_collection(&app, &bob_session).await.is_empty());
    assert!(rest_collection(&app, &alice_session).await.is_empty());
}

#[tokio::test]
async fn a_read_only_credential_is_refused_and_nothing_is_written() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-d2c-ro@example.com").await;
    let deck_id = build_deck(&app, &key, "Read-only").await;
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &session,
            json!({ "name": "ro", "scope": "read" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let read_key = body["key"].as_str().expect("key").to_string();

    for arguments in [
        json!({ "deck_id": deck_id }),
        json!({ "precon": COMMANDER_SLUG }),
    ] {
        let message = tool_error(&call(&app, &read_key, TOOL, arguments).await);
        assert!(message.contains("read-only"), "{message}");
        assert!(message.contains("nothing was changed"), "{message}");
    }
    assert!(rest_collection(&app, &session).await.is_empty());
}

// The `Import` class allows a burst of 10 per user and refills one cell every 6 s (GCRA). An
// in-process call takes milliseconds, but a loaded machine may let a cell come back while a
// burst is being spent, so the tests send until the first refusal and bound when it arrives
// — and check the collection holds exactly what the calls that passed added.

/// Call the tool on `deck_id` until it is refused: `(calls that passed, the refusal)`.
async fn add_until_refused(app: &TestApp, key: &str, deck_id: i64) -> (i64, String) {
    let mut passed = 0;
    loop {
        let result = call(app, key, TOOL, json!({ "deck_id": deck_id })).await;
        if result["isError"] == true {
            return (passed, tool_error(&result));
        }
        structured(&result);
        passed += 1;
        assert!(passed < 20, "the Import class never limited the tool");
    }
}

#[tokio::test]
async fn the_eleventh_add_in_a_minute_is_refused_and_writes_nothing() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-d2c-rate@example.com").await;
    let deck_id = build_deck(&app, &key, "Rate").await;
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &session,
            json!({ "name": "ro", "scope": "read" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let read_key = body["key"].as_str().expect("key").to_string();

    // None of these spends the budget: a read-only credential is refused before the tool
    // runs, and a malformed call fails its argument-shape checks before the charge.
    for _ in 0..12 {
        let message = tool_error(&call(&app, &read_key, TOOL, json!({ "deck_id": deck_id })).await);
        assert!(message.contains("read-only"), "{message}");
        for arguments in [
            json!({}),
            json!({ "deck_id": deck_id, "precon": COMMANDER_SLUG }),
            json!({ "deck_id": 0 }),
            json!({ "precon": "x".repeat(201) }),
        ] {
            let message = tool_error(&call(&app, &key, TOOL, arguments).await);
            assert!(!message.contains("rate limited"), "{message}");
        }
    }

    let (passed, refusal) = add_until_refused(&app, &key, deck_id).await;
    assert!(passed >= 10, "refused after only {passed} adds: {refusal}");
    assert!(passed <= 12, "{passed} adds passed a 10-a-minute class");
    assert!(refusal.contains("rate limited"), "{refusal}");
    assert!(refusal.contains("nothing was added"), "{refusal}");
    assert!(refusal.contains("wait "), "{refusal}");
    assert!(refusal.contains(" second"), "{refusal}");
    // Exactly what the calls that passed added: the refused one wrote nothing.
    assert_eq!(rest_collection(&app, &session).await, deck_expected(passed));

    // General-class tools still answer.
    let held = structured(
        &call(
            &app,
            &key,
            "get_holdings",
            json!({ "card_ids": [WHITE_SENTINEL] }),
        )
        .await,
    );
    assert_eq!(held["holdings"][0]["collection"]["quantity"], 3 * passed);
    structured(&call(&app, &key, "list_decks", json!({})).await);
}

#[tokio::test]
async fn the_budget_is_shared_with_the_rest_import_routes() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-d2c-shared@example.com").await;
    let deck_id = build_deck(&app, &key, "Shared").await;
    let rest_uri = format!("/api/decks/mtg/{deck_id}/collection");

    // Five over MCP, five over REST: the burst of 10, spent between the two surfaces.
    for i in 0..5 {
        structured(&call(&app, &key, TOOL, json!({ "deck_id": deck_id })).await);
        let (status, body) = rest_add(&app, &session, &rest_uri).await;
        assert_eq!(status, StatusCode::OK, "REST add {i}: {body:?}");
    }
    // The next MCP call is refused (a refilled cell may let one through first).
    let (extra_mcp, refusal) = add_until_refused(&app, &key, deck_id).await;
    assert!(extra_mcp <= 2, "{extra_mcp} MCP adds passed a spent budget");
    assert!(refusal.contains("rate limited"), "{refusal}");
    // And the next REST import-class request is a 429.
    let mut extra_rest = 0;
    loop {
        let (status, body) = rest_add(&app, &session, &rest_uri).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
        assert_eq!(status, StatusCode::OK, "{body:?}");
        extra_rest += 1;
        assert!(
            extra_rest <= 2,
            "{extra_rest} REST adds passed a spent budget"
        );
    }
    assert_eq!(
        rest_collection(&app, &session).await,
        deck_expected(10 + extra_mcp + extra_rest)
    );

    // Both ways: a fresh user spends the burst over REST, and MCP is refused straight away.
    let (other_session, other_key) = deck_user(&app, "mcp-d2c-shared-2@example.com").await;
    let other_deck = build_deck(&app, &other_key, "Shared 2").await;
    let other_uri = format!("/api/decks/mtg/{other_deck}/collection");
    let mut rest_passed = 0;
    loop {
        let (status, body) = rest_add(&app, &other_session, &other_uri).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
        assert_eq!(status, StatusCode::OK, "{body:?}");
        rest_passed += 1;
        assert!(rest_passed < 20, "the Import class never limited REST");
    }
    assert!(rest_passed >= 10, "REST limited after only {rest_passed}");
    let (extra, refusal) = add_until_refused(&app, &other_key, other_deck).await;
    assert!(extra <= 2, "{extra} MCP adds passed a budget REST spent");
    assert!(refusal.contains("rate limited"), "{refusal}");
}
