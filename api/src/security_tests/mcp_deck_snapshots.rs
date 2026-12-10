//! The MCP server's deck-snapshot tools — `list_deck_snapshots`, `snapshot_deck`,
//! `restore_deck_snapshot`, `delete_deck_snapshot` — and `compare_decks`' snapshot sides,
//! driven through the real router over the seeded dummy catalog: each answering what its REST
//! twin answers, a restore undone by restoring its `undo_snapshot`, ownership (a foreign deck
//! is "deck not found", another deck's snapshot "snapshot not found"), the manual cap as a
//! readable `isError`, and the read-only refusal of the three writes with nothing written.

use sea_orm::{EntityTrait, PaginatorTrait};

use super::harness::*;
use super::mcp::{BLUE_DRAKE, WHITE_SENTINEL, call, mcp_app, structured, tool_error};
use super::mcp_decks::{deck_user, new_deck, rest_deck};
use crate::entities::prelude::DeckSnapshot;

/// A card the starting deck does not hold.
const OTHER_CARD: &str = "dummy-dmb-0005";

/// A deck's contents as REST reads them: sorted `(section, card id, regular, foil)`, plus the
/// section names in order.
async fn contents(
    app: &TestApp,
    session: &str,
    deck_id: i64,
) -> (Vec<String>, Vec<(String, String, i64, i64)>) {
    let (status, detail) = rest_deck(app, session, deck_id).await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    let sections = detail["sections"].as_array().expect("sections");
    let name_of = |id: &Value| -> String {
        sections
            .iter()
            .find(|s| &s["id"] == id)
            .and_then(|s| s["name"].as_str())
            .expect("section")
            .to_string()
    };
    let mut rows: Vec<(String, String, i64, i64)> = detail["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .map(|card| {
            (
                name_of(&card["section_id"]),
                card["card"]["id"].as_str().expect("id").to_string(),
                card["quantity"].as_i64().expect("quantity"),
                card["foil_quantity"].as_i64().expect("foil"),
            )
        })
        .collect();
    rows.sort();
    let names = sections
        .iter()
        .map(|s| s["name"].as_str().expect("name").to_string())
        .collect();
    (names, rows)
}

/// A Modern deck with 2 Sentinels and a foil Drake.
async fn starting_deck(app: &TestApp, key: &str, name: &str) -> i64 {
    let deck_id = new_deck(app, key, json!({ "name": name, "format": "Modern" })).await;
    structured(
        &call(
            app,
            key,
            "add_deck_cards",
            json!({
                "deck_id": deck_id,
                "items": [
                    { "card_id": WHITE_SENTINEL, "quantity": 2 },
                    { "card_id": BLUE_DRAKE, "foil": true }
                ]
            }),
        )
        .await,
    );
    deck_id
}

/// An edit after the snapshot: one Sentinel out, a new card in, a new section.
async fn edit(app: &TestApp, key: &str, deck_id: i64) {
    structured(
        &call(
            app,
            key,
            "remove_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL }] }),
        )
        .await,
    );
    structured(
        &call(
            app,
            key,
            "add_deck_cards",
            json!({
                "deck_id": deck_id,
                "items": [{ "card_id": OTHER_CARD, "quantity": 3, "section": "Tech" }]
            }),
        )
        .await,
    );
}

async fn snapshot_count(app: &TestApp) -> u64 {
    DeckSnapshot::find().count(&app.state.db).await.unwrap()
}

