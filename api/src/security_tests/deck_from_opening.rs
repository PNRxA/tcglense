//! Saving a simulated sealed opening as a deck (issue #763, part 2) over the real router —
//! `POST /api/decks/{game}/from-opening` and the MCP `create_deck` tool's `from_opening`.
//!
//! What these pin:
//!
//! * **The pool is the opening that was shown**: the same `(product, seed, copies)` deals the
//!   same cards into the `Pool` section as `GET …/open` renders, folded per card and finish.
//! * The layout — an empty `Mainboard` and a `Pool` flagged maybeboard — keeps every analysis
//!   read and the deck's own totals on the built deck only, and **nothing touches the
//!   collection** (add-to-collection skips a maybeboard, so a fresh pool deck has nothing to
//!   add).
//! * The `/open` bounds and refusals carry over (no booster data, too many packs, zero
//!   copies → 422 before anything is written), a seed is required, the deck cap holds, an
//!   unknown product is a 404, and a read-only credential can't write.
//!
//! Runs over the offline dummy catalog, whose fabricated boosters (`scryfall::dummy::boosters`)
//! include a foil sheet, so the finish fold is exercised too.

use std::collections::BTreeMap;

use chrono::Utc;
use sea_orm::{ActiveValue::Set, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};

use super::decks::create_key;
use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};
use crate::entities::prelude::{CollectionItem, Deck, User};
use crate::entities::{deck, user};

const PW: &str = "correct-horse-battery-staple";
/// A collector booster box: twelve packs a copy, with a foil sheet.
const COLLECTOR_BOX: &str = "900001";
/// One play booster pack.
const PLAY_PACK: &str = "900002";
/// The commander deck: catalogued, opens nothing.
const COMMANDER_DECK: &str = "900004";

const ROUTE: &str = "/api/decks/mtg/from-opening";

fn save(token: &str, body: Value) -> Request<Body> {
    json_with_bearer("POST", ROUTE, token, body)
}

