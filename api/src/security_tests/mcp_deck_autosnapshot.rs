//! The **assistant snapshot** (issue #774): before an MCP tool changes an existing deck's cards
//! or sections, TCGLense saves an `assistant` snapshot of the deck — unless the deck's newest one
//! is younger than the quiet window — and returns it as `auto_snapshot`. Driven through the real
//! router over the seeded dummy catalog: each of the eight editing tools takes exactly one on a
//! quiet deck (holding the pre-edit state) and none inside the window; the kind has its own
//! budget, so a burst never prunes a restore's undo (`auto`) or a `manual` snapshot and a restore
//! never prunes an assistant one; restoring one rolls the edit back and its undo is named by
//! date; a preview, the non-editing deck tools, a refused call (read-only credential, a foreign
//! deck, a bad argument, and a refusal the deck's sections decide — a name clash, a reorder
//! leaving a section out, deleting the only section, the section cap) and the REST deck writes
//! take none.

use chrono::{Duration, Utc};
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};

use super::harness::*;
use super::mcp::{BLUE_DRAKE, WHITE_SENTINEL, call, mcp_app, structured, tool_error};
use super::mcp_decks::{deck_user, new_deck, rest_deck};
use crate::entities::prelude::{DeckSection, DeckSnapshot};
use crate::entities::{deck_section, deck_snapshot};

/// A card the starting deck does not hold.
const OTHER_CARD: &str = "dummy-dmb-0005";
/// The reprint pair: one gameplay card, two printings.
const RELIC_DMB: &str = "dummy-dmb-0080";
const RELIC_DMU: &str = "dummy-dmu-0013";
/// The fixed label of an assistant snapshot.
const LABEL: &str = "Before an assistant's edit";

/// `(section names in order, sorted (section, card id, regular, foil))` of a deck-detail body —
/// the deck read and a snapshot read's `deck` share the shape.
type Contents = (Vec<String>, Vec<(String, String, i64, i64)>);

fn contents_of(detail: &Value) -> Contents {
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

/// The deck as REST reads it now.
async fn contents(app: &TestApp, session: &str, deck_id: i64) -> Contents {
    let (status, detail) = rest_deck(app, session, deck_id).await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    contents_of(&detail)
}

/// A snapshot's contents as REST reads it.
async fn snapshot_contents(app: &TestApp, session: &str, deck_id: i64, id: i64) -> Contents {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}/snapshots/{id}"), session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    contents_of(&body["deck"])
}

/// A deck's snapshot ids of one origin, oldest first.
async fn ids_of(app: &TestApp, deck_id: i64, origin: &str) -> Vec<i64> {
    DeckSnapshot::find()
        .filter(deck_snapshot::Column::DeckId.eq(deck_id as i32))
        .filter(deck_snapshot::Column::Origin.eq(origin))
        .order_by_asc(deck_snapshot::Column::Id)
        .all(&app.state.db)
        .await
        .unwrap()
        .into_iter()
        .map(|row| i64::from(row.id))
        .collect()
}

/// Every assistant snapshot in the database, any deck.
async fn all_assistant(app: &TestApp) -> usize {
    DeckSnapshot::find()
        .filter(deck_snapshot::Column::Origin.eq("assistant"))
        .all(&app.state.db)
        .await
        .unwrap()
        .len()
}

/// Age every snapshot of the deck past the quiet window, as if the assistant had been idle.
async fn go_quiet(app: &TestApp, deck_id: i64) {
    DeckSnapshot::update_many()
        .col_expr(
            deck_snapshot::Column::CreatedAt,
            Expr::value(Utc::now() - Duration::minutes(31)),
        )
        .filter(deck_snapshot::Column::DeckId.eq(deck_id as i32))
        .filter(deck_snapshot::Column::Origin.eq("assistant"))
        .exec(&app.state.db)
        .await
        .unwrap();
}

