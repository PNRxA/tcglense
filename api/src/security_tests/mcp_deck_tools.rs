//! The MCP server's deck-management tools — `copy_deck`, `compare_decks`, `get_needed_cards`,
//! `get_buy_list`, `find_decks_with_card` — driven through the real router over the seeded
//! dummy catalog: each answering exactly what its REST twin answers (the copy, the diff, the
//! needed list, the two buy lists, the containing read), ownership (a foreign deck, a private
//! public-deck, an unknown handle are one "deck not found"), the caps and paging, the
//! read-only refusal of `copy_deck` with nothing written, and `get_buy_list` charging the
//! REST buy lists' Analytics class against the very bucket they drain.

use std::collections::BTreeMap;

use sea_orm::{EntityTrait, PaginatorTrait};

use super::harness::*;
use super::mcp::{
    BLUE_DRAKE, WHITE_SENTINEL, call, mcp_app, structured, tool_error, user_with_key,
};
use super::mcp_decks::{deck_user, new_deck, rest_deck};
use crate::entities::prelude::Deck;

/// A sideboard card of [`build_deck`].
const SIDE_CARD: &str = "dummy-dmb-0004";
/// The maybeboard card of [`build_deck`].
const MAYBE_CARD: &str = "dummy-dmb-0006";
/// A card [`build_deck`] does not hold.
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

/// A deck built over MCP: 2 Sentinels and a foil Drake in the deck proper, a sideboard card,
/// and a card in the maybeboard.
async fn build_deck(app: &TestApp, key: &str, name: &str) -> i64 {
    let deck_id = new_deck(app, key, json!({ "name": name, "format": "Modern" })).await;
    add_items(
        app,
        key,
        deck_id,
        json!([
            { "card_id": WHITE_SENTINEL, "quantity": 2 },
            { "card_id": BLUE_DRAKE, "foil": true },
            { "card_id": SIDE_CARD, "section": "Sideboard" },
            { "card_id": MAYBE_CARD, "section": "Maybeboard" }
        ]),
    )
    .await;
    deck_id
}

/// One section as a copy must keep it: name, maybeboard flag, sorted
/// `(card id, regular, foil)` rows.
type SectionContents = (String, bool, Vec<(String, i64, i64)>);

/// A REST deck detail folded to what a copy must keep: section name -> sorted
/// `(card id, regular, foil)`, plus each section's maybeboard flag, in display order.
fn deck_contents(detail: &Value) -> Vec<SectionContents> {
    let sections = detail["sections"].as_array().expect("sections");
    let cards = detail["cards"].as_array().expect("cards");
    sections
        .iter()
        .map(|section| {
            let mut rows: Vec<(String, i64, i64)> = cards
                .iter()
                .filter(|card| card["section_id"] == section["id"])
                .map(|card| {
                    (
                        card["card"]["id"].as_str().expect("id").to_string(),
                        card["quantity"].as_i64().expect("quantity"),
                        card["foil_quantity"].as_i64().expect("foil"),
                    )
                })
                .collect();
            rows.sort();
            (
                section["name"].as_str().expect("name").to_string(),
                section["is_maybeboard"].as_bool().expect("flag"),
                rows,
            )
        })
        .collect()
}

