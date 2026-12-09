//! The MCP server's deck-folder tools — `list_deck_folders`, `create_deck_folder`,
//! `rename_deck_folder`, `delete_deck_folder`, `move_deck_to_folder`, and `create_deck`'s
//! `folder_id` — driven through the real router over the seeded dummy catalog: the folder
//! cores they share with REST (a folder made over MCP is the folder
//! `GET /api/decks/{game}/folders` reads), isolation between users, the input caps and the
//! read-only refusal.

use sea_orm::{EntityTrait, PaginatorTrait};

use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};
use super::mcp_decks::{COMMANDER_SLUG, deck_user, new_deck, rest_deck};
use crate::entities::prelude::{Deck, DeckFolder};

const FOLDER_WRITES: [&str; 4] = [
    "create_deck_folder",
    "rename_deck_folder",
    "delete_deck_folder",
    "move_deck_to_folder",
];

/// Create a folder over MCP and return its id.
async fn new_folder(app: &TestApp, key: &str, name: &str) -> i64 {
    let created = structured(&call(app, key, "create_deck_folder", json!({ "name": name })).await);
    created["folder_id"].as_i64().expect("folder_id")
}

/// The caller's folders as REST reads them.
async fn rest_folders(app: &TestApp, session: &str) -> Value {
    let (status, _, body) = send(app, get_with_bearer("/api/decks/mtg/folders", session)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["data"].clone()
}

/// The caller's deck headers as REST lists them.
async fn rest_decks(app: &TestApp, session: &str) -> Value {
    let (status, _, body) = send(app, get_with_bearer("/api/decks/mtg", session)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["data"].clone()
}

/// A deck's `folder_id` as `list_decks` reports it.
async fn listed_folder_of(app: &TestApp, key: &str, deck_id: i64) -> Value {
    let listed = structured(&call(app, key, "list_decks", json!({})).await);
    listed["decks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["deck_id"] == deck_id)
        .unwrap_or_else(|| panic!("deck {deck_id} listed: {listed:?}"))["folder_id"]
        .clone()
}

#[tokio::test]
async fn folders_made_over_mcp_are_the_folders_rest_reads() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-folders@example.com").await;

    let empty = structured(&call(&app, &key, "list_deck_folders", json!({})).await);
    assert_eq!(empty, json!({ "folders": [] }));

    let created = structured(
        &call(
            &app,
            &key,
            "create_deck_folder",
            json!({ "name": "  Zombies  " }),
        )
        .await,
    );
    assert_eq!(created["name"], "Zombies");
    assert_eq!(created["deck_count"], 0);
    let zombies = created["folder_id"].as_i64().unwrap();
    let artifacts = new_folder(&app, &key, "Artifacts").await;

    // Alphabetical, and the same folders REST reads.
    let listed = structured(&call(&app, &key, "list_deck_folders", json!({})).await);
    assert_eq!(
        listed["folders"],
        json!([
            { "folder_id": artifacts, "name": "Artifacts", "deck_count": 0 },
            { "folder_id": zombies, "name": "Zombies", "deck_count": 0 },
        ])
    );
    let rest = rest_folders(&app, &session).await;
    assert_eq!(
        rest,
        json!([
            { "id": artifacts, "name": "Artifacts", "deck_count": 0 },
            { "id": zombies, "name": "Zombies", "deck_count": 0 },
        ])
    );

    // A rename answers the folder as stored, deck count included.
    let deck_id = new_deck(
        &app,
        &key,
        json!({ "name": "Undead", "folder_id": zombies }),
    )
    .await;
    let renamed = structured(
        &call(
            &app,
            &key,
            "rename_deck_folder",
            json!({ "folder_id": zombies, "name": " Undead decks " }),
        )
        .await,
    );
    assert_eq!(
        renamed,
        json!({ "folder_id": zombies, "name": "Undead decks", "deck_count": 1 })
    );
    let rest = rest_folders(&app, &session).await;
    assert_eq!(rest[1]["name"], "Undead decks");
    // Renaming to its own name is no conflict.
    structured(
        &call(
            &app,
            &key,
            "rename_deck_folder",
            json!({ "folder_id": zombies, "name": "Undead decks" }),
        )
        .await,
    );
    // The deck stayed in it.
    let (_, deck) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(deck["folder_id"], zombies);
}

#[tokio::test]
async fn create_deck_files_a_named_deck_and_move_refiles_or_unfiles_it() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-folder-move@example.com").await;
    let red = new_folder(&app, &key, "Red").await;
    let blue = new_folder(&app, &key, "Blue").await;

    // create_deck with folder_id lands in the folder.
    let created = structured(
        &call(
            &app,
            &key,
            "create_deck",
            json!({ "name": "Burn", "folder_id": red }),
        )
        .await,
    );
    assert_eq!(created["deck"]["folder_id"], red);
    let burn = created["deck"]["deck_id"].as_i64().unwrap();
    let (_, rest) = rest_deck(&app, &session, burn).await;
    assert_eq!(rest["folder_id"], red);
    // A deck made without one is in none.
    let loose = new_deck(&app, &key, json!({ "name": "Loose" })).await;
    assert_eq!(listed_folder_of(&app, &key, loose).await, Value::Null);
    assert_eq!(listed_folder_of(&app, &key, burn).await, red);

    // Move: the answer is the deck with its new folder; REST, list_decks and get_deck agree.
    let moved = structured(
        &call(
            &app,
            &key,
            "move_deck_to_folder",
            json!({ "deck_id": loose, "folder_id": blue }),
        )
        .await,
    );
    assert_eq!(moved["deck_id"], loose);
    assert_eq!(moved["name"], "Loose");
    assert_eq!(moved["folder_id"], blue);
    let (_, rest) = rest_deck(&app, &session, loose).await;
    assert_eq!(rest["folder_id"], blue);
    assert_eq!(listed_folder_of(&app, &key, loose).await, blue);
    let read = structured(&call(&app, &key, "get_deck", json!({ "deck_id": loose })).await);
    assert_eq!(read["deck"]["folder_id"], blue);
    let headers = rest_decks(&app, &session).await;
    let header = headers
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == loose)
        .expect("listed");
    assert_eq!(header["folder_id"], blue);
    let folders = structured(&call(&app, &key, "list_deck_folders", json!({})).await);
    assert_eq!(folders["folders"][0]["name"], "Blue");
    assert_eq!(folders["folders"][0]["deck_count"], 1);

    // Omitted (or null) folder_id takes it out again — each form starting from a filed deck,
    // so neither can pass by finding it already unfiled.
    for arguments in [
        json!({ "deck_id": loose }),
        json!({ "deck_id": loose, "folder_id": null }),
    ] {
        let refiled = structured(
            &call(
                &app,
                &key,
                "move_deck_to_folder",
                json!({ "deck_id": loose, "folder_id": blue }),
            )
            .await,
        );
        assert_eq!(refiled["folder_id"], blue);
        let (_, rest) = rest_deck(&app, &session, loose).await;
        assert_eq!(rest["folder_id"], blue, "{arguments}");
        let moved = structured(&call(&app, &key, "move_deck_to_folder", arguments).await);
        assert_eq!(moved["folder_id"], Value::Null);
        let (_, rest) = rest_deck(&app, &session, loose).await;
        assert_eq!(rest["folder_id"], Value::Null);
    }
    // Refiling moves it from one folder to the other.
    let moved = structured(
        &call(
            &app,
            &key,
            "move_deck_to_folder",
            json!({ "deck_id": burn, "folder_id": blue }),
        )
        .await,
    );
    assert_eq!(moved["folder_id"], blue);
    let folders = structured(&call(&app, &key, "list_deck_folders", json!({})).await);
    assert_eq!(folders["folders"][0]["deck_count"], 1);
    assert_eq!(folders["folders"][1]["deck_count"], 0);
}

