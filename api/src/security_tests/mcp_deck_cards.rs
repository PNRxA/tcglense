//! The MCP server's deck card tools — `add_deck_cards`, `remove_deck_cards`,
//! `move_deck_cards` — driven through the real router over the seeded dummy catalog: signed
//! deltas through the one adjust core, sections addressed by name (auto-filed by type,
//! created when missing, never on removal), the per-item errors, and the REST read agreeing
//! with every result.

use super::harness::*;
use super::mcp::{BLUE_DRAKE, WHITE_SENTINEL, call, mcp_app, structured, tool_error};
use super::mcp_decks::{deck_user, new_deck, rest_deck, section};

/// `add_deck_cards` / `remove_deck_cards` / `move_deck_cards` on one deck: the result.
async fn change(app: &TestApp, key: &str, tool: &str, deck_id: i64, items: Value) -> Value {
    structured(
        &call(
            app,
            key,
            tool,
            json!({ "deck_id": deck_id, "items": items }),
        )
        .await,
    )
}

/// One card's row in one section, as REST reads the deck: `(quantity, foil_quantity)`.
pub(super) async fn rest_counts(
    app: &TestApp,
    session: &str,
    deck_id: i64,
    card_id: &str,
    section_name: &str,
) -> Option<(i64, i64)> {
    let (status, deck) = rest_deck(app, session, deck_id).await;
    assert_eq!(status, StatusCode::OK);
    let section_id = deck["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == section_name)?["id"]
        .clone();
    deck["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["card"]["id"] == card_id && c["section_id"] == section_id)
        .map(|c| {
            (
                c["quantity"].as_i64().unwrap(),
                c["foil_quantity"].as_i64().unwrap(),
            )
        })
}

#[tokio::test]
async fn add_deck_cards_files_by_type_creates_sections_and_accumulates() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-add-deck@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Adds" })).await;

    let added = change(
        &app,
        &key,
        "add_deck_cards",
        deck_id,
        json!([
            // A creature, filed by type; then the same card again in the same call.
            { "card_id": WHITE_SENTINEL, "quantity": 2 },
            { "card_id": WHITE_SENTINEL },
            // An instant, foil.
            { "card_id": BLUE_DRAKE, "foil": true },
            // A section named case-insensitively; a section the deck lacks.
            { "card_id": "dummy-dmb-0003", "section": "lands" },
            { "card_id": "dummy-dmb-0004", "section": "Sideboard" },
            { "card_id": "dummy-dmb-0005", "section": "sideboard" },
            { "card_id": "dummy-dmb-0006", "section": "Considering" },
            // An unknown card: its own error, the rest still apply.
            { "card_id": "dummy-nope" }
        ]),
    )
    .await;
    assert_eq!(added["deck"]["deck_id"], deck_id);
    assert_eq!(added["deck"]["name"], "Adds");
    assert_eq!(
        added["deck"]["url"],
        format!("https://sitemap.test/decks/mtg/{deck_id}")
    );
    // Created once each, in the spelling first given.
    assert_eq!(
        added["created_sections"],
        json!(["Sideboard", "Considering"])
    );
    let items = added["items"].as_array().unwrap();
    assert_eq!(items[0]["section"], "Creatures");
    assert_eq!(
        (
            items[0]["quantity"].as_i64(),
            items[0]["foil_quantity"].as_i64()
        ),
        (Some(2), Some(0))
    );
    // Items naming the same card and section compose.
    assert_eq!(items[1]["quantity"], 3);
    assert_eq!(items[2]["section"], "Instants");
    assert_eq!(
        (
            items[2]["quantity"].as_i64(),
            items[2]["foil_quantity"].as_i64()
        ),
        (Some(0), Some(1))
    );
    assert_eq!(items[3]["section"], "Lands");
    assert_eq!(items[4]["section"], "Sideboard");
    assert_eq!(items[5]["section"], "Sideboard");
    assert_eq!(items[6]["section"], "Considering");
    assert_eq!(items[0]["card"]["id"], WHITE_SENTINEL);
    assert!(items[0]["card"]["type_line"].is_string());
    let failed = &items[7];
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("unknown card_id")
    );
    assert!(failed["section"].is_null() && failed["quantity"].is_null());
    assert!(items[..7].iter().all(|i| i.get("error").is_none()));
    // The maybeboard count is outside the deck: 3 + 1 + 1 + 1 + 1 (not "Considering").
    assert_eq!(added["deck"]["card_count"], 7);

    // A second call adds to what is there (a delta, never a total).
    let again = change(
        &app,
        &key,
        "add_deck_cards",
        deck_id,
        json!([{ "card_id": WHITE_SENTINEL, "quantity": 4 }]),
    )
    .await;
    assert_eq!(again["items"][0]["quantity"], 7);
    assert_eq!(again["created_sections"], json!([]));

    // REST reads the same deck.
    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, "Creatures").await,
        Some((7, 0))
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, BLUE_DRAKE, "Instants").await,
        Some((0, 1))
    );
    let deck = structured(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    // "Considering" is a maybeboard spelling, so the created section sits outside the deck.
    assert_eq!(
        section(&deck["sections"], "Considering")["is_maybeboard"],
        true
    );
    assert_eq!(
        section(&deck["sections"], "Sideboard")["is_maybeboard"],
        false
    );
    assert_eq!(section(&deck["sections"], "Sideboard")["card_count"], 2);
    assert_eq!(deck["maybeboard"]["card_count"], 1);
    let (_, rest) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(rest["summary"]["total_cards"], deck["deck"]["card_count"]);
}

