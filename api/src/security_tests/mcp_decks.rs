//! The MCP server's deck tools — `list_decks`, `get_deck`, `create_deck`, `update_deck`,
//! `delete_deck` — driven through the real router over the seeded dummy catalog: the deck
//! cores they share with REST (a deck made over MCP is the deck `GET /api/decks/...` reads),
//! the precon copy, legality, isolation between users and the input caps. The card tools
//! (`add_deck_cards` / `remove_deck_cards` / `move_deck_cards`) are in `mcp_deck_cards`.

use chrono::{Duration, Utc};
use sea_orm::{ActiveValue::Set, EntityTrait, PaginatorTrait};

use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};
use crate::entities::deck;
use crate::entities::prelude::{Deck, DeckCard};

pub(super) const COMMANDER_SLUG: &str = "dummy-universe-commander-dmu";

/// A signed-up user with a `read_write` key: `(session, key)`.
pub(super) async fn deck_user(app: &TestApp, email: &str) -> (String, String) {
    user_with_key(app, email, "read_write").await
}

/// Create a deck over MCP and return its id.
pub(super) async fn new_deck(app: &TestApp, key: &str, arguments: Value) -> i64 {
    let created = structured(&call(app, key, "create_deck", arguments).await);
    created["deck"]["deck_id"].as_i64().expect("deck_id")
}

/// The deck as REST reads it: `(status, body)`.
pub(super) async fn rest_deck(app: &TestApp, session: &str, deck_id: i64) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), session),
    )
    .await;
    (status, body)
}

/// A section summary by name, from a `sections` array.
pub(super) fn section<'a>(sections: &'a Value, name: &str) -> &'a Value {
    sections
        .as_array()
        .expect("sections")
        .iter()
        .find(|s| s["name"] == name)
        .unwrap_or_else(|| panic!("no section {name}: {sections:?}"))
}

#[tokio::test]
async fn create_deck_seeds_the_default_sections_and_rest_reads_the_same_deck() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-create@example.com").await;

    let created = structured(
        &call(
            &app,
            &key,
            "create_deck",
            json!({ "name": "  Brew  ", "format": "Modern", "description": "A test." }),
        )
        .await,
    );
    let deck = &created["deck"];
    let deck_id = deck["deck_id"].as_i64().unwrap();
    assert_eq!(deck["name"], "Brew");
    assert_eq!(deck["format"], "Modern");
    assert_eq!(deck["card_count"], 0);
    assert_eq!(
        deck["url"],
        format!("https://sitemap.test/decks/mtg/{deck_id}")
    );
    assert!(created.get("items").is_none(), "{created:?}");
    let sections = &created["sections"];
    assert_eq!(sections[0]["name"], "Commander");
    assert_eq!(section(sections, "Maybeboard")["is_maybeboard"], true);
    assert_eq!(section(sections, "Creatures")["card_count"], 0);

    let (status, rest) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest["name"], "Brew");
    assert_eq!(rest["description"], "A test.");
    assert_eq!(
        rest["sections"].as_array().unwrap().len(),
        sections.as_array().unwrap().len()
    );

    // With cards: validated first, applied through the add path once the deck exists.
    let created = structured(
        &call(
            &app,
            &key,
            "create_deck",
            json!({
                "name": "With cards",
                "cards": [
                    { "card_id": "dummy-dmb-0002", "quantity": 2 },
                    { "card_id": "dummy-nope" }
                ]
            }),
        )
        .await,
    );
    let items = &created["items"];
    assert_eq!(items[0]["section"], "Instants");
    assert_eq!(items[0]["quantity"], 2);
    assert!(
        items[1]["error"]
            .as_str()
            .unwrap()
            .contains("unknown card_id")
    );
    assert_eq!(section(&created["sections"], "Instants")["card_count"], 2);
    assert_eq!(created["deck"]["card_count"], 2);
}

