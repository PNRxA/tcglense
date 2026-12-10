//! `preview: true` on the MCP deck write tools (issue #774) — `add_deck_cards`,
//! `remove_deck_cards`, `move_deck_cards`, `change_deck_card_printings`, `delete_deck_section`,
//! `restore_deck_snapshot` and `import_deck` — driven through the real router over the seeded
//! dummy catalog. For each: a preview answers exactly what the real call then answers from the
//! same state (plus `preview: true`, minus the ids of rows that were never kept), and leaves every
//! deck table — `decks` (its `updated_at` included), `deck_sections`, `deck_cards`,
//! `deck_snapshots` — exactly as it was; items touching one card interact inside one preview;
//! a refused item doesn't poison the rest; a read-only credential and a foreign deck are refused
//! like the real call; a link import can't be previewed; and a preview spends the real call's
//! rate class.

use sea_orm::{EntityTrait, PaginatorTrait, QueryOrder};

use super::harness::*;
use super::mcp::{BLUE_DRAKE, WHITE_SENTINEL, call, mcp_app, structured, tool_error};
use super::mcp_decks::{deck_user, new_deck};
use crate::entities::prelude::{Deck, DeckCard, DeckSection, DeckSnapshot};
use crate::entities::{deck, deck_card, deck_section, deck_snapshot};

/// The reprint pair: one gameplay card, two printings.
const RELIC_DMB: &str = "dummy-dmb-0080";
const RELIC_DMU: &str = "dummy-dmu-0013";

/// Every deck table, row by row in id order — what a preview must leave exactly as it was.
async fn tables(app: &TestApp) -> String {
    let db = &app.state.db;
    let decks = Deck::find()
        .order_by_asc(deck::Column::Id)
        .all(db)
        .await
        .unwrap();
    let sections = DeckSection::find()
        .order_by_asc(deck_section::Column::Id)
        .all(db)
        .await
        .unwrap();
    let cards = DeckCard::find()
        .order_by_asc(deck_card::Column::Id)
        .all(db)
        .await
        .unwrap();
    let snapshots = DeckSnapshot::find()
        .order_by_asc(deck_snapshot::Column::Id)
        .all(db)
        .await
        .unwrap();
    format!("{decks:?}\n{sections:?}\n{cards:?}\n{snapshots:?}")
}

/// `value` with the keys at `paths` removed (a path is the keys from the root).
fn without(mut value: Value, paths: &[&[&str]]) -> Value {
    for path in paths {
        let (last, parents) = path.split_last().expect("a path");
        let mut node = &mut value;
        for key in parents {
            node = &mut node[*key];
        }
        if let Some(object) = node.as_object_mut() {
            object.remove(*last);
        }
    }
    value
}

/// Call `tool` as a preview, check it wrote nothing and is marked, then make the real call
/// and check the two answers agree but for `ignored` (and `preview`). Returns both.
async fn preview_then_real(
    app: &TestApp,
    key: &str,
    tool: &str,
    arguments: Value,
    ignored: &[&[&str]],
) -> (Value, Value) {
    let before = tables(app).await;
    let mut previewed = arguments.clone();
    previewed["preview"] = json!(true);
    let preview = structured(&call(app, key, tool, previewed).await);
    assert_eq!(preview["preview"], true, "{tool}: {preview:?}");
    assert_eq!(tables(app).await, before, "{tool}: a preview wrote");

    // A preview never takes the assistant snapshot a real deck edit may take first
    // (`mcp_deck_autosnapshot`), so the real answer's `auto_snapshot` has no twin.
    assert!(
        preview.get("auto_snapshot").is_none(),
        "{tool}: {preview:?}"
    );
    let real = structured(&call(app, key, tool, arguments).await);
    assert!(real.get("preview").is_none(), "{tool}: {real:?}");
    let mut paths: Vec<&[&str]> = vec![&["preview"], &["auto_snapshot"]];
    paths.extend_from_slice(ignored);
    assert_eq!(
        without(preview.clone(), &paths),
        without(real.clone(), &paths),
        "{tool}"
    );
    (preview, real)
}

