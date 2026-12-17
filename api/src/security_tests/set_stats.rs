//! The per-set stats: `GET /api/games/{game}/sets/{code}/stats` is a public, shared-cacheable
//! catalog read — the same for every visitor — over the set's grid printings.
//!
//! Drives the real router: over the seeded dummy catalog for the wire shape and cache posture,
//! and over a hand-built set for exact values — the foil-★ fold, the cost equal to the
//! collection's "missing from this set" for a collection holding none of it, and a set with
//! nothing priced or on the curve.

use sea_orm::{ActiveModelTrait, IntoActiveModel};

use super::harness::*;
use crate::entities::card;
use crate::handlers::cache::PUBLIC_CATALOG_CACHE;
use crate::handlers::collection::missing_totals_by_set;
use crate::test_support::{card_model, insert_card_set, insert_user};

async fn insert(app: &TestApp, card: card::Model) -> i32 {
    card.into_active_model()
        .insert(&app.state.db)
        .await
        .expect("insert card")
        .id
}

#[tokio::test]
async fn stats_are_public_shared_cacheable_and_the_same_with_or_without_auth() {
    let app = test_app_with_catalog().await;

    let (status, headers, body) = send(&app, get("/api/games/mtg/sets/dmb/stats")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(cache_control(&headers), Some(PUBLIC_CATALOG_CACHE));
    let etag = headers.get("etag").expect("an etag").clone();

    assert_eq!(body["code"], "dmb");
    let printings = body["printings"].as_u64().unwrap();
    let cards = body["cards"].as_u64().unwrap();
    assert!(printings > 70 && cards > 0 && cards <= printings, "{body}");
    // The colour buckets partition the cards; the rarity buckets the printings.
    let sum = |list: &Value| -> u64 {
        list.as_array()
            .unwrap()
            .iter()
            .map(|b| b["count"].as_u64().unwrap())
            .sum()
    };
    assert_eq!(sum(&body["colors"]), cards);
    assert_eq!(sum(&body["rarities"]), printings);
    assert_eq!(
        sum(&body["mana_curve"]),
        body["curve_cards"].as_u64().unwrap()
    );
    assert_eq!(body["mana_curve"].as_array().unwrap().len(), 8);
    assert!(body["average_mana_value"].is_number());
    assert!(!body["card_types"].as_array().unwrap().is_empty());
    // The seed stamps keywords, reprint flags and three artists in the base set (plus
    // co-credits of two of them; its guest artists paint the other sets).
    assert!(!body["keywords"].as_array().unwrap().is_empty(), "{body}");
    assert!(body["keywords"].as_array().unwrap().len() <= 10);
    let reprints = &body["reprints"];
    assert_eq!(
        reprints["new_cards"].as_u64().unwrap()
            + reprints["reprints"].as_u64().unwrap()
            + reprints["unknown"].as_u64().unwrap(),
        cards
    );
    assert_eq!(body["artist_count"], 3);
    let cost = &body["cost"];
    assert!(cost["total_usd"].is_string(), "{body}");
    assert_eq!(
        cost["priced"].as_u64().unwrap() + cost["unpriced"].as_u64().unwrap(),
        printings
    );
    assert_eq!(cost["top"].as_array().unwrap().len(), 5);
    assert!(cost["top_share"].is_number());

    // A signed-in visitor gets the very same body (and ETag): nothing per-user rides it.
    let (token, _) = register(&app, "stats@example.com", "correct horse battery").await;
    let (status, authed_headers, authed) = send(
        &app,
        get_with_bearer("/api/games/mtg/sets/dmb/stats", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(authed, body);
    assert_eq!(authed_headers.get("etag"), Some(&etag));

    // Set codes are case-insensitive, like the set read.
    let (status, _, upper) = send(&app, get("/api/games/mtg/sets/DMB/stats")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(upper, body);
}

#[tokio::test]
async fn an_unknown_set_or_game_is_a_no_store_404() {
    let app = test_app_with_catalog().await;
    for uri in [
        "/api/games/mtg/sets/nope/stats",
        "/api/games/nope/sets/dmb/stats",
    ] {
        let (status, headers, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{uri}");
    }
}

#[tokio::test]
async fn cost_is_the_missing_set_definition_and_a_folded_star_is_no_printing() {
    let app = test_app().await;
    let db = &app.state.db;
    insert_card_set(db, "aaa", "Set A", None).await;
    let priced = |id: i32, usd: Option<&str>, foil: Option<&str>| card::Model {
        set_code: "aaa".into(),
        price_usd: usd.map(str::to_string),
        price_usd_foil: foil.map(str::to_string),
        type_line: Some("Creature — Bear".into()),
        cmc: Some(2.0),
        color_identity: Some("G".into()),
        layout: Some("normal".into()),
        ..card_model(id)
    };
    insert(&app, priced(1, Some("1.00"), None)).await;
    // Base 1's foil-★, folded onto it: not a printing, and its $50 foil is not counted.
    insert(
        &app,
        card::Model {
            collector_number: "1★".into(),
            folded_onto_id: Some(1),
            ..priced(2, None, Some("50.00"))
        },
    )
    .await;
    insert(&app, priced(3, None, Some("4.00"))).await;
    // Etched-only: unpriced.
    insert(
        &app,
        card::Model {
            price_usd_etched: Some("6.00".into()),
            ..priced(4, None, None)
        },
    )
    .await;
    insert(&app, priced(5, Some("3.00"), Some("2.00"))).await;

    let (status, _, body) = send(&app, get("/api/games/mtg/sets/aaa/stats")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["printings"], 4, "the folded ★ is not a printing");
    let cost = &body["cost"];
    assert_eq!(cost["total_usd"], "7.00");
    assert_eq!(cost["priced"], 3);
    assert_eq!(cost["unpriced"], 1);
    assert!(cost["top_share"].is_null(), "three priced printings");
    assert_eq!(cost["top"][0]["id"], "ext-3");
    assert_eq!(cost["top"][0]["foil"], true);

    // The very figures the collection's "missing from this set" reports for a user holding
    // none of it.
    let nobody = insert_user(db, "nobody@example.com").await;
    let missing = missing_totals_by_set(db, nobody, "mtg", &["aaa".to_string()])
        .await
        .expect("missing totals");
    let totals = &missing["aaa"];
    assert_eq!(totals.cards, body["printings"].as_u64().unwrap());
    assert_eq!(totals.value_usd.as_deref(), cost["total_usd"].as_str());
    assert_eq!(totals.unpriced, cost["unpriced"].as_u64().unwrap());
}

#[tokio::test]
async fn a_set_with_nothing_to_say_answers_empty_not_an_error() {
    let app = test_app().await;
    let db = &app.state.db;
    insert_card_set(db, "emp", "Empty", None).await;
    insert_card_set(db, "tok", "Tokens", None).await;
    for id in 1..=3 {
        insert(
            &app,
            card::Model {
                set_code: "tok".into(),
                layout: Some("token".into()),
                type_line: Some("Token Creature — Soldier".into()),
                cmc: Some(0.0),
                color_identity: Some("W".into()),
                ..card_model(id)
            },
        )
        .await;
    }

    let (status, headers, body) = send(&app, get("/api/games/mtg/sets/emp/stats")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(cache_control(&headers), Some(PUBLIC_CATALOG_CACHE));
    assert_eq!(body["printings"], 0);
    assert!(body["colors"].as_array().unwrap().is_empty());
    assert!(body["cost"].is_null() && body["reprints"].is_null());

    let (status, _, body) = send(&app, get("/api/games/mtg/sets/tok/stats")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["printings"], 3);
    assert_eq!(body["cards"], 3);
    assert_eq!(body["curve_cards"], 0, "tokens are not cast");
    assert!(body["mana_curve"].as_array().unwrap().is_empty());
    assert!(body["average_mana_value"].is_null());
    assert!(body["cost"].is_null(), "nothing priced");
    assert!(body["reprints"].is_null(), "no reprint flags");
    assert_eq!(body["colors"][0]["key"], "white");
    assert_eq!(body["card_types"][0]["key"], "Creature");
}

#[tokio::test]
async fn a_reversible_printing_reads_its_first_face_through_the_real_query() {
    let app = test_app().await;
    insert_card_set(&app.state.db, "rev", "Reversible", None).await;
    let face =
        serde_json::json!({ "name": "Sol Ring", "mana_cost": "{1}", "type_line": "Artifact" });
    // Stored as `scryfall::map` stores a `reversible_card`: no top-level type line or cmc.
    insert(
        &app,
        card::Model {
            set_code: "rev".into(),
            name: "Sol Ring // Sol Ring".into(),
            oracle_id: Some("o-sol".into()),
            layout: Some("reversible_card".into()),
            type_line: None,
            cmc: None,
            card_faces: Some(serde_json::json!([face, face]).to_string()),
            ..card_model(1)
        },
    )
    .await;

    let (status, _, body) = send(&app, get("/api/games/mtg/sets/rev/stats")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["card_types"][0]["key"], "Artifact", "{body}");
    assert_eq!(body["curve_cards"], 1);
    assert_eq!(body["mana_curve"][1]["count"], 1);
    assert_eq!(body["average_mana_value"], 1.0);
}