#[tokio::test]
async fn deleting_a_folder_unfiles_its_decks_and_keeps_them() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-folder-delete@example.com").await;
    let folder = new_folder(&app, &key, "Old brews").await;
    let kept = new_folder(&app, &key, "Keepers").await;
    let a = new_deck(&app, &key, json!({ "name": "A", "folder_id": folder })).await;
    let b = new_deck(&app, &key, json!({ "name": "B", "folder_id": folder })).await;
    let c = new_deck(&app, &key, json!({ "name": "C", "folder_id": kept })).await;

    let deleted = structured(
        &call(
            &app,
            &key,
            "delete_deck_folder",
            json!({ "folder_id": folder }),
        )
        .await,
    );
    assert_eq!(
        deleted,
        json!({ "deleted": { "folder_id": folder, "name": "Old brews", "decks_unfiled": 2 } })
    );
    // The decks are all still there; the two are unfiled, the other folder untouched.
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 3);
    for deck_id in [a, b] {
        let (status, rest) = rest_deck(&app, &session, deck_id).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(rest["folder_id"], Value::Null);
    }
    let (_, rest) = rest_deck(&app, &session, c).await;
    assert_eq!(rest["folder_id"], kept);
    let rest = rest_folders(&app, &session).await;
    assert_eq!(
        rest,
        json!([{ "id": kept, "name": "Keepers", "deck_count": 1 }])
    );

    // A second delete is the same "folder not found" as any unknown folder.
    let message = tool_error(
        &call(
            &app,
            &key,
            "delete_deck_folder",
            json!({ "folder_id": folder }),
        )
        .await,
    );
    assert_eq!(message, "folder not found");
}