/// Add cards over MCP (a real call).
async fn add(app: &TestApp, key: &str, deck_id: i64, items: Value) {
    structured(
        &call(
            app,
            key,
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": items }),
        )
        .await,
    );
}

#[tokio::test]
async fn a_removal_preview_saturates_and_composes_like_the_real_call() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-preview-remove@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Removals" })).await;
    add(
        &app,
        &key,
        deck_id,
        json!([{ "card_id": WHITE_SENTINEL, "quantity": 4 }, { "card_id": BLUE_DRAKE }]),
    )
    .await;

    // Remove 3 then 3 more of a 4-of: the second sees the first (1 left, then 0); an unknown
    // card is its own error and the rest still apply.
    let (preview, _) = preview_then_real(
        &app,
        &key,
        "remove_deck_cards",
        json!({
            "deck_id": deck_id,
            "items": [
                { "card_id": WHITE_SENTINEL, "quantity": 3 },
                { "card_id": "dummy-nope" },
                { "card_id": WHITE_SENTINEL, "quantity": 3 },
                { "card_id": BLUE_DRAKE, "section": "No such section" }
            ]
        }),
        &[],
    )
    .await;
    let items = preview["items"].as_array().unwrap();
    assert_eq!(items[0]["quantity"], 1);
    assert!(
        items[1]["error"]
            .as_str()
            .unwrap()
            .contains("unknown card_id")
    );
    assert_eq!(items[2]["quantity"], 0);
    assert!(items[3]["error"].as_str().unwrap().contains("no section"));
    assert_eq!(preview["deck"]["card_count"], 1);
    assert_eq!(preview["created_sections"], json!([]));
}

#[tokio::test]
async fn an_add_preview_creates_its_section_for_the_later_items_and_keeps_nothing() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-preview-add@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Adds" })).await;
    let sections_before = DeckSection::find().count(&app.state.db).await.unwrap();

    let (preview, _) = preview_then_real(
        &app,
        &key,
        "add_deck_cards",
        json!({
            "deck_id": deck_id,
            "items": [
                { "card_id": BLUE_DRAKE, "section": "Brand New" },
                { "card_id": "dummy-nope", "section": "Never Made" },
                { "card_id": BLUE_DRAKE, "section": "brand new", "quantity": 2 },
                { "card_id": WHITE_SENTINEL, "foil": true }
            ]
        }),
        &[],
    )
    .await;
    // The section the first item creates is the one the third lands in.
    assert_eq!(preview["created_sections"], json!(["Brand New"]));
    let items = preview["items"].as_array().unwrap();
    assert_eq!(items[0]["section"], "Brand New");
    assert_eq!(items[2]["section"], "Brand New");
    assert_eq!(items[2]["quantity"], 3);
    assert!(items[1]["error"].is_string());
    assert_eq!(items[3]["foil_quantity"], 1);
    assert_eq!(preview["deck"]["card_count"], 4);
    // The real call made the section once (the preview's was rolled back).
    assert_eq!(
        DeckSection::find().count(&app.state.db).await.unwrap(),
        sections_before + 1
    );
}

#[tokio::test]
async fn a_move_preview_moves_into_a_new_section_and_out_again() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-preview-move@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Moves" })).await;
    add(
        &app,
        &key,
        deck_id,
        json!([{ "card_id": WHITE_SENTINEL, "quantity": 2 }]),
    )
    .await;

    let (preview, _) = preview_then_real(
        &app,
        &key,
        "move_deck_cards",
        json!({
            "deck_id": deck_id,
            "items": [
                { "card_id": WHITE_SENTINEL, "to_section": "Holding" },
                // A source that doesn't resolve: refused, and its target never created.
                { "card_id": BLUE_DRAKE, "to_section": "Never Made" },
                { "card_id": "dummy-nope", "to_section": "Holding" },
                // Out of the section the first item created.
                { "card_id": WHITE_SENTINEL, "from_section": "Holding", "to_section": "Sideboard" }
            ]
        }),
        &[],
    )
    .await;
    let created = preview["created_sections"].as_array().unwrap();
    assert!(created.contains(&json!("Holding")), "{created:?}");
    assert!(!created.contains(&json!("Never Made")), "{created:?}");
    let items = preview["items"].as_array().unwrap();
    assert_eq!(items[0]["section"], "Holding");
    assert!(items[1]["error"].is_string());
    assert!(items[2]["error"].is_string());
    assert_eq!(items[3]["section"], "Sideboard");
    assert_eq!(items[3]["quantity"], 2);
}