#[tokio::test]
async fn create_deck_from_a_precon_is_the_precon_copy() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-precon-copy@example.com").await;

    let created = structured(
        &call(
            &app,
            &key,
            "create_deck",
            json!({ "from_precon": COMMANDER_SLUG, "name": "My Universe" }),
        )
        .await,
    );
    let deck = &created["deck"];
    assert_eq!(deck["name"], "My Universe");
    assert_eq!(deck["format"], "commander");
    assert_eq!(deck["commanders"].as_array().unwrap().len(), 1);
    // The commander alone in the command zone; 11 singles + 21 basics in the deck.
    assert_eq!(created["sections"][0]["name"], "Commander");
    assert_eq!(created["sections"][0]["card_count"], 1);
    assert_eq!(deck["card_count"], 33);

    let deck_id = deck["deck_id"].as_i64().unwrap();
    let (status, rest) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest["name"], "My Universe");
    assert_eq!(rest["summary"]["total_cards"], 33);

    // The copy takes the precon's format and description: passing either is refused whole.
    let before = Deck::find().count(&app.state.db).await.unwrap();
    for extra in [
        json!({ "format": "Modern" }),
        json!({ "description": "mine" }),
    ] {
        let mut arguments = json!({ "from_precon": COMMANDER_SLUG });
        arguments
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let message = tool_error(&call(&app, &key, "create_deck", arguments).await);
        assert!(message.contains("update_deck"), "{message}");
    }
    // No name and no precon; an unknown precon.
    let message = tool_error(&call(&app, &key, "create_deck", json!({})).await);
    assert!(message.contains("name is required"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "create_deck",
            json!({ "from_precon": "dummy-nope" }),
        )
        .await,
    );
    assert!(message.contains("not found"), "{message}");
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), before);
}

#[tokio::test]
async fn list_and_get_deck_read_sections_cards_and_legality() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-read-deck@example.com").await;

    let plain = new_deck(&app, &key, json!({ "name": "Formatless" })).await;
    let copied = new_deck(&app, &key, json!({ "from_precon": COMMANDER_SLUG })).await;

    let listed = structured(&call(&app, &key, "list_decks", json!({})).await);
    assert_eq!(listed["has_more"], false);
    assert_eq!(listed["page"], 1);
    assert!(listed.get("truncated").is_none(), "{listed:?}");
    let ids: Vec<i64> = listed["decks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["deck_id"].as_i64().unwrap())
        .collect();
    // Most recently updated first.
    assert_eq!(ids, [copied, plain]);
    assert_eq!(listed["decks"][0]["card_count"], 33);
    assert!(listed["decks"][0]["value_usd"].is_string());

    let deck = structured(&call(&app, &key, "get_deck", json!({ "deck_id": copied })).await);
    assert_eq!(deck["deck"]["deck_id"], copied);
    assert_eq!(deck["deck"]["card_count"], 33);
    assert_eq!(deck["truncated"], false);
    assert_eq!(deck["maybeboard"]["card_count"], 0);
    let cards = deck["cards"].as_array().expect("cards");
    let commander = cards
        .iter()
        .find(|c| c["section"] == "Commander")
        .expect("the commander row");
    assert_eq!(commander["id"], "dummy-dmu-0001");
    assert_eq!(commander["foil_quantity"], 1);
    // The basics fold into one row: both finishes.
    let basics = cards
        .iter()
        .find(|c| c["id"] == "dummy-dmb-0001")
        .expect("basics");
    assert_eq!(
        (
            basics["quantity"].as_i64(),
            basics["foil_quantity"].as_i64()
        ),
        (Some(20), Some(1))
    );
    // A Commander deck is judged in its format.
    let legality = &deck["legality"];
    assert_eq!(legality["format"], "Commander");
    assert!(legality["legal"].is_boolean());
    assert!(legality["violations"].is_array());
    assert!(legality.get("card_statuses").is_none(), "{legality:?}");

    // Only one section's cards, named case-insensitively.
    let creatures = structured(
        &call(
            &app,
            &key,
            "get_deck",
            json!({ "deck_id": copied, "section": "creatures" }),
        )
        .await,
    );
    let rows = creatures["cards"].as_array().unwrap();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|c| c["section"] == "Creatures"), "{rows:?}");
    // Every section is still listed.
    assert_eq!(creatures["sections"], deck["sections"]);

    let message = tool_error(
        &call(
            &app,
            &key,
            "get_deck",
            json!({ "deck_id": copied, "section": "Nope" }),
        )
        .await,
    );
    assert!(
        message.contains("Commander") && message.contains("Creatures"),
        "{message}"
    );

    // No format: no legality verdict.
    let plain_deck = structured(&call(&app, &key, "get_deck", json!({ "deck_id": plain })).await);
    assert!(plain_deck["legality"].is_null());
    assert_eq!(plain_deck["cards"], json!([]));
}