#[tokio::test]
async fn another_users_folders_and_decks_are_out_of_reach() {
    let app = mcp_app().await;
    let (victim_session, victim_key) = deck_user(&app, "mcp-folder-victim@example.com").await;
    let (_, key) = deck_user(&app, "mcp-folder-other@example.com").await;
    let theirs = new_folder(&app, &victim_key, "Private").await;
    let their_deck = new_deck(
        &app,
        &victim_key,
        json!({ "name": "Secret", "folder_id": theirs }),
    )
    .await;
    let mine = new_folder(&app, &key, "Mine").await;
    let my_deck = new_deck(&app, &key, json!({ "name": "My deck" })).await;
    let unknown = theirs + 1000;

    // The list never shows another user's folders.
    let listed = structured(&call(&app, &key, "list_deck_folders", json!({})).await);
    assert_eq!(
        listed["folders"],
        json!([{ "folder_id": mine, "name": "Mine", "deck_count": 0 }])
    );

    // Their folder answers exactly as an unknown one does: no existence oracle.
    for folder_id in [theirs, unknown] {
        for (tool, arguments) in [
            (
                "rename_deck_folder",
                json!({ "folder_id": folder_id, "name": "Hijacked" }),
            ),
            ("delete_deck_folder", json!({ "folder_id": folder_id })),
            (
                "move_deck_to_folder",
                json!({ "deck_id": my_deck, "folder_id": folder_id }),
            ),
            (
                "create_deck",
                json!({ "name": "Into theirs", "folder_id": folder_id }),
            ),
        ] {
            let message = tool_error(&call(&app, &key, tool, arguments).await);
            assert_eq!(message, "folder not found", "{tool} {folder_id}");
        }
        // A blank rename of someone else's folder is still "folder not found" first.
        let message = tool_error(
            &call(
                &app,
                &key,
                "rename_deck_folder",
                json!({ "folder_id": folder_id, "name": "  " }),
            )
            .await,
        );
        assert_eq!(message, "folder not found", "{folder_id}");
    }
    // Their deck is "deck not found", whatever folder is named — the deck is checked first.
    for arguments in [
        json!({ "deck_id": their_deck }),
        json!({ "deck_id": their_deck, "folder_id": mine }),
        json!({ "deck_id": their_deck, "folder_id": theirs }),
    ] {
        let message = tool_error(&call(&app, &key, "move_deck_to_folder", arguments).await);
        assert_eq!(message, "deck not found");
    }

    // Nothing of theirs changed, and none of my writes landed.
    let rest = rest_folders(&app, &victim_session).await;
    assert_eq!(
        rest,
        json!([{ "id": theirs, "name": "Private", "deck_count": 1 }])
    );
    let (_, deck) = rest_deck(&app, &victim_session, their_deck).await;
    assert_eq!(deck["folder_id"], theirs);
    assert_eq!(deck["name"], "Secret");
    assert_eq!(listed_folder_of(&app, &key, my_deck).await, Value::Null);
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 2);
    assert_eq!(DeckFolder::find().count(&app.state.db).await.unwrap(), 2);
}