#[tokio::test]
async fn a_printing_preview_chains_swaps_and_reports_a_refused_item() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-preview-printing@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({
            "name": "Swaps",
            "cards": [
                { "card_id": RELIC_DMB, "quantity": 2 },
                { "card_id": WHITE_SENTINEL }
            ]
        }),
    )
    .await;

    let (preview, _) = preview_then_real(
        &app,
        &key,
        "change_deck_card_printings",
        json!({
            "deck_id": deck_id,
            "items": [
                { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU },
                // A different card: refused on its item.
                { "card_id": WHITE_SENTINEL, "new_card_id": RELIC_DMU },
                // The printing the first item swapped in, swapped back.
                { "card_id": RELIC_DMU, "new_card_id": RELIC_DMB }
            ]
        }),
        &[],
    )
    .await;
    let items = preview["items"].as_array().unwrap();
    assert_eq!(items[0]["quantity"], 2);
    assert!(items[1]["error"].is_string());
    assert_eq!(items[2]["quantity"], 2);
    assert_eq!(items[2]["to"]["id"], RELIC_DMB);
}

#[tokio::test]
async fn a_section_delete_preview_names_where_the_cards_go() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-preview-section@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Sections" })).await;
    add(
        &app,
        &key,
        deck_id,
        json!([
            { "card_id": WHITE_SENTINEL, "quantity": 3 },
            { "card_id": WHITE_SENTINEL, "section": "Commander" }
        ]),
    )
    .await;

    let (preview, _) = preview_then_real(
        &app,
        &key,
        "delete_deck_section",
        json!({ "deck_id": deck_id, "section": "creatures" }),
        &[],
    )
    .await;
    assert_eq!(preview["deleted"]["name"], "Creatures");
    assert_eq!(preview["deleted"]["card_count"], 3);
    let moved_to = preview["deleted"]["moved_to"].as_str().unwrap();
    // Re-filed and merged with the copy already there.
    let sections = preview["sections"].as_array().unwrap();
    assert!(sections.iter().all(|s| s["name"] != "Creatures"));
    let target = sections.iter().find(|s| s["name"] == moved_to).unwrap();
    assert_eq!(target["card_count"], 4);

    // The deck's last section can't be deleted — refused like the real call, nothing written.
    let before = tables(&app).await;
    let lone = new_deck(&app, &key, json!({ "name": "Lone" })).await;
    let names: Vec<String> =
        structured(&call(&app, &key, "get_deck", json!({ "deck_id": lone })).await)["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_string())
            .collect();
    for name in &names[1..] {
        structured(
            &call(
                &app,
                &key,
                "delete_deck_section",
                json!({ "deck_id": lone, "section": name }),
            )
            .await,
        );
    }
    let after_setup = tables(&app).await;
    assert_ne!(after_setup, before);
    let refused = tool_error(
        &call(
            &app,
            &key,
            "delete_deck_section",
            json!({ "deck_id": lone, "section": names[0], "preview": true }),
        )
        .await,
    );
    assert!(refused.contains("at least one section"), "{refused}");
    assert_eq!(tables(&app).await, after_setup);
}

