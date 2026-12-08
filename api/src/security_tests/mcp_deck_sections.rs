//! The MCP server's deck section tools — `create_deck_section`, `update_deck_section`,
//! `delete_deck_section`, `reorder_deck_sections` — driven through the real router over the
//! seeded dummy catalog: sections addressed by name through the REST section cores (the
//! maybeboard flag, the delete's fallback re-file and merge, the exact-set reorder), every
//! result checked against the REST read, isolation between users, the caps, and the
//! read-only refusal.

use super::harness::*;
use super::mcp::{WHITE_SENTINEL, call, mcp_app, structured, tool_error, user_with_key};
use super::mcp_deck_cards::rest_counts;
use super::mcp_decks::{deck_user, new_deck, rest_deck, section};

/// A section tool's call on one deck: the result.
async fn change(app: &TestApp, key: &str, tool: &str, deck_id: i64, mut arguments: Value) -> Value {
    arguments["deck_id"] = json!(deck_id);
    call(app, key, tool, arguments).await
}

/// The deck's section names, in the order REST reads them.
async fn rest_names(app: &TestApp, session: &str, deck_id: i64) -> Vec<String> {
    let (status, deck) = rest_deck(app, session, deck_id).await;
    assert_eq!(status, StatusCode::OK);
    deck["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap().to_string())
        .collect()
}

/// A section as REST reads it, by name.
async fn rest_section(app: &TestApp, session: &str, deck_id: i64, name: &str) -> Value {
    let (status, deck) = rest_deck(app, session, deck_id).await;
    assert_eq!(status, StatusCode::OK);
    section(&deck["sections"], name).clone()
}

/// The names in a tool's `sections` array.
fn names_of(sections: &Value) -> Vec<String> {
    sections
        .as_array()
        .expect("sections")
        .iter()
        .map(|s| s["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn create_deck_section_appends_with_a_flag_seeded_from_the_name() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-section-create@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Sections" })).await;
    let before = rest_names(&app, &session, deck_id).await;

    let created = structured(
        &change(
            &app,
            &key,
            "create_deck_section",
            deck_id,
            json!({ "name": "  Tokens " }),
        )
        .await,
    );
    assert_eq!(created["deck"]["deck_id"], deck_id);
    assert_eq!(created["section"]["name"], "Tokens");
    assert_eq!(created["section"]["is_maybeboard"], false);
    assert_eq!(created["section"]["card_count"], 0);
    // Appended after the last section.
    let names = names_of(&created["sections"]);
    assert_eq!(names.last().map(String::as_str), Some("Tokens"));
    assert_eq!(names.len(), before.len() + 1);
    assert!(
        created["section"]["position"].as_i64().unwrap()
            > section(&created["sections"], "Maybeboard")["position"]
                .as_i64()
                .unwrap()
    );

    // The flag: seeded from a maybeboard name when omitted, as given otherwise.
    for (name, flag, expected) in [
        ("Considering", None, true),
        ("Wish pile", Some(true), true),
        ("Maybe board", Some(false), false),
    ] {
        let mut arguments = json!({ "name": name });
        if let Some(flag) = flag {
            arguments["is_maybeboard"] = json!(flag);
        }
        let created =
            structured(&change(&app, &key, "create_deck_section", deck_id, arguments).await);
        assert_eq!(created["section"]["is_maybeboard"], expected, "{name}");
        assert_eq!(
            rest_section(&app, &session, deck_id, name).await["is_maybeboard"],
            expected,
            "{name}"
        );
    }
    assert_eq!(
        rest_names(&app, &session, deck_id).await.len(),
        before.len() + 4
    );

    // A duplicate, a blank and an over-long name are refused, and nothing is added.
    for (name, message) in [
        ("Tokens".to_string(), "already exists"),
        ("   ".to_string(), "must not be empty"),
        ("s".repeat(101), "at most 100 characters"),
    ] {
        let error = tool_error(
            &change(
                &app,
                &key,
                "create_deck_section",
                deck_id,
                json!({ "name": name }),
            )
            .await,
        );
        assert!(error.contains(message), "{name}: {error}");
    }
    assert_eq!(
        rest_names(&app, &session, deck_id).await.len(),
        before.len() + 4
    );
}