/// A deck with 2 Sentinels and a foil Drake in "Main" and a Relic in "Artifacts", made by
/// `create_deck` (which takes no assistant snapshot).
async fn starting_deck(app: &TestApp, key: &str, name: &str) -> i64 {
    new_deck(
        app,
        key,
        json!({
            "name": name,
            "format": "Modern",
            "cards": [
                { "card_id": WHITE_SENTINEL, "quantity": 2, "section": "Main" },
                { "card_id": BLUE_DRAKE, "foil": true, "section": "Main" },
                { "card_id": RELIC_DMB, "section": "Artifacts" }
            ]
        }),
    )
    .await
}

/// A real edit on a quiet deck: it takes one assistant snapshot holding the deck as it was
/// just before, returned as `auto_snapshot`, and the deck keeps at most five.
async fn edit_takes_one(
    app: &TestApp,
    session: &str,
    key: &str,
    deck_id: i64,
    tool: &str,
    arguments: Value,
) -> i64 {
    go_quiet(app, deck_id).await;
    let before = contents(app, session, deck_id).await;
    let had = ids_of(app, deck_id, "assistant").await;
    let answer = structured(&call(app, key, tool, arguments).await);
    let snapshot = &answer["auto_snapshot"];
    assert_eq!(snapshot["origin"], "assistant", "{tool}: {answer:?}");
    assert_eq!(snapshot["label"], LABEL, "{tool}");
    let id = snapshot["snapshot_id"].as_i64().expect("snapshot_id");
    let now = ids_of(app, deck_id, "assistant").await;
    assert_eq!(now.last(), Some(&id), "{tool}");
    assert_eq!(now.len(), (had.len() + 1).min(5), "{tool}");
    assert_eq!(
        snapshot_contents(app, session, deck_id, id).await,
        before,
        "{tool}: the snapshot holds the pre-edit deck"
    );
    assert_ne!(contents(app, session, deck_id).await, before, "{tool}");
    id
}

/// A real edit inside the window: no snapshot, no `auto_snapshot` key.
async fn edit_takes_none(app: &TestApp, key: &str, deck_id: i64, tool: &str, arguments: Value) {
    let had = ids_of(app, deck_id, "assistant").await;
    let answer = structured(&call(app, key, tool, arguments).await);
    assert!(answer.get("auto_snapshot").is_none(), "{tool}: {answer:?}");
    assert_eq!(ids_of(app, deck_id, "assistant").await, had, "{tool}");
}