/// Take a manual snapshot over MCP: its id.
async fn snapshot(app: &TestApp, key: &str, deck_id: i64) -> i64 {
    structured(&call(app, key, "snapshot_deck", json!({ "deck_id": deck_id })).await)["snapshot"]
        ["snapshot_id"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
async fn a_restore_preview_leaves_no_snapshot_and_prunes_nothing() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-preview-restore@example.com").await;
    let deck_id = new_deck(
        &app,
        &key,
        json!({ "name": "Restores", "format": "Modern" }),
    )
    .await;
    add(
        &app,
        &key,
        deck_id,
        json!([{ "card_id": WHITE_SENTINEL, "quantity": 2 }]),
    )
    .await;
    let snap = snapshot(&app, &key, deck_id).await;
    add(
        &app,
        &key,
        deck_id,
        json!([{ "card_id": BLUE_DRAKE, "section": "Extra" }]),
    )
    .await;

    let restore = json!({ "deck_id": deck_id, "snapshot_id": snap });
    let (preview, real) = preview_then_real(
        &app,
        &key,
        "restore_deck_snapshot",
        restore.clone(),
        // The would-be `updated_at` is the preview's moment; the undo snapshot is the real
        // call's alone.
        &[&["deck", "updated_at"], &["undo_snapshot"]],
    )
    .await;
    assert!(preview.get("undo_snapshot").is_none(), "{preview:?}");
    assert!(real["undo_snapshot"]["snapshot_id"].is_i64(), "{real:?}");
    assert_eq!(preview["restored_cards"], 2);
    assert_eq!(preview["deck"]["card_count"], 2);
    assert_eq!(preview["restored"]["snapshot_id"], snap);

    // Fill the automatic budget (5), then preview once more: nothing taken, nothing pruned.
    for _ in 0..5 {
        structured(&call(&app, &key, "restore_deck_snapshot", restore.clone()).await);
    }
    let autos = DeckSnapshot::find().count(&app.state.db).await.unwrap();
    assert_eq!(
        autos, 7,
        "one manual + five automatic + the assistant snapshot the first add took"
    );
    let before = tables(&app).await;
    let mut previewed = restore.clone();
    previewed["preview"] = json!(true);
    let again = structured(&call(&app, &key, "restore_deck_snapshot", previewed).await);
    assert_eq!(again["preview"], true);
    assert_eq!(tables(&app).await, before);

    // Another deck's snapshot is the one "snapshot not found", previewed or not.
    let other = new_deck(&app, &key, json!({ "name": "Other" })).await;
    let before = tables(&app).await;
    let refused = tool_error(
        &call(
            &app,
            &key,
            "restore_deck_snapshot",
            json!({ "deck_id": other, "snapshot_id": snap, "preview": true }),
        )
        .await,
    );
    assert!(refused.contains("snapshot not found"), "{refused}");
    assert_eq!(tables(&app).await, before);
}

const LIST: &str =
    "Commander\n1 Card One (dmb) 1\n\nMainboard\n2 Card Two (dmb) 2 *F*\n1 Ghost (zzz) 999\n";

#[tokio::test]
async fn an_import_preview_creates_no_deck_and_has_no_deck_id() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-preview-import@example.com").await;
    let arguments =
        json!({ "provider": "moxfield", "content": LIST, "format": "text", "name": "From a list" });

    let (preview, real) = preview_then_real(
        &app,
        &key,
        "import_deck",
        arguments,
        &[
            &["deck", "deck_id"],
            &["deck", "url"],
            &["deck", "updated_at"],
        ],
    )
    .await;
    assert!(preview["deck"]["deck_id"].is_null(), "{preview:?}");
    assert!(preview["deck"]["url"].is_null(), "{preview:?}");
    assert_eq!(preview["deck"]["name"], "From a list");
    assert_eq!(preview["deck"]["card_count"], 3);
    assert_eq!(preview["matched_cards"], 2);
    assert_eq!(preview["unmatched_cards"], 1);
    assert!(real["deck"]["deck_id"].is_i64());
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 1);

    // A paste matching nothing is refused as the real call is: no deck either way.
    let before = tables(&app).await;
    let refused = tool_error(
        &call(
            &app,
            &key,
            "import_deck",
            json!({ "provider": "moxfield", "content": "1 Ghost (zzz) 999\n", "format": "text", "preview": true }),
        )
        .await,
    );
    assert!(!refused.contains("rate limited"), "{refused}");
    assert_eq!(tables(&app).await, before);
}