#[tokio::test]
async fn update_deck_section_renames_flags_and_repositions() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-section-update@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({ "name": "Updates", "cards": [{ "card_id": WHITE_SENTINEL, "quantity": 2 }] }),
    )
    .await;

    // Renamed, addressed case-insensitively.
    let updated = structured(
        &change(
            &app,
            &key,
            "update_deck_section",
            deck_id,
            json!({ "section": "ramp", "new_name": " Mana Rocks " }),
        )
        .await,
    );
    assert_eq!(updated["section"]["name"], "Mana Rocks");
    let names = rest_names(&app, &session, deck_id).await;
    assert!(names.contains(&"Mana Rocks".to_string()), "{names:?}");
    assert!(!names.contains(&"Ramp".to_string()), "{names:?}");

    // Flipping the flag moves the section's cards out of the deck, without touching them.
    let updated = structured(
        &change(
            &app,
            &key,
            "update_deck_section",
            deck_id,
            json!({ "section": "Creatures", "is_maybeboard": true }),
        )
        .await,
    );
    assert_eq!(updated["section"]["is_maybeboard"], true);
    assert_eq!(updated["section"]["card_count"], 2);
    assert_eq!(updated["deck"]["card_count"], 0);
    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, "Creatures").await,
        Some((2, 0))
    );
    let (_, rest) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(rest["summary"]["total_cards"], 0);
    assert_eq!(rest["maybeboard_summary"]["total_cards"], 2);
    // …and back.
    let updated = structured(
        &change(
            &app,
            &key,
            "update_deck_section",
            deck_id,
            json!({ "section": "Creatures", "is_maybeboard": false }),
        )
        .await,
    );
    assert_eq!(updated["deck"]["card_count"], 2);

    // A position is stored as given; nothing else is renumbered.
    let lands_before = rest_section(&app, &session, deck_id, "Lands").await;
    let commander_before = rest_section(&app, &session, deck_id, "Commander").await;
    let updated = structured(
        &change(
            &app,
            &key,
            "update_deck_section",
            deck_id,
            json!({ "section": "Lands", "position": 0 }),
        )
        .await,
    );
    assert_eq!(updated["section"]["position"], 0);
    assert_ne!(lands_before["position"], 0);
    assert_eq!(
        rest_section(&app, &session, deck_id, "Lands").await["position"],
        0
    );
    assert_eq!(
        rest_section(&app, &session, deck_id, "Commander").await,
        commander_before
    );
    // Listed by position: "Lands" now sits right after "Commander" (the tie keeps creation
    // order), in the tool's answer and REST's read alike.
    let names = names_of(&updated["sections"]);
    assert_eq!(&names[..2], ["Commander", "Lands"]);
    assert_eq!(rest_names(&app, &session, deck_id).await, names);

    // Refusals, and nothing changes.
    let (_, before) = rest_deck(&app, &session, deck_id).await;
    for (arguments, message) in [
        (json!({ "section": "Lands" }), "at least one of"),
        (
            json!({ "section": "Lands", "position": -1 }),
            "between 0 and 10000",
        ),
        (
            json!({ "section": "Lands", "position": 10_001 }),
            "between 0 and 10000",
        ),
        (
            json!({ "section": "Lands", "new_name": "Creatures" }),
            "already exists",
        ),
        (
            json!({ "section": "Lands", "new_name": "  " }),
            "must not be empty",
        ),
        (
            json!({ "section": "Lands", "new_name": "s".repeat(101) }),
            "at most 100 characters",
        ),
        (
            json!({ "section": "Tokens", "new_name": "Tokens 2" }),
            "no section named 'Tokens'",
        ),
        (
            json!({ "section": "s".repeat(101), "position": 1 }),
            "at most 100 characters",
        ),
    ] {
        let error = tool_error(
            &change(
                &app,
                &key,
                "update_deck_section",
                deck_id,
                arguments.clone(),
            )
            .await,
        );
        assert!(error.contains(message), "{arguments}: {error}");
    }
    let unknown = tool_error(
        &change(
            &app,
            &key,
            "update_deck_section",
            deck_id,
            json!({ "section": "Tokens", "position": 1 }),
        )
        .await,
    );
    // The unknown-section error lists the deck's own sections.
    assert!(unknown.contains("Mana Rocks"), "{unknown}");
    let (_, after) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(after["sections"], before["sections"]);
}