#[tokio::test]
async fn folder_caps_and_validation_refuse_and_write_nothing() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-folder-caps@example.com").await;
    let folder = new_folder(&app, &key, "Taken").await;
    let other = new_folder(&app, &key, "Other").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Deck" })).await;
    let decks_before = Deck::find().count(&app.state.db).await.unwrap();

    // Blank and over-long names; the cap restated from the schema.
    let long = "n".repeat(101);
    for (tool, arguments, expected) in [
        (
            "create_deck_folder",
            json!({ "name": "   " }),
            "name must not be empty",
        ),
        (
            "create_deck_folder",
            json!({ "name": long }),
            "name must be at most 100 characters",
        ),
        (
            "rename_deck_folder",
            json!({ "folder_id": other, "name": "" }),
            "name must not be empty",
        ),
        (
            "rename_deck_folder",
            json!({ "folder_id": other, "name": long }),
            "name must be at most 100 characters",
        ),
    ] {
        let message = tool_error(&call(&app, &key, tool, arguments).await);
        assert_eq!(message, expected, "{tool}");
    }
    // 100 characters (after trimming) is fine.
    let exact = format!(" {} ", "é".repeat(100));
    let at_cap = new_folder(&app, &key, &exact).await;
    structured(
        &call(
            &app,
            &key,
            "delete_deck_folder",
            json!({ "folder_id": at_cap }),
        )
        .await,
    );

    // A duplicate name (trimmed) is refused, on create and on rename.
    for (tool, arguments) in [
        ("create_deck_folder", json!({ "name": " Taken " })),
        (
            "rename_deck_folder",
            json!({ "folder_id": other, "name": "Taken" }),
        ),
    ] {
        let message = tool_error(&call(&app, &key, tool, arguments).await);
        assert!(message.contains("already exists"), "{tool}: {message}");
    }

    // Out-of-range folder ids are refused before any lookup.
    for bad in [
        json!(0),
        json!(-1),
        json!(2_147_483_648_i64),
        json!(i64::MAX),
    ] {
        for (tool, arguments) in [
            (
                "rename_deck_folder",
                json!({ "folder_id": bad, "name": "x" }),
            ),
            ("delete_deck_folder", json!({ "folder_id": bad })),
            (
                "move_deck_to_folder",
                json!({ "deck_id": deck_id, "folder_id": bad }),
            ),
            ("create_deck", json!({ "name": "x", "folder_id": bad })),
        ] {
            let message = tool_error(&call(&app, &key, tool, arguments).await);
            assert_eq!(
                message, "folder_id must be a positive integer",
                "{tool} {bad}"
            );
        }
        let message = tool_error(
            &call(
                &app,
                &key,
                "move_deck_to_folder",
                json!({ "deck_id": bad, "folder_id": folder }),
            )
            .await,
        );
        assert_eq!(message, "deck_id must be a positive integer", "{bad}");
    }

    // A precon copy starts in no folder: from_precon with folder_id is refused up front.
    let message = tool_error(
        &call(
            &app,
            &key,
            "create_deck",
            json!({ "from_precon": COMMANDER_SLUG, "folder_id": folder }),
        )
        .await,
    );
    assert!(message.contains("from_precon"), "{message}");
    assert!(message.contains("move_deck_to_folder"), "{message}");

    // Nothing was written.
    assert_eq!(
        Deck::find().count(&app.state.db).await.unwrap(),
        decks_before
    );
    let rest = rest_folders(&app, &session).await;
    assert_eq!(
        rest,
        json!([
            { "id": other, "name": "Other", "deck_count": 0 },
            { "id": folder, "name": "Taken", "deck_count": 0 },
        ])
    );
    let (_, deck) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(deck["folder_id"], Value::Null);
}