#[tokio::test]
async fn update_deck_changes_only_what_it_is_given() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-update@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({ "name": "Old", "format": "Modern", "description": "Keep me." }),
    )
    .await;

    let updated = structured(
        &call(
            &app,
            &key,
            "update_deck",
            json!({ "deck_id": deck_id, "name": "New" }),
        )
        .await,
    );
    assert_eq!(updated["name"], "New");
    assert_eq!(updated["format"], "Modern");
    assert_eq!(updated["description"], "Keep me.");

    let cleared = structured(
        &call(
            &app,
            &key,
            "update_deck",
            json!({ "deck_id": deck_id, "format": "" }),
        )
        .await,
    );
    assert!(cleared["format"].is_null());
    assert_eq!(cleared["name"], "New");
    let (_, rest) = rest_deck(&app, &session, deck_id).await;
    assert!(rest["format"].is_null());
    assert_eq!(rest["description"], "Keep me.");

    let message = tool_error(&call(&app, &key, "update_deck", json!({ "deck_id": deck_id })).await);
    assert!(message.contains("at least one"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "update_deck",
            json!({ "deck_id": deck_id, "name": "   " }),
        )
        .await,
    );
    assert!(message.contains("blank"), "{message}");
    let (_, rest) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(rest["name"], "New");
}

#[tokio::test]
async fn delete_deck_removes_it_everywhere() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-delete@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({ "name": "Doomed", "cards": [{ "card_id": "dummy-dmb-0001", "quantity": 3 }] }),
    )
    .await;

    let deleted = structured(&call(&app, &key, "delete_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(deleted["deleted"]["deck_id"], deck_id);
    assert_eq!(deleted["deleted"]["name"], "Doomed");
    assert_eq!(deleted["deleted"]["card_count"], 3);

    let listed = structured(&call(&app, &key, "list_decks", json!({})).await);
    assert_eq!(listed["decks"], json!([]));
    let (status, _) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A second delete is the same "deck not found" as any unknown deck.
    let message = tool_error(&call(&app, &key, "delete_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(message, "deck not found");
}

#[tokio::test]
async fn another_users_deck_is_not_found_and_untouched() {
    let app = mcp_app().await;
    let (session_a, key_a) = deck_user(&app, "mcp-deck-a@example.com").await;
    let (_, key_b) = deck_user(&app, "mcp-deck-b@example.com").await;
    let deck_id = new_deck(
        &app,
        &key_a,
        json!({ "name": "Mine", "cards": [{ "card_id": "dummy-dmb-0001", "quantity": 2 }] }),
    )
    .await;
    let (_, before) = rest_deck(&app, &session_a, deck_id).await;

    for (tool, arguments) in [
        ("get_deck", json!({ "deck_id": deck_id })),
        (
            "update_deck",
            json!({ "deck_id": deck_id, "name": "Stolen" }),
        ),
        ("delete_deck", json!({ "deck_id": deck_id })),
        (
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": "dummy-dmb-0002" }] }),
        ),
        (
            "remove_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": "dummy-dmb-0001" }] }),
        ),
        (
            "move_deck_cards",
            json!({
                "deck_id": deck_id,
                "items": [{ "card_id": "dummy-dmb-0001", "to_section": "Sideboard" }]
            }),
        ),
    ] {
        let message = tool_error(&call(&app, &key_b, tool, arguments).await);
        assert_eq!(message, "deck not found", "{tool}");
    }
    // An id that exists nowhere reads exactly the same.
    let message = tool_error(&call(&app, &key_b, "get_deck", json!({ "deck_id": 999_999 })).await);
    assert_eq!(message, "deck not found");
    let listed = structured(&call(&app, &key_b, "list_decks", json!({})).await);
    assert_eq!(listed["decks"], json!([]));

    let (status, after) = rest_deck(&app, &session_a, deck_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after["name"], "Mine");
    assert_eq!(after["cards"], before["cards"]);
    assert_eq!(after["sections"], before["sections"]);
}