/// A REST `GET`: `(status, body)`.
async fn rest_get(app: &TestApp, session: &str, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(app, get_with_bearer(uri, session)).await;
    (status, body)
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

async fn deck_count(app: &TestApp) -> u64 {
    Deck::find().count(&app.state.db).await.unwrap()
}

// ---------- copy_deck ----------

#[tokio::test]
async fn copy_deck_duplicates_an_own_deck_into_its_folder() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-copy@example.com").await;
    let deck_id = build_deck(&app, &key, "Original").await;
    let folder = structured(
        &call(&app, &key, "create_deck_folder", json!({ "name": "Brews" })).await,
    )["folder_id"]
        .clone();
    structured(
        &call(
            &app,
            &key,
            "move_deck_to_folder",
            json!({ "deck_id": deck_id, "folder_id": folder }),
        )
        .await,
    );
    let (_, before) = rest_deck(&app, &session, deck_id).await;

    let copied = structured(&call(&app, &key, "copy_deck", json!({ "deck_id": deck_id })).await);
    let copy_id = copied["deck"]["deck_id"].as_i64().expect("deck_id");
    assert_ne!(copy_id, deck_id);
    assert_eq!(copied["deck"]["name"], "Original (copy)");
    assert_eq!(copied["deck"]["format"], "Modern");
    assert_eq!(copied["deck"]["folder_id"], folder);
    assert_eq!(copied["deck"]["is_public"], false);
    // Maybeboard excluded from the count, as the source's.
    assert_eq!(copied["deck"]["card_count"], 4);
    assert_eq!(
        copied["copied_from"],
        json!({
            "deck_id": deck_id,
            "name": "Original",
            "handle": null,
            "url": format!("https://sitemap.test/decks/mtg/{deck_id}"),
        })
    );
    assert_eq!(
        copied["sections"].as_array().map(Vec::len),
        before["sections"].as_array().map(Vec::len)
    );

    // REST reads the copy as the source's twin; the source is untouched.
    let (status, copy) = rest_deck(&app, &session, copy_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deck_contents(&copy), deck_contents(&before));
    let (_, after) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(after, before);

    // A name of the caller's choosing; a second call is a second copy.
    let named = structured(
        &call(
            &app,
            &key,
            "copy_deck",
            json!({ "deck_id": deck_id, "name": "  Version 2 " }),
        )
        .await,
    );
    assert_eq!(named["deck"]["name"], "Version 2");
    structured(&call(&app, &key, "copy_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(deck_count(&app).await, 4);

    // The REST duplicate makes the same deck.
    let (status, _, rest) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/copy"),
            &session,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(rest["name"], "Original (copy)");
    assert_eq!(rest["folder_id"], folder);
    let (_, rest_copy) = rest_deck(&app, &session, rest["id"].as_i64().unwrap()).await;
    assert_eq!(deck_contents(&rest_copy), deck_contents(&copy));
}

#[tokio::test]
async fn copy_deck_copies_a_public_deck_by_handle_and_nothing_private() {
    let app = mcp_app().await;
    let (alice_session, alice) = deck_user(&app, "mcp-copy-alice@example.com").await;
    let (bob_session, bob) = deck_user(&app, "mcp-copy-bob@example.com").await;
    let public = build_deck(&app, &alice, "Shared").await;
    let private = build_deck(&app, &alice, "Secret").await;
    let handle = publish(&app, &alice_session, "alicecopy", public).await;
    let (_, source) = rest_deck(&app, &alice_session, public).await;

    let copied = structured(
        &call(
            &app,
            &bob,
            "copy_deck",
            json!({ "deck_id": public, "handle": format!(" {handle} ") }),
        )
        .await,
    );
    let copy_id = copied["deck"]["deck_id"].as_i64().expect("deck_id");
    assert_eq!(copied["deck"]["name"], "Shared (copy)");
    assert_eq!(copied["deck"]["folder_id"], Value::Null);
    assert_eq!(copied["deck"]["is_public"], false);
    assert_eq!(
        copied["copied_from"],
        json!({
            "deck_id": public,
            "name": "Shared",
            "handle": handle,
            "url": format!("https://sitemap.test/u/{handle}/decks/{public}"),
        })
    );
    // Bob owns the copy; it holds what Alice's deck holds.
    let (status, copy) = rest_deck(&app, &bob_session, copy_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deck_contents(&copy), deck_contents(&source));

    // A private deck, an unknown handle, a deck under the wrong handle and someone else's
    // deck without a handle are all the one "deck not found"; nothing is written.
    let before = deck_count(&app).await;
    for arguments in [
        json!({ "deck_id": private, "handle": handle }),
        json!({ "deck_id": public, "handle": "nobody-9999" }),
        json!({ "deck_id": public, "handle": "not a handle" }),
        json!({ "deck_id": 999_999, "handle": handle }),
        json!({ "deck_id": public }),
        json!({ "deck_id": private }),
    ] {
        let message = tool_error(&call(&app, &bob, "copy_deck", arguments.clone()).await);
        assert_eq!(message, "deck not found", "{arguments}");
    }
    assert_eq!(deck_count(&app).await, before);
}

#[tokio::test]
async fn copy_deck_refuses_bad_arguments_and_read_only_credentials_writing_nothing() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-copy-bad@example.com").await;
    let deck_id = build_deck(&app, &key, "Source").await;
    let before = deck_count(&app).await;

    for (arguments, expected) in [
        (json!({ "deck_id": 0 }), "positive integer"),
        (
            json!({ "deck_id": deck_id, "name": "   " }),
            "name must not be blank",
        ),
        (
            json!({ "deck_id": deck_id, "name": "n".repeat(201) }),
            "at most 200",
        ),
        (
            json!({ "deck_id": deck_id, "handle": "h".repeat(26) }),
            "handle must be at most 25 characters",
        ),
        (
            json!({ "deck_id": deck_id, "game": "pokemon" }),
            "unknown game",
        ),
    ] {
        let message = tool_error(&call(&app, &key, "copy_deck", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
    assert_eq!(deck_count(&app).await, before);

    let (_, read_key) = user_with_key(&app, "mcp-copy-ro@example.com", "read").await;
    let read_only = {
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
        body["key"].as_str().expect("key").to_string()
    };
    for credential in [&read_only, &read_key] {
        let message =
            tool_error(&call(&app, credential, "copy_deck", json!({ "deck_id": deck_id })).await);
        assert!(message.contains("read-only"), "{message}");
        assert!(message.contains("nothing was changed"), "{message}");
    }
    assert_eq!(deck_count(&app).await, before);
}

// ---------- compare_decks ----------

#[tokio::test]
async fn compare_decks_answers_the_rest_diff() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-diff@example.com").await;
    let base = build_deck(&app, &key, "v1").await;
    let other = structured(
        &call(
            &app,
            &key,
            "copy_deck",
            json!({ "deck_id": base, "name": "v2" }),
        )
        .await,
    )["deck"]["deck_id"]
        .as_i64()
        .unwrap();
    // v2: one more Sentinel, a new card, and the sideboard card gone.
    add_items(
        &app,
        &key,
        other,
        json!([
            { "card_id": WHITE_SENTINEL },
            { "card_id": OTHER_CARD, "quantity": 2 }
        ]),
    )
    .await;
    structured(
        &call(
            &app,
            &key,
            "remove_deck_cards",
            json!({
                "deck_id": other,
                "items": [{ "card_id": SIDE_CARD, "section": "Sideboard" }]
            }),
        )
        .await,
    );

    let diff = structured(
        &call(
            &app,
            &key,
            "compare_decks",
            json!({ "deck_id": base, "other_deck_id": other }),
        )
        .await,
    );
    let (status, rest) = rest_get(
        &app,
        &session,
        &format!("/api/decks/mtg/{base}/diff/{other}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(diff["summary"], rest["summary"]);
    assert_eq!(diff["base"]["deck_id"], base);
    assert_eq!(diff["base"]["total_cards"], rest["base"]["total_cards"]);
    assert_eq!(diff["other"]["name"], "v2");
    assert_eq!(
        diff["other"]["url"],
        format!("https://sitemap.test/decks/mtg/{other}")
    );
    let lines = |cards: &Value, key: &str| -> Vec<(String, String, i64)> {
        cards
            .as_array()
            .expect("entries")
            .iter()
            .map(|entry| {
                (
                    entry["name"].as_str().unwrap().to_string(),
                    entry["change"].as_str().unwrap().to_string(),
                    entry[key].as_i64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(
        lines(&diff["cards"], "delta"),
        lines(&rest["cards"], "delta")
    );
    assert_eq!(diff["cards_total"], rest["cards"].as_array().unwrap().len());
    assert_eq!(diff["truncated"], false);
    let changes: Vec<&str> = diff["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["change"].as_str().unwrap())
        .collect();
    assert_eq!(changes, ["added", "removed", "changed"]);
    assert_eq!(diff["cards"][0]["card_id"], OTHER_CARD);
    let section_names: Vec<&Value> = diff["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["name"])
        .collect();
    let rest_names: Vec<&Value> = rest["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["name"])
        .collect();
    assert_eq!(section_names, rest_names);
    for (ours, theirs) in diff["sections"]
        .as_array()
        .unwrap()
        .iter()
        .zip(rest["sections"].as_array().unwrap())
    {
        assert_eq!(
            lines(&ours["entries"], "delta"),
            lines(&theirs["entries"], "delta")
        );
        assert_eq!(
            ours["entries_total"],
            theirs["entries"].as_array().unwrap().len()
        );
        assert_eq!(ours["in_base"], true);
        assert_eq!(ours["in_other"], true);
    }

    // A deck against itself has no differences.
    let same = structured(
        &call(
            &app,
            &key,
            "compare_decks",
            json!({ "deck_id": base, "other_deck_id": base }),
        )
        .await,
    );
    assert_eq!(same["cards"], json!([]));
    assert_eq!(same["sections"], json!([]));

    // Someone else's deck on either side is "deck not found".
    let (_, stranger) = deck_user(&app, "mcp-diff-stranger@example.com").await;
    let theirs = build_deck(&app, &stranger, "Theirs").await;
    for arguments in [
        json!({ "deck_id": base, "other_deck_id": theirs }),
        json!({ "deck_id": theirs, "other_deck_id": base }),
        json!({ "deck_id": base, "other_deck_id": 999_999 }),
    ] {
        let message = tool_error(&call(&app, &key, "compare_decks", arguments.clone()).await);
        assert_eq!(message, "deck not found", "{arguments}");
    }
    let message = tool_error(
        &call(
            &app,
            &key,
            "compare_decks",
            json!({ "deck_id": base, "other_deck_id": 0 }),
        )
        .await,
    );
    assert!(message.contains("other_deck_id"), "{message}");
}

// ---------- get_needed_cards ----------

/// `(card id, needed)` per entry of a needed list (REST `data` or the tool's `cards`).
fn needed_rows(rows: &Value, card: &str) -> Vec<(String, i64)> {
    rows.as_array()
        .expect("rows")
        .iter()
        .map(|row| {
            (
                row[card]["id"].as_str().expect("id").to_string(),
                row["needed"].as_i64().expect("needed"),
            )
        })
        .collect()
}

#[tokio::test]
async fn get_needed_cards_answers_the_rest_list_paged() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-needed@example.com").await;
    build_deck(&app, &key, "Needs").await;
    let second = new_deck(&app, &key, json!({ "name": "Also needs" })).await;
    add_items(
        &app,
        &key,
        second,
        json!([{ "card_id": WHITE_SENTINEL }, { "card_id": OTHER_CARD }]),
    )
    .await;
    // The collection covers one Sentinel.
    structured(
        &call(
            &app,
            &key,
            "add_cards",
            json!({ "items": [{ "card_id": WHITE_SENTINEL }] }),
        )
        .await,
    );

    let all = structured(&call(&app, &key, "get_needed_cards", json!({})).await);
    let (status, rest) = rest_get(&app, &session, "/api/decks/mtg/needed").await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(all["totals"], rest["totals"]);
    assert_eq!(
        needed_rows(&all["cards"], "card"),
        needed_rows(&rest["data"], "card")
    );
    assert_eq!(all["total"], rest["data"].as_array().unwrap().len());
    assert_eq!(all["has_more"], false);
    assert_eq!(all["deck"], Value::Null);
    assert_eq!(all["mode"], "card");
    // The maybeboard card is never needed.
    assert!(
        needed_rows(&all["cards"], "card")
            .iter()
            .all(|(id, _)| id != MAYBE_CARD)
    );
    // Sentinel: 3 wanted across both decks, 1 owned.
    let sentinel = all["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["card"]["id"] == WHITE_SENTINEL)
        .expect("the Sentinel is needed");
    assert_eq!(
        (
            &sentinel["needed"],
            &sentinel["required"],
            &sentinel["owned"]
        ),
        (&json!(2), &json!(3), &json!(1))
    );
    assert_eq!(sentinel["deck_count"], 2);

    // Paged one card at a time, the pages are the list.
    let total = all["total"].as_u64().unwrap();
    let mut paged = Vec::new();
    for page in 1..=total {
        let one = structured(
            &call(
                &app,
                &key,
                "get_needed_cards",
                json!({ "limit": 1, "page": page }),
            )
            .await,
        );
        assert_eq!(one["has_more"], page < total, "{one:?}");
        assert_eq!(one["totals"], all["totals"]);
        paged.extend(needed_rows(&one["cards"], "card"));
    }
    assert_eq!(paged, needed_rows(&all["cards"], "card"));

    // Scoped to a deck, and in printing mode: the REST answer.
    for (arguments, uri) in [
        (
            json!({ "deck_id": second }),
            format!("/api/decks/mtg/needed?deck_id={second}"),
        ),
        (
            json!({ "mode": "printing" }),
            "/api/decks/mtg/needed?mode=printing".to_string(),
        ),
    ] {
        let ours = structured(&call(&app, &key, "get_needed_cards", arguments).await);
        let (_, theirs) = rest_get(&app, &session, &uri).await;
        assert_eq!(ours["totals"], theirs["totals"], "{uri}");
        assert_eq!(
            needed_rows(&ours["cards"], "card"),
            needed_rows(&theirs["data"], "card"),
            "{uri}"
        );
    }
    let scoped =
        structured(&call(&app, &key, "get_needed_cards", json!({ "deck_id": second })).await);
    assert_eq!(scoped["deck"]["deck_id"], second);
    assert_eq!(scoped["deck"]["name"], "Also needs");

    // Someone else's deck is "deck not found"; the caps are refused.
    let (_, stranger) = deck_user(&app, "mcp-needed-stranger@example.com").await;
    let theirs = build_deck(&app, &stranger, "Theirs").await;
    let message =
        tool_error(&call(&app, &key, "get_needed_cards", json!({ "deck_id": theirs })).await);
    assert_eq!(message, "deck not found");
    for arguments in [
        json!({ "limit": 0 }),
        json!({ "limit": 101 }),
        json!({ "page": 0 }),
        json!({ "page": 10_001 }),
        json!({ "deck_id": 0 }),
    ] {
        tool_error(&call(&app, &key, "get_needed_cards", arguments).await);
    }
    // The stranger's list is their own.
    let stranger_list = structured(&call(&app, &stranger, "get_needed_cards", json!({})).await);
    assert!(
        needed_rows(&stranger_list["cards"], "card")
            .iter()
            .all(|(id, _)| id != OTHER_CARD)
    );
}

// ---------- get_buy_list ----------

/// `(card id, quantity, foil, tcgplayer id)` per buy-list row.
fn buy_rows(rows: &Value) -> Vec<(String, i64, i64, Value)> {
    rows.as_array()
        .expect("rows")
        .iter()
        .map(|row| {
            (
                row["card_id"].as_str().expect("card_id").to_string(),
                row["quantity"].as_i64().expect("quantity"),
                row["foil_quantity"].as_i64().expect("foil"),
                row["tcgplayer_id"].clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn get_buy_list_answers_both_rest_buy_lists_with_a_mass_entry_link() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-buy@example.com").await;
    build_deck(&app, &key, "Buy").await;
    structured(
        &call(
            &app,
            &key,
            "add_cards",
            json!({
                "list": "wishlist",
                "items": [
                    { "card_id": OTHER_CARD, "quantity": 2 },
                    { "card_id": BLUE_DRAKE, "foil": true }
                ]
            }),
        )
        .await,
    );

    // The decks' shortfall.
    let decks = structured(&call(&app, &key, "get_buy_list", json!({ "source": "decks" })).await);
    let (status, rest) = rest_get(&app, &session, "/api/decks/mtg/needed/buy-list").await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(buy_rows(&decks["cards"]), buy_rows(&rest["cards"]));
    assert_eq!(decks["total_cards"], rest["total_cards"]);
    assert_eq!(decks["truncated"], false);
    assert_eq!(decks["products"], json!([]));
    assert!(!decks["cards"].as_array().unwrap().is_empty());
    let link = &decks["tcgplayer_mass_entry"];
    let url = link["url"].as_str().expect("url");
    assert!(
        url.starts_with("https://www.tcgplayer.com/massentry?c="),
        "{url}"
    );
    assert!(url.ends_with("&productline=Magic"), "{url}");
    let first = &decks["cards"][0];
    assert!(
        url.contains(&format!("{}-{}", first["quantity"], first["tcgplayer_id"])),
        "{url}"
    );
    assert_eq!(link["rows_sent"], decks["cards"].as_array().unwrap().len());
    assert_eq!(link["rows_left_off"], 0);

    // The wish list, whole and filtered by set.
    let wish = structured(&call(&app, &key, "get_buy_list", json!({ "source": "wishlist" })).await);
    let (status, rest) = rest_get(&app, &session, "/api/wishlist/mtg/buy-list").await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(buy_rows(&wish["cards"]), buy_rows(&rest["cards"]));
    assert_eq!(wish["cards"].as_array().unwrap().len(), 2);
    assert_eq!(wish["total_products"], rest["total_products"]);
    let set = structured(
        &call(
            &app,
            &key,
            "get_buy_list",
            json!({ "source": "wishlist", "set": "DMB", "filter": "t:creature" }),
        )
        .await,
    );
    let (_, rest) = rest_get(
        &app,
        &session,
        "/api/wishlist/mtg/buy-list?set=dmb&q=t:creature",
    )
    .await;
    assert_eq!(buy_rows(&set["cards"]), buy_rows(&rest["cards"]));

    // Paged one row at a time.
    let page_two = structured(
        &call(
            &app,
            &key,
            "get_buy_list",
            json!({ "source": "wishlist", "limit": 1, "page": 2 }),
        )
        .await,
    );
    assert_eq!(
        buy_rows(&page_two["cards"]),
        buy_rows(&wish["cards"])[1..].to_vec()
    );
    assert_eq!(page_two["has_more"], false);
    assert_eq!(page_two["listed_cards"], 2);
    // The link still carries the whole list.
    assert_eq!(
        page_two["tcgplayer_mass_entry"],
        wish["tcgplayer_mass_entry"]
    );

    // An empty list has no link.
    let (_, empty) = deck_user(&app, "mcp-buy-empty@example.com").await;
    let nothing =
        structured(&call(&app, &empty, "get_buy_list", json!({ "source": "decks" })).await);
    assert_eq!(nothing["cards"], json!([]));
    assert_eq!(nothing["tcgplayer_mass_entry"], Value::Null);

    // Arguments that don't fit the source, a bad filter, a foreign deck.
    let (_, stranger) = deck_user(&app, "mcp-buy-stranger@example.com").await;
    let theirs = build_deck(&app, &stranger, "Theirs").await;
    for (arguments, expected) in [
        (
            json!({ "source": "wishlist", "deck_id": 1 }),
            "for source \"decks\"",
        ),
        (
            json!({ "source": "decks", "set": "dmb" }),
            "for source \"wishlist\"",
        ),
        (json!({ "source": "decks", "limit": 201 }), "limit"),
        (
            json!({ "source": "decks", "deck_id": theirs }),
            "deck not found",
        ),
    ] {
        let message = tool_error(&call(&app, &key, "get_buy_list", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
}

#[tokio::test]
async fn get_buy_list_spends_the_rest_analytics_budget() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-buy-rate@example.com").await;

    // Malformed calls fail their argument checks before the charge.
    for _ in 0..35 {
        let message = tool_error(
            &call(
                &app,
                &key,
                "get_buy_list",
                json!({ "source": "decks", "filter": "x" }),
            )
            .await,
        );
        assert!(!message.contains("rate limited"), "{message}");
    }
    // The Analytics class: a burst of 30 (a refilled cell may let one or two more through).
    let mut passed = 0;
    let refusal = loop {
        let result = call(&app, &key, "get_buy_list", json!({ "source": "wishlist" })).await;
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
    // The REST buy list shares the bucket; a General-class tool still answers.
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/wishlist/mtg/buy-list", &session),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    structured(&call(&app, &key, "get_needed_cards", json!({})).await);
}

// ---------- find_decks_with_card ----------

#[tokio::test]
async fn find_decks_with_card_answers_the_rest_containing_read() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-containing@example.com").await;
    let runs = build_deck(&app, &key, "Runs it").await;
    let considers = new_deck(&app, &key, json!({ "name": "Considers it" })).await;
    add_items(
        &app,
        &key,
        considers,
        json!([{ "card_id": WHITE_SENTINEL, "section": "Maybeboard" }]),
    )
    .await;
    new_deck(&app, &key, json!({ "name": "Lacks it" })).await;
    // Another user's deck holding it is never listed.
    let (_, stranger) = deck_user(&app, "mcp-containing-stranger@example.com").await;
    build_deck(&app, &stranger, "Theirs").await;

    let found = structured(
        &call(
            &app,
            &key,
            "find_decks_with_card",
            json!({ "card_id": WHITE_SENTINEL }),
        )
        .await,
    );
    let (status, rest) = rest_get(
        &app,
        &session,
        &format!("/api/decks/mtg/containing/{WHITE_SENTINEL}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(found["card"]["id"], WHITE_SENTINEL);
    assert_eq!(found["total"], 2);
    assert_eq!(found["truncated"], false);
    let ours: Vec<(Value, Value, Value)> = found["decks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["deck"]["deck_id"].clone(),
                d["quantity"].clone(),
                d["maybeboard_quantity"].clone(),
            )
        })
        .collect();
    let theirs: Vec<(Value, Value, Value)> = rest["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["deck"]["id"].clone(),
                d["quantity"].clone(),
                d["maybeboard_quantity"].clone(),
            )
        })
        .collect();
    assert_eq!(ours, theirs);
    let by_deck: BTreeMap<i64, (i64, i64)> = ours
        .iter()
        .map(|(id, q, m)| {
            (
                id.as_i64().unwrap(),
                (q.as_i64().unwrap(), m.as_i64().unwrap()),
            )
        })
        .collect();
    assert_eq!(by_deck[&runs], (2, 0));
    assert_eq!(by_deck[&considers], (0, 1));
    let printing = &found["decks"].as_array().unwrap()[0]["printings"][0];
    assert_eq!(printing["card_id"], WHITE_SENTINEL);

    // A card no deck holds is an empty list; an unknown card is its "not found".
    let none = structured(
        &call(
            &app,
            &key,
            "find_decks_with_card",
            json!({ "card_id": OTHER_CARD }),
        )
        .await,
    );
    assert_eq!(
        (none["decks"].clone(), none["total"].clone()),
        (json!([]), json!(0))
    );
    for (arguments, expected) in [
        (json!({ "card_id": "no-such-card" }), "not found"),
        (json!({ "card_id": "  " }), "must not be empty"),
        (json!({ "card_id": "x".repeat(201) }), "at most 200"),
    ] {
        let message =
            tool_error(&call(&app, &key, "find_decks_with_card", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
}

// ---------- read-only ----------

#[tokio::test]
async fn read_only_credentials_read_every_deck_tool() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-deck-tools-ro@example.com").await;
    let deck_id = build_deck(&app, &key, "Readable").await;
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
    for (tool, arguments) in [
        (
            "compare_decks",
            json!({ "deck_id": deck_id, "other_deck_id": deck_id }),
        ),
        ("get_needed_cards", json!({ "deck_id": deck_id })),
        ("get_buy_list", json!({ "source": "decks" })),
        ("find_decks_with_card", json!({ "card_id": WHITE_SENTINEL })),
    ] {
        structured(&call(&app, &read_key, tool, arguments).await);
    }
}