#[tokio::test]
async fn each_deck_edit_tool_snapshots_a_quiet_deck_once_per_window() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-autosnap-each@example.com").await;
    let deck_id = starting_deck(&app, &key, "Edited").await;
    assert!(ids_of(&app, deck_id, "assistant").await.is_empty());

    // (tool, the first edit after a quiet period, a second edit inside the window)
    let steps: Vec<(&str, Value, Value)> = vec![
        (
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD, "section": "Main" }] }),
            json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD, "section": "Main" }] }),
        ),
        (
            "remove_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD }] }),
            json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD }] }),
        ),
        (
            "move_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL, "to_section": "Side" }] }),
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL, "to_section": "Main" }] }),
        ),
        (
            "change_deck_card_printings",
            json!({ "deck_id": deck_id, "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }] }),
            json!({ "deck_id": deck_id, "items": [{ "card_id": RELIC_DMU, "new_card_id": RELIC_DMB }] }),
        ),
        (
            "create_deck_section",
            json!({ "deck_id": deck_id, "name": "Tokens" }),
            json!({ "deck_id": deck_id, "name": "Extra" }),
        ),
        (
            "update_deck_section",
            json!({ "deck_id": deck_id, "section": "Tokens", "new_name": "Tokens 2" }),
            json!({ "deck_id": deck_id, "section": "Tokens 2", "position": 50 }),
        ),
        (
            "delete_deck_section",
            json!({ "deck_id": deck_id, "section": "Extra" }),
            json!({ "deck_id": deck_id, "section": "Side" }),
        ),
        (
            "reorder_deck_sections",
            // Filled in below from the deck's sections at that point.
            json!({ "deck_id": deck_id }),
            json!({ "deck_id": deck_id }),
        ),
    ];
    let mut taken = Vec::new();
    for (tool, mut first, mut second) in steps {
        if tool == "reorder_deck_sections" {
            // Every section the deck has (a Modern deck starts with its preset ones): reversed,
            // then back.
            let (mut names, _) = contents(&app, &session, deck_id).await;
            second["sections"] = json!(names.clone());
            names.reverse();
            first["sections"] = json!(names);
        }
        taken.push(edit_takes_one(&app, &session, &key, deck_id, tool, first).await);
        edit_takes_none(&app, &key, deck_id, tool, second).await;
    }
    // Eight taken; the kind keeps its five newest.
    assert_eq!(taken.len(), 8);
    assert_eq!(ids_of(&app, deck_id, "assistant").await, taken[3..]);
    // Listed faithfully, with the kind's own cap.
    let listed = structured(
        &call(
            &app,
            &key,
            "list_deck_snapshots",
            json!({ "deck_id": deck_id }),
        )
        .await,
    );
    assert_eq!(listed["max_assistant"], 5);
    assert_eq!(listed["snapshots"][0]["origin"], "assistant");
    assert_eq!(listed["snapshots"][0]["label"], LABEL);
    let (status, _, rest) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}/snapshots"), &session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(rest["data"][0]["origin"], "assistant");
    // Only this deck's window: another deck's first edit takes its own.
    let other = starting_deck(&app, &key, "Other").await;
    edit_takes_one(
        &app,
        &session,
        &key,
        other,
        "add_deck_cards",
        json!({ "deck_id": other, "items": [{ "card_id": OTHER_CARD }] }),
    )
    .await;
}

#[tokio::test]
async fn each_automatic_kind_prunes_only_its_own() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-autosnap-budget@example.com").await;
    let deck_id = starting_deck(&app, &key, "Budgets").await;
    let add =
        |n: i64| json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD, "quantity": n }] });

    // Two manual snapshots, then five restore undos (`auto`).
    let mut manual = Vec::new();
    for label in ["m1", "m2"] {
        let taken = structured(
            &call(
                &app,
                &key,
                "snapshot_deck",
                json!({ "deck_id": deck_id, "label": label }),
            )
            .await,
        );
        manual.push(taken["snapshot"]["snapshot_id"].as_i64().unwrap());
    }
    for _ in 0..5 {
        structured(
            &call(
                &app,
                &key,
                "restore_deck_snapshot",
                json!({ "deck_id": deck_id, "snapshot_id": manual[0] }),
            )
            .await,
        );
    }
    let autos = ids_of(&app, deck_id, "auto").await;
    assert_eq!(autos.len(), 5);
    // Five assistant snapshots, one per quiet period.
    for n in 1..=5 {
        edit_takes_one(&app, &session, &key, deck_id, "add_deck_cards", add(n)).await;
    }
    let assistants = ids_of(&app, deck_id, "assistant").await;
    assert_eq!(assistants.len(), 5);

    // A sixth assistant snapshot prunes only the oldest assistant one.
    let sixth = edit_takes_one(&app, &session, &key, deck_id, "add_deck_cards", add(1)).await;
    let mut expected = assistants[1..].to_vec();
    expected.push(sixth);
    assert_eq!(ids_of(&app, deck_id, "assistant").await, expected);
    assert_eq!(ids_of(&app, deck_id, "auto").await, autos);
    assert_eq!(ids_of(&app, deck_id, "manual").await, manual);

    // A restore's undo prunes only the oldest auto one — and takes no assistant snapshot,
    // even on a quiet deck.
    go_quiet(&app, deck_id).await;
    let restored = structured(
        &call(
            &app,
            &key,
            "restore_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": manual[1] }),
        )
        .await,
    );
    assert!(restored.get("auto_snapshot").is_none(), "{restored:?}");
    let undo = restored["undo_snapshot"]["snapshot_id"].as_i64().unwrap();
    let mut expected_autos = autos[1..].to_vec();
    expected_autos.push(undo);
    assert_eq!(ids_of(&app, deck_id, "auto").await, expected_autos);
    assert_eq!(ids_of(&app, deck_id, "assistant").await, expected);
    assert_eq!(ids_of(&app, deck_id, "manual").await, manual);
}