#[tokio::test]
async fn delete_deck_section_refiles_into_the_fallback_and_keeps_the_last() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-section-delete@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({
            "name": "Deletes",
            "cards": [
                { "card_id": WHITE_SENTINEL, "quantity": 2 },
                { "card_id": WHITE_SENTINEL, "section": "Commander", "foil": true },
                { "card_id": "dummy-dmb-0002", "quantity": 3 }
            ]
        }),
    )
    .await;

    // "Creatures" goes; its cards land in the first remaining section ("Commander"),
    // merging with the copy of the same printing already there.
    let deleted = structured(
        &change(
            &app,
            &key,
            "delete_deck_section",
            deck_id,
            json!({ "section": "creatures" }),
        )
        .await,
    );
    assert_eq!(
        deleted["deleted"],
        json!({ "name": "Creatures", "card_count": 2, "moved_to": "Commander" })
    );
    assert!(deleted.get("section").is_none(), "{deleted:?}");
    assert!(!names_of(&deleted["sections"]).contains(&"Creatures".to_string()));
    assert_eq!(section(&deleted["sections"], "Commander")["card_count"], 3);
    assert!(
        !rest_names(&app, &session, deck_id)
            .await
            .contains(&"Creatures".to_string())
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, "Commander").await,
        Some((2, 1))
    );
    // Nothing else moved; the deck still holds every copy.
    assert_eq!(
        rest_counts(&app, &session, deck_id, "dummy-dmb-0002", "Instants").await,
        Some((3, 0))
    );
    assert_eq!(deleted["deck"]["card_count"], 6);

    // An unknown section is refused and nothing is deleted.
    let count = rest_names(&app, &session, deck_id).await.len();
    let error = tool_error(
        &change(
            &app,
            &key,
            "delete_deck_section",
            deck_id,
            json!({ "section": "Creatures" }),
        )
        .await,
    );
    assert!(error.contains("no section named 'Creatures'"), "{error}");
    assert_eq!(rest_names(&app, &session, deck_id).await.len(), count);

    // Down to the last section: every copy follows into it, and it cannot be deleted.
    let names = rest_names(&app, &session, deck_id).await;
    let (last, others) = names.split_last().unwrap();
    for name in others {
        structured(
            &change(
                &app,
                &key,
                "delete_deck_section",
                deck_id,
                json!({ "section": name }),
            )
            .await,
        );
    }
    assert_eq!(
        rest_names(&app, &session, deck_id).await,
        std::slice::from_ref(last)
    );
    let error = tool_error(
        &change(
            &app,
            &key,
            "delete_deck_section",
            deck_id,
            json!({ "section": last }),
        )
        .await,
    );
    assert!(error.contains("at least one section"), "{error}");
    assert_eq!(
        rest_names(&app, &session, deck_id).await,
        std::slice::from_ref(last)
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, last).await,
        Some((2, 1))
    );
    assert_eq!(
        rest_counts(&app, &session, deck_id, "dummy-dmb-0002", last).await,
        Some((3, 0))
    );
}