#[tokio::test]
async fn deck_input_caps_are_enforced_and_nothing_is_written() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-deck-caps@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Capped" })).await;
    let decks_before = Deck::find().count(&app.state.db).await.unwrap();

    let many: Vec<Value> = (0..101)
        .map(|_| json!({ "card_id": "dummy-dmb-0001" }))
        .collect();
    let long_id = "x".repeat(201);
    let long_section = "s".repeat(101);
    let refused = [
        (
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": many.clone() }),
        ),
        ("add_deck_cards", json!({ "deck_id": deck_id, "items": [] })),
        (
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": "dummy-dmb-0001", "quantity": 0 }] }),
        ),
        (
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": "dummy-dmb-0001", "quantity": 101 }] }),
        ),
        (
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": long_id }] }),
        ),
        (
            "add_deck_cards",
            json!({
                "deck_id": deck_id,
                "items": [{ "card_id": "dummy-dmb-0001", "section": long_section }]
            }),
        ),
        // One bad item refuses the good ones beside it.
        (
            "add_deck_cards",
            json!({
                "deck_id": deck_id,
                "items": [
                    { "card_id": "dummy-dmb-0001" },
                    { "card_id": "dummy-dmb-0002", "quantity": 101 }
                ]
            }),
        ),
        (
            "remove_deck_cards",
            json!({ "deck_id": deck_id, "items": many.clone() }),
        ),
        (
            "move_deck_cards",
            json!({
                "deck_id": deck_id,
                "items": [{ "card_id": "dummy-dmb-0001", "to_section": long_section }]
            }),
        ),
        ("get_deck", json!({ "deck_id": 0 })),
        ("create_deck", json!({ "name": "n".repeat(201) })),
        (
            "create_deck",
            json!({ "name": "ok", "format": "f".repeat(51) }),
        ),
        (
            "create_deck",
            json!({ "name": "ok", "description": "d".repeat(4001) }),
        ),
        ("create_deck", json!({ "name": "ok", "cards": many })),
        (
            "update_deck",
            json!({ "deck_id": deck_id, "name": "n".repeat(201) }),
        ),
    ];
    for (tool, arguments) in refused {
        let result = call(&app, &key, tool, arguments).await;
        tool_error(&result);
    }

    assert_eq!(
        Deck::find().count(&app.state.db).await.unwrap(),
        decks_before
    );
    assert_eq!(DeckCard::find().count(&app.state.db).await.unwrap(), 0);
    let (_, rest) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(rest["name"], "Capped");
    // No section was created either (the defaults only).
    let listed = structured(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(listed["sections"].as_array().unwrap().len(), 19);
}

#[tokio::test]
async fn deck_descriptions_are_whole_except_in_the_listings() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-deck-description@example.com").await;
    let description = format!("{} the end.", "Long notes. ".repeat(30));
    assert!(description.chars().count() > 300);

    // The create echo shows what was stored, whole.
    let created = structured(
        &call(
            &app,
            &key,
            "create_deck",
            json!({ "name": "Wordy", "description": description }),
        )
        .await,
    );
    assert_eq!(created["deck"]["description"], description);
    let deck_id = created["deck"]["deck_id"].as_i64().unwrap();

    // get_deck returns it whole, so an edit can start from the real text.
    let read = structured(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(read["deck"]["description"], description);
    let edited = format!("{description} One more line.");
    let updated = structured(
        &call(
            &app,
            &key,
            "update_deck",
            json!({ "deck_id": deck_id, "description": edited }),
        )
        .await,
    );
    assert_eq!(updated["description"], edited);

    // Only the listings cut it — list_decks and find_decks_with_card, one rule.
    let listed = structured(&call(&app, &key, "list_decks", json!({})).await);
    let cut = listed["decks"][0]["description"].as_str().unwrap();
    assert_eq!(cut.chars().count(), 200, "{cut}");
    assert!(cut.ends_with('…'), "{cut}");
    structured(
        &call(
            &app,
            &key,
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": super::mcp::WHITE_SENTINEL }] }),
        )
        .await,
    );
    let found = structured(
        &call(
            &app,
            &key,
            "find_decks_with_card",
            json!({ "card_id": super::mcp::WHITE_SENTINEL }),
        )
        .await,
    );
    assert_eq!(found["decks"][0]["deck"]["deck_id"], deck_id);
    assert_eq!(found["decks"][0]["deck"]["description"], cut);
}