/// `GET …/open` for `(product, seed, copies)`, folded per card external id into
/// `(regular, foil)` copies, plus the run's caveats.
async fn opened(
    app: &TestApp,
    product: &str,
    seed: u32,
    copies: u32,
) -> (BTreeMap<String, (i64, i64)>, Value) {
    let (status, _, body) = send(
        app,
        get(&format!(
            "/api/games/mtg/products/{product}/open?seed={seed}&copies={copies}"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let mut folded: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for pack in body["packs"].as_array().expect("packs") {
        for pull in pack["cards"].as_array().expect("cards") {
            let entry = folded
                .entry(pull["card"]["id"].as_str().expect("id").to_string())
                .or_default();
            if pull["foil"] == true {
                entry.1 += 1;
            } else {
                entry.0 += 1;
            }
        }
    }
    (folded, body["caveats"].clone())
}

/// A saved deck's cards in one section, folded the same way.
fn section_cards(deck: &Value, section: &str) -> BTreeMap<String, (i64, i64)> {
    let id = deck["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .find(|s| s["name"] == section)
        .unwrap_or_else(|| panic!("no section {section}: {deck:?}"))["id"]
        .clone();
    deck["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .filter(|entry| entry["section_id"] == id)
        .map(|entry| {
            (
                entry["card"]["id"].as_str().expect("id").to_string(),
                (
                    entry["quantity"].as_i64().expect("quantity"),
                    entry["foil_quantity"].as_i64().expect("foil"),
                ),
            )
        })
        .collect()
}

async fn user_id(app: &TestApp, email: &str) -> i32 {
    User::find()
        .filter(user::Column::Email.eq(email))
        .one(&app.state.db)
        .await
        .expect("query user")
        .expect("user exists")
        .id
}

#[tokio::test]
async fn the_pool_is_the_seeded_opening_card_for_card() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "pool-save@example.com", PW).await;

    for (product, seed, copies) in [(COLLECTOR_BOX, 7, 1), (PLAY_PACK, 1234, 6)] {
        let (expected, caveats) = opened(&app, product, seed, copies).await;
        assert!(!expected.is_empty());

        let (status, _, body) = send(
            &app,
            save(
                &access,
                json!({ "product_id": product, "seed": seed, "copies": copies }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        let deck = &body["deck"];

        // Card for card: the Pool is the `/open` response folded per card and finish.
        assert_eq!(section_cards(deck, "Pool"), expected, "{product}");
        let dealt: i64 = expected.values().map(|(r, f)| r + f).sum();
        assert_eq!(body["opening"]["pool_copies"], dealt);
        if product == COLLECTOR_BOX {
            assert!(
                expected.values().any(|(_, foil)| *foil > 0),
                "the collector box deals off a foil sheet, so the fold has foils to keep"
            );
        }

        // Layout: an empty Mainboard to build in, the Pool outside the deck proper.
        let sections = deck["sections"].as_array().expect("sections");
        let names: Vec<&str> = sections
            .iter()
            .map(|s| s["name"].as_str().unwrap_or_default())
            .collect();
        assert_eq!(names, vec!["Mainboard", "Pool"]);
        assert_eq!(sections[0]["is_maybeboard"], false);
        assert_eq!(sections[1]["is_maybeboard"], true);
        assert!(section_cards(deck, "Mainboard").is_empty());
        assert_eq!(
            deck["summary"]["total_cards"], 0,
            "the pool is not the deck"
        );
        assert_eq!(deck["maybeboard_summary"]["total_cards"], dealt);

        // Format-less, private, loose, and qualified in words that outlive the response.
        assert!(deck["format"].is_null());
        assert_eq!(deck["is_public"], false);
        assert!(deck["folder_id"].is_null());
        let description = deck["description"].as_str().expect("description");
        assert!(
            description.starts_with(&format!("Simulated opening of {copies} × ")),
            "{description}"
        );
        assert!(
            description.contains(&format!("seed {seed}")),
            "{description}"
        );
        assert!(description.contains("not the contents of a real copy"));
        assert!(description.contains("not in your collection"));

        // The run's own qualification rides along, verbatim.
        let opening = &body["opening"];
        assert_eq!(opening["product_id"], product);
        assert_eq!(opening["seed"], seed);
        assert_eq!(opening["copies"], copies);
        assert_eq!(opening["caveats"], caveats);
        assert!(
            opening["note"]
                .as_str()
                .unwrap_or_default()
                .contains("one simulated opening")
        );
        assert!(deck["name"].as_str().unwrap_or_default().ends_with(" pool"));
    }
}

#[tokio::test]
async fn analysis_sees_only_the_built_deck_and_nothing_reaches_the_collection() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "pool-analysis@example.com", PW).await;
    let (status, _, body) = send(
        &app,
        save(
            &access,
            json!({ "product_id": PLAY_PACK, "seed": 5, "name": "My sealed" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck"]["name"], "My sealed");
    let deck_id = body["deck"]["id"].as_i64().expect("id");

    let stats = || get_with_bearer(&format!("/api/decks/mtg/{deck_id}/stats"), &access);
    let (status, _, body) = send(&app, stats()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck"]["total_copies"], 0, "the Pool is a maybeboard");

    // Nothing was added to the collection, and adding the deck has nothing to add: a
    // maybeboard is skipped, so a fresh pool deck is all maybeboard.
    let (_, _, collection) = send(&app, get_with_bearer("/api/collection/mtg", &access)).await;
    assert_eq!(collection["total"], 0, "{collection:?}");
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/collection"),
            &access,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        CollectionItem::find().count(&app.state.db).await.unwrap(),
        0
    );

    // Moving a card across builds the deck, and the analysis then sees exactly that.
    let (_, _, deck) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    let section_id = |name: &str| {
        deck["sections"]
            .as_array()
            .expect("sections")
            .iter()
            .find(|s| s["name"] == name)
            .expect("section")["id"]
            .as_i64()
            .expect("id")
    };
    let (main, pool) = (section_id("Mainboard"), section_id("Pool"));
    let first = &deck["cards"][0];
    let card = first["card"]["id"].as_str().expect("card id");
    let copies = first["quantity"].as_i64().unwrap() + first["foil_quantity"].as_i64().unwrap();
    let (status, _, moved) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}/move"),
            &access,
            json!({ "from_section_id": pool, "to_section_id": main }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{moved:?}");
    let (_, _, body) = send(&app, stats()).await;
    assert_eq!(body["deck"]["total_copies"], copies);
}

#[tokio::test]
async fn refusals_mirror_the_opening_and_write_nothing() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "pool-refusals@example.com", PW).await;

    // No auth at all.
    let (status, _, _) = send(
        &app,
        json_post(ROUTE, json!({ "product_id": PLAY_PACK, "seed": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    for (body, expected, needle) in [
        // A seed is required: a seedless save would store a roll nobody saw.
        (
            json!({ "product_id": PLAY_PACK }),
            StatusCode::UNPROCESSABLE_ENTITY,
            "seed is required",
        ),
        (
            json!({ "product_id": "nope", "seed": 1 }),
            StatusCode::NOT_FOUND,
            "not found",
        ),
        (
            json!({ "product_id": COMMANDER_DECK, "seed": 1 }),
            StatusCode::UNPROCESSABLE_ENTITY,
            "no booster data",
        ),
        // Twelve packs a copy: four copies is 48, past the 36-pack bound.
        (
            json!({ "product_id": COLLECTOR_BOX, "seed": 1, "copies": 4 }),
            StatusCode::UNPROCESSABLE_ENTITY,
            "too many",
        ),
        (
            json!({ "product_id": PLAY_PACK, "seed": 1, "copies": 0 }),
            StatusCode::UNPROCESSABLE_ENTITY,
            "copies",
        ),
        (
            json!({ "product_id": PLAY_PACK, "seed": 1, "name": "   " }),
            StatusCode::UNPROCESSABLE_ENTITY,
            "name",
        ),
    ] {
        let (status, _, response) = send(&app, save(&access, body.clone())).await;
        assert_eq!(status, expected, "{body:?}: {response:?}");
        assert!(
            response["error"]
                .as_str()
                .unwrap_or_default()
                .contains(needle),
            "{body:?}: {response:?}"
        );
    }
    // An unknown game is a 404 too.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/nope/from-opening",
            &access,
            json!({ "product_id": PLAY_PACK, "seed": 1 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 0);

    // A read-only key reads, but cannot write.
    let key = create_key(&app, &access, "read").await;
    let (status, _, body) = send(
        &app,
        save(&key, json!({ "product_id": PLAY_PACK, "seed": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    assert_eq!(body["code"], "read_only_credential");
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 0);
}

#[tokio::test]
async fn the_deck_cap_holds() {
    let app = test_app_with_catalog().await;
    let email = "pool-cap@example.com";
    let (access, _) = register(&app, email, PW).await;
    let owner = user_id(&app, email).await;
    let now = Utc::now();
    let rows: Vec<deck::ActiveModel> = (0..1_000)
        .map(|n| deck::ActiveModel {
            user_id: Set(owner),
            game: Set("mtg".to_string()),
            name: Set(format!("Deck {n}")),
            is_public: Set(false),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        })
        .collect();
    for chunk in rows.chunks(100) {
        Deck::insert_many(chunk.to_vec())
            .exec(&app.state.db)
            .await
            .expect("seed decks");
    }

    let (status, _, body) = send(
        &app,
        save(&access, json!({ "product_id": PLAY_PACK, "seed": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("decks per game"),
        "{body:?}"
    );
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 1_000);
}

// ---------- MCP: create_deck's from_opening ----------

#[tokio::test]
async fn create_deck_from_opening_saves_the_same_pool_over_mcp() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-pool@example.com", "read_write").await;
    let (expected, caveats) = opened(&app, COLLECTOR_BOX, 99, 1).await;

    let created = structured(
        &call(
            &app,
            &key,
            "create_deck",
            json!({ "from_opening": { "product_id": COLLECTOR_BOX, "seed": 99 } }),
        )
        .await,
    );
    let deck_id = created["deck"]["deck_id"].as_i64().expect("deck_id");
    assert_eq!(created["deck"]["card_count"], 0, "the pool is a maybeboard");
    assert_eq!(created["opening"]["caveats"], caveats);
    assert_eq!(created["opening"]["seed"], 99);
    let sections = created["sections"].as_array().expect("sections");
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[1]["name"], "Pool");
    assert_eq!(sections[1]["is_maybeboard"], true);

    // The same deck REST reads, holding the same pool the page showed.
    let (status, _, deck) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &session),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(section_cards(&deck, "Pool"), expected);
    assert_eq!(
        CollectionItem::find().count(&app.state.db).await.unwrap(),
        0
    );
}

#[tokio::test]
async fn create_deck_takes_one_source_and_a_read_only_key_writes_nothing() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-pool-refuse@example.com", "read_write").await;

    for (arguments, needle) in [
        (
            json!({
                "from_precon": super::mcp_decks::COMMANDER_SLUG,
                "from_opening": { "product_id": PLAY_PACK, "seed": 1 },
            }),
            "at most one of from_precon and from_opening",
        ),
        (
            json!({ "from_opening": { "product_id": PLAY_PACK, "seed": -1 } }),
            "seed must be between",
        ),
        (
            json!({ "from_opening": { "product_id": PLAY_PACK, "seed": 1, "copies": 37 } }),
            "copies must be between",
        ),
        (
            json!({ "from_opening": { "product_id": PLAY_PACK, "seed": 1 }, "format": "Modern" }),
            "format and description cannot be given with from_opening",
        ),
        (
            json!({ "from_opening": { "product_id": PLAY_PACK, "seed": 1 }, "folder_id": 1 }),
            "folder_id cannot be given with from_opening",
        ),
        (
            json!({ "from_opening": { "product_id": COMMANDER_DECK, "seed": 1 } }),
            "no booster data",
        ),
    ] {
        let message = tool_error(&call(&app, &key, "create_deck", arguments.clone()).await);
        assert!(message.contains(needle), "{arguments:?}: {message}");
    }

    let (_, read_only) = user_with_key(&app, "mcp-pool-ro@example.com", "read").await;
    let message = tool_error(
        &call(
            &app,
            &read_only,
            "create_deck",
            json!({ "from_opening": { "product_id": PLAY_PACK, "seed": 1 } }),
        )
        .await,
    );
    assert!(!message.is_empty());
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 0);
}