#[tokio::test]
async fn reorder_deck_sections_takes_exactly_the_decks_sections() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-section-reorder@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Reorders" })).await;
    let names = rest_names(&app, &session, deck_id).await;

    // Reversed, one name in another case.
    let mut reversed: Vec<String> = names.iter().rev().cloned().collect();
    reversed[0] = reversed[0].to_uppercase();
    let reordered = structured(
        &change(
            &app,
            &key,
            "reorder_deck_sections",
            deck_id,
            json!({ "sections": reversed }),
        )
        .await,
    );
    let expected: Vec<String> = names.iter().rev().cloned().collect();
    assert_eq!(names_of(&reordered["sections"]), expected);
    let positions: Vec<i64> = reordered["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["position"].as_i64().unwrap())
        .collect();
    assert_eq!(positions, (0..names.len() as i64).collect::<Vec<_>>());
    assert_eq!(rest_names(&app, &session, deck_id).await, expected);

    // A list that is not exactly the deck's sections writes nothing.
    let (_, before) = rest_deck(&app, &session, deck_id).await;
    let mut missing = names.clone();
    missing.pop();
    let mut unknown = names.clone();
    unknown.push("Tokens".to_string());
    let mut repeated = names.clone();
    repeated.push(names[0].to_lowercase());
    let mut swapped = names.clone();
    swapped[0] = "Tokens".to_string();
    let over: Vec<String> = (0..201).map(|i| format!("s{i}")).collect();
    for (list, message) in [
        (missing, "missing: 'Maybeboard'"),
        (unknown, "no section named 'Tokens'"),
        (repeated, "named more than once: 'Commander'"),
        (swapped, "missing: 'Commander'"),
        (vec![], "between 1 and 200"),
        (over, "between 1 and 200"),
        (vec!["s".repeat(101)], "at most 100 characters"),
        (vec!["  ".to_string()], "must not be empty"),
    ] {
        let error = tool_error(
            &change(
                &app,
                &key,
                "reorder_deck_sections",
                deck_id,
                json!({ "sections": list }),
            )
            .await,
        );
        assert!(error.contains(message), "{message}: {error}");
        if message.contains("'") {
            assert!(error.contains("nothing was changed"), "{error}");
            // The message names the deck's sections.
            assert!(error.contains("Creatures, "), "{error}");
        }
    }
    let (_, after) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(after["sections"], before["sections"]);
}

/// Create a section over REST (which only refuses an *exact* duplicate): the response.
async fn rest_create_section(app: &TestApp, session: &str, deck_id: i64, body: Value) -> Value {
    let (status, _, created) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/sections"),
            session,
            body,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created:?}");
    created
}

