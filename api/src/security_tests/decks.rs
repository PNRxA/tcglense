//! Per-user decks (issue #363): authentication gating, per-deck **ownership isolation**
//! (a deck card has no `user_id`, so every route must prove the parent deck is the
//! caller's — a cross-user id is a 404, never a 403), the create/section/card round trip,
//! read-only-key write gating, and per-deck public sharing (handle-addressed, no PII,
//! CDN-cacheable; enabling requires a username first).
//!
//! Drives the real router over the seeded dummy catalog, so cards can be added by their
//! real external ids and read back in the full catalog `Card` shape.

use std::fmt::Write;

use super::harness::*;

const PW: &str = "correct-horse-battery-staple";

/// Grab `n` real card external ids from the seeded catalog.
async fn sample_card_ids(app: &Router, n: usize) -> Vec<String> {
    let (status, _, body) = send(app, get("/api/games/mtg/cards?page_size=25")).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "listing seeded cards failed: {body:?}"
    );
    let data = body["data"].as_array().expect("cards data array");
    assert!(
        data.len() >= n,
        "need >= {n} seeded cards, got {}",
        data.len()
    );
    data.iter()
        .take(n)
        .map(|c| c["id"].as_str().expect("card id").to_string())
        .collect()
}

/// Create a deck for the token's user and return its full detail body.
pub(super) async fn create_deck(app: &TestApp, token: &str, name: &str) -> Value {
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", "/api/decks/mtg", token, json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create deck failed: {body:?}");
    body
}

/// Mint a scoped API key for a signed-in user.
pub(super) async fn create_key(app: &TestApp, access: &str, scope: &str) -> String {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            access,
            json!({ "name": "k", "scope": scope }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create key failed: {body:?}");
    body["key"].as_str().expect("plaintext key").to_string()
}

#[tokio::test]
async fn decks_require_authentication() {
    let app = test_app_with_catalog().await;

    // No bearer -> 401, and per-user data must never be shared-cached.
    let (status, headers, _) = send(&app, get("/api/decks/mtg")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));
}

