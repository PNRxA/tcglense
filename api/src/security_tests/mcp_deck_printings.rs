//! The MCP server's `change_deck_card_printings` tool, driven through the real router over the
//! seeded dummy catalog's reprint pair (`dummy-dmb-0080` / `dummy-dmu-0013`, one card in two
//! sets): counts preserved through the REST printing-change core, a merge into a row the
//! section already holds, the same-card check, the omitted-section rule, the per-item errors
//! and the item cap — every result checked against the REST read. Isolation, the deck-id
//! range and the read-only refusal ride `mcp_deck_sections`' all-tools tests.

use super::harness::*;
use super::mcp::{WHITE_SENTINEL, call, mcp_app, structured, tool_error};
use super::mcp_deck_cards::rest_counts;
use super::mcp_decks::{deck_user, new_deck, rest_deck};

/// The reprint pair: one gameplay card, two printings.
const RELIC_DMB: &str = "dummy-dmb-0080";
const RELIC_DMU: &str = "dummy-dmu-0013";
const TOOL: &str = "change_deck_card_printings";

/// One `change_deck_card_printings` call on one deck: the result.
async fn swap(app: &TestApp, key: &str, deck_id: i64, items: Value) -> Value {
    call(
        app,
        key,
        TOOL,
        json!({ "deck_id": deck_id, "items": items }),
    )
    .await
}

#[tokio::test]
async fn a_swap_keeps_the_counts_and_names_both_printings() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-printing-swap@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({
            "name": "Swaps",
            "cards": [
                { "card_id": RELIC_DMB, "quantity": 2 },
                { "card_id": RELIC_DMB, "foil": true }
            ]
        }),
    )
    .await;

    // No section named: the one section holding it ("Artifacts", filed by type).
    let out = structured(
        &swap(
            &app,
            &key,
            deck_id,
            json!([{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }]),
        )
        .await,
    );
    assert_eq!(out["deck"]["deck_id"], deck_id);
    assert_eq!(out["deck"]["card_count"], 3);
    let item = &out["items"][0];
    assert!(item.get("error").is_none(), "{item:?}");
    assert_eq!(item["card_id"], RELIC_DMB);
    assert_eq!(item["new_card_id"], RELIC_DMU);
    assert_eq!(item["section"], "Artifacts");
    assert_eq!(
        (item["quantity"].as_i64(), item["foil_quantity"].as_i64()),
        (Some(2), Some(1))
    );
    assert_eq!(item["from"]["id"], RELIC_DMB);
    assert_eq!(item["from"]["set_code"], "dmb");
    assert_eq!(item["from"]["collector_number"], "80");
    assert_eq!(item["to"]["id"], RELIC_DMU);
    assert_eq!(item["to"]["set_code"], "dmu");
    assert_eq!(item["to"]["collector_number"], "13");
    assert_eq!(item["from"]["name"], item["to"]["name"]);

    assert_eq!(
        rest_counts(&app, &session, deck_id, RELIC_DMU, "Artifacts").await,
        Some((2, 1))
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, RELIC_DMB, "Artifacts").await,
        None
    );

    // The same printing for itself: a no-op reporting the counts.
    let (_, before) = rest_deck(&app, &session, deck_id).await;
    let out = structured(
        &swap(
            &app,
            &key,
            deck_id,
            json!([{ "card_id": RELIC_DMU, "new_card_id": RELIC_DMU }]),
        )
        .await,
    );
    assert_eq!(
        (
            out["items"][0]["quantity"].as_i64(),
            out["items"][0]["foil_quantity"].as_i64()
        ),
        (Some(2), Some(1))
    );
    let (_, after) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(after["cards"], before["cards"]);

    // A different card is refused, and nothing changes.
    let out = structured(
        &swap(
            &app,
            &key,
            deck_id,
            json!([{ "card_id": RELIC_DMU, "new_card_id": WHITE_SENTINEL }]),
        )
        .await,
    );
    let error = out["items"][0]["error"].as_str().unwrap();
    assert!(
        error.contains("another printing of the same card"),
        "{error}"
    );
    assert!(out["items"][0]["section"].is_null() && out["items"][0]["quantity"].is_null());
    let (_, after) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(after["cards"], before["cards"]);

    // Items apply in order: swapped back in the same call.
    let out = structured(
        &swap(
            &app,
            &key,
            deck_id,
            json!([
                { "card_id": RELIC_DMU, "new_card_id": RELIC_DMB },
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }
            ]),
        )
        .await,
    );
    assert!(
        out["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i.get("error").is_none()),
        "{out:?}"
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, RELIC_DMU, "Artifacts").await,
        Some((2, 1))
    );
}