#[tokio::test]
async fn names_differing_only_in_case_are_refused_over_mcp_and_never_guessed() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-section-case@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({ "name": "Cases", "cards": [{ "card_id": WHITE_SENTINEL, "quantity": 2 }] }),
    )
    .await;

    // MCP never makes a pair only case tells apart: not on create, not on a rename.
    for (tool, arguments) in [
        ("create_deck_section", json!({ "name": "LANDS" })),
        ("create_deck_section", json!({ "name": " ramp " })),
        (
            "update_deck_section",
            json!({ "section": "Ramp", "new_name": "lands" }),
        ),
    ] {
        let error = tool_error(&change(&app, &key, tool, deck_id, arguments.clone()).await);
        assert!(error.contains("already exists"), "{arguments}: {error}");
        assert!(error.contains("ignoring case"), "{arguments}: {error}");
    }
    // A section may still change its own name's case.
    let recased = structured(
        &change(
            &app,
            &key,
            "update_deck_section",
            deck_id,
            json!({ "section": "Ramp", "new_name": "RAMP" }),
        )
        .await,
    );
    assert_eq!(recased["section"]["name"], "RAMP");

    // REST's uniqueness is exact, so the pair can exist.
    rest_create_section(&app, &session, deck_id, json!({ "name": "lands" })).await;
    let before = rest_names(&app, &session, deck_id).await;
    assert!(before.contains(&"Lands".to_string()) && before.contains(&"lands".to_string()));

    // A name matching both only ignoring case is refused by every by-name tool, naming the
    // candidates — never resolved to the first of them.
    for (tool, arguments) in [
        (
            "update_deck_section",
            json!({ "section": "LANDS", "position": 3 }),
        ),
        ("delete_deck_section", json!({ "section": "LANDS" })),
        ("get_deck", json!({ "section": "LANDS" })),
    ] {
        let error = tool_error(&change(&app, &key, tool, deck_id, arguments.clone()).await);
        assert!(error.contains("'LANDS' is ambiguous"), "{tool}: {error}");
        assert!(
            error.contains("'Lands'") && error.contains("'lands'"),
            "{tool}: {error}"
        );
        assert!(error.contains("exact name"), "{tool}: {error}");
    }
    let mut order = before.clone();
    let at = order.iter().position(|n| n == "lands").unwrap();
    order[at] = "LANDS".to_string();
    let error = tool_error(
        &change(
            &app,
            &key,
            "reorder_deck_sections",
            deck_id,
            json!({ "sections": order }),
        )
        .await,
    );
    assert!(error.contains("ambiguous"), "{error}");
    // The card tools report it on the item, and create no third variant.
    for (tool, item) in [
        (
            "add_deck_cards",
            json!({ "card_id": WHITE_SENTINEL, "section": "LANDS" }),
        ),
        (
            "remove_deck_cards",
            json!({ "card_id": WHITE_SENTINEL, "section": "LANDS" }),
        ),
        (
            "move_deck_cards",
            json!({ "card_id": WHITE_SENTINEL, "to_section": "LANDS" }),
        ),
    ] {
        let answer =
            structured(&change(&app, &key, tool, deck_id, json!({ "items": [item] })).await);
        assert_eq!(answer["created_sections"], json!([]), "{tool}");
        let error = answer["items"][0]["error"].as_str().unwrap_or_default();
        assert!(error.contains("'LANDS' is ambiguous"), "{tool}: {answer}");
    }
    assert_eq!(rest_names(&app, &session, deck_id).await, before);
    assert_eq!(
        rest_counts(&app, &session, deck_id, WHITE_SENTINEL, "Creatures").await,
        Some((2, 0))
    );

    // The exact name still resolves, to that section only.
    let deleted = structured(
        &change(
            &app,
            &key,
            "delete_deck_section",
            deck_id,
            json!({ "section": "lands" }),
        )
        .await,
    );
    assert_eq!(deleted["deleted"]["name"], "lands");
    let after = rest_names(&app, &session, deck_id).await;
    assert!(after.contains(&"Lands".to_string()), "{after:?}");
    assert!(!after.contains(&"lands".to_string()), "{after:?}");
    // With one left, the case-insensitive name finds it again.
    let moved = structured(
        &change(
            &app,
            &key,
            "update_deck_section",
            deck_id,
            json!({ "section": "LANDS", "position": 3 }),
        )
        .await,
    );
    assert_eq!(moved["section"]["name"], "Lands");
}

#[tokio::test]
async fn a_section_appended_after_one_at_the_top_position_does_not_overflow() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-section-overflow@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Overflow" })).await;
    // REST stores any i32 position.
    let lands = rest_section(&app, &session, deck_id, "Lands").await;
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/sections/{}", lands["id"]),
            &session,
            json!({ "position": i32::MAX }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // Appending after it saturates rather than overflowing (a debug-build panic, or a wrap
    // to i32::MIN that would list the new section first) — over REST and over MCP alike.
    let created = rest_create_section(&app, &session, deck_id, json!({ "name": "Tokens" })).await;
    assert_eq!(created["position"], i32::MAX);
    let created = structured(
        &change(
            &app,
            &key,
            "create_deck_section",
            deck_id,
            json!({ "name": "Emblems" }),
        )
        .await,
    );
    assert_eq!(created["section"]["position"], i32::MAX);
    let names = rest_names(&app, &session, deck_id).await;
    assert_ne!(names.first().map(String::as_str), Some("Tokens"));
    assert_ne!(names.first().map(String::as_str), Some("Emblems"));
}