#[tokio::test]
async fn a_read_only_credential_lists_folders_but_never_changes_them() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-folder-ro@example.com", "read").await;
    // Made over REST by the session, the only writer here.
    let (status, _, folder) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/folders",
            &session,
            json!({ "name": "Shelf" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{folder:?}");
    let folder_id = folder["id"].as_i64().unwrap();
    let (status, _, deck) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &session,
            json!({ "name": "Shelved", "folder_id": folder_id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    let deck_id = deck["id"].as_i64().unwrap();

    let listed = structured(&call(&app, &key, "list_deck_folders", json!({})).await);
    assert_eq!(
        listed["folders"],
        json!([{ "folder_id": folder_id, "name": "Shelf", "deck_count": 1 }])
    );

    for tool in FOLDER_WRITES {
        let message = tool_error(
            &call(
                &app,
                &key,
                tool,
                json!({ "folder_id": folder_id, "deck_id": deck_id, "name": "Changed" }),
            )
            .await,
        );
        assert!(message.contains("read-only"), "{tool}: {message}");
        assert!(message.contains("nothing was changed"), "{tool}: {message}");
    }
    // create_deck with a folder is refused too (a write tool).
    let message = tool_error(
        &call(
            &app,
            &key,
            "create_deck",
            json!({ "name": "New", "folder_id": folder_id }),
        )
        .await,
    );
    assert!(message.contains("read-only"), "{message}");

    // Nothing changed.
    assert_eq!(
        rest_folders(&app, &session).await,
        json!([{ "id": folder_id, "name": "Shelf", "deck_count": 1 }])
    );
    let (_, deck) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(deck["folder_id"], folder_id);
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 1);
    assert_eq!(DeckFolder::find().count(&app.state.db).await.unwrap(), 1);
}

#[tokio::test]
async fn list_decks_narrows_to_one_folder_and_refuses_a_foreign_one() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-folder-list@example.com").await;
    let shelf = new_folder(&app, &key, "Shelf").await;
    let empty = new_folder(&app, &key, "Empty").await;
    let filed = new_deck(&app, &key, json!({ "name": "Filed", "folder_id": shelf })).await;
    let also = new_deck(
        &app,
        &key,
        json!({ "name": "Also filed", "folder_id": shelf }),
    )
    .await;
    new_deck(&app, &key, json!({ "name": "Loose" })).await;

    let list = |arguments: Value| {
        let (app, key) = (&app, &key);
        async move { structured(&call(app, key, "list_decks", arguments).await) }
    };
    let ids = |listed: &Value| -> Vec<i64> {
        listed["decks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["deck_id"].as_i64().unwrap())
            .collect()
    };
    let in_shelf = list(json!({ "folder_id": shelf })).await;
    assert_eq!(ids(&in_shelf), [also, filed]);
    assert_eq!(in_shelf["total"], 2);
    assert_eq!(in_shelf["has_more"], false);
    // With a query, both narrow; an empty folder is an empty page.
    let narrowed = list(json!({ "folder_id": shelf, "query": "also" })).await;
    assert_eq!(ids(&narrowed), [also]);
    let none = list(json!({ "folder_id": empty })).await;
    assert_eq!(
        (none["decks"].clone(), none["total"].clone()),
        (json!([]), json!(0))
    );
    assert_eq!(list(json!({})).await["total"], 3);

    // Another user's folder (and an unknown one) is the folder tools' one not-found.
    let (_, stranger) = deck_user(&app, "mcp-folder-list-stranger@example.com").await;
    for folder_id in [shelf, 999_999] {
        let message = tool_error(
            &call(
                &app,
                &stranger,
                "list_decks",
                json!({ "folder_id": folder_id }),
            )
            .await,
        );
        assert!(
            message.contains("folder not found"),
            "{folder_id}: {message}"
        );
    }
    let message = tool_error(&call(&app, &key, "list_decks", json!({ "folder_id": 0 })).await);
    assert!(message.contains("folder_id"), "{message}");
}