#[tokio::test]
async fn remove_deck_cards_saturates_and_needs_an_unambiguous_section() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-remove-deck@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({
            "name": "Removals",
            "cards": [
                { "card_id": WHITE_SENTINEL, "quantity": 2 },
                { "card_id": WHITE_SENTINEL, "section": "Sideboard" },
                { "card_id": BLUE_DRAKE, "quantity": 3 },
                { "card_id": "dummy-dmb-0003", "quantity": 2 }
            ]
        }),
    )
    .await;

    let removed = change(
        &app,
        &key,
        "remove_deck_cards",
        deck_id,
        json!([
            // The one section holding it, found without naming it.
            { "card_id": BLUE_DRAKE },
            // More than are held: saturates at zero and the row goes.
            { "card_id": "dummy-dmb-0003", "quantity": 5 },
            // In two sections: ambiguous without a name.
            { "card_id": WHITE_SENTINEL },
            // Named, case-insensitively.
            { "card_id": WHITE_SENTINEL, "section": "sideboard" },
            // Not in this deck; an unknown card; an unknown section.
            { "card_id": "dummy-dmb-0009" },
            { "card_id": "dummy-nope" },
            { "card_id": BLUE_DRAKE, "section": "Nowhere" }
        ]),
    )
    .await;
    assert_eq!(removed["created_sections"], json!([]));
    let items = removed["items"].as_array().unwrap();
    assert_eq!(items[0]["section"], "Instants");
    assert_eq!(items[0]["quantity"], 2);
    assert_eq!(
        (
            items[1]["quantity"].as_i64(),
            items[1]["foil_quantity"].as_i64()
        ),
        (Some(0), Some(0))
    );
    let ambiguous = items[2]["error"].as_str().unwrap();
    assert!(
        ambiguous.contains("Creatures") && ambiguous.contains("Sideboard"),
        "{ambiguous}"
    );
    assert!(items[2]["quantity"].is_null());
    assert_eq!(items[3]["section"], "Sideboard");
    assert_eq!(items[3]["quantity"], 0);
    assert!(
        items[4]["error"]
            .as_str()
            .unwrap()
            .contains("not in this deck")
    );
    assert!(
        items[5]["error"]
            .as_str()
            .unwrap()
            .contains("unknown card_id")
    );
    let unknown_section = items[6]["error"].as_str().unwrap();
    assert!(unknown_section.contains("Nowhere") && unknown_section.contains("Instants"));

    // Rows at zero are gone; the ambiguous card is untouched in Creatures.
    assert_eq!(
        rest_counts(&app, &session, deck_id, "dummy-dmb-0003", "Sorceries").await,
        None
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, "Sideboard").await,
        None
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, "Creatures").await,
        Some((2, 0))
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, BLUE_DRAKE, "Instants").await,
        Some((2, 0))
    );
    assert_eq!(removed["deck"]["card_count"], 4);
    // Removal never creates a section.
    let deck = structured(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    assert!(
        !deck["sections"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "Nowhere")
    );
}