#[tokio::test]
async fn another_users_deck_is_not_found_for_every_section_and_printing_tool() {
    let app = mcp_app().await;
    let (session_a, key_a) = deck_user(&app, "mcp-section-a@example.com").await;
    let (_, key_b) = deck_user(&app, "mcp-section-b@example.com").await;
    let deck_id = new_deck(
        &app,
        &key_a,
        json!({ "name": "Mine", "cards": [{ "card_id": "dummy-dmb-0080" }] }),
    )
    .await;
    let names = rest_names(&app, &session_a, deck_id).await;
    let (_, before) = rest_deck(&app, &session_a, deck_id).await;

    for (tool, arguments) in [
        ("create_deck_section", json!({ "name": "Stolen" })),
        (
            "update_deck_section",
            json!({ "section": "Lands", "new_name": "Stolen" }),
        ),
        ("delete_deck_section", json!({ "section": "Artifacts" })),
        ("reorder_deck_sections", json!({ "sections": names })),
        (
            "change_deck_card_printings",
            json!({ "items": [{ "card_id": "dummy-dmb-0080", "new_card_id": "dummy-dmu-0013" }] }),
        ),
    ] {
        let message = tool_error(&change(&app, &key_b, tool, deck_id, arguments.clone()).await);
        assert_eq!(message, "deck not found", "{tool}");
        // An id that exists nowhere reads exactly the same.
        let message = tool_error(&change(&app, &key_b, tool, 999_999, arguments).await);
        assert_eq!(message, "deck not found", "{tool}");
    }
    let (status, after) = rest_deck(&app, &session_a, deck_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after["name"], "Mine");
    assert_eq!(after["sections"], before["sections"]);
    assert_eq!(after["cards"], before["cards"]);
}

#[tokio::test]
async fn an_out_of_range_deck_id_is_refused_by_every_section_and_printing_tool() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-section-range@example.com").await;
    for deck_id in [
        json!(0),
        json!(-1),
        json!(2_147_483_648_i64),
        json!(i64::MAX),
    ] {
        for (tool, extra) in [
            ("create_deck_section", json!({ "name": "Tokens" })),
            (
                "update_deck_section",
                json!({ "section": "Lands", "position": 1 }),
            ),
            ("delete_deck_section", json!({ "section": "Lands" })),
            ("reorder_deck_sections", json!({ "sections": ["Lands"] })),
            (
                "change_deck_card_printings",
                json!({ "items": [{ "card_id": "dummy-dmb-0080", "new_card_id": "dummy-dmu-0013" }] }),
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

#[tokio::test]
async fn a_read_only_key_changes_no_section_or_printing() {
    let app = mcp_app().await;
    let (session, read_key) = user_with_key(&app, "mcp-section-ro@example.com", "read").await;
    let (status, _, created) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &session,
            json!({ "name": "Read-only sections" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created:?}");
    let deck_id = created["id"].as_i64().unwrap();
    let (_, before) = rest_deck(&app, &session, deck_id).await;
    let names = names_of(&before["sections"]);
    let reversed: Vec<String> = names.iter().rev().cloned().collect();

    for (tool, arguments) in [
        ("create_deck_section", json!({ "name": "Tokens" })),
        (
            "update_deck_section",
            json!({ "section": "Lands", "new_name": "Ground", "is_maybeboard": true }),
        ),
        ("delete_deck_section", json!({ "section": "Lands" })),
        ("reorder_deck_sections", json!({ "sections": reversed })),
        (
            "change_deck_card_printings",
            json!({ "items": [{ "card_id": "dummy-dmb-0080", "new_card_id": "dummy-dmu-0013" }] }),
        ),
    ] {
        let message = tool_error(&change(&app, &read_key, tool, deck_id, arguments).await);
        assert!(message.contains("read-only"), "{tool}: {message}");
        assert!(message.contains("nothing was changed"), "{tool}: {message}");
    }
    let (_, after) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(after["sections"], before["sections"]);
    assert_eq!(after["updated_at"], before["updated_at"]);
}