#[tokio::test]
async fn list_decks_pages_and_its_query_reaches_decks_past_the_first_page() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-deck-query@example.com").await;
    let dragons = new_deck(&app, &key, json!({ "name": "Dragon Tribal" })).await;
    let user_id = Deck::find_by_id(i32::try_from(dragons).unwrap())
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("the deck")
        .user_id;
    // 101 decks updated after it push it out of the newest 100.
    let later = Utc::now() + Duration::hours(1);
    let fillers = (0..101).map(|i| deck::ActiveModel {
        user_id: Set(user_id),
        game: Set("mtg".to_string()),
        folder_id: Set(None),
        name: Set(format!("Filler {i}")),
        description: Set(None),
        format: Set(None),
        is_public: Set(false),
        created_at: Set(later),
        updated_at: Set(later + Duration::seconds(i)),
        ..Default::default()
    });
    Deck::insert_many(fillers)
        .exec(&app.state.db)
        .await
        .unwrap();

    let ids = |listed: &Value| -> Vec<i64> {
        listed["decks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["deck_id"].as_i64().unwrap())
            .collect()
    };
    let all = structured(&call(&app, &key, "list_decks", json!({})).await);
    assert_eq!(all["has_more"], true);
    assert_eq!(all["total"], 102);
    assert_eq!(ids(&all).len(), 100);
    assert!(!ids(&all).contains(&dragons));
    // Page 2 reaches the rest — the oldest deck last — and is the end.
    let second = structured(&call(&app, &key, "list_decks", json!({ "page": 2 })).await);
    assert_eq!(
        (second["page"].clone(), second["has_more"].clone()),
        (json!(2), json!(false))
    );
    assert_eq!(second["total"], 102);
    assert_eq!(ids(&second).len(), 2);
    assert_eq!(ids(&second).last(), Some(&dragons));
    let mut walked = ids(&all);
    walked.extend(ids(&second));
    assert_eq!(
        walked
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        102
    );
    // A smaller `limit` pages the same order.
    let small =
        structured(&call(&app, &key, "list_decks", json!({ "limit": 10, "page": 3 })).await);
    assert_eq!(ids(&small), ids(&all)[20..30]);
    assert_eq!(small["has_more"], true);
    // Past the end: an empty page, still the exact total.
    let past = structured(&call(&app, &key, "list_decks", json!({ "page": 4 })).await);
    assert_eq!(past["decks"], json!([]));
    assert_eq!(past["total"], 102);
    for (arguments, phrase) in [
        (json!({ "limit": 0 }), "limit must be between 1 and 100"),
        (json!({ "limit": 101 }), "limit must be between 1 and 100"),
        (json!({ "page": 0 }), "page must be between 1 and 1000"),
    ] {
        let message = tool_error(&call(&app, &key, "list_decks", arguments.clone()).await);
        assert!(message.contains(phrase), "{arguments}: {message}");
    }

    // Every word, any order, any case — applied before the cap.
    let found = structured(
        &call(
            &app,
            &key,
            "list_decks",
            json!({ "query": " TRIBAL dragon " }),
        )
        .await,
    );
    assert_eq!(
        (found["total"].clone(), found["has_more"].clone()),
        (json!(1), json!(false))
    );
    assert_eq!(ids(&found), [dragons]);
    let fillers = structured(&call(&app, &key, "list_decks", json!({ "query": "filler" })).await);
    assert_eq!(
        (fillers["total"].clone(), fillers["has_more"].clone()),
        (json!(101), json!(true))
    );
    assert_eq!(ids(&fillers).len(), 100);
    let none = structured(
        &call(
            &app,
            &key,
            "list_decks",
            json!({ "query": "dragon filler" }),
        )
        .await,
    );
    assert_eq!(none["decks"], json!([]));
    assert_eq!(
        (none["total"].clone(), none["has_more"].clone()),
        (json!(0), json!(false))
    );
    // A blank query is no filter; an over-long one is refused.
    let blank = structured(&call(&app, &key, "list_decks", json!({ "query": "  " })).await);
    assert_eq!(blank["has_more"], true);
    let message = tool_error(
        &call(
            &app,
            &key,
            "list_decks",
            json!({ "query": "q".repeat(201) }),
        )
        .await,
    );
    assert!(message.contains("query"), "{message}");
}

#[tokio::test]
async fn an_out_of_range_deck_id_is_refused_before_any_lookup() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-deck-id-range@example.com").await;
    for deck_id in [
        json!(0),
        json!(-1),
        json!(2_147_483_648_i64),
        json!(i64::MAX),
    ] {
        for (tool, extra) in [
            ("get_deck", json!({})),
            ("update_deck", json!({ "name": "x" })),
            ("delete_deck", json!({})),
            (
                "move_deck_cards",
                json!({ "items": [{ "card_id": "dummy-dmb-0001", "to_section": "Lands" }] }),
            ),
        ] {
            let mut arguments = extra;
            arguments["deck_id"] = deck_id.clone();
            let message = tool_error(&call(&app, &key, tool, arguments).await);
            assert_eq!(
                message, "deck_id must be a positive integer",
                "{tool} {deck_id}"
            );
        }
    }
}