#[tokio::test]
async fn create_seeds_default_sections_and_round_trips_a_card() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "deckbuilder@example.com", PW).await;
    let card = sample_card_ids(&app, 1).await.remove(0);

    let deck = create_deck(&app, &access, "Krenko Goblins").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    // The default sections are seeded on creation.
    let sections = deck["sections"].as_array().expect("sections");
    assert!(sections.len() > 5, "default sections should be seeded");
    assert!(sections.iter().any(|s| s["name"] == "Commander"));
    assert!(deck["cards"].as_array().expect("cards").is_empty());
    let section_id = sections[0]["id"].as_i64().expect("section id");

    // Add a card to a section.
    let (status, headers, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            &access,
            json!({ "quantity": 3, "foil_quantity": 1, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "add card failed: {body:?}");
    assert_eq!(body["quantity"], 3);
    // Per-user data: no-store.
    assert_eq!(cache_control(&headers), Some("no-store"));

    // The deck detail now carries the card + a summary of 4 copies.
    let (status, _, deck) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cards = deck["cards"].as_array().expect("cards");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["card"]["id"], card);
    assert_eq!(cards[0]["section_id"], section_id);
    assert_eq!(deck["summary"]["total_cards"], 4);
    // The embedded card carries the parsed legalities map (issue #557) — the deck page
    // computes its breach banner from exactly this payload, and the dummy catalog seeds
    // a full Scryfall-shaped object on every card.
    let legalities = cards[0]["card"]["legalities"]
        .as_object()
        .expect("legalities object");
    for format in ["standard", "modern", "commander", "vintage", "pauper"] {
        let status = legalities[format].as_str().expect("legality status");
        assert!(
            ["legal", "not_legal", "banned", "restricted"].contains(&status),
            "unexpected legality status {status:?} for {format}"
        );
    }

    // The deck list shows the card count.
    let (status, _, list) = send(&app, get_with_bearer("/api/decks/mtg", &access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["data"][0]["card_count"], 4);

    // Both-zero removes the card from the deck.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            &access,
            json!({ "quantity": 0, "foil_quantity": 0, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, deck) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    assert!(deck["cards"].as_array().expect("cards").is_empty());
}

#[tokio::test]
async fn changing_a_printing_merges_counts_and_rejects_an_unrelated_card() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "printing-swap@example.com", PW).await;
    let (status, _, printings) = send(
        &app,
        get("/api/games/mtg/cards?name=Dummy%20Reprinted%20Relic&page_size=10"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "printing lookup failed: {printings:?}"
    );
    let printings = printings["data"].as_array().expect("printing data");
    assert_eq!(
        printings.len(),
        2,
        "dummy catalog must contain a reprint pair"
    );
    let current = printings[0]["id"].as_str().expect("current id");
    let replacement = printings[1]["id"].as_str().expect("replacement id");
    let unrelated = sample_card_ids(&app, 1).await.remove(0);

    let deck = create_deck(&app, &access, "Printing swap").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][1]["id"].as_i64().expect("section id");
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{current}"),
            &access,
            json!({ "quantity": 3, "foil_quantity": 1, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{replacement}"),
            &access,
            json!({ "quantity": 2, "foil_quantity": 0, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{current}/printing"),
            &access,
            json!({ "new_card_id": replacement, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "printing swap failed: {body:?}");
    assert_eq!(body["quantity"], 5);
    assert_eq!(body["foil_quantity"], 1);

    let (_, _, detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    let cards = detail["cards"].as_array().expect("deck cards");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["card"]["id"], replacement);
    assert_eq!(cards[0]["quantity"], 5);
    assert_eq!(cards[0]["foil_quantity"], 1);

    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{replacement}/printing"),
            &access,
            json!({ "new_card_id": unrelated, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, _, detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    assert_eq!(detail["cards"][0]["card"]["id"], replacement);
}

#[tokio::test]
async fn a_deck_is_isolated_to_its_owner() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "alice-decks@example.com", PW).await;
    let (bob, _) = register(&app, "bob-decks@example.com", PW).await;
    let card = sample_card_ids(&app, 1).await.remove(0);

    let deck = create_deck(&app, &alice, "Alice's Deck").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");

    // Bob can't read Alice's deck: 404 (never 403 — no existence oracle over deck ids).
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &bob),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Nor mutate it (add a card): 404.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            &bob,
            json!({ "quantity": 1, "foil_quantity": 0, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Printing changes are owner-scoped too.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}/printing"),
            &bob,
            json!({ "new_card_id": card, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Nor delete it: 404. Alice's deck survives.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/{deck_id}"),
            &bob,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn uploaded_deck_import_creates_exact_sections_and_owner_scoped_exports() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "alice-imports@example.com", PW).await;
    let (bob, _) = register(&app, "bob-imports@example.com", PW).await;

    let (status, _, catalog) = send(&app, get("/api/games/mtg/cards?page_size=2")).await;
    assert_eq!(status, StatusCode::OK);
    let first = &catalog["data"][0];
    let second = &catalog["data"][1];
    // "2 Drops" is deliberately a name the plain-text grammar would misread as a card
    // row — the text export must bracket it so the round trip below keeps the section.
    let csv = format!(
        "Quantity,Name,Finish,Scryfall ID,Categories\n\
         2,,Normal,{first_id},2 Drops\n\
         1,,Foil,{first_id},2 drops\n\
         1,,Normal,{second_id},Commander\n\
         1,Missing Card,Normal,not-in-catalog,Sideboard\n",
        first_id = first["id"].as_str().expect("first id"),
        second_id = second["id"].as_str().expect("second id"),
    );
    let (status, headers, imported) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/import",
            &alice,
            json!({
                "provider": "archidekt",
                "source": null,
                "contents": csv,
                "format": "csv",
                "name": "Imported exact sections"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "deck import failed: {imported:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(imported["total_rows"], 4);
    assert_eq!(imported["matched_cards"], 2);
    assert_eq!(imported["unmatched_cards"], 1);

    let deck = &imported["deck"];
    let deck_id = deck["id"].as_i64().expect("deck id");
    assert_eq!(deck["card_count"], 4);
    assert!(
        deck.get("cards").is_none() && deck.get("sections").is_none(),
        "the synchronous import response must stay lightweight"
    );

    let (status, _, detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let sections = detail["sections"].as_array().expect("sections");
    assert_eq!(sections.len(), 2, "imports must not seed default sections");
    assert_eq!(sections[0]["name"], "2 Drops");
    assert_eq!(sections[1]["name"], "Commander");
    let cards = detail["cards"].as_array().expect("cards");
    assert_eq!(cards.len(), 2);
    let first_entry = cards
        .iter()
        .find(|entry| entry["card"]["id"] == first["id"])
        .expect("first imported card");
    assert_eq!(first_entry["quantity"], 2);
    assert_eq!(first_entry["foil_quantity"], 1);

    // Every format is a real authenticated download and keeps imported section names.
    let (status, headers, archidekt) = send_text(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/export?format=archidekt"),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type(&headers), Some("text/csv; charset=utf-8"));
    assert!(archidekt.contains("Scryfall ID"));
    assert!(archidekt.contains("2 Drops"));

    let (status, headers, moxfield_text) = send_text(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/export?format=moxfield-text"),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type(&headers), Some("text/plain; charset=utf-8"));
    assert!(
        moxfield_text.starts_with("[2 Drops]\n"),
        "a quantity-leading section name must export bracketed, got: {moxfield_text:?}"
    );
    assert!(moxfield_text.contains(" *F*"));

    let (status, _, moxfield_csv) = send_text(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/export?format=moxfield"),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(moxfield_csv.contains("\"Collector Number\",\"Board\""));

    // The sectioned text export is accepted by the upload path and recreates the
    // same section/card/finish structure as a new deck.
    let (status, _, round_trip) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/import",
            &alice,
            json!({
                "provider": "moxfield",
                "source": null,
                "contents": moxfield_text,
                "format": "text",
                "name": "Round trip"
            }),
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "text re-import failed: {round_trip:?}"
    );
    assert_eq!(round_trip["deck"]["card_count"], 4);
    assert!(round_trip["deck"].get("cards").is_none());
    let round_trip_id = round_trip["deck"]["id"].as_i64().expect("round-trip id");
    let (status, _, round_trip_detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{round_trip_id}"), &alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(round_trip_detail["sections"].as_array().unwrap().len(), 2);
    assert_eq!(round_trip_detail["cards"].as_array().unwrap().len(), 2);
    assert_eq!(round_trip_detail["summary"]["total_cards"], 4);

    // Export ownership is the same non-oracle 404 as every other deck-scoped read.
    let (status, _, _) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/export?format=moxfield"),
            &bob,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn oversized_deck_upload_is_rejected_without_creating_a_deck() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "oversized-deck@example.com", PW).await;
    let card_id = sample_card_ids(&app, 1).await.remove(0);
    let mut csv = String::from("Quantity,Name,Scryfall ID,Categories\n");
    for index in 0..=crate::deck_import::MAX_DECK_IMPORT_ROWS {
        writeln!(csv, "1,Card {index},{card_id},Mainboard").expect("write CSV row");
    }

    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/import",
            &access,
            json!({
                "provider": "archidekt",
                "source": null,
                "contents": csv,
                "format": "csv",
                "name": "Too large"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("limit is 2000")
    );

    let (status, _, decks) = send(&app, get_with_bearer("/api/decks/mtg", &access)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(decks["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn moxfield_live_deck_import_uses_the_collection_provider_gate() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "moxfield-decks@example.com", PW).await;
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/import",
            &access,
            json!({
                "provider": "moxfield",
                "source": "https://moxfield.com/decks/4xUdq-66IEKK6X53bhUS8Q",
                "contents": null,
                "format": null,
                "name": null
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("upload")
    );

    let (_, _, list) = send(&app, get_with_bearer("/api/decks/mtg", &access)).await;
    assert!(list["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_read_only_key_can_read_but_not_write_decks() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "keydecks@example.com", PW).await;
    let deck = create_deck(&app, &access, "Keyed").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let ro = create_key(&app, &access, "read").await;

    // A read-only key can list + read decks.
    let (status, _, _) = send(&app, get_with_bearer("/api/decks/mtg", &ro)).await;
    assert_eq!(status, StatusCode::OK);

    // But a write with a read-only key is 403 (valid credential, wrong scope).
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &ro,
            json!({ "name": "should fail" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Import creates a deck, so it is a write too.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/import",
            &ro,
            json!({
                "provider": "archidekt",
                "source": null,
                "contents": "Quantity,Name,Finish,Scryfall ID,Categories\n1,X,Normal,x,Mainboard\n",
                "format": "csv",
                "name": "should fail"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // And so is a section create.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/sections"),
            &ro,
            json!({ "name": "Custom" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn sections_move_cards_and_the_last_section_cannot_be_deleted() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "sections@example.com", PW).await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let deck = create_deck(&app, &access, "Sectioned").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let s1 = deck["sections"][0]["id"].as_i64().expect("s1");
    let s2 = deck["sections"][1]["id"].as_i64().expect("s2");

    // Put the card in section 1, move it to section 2.
    let _ = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            &access,
            json!({ "quantity": 2, "foil_quantity": 0, "section_id": s1 }),
        ),
    )
    .await;
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}/move"),
            &access,
            json!({ "from_section_id": s1, "to_section_id": s2 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "move failed: {body:?}");
    let (_, _, deck) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    assert_eq!(deck["cards"][0]["section_id"], s2);

    // Delete section 2 -> its card reassigns to the fallback (still present in the deck).
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/{deck_id}/sections/{s2}"),
            &access,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, _, deck) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    assert_eq!(
        deck["cards"].as_array().expect("cards").len(),
        1,
        "card survived the delete"
    );

    // Delete every section down to the last; the last one is refused (409).
    let mut sections: Vec<i64> = deck["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_i64().unwrap())
        .collect();
    let last = sections.pop().unwrap();
    for id in sections {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "DELETE",
                &format!("/api/decks/mtg/{deck_id}/sections/{id}"),
                &access,
                json!({}),
            ),
        )
        .await;
        assert!(
            status == StatusCode::NO_CONTENT || status == StatusCode::CONFLICT,
            "unexpected section delete status: {status}"
        );
    }
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/{deck_id}/sections/{last}"),
            &access,
            json!({}),
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "the last section can't be deleted"
    );
}

#[tokio::test]
async fn folders_organise_decks_and_ungroup_on_delete() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "folders@example.com", PW).await;
    let deck = create_deck(&app, &access, "Filed").await;
    let deck_id = deck["id"].as_i64().expect("deck id");

    // Create a folder, move the deck into it.
    let (status, _, folder) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/folders",
            &access,
            json!({ "name": "EDH" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create folder failed: {folder:?}");
    let folder_id = folder["id"].as_i64().expect("folder id");

    let (status, _, moved) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/folder"),
            &access,
            json!({ "folder_id": folder_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(moved["folder_id"], folder_id);

    // The folder reports one deck.
    let (_, _, folders) = send(&app, get_with_bearer("/api/decks/mtg/folders", &access)).await;
    assert_eq!(folders["data"][0]["deck_count"], 1);

    // Deleting the folder ungroups the deck (folder_id -> null), never deletes it.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/folders/{folder_id}"),
            &access,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, deck) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "deck survived the folder delete");
    assert!(deck["folder_id"].is_null());
}

/// `n` seeded cards that are each exactly one colour, no two the same — so a test can tell
/// "these colours came from this card" apart from "these colours came from that one".
async fn sample_mono_coloured_cards(app: &Router, n: usize) -> Vec<(String, String)> {
    let (status, _, body) = send(app, get("/api/games/mtg/cards?page_size=100")).await;
    assert_eq!(status, StatusCode::OK, "listing seeded cards failed");
    let mut picked: Vec<(String, String)> = Vec::new();
    for card in body["data"].as_array().expect("cards data array") {
        let identity = card["color_identity"].as_array().expect("color_identity");
        let [colour] = identity.as_slice() else {
            continue;
        };
        let colour = colour.as_str().expect("colour letter").to_string();
        if picked.iter().any(|(_, held)| *held == colour) {
            continue;
        }
        picked.push((
            card["id"].as_str().expect("card id").to_string(),
            colour.clone(),
        ));
        if picked.len() == n {
            return picked;
        }
    }
    panic!("need {n} distinctly mono-coloured seeded cards, got {picked:?}");
}

/// Create a deck carrying a format, and return its full detail.
async fn create_deck_with_format(
    app: &TestApp,
    token: &str,
    name: &str,
    format: Option<&str>,
) -> Value {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            token,
            json!({ "name": name, "format": format }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create deck failed: {body:?}");
    body
}

/// Add a named section to a deck and return its id.
pub(super) async fn add_section(app: &TestApp, token: &str, deck_id: i64, name: &str) -> i64 {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/sections"),
            token,
            json!({ "name": name }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create section failed: {body:?}");
    body["id"].as_i64().expect("section id")
}

/// The deck list's header for one deck.
async fn listed_deck(app: &TestApp, token: &str, deck_id: i64) -> Value {
    let (status, _, body) = send(app, get_with_bearer("/api/decks/mtg", token)).await;
    assert_eq!(status, StatusCode::OK, "deck list failed: {body:?}");
    body["data"]
        .as_array()
        .expect("decks")
        .iter()
        .find(|d| d["id"] == deck_id)
        .expect("our deck is listed")
        .clone()
}

/// The colour letters in canonical WUBRG order, so a test can state an expected identity
/// without depending on which colours the catalog sample happened to hand it.
fn sorted_wubrg(colours: &[&String]) -> Vec<String> {
    ["W", "U", "B", "R", "G"]
        .iter()
        .filter(|c| colours.iter().any(|held| held.as_str() == **c))
        .map(|c| (*c).to_string())
        .collect()
}

/// The deck **list** header carries the two facets that make a shelf of decks scannable:
/// the colours it plays in and the card leading it. Both are derived, so this pins the
/// derivation end to end — including the two places it deliberately differs from a naive
/// union: a maybeboard card doesn't colour the deck, and once the command zone has a card,
/// the deck's colours are *its* colours rather than the 99's.
#[tokio::test]
async fn the_deck_list_reports_colour_identity_and_the_command_zone() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "colours@example.com", PW).await;
    let cards = sample_mono_coloured_cards(&app, 3).await;
    let [
        (boss, boss_colour),
        (spell, spell_colour),
        (maybe, maybe_colour),
    ] = cards.as_slice()
    else {
        unreachable!("sample_mono_coloured_cards returns exactly three")
    };

    let deck = create_deck_with_format(&app, &access, "Facets", Some("Commander")).await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let command_zone = section_named(&deck, "Commander")["id"]
        .as_i64()
        .expect("section id");
    let creatures = section_named(&deck, "Creatures")["id"]
        .as_i64()
        .expect("section id");
    let maybeboard = section_named(&deck, "Maybeboard")["id"]
        .as_i64()
        .expect("section id");

    // An empty deck states nothing: `null` colours (not `[]`, which would claim the deck is
    // colourless) and no commander.
    let header = listed_deck(&app, &access, deck_id).await;
    assert!(
        header["color_identity"].is_null(),
        "an unbuilt deck is not a colourless one: {header:?}"
    );
    assert_eq!(header["commanders"], json!([]));

    // With no command zone, the colours are the union over the deck proper.
    add_deck_card(&app, &access, deck_id, creatures, spell, 4).await;
    let header = listed_deck(&app, &access, deck_id).await;
    assert_eq!(header["color_identity"], json!([spell_colour]));
    assert_eq!(header["commanders"], json!([]));

    // A maybeboard card is outside the deck, so it doesn't colour it (issue #570) — the
    // same line `card_count` already draws.
    add_deck_card(&app, &access, deck_id, maybeboard, maybe, 1).await;
    let header = listed_deck(&app, &access, deck_id).await;
    assert_eq!(
        header["color_identity"],
        json!([spell_colour]),
        "a maybeboard {maybe_colour} card must not colour the deck"
    );
    assert_eq!(header["card_count"], 4);

    // Once the command zone holds a card, it defines the deck: the commander is named and
    // the deck's colours are the commander's, not the 99's.
    add_deck_card(&app, &access, deck_id, command_zone, boss, 1).await;
    let header = listed_deck(&app, &access, deck_id).await;
    assert_eq!(header["color_identity"], json!([boss_colour]));
    let commanders = header["commanders"].as_array().expect("commanders");
    assert_eq!(commanders.len(), 1);
    assert_eq!(commanders[0]["card_id"], *boss);
    assert!(
        commanders[0]["name"]
            .as_str()
            .is_some_and(|n| !n.is_empty()),
        "the commander is named for display: {commanders:?}"
    );

    // The public list is the same header, through the same seam — a shared deck and its
    // owner's copy can't advertise different colours.
    let (status, _, u) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &access,
            json!({ "username": "colourful" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let handle = u["handle"].as_str().expect("handle").to_string();
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            &access,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, list) = send(&app, get(&format!("/api/u/{handle}/decks"))).await;
    assert_eq!(status, StatusCode::OK, "public deck list failed: {list:?}");
    let public = &list["data"][0];
    assert_eq!(public["id"], deck_id);
    assert_eq!(public["color_identity"], header["color_identity"]);
    assert_eq!(public["commanders"], header["commanders"]);
}

/// The command zone only names a deck in a format that *has* one. Every deck — Modern
/// included — is seeded with a `Commander` section, so a card filed there in a 60-card
/// format must read the way the legality rules already read it: part of the deck, not its
/// commander. The sideboard is the other side of the same coin: `deck_zone` puts it beside
/// the deck, so it doesn't colour it (even though `card_count` still counts it).
#[tokio::test]
async fn a_sixty_card_format_is_not_led_by_its_seeded_commander_section() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "modern@example.com", PW).await;
    let cards = sample_mono_coloured_cards(&app, 3).await;
    let [
        (parked, parked_colour),
        (spell, spell_colour),
        (side, side_colour),
    ] = cards.as_slice()
    else {
        unreachable!("sample_mono_coloured_cards returns exactly three")
    };

    let deck = create_deck_with_format(&app, &access, "Azorius Control", Some("Modern")).await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let command_zone = section_named(&deck, "Commander")["id"]
        .as_i64()
        .expect("section id");
    let creatures = section_named(&deck, "Creatures")["id"]
        .as_i64()
        .expect("section id");
    let sideboard = add_section(&app, &access, deck_id, "Sideboard").await;

    add_deck_card(&app, &access, deck_id, creatures, spell, 4).await;
    add_deck_card(&app, &access, deck_id, command_zone, parked, 1).await;

    let header = listed_deck(&app, &access, deck_id).await;
    assert_eq!(
        header["commanders"],
        json!([]),
        "a Modern deck has no commander, whatever is filed under `Commander`"
    );
    assert_eq!(
        header["color_identity"],
        json!(sorted_wubrg(&[spell_colour, parked_colour])),
        "the parked {parked_colour} card is part of the deck, so it colours it"
    );

    // A sideboard card is beside the deck, not in it: counted, but never a colour.
    add_deck_card(&app, &access, deck_id, sideboard, side, 2).await;
    let header = listed_deck(&app, &access, deck_id).await;
    assert_eq!(
        header["color_identity"],
        json!(sorted_wubrg(&[spell_colour, parked_colour])),
        "a {side_colour} sideboard card must not colour the deck"
    );
    assert_eq!(header["card_count"], 7, "but it is still counted");

    // …and because it isn't a colour source, a deck whose *only* cards are its sideboard has
    // nothing to say rather than "colourless" — the distinction `card_count` can't express,
    // and the reason the field is nullable.
    let sideboard_only =
        create_deck_with_format(&app, &access, "Sideboard only", Some("Modern")).await;
    let sb_id = sideboard_only["id"].as_i64().expect("deck id");
    let sb_section = add_section(&app, &access, sb_id, "Sideboard").await;
    add_deck_card(&app, &access, sb_id, sb_section, side, 3).await;
    let header = listed_deck(&app, &access, sb_id).await;
    assert!(
        header["color_identity"].is_null(),
        "a sideboard-only deck must not claim to be colourless: {header:?}"
    );
    assert_eq!(header["card_count"], 3);
}

/// The zone lists the facet scans select on must never be truncated: a deck with more
/// command-zone- or sideboard-named sections than fit one query has to give the same answer,
/// only in more round trips. Both halves broke silently when those lists were capped instead
/// of chunked — a commander past the cap vanished from the list while `/legality` still named
/// it, and a sideboard past the cap coloured the deck. Section names are unique
/// case-sensitively, so `Sideboard`/`sideboard`/`SIDEBOARD` are three real sections that
/// `deck_zone` reads as one zone, which is what makes this reachable rather than theoretical.
#[tokio::test]
async fn many_same_zone_sections_do_not_truncate_the_facets() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "manysections@example.com", PW).await;
    let cards = sample_mono_coloured_cards(&app, 3).await;
    let [
        (boss, boss_colour),
        (spell, spell_colour),
        (side, side_colour),
    ] = cards.as_slice()
    else {
        unreachable!("sample_mono_coloured_cards returns exactly three")
    };

    // The commander sits in the *last* of several command-zone sections, so a rule that kept
    // only the first few would miss it entirely.
    let edh = create_deck_with_format(&app, &access, "Late commander", Some("Commander")).await;
    let edh_id = edh["id"].as_i64().expect("deck id");
    let mut last_command = section_named(&edh, "Commander")["id"]
        .as_i64()
        .expect("section id");
    for name in [
        "Commanders",
        "Command Zone",
        "Oathbreaker",
        "Signature Spell",
    ] {
        last_command = add_section(&app, &access, edh_id, name).await;
    }
    add_deck_card(&app, &access, edh_id, last_command, boss, 1).await;
    let creatures = section_named(&edh, "Creatures")["id"]
        .as_i64()
        .expect("section id");
    add_deck_card(&app, &access, edh_id, creatures, spell, 60).await;

    let header = listed_deck(&app, &access, edh_id).await;
    let commanders = header["commanders"].as_array().expect("commanders");
    assert_eq!(
        commanders.len(),
        1,
        "the commander in the 5th command-zone section is still found: {header:?}"
    );
    assert_eq!(commanders[0]["card_id"], *boss);
    assert_eq!(
        header["color_identity"],
        json!([boss_colour]),
        "and it, not the 99, colours the deck"
    );

    // The same for the exclusion half: a sideboard section past the front of the list must
    // still be kept out of the union.
    let modern = create_deck_with_format(&app, &access, "Many boards", Some("Modern")).await;
    let modern_id = modern["id"].as_i64().expect("deck id");
    let main = section_named(&modern, "Creatures")["id"]
        .as_i64()
        .expect("section id");
    add_deck_card(&app, &access, modern_id, main, spell, 4).await;
    let mut last_sideboard = 0;
    for name in [
        "Sideboard",
        "sideboard",
        "SIDEBOARD",
        "Side Board",
        "Companion",
    ] {
        last_sideboard = add_section(&app, &access, modern_id, name).await;
    }
    add_deck_card(&app, &access, modern_id, last_sideboard, side, 1).await;

    let header = listed_deck(&app, &access, modern_id).await;
    assert_eq!(
        header["color_identity"],
        json!([spell_colour]),
        "the {side_colour} card in the 5th sideboard section must not colour the deck: {header:?}"
    );
}

/// A deck built entirely from colourless cards *is* colourless — an empty list, which is a
/// different answer from the `null` an unjudgeable deck gets, and the one that earns the
/// `{C}` pip on the tile.
#[tokio::test]
async fn a_colourless_deck_reports_an_empty_colour_identity_not_null() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "eldrazi@example.com", PW).await;

    let (status, _, body) = send(&app, get("/api/games/mtg/cards?page_size=250")).await;
    assert_eq!(status, StatusCode::OK);
    let colourless = body["data"]
        .as_array()
        .expect("cards")
        .iter()
        .find(|c| c["color_identity"].as_array().is_some_and(|i| i.is_empty()))
        .map(|c| c["id"].as_str().expect("card id").to_string())
        .expect("the seeded catalog has a colourless card");

    let deck = create_deck_with_format(&app, &access, "Eldrazi Ramp", Some("Legacy")).await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let creatures = section_named(&deck, "Creatures")["id"]
        .as_i64()
        .expect("section id");
    add_deck_card(&app, &access, deck_id, creatures, &colourless, 4).await;

    let header = listed_deck(&app, &access, deck_id).await;
    assert_eq!(header["color_identity"], json!([]));
    assert_eq!(header["card_count"], 4);
}

#[tokio::test]
async fn public_sharing_requires_a_username_then_serves_a_cacheable_no_pii_view() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "sharer@example.com", PW).await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let deck = create_deck(&app, &access, "Shared Deck").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");
    let _ = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            &access,
            json!({ "quantity": 1, "foil_quantity": 0, "section_id": section_id }),
        ),
    )
    .await;

    // Enabling public without a username is a 409 (a public deck is addressed by handle).
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            &access,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // While still private, the public route 404s (no-store, never CDN-pinned).
    let (status, headers, _) = send(&app, get("/api/u/nobody-0001/decks/1")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(cache_control(&headers), Some("no-store"));

    // Set a username, then enable public.
    let (status, _, u) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &access,
            json!({ "username": "sharer" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let handle = u["handle"].as_str().expect("handle").to_string();
    let (status, _, vis) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            &access,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(vis["public"], true);

    // The public deck reads unauthenticated, CDN-cacheable, and carries no email/PII.
    let (status, headers, body) =
        send(&app, get(&format!("/api/u/{handle}/decks/{deck_id}"))).await;
    assert_eq!(status, StatusCode::OK, "public deck read failed: {body:?}");
    assert_eq!(body["id"], deck_id);
    assert_eq!(body["handle"], handle);
    assert_eq!(body["cards"].as_array().expect("cards").len(), 1);
    let cc = cache_control(&headers).unwrap_or("");
    assert!(
        cc.contains("public") && cc.contains("s-maxage"),
        "expected a public CDN cache: {cc}"
    );
    // No PII leaks through the public surface.
    let raw = body.to_string();
    assert!(
        !raw.contains("sharer@example.com"),
        "public deck leaked the owner email"
    );

    // The public deck list carries this one deck.
    let (status, _, list) = send(&app, get(&format!("/api/u/{handle}/decks"))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["data"].as_array().expect("decks").len(), 1);

    // Disable sharing -> the public read 404s again.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            &access,
            json!({ "public": false }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(&app, get(&format!("/api/u/{handle}/decks/{deck_id}"))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A user who has shared only a deck (no public collection) still has a resolvable public
/// profile (issue #391), so the profile page can list those decks — while a user with
/// nothing public stays a uniform 404 (the relaxation opens no bare-profile leak).
#[tokio::test]
async fn profile_resolves_for_a_decks_only_user() {
    let app = test_app_with_catalog().await;

    // A username'd user with nothing public: the profile 404s.
    let (access, _) = register(&app, "decksonly@example.com", PW).await;
    let (status, _, u) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &access,
            json!({ "username": "decksonly" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let handle = u["handle"].as_str().expect("handle").to_string();

    let (status, _, _) = send(&app, get(&format!("/api/u/{handle}"))).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "nothing public -> 404");

    // Create a deck and make it public — the user still has NO public collection.
    let deck = create_deck(&app, &access, "Mono-Red").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            &access,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Now the profile resolves (200) with an empty collection list — the deck alone is
    // enough for the page to render (and list the public deck via /api/u/{handle}/decks).
    let (status, _, body) = send(&app, get(&format!("/api/u/{handle}"))).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a public deck should make the profile resolve: {body:?}"
    );
    assert_eq!(body["username"], "decksonly");
    assert!(
        body["games"].as_array().expect("games array").is_empty(),
        "no public collection -> empty games"
    );

    // A different username'd user who shares nothing still 404s.
    let (other, _) = register(&app, "nothing@example.com", PW).await;
    let (status, _, u2) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &other,
            json!({ "username": "nothing" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let other_handle = u2["handle"].as_str().expect("handle").to_string();
    let (status, _, _) = send(&app, get(&format!("/api/u/{other_handle}"))).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "still nothing public -> 404");
}

#[tokio::test]
async fn a_blank_deck_name_is_rejected() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "blank@example.com", PW).await;
    let (status, _, _) = send(
        &app,
        json_with_bearer("POST", "/api/decks/mtg", &access, json!({ "name": "   " })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_foreign_section_id_cannot_smuggle_a_card_into_a_deck() {
    // The card write/move handlers take a section_id from the body; load_section must gate
    // it to the target deck, so a section belonging to *another* deck (even the caller's own)
    // is a 404 — a card can't be filed into a section that isn't the deck's.
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "smuggle@example.com", PW).await;
    let card = sample_card_ids(&app, 1).await.remove(0);

    let deck_a = create_deck(&app, &access, "A").await;
    let deck_b = create_deck(&app, &access, "B").await;
    let a_id = deck_a["id"].as_i64().expect("a id");
    let a_section = deck_a["sections"][0]["id"].as_i64().expect("a section");
    let b_section = deck_b["sections"][0]["id"].as_i64().expect("b section");

    // Writing to deck A with deck B's section id is 404.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{a_id}/cards/{card}"),
            &access,
            json!({ "quantity": 1, "foil_quantity": 0, "section_id": b_section }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Legitimately add to A, then a move naming B's section is 404 too.
    let _ = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{a_id}/cards/{card}"),
            &access,
            json!({ "quantity": 1, "foil_quantity": 0, "section_id": a_section }),
        ),
    )
    .await;
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{a_id}/cards/{card}/move"),
            &access,
            json!({ "from_section_id": a_section, "to_section_id": b_section }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_folder_is_isolated_to_its_owner() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "alice-folder@example.com", PW).await;
    let (bob, _) = register(&app, "bob-folder@example.com", PW).await;

    let (status, _, folder) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/folders",
            &alice,
            json!({ "name": "Alice EDH" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let folder_id = folder["id"].as_i64().expect("folder id");

    // Bob can't file a new deck under Alice's folder (404 on the folder ref)...
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &bob,
            json!({ "name": "Bob's", "folder_id": folder_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // ...nor rename or delete it...
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/folders/{folder_id}"),
            &bob,
            json!({ "name": "hijacked" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/folders/{folder_id}"),
            &bob,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // ...nor move his own deck into it.
    let bob_deck = create_deck(&app, &bob, "Bob's deck").await;
    let bob_deck_id = bob_deck["id"].as_i64().expect("bob deck id");
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{bob_deck_id}/folder"),
            &bob,
            json!({ "folder_id": folder_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Alice's folder is untouched.
    let (_, _, folders) = send(&app, get_with_bearer("/api/decks/mtg/folders", &alice)).await;
    assert_eq!(folders["data"].as_array().expect("folders").len(), 1);
    assert_eq!(folders["data"][0]["name"], "Alice EDH");
}

#[tokio::test]
async fn a_public_deck_is_not_readable_under_another_users_handle() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "alice-pub@example.com", PW).await;
    let (bob, _) = register(&app, "bob-pub@example.com", PW).await;

    let (_, _, au) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &alice,
            json!({ "username": "alicepub" }),
        ),
    )
    .await;
    let alice_handle = au["handle"].as_str().expect("alice handle").to_string();
    let (_, _, bu) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &bob,
            json!({ "username": "bobpub" }),
        ),
    )
    .await;
    let bob_handle = bu["handle"].as_str().expect("bob handle").to_string();

    let alice_deck = create_deck(&app, &alice, "Alice public").await;
    let alice_deck_id = alice_deck["id"].as_i64().expect("alice deck id");
    let _ = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{alice_deck_id}/visibility"),
            &alice,
            json!({ "public": true }),
        ),
    )
    .await;
    // Bob also publishes one, so his handle resolves to a user with a public deck.
    let bob_deck = create_deck(&app, &bob, "Bob public").await;
    let bob_deck_id = bob_deck["id"].as_i64().expect("bob deck id");
    let _ = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{bob_deck_id}/visibility"),
            &bob,
            json!({ "public": true }),
        ),
    )
    .await;

    // Alice's public deck reads under Alice's handle, but NOT under Bob's (the lookup is
    // scoped to the handle's user, so a deck id can't be read across handles).
    let (status, _, _) = send(
        &app,
        get(&format!("/api/u/{alice_handle}/decks/{alice_deck_id}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(
        &app,
        get(&format!("/api/u/{bob_handle}/decks/{alice_deck_id}")),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // An unknown handle and a valid-handle-miss return the SAME 404 body (no username
    // enumeration oracle).
    let (s1, _, b1) = send(&app, get("/api/u/nobody-9999/decks/1")).await;
    let (s2, _, b2) = send(
        &app,
        get(&format!("/api/u/{bob_handle}/decks/{alice_deck_id}")),
    )
    .await;
    assert_eq!(s1, StatusCode::NOT_FOUND);
    assert_eq!(s2, StatusCode::NOT_FOUND);
    assert_eq!(
        b1["error"], b2["error"],
        "unknown-handle and valid-handle-miss must be indistinguishable"
    );
}

/// Set the caller's absolute owned count for a card in the collection (issue #499 setup).
pub(super) async fn own_card(app: &TestApp, token: &str, card: &str, quantity: i64) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/collection/mtg/cards/{card}"),
            token,
            json!({ "quantity": quantity, "foil_quantity": 0 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "own card failed: {body:?}");
}

/// Put `quantity` copies of a card into a deck section.
pub(super) async fn add_deck_card(
    app: &TestApp,
    token: &str,
    deck_id: i64,
    section_id: i64,
    card: &str,
    quantity: i64,
) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            token,
            json!({ "quantity": quantity, "foil_quantity": 0, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "add deck card failed: {body:?}");
}

/// Find the needed-cards entry for a given card external id, if present.
fn needed_entry<'a>(body: &'a Value, card_id: &str) -> Option<&'a Value> {
    body["data"]
        .as_array()
        .expect("needed data array")
        .iter()
        .find(|entry| entry["card"]["id"] == card_id)
}

#[tokio::test]
async fn needed_cards_sums_demand_across_decks_and_subtracts_the_collection() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "needy@example.com", PW).await;

    // Two catalog cards with distinct gameplay identities (distinct names => distinct
    // oracle groups), so the "any printing" aggregation keeps them separate.
    let (_, _, catalog) = send(&app, get("/api/games/mtg/cards?page_size=25")).await;
    let cards = catalog["data"].as_array().expect("catalog cards");
    let shared = cards[0].clone();
    let shared_id = shared["id"].as_str().expect("shared id").to_string();
    let solo = cards
        .iter()
        .find(|c| c["name"] != shared["name"])
        .expect("a second distinctly-named card");
    let solo_id = solo["id"].as_str().expect("solo id").to_string();

    // Two decks each want one copy of `shared`; deck A also wants two of `solo`.
    let deck_a = create_deck(&app, &access, "Needy A").await;
    let deck_b = create_deck(&app, &access, "Needy B").await;
    let a_id = deck_a["id"].as_i64().expect("a id");
    let b_id = deck_b["id"].as_i64().expect("b id");
    let a_section = deck_a["sections"][0]["id"].as_i64().expect("a section");
    let b_section = deck_b["sections"][0]["id"].as_i64().expect("b section");
    add_deck_card(&app, &access, a_id, a_section, &shared_id, 1).await;
    add_deck_card(&app, &access, b_id, b_section, &shared_id, 1).await;
    add_deck_card(&app, &access, a_id, a_section, &solo_id, 2).await;

    // Own one copy of `shared` and none of `solo`.
    own_card(&app, &access, &shared_id, 1).await;

    let (status, headers, body) =
        send(&app, get_with_bearer("/api/decks/mtg/needed", &access)).await;
    assert_eq!(status, StatusCode::OK, "needed failed: {body:?}");
    // Per-user data: never shared-cached.
    assert_eq!(cache_control(&headers), Some("no-store"));

    // `shared`: wanted twice (once per deck), owned once => need one more, from both decks.
    let shared_entry = needed_entry(&body, &shared_id).expect("shared card is needed");
    assert_eq!(shared_entry["required"], 2);
    assert_eq!(shared_entry["owned"], 1);
    assert_eq!(shared_entry["needed"], 1);
    let decks = shared_entry["decks"].as_array().expect("affected decks");
    assert_eq!(decks.len(), 2, "both decks want the shared card");
    let names: Vec<&str> = decks.iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        vec!["Needy A", "Needy B"],
        "decks are listed by name"
    );

    // `solo`: wanted twice by deck A, owned none => need two, from one deck.
    let solo_entry = needed_entry(&body, &solo_id).expect("solo card is needed");
    assert_eq!(solo_entry["required"], 2);
    assert_eq!(solo_entry["owned"], 0);
    assert_eq!(solo_entry["needed"], 2);
    assert_eq!(solo_entry["decks"].as_array().unwrap().len(), 1);

    // Owning enough of `shared` drops it from the list; `solo` remains short.
    own_card(&app, &access, &shared_id, 2).await;
    let (_, _, body) = send(&app, get_with_bearer("/api/decks/mtg/needed", &access)).await;
    assert!(
        needed_entry(&body, &shared_id).is_none(),
        "a fully-owned card is not needed"
    );
    assert!(
        needed_entry(&body, &solo_id).is_some(),
        "the still-short card stays listed"
    );
}

#[tokio::test]
async fn needed_cards_printing_mode_reports_the_exact_missing_printing() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "printing-need@example.com", PW).await;

    // The dummy catalog's reprint pair: two printings of one gameplay card.
    let (status, _, printings) = send(
        &app,
        get("/api/games/mtg/cards?name=Dummy%20Reprinted%20Relic&page_size=10"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let printings = printings["data"].as_array().expect("printings");
    assert_eq!(printings.len(), 2, "expected a reprint pair");
    let wanted = printings[0]["id"]
        .as_str()
        .expect("wanted printing")
        .to_string();
    let owned = printings[1]["id"]
        .as_str()
        .expect("owned printing")
        .to_string();

    // A deck wants two of printing A; the collection holds one of printing B (same card).
    let deck = create_deck(&app, &access, "Reprint deck").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");
    add_deck_card(&app, &access, deck_id, section_id, &wanted, 2).await;
    own_card(&app, &access, &owned, 1).await;

    // `card` mode: any printing counts, so owning one (of B) covers one of the two wanted.
    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/decks/mtg/needed?mode=card", &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let card_entry = needed_entry(&body, &wanted).expect("the card is needed in card mode");
    assert_eq!(card_entry["required"], 2);
    assert_eq!(card_entry["owned"], 1, "the other printing counts as owned");
    assert_eq!(card_entry["needed"], 1);
    // The owned printing isn't wanted, so it never appears.
    assert!(needed_entry(&body, &owned).is_none());

    // `printing` mode: only printing B is owned, so all two of printing A are still short.
    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/decks/mtg/needed?mode=printing", &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let printing_entry =
        needed_entry(&body, &wanted).expect("the exact printing is needed in printing mode");
    assert_eq!(printing_entry["required"], 2);
    assert_eq!(
        printing_entry["owned"], 0,
        "the other printing does not count"
    );
    assert_eq!(printing_entry["needed"], 2);
    assert!(needed_entry(&body, &owned).is_none());
}

/// `GET …/needed/buy-list` (issue #292's deck half) answers the very shortfall `…/needed`
/// reports, as bulk-buy rows: the same cards, `needed` as the quantity, the printing's
/// TCGplayer id on the row, never a sealed product; the same `deck_id` scope and the same
/// ownership gate (a foreign deck is a 404); per-user, so unauthenticated is a 401 no-store.
#[tokio::test]
async fn needed_buy_list_carries_the_shortfall_as_bulk_buy_rows() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "needy-buyer@example.com", PW).await;
    let (other, _) = register(&app, "other-buyer@example.com", PW).await;

    let (_, _, catalog) = send(&app, get("/api/games/mtg/cards?page_size=25")).await;
    let cards = catalog["data"].as_array().expect("catalog cards");
    let wanted = cards[0]["id"].as_str().expect("id").to_string();
    let covered = cards
        .iter()
        .find(|c| c["name"] != cards[0]["name"])
        .expect("a second card")["id"]
        .as_str()
        .expect("id")
        .to_string();

    // A deck wants three of one card and one of another; the collection covers the second.
    let deck = create_deck(&app, &access, "Buy list deck").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");
    add_deck_card(&app, &access, deck_id, section_id, &wanted, 3).await;
    add_deck_card(&app, &access, deck_id, section_id, &covered, 1).await;
    own_card(&app, &access, &covered, 1).await;

    let (status, headers, body) = send(
        &app,
        get_with_bearer("/api/decks/mtg/needed/buy-list", &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    let rows = body["cards"].as_array().expect("cards array");
    assert_eq!(rows.len(), 1, "only the short card: {body:?}");
    assert_eq!(rows[0]["card_id"], wanted);
    assert_eq!(rows[0]["quantity"], 3);
    assert_eq!(rows[0]["foil_quantity"], 0);
    assert!(
        rows[0]["tcgplayer_id"].is_i64(),
        "the TCGplayer id rides the row: {body:?}"
    );
    assert_eq!(body["products"], json!([]));
    assert_eq!(body["total_cards"], 1);
    assert_eq!(body["truncated"], false);

    // The rows are the needed list's, count for count.
    let (_, _, needed) = send(&app, get_with_bearer("/api/decks/mtg/needed", &access)).await;
    let entry = needed_entry(&needed, &wanted).expect("the card is needed");
    assert_eq!(entry["needed"], rows[0]["quantity"]);

    // Scoped to the deck: the same row; scoped to someone else's deck: a 404, like every
    // deck route.
    let (status, _, scoped) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/needed/buy-list?deck_id={deck_id}"),
            &access,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{scoped:?}");
    assert_eq!(scoped["cards"][0]["card_id"], wanted);
    let (status, _, _) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/needed/buy-list?deck_id={deck_id}"),
            &other,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Another account's shopping list is empty, never this one.
    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/decks/mtg/needed/buy-list", &other),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["cards"], json!([]));

    // Unauthenticated -> 401, no-store.
    let (status, headers, _) = send(&app, get("/api/decks/mtg/needed/buy-list")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));
}

#[tokio::test]
async fn needed_cards_require_authentication_and_a_read_only_key_may_read() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "needed-auth@example.com", PW).await;

    // Unauthenticated -> 401, no-store.
    let (status, headers, _) = send(&app, get("/api/decks/mtg/needed")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));

    // A read-only key may read it (it's a read, taking AuthUser not WritableUser).
    let ro = create_key(&app, &access, "read").await;
    let (status, _, body) = send(&app, get_with_bearer("/api/decks/mtg/needed", &ro)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "read-only key read failed: {body:?}"
    );
    assert!(
        body["data"].as_array().expect("data array").is_empty(),
        "a user with no decks needs nothing"
    );

    // An unknown game is a 404.
    let (status, _, _) = send(&app, get_with_bearer("/api/decks/nope/needed", &access)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Put `quantity` regular + `foil_quantity` foil copies of a card into a deck section.
async fn add_deck_card_finishes(
    app: &TestApp,
    token: &str,
    deck_id: i64,
    section_id: i64,
    card: &str,
    quantity: i64,
    foil_quantity: i64,
) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            token,
            json!({ "quantity": quantity, "foil_quantity": foil_quantity, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "add deck card failed: {body:?}");
}

/// A catalog price string as cents, for expectations computed from the same payload a
/// client sees.
fn cents(price: &Value) -> i64 {
    let dollars: f64 = price.as_str().expect("a price").parse().expect("a decimal");
    (dollars * 100.0).round() as i64
}

/// Scoped to one deck (`?deck_id=`, issue #675), the list names what *that* deck still
/// needs — but as its share of the shortfall across **every** deck, so a copy two decks
/// share is never claimed as owned by both. `required` becomes that deck's demand; `owned`,
/// `decks`, and the supply stay game-wide; a card only the other decks want is absent.
#[tokio::test]
async fn needed_cards_scoped_to_a_deck_share_the_cross_deck_shortfall() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "scoped-need@example.com", PW).await;

    let (_, _, catalog) = send(&app, get("/api/games/mtg/cards?page_size=25")).await;
    let cards = catalog["data"].as_array().expect("catalog cards");
    let shared = cards[0].clone();
    let shared_id = shared["id"].as_str().expect("shared id").to_string();
    let solo = cards
        .iter()
        .find(|c| c["name"] != shared["name"])
        .expect("a second distinctly-named card");
    let solo_id = solo["id"].as_str().expect("solo id").to_string();

    // Two decks each want one `shared`; deck A also wants two `solo`. One `shared` owned.
    let deck_a = create_deck(&app, &access, "Scoped A").await;
    let deck_b = create_deck(&app, &access, "Scoped B").await;
    let a_id = deck_a["id"].as_i64().expect("a id");
    let b_id = deck_b["id"].as_i64().expect("b id");
    let a_section = deck_a["sections"][0]["id"].as_i64().expect("a section");
    let b_section = deck_b["sections"][0]["id"].as_i64().expect("b section");
    add_deck_card(&app, &access, a_id, a_section, &shared_id, 1).await;
    add_deck_card(&app, &access, b_id, b_section, &shared_id, 1).await;
    add_deck_card(&app, &access, a_id, a_section, &solo_id, 2).await;
    own_card(&app, &access, &shared_id, 1).await;

    // Deck A: both cards, `shared` as its one-copy share of the one-copy shortfall.
    let (status, headers, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={a_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "scoped needed failed: {body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(body["deck"]["id"], a_id, "the scope is echoed back");
    assert_eq!(body["deck"]["name"], "Scoped A");
    let shared_entry = needed_entry(&body, &shared_id).expect("shared is needed by A");
    assert_eq!(shared_entry["required"], 1, "what THIS deck wants");
    assert_eq!(
        shared_entry["owned"], 1,
        "the collection's count, game-wide"
    );
    assert_eq!(shared_entry["needed"], 1);
    assert_eq!(
        shared_entry["decks"].as_array().expect("decks").len(),
        2,
        "every deck wanting the card is still named"
    );
    let solo_entry = needed_entry(&body, &solo_id).expect("solo is needed by A");
    assert_eq!(solo_entry["required"], 2);
    assert_eq!(solo_entry["needed"], 2);
    assert_eq!(body["totals"]["cards"], 2);
    assert_eq!(body["totals"]["copies"], 3);

    // Deck B: the same one `shared` — the owned copy is not B's just because A was listed
    // first — and no `solo`, which only A wants.
    let (status, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={b_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["deck"]["name"], "Scoped B");
    let shared_entry = needed_entry(&body, &shared_id).expect("shared is needed by B too");
    assert_eq!(shared_entry["required"], 1);
    assert_eq!(shared_entry["needed"], 1);
    assert!(
        needed_entry(&body, &solo_id).is_none(),
        "a card only another deck wants is not on this deck's list"
    );
    assert_eq!(body["totals"]["cards"], 1);

    // The game-wide list is unchanged by the scope's existence, and unscoped (`deck: null`).
    let (_, _, body) = send(&app, get_with_bearer("/api/decks/mtg/needed", &access)).await;
    assert!(body["deck"].is_null());
    assert_eq!(
        needed_entry(&body, &shared_id).expect("shared")["required"],
        2
    );
    assert_eq!(body["totals"]["copies"], 3);

    // Owning a second `shared` covers both decks: it leaves every list.
    own_card(&app, &access, &shared_id, 2).await;
    let (_, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={b_id}"), &access),
    )
    .await;
    assert!(needed_entry(&body, &shared_id).is_none());
    assert_eq!(body["totals"]["cards"], 0);
    assert!(
        body["totals"]["held_usd"].is_null(),
        "an empty list prices nothing"
    );

    // A deck wanting more of a card than the whole shortfall is capped at the shortfall:
    // deck A wants 3 `solo`, deck B 1, one owned -> shortfall 3, A's share 3, B's share 1.
    add_deck_card(&app, &access, a_id, a_section, &solo_id, 3).await;
    add_deck_card(&app, &access, b_id, b_section, &solo_id, 1).await;
    own_card(&app, &access, &solo_id, 1).await;
    let (_, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={a_id}"), &access),
    )
    .await;
    assert_eq!(needed_entry(&body, &solo_id).expect("solo")["needed"], 3);
    let (_, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={b_id}"), &access),
    )
    .await;
    assert_eq!(needed_entry(&body, &solo_id).expect("solo")["needed"], 1);
}

/// `?deck_id=` goes through the same ownership gate as every deck route: another user's
/// deck, or no deck at all, is a **404** — never a 403, and never a silently game-wide list.
#[tokio::test]
async fn needed_cards_scoped_to_a_foreign_or_missing_deck_is_a_404() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "scoped-alice@example.com", PW).await;
    let (bob, _) = register(&app, "scoped-bob@example.com", PW).await;
    let cards = sample_card_ids(&app, 1).await;

    let bobs = create_deck(&app, &bob, "Bob's").await;
    let bobs_id = bobs["id"].as_i64().expect("deck id");
    let bobs_section = bobs["sections"][0]["id"].as_i64().expect("section");
    add_deck_card(&app, &bob, bobs_id, bobs_section, &cards[0], 1).await;

    // Alice, with no decks at all: Bob's id is a 404, not an empty list.
    let (status, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={bobs_id}"), &alice),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "foreign deck leaked: {body:?}"
    );
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/decks/mtg/needed?deck_id=999999", &alice),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Bob's own scope works, and a read-only key may read it.
    let ro = create_key(&app, &bob, "read").await;
    let (status, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={bobs_id}"), &ro),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["totals"]["copies"], 1);
}

/// The shopping list is priced two ways (issue #675): `held_usd` charges the shortfall at
/// the printings and finishes the decks hold it in — the deck's own per-copy price — and
/// `cheapest_usd` at the card's cheapest printing anywhere in the catalog. Both fold through
/// the shared cents path, so they add up exactly, and both are **null** — never `"0.00"` —
/// for a card with no price, with the totals counting those entries.
#[tokio::test]
async fn needed_cards_are_priced_as_held_and_at_the_cheapest_printing() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "priced-need@example.com", PW).await;

    // The reprint pair: two printings of one card at different prices.
    let (_, _, printings) = send(
        &app,
        get("/api/games/mtg/cards?name=Dummy%20Reprinted%20Relic&page_size=10"),
    )
    .await;
    let printings = printings["data"].as_array().expect("printings");
    assert_eq!(printings.len(), 2, "expected a reprint pair");
    let (dear, cheap) =
        if cents(&printings[0]["prices"]["usd"]) > cents(&printings[1]["prices"]["usd"]) {
            (&printings[0], &printings[1])
        } else {
            (&printings[1], &printings[0])
        };
    let dear_id = dear["id"].as_str().expect("dear id").to_string();
    let dear_usd = cents(&dear["prices"]["usd"]);
    let dear_foil = cents(&dear["prices"]["usd_foil"]);
    // The identity's floor: the lower finish of either printing.
    let floor = [dear, cheap]
        .iter()
        .flat_map(|p| [cents(&p["prices"]["usd"]), cents(&p["prices"]["usd_foil"])])
        .min()
        .expect("a floor");
    assert!(floor < dear_usd, "the pair must offer a cheaper printing");

    // An unpriced card: the token set carries no prices at all.
    let (_, _, tokens) = send(&app, get("/api/games/mtg/sets/tdmb/cards?page_size=1")).await;
    let token = &tokens["data"][0];
    assert!(token["prices"]["usd"].is_null() && token["prices"]["usd_foil"].is_null());
    let token_id = token["id"].as_str().expect("token id").to_string();

    // The deck wants 2 regular + 1 foil of the dear printing (nothing owned), and 1 token.
    let deck = create_deck(&app, &access, "Priced").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section = deck["sections"][0]["id"].as_i64().expect("section");
    add_deck_card_finishes(&app, &access, deck_id, section, &dear_id, 2, 1).await;
    add_deck_card(&app, &access, deck_id, section, &token_id, 1).await;

    let (status, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={deck_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // Held: 3 copies at the deck's per-copy price (2 × usd + 1 × usd_foil) / 3 — i.e. the
    // deck's own valuation of its demand, since all three are missing.
    let relic = needed_entry(&body, &dear_id).expect("the relic is needed");
    assert_eq!(relic["needed"], 3);
    let held_expected = 2 * dear_usd + dear_foil;
    assert_eq!(cents(&relic["held_usd"]), held_expected, "{relic:?}");
    // Cheapest: 3 copies at the identity's floor — the OTHER printing's price.
    assert_eq!(cents(&relic["cheapest_usd"]), 3 * floor, "{relic:?}");

    // The token: unpriced both ways, never "0.00".
    let token_entry = needed_entry(&body, &token_id).expect("the token is needed");
    assert!(token_entry["held_usd"].is_null(), "{token_entry:?}");
    assert!(token_entry["cheapest_usd"].is_null(), "{token_entry:?}");

    // Totals: the priced entry's numbers, with the unpriced one counted as such.
    let totals = &body["totals"];
    assert_eq!(totals["cards"], 2);
    assert_eq!(totals["copies"], 4);
    assert_eq!(cents(&totals["held_usd"]), held_expected);
    assert_eq!(totals["held_unpriced_cards"], 1);
    assert_eq!(cents(&totals["cheapest_usd"]), 3 * floor);
    assert_eq!(totals["cheapest_unpriced_cards"], 1);

    // Owning one copy prices the two still missing at the same per-copy rate: the per-copy
    // held price is (2 × usd + usd_foil) / 3, charged twice, to the nearest cent.
    own_card(&app, &access, &dear_id, 1).await;
    let (_, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={deck_id}"), &access),
    )
    .await;
    let relic = needed_entry(&body, &dear_id).expect("still short");
    assert_eq!(relic["needed"], 2);
    let per_copy_twice = (2 * held_expected * 2 + 3) / (3 * 2);
    assert_eq!(cents(&relic["held_usd"]), per_copy_twice, "{relic:?}");
    assert_eq!(cents(&relic["cheapest_usd"]), 2 * floor);

    // Only the token left: a list with nothing priced has null totals, not "0.00".
    own_card(&app, &access, &dear_id, 3).await;
    let (_, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/needed?deck_id={deck_id}"), &access),
    )
    .await;
    assert_eq!(body["totals"]["cards"], 1);
    assert!(body["totals"]["held_usd"].is_null());
    assert!(body["totals"]["cheapest_usd"].is_null());
    assert_eq!(body["totals"]["held_unpriced_cards"], 1);
}

/// Give the token's user a username and make `deck_id` public; returns the owner's handle.
async fn publish_deck(app: &TestApp, access: &str, username: &str, deck_id: i64) -> String {
    let (status, _, u) = send(
        app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            access,
            json!({ "username": username }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "set username failed: {u:?}");
    let handle = u["handle"].as_str().expect("handle").to_string();
    let (status, _, _) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            access,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "enabling public sharing failed");
    handle
}

#[tokio::test]
async fn a_public_deck_can_be_copied_into_your_own_decks() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "copysource@example.com", PW).await;
    let cards = sample_card_ids(&app, 2).await;

    // Alice builds a deck: card A (3 regular + 1 foil), card B (2 regular), in one section.
    let deck = create_deck(&app, &alice, "Alice's Brew").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");
    for (card, qty, foil) in [(&cards[0], 3, 1), (&cards[1], 2, 0)] {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "PUT",
                &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
                &alice,
                json!({ "quantity": qty, "foil_quantity": foil, "section_id": section_id }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let handle = publish_deck(&app, &alice, "alice", deck_id).await;

    // Bob copies Alice's public deck into his own decks.
    let (bob, _) = register(&app, "copytarget@example.com", PW).await;
    let (status, headers, copy) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/u/{handle}/decks/{deck_id}/copy"),
            &bob,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "copy failed: {copy:?}");
    // Per-user write: never shared-cached.
    assert_eq!(cache_control(&headers), Some("no-store"));

    // The copy is a brand-new, private deck (a different id), named "(copy)", same 6 copies.
    let copy_id = copy["id"].as_i64().expect("copy id");
    assert_ne!(copy_id, deck_id, "the copy must be a new deck");
    assert_eq!(copy["is_public"], false, "a copy starts private");
    assert!(
        copy["name"].as_str().expect("name").ends_with("(copy)"),
        "the copy name should be suffixed: {:?}",
        copy["name"]
    );
    assert_eq!(copy["cards"].as_array().expect("cards").len(), 2);
    assert_eq!(copy["summary"]["total_cards"], 6);

    // The counts (regular + foil) carried across verbatim.
    let entry = copy["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["card"]["id"] == cards[0].as_str())
        .expect("copied card A");
    assert_eq!(entry["quantity"], 3);
    assert_eq!(entry["foil_quantity"], 1);

    // The copy is really Bob's: he can read it back through the authenticated route, and it
    // shows up in his deck list.
    let (status, _, mine) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{copy_id}"), &bob),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "bob cannot read his copy: {mine:?}");
    let (status, _, list) = send(&app, get_with_bearer("/api/decks/mtg", &bob)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["data"].as_array().expect("decks").len(), 1);

    // Alice's original is untouched: still exactly one deck, still public.
    let (status, _, alice_list) = send(&app, get_with_bearer("/api/decks/mtg", &alice)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(alice_list["data"].as_array().expect("decks").len(), 1);
    assert_eq!(alice_list["data"][0]["id"], deck_id);
}

#[tokio::test]
async fn copying_a_deck_requires_a_writable_credential_and_a_public_source() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "copyauth-src@example.com", PW).await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let deck = create_deck(&app, &alice, "Guarded Brew").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            &alice,
            json!({ "quantity": 1, "foil_quantity": 0, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (bob, _) = register(&app, "copyauth-dst@example.com", PW).await;

    // While Alice's deck is still private, nobody can copy it: a uniform 404 (no existence
    // oracle), the same body whether the handle is unknown or the deck is merely private.
    let (status, headers, private_miss) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/u/nobody-0001/decks/{deck_id}/copy"),
            &bob,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(cache_control(&headers), Some("no-store"));

    // Now publish it, so it's a valid, copyable source for the credential checks below.
    let handle = publish_deck(&app, &alice, "guardian", deck_id).await;
    let uri = format!("/api/u/{handle}/decks/{deck_id}/copy");

    // Unauthenticated -> 401, no-store (a write, never shared-cached).
    let (status, headers, _) = send(&app, json_post(&uri, json!({}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));

    // A read-only API key is a valid credential but the wrong scope -> 403.
    let ro = create_key(&app, &bob, "read").await;
    let (status, _, _) = send(&app, json_with_bearer("POST", &uri, &ro, json!({}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A private source (Alice disables sharing) 404s again, matching the unknown-handle body.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            &alice,
            json!({ "public": false }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, now_private) =
        send(&app, json_with_bearer("POST", &uri, &bob, json!({}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(now_private["error"], private_miss["error"]);
}

/// Find a section by name in a deck detail body.
fn section_named<'a>(deck: &'a Value, name: &str) -> &'a Value {
    deck["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .find(|section| section["name"] == name)
        .unwrap_or_else(|| panic!("deck has no section named {name}"))
}

/// A maybeboard section (issue #570) still holds and returns its cards, but every reader that
/// answers "what is this deck" skips it: the detail `summary`, the list's `card_count`, and
/// the cross-deck needed list. The split is driven by the section's `is_maybeboard` column,
/// not its name, so flipping the flag moves the cards in or out with no card writes at all.
#[tokio::test]
async fn a_maybeboard_section_is_kept_out_of_the_decks_own_totals() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "maybeboarder@example.com", PW).await;
    let cards = sample_card_ids(&app, 2).await;
    let (played, considered) = (&cards[0], &cards[1]);

    let deck = create_deck(&app, &access, "Maybe pile").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    // Only the seeded `Maybeboard` starts flagged; the type buckets are part of the deck.
    let maybeboard_id = section_named(&deck, "Maybeboard")["id"]
        .as_i64()
        .expect("maybeboard id");
    assert_eq!(section_named(&deck, "Maybeboard")["is_maybeboard"], true);
    assert_eq!(section_named(&deck, "Creatures")["is_maybeboard"], false);
    let creatures_id = section_named(&deck, "Creatures")["id"]
        .as_i64()
        .expect("creatures id");

    add_deck_card(&app, &access, deck_id, creatures_id, played, 2).await;
    add_deck_card(&app, &access, deck_id, maybeboard_id, considered, 3).await;

    // The detail returns BOTH cards (the maybeboard is shown, just not counted), with the
    // copies split across the two summaries.
    let (status, _, detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["cards"].as_array().expect("cards").len(), 2);
    assert_eq!(detail["summary"]["total_cards"], 2);
    assert_eq!(detail["maybeboard_summary"]["total_cards"], 3);

    // The list's card_count must agree with the deck page's own header, so it excludes the
    // maybeboard too.
    let (status, _, list) = send(&app, get_with_bearer("/api/decks/mtg", &access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["data"][0]["card_count"], 2);

    // A card you're only considering is not a card you need to buy.
    let (status, _, needed) = send(&app, get_with_bearer("/api/decks/mtg/needed", &access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        needed_entry(&needed, played).expect("played card")["needed"],
        2
    );
    assert!(
        needed_entry(&needed, considered).is_none(),
        "a maybeboard card must not appear in the needed list: {needed:?}"
    );

    // Flipping the flag off promotes the whole section into the deck — no card writes.
    let (status, _, updated) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/sections/{maybeboard_id}"),
            &access,
            json!({ "is_maybeboard": false }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "section update failed: {updated:?}");
    assert_eq!(updated["is_maybeboard"], false);
    assert_eq!(updated["name"], "Maybeboard", "the name must be untouched");

    let (_, _, detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    assert_eq!(detail["summary"]["total_cards"], 5);
    assert_eq!(detail["maybeboard_summary"]["total_cards"], 0);
    let (_, _, needed) = send(&app, get_with_bearer("/api/decks/mtg/needed", &access)).await;
    assert_eq!(
        needed_entry(&needed, considered).expect("promoted card")["needed"],
        3,
        "promoting the section makes its cards needed"
    );
}

/// A custom section can be created as a maybeboard, and the flag survives a public copy
/// (issue #570) — a copied deck must describe itself the same way the original did.
#[tokio::test]
async fn a_custom_maybeboard_section_is_created_and_survives_a_copy() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "alice-maybe@example.com", PW).await;
    let (bob, _) = register(&app, "bob-maybe@example.com", PW).await;

    let deck = create_deck(&app, &alice, "Cuts").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let (status, _, section) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/sections"),
            &alice,
            json!({ "name": "Cut candidates", "is_maybeboard": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create section failed: {section:?}");
    assert_eq!(section["is_maybeboard"], true);
    // Omitting the field keeps a section part of the deck.
    let (status, _, plain) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/sections"),
            &alice,
            json!({ "name": "Wincons" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create section failed: {plain:?}");
    assert_eq!(plain["is_maybeboard"], false);

    let handle = publish_deck(&app, &alice, "alicemaybe", deck_id).await;
    let (status, _, copy) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/u/{handle}/decks/{deck_id}/copy"),
            &bob,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "copy failed: {copy:?}");
    assert_eq!(
        section_named(&copy, "Cut candidates")["is_maybeboard"],
        true
    );
    assert_eq!(section_named(&copy, "Wincons")["is_maybeboard"], false);
    assert_eq!(section_named(&copy, "Maybeboard")["is_maybeboard"], true);
}

/// A provider's maybeboard board arrives as a *flagged* section, not merely one named
/// "Maybeboard" (issue #570), so an imported deck's card count matches what the source site
/// showed. Explicit sections a provider names anything else stay part of the deck.
#[tokio::test]
async fn an_imported_maybeboard_board_lands_as_a_flagged_section() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "importer-maybe@example.com", PW).await;
    let cards = sample_card_ids(&app, 2).await;

    let csv = format!(
        "Quantity,Name,Finish,Scryfall ID,Categories\n\
         2,,Normal,{played},Ramp\n\
         3,,Normal,{considered},Maybeboard\n",
        played = cards[0],
        considered = cards[1],
    );
    let (status, _, imported) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/import",
            &access,
            json!({
                "provider": "archidekt",
                "source": null,
                "contents": csv,
                "format": "csv",
                "name": "Imported with a maybeboard"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "deck import failed: {imported:?}");
    // The lightweight header already reports the deck proper, not every imported row.
    assert_eq!(imported["deck"]["card_count"], 2);

    let deck_id = imported["deck"]["id"].as_i64().expect("deck id");
    let (status, _, detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(section_named(&detail, "Maybeboard")["is_maybeboard"], true);
    assert_eq!(section_named(&detail, "Ramp")["is_maybeboard"], false);
    assert_eq!(detail["summary"]["total_cards"], 2);
    assert_eq!(detail["maybeboard_summary"]["total_cards"], 3);
}

/// The card page's "in your decks" lookup (`/api/decks/{game}/containing/{id}`): scoped to
/// the caller's own decks, matching **any printing** of the card (gameplay identity, the
/// `/prints` rule), no-store like every per-user read.
#[tokio::test]
async fn containing_names_only_the_callers_decks_across_printings() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "container@example.com", PW).await;

    // The seeded reprint pair: two printings sharing one oracle id (dmb #80 / dmu #13).
    const PRINTING_A: &str = "dummy-dmb-0080";
    const PRINTING_B: &str = "dummy-dmu-0013";

    let deck = create_deck(&app, &access, "Relic deck").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");
    add_deck_card(&app, &access, deck_id, section_id, PRINTING_A, 2).await;

    // Either printing finds the deck: containment is gameplay identity, not the printing —
    // and each entry names the exact printing(s) the deck actually holds, so the page can
    // say when the deck runs a different one than the printing on screen.
    for id in [PRINTING_A, PRINTING_B] {
        let (status, headers, body) = send(
            &app,
            get_with_bearer(&format!("/api/decks/mtg/containing/{id}"), &access),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "querying {id}: {body:?}");
        assert_eq!(cache_control(&headers), Some("no-store"));
        let data = body["data"].as_array().expect("data array");
        assert_eq!(data.len(), 1, "querying {id}: {body:?}");
        assert_eq!(data[0]["deck"]["id"].as_i64(), Some(deck_id));
        assert_eq!(data[0]["deck"]["name"], "Relic deck");
        assert_eq!(data[0]["quantity"], 2);
        assert_eq!(data[0]["maybeboard_quantity"], 0);
        let printings = data[0]["printings"].as_array().expect("printings array");
        assert_eq!(printings.len(), 1, "one exact printing held: {body:?}");
        assert_eq!(printings[0]["id"], PRINTING_A);
        assert_eq!(printings[0]["set_code"], "dmb");
        assert_eq!(printings[0]["quantity"], 2);
    }

    // Holding the second printing too lists both, most copies first.
    add_deck_card(&app, &access, deck_id, section_id, PRINTING_B, 1).await;
    let (_, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/containing/{PRINTING_A}"), &access),
    )
    .await;
    let data = body["data"].as_array().expect("data array");
    assert_eq!(data[0]["quantity"], 3);
    let printings = data[0]["printings"].as_array().expect("printings array");
    let held: Vec<(&str, i64)> = printings
        .iter()
        .map(|p| {
            (
                p["id"].as_str().expect("printing id"),
                p["quantity"].as_i64().expect("printing quantity"),
            )
        })
        .collect();
    assert_eq!(held, vec![(PRINTING_A, 2), (PRINTING_B, 1)], "{body:?}");

    // Another account asking about the same card sees none of the caller's decks.
    let (other, _) = register(&app, "other-container@example.com", PW).await;
    let (status, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/containing/{PRINTING_A}"), &other),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"].as_array().expect("data array").len(), 0);

    // A card no deck holds answers empty; an unknown card is a 404; anonymous is a 401.
    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/decks/mtg/containing/dummy-sld-0001", &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"].as_array().expect("data array").len(), 0);
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/decks/mtg/containing/no-such-card", &access),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(&app, get("/api/decks/mtg/containing/dummy-dmb-0080")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// Maybeboard copies are reported apart (issue #570's split, answered rather than hidden):
/// a deck only *considering* the card is still named, with `quantity` 0 — and the lookup
/// is a read, so a read-only key can call it.
#[tokio::test]
async fn containing_reports_maybeboard_copies_apart() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "maybe-container@example.com", PW).await;
    let card = "dummy-dmb-0080";

    let deck = create_deck(&app, &access, "Considering pile").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let maybeboard_id = section_named(&deck, "Maybeboard")["id"]
        .as_i64()
        .expect("maybeboard id");
    add_deck_card(&app, &access, deck_id, maybeboard_id, card, 3).await;

    let ro = create_key(&app, &access, "read").await;
    let (status, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/containing/{card}"), &ro),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "read-only key must read: {body:?}");
    let data = body["data"].as_array().expect("data array");
    assert_eq!(data.len(), 1, "{body:?}");
    assert_eq!(data[0]["quantity"], 0);
    assert_eq!(data[0]["maybeboard_quantity"], 3);

    // Running one copy for real moves it into the deck proper without losing the split.
    let section_id = section_named(&deck, "Artifacts")["id"]
        .as_i64()
        .expect("artifacts section id");
    add_deck_card(&app, &access, deck_id, section_id, card, 1).await;
    let (_, _, body) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/containing/{card}"), &access),
    )
    .await;
    let data = body["data"].as_array().expect("data array");
    assert_eq!(data.len(), 1, "still one deck, two sections: {body:?}");
    assert_eq!(data[0]["quantity"], 1);
    assert_eq!(data[0]["maybeboard_quantity"], 3);
}

/// The deck list's `value_usd` is the deck page's own `summary.total_value_usd` — the same
/// valuation at the same grain, so the shelf and the page it opens can never name two
/// different values. Maybeboard copies don't value the deck (the line `card_count` already
/// draws), and a deck with nothing priced answers **null**, never `"0.00"`.
#[tokio::test]
async fn the_deck_list_values_a_deck_like_its_own_page() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "deck-value@example.com", PW).await;

    // A card the catalog prices in both finishes, so the expected value is computable
    // from the same payload a client sees.
    let (_, _, catalog) = send(&app, get("/api/games/mtg/cards?page_size=25")).await;
    let priced = catalog["data"]
        .as_array()
        .expect("catalog cards")
        .iter()
        .find(|c| {
            c["prices"]["usd"].as_str().is_some() && c["prices"]["usd_foil"].as_str().is_some()
        })
        .expect("a card priced in both finishes")
        .clone();
    let card = priced["id"].as_str().expect("card id").to_string();
    let usd: f64 = priced["prices"]["usd"].as_str().unwrap().parse().unwrap();
    let usd_foil: f64 = priced["prices"]["usd_foil"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    let deck = create_deck(&app, &access, "Valued").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let sections = deck["sections"].as_array().expect("sections");
    let section_of = |maybeboard: bool| {
        sections
            .iter()
            .find(|s| s["is_maybeboard"] == maybeboard)
            .expect("section")["id"]
            .as_i64()
            .expect("section id")
    };

    // 3 regular + 1 foil in the deck proper; 4 more copies merely *considered* in the
    // seeded maybeboard, which must not inflate the value.
    for (section_id, quantity, foil_quantity) in
        [(section_of(false), 3, 1), (section_of(true), 4, 0)]
    {
        let (status, _, body) = send(
            &app,
            json_with_bearer(
                "PUT",
                &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
                &access,
                json!({
                    "quantity": quantity,
                    "foil_quantity": foil_quantity,
                    "section_id": section_id,
                }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "add card failed: {body:?}");
    }

    let (_, _, detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &access),
    )
    .await;
    let (status, _, list) = send(&app, get_with_bearer("/api/decks/mtg", &access)).await;
    assert_eq!(status, StatusCode::OK);
    let header = list["data"]
        .as_array()
        .expect("deck list")
        .iter()
        .find(|d| d["id"].as_i64() == Some(deck_id))
        .expect("the valued deck")
        .clone();

    assert_eq!(
        header["value_usd"], detail["summary"]["total_value_usd"],
        "the list and the deck page disagree on the deck's value"
    );
    let value: f64 = header["value_usd"]
        .as_str()
        .expect("a priced deck's value")
        .parse()
        .expect("decimal value");
    let expected = 3.0 * usd + usd_foil;
    assert!(
        (value - expected).abs() < 0.005,
        "3 regular + 1 foil, maybeboard excluded: expected {expected}, got {value}"
    );

    // A deck with nothing in it has nothing priced: null, never "0.00".
    let empty = create_deck(&app, &access, "Empty").await;
    let empty_id = empty["id"].as_i64().expect("deck id");
    let (_, _, list) = send(&app, get_with_bearer("/api/decks/mtg", &access)).await;
    let header = list["data"]
        .as_array()
        .expect("deck list")
        .iter()
        .find(|d| d["id"].as_i64() == Some(empty_id))
        .expect("the empty deck")
        .clone();
    assert!(
        header["value_usd"].is_null(),
        "an unpriced deck answers null, not $0.00: {header:?}"
    );
}

// ---------- Add a deck to the collection ----------

/// The caller's owned counts for one card, `(regular, foil)`, through the collection entry
/// read (which answers zeros for a card not held).
async fn owned(app: &TestApp, token: &str, card: &str) -> (i64, i64) {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/collection/mtg/cards/{card}"), token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owned read failed: {body:?}");
    (
        body["quantity"].as_i64().expect("quantity"),
        body["foil_quantity"].as_i64().expect("foil_quantity"),
    )
}

/// "I bought this deck": every card outside the maybeboards is added ON TOP of what the
/// caller already owns, a printing in two sections is one holding, and buying a second copy
/// of the deck adds a second copy of everything — the write is additive by design.
#[tokio::test]
async fn adding_a_deck_to_the_collection_sums_on_top_of_what_is_owned() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "deck-buyer@example.com", PW).await;
    let cards = sample_card_ids(&app, 3).await;
    // Alice already owns two of card A before the deck arrives.
    own_card(&app, &alice, &cards[0], 2).await;

    let deck = create_deck(&app, &alice, "Bought Brew").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let creatures = deck["sections"][0]["id"].as_i64().expect("section id");
    let maybeboard = section_named(&deck, "Maybeboard")["id"]
        .as_i64()
        .expect("the seeded maybeboard");
    let sideboard = add_section(&app, &alice, deck_id, "Sideboard").await;
    // The maybeboard is a FLAG, not a name (issue #570): rename the flagged section to
    // something that doesn't sound like one, and add an unflagged section that does — a
    // name-based skip would get both wrong, in opposite directions.
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/sections/{maybeboard}"),
            &alice,
            json!({ "name": "Cut candidates" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rename maybeboard failed: {body:?}");
    let considering = add_section(&app, &alice, deck_id, "Considering").await;
    // A: 3 regular + 1 foil. B: 2 in the deck proper and 1 more in the sideboard (a real
    // card in the box). C: 4 under consideration in the (renamed) maybeboard, and 1 in the
    // unflagged "Considering" section, which IS part of the deck.
    for (card, qty, foil, section) in [
        (&cards[0], 3, 1, creatures),
        (&cards[1], 2, 0, creatures),
        (&cards[1], 1, 0, sideboard),
        (&cards[2], 4, 0, maybeboard),
        (&cards[2], 1, 0, considering),
    ] {
        let (status, _, body) = send(
            &app,
            json_with_bearer(
                "PUT",
                &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
                &alice,
                json!({ "quantity": qty, "foil_quantity": foil, "section_id": section }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "add deck card failed: {body:?}");
    }

    let uri = format!("/api/decks/mtg/{deck_id}/collection");
    let (status, headers, summary) =
        send(&app, json_with_bearer("POST", &uri, &alice, json!({}))).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "add to collection failed: {summary:?}"
    );
    // A per-user write: never shared-cached.
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(
        summary["cards"], 3,
        "three printings outside the maybeboard"
    );
    assert_eq!(
        summary["regular_copies"], 7,
        "3 + 2 + 1 (the sideboard copy counts) + 1 (the unflagged section counts)"
    );
    assert_eq!(summary["foil_copies"], 1);
    assert_eq!(summary["skipped_cards"], 0);

    // Added on top of the two she owned; B's two sections folded into one holding; C's four
    // copies under the flagged (renamed) maybeboard were never bought — only the one in the
    // unflagged section that merely sounds like a maybeboard.
    assert_eq!(owned(&app, &alice, &cards[0]).await, (5, 1));
    assert_eq!(owned(&app, &alice, &cards[1]).await, (3, 0));
    assert_eq!(owned(&app, &alice, &cards[2]).await, (1, 0));

    // The deck itself is untouched — this is a read of it, not an edit.
    let (status, _, after) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after["cards"].as_array().expect("cards").len(), 5);

    // Not idempotent, on purpose: a second copy of the deck is a second copy of every card.
    let (status, _, again) = send(&app, json_with_bearer("POST", &uri, &alice, json!({}))).await;
    assert_eq!(status, StatusCode::OK, "second add failed: {again:?}");
    assert_eq!(owned(&app, &alice, &cards[0]).await, (8, 2));
    assert_eq!(owned(&app, &alice, &cards[1]).await, (6, 0));
    assert_eq!(owned(&app, &alice, &cards[2]).await, (2, 0));
}

/// The write is gated like every other deck write: a credential that can write, on a deck
/// that is the caller's (a foreign deck is the same 404 an unknown one gets), with something
/// to add.
#[tokio::test]
async fn adding_a_deck_to_the_collection_is_owner_scoped_and_needs_a_writable_credential() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "deck-buyer-guard@example.com", PW).await;
    let card = sample_card_ids(&app, 1).await.remove(0);
    let deck = create_deck(&app, &alice, "Guarded Purchase").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");
    let uri = format!("/api/decks/mtg/{deck_id}/collection");

    // An empty deck has nothing to add: refused, nothing written.
    let (status, _, body) = send(&app, json_with_bearer("POST", &uri, &alice, json!({}))).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "an empty deck: {body:?}"
    );

    // …and so has a deck whose only cards sit in a maybeboard.
    let maybeboard = section_named(&deck, "Maybeboard")["id"]
        .as_i64()
        .expect("the seeded maybeboard");
    add_deck_card(&app, &alice, deck_id, maybeboard, &card, 1).await;
    let (status, _, body) = send(&app, json_with_bearer("POST", &uri, &alice, json!({}))).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a maybeboard-only deck: {body:?}"
    );
    assert_eq!(owned(&app, &alice, &card).await, (0, 0));

    add_deck_card(&app, &alice, deck_id, section_id, &card, 1).await;

    // Unauthenticated -> 401, no-store (a write, never shared-cached).
    let (status, headers, _) = send(&app, json_post(&uri, json!({}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));

    // A read-only API key is a valid credential but the wrong scope -> 403.
    let ro = create_key(&app, &alice, "read").await;
    let (status, _, _) = send(&app, json_with_bearer("POST", &uri, &ro, json!({}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Another user can't add Alice's deck to *their* collection: a uniform 404 (the same body
    // an unknown deck id gets — no existence oracle), and nothing lands in Bob's holdings.
    let (bob, _) = register(&app, "deck-buyer-other@example.com", PW).await;
    let (status, headers, foreign) =
        send(&app, json_with_bearer("POST", &uri, &bob, json!({}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(cache_control(&headers), Some("no-store"));
    let (status, _, unknown) = send(
        &app,
        json_with_bearer("POST", "/api/decks/mtg/999999/collection", &bob, json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(foreign["error"], unknown["error"]);
    assert_eq!(owned(&app, &bob, &card).await, (0, 0));

    // None of the refused attempts touched Alice's collection either.
    assert_eq!(owned(&app, &alice, &card).await, (0, 0));
}

/// "I bought the singles for this list": a visitor adds someone's PUBLIC deck to their own
/// collection — the owner's holdings are untouched, a private deck is the same 404 an unknown
/// handle gets, and the credential gates are the copy's.
#[tokio::test]
async fn a_public_deck_can_be_added_to_the_visitors_collection() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "public-deck-seller@example.com", PW).await;
    let cards = sample_card_ids(&app, 2).await;
    let deck = create_deck(&app, &alice, "Alice's List").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");
    let maybeboard = section_named(&deck, "Maybeboard")["id"]
        .as_i64()
        .expect("the seeded maybeboard");
    // A: 3 regular + 1 foil in the deck proper; B only under consideration.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{}", cards[0]),
            &alice,
            json!({ "quantity": 3, "foil_quantity": 1, "section_id": section_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    add_deck_card(&app, &alice, deck_id, maybeboard, &cards[1], 2).await;

    let (bob, _) = register(&app, "public-deck-buyer@example.com", PW).await;

    // Still private: a uniform 404, the same body an unknown handle gets, nothing written.
    let (status, headers, private_miss) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/u/nobody-0001/decks/{deck_id}/collection"),
            &bob,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(cache_control(&headers), Some("no-store"));

    let handle = publish_deck(&app, &alice, "seller", deck_id).await;
    let uri = format!("/api/u/{handle}/decks/{deck_id}/collection");

    // Unauthenticated -> 401; a read-only key -> 403.
    let (status, headers, _) = send(&app, json_post(&uri, json!({}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));
    let ro = create_key(&app, &bob, "read").await;
    let (status, _, _) = send(&app, json_with_bearer("POST", &uri, &ro, json!({}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Bob adds Alice's public list to HIS collection.
    let (status, headers, summary) =
        send(&app, json_with_bearer("POST", &uri, &bob, json!({}))).await;
    assert_eq!(status, StatusCode::OK, "add failed: {summary:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(
        summary["cards"], 1,
        "the maybeboard card is not part of the list"
    );
    assert_eq!(summary["regular_copies"], 3);
    assert_eq!(summary["foil_copies"], 1);
    assert_eq!(owned(&app, &bob, &cards[0]).await, (3, 1));
    assert_eq!(owned(&app, &bob, &cards[1]).await, (0, 0));
    // Alice's collection is not the target — and her deck is unchanged.
    assert_eq!(owned(&app, &alice, &cards[0]).await, (0, 0));
    let (status, _, after) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after["cards"].as_array().expect("cards").len(), 2);

    // Alice makes it private again: the same 404 body as the unknown handle, nothing added.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            &alice,
            json!({ "public": false }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, now_private) =
        send(&app, json_with_bearer("POST", &uri, &bob, json!({}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(now_private["error"], private_miss["error"]);
    assert_eq!(
        owned(&app, &bob, &cards[0]).await,
        (3, 1),
        "still exactly one add"
    );
}

// ---------- Duplicate + diff (issue #674) ----------

#[tokio::test]
async fn your_own_deck_can_be_duplicated_into_its_folder_without_publishing() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "dup@example.com", PW).await;
    let cards = sample_card_ids(&app, 2).await;

    // A private deck in a folder, with a custom maybeboard, card A (3 + 1 foil) and card B.
    let (status, _, folder) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/folders",
            &access,
            json!({ "name": "Brews" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create folder failed: {folder:?}");
    let folder_id = folder["id"].as_i64().expect("folder id");
    let deck = create_deck(&app, &access, "Krenko v1").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let section_id = deck["sections"][0]["id"].as_i64().expect("section id");
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/folder"),
            &access,
            json!({ "folder_id": folder_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, maybe) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/sections"),
            &access,
            json!({ "name": "Considering", "is_maybeboard": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create section failed: {maybe:?}");
    let considering = maybe["id"].as_i64().expect("section id");
    for (card, qty, foil, section) in [
        (&cards[0], 3, 1, section_id),
        (&cards[1], 2, 0, considering),
    ] {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "PUT",
                &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
                &access,
                json!({ "quantity": qty, "foil_quantity": foil, "section_id": section }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    // Duplicate it — still private, never published.
    let (status, headers, copy) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/copy"),
            &access,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "copy failed: {copy:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));

    // The response is a list header built the way the list builds them.
    let copy_id = copy["id"].as_i64().expect("copy id");
    assert_ne!(copy_id, deck_id);
    assert_eq!(copy["name"], "Krenko v1 (copy)");
    assert_eq!(copy["is_public"], false);
    assert_eq!(
        copy["folder_id"], folder_id,
        "a duplicate stays in its source's folder"
    );
    assert_eq!(
        copy["card_count"], 4,
        "the header counts the deck proper (3 + 1 foil)"
    );
    assert!(
        copy.get("commanders").is_some(),
        "a `Deck` header: {copy:?}"
    );

    // The copy's detail carries the sections (with the maybeboard flag) and both counts.
    let (status, _, detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{copy_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let copied_sections = detail["sections"].as_array().expect("sections");
    assert_eq!(
        copied_sections.len(),
        deck["sections"].as_array().unwrap().len() + 1
    );
    assert_eq!(section_named(&detail, "Considering")["is_maybeboard"], true);
    let entry = detail["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["card"]["id"] == cards[0].as_str())
        .expect("copied card A");
    assert_eq!(entry["quantity"], 3);
    assert_eq!(entry["foil_quantity"], 1);
    assert_eq!(detail["summary"]["total_cards"], 4);
    assert_eq!(detail["maybeboard_summary"]["total_cards"], 2);

    // Both decks are listed, in the same folder.
    let (status, _, list) = send(&app, get_with_bearer("/api/decks/mtg", &access)).await;
    assert_eq!(status, StatusCode::OK);
    let decks = list["data"].as_array().expect("decks");
    assert_eq!(decks.len(), 2);
    assert!(decks.iter().all(|d| d["folder_id"] == folder_id));
}

#[tokio::test]
async fn duplicating_is_owner_scoped_and_needs_a_writable_credential() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "dup-owner@example.com", PW).await;
    let deck = create_deck(&app, &alice, "Mine").await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let uri = format!("/api/decks/mtg/{deck_id}/copy");

    // Unauthenticated -> 401, no-store.
    let (status, headers, _) = send(&app, json_post(&uri, json!({}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));

    // Someone else's private deck is a uniform 404 — never a 403, and nothing is created.
    let (bob, _) = register(&app, "dup-other@example.com", PW).await;
    let (status, _, _) = send(&app, json_with_bearer("POST", &uri, &bob, json!({}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, _, bobs) = send(&app, get_with_bearer("/api/decks/mtg", &bob)).await;
    assert!(bobs["data"].as_array().expect("decks").is_empty());

    // A read-only key is a valid credential with the wrong scope: 403, nothing created.
    let ro = create_key(&app, &alice, "read").await;
    let (status, _, _) = send(&app, json_with_bearer("POST", &uri, &ro, json!({}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, _, alices) = send(&app, get_with_bearer("/api/decks/mtg", &alice)).await;
    assert_eq!(alices["data"].as_array().expect("decks").len(), 1);
}

#[tokio::test]
async fn diff_folds_by_card_reports_finish_apart_and_is_owner_scoped() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "diff@example.com", PW).await;
    let cards = sample_card_ids(&app, 3).await;

    // v1: A ×2 (+1 foil) and B ×1 in the first section. v2 is a duplicate, edited: A's foil
    // copy becomes regular (finish only), B is dropped, C is added.
    let v1 = create_deck(&app, &access, "v1").await;
    let v1_id = v1["id"].as_i64().expect("deck id");
    let section_id = v1["sections"][0]["id"].as_i64().expect("section id");
    for (card, qty, foil) in [(&cards[0], 2, 1), (&cards[1], 1, 0)] {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "PUT",
                &format!("/api/decks/mtg/{v1_id}/cards/{card}"),
                &access,
                json!({ "quantity": qty, "foil_quantity": foil, "section_id": section_id }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, _, v2) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{v1_id}/copy"),
            &access,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "copy failed: {v2:?}");
    let v2_id = v2["id"].as_i64().expect("copy id");
    let (_, _, v2_detail) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{v2_id}"), &access),
    )
    .await;
    let v2_section = v2_detail["sections"][0]["id"].as_i64().expect("section id");
    for (card, qty, foil) in [(&cards[0], 3, 0), (&cards[1], 0, 0), (&cards[2], 1, 0)] {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "PUT",
                &format!("/api/decks/mtg/{v2_id}/cards/{card}"),
                &access,
                json!({ "quantity": qty, "foil_quantity": foil, "section_id": v2_section }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    let (status, headers, diff) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{v1_id}/diff/{v2_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "diff failed: {diff:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(diff["base"]["id"], v1_id);
    assert_eq!(diff["other"]["id"], v2_id);
    assert_eq!(diff["base"]["total_cards"], 4);
    assert_eq!(diff["other"]["total_cards"], 4);
    assert_eq!(
        diff["summary"],
        json!({ "added": 1, "removed": 1, "changed": 0, "finish_changed": 1, "unchanged": 0 })
    );
    // Added first, then removed, then the finish-only change; each entry carries a full card.
    let entries = diff["cards"].as_array().expect("cards");
    let shape: Vec<(&str, &str, i64)> = entries
        .iter()
        .map(|e| {
            (
                e["card"]["id"].as_str().unwrap(),
                e["change"].as_str().unwrap(),
                e["delta"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            (cards[2].as_str(), "added", 1),
            (cards[1].as_str(), "removed", -1),
            (cards[0].as_str(), "finish", 0),
        ]
    );
    let finish = &entries[2];
    assert_eq!(finish["base_quantity"], 3);
    assert_eq!(finish["other_quantity"], 3);
    assert_eq!(finish["base_foil_quantity"], 1);
    assert_eq!(finish["other_foil_quantity"], 0);
    assert!(
        finish["card"]["name"].is_string(),
        "a full Card payload: {finish:?}"
    );
    // The section view names the (copied, so same-named) section on both sides.
    let sections = diff["sections"].as_array().expect("sections");
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0]["base_section_id"], section_id);
    assert_eq!(sections[0]["other_section_id"], v2_section);
    assert_eq!(sections[0]["entries"].as_array().unwrap().len(), 3);

    // Diffing in the other direction flips the signs.
    let (status, _, reverse) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{v2_id}/diff/{v1_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reverse["summary"]["added"], 1);
    assert_eq!(reverse["summary"]["removed"], 1);
    assert_eq!(reverse["cards"][0]["card"]["id"], cards[1].as_str());

    // A read-only key may diff (it writes nothing).
    let ro = create_key(&app, &access, "read").await;
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{v1_id}/diff/{v2_id}"), &ro),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Either side foreign is the uniform 404: Bob can't diff Alice's decks, and Alice can't
    // diff hers against Bob's.
    let (bob, _) = register(&app, "diff-other@example.com", PW).await;
    let bobs = create_deck(&app, &bob, "Bob's").await;
    let bob_id = bobs["id"].as_i64().expect("deck id");
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{v1_id}/diff/{v2_id}"), &bob),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{v1_id}/diff/{bob_id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Unauthenticated -> 401.
    let (status, _, _) = send(&app, get(&format!("/api/decks/mtg/{v1_id}/diff/{v2_id}"))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
