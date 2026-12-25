//! Standard rotation warnings over HTTP: a deck's legality verdict and list header (owner and
//! public), the collection's rotation read, and the `leaving_standard` list filter — which must
//! all agree about the same cards, and all go quiet on the day the sets leave.
//!
//! "Today" is the test clock's (`catalog::rotation::test_clock`): a fixed day before the
//! rotation, so none of this depends on when the suite runs.

use sea_orm::{EntityTrait, IntoActiveModel};

use super::harness::*;
use crate::catalog::rotation::test_clock::set_last_rotation_day;
use crate::entities::card;
use crate::entities::prelude::Card;
use crate::test_support::card_model;

const PW: &str = "correct-horse-battery-staple";
const DATE: &str = "2027-01-29";

/// `(external id, name, oracle id, usd, legalities)`.
type Fixture = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
);

/// Two printings of one leaving card (the second in no leaving set at all), another leaving
/// card, and one card for every reason *not* to be flagged.
const CARDS: &[Fixture] = &[
    ("up", "Up the Beanstalk", "o-up", Some("1.50"), LEAVING),
    ("up-promo", "Up the Beanstalk", "o-up", None, LEAVING),
    ("agate", "Agate Assault", "o-agate", Some("0.25"), LEAVING),
    (
        "wilds",
        "Evolving Wilds",
        "o-wilds",
        Some("0.10"),
        Some(r#"{"standard":"legal","future":"legal"}"#),
    ),
    (
        "banned",
        "Banned One",
        "o-banned",
        Some("3.00"),
        Some(r#"{"standard":"banned","future":"not_legal"}"#),
    ),
    ("mystery", "Mystery", "o-mystery", Some("5.00"), None),
];

const LEAVING: Option<&str> =
    Some(r#"{"standard":"legal","future":"not_legal","pioneer":"legal"}"#);

async fn app_with_cards() -> TestApp {
    let state = test_state().await;
    for (id, (external_id, name, oracle_id, usd, legalities)) in (1..).zip(CARDS) {
        let model = card::Model {
            external_id: external_id.to_string(),
            name: name.to_string(),
            oracle_id: Some(oracle_id.to_string()),
            price_usd: usd.map(str::to_string),
            legalities: legalities.map(str::to_string),
            type_line: Some("Creature".into()),
            ..card_model(id)
        };
        Card::insert(model.into_active_model())
            .exec(&state.db)
            .await
            .unwrap();
    }
    test_app_over(state)
}

async fn ok(app: &TestApp, req: Request<Body>) -> Value {
    let (status, _, body) = send(app, req).await;
    assert!(status.is_success(), "{status}: {body:?}");
    body
}

/// Every fixture in the main deck (the leaving card in two printings), one more copy of a
/// leaving card in the sideboard, and leaving copies in the maybeboard that must not count.
async fn deck(app: &TestApp, token: &str, format: &str) -> i64 {
    let body = json!({ "name": format, "format": format });
    let deck = ok(app, json_with_bearer("POST", "/api/decks/mtg", token, body)).await;
    let id = deck["id"].as_i64().unwrap();
    let section = |name: &str| {
        let sections = deck["sections"].as_array().unwrap();
        sections.iter().find(|s| s["name"] == name).unwrap()["id"].clone()
    };
    let sideboard = ok(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{id}/sections"),
            token,
            json!({ "name": "Sideboard" }),
        ),
    )
    .await["id"]
        .clone();
    for (card, section, quantity, foil) in [
        ("up", section("Creatures"), 2, 0),
        ("up-promo", section("Creatures"), 0, 1),
        ("agate", section("Creatures"), 1, 0),
        ("wilds", section("Creatures"), 4, 0),
        ("banned", section("Creatures"), 1, 0),
        ("mystery", section("Creatures"), 1, 0),
        ("agate", sideboard, 2, 0),
        ("agate", section("Maybeboard"), 4, 0),
    ] {
        let body = json!({ "quantity": quantity, "foil_quantity": foil, "section_id": section });
        let uri = format!("/api/decks/mtg/{id}/cards/{card}");
        ok(app, json_with_bearer("PUT", &uri, token, body)).await;
    }
    id
}

async fn share(app: &TestApp, token: &str, deck_id: i64) -> String {
    let user = ok(
        app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            token,
            json!({ "username": "rotator" }),
        ),
    )
    .await;
    let uri = format!("/api/decks/mtg/{deck_id}/visibility");
    let shared = ok(
        app,
        json_with_bearer("PUT", &uri, token, json!({ "public": true })),
    )
    .await;
    shared["handle"]
        .as_str()
        .unwrap_or_else(|| panic!("no handle: {user:?} {shared:?}"))
        .to_string()
}

/// Hold (or want) `regular`/`foil` copies of a card.
async fn hold(app: &TestApp, token: &str, surface: &str, card: &str, regular: i32, foil: i32) {
    let uri = format!("/api/{surface}/mtg/cards/{card}");
    let body = json!({ "quantity": regular, "foil_quantity": foil });
    ok(app, json_with_bearer("PUT", &uri, token, body)).await;
}

fn header(list: &Value, id: i64) -> Value {
    let decks = list["data"].as_array().expect("decks");
    decks.iter().find(|d| d["id"] == id).expect("deck").clone()
}

#[tokio::test]
async fn a_standard_deck_names_what_it_loses_without_losing_its_legality() {
    let app = app_with_cards().await;
    let (token, _) = register(&app, "rot-deck@example.com", PW).await;
    let id = deck(&app, &token, "Standard").await;

    let legality = format!("/api/decks/mtg/{id}/legality");
    let before = ok(&app, get_with_bearer(&legality, &token)).await;
    let rotation = &before["data"]["rotation"];
    assert_eq!(rotation["rotates_on"], DATE);
    assert_eq!(
        rotation["sets"][0],
        json!({ "code": "woe", "name": "Wilds of Eldraine" })
    );
    let mut cards = rotation["cards"].clone();
    for card in cards.as_array_mut().unwrap() {
        // Which of the two printings represents the card is not the contract.
        card.as_object_mut().unwrap().remove("card_id");
    }
    assert_eq!(
        cards,
        json!([
            { "name": "Agate Assault", "quantity": 3 },
            { "name": "Up the Beanstalk", "quantity": 3 },
        ])
    );
    assert_eq!(rotation["copies"], 6);
    assert_eq!(rotation["card_ids"], json!(["agate", "up", "up-promo"]));

    // The list, the header a write answers with, and the public pages say the same.
    let counts = json!({ "rotates_on": DATE, "cards": 2, "copies": 6 });
    let list = ok(&app, get_with_bearer("/api/decks/mtg", &token)).await;
    assert_eq!(header(&list, id)["rotation"], counts);
    let handle = share(&app, &token, id).await;
    let public = ok(&app, get(&format!("/api/u/{handle}/decks"))).await;
    assert_eq!(header(&public, id)["rotation"], counts);
    let public = ok(&app, get(&format!("/api/u/{handle}/decks/{id}/legality"))).await;
    assert_eq!(public["data"], before["data"]);
    let copy = json_with_bearer(
        "POST",
        &format!("/api/decks/mtg/{id}/copy"),
        &token,
        json!({}),
    );
    assert_eq!(ok(&app, copy).await["rotation"], counts);

    // On the day: no warning anywhere, and nothing else about the verdict moved.
    let _clock = set_last_rotation_day();
    let mut after = ok(&app, get_with_bearer(&legality, &token)).await;
    assert_eq!(after["data"]["rotation"], Value::Null);
    after["data"]["rotation"] = rotation.clone();
    assert_eq!(after, before);
    let list = ok(&app, get_with_bearer("/api/decks/mtg", &token)).await;
    assert_eq!(header(&list, id)["rotation"], Value::Null);
}

#[tokio::test]
async fn only_standard_decks_are_warned() {
    let app = app_with_cards().await;
    let (token, _) = register(&app, "rot-format@example.com", PW).await;
    for format in ["Pioneer", "Kitchen table"] {
        let id = deck(&app, &token, format).await;
        let list = ok(&app, get_with_bearer("/api/decks/mtg", &token)).await;
        assert_eq!(header(&list, id)["rotation"], Value::Null, "{format}");
        let uri = format!("/api/decks/mtg/{id}/legality");
        let legality = ok(&app, get_with_bearer(&uri, &token)).await;
        assert_eq!(legality["data"]["rotation"], Value::Null, "{format}");
    }
}

const ROTATION: &str = "/api/collection/mtg/rotation";

#[tokio::test]
async fn a_collection_counts_and_values_exactly_what_the_filter_lists() {
    let app = app_with_cards().await;
    let (token, _) = register(&app, "rot-coll@example.com", PW).await;
    let (other, _) = register(&app, "rot-other@example.com", PW).await;

    let (status, _, _) = send(&app, get(ROTATION)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/collection/nope/rotation", &token),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, headers, empty) = send(&app, get_with_bearer(ROTATION, &token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(empty, json!({ "data": null }));

    // Another user's leaving cards are theirs alone; cards that stay (reprinted, banned,
    // unknown) are never counted.
    hold(&app, &other, "collection", "agate", 9, 0).await;
    for card in ["wilds", "banned", "mystery"] {
        hold(&app, &token, "collection", card, 1, 0).await;
    }
    let none = ok(&app, get_with_bearer(ROTATION, &token)).await;
    assert_eq!(none, json!({ "data": null }));

    hold(&app, &token, "collection", "up", 2, 0).await;
    hold(&app, &token, "collection", "up-promo", 1, 1).await;
    hold(&app, &token, "collection", "agate", 1, 0).await;
    let body = ok(&app, get_with_bearer(ROTATION, &token)).await;
    let rotation = &body["data"];
    assert_eq!(rotation["rotates_on"], DATE);
    assert_eq!(rotation["sets"].as_array().unwrap().len(), 7);
    assert_eq!(rotation["unique_cards"], 3);
    assert_eq!(rotation["copies"], 5);
    assert_eq!(rotation["value_usd"], "3.25");
    assert_eq!(rotation["unpriced_cards"], 1);

    let filtered = "/api/collection/mtg?leaving_standard=true";
    let list = ok(&app, get_with_bearer(filtered, &token)).await;
    assert_eq!(list["total"], rotation["unique_cards"]);
    let mut ids: Vec<&str> = list["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["card"]["id"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["agate", "up", "up-promo"]);
    let all = ok(
        &app,
        get_with_bearer("/api/collection/mtg?leaving_standard=false", &token),
    )
    .await;
    assert_eq!(all["total"], 6);

    // A cached body can't outlive the date, and the filter then matches nothing.
    let _clock = set_last_rotation_day();
    let after = ok(&app, get_with_bearer(ROTATION, &token)).await;
    assert_eq!(after, json!({ "data": null }));
    let list = ok(&app, get_with_bearer(filtered, &token)).await;
    assert_eq!(list["total"], 0);
}

/// The filter is resolved in the shared list seam, so both twins, their exports, the search
/// beside it, the grouped set views and the wish list's buy list all narrow.
#[tokio::test]
async fn the_filter_reaches_every_view_built_on_the_list_seam() {
    let app = app_with_cards().await;
    crate::test_support::insert_card_set(&app.state.db, "tst", "Test Set", None).await;
    let (token, _) = register(&app, "rot-seam@example.com", PW).await;
    for surface in ["collection", "wishlist"] {
        for card in ["up", "agate", "wilds"] {
            hold(&app, &token, surface, card, 1, 0).await;
        }
        let read = async |tail: &str| {
            let uri = format!("/api/{surface}/mtg{tail}leaving_standard=true");
            let (status, _, body) = send_text(&app, get_with_bearer(&uri, &token)).await;
            assert_eq!(status, StatusCode::OK, "{uri}: {body}");
            body
        };
        let list: Value = serde_json::from_str(&read("?").await).unwrap();
        assert_eq!(list["total"], 2, "{surface}");
        let searched: Value = serde_json::from_str(&read("?q=agate&").await).unwrap();
        assert_eq!(searched["total"], 1, "{surface}");

        for body in [
            read("/cards/export?").await,
            read("/sets/tst/subtypes?").await,
        ] {
            assert!(body.contains("Agate Assault"), "{surface}: {body}");
            assert!(!body.contains("Evolving Wilds"), "{surface}: {body}");
        }
    }
    let uri = "/api/wishlist/mtg/buy-list?leaving_standard=true";
    let buy = ok(&app, get_with_bearer(uri, &token)).await.to_string();
    assert!(buy.contains("Agate Assault") && !buy.contains("Evolving Wilds"));
}