#[tokio::test]
async fn a_link_import_preview_is_refused_before_the_charge_and_the_fetch() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-preview-link@example.com").await;
    // More link previews than the Import burst: none is charged (nor fetched — the harness's
    // client would fail on the network, and the message would say so).
    for _ in 0..12 {
        let refused = tool_error(
            &call(
                &app,
                &key,
                "import_deck",
                json!({
                    "provider": "archidekt",
                    "url": "https://archidekt.com/decks/123456",
                    "preview": true
                }),
            )
            .await,
        );
        assert!(
            refused.contains("preview is not available for a link import"),
            "{refused}"
        );
    }
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 0);

    // A pasted preview spends the Import budget like the real call (a burst of 10 a user).
    let paste = json!({ "provider": "moxfield", "content": "1 Card One (dmb) 1\n", "format": "text", "preview": true });
    let mut passed = 0;
    let refusal = loop {
        let result = call(&app, &key, "import_deck", paste.clone()).await;
        if result["isError"] == true {
            break tool_error(&result);
        }
        assert_eq!(structured(&result)["preview"], true);
        passed += 1;
        assert!(passed < 20, "the Import class never limited a preview");
    };
    assert!((10..=12).contains(&passed), "{passed} previews passed");
    assert!(refusal.contains("rate limited"), "{refusal}");
    // The real call is in the same bucket, and no preview left a deck.
    let mut real = paste.clone();
    real["preview"] = json!(false);
    let message = tool_error(&call(&app, &key, "import_deck", real).await);
    assert!(message.contains("rate limited"), "{message}");
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 0);
}

#[tokio::test]
async fn a_preview_needs_write_scope_and_the_callers_own_deck() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-preview-scope@example.com").await;
    let (_, mallory) = deck_user(&app, "mcp-preview-mallory@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Mine" })).await;
    add(
        &app,
        &key,
        deck_id,
        json!([{ "card_id": WHITE_SENTINEL, "quantity": 2 }]),
    )
    .await;
    let snap = snapshot(&app, &key, deck_id).await;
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
    let read_key = body["key"].as_str().unwrap().to_string();

    let calls = [
        (
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": BLUE_DRAKE }], "preview": true }),
        ),
        (
            "remove_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL }], "preview": true }),
        ),
        (
            "move_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL, "to_section": "Sideboard" }], "preview": true }),
        ),
        (
            "change_deck_card_printings",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL, "new_card_id": WHITE_SENTINEL }], "preview": true }),
        ),
        (
            "delete_deck_section",
            json!({ "deck_id": deck_id, "section": "Creatures", "preview": true }),
        ),
        (
            "restore_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": snap, "preview": true }),
        ),
    ];
    let before = tables(&app).await;
    for (tool, arguments) in &calls {
        let message = tool_error(&call(&app, &read_key, tool, arguments.clone()).await);
        assert!(message.contains("read-only"), "{tool}: {message}");
        let message = tool_error(&call(&app, &mallory, tool, arguments.clone()).await);
        assert!(message.contains("deck not found"), "{tool}: {message}");
    }
    let message = tool_error(
        &call(
            &app,
            &read_key,
            "import_deck",
            json!({ "provider": "moxfield", "content": LIST, "format": "text", "preview": true }),
        )
        .await,
    );
    assert!(message.contains("read-only"), "{message}");
    assert_eq!(tables(&app).await, before);

    // The owner's previews of the same calls all answer, and still write nothing.
    for (tool, arguments) in &calls {
        let previewed = structured(&call(&app, &key, tool, arguments.clone()).await);
        assert_eq!(previewed["preview"], true, "{tool}");
    }
    assert_eq!(tables(&app).await, before);
}