#[tokio::test]
async fn restoring_an_assistant_snapshot_undoes_the_edit() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-autosnap-undo@example.com").await;
    let deck_id = starting_deck(&app, &key, "Undone").await;
    let before = contents(&app, &session, deck_id).await;
    let snapshot_id = edit_takes_one(
        &app,
        &session,
        &key,
        deck_id,
        "remove_deck_cards",
        json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL, "quantity": 2 }] }),
    )
    .await;
    // A later edit inside the window is undone by the same snapshot.
    edit_takes_none(
        &app,
        &key,
        deck_id,
        "add_deck_cards",
        json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD, "section": "Tech" }] }),
    )
    .await;

    let restored = structured(
        &call(
            &app,
            &key,
            "restore_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": snapshot_id }),
        )
        .await,
    );
    assert_eq!(restored["restored"]["origin"], "assistant");
    assert_eq!(contents(&app, &session, deck_id).await, before);
    // Its undo is named by date, never by quoting the app's own label.
    let label = restored["undo_snapshot"]["label"].as_str().unwrap();
    assert!(
        label.starts_with("Before restoring the automatic snapshot of "),
        "{label}"
    );
    assert!(!label.contains(LABEL), "{label}");
    assert_eq!(restored["undo_snapshot"]["origin"], "auto");
    // The restore itself took no assistant snapshot.
    assert_eq!(ids_of(&app, deck_id, "assistant").await, [snapshot_id]);
}

#[tokio::test]
async fn a_preview_takes_none_and_leaves_the_window_open() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-autosnap-preview@example.com").await;
    let deck_id = starting_deck(&app, &key, "Previewed").await;
    for (tool, arguments) in [
        (
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD }] }),
        ),
        (
            "remove_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL }] }),
        ),
        (
            "move_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": BLUE_DRAKE, "to_section": "Side" }] }),
        ),
        (
            "change_deck_card_printings",
            json!({ "deck_id": deck_id, "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }] }),
        ),
        (
            "delete_deck_section",
            json!({ "deck_id": deck_id, "section": "Artifacts" }),
        ),
    ] {
        let mut previewed = arguments.clone();
        previewed["preview"] = json!(true);
        let answer = structured(&call(&app, &key, tool, previewed).await);
        assert_eq!(answer["preview"], true, "{tool}");
        assert!(answer.get("auto_snapshot").is_none(), "{tool}: {answer:?}");
        assert!(
            ids_of(&app, deck_id, "assistant").await.is_empty(),
            "{tool}"
        );
    }
    // The previews didn't use up the quiet window: the first real edit takes one.
    edit_takes_one(
        &app,
        &session,
        &key,
        deck_id,
        "add_deck_cards",
        json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD }] }),
    )
    .await;
}