#[tokio::test]
async fn a_swap_merges_into_the_target_printings_row() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-printing-merge@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({
            "name": "Merges",
            "cards": [
                { "card_id": RELIC_DMB, "quantity": 2 },
                { "card_id": RELIC_DMU, "quantity": 1, "foil": true },
                { "card_id": RELIC_DMB, "section": "Sideboard" }
            ]
        }),
    )
    .await;

    let out = structured(
        &swap(
            &app,
            &key,
            deck_id,
            json!([
                // In two sections: ambiguous without a name.
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU },
                // Named, case-insensitively: merges with the foil copy already there.
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "section": "artifacts" }
            ]),
        )
        .await,
    );
    let ambiguous = out["items"][0]["error"].as_str().unwrap();
    assert!(ambiguous.contains("several sections"), "{ambiguous}");
    assert!(
        ambiguous.contains("Artifacts") && ambiguous.contains("Sideboard"),
        "{ambiguous}"
    );
    let merged = &out["items"][1];
    assert!(merged.get("error").is_none(), "{merged:?}");
    assert_eq!(merged["section"], "Artifacts");
    assert_eq!(
        (
            merged["quantity"].as_i64(),
            merged["foil_quantity"].as_i64()
        ),
        (Some(2), Some(1))
    );

    assert_eq!(
        rest_counts(&app, &session, deck_id, RELIC_DMU, "Artifacts").await,
        Some((2, 1))
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, RELIC_DMB, "Artifacts").await,
        None
    );
    // The other section's row is untouched.
    assert_eq!(
        rest_counts(&app, &session, deck_id, RELIC_DMB, "Sideboard").await,
        Some((1, 0))
    );
    let (_, deck) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(deck["cards"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn per_item_errors_leave_the_other_items_applied() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-printing-errors@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({ "name": "Errors", "cards": [{ "card_id": RELIC_DMB, "quantity": 3 }] }),
    )
    .await;

    let out = structured(
        &swap(
            &app,
            &key,
            deck_id,
            json!([
                { "card_id": "dummy-nope", "new_card_id": RELIC_DMU },
                { "card_id": RELIC_DMB, "new_card_id": "dummy-nope" },
                { "card_id": RELIC_DMU, "new_card_id": RELIC_DMB },
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "section": "Tokens" },
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "section": "Lands" },
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }
            ]),
        )
        .await,
    );
    let items = out["items"].as_array().unwrap();
    let error = |i: usize| items[i]["error"].as_str().unwrap_or_default().to_string();
    assert!(
        error(0).contains("unknown card_id 'dummy-nope'"),
        "{}",
        error(0)
    );
    assert!(items[0]["from"].is_null());
    assert_eq!(items[0]["to"]["id"], RELIC_DMU);
    assert!(
        error(1).contains("unknown new_card_id 'dummy-nope'"),
        "{}",
        error(1)
    );
    assert_eq!(items[1]["from"]["id"], RELIC_DMB);
    assert!(items[1]["to"].is_null());
    assert!(error(2).contains("not in this deck"), "{}", error(2));
    assert!(
        error(3).contains("no section named 'Tokens'"),
        "{}",
        error(3)
    );
    assert!(
        error(4).contains("not in the section 'Lands'"),
        "{}",
        error(4)
    );
    for item in &items[..5] {
        assert!(
            item["section"].is_null() && item["quantity"].is_null(),
            "{item:?}"
        );
    }
    assert!(items[5].get("error").is_none(), "{:?}", items[5]);
    assert_eq!(items[5]["quantity"], 3);
    assert_eq!(
        rest_counts(&app, &session, deck_id, RELIC_DMU, "Artifacts").await,
        Some((3, 0))
    );
}

#[tokio::test]
async fn printing_swap_caps_refuse_the_whole_call() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-printing-caps@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({ "name": "Caps", "cards": [{ "card_id": RELIC_DMB }] }),
    )
    .await;
    let (_, before) = rest_deck(&app, &session, deck_id).await;

    let valid = json!({ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU });
    let many: Vec<Value> = (0..101).map(|_| valid.clone()).collect();
    for (items, message) in [
        (json!([]), "between 1 and 100"),
        (json!(many), "between 1 and 100"),
        (
            json!([valid, { "card_id": " ", "new_card_id": RELIC_DMU }]),
            "needs a card_id",
        ),
        (
            json!([valid, { "card_id": RELIC_DMB, "new_card_id": "" }]),
            "needs a new_card_id",
        ),
        (
            json!([valid, { "card_id": RELIC_DMB, "new_card_id": "x".repeat(201) }]),
            "new_card_id must be at most 200",
        ),
        (
            json!([valid, { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "section": "s".repeat(101) }]),
            "at most 100 characters",
        ),
    ] {
        let error = tool_error(&swap(&app, &key, deck_id, items).await);
        assert!(error.contains(message), "{message}: {error}");
    }
    let (_, after) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(after["cards"], before["cards"]);
    assert_eq!(after["updated_at"], before["updated_at"]);
}