#[tokio::test]
async fn move_deck_cards_merges_rows_and_creates_the_target() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-move-deck@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({
            "name": "Moves",
            "cards": [
                { "card_id": WHITE_SENTINEL, "quantity": 2 },
                { "card_id": WHITE_SENTINEL, "section": "Sideboard", "foil": true },
                { "card_id": BLUE_DRAKE }
            ]
        }),
    )
    .await;

    let moved = change(
        &app,
        &key,
        "move_deck_cards",
        deck_id,
        json!([
            // Merge the sideboard's foil into the Creatures row.
            { "card_id": WHITE_SENTINEL, "from_section": "Sideboard", "to_section": "creatures" },
            // The one section holding it, into a section the deck lacks.
            { "card_id": BLUE_DRAKE, "to_section": "Pile" },
            // Errors: not in this deck, unknown card, unknown source section.
            { "card_id": "dummy-dmb-0009", "to_section": "Pile" },
            { "card_id": "dummy-nope", "to_section": "Pile" },
            { "card_id": BLUE_DRAKE, "from_section": "Nowhere", "to_section": "Lands" }
        ]),
    )
    .await;
    assert_eq!(moved["created_sections"], json!(["Pile"]));
    let items = moved["items"].as_array().unwrap();
    assert_eq!(items[0]["section"], "Creatures");
    assert_eq!(
        (
            items[0]["quantity"].as_i64(),
            items[0]["foil_quantity"].as_i64()
        ),
        (Some(2), Some(1))
    );
    assert_eq!(items[1]["section"], "Pile");
    assert_eq!(items[1]["quantity"], 1);
    assert!(
        items[2]["error"]
            .as_str()
            .unwrap()
            .contains("not in this deck")
    );
    assert!(
        items[3]["error"]
            .as_str()
            .unwrap()
            .contains("unknown card_id")
    );
    assert!(items[4]["error"].as_str().unwrap().contains("Nowhere"));
    assert!(items[2..].iter().all(|i| i["section"].is_null()));

    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, "Creatures").await,
        Some((2, 1))
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, "Sideboard").await,
        None
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, BLUE_DRAKE, "Pile").await,
        Some((1, 0))
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, BLUE_DRAKE, "Instants").await,
        None
    );
    // A move keeps the deck's total.
    assert_eq!(moved["deck"]["card_count"], 4);

    // A move needs a target.
    let message = tool_error(
        &call(
            &app,
            &key,
            "move_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": BLUE_DRAKE, "to_section": " " }] }),
        )
        .await,
    );
    assert!(message.contains("to_section"), "{message}");
}

#[tokio::test]
async fn move_deck_cards_follows_earlier_moves_and_never_strands_a_new_section() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-move-chain@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({
            "name": "Chains",
            "cards": [
                { "card_id": WHITE_SENTINEL, "quantity": 2 },
                { "card_id": BLUE_DRAKE },
                { "card_id": BLUE_DRAKE, "section": "Sideboard", "foil": true }
            ]
        }),
    )
    .await;

    // A named source that exists but does not hold the card: the item's error, and its
    // missing target is never created.
    let refused = change(
        &app,
        &key,
        "move_deck_cards",
        deck_id,
        json!([{ "card_id": WHITE_SENTINEL, "from_section": "Lands", "to_section": "Pile" }]),
    )
    .await;
    assert_eq!(refused["created_sections"], json!([]));
    let error = refused["items"][0]["error"].as_str().unwrap();
    assert!(error.contains("not in the section 'Lands'"), "{error}");
    let deck = structured(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    let names: Vec<&str> = deck["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"Pile"), "{names:?}");

    let moved = change(
        &app,
        &key,
        "move_deck_cards",
        deck_id,
        json!([
            // The same printing twice, the source omitted: the second finds it where the
            // first put it.
            { "card_id": WHITE_SENTINEL, "to_section": "Pile" },
            { "card_id": WHITE_SENTINEL, "to_section": "Considering" },
            // Merging the drake's two rows, then moving the merged row with no source named:
            // not a "several sections" ambiguity any more.
            { "card_id": BLUE_DRAKE, "from_section": "Sideboard", "to_section": "Instants" },
            { "card_id": BLUE_DRAKE, "to_section": "Pile" },
            // A named source created by an earlier item of the call.
            { "card_id": WHITE_SENTINEL, "from_section": "considering", "to_section": "Creatures" },
            // A failing item after them all creates nothing.
            { "card_id": WHITE_SENTINEL, "from_section": "Pile", "to_section": "Stray" }
        ]),
    )
    .await;
    assert_eq!(moved["created_sections"], json!(["Pile", "Considering"]));
    let items = moved["items"].as_array().unwrap();
    for (index, section) in ["Pile", "Considering", "Instants", "Pile", "Creatures"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(items[index]["section"], section, "{items:?}");
        assert!(
            items[index].get("error").is_none_or(Value::is_null),
            "{items:?}"
        );
    }
    assert_eq!(items[3]["quantity"], 1);
    assert_eq!(items[3]["foil_quantity"], 1);
    assert_eq!(items[4]["quantity"], 2);
    assert!(
        items[5]["error"]
            .as_str()
            .unwrap()
            .contains("not in the section 'Pile'"),
        "{items:?}"
    );

    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, "Creatures").await,
        Some((2, 0))
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, BLUE_DRAKE, "Pile").await,
        Some((1, 1))
    );
    let (_, rest) = rest_deck(&app, &session, deck_id).await;
    assert!(
        rest["sections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["name"] != "Stray"),
        "{rest:?}"
    );
}