#[tokio::test]
async fn the_other_deck_tools_and_rest_take_none() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-autosnap-others@example.com").await;
    let deck_id = starting_deck(&app, &key, "Untouched").await;
    let manual = structured(
        &call(&app, &key, "snapshot_deck", json!({ "deck_id": deck_id })).await,
    )["snapshot"]["snapshot_id"]
        .as_i64()
        .unwrap();
    let folder = structured(
        &call(&app, &key, "create_deck_folder", json!({ "name": "Box" })).await,
    )["folder_id"]
        .as_i64()
        .expect("folder_id");
    for (tool, arguments) in [
        (
            "update_deck",
            json!({ "deck_id": deck_id, "name": "Renamed", "description": "new" }),
        ),
        (
            "restore_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": manual }),
        ),
        (
            "import_deck",
            json!({ "provider": "moxfield", "content": "1 Card One (dmb) 1\n", "format": "text" }),
        ),
        (
            "create_deck",
            json!({ "name": "Fresh", "cards": [{ "card_id": OTHER_CARD }] }),
        ),
        ("copy_deck", json!({ "deck_id": deck_id })),
        (
            "move_deck_to_folder",
            json!({ "deck_id": deck_id, "folder_id": folder }),
        ),
        ("snapshot_deck", json!({ "deck_id": deck_id })),
    ] {
        let answer = structured(&call(&app, &key, tool, arguments).await);
        assert!(answer.get("auto_snapshot").is_none(), "{tool}: {answer:?}");
        assert_eq!(all_assistant(&app).await, 0, "{tool}");
    }

    // The REST deck writes — the web app's — never take one.
    let (status, detail) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(status, StatusCode::OK);
    let section = detail["sections"][0]["id"].as_i64().expect("section id");
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{OTHER_CARD}"),
            &session,
            json!({ "quantity": 3, "foil_quantity": 0, "section_id": section }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/sections"),
            &session,
            json!({ "name": "Considering", "is_maybeboard": true }),
        ),
    )
    .await;
    assert!(status.is_success(), "{status} {body:?}");
    assert_eq!(all_assistant(&app).await, 0);
}