#[tokio::test]
async fn snapshot_restore_and_undo_round_trip_against_rest() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-snap@example.com").await;
    let deck_id = starting_deck(&app, &key, "Snapped").await;
    let before = contents(&app, &session, deck_id).await;

    // Take one, labelled.
    let taken = structured(
        &call(
            &app,
            &key,
            "snapshot_deck",
            json!({ "deck_id": deck_id, "label": "  Before the swap  " }),
        )
        .await,
    );
    assert_eq!(taken["deck"]["deck_id"], deck_id);
    assert_eq!(taken["deck"]["name"], "Snapped");
    assert_eq!(
        taken["deck"]["url"],
        format!("https://sitemap.test/decks/mtg/{deck_id}")
    );
    let snap = &taken["snapshot"];
    assert_eq!(snap["label"], "Before the swap");
    assert_eq!(snap["origin"], "manual");
    assert_eq!(snap["card_count"], 3);
    let snap_id = snap["snapshot_id"].as_i64().expect("snapshot_id");

    // Listed as REST lists it, with the caps.
    let listed = structured(
        &call(
            &app,
            &key,
            "list_deck_snapshots",
            json!({ "deck_id": deck_id }),
        )
        .await,
    );
    assert_eq!(listed["max_manual"], 25);
    assert_eq!(listed["max_auto"], 5);
    assert_eq!(listed["max_assistant"], 5);
    let (status, _, rest) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}/snapshots"), &session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    let ids = |rows: &Value, key: &str| -> Vec<i64> {
        rows.as_array()
            .expect("rows")
            .iter()
            .map(|r| r[key].as_i64().unwrap())
            .collect()
    };
    assert_eq!(
        ids(&listed["snapshots"], "snapshot_id"),
        ids(&rest["data"], "id")
    );
    // Newest first: this one, then the assistant snapshot `starting_deck`'s first card edit
    // took on the quiet deck (`mcp_deck_autosnapshot`).
    let listed_ids = ids(&listed["snapshots"], "snapshot_id");
    assert_eq!(listed_ids.len(), 2, "{listed:?}");
    assert_eq!(listed_ids[0], snap_id);
    assert_eq!(listed["snapshots"][1]["origin"], "assistant");

    edit(&app, &key, deck_id).await;
    let edited = contents(&app, &session, deck_id).await;
    assert_ne!(edited, before);

    // "What changed since": the same deck on both sides, the snapshot as base — the REST
    // snapshot diff exactly.
    let since = structured(
        &call(
            &app,
            &key,
            "compare_decks",
            json!({ "deck_id": deck_id, "other_deck_id": deck_id, "snapshot_id": snap_id }),
        )
        .await,
    );
    let (status, _, rest) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}/diff"),
            &session,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(since["summary"], rest["diff"]["summary"]);
    let lines = |cards: &Value| -> Vec<(String, String, i64)> {
        cards
            .as_array()
            .expect("entries")
            .iter()
            .map(|e| {
                (
                    e["name"].as_str().unwrap().to_string(),
                    e["change"].as_str().unwrap().to_string(),
                    e["delta"].as_i64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(lines(&since["cards"]), lines(&rest["diff"]["cards"]));
    let changes: Vec<&str> = since["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["change"].as_str().unwrap())
        .collect();
    assert_eq!(changes, ["added", "changed"]);
    assert_eq!(since["base"]["snapshot"]["snapshot_id"], snap_id);
    assert_eq!(since["base"]["missing"], json!([]));
    assert_eq!(since["base"]["total_cards"], 3);
    assert!(since["other"].get("snapshot").is_none(), "{since:?}");
    assert_eq!(since["other"]["total_cards"], 5);
    // The restore preview is the same diff the other way round.
    let preview = structured(
        &call(
            &app,
            &key,
            "compare_decks",
            json!({
                "deck_id": deck_id,
                "other_deck_id": deck_id,
                "other_snapshot_id": snap_id
            }),
        )
        .await,
    );
    let preview_changes: Vec<(String, i64)> = lines(&preview["cards"])
        .into_iter()
        .map(|(name, _, delta)| (name, delta))
        .collect();
    let since_changes: Vec<(String, i64)> = lines(&since["cards"])
        .into_iter()
        .map(|(name, _, delta)| (name, -delta))
        .collect();
    let mut a = preview_changes;
    let mut b = since_changes;
    a.sort();
    b.sort();
    assert_eq!(a, b);
    // A snapshot against itself has no differences.
    let same = structured(
        &call(
            &app,
            &key,
            "compare_decks",
            json!({
                "deck_id": deck_id,
                "other_deck_id": deck_id,
                "snapshot_id": snap_id,
                "other_snapshot_id": snap_id
            }),
        )
        .await,
    );
    assert_eq!(same["cards"], json!([]));

    // Restore: the deck is the snapshot again, header untouched, with an undo snapshot.
    let restored = structured(
        &call(
            &app,
            &key,
            "restore_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": snap_id }),
        )
        .await,
    );
    assert_eq!(restored["deck"]["deck_id"], deck_id);
    assert_eq!(restored["deck"]["name"], "Snapped");
    assert_eq!(restored["deck"]["format"], "Modern");
    assert_eq!(restored["deck"]["card_count"], 3);
    assert_eq!(restored["restored"]["snapshot_id"], snap_id);
    assert_eq!(restored["restored_cards"], 3);
    assert_eq!(restored["skipped"], json!([]));
    let undo = &restored["undo_snapshot"];
    assert_eq!(undo["origin"], "auto");
    assert_eq!(undo["card_count"], 5);
    assert!(
        undo["label"].as_str().unwrap().contains("Before the swap"),
        "{undo:?}"
    );
    assert_eq!(contents(&app, &session, deck_id).await, before);

    // Restoring the undo snapshot puts the edit back.
    let undo_id = undo["snapshot_id"].as_i64().unwrap();
    structured(
        &call(
            &app,
            &key,
            "restore_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": undo_id }),
        )
        .await,
    );
    assert_eq!(contents(&app, &session, deck_id).await, edited);

    // Delete: the snapshot goes, the deck stays.
    let deleted = structured(
        &call(
            &app,
            &key,
            "delete_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": snap_id }),
        )
        .await,
    );
    assert_eq!(deleted["deleted"]["snapshot_id"], snap_id);
    assert_eq!(deleted["deleted"]["label"], "Before the swap");
    assert_eq!(contents(&app, &session, deck_id).await, edited);
    let listed = structured(
        &call(
            &app,
            &key,
            "list_deck_snapshots",
            json!({ "deck_id": deck_id }),
        )
        .await,
    );
    assert!(
        !ids(&listed["snapshots"], "snapshot_id").contains(&snap_id),
        "{listed:?}"
    );
    let message = tool_error(
        &call(
            &app,
            &key,
            "restore_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": snap_id }),
        )
        .await,
    );
    assert_eq!(message, "snapshot not found");
}

#[tokio::test]
async fn snapshots_are_scoped_to_the_callers_deck() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-snap-scope@example.com").await;
    let mine = starting_deck(&app, &key, "Mine").await;
    let second = starting_deck(&app, &key, "Second").await;
    let second_snap = structured(
        &call(&app, &key, "snapshot_deck", json!({ "deck_id": second })).await,
    )["snapshot"]["snapshot_id"]
        .as_i64()
        .unwrap();
    let mine_snap = structured(
        &call(&app, &key, "snapshot_deck", json!({ "deck_id": mine })).await,
    )["snapshot"]["snapshot_id"]
        .as_i64()
        .unwrap();
    let (_, stranger) = deck_user(&app, "mcp-snap-stranger@example.com").await;
    let theirs = starting_deck(&app, &stranger, "Theirs").await;
    let their_snap = structured(
        &call(
            &app,
            &stranger,
            "snapshot_deck",
            json!({ "deck_id": theirs }),
        )
        .await,
    )["snapshot"]["snapshot_id"]
        .as_i64()
        .unwrap();
    let before = snapshot_count(&app).await;

    // Someone else's deck (or an unknown one) is "deck not found" for every tool — even with
    // that deck's own snapshot.
    for (tool, arguments) in [
        ("list_deck_snapshots", json!({ "deck_id": theirs })),
        ("snapshot_deck", json!({ "deck_id": theirs })),
        (
            "restore_deck_snapshot",
            json!({ "deck_id": theirs, "snapshot_id": their_snap }),
        ),
        (
            "delete_deck_snapshot",
            json!({ "deck_id": theirs, "snapshot_id": their_snap }),
        ),
        ("list_deck_snapshots", json!({ "deck_id": 999_999 })),
        (
            "compare_decks",
            json!({ "deck_id": theirs, "other_deck_id": mine, "snapshot_id": their_snap }),
        ),
        (
            "compare_decks",
            json!({ "deck_id": mine, "other_deck_id": theirs, "other_snapshot_id": their_snap }),
        ),
    ] {
        let message = tool_error(&call(&app, &key, tool, arguments.clone()).await);
        assert_eq!(message, "deck not found", "{tool} {arguments}");
    }

    // Another deck's snapshot — the user's own other deck, or someone else's — and an unknown
    // one are "snapshot not found".
    for snapshot_id in [second_snap, their_snap, 999_999] {
        for (tool, arguments) in [
            (
                "restore_deck_snapshot",
                json!({ "deck_id": mine, "snapshot_id": snapshot_id }),
            ),
            (
                "delete_deck_snapshot",
                json!({ "deck_id": mine, "snapshot_id": snapshot_id }),
            ),
            (
                "compare_decks",
                json!({ "deck_id": mine, "other_deck_id": mine, "snapshot_id": snapshot_id }),
            ),
            (
                "compare_decks",
                json!({
                    "deck_id": mine,
                    "other_deck_id": second,
                    "snapshot_id": mine_snap,
                    "other_snapshot_id": if snapshot_id == second_snap { mine_snap } else { snapshot_id }
                }),
            ),
        ] {
            let message = tool_error(&call(&app, &key, tool, arguments.clone()).await);
            assert_eq!(message, "snapshot not found", "{tool} {arguments}");
        }
    }
    assert_eq!(snapshot_count(&app).await, before);

    // A snapshot of the other deck on the other side is fine.
    let diff = structured(
        &call(
            &app,
            &key,
            "compare_decks",
            json!({
                "deck_id": mine,
                "other_deck_id": second,
                "snapshot_id": mine_snap,
                "other_snapshot_id": second_snap
            }),
        )
        .await,
    );
    assert_eq!(diff["cards"], json!([]));
    assert_eq!(diff["other"]["snapshot"]["snapshot_id"], second_snap);

    // Bad ids and labels are refused before any work.
    for (tool, arguments, expected) in [
        (
            "restore_deck_snapshot",
            json!({ "deck_id": mine, "snapshot_id": 0 }),
            "snapshot_id must be a positive integer",
        ),
        (
            "compare_decks",
            json!({ "deck_id": mine, "other_deck_id": mine, "other_snapshot_id": -1 }),
            "other_snapshot_id must be a positive integer",
        ),
        (
            "snapshot_deck",
            json!({ "deck_id": mine, "label": "l".repeat(101) }),
            "label must be at most 100 characters",
        ),
    ] {
        let message = tool_error(&call(&app, &key, tool, arguments.clone()).await);
        assert_eq!(message, expected, "{tool} {arguments}");
    }
    assert_eq!(snapshot_count(&app).await, before);
}