#[tokio::test]
async fn a_refused_call_takes_none() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-autosnap-refused@example.com").await;
    let deck_id = starting_deck(&app, &key, "Guarded").await;
    let before = contents(&app, &session, deck_id).await;

    // A read-only credential is refused before anything runs.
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
    let edit = json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD }] });
    let message = tool_error(&call(&app, &read_key, "add_deck_cards", edit.clone()).await);
    assert!(message.contains("read-only"), "{message}");

    // Someone else's deck is the one "deck not found", for every editing tool.
    let (_, stranger) = deck_user(&app, "mcp-autosnap-stranger@example.com").await;
    for (tool, arguments) in [
        ("add_deck_cards", edit.clone()),
        (
            "remove_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL }] }),
        ),
        (
            "move_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL, "to_section": "Side" }] }),
        ),
        (
            "change_deck_card_printings",
            json!({ "deck_id": deck_id, "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }] }),
        ),
        (
            "create_deck_section",
            json!({ "deck_id": deck_id, "name": "Tokens" }),
        ),
        (
            "update_deck_section",
            json!({ "deck_id": deck_id, "section": "Main", "new_name": "Mine" }),
        ),
        (
            "delete_deck_section",
            json!({ "deck_id": deck_id, "section": "Artifacts" }),
        ),
        (
            "reorder_deck_sections",
            json!({ "deck_id": deck_id, "sections": ["Artifacts", "Main"] }),
        ),
    ] {
        let message = tool_error(&call(&app, &stranger, tool, arguments).await);
        assert_eq!(message, "deck not found", "{tool}");
    }
    // An argument refused before the deck is touched takes none either.
    let message = tool_error(
        &call(
            &app,
            &key,
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [] }),
        )
        .await,
    );
    assert!(message.contains("items must contain"), "{message}");
    assert_eq!(all_assistant(&app).await, 0);
    assert_eq!(contents(&app, &session, deck_id).await, before);

    // A whole-call refusal the deck's own sections decide is made before the snapshot too —
    // the same answer for a preview and a real call, and none taken. Names clashing (ignoring
    // case), a reorder that leaves a section out, an update that changes nothing:
    for (tool, arguments, phrase) in [
        (
            "create_deck_section",
            json!({ "deck_id": deck_id, "name": "main" }),
            "already exists",
        ),
        (
            "update_deck_section",
            json!({ "deck_id": deck_id, "section": "Main", "new_name": "ARTIFACTS" }),
            "already exists",
        ),
        (
            "update_deck_section",
            json!({ "deck_id": deck_id, "section": "Main" }),
            "give at least one of",
        ),
        (
            "reorder_deck_sections",
            json!({ "deck_id": deck_id, "sections": ["Main"] }),
            "missing: 'Commander'",
        ),
    ] {
        let message = tool_error(&call(&app, &key, tool, arguments).await);
        assert!(message.contains(phrase), "{tool}: {message}");
    }
    assert_eq!(all_assistant(&app).await, 0);
    assert_eq!(contents(&app, &session, deck_id).await, before);

    // Deleting a deck's only section (the core's 409).
    let lone = new_deck(&app, &key, json!({ "name": "Lone section" })).await;
    let keep = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(lone as i32))
        .order_by_asc(deck_section::Column::Id)
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("a seeded section");
    DeckSection::delete_many()
        .filter(deck_section::Column::DeckId.eq(lone as i32))
        .filter(deck_section::Column::Id.ne(keep.id))
        .exec(&app.state.db)
        .await
        .unwrap();
    for preview in [true, false] {
        let message = tool_error(
            &call(
                &app,
                &key,
                "delete_deck_section",
                json!({ "deck_id": lone, "section": keep.name, "preview": preview }),
            )
            .await,
        );
        assert_eq!(
            message, "a deck must have at least one section",
            "{preview}"
        );
    }
    assert_eq!(all_assistant(&app).await, 0);

    // The per-deck section cap (the core's 422): creating a section, and the add and the move
    // that would create their missing target section.
    let full = new_deck(&app, &key, json!({ "name": "Full house" })).await;
    let seeded = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(full as i32))
        .all(&app.state.db)
        .await
        .unwrap()
        .len();
    let now = Utc::now();
    DeckSection::insert_many((seeded..200).map(|n| deck_section::ActiveModel {
        deck_id: Set(full as i32),
        name: Set(format!("Extra {n}")),
        position: Set(1000 + n as i32),
        is_maybeboard: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }))
    .exec(&app.state.db)
    .await
    .unwrap();
    structured(
        &call(
            &app,
            &key,
            "add_deck_cards",
            json!({ "deck_id": full, "items": [{ "card_id": WHITE_SENTINEL, "section": "Extra 199" }] }),
        )
        .await,
    );
    // That real edit took the one snapshot the window allows; age it out so the refusals
    // below would each take one if they reached the snapshot.
    let full_before = contents(&app, &session, full).await;
    let assistant_before = all_assistant(&app).await;
    assert_eq!(assistant_before, 1);
    go_quiet(&app, full).await;
    let cap = "a deck can have at most 200 sections";
    for preview in [true, false] {
        for (tool, arguments) in [
            (
                "add_deck_cards",
                json!({ "deck_id": full, "items": [{ "card_id": BLUE_DRAKE, "section": "Brand new" }], "preview": preview }),
            ),
            (
                "move_deck_cards",
                json!({ "deck_id": full, "items": [{ "card_id": WHITE_SENTINEL, "to_section": "Brand new" }], "preview": preview }),
            ),
        ] {
            let message = tool_error(&call(&app, &key, tool, arguments).await);
            assert_eq!(message, cap, "{tool} {preview}");
        }
    }
    let message = tool_error(
        &call(
            &app,
            &key,
            "create_deck_section",
            json!({ "deck_id": full, "name": "Brand new" }),
        )
        .await,
    );
    assert_eq!(message, cap);
    assert_eq!(all_assistant(&app).await, assistant_before);
    assert_eq!(contents(&app, &session, full).await, full_before);

    // And the refusals burnt no quiet window: the next real edit takes its snapshot.
    edit_takes_one(
        &app,
        &session,
        &key,
        full,
        "add_deck_cards",
        json!({ "deck_id": full, "items": [{ "card_id": BLUE_DRAKE, "section": "Extra 199" }] }),
    )
    .await;
    let answer = structured(
        &call(
            &app,
            &key,
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": OTHER_CARD }] }),
        )
        .await,
    );
    assert_eq!(answer["auto_snapshot"]["origin"], "assistant", "{answer:?}");
}