#[tokio::test]
async fn the_manual_cap_is_a_readable_refusal() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-snap-cap@example.com").await;
    let deck_id = starting_deck(&app, &key, "Capped").await;
    for i in 0..25 {
        structured(
            &call(
                &app,
                &key,
                "snapshot_deck",
                json!({ "deck_id": deck_id, "label": format!("s{i}") }),
            )
            .await,
        );
    }
    let message =
        tool_error(&call(&app, &key, "snapshot_deck", json!({ "deck_id": deck_id })).await);
    assert!(message.contains("at most 25 snapshots"), "{message}");
    assert!(message.contains("delete one first"), "{message}");
    // The 25 manual ones, plus the assistant snapshot `starting_deck`'s first card edit took —
    // its own budget, which the manual cap neither counts nor refuses.
    assert_eq!(snapshot_count(&app).await, 26);
}

#[tokio::test]
async fn a_read_only_credential_lists_snapshots_but_writes_none() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-snap-ro@example.com").await;
    let deck_id = starting_deck(&app, &key, "Read only").await;
    let snap_id = structured(
        &call(&app, &key, "snapshot_deck", json!({ "deck_id": deck_id })).await,
    )["snapshot"]["snapshot_id"]
        .as_i64()
        .unwrap();
    edit(&app, &key, deck_id).await;
    let edited = contents(&app, &session, deck_id).await;
    let before = snapshot_count(&app).await;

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

    let listed = structured(
        &call(
            &app,
            &read_key,
            "list_deck_snapshots",
            json!({ "deck_id": deck_id }),
        )
        .await,
    );
    assert_eq!(listed["snapshots"][0]["snapshot_id"], snap_id);
    structured(
        &call(
            &app,
            &read_key,
            "compare_decks",
            json!({ "deck_id": deck_id, "other_deck_id": deck_id, "snapshot_id": snap_id }),
        )
        .await,
    );
    for tool in [
        "snapshot_deck",
        "restore_deck_snapshot",
        "delete_deck_snapshot",
    ] {
        let message = tool_error(
            &call(
                &app,
                &read_key,
                tool,
                json!({ "deck_id": deck_id, "snapshot_id": snap_id }),
            )
            .await,
        );
        assert!(message.contains("read-only"), "{tool}: {message}");
        assert!(message.contains("nothing was changed"), "{tool}: {message}");
    }
    assert_eq!(snapshot_count(&app).await, before);
    assert_eq!(contents(&app, &session, deck_id).await, edited);
}
