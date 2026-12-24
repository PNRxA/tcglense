//! The MCP dispatch seam's argument guard (`server.rs` `refuse_undeclared_arguments`): a
//! write tool's call carrying an argument its input schema does not declare — `preview: true`
//! on one of the forty-one write tools that have no preview (the four play-table writes
//! among them), a misspelled flag on one of
//! the sixteen that have — or a `preview` that is not a boolean (`null`), is refused whole
//! as a readable tool error, and **nothing is written**. Without it serde would drop the key
//! and the call would run as the real write the assistant meant to dry-run. Driven through the
//! real router over the seeded dummy catalog; `preview: false`, an absent flag and
//! `preview: true` on a previewable tool still behave as before, and a read-only credential
//! still gets the write-scope refusal first. The play-table writes are covered against a live
//! table: a refused call takes no seat, loads no deck, leaves no seat and moves nothing.

use sea_orm::EntityTrait;

use super::harness::*;
use super::mcp::{
    BLUE_DRAKE, WHITE_SENTINEL, call, mcp_app, structured, tool_error, user_with_key,
};
use super::mcp_decks::{deck_user, new_deck, rest_deck};
use super::mcp_play::{ASSISTANT_DECK, human_loads, open_table, start};
use crate::entities::prelude::{
    CollectionItem, CollectionVisibility, Deck, DeckCard, DeckFolder, DeckSection, DeckSnapshot,
    League, LeagueMatch, LeagueMatchPlayer, LeaguePlayer, LifeEvent, LifeSession,
    LifeSessionPlayer, PlayAssistantTombstone, PlayRoom, PlaySeat, PriceAlert, WishlistItem,
};

/// The play-table write tools, covered by
/// [`preview_on_a_play_table_write_is_refused_and_the_table_does_not_move`] — none of them
/// has a preview.
const PLAY_WRITES: [&str; 4] = [
    "join_play_room",
    "load_play_deck",
    "play_action",
    "leave_play_room",
];

/// Every table a write tool in this suite could touch, row by row — what a refused call must
/// leave exactly as it was.
async fn tables(app: &TestApp) -> String {
    let db = &app.state.db;
    format!(
        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
        Deck::find().all(db).await.unwrap(),
        DeckSection::find().all(db).await.unwrap(),
        DeckCard::find().all(db).await.unwrap(),
        DeckSnapshot::find().all(db).await.unwrap(),
        DeckFolder::find().all(db).await.unwrap(),
        LifeSession::find().all(db).await.unwrap(),
        LifeSessionPlayer::find().all(db).await.unwrap(),
        LifeEvent::find().all(db).await.unwrap(),
        PriceAlert::find().all(db).await.unwrap(),
        CollectionVisibility::find().all(db).await.unwrap(),
        CollectionItem::find().all(db).await.unwrap(),
        WishlistItem::find().all(db).await.unwrap(),
        League::find().all(db).await.unwrap(),
        LeaguePlayer::find().all(db).await.unwrap(),
        LeagueMatch::find().all(db).await.unwrap(),
        LeagueMatchPlayer::find().all(db).await.unwrap(),
    )
}

/// The write tools whose input schema has no `preview` property, read off the tool list.
/// The served list (`tool_list_for`): the printer writes, which have no preview, are listed only
/// with `PRINTERS_ENABLED` (off here); their refusals are in `mcp_printers`' and
/// `printer_print`'s own suites.
fn tools_without_preview() -> Vec<String> {
    let config = crate::test_support::test_config();
    let mut names: Vec<String> = crate::mcp::server::tool_list_for(&config)
        .into_iter()
        .filter(|tool| crate::mcp::server::is_write_tool(&tool.name))
        .filter(|tool| {
            !tool
                .input_schema
                .get("properties")
                .and_then(|p| p.as_object())
                .is_some_and(|p| p.contains_key("preview"))
        })
        .map(|tool| tool.name.to_string())
        .collect();
    names.sort();
    names
}

/// The collection's regular count of `card_id` as `get_holdings` reads it.
async fn held(app: &TestApp, key: &str, card_id: &str) -> Value {
    let out = structured(&call(app, key, "get_holdings", json!({ "card_ids": [card_id] })).await);
    out["holdings"][0]["collection"]["quantity"].clone()
}

#[tokio::test]
async fn preview_on_a_write_tool_without_one_is_refused_and_nothing_changes() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-no-preview@example.com").await;

    // A little of everything for the calls to name: a deck with a card and a snapshot, a
    // folder, a game with an event, and a price alert.
    let deck_id = new_deck(&app, &key, json!({ "name": "Keep me" })).await;
    structured(
        &call(
            &app,
            &key,
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL }] }),
        )
        .await,
    );
    let snapshot_id = structured(
        &call(&app, &key, "snapshot_deck", json!({ "deck_id": deck_id })).await,
    )["snapshot"]["snapshot_id"]
        .as_i64()
        .expect("snapshot_id");
    let folder_id = structured(
        &call(
            &app,
            &key,
            "create_deck_folder",
            json!({ "name": "Folder" }),
        )
        .await,
    )["folder_id"]
        .as_i64()
        .expect("folder_id");
    let game = structured(
        &call(
            &app,
            &key,
            "start_life_game",
            json!({ "starting_life": 20, "players": [{ "name": "Ann" }, { "name": "Bo" }] }),
        )
        .await,
    );
    let game_id = game["id"].as_i64().expect("game id");
    let ann = game["players"][0]["id"].as_i64().expect("player id");
    let bo = game["players"][1]["id"].as_i64().expect("player id");
    let changed = structured(
        &call(
            &app,
            &key,
            "change_life",
            json!({ "game_id": game_id, "changes": [{ "player_id": ann, "delta": -1 }] }),
        )
        .await,
    );
    let event_id = changed["changes"][0]["event_id"]
        .as_i64()
        .expect("event_id");
    let alert_id = structured(
        &call(
            &app,
            &key,
            "create_price_alert",
            json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": 2.5 }),
        )
        .await,
    )["alert"]["alert_id"]
        .as_i64()
        .expect("alert_id");
    let league = structured(
        &call(
            &app,
            &key,
            "create_league",
            json!({ "name": "Tuesday pod", "players": ["Ann", "Bo", "Cy"] }),
        )
        .await,
    );
    let league_id = league["id"].as_i64().expect("league id");
    let member = |i: usize| league["players"][i]["id"].as_i64().expect("player id");
    let (lp_ann, lp_bo, lp_cy) = (member(0), member(1), member(2));
    let paired = structured(
        &call(
            &app,
            &key,
            "add_league_match",
            json!({ "league_id": league_id, "player_ids": [lp_ann, lp_bo] }),
        )
        .await,
    );
    let match_id = paired["rounds"][0]["matches"][0]["id"]
        .as_i64()
        .expect("match id");

    // Each call is one the tool would carry out — but for the `preview: true` it cannot do.
    let calls: Vec<(&str, Value)> = vec![
        ("create_deck", json!({ "name": "Never made" })),
        (
            "update_deck",
            json!({ "deck_id": deck_id, "name": "Renamed" }),
        ),
        ("delete_deck", json!({ "deck_id": deck_id })),
        ("copy_deck", json!({ "deck_id": deck_id })),
        (
            "create_deck_section",
            json!({ "deck_id": deck_id, "name": "Extras" }),
        ),
        (
            "update_deck_section",
            json!({ "deck_id": deck_id, "section": "Creatures", "new_name": "Beasts" }),
        ),
        (
            "reorder_deck_sections",
            json!({ "deck_id": deck_id, "sections": ["Lands"] }),
        ),
        ("snapshot_deck", json!({ "deck_id": deck_id })),
        (
            "delete_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": snapshot_id }),
        ),
        ("create_deck_folder", json!({ "name": "Another" })),
        (
            "rename_deck_folder",
            json!({ "folder_id": folder_id, "name": "Renamed" }),
        ),
        ("delete_deck_folder", json!({ "folder_id": folder_id })),
        (
            "move_deck_to_folder",
            json!({ "deck_id": deck_id, "folder_id": folder_id }),
        ),
        (
            "set_sharing",
            json!({ "target": "deck", "deck_id": deck_id, "public": true }),
        ),
        (
            "start_life_game",
            json!({ "starting_life": 20, "players": [{ "name": "Cy" }, { "name": "Di" }] }),
        ),
        (
            "change_life",
            json!({ "game_id": game_id, "changes": [{ "player_id": ann, "delta": -3 }] }),
        ),
        (
            "undo_life_change",
            json!({ "game_id": game_id, "event_id": event_id }),
        ),
        (
            "finish_life_game",
            json!({ "game_id": game_id, "winner_player_id": bo }),
        ),
        (
            "update_life_game",
            json!({ "game_id": game_id, "name": "Finals" }),
        ),
        ("delete_life_game", json!({ "game_id": game_id })),
        (
            "add_life_player",
            json!({ "game_id": game_id, "name": "Eve" }),
        ),
        (
            "update_life_player",
            json!({ "game_id": game_id, "player_id": ann, "name": "Annie" }),
        ),
        (
            "remove_life_player",
            json!({ "game_id": game_id, "player_id": bo }),
        ),
        (
            "reorder_life_players",
            json!({ "game_id": game_id, "player_ids": [bo, ann] }),
        ),
        (
            "create_price_alert",
            json!({ "card_id": BLUE_DRAKE, "direction": "above", "threshold_usd": 9 }),
        ),
        (
            "update_price_alert",
            json!({ "alert_id": alert_id, "threshold_usd": 3 }),
        ),
        ("delete_price_alert", json!({ "alert_id": alert_id })),
        ("create_league", json!({ "name": "Never made" })),
        (
            "update_league",
            json!({ "league_id": league_id, "status": "finished" }),
        ),
        ("delete_league", json!({ "league_id": league_id })),
        (
            "add_league_player",
            json!({ "league_id": league_id, "name": "Di" }),
        ),
        (
            "update_league_player",
            json!({ "league_id": league_id, "player_id": lp_ann, "dropped": true }),
        ),
        (
            "remove_league_player",
            json!({ "league_id": league_id, "player_id": lp_cy }),
        ),
        ("pair_league_round", json!({ "league_id": league_id })),
        (
            "add_league_match",
            json!({ "league_id": league_id, "game_id": game_id }),
        ),
        (
            "delete_league_match",
            json!({ "league_id": league_id, "match_id": match_id }),
        ),
        (
            "start_league_match",
            json!({ "league_id": league_id, "match_id": match_id }),
        ),
    ];
    // The table plus the play-table writes (their own test below, against a live table) is
    // every write tool without a preview — none can be missed.
    let mut covered: Vec<String> = calls
        .iter()
        .map(|(tool, _)| tool.to_string())
        .chain(PLAY_WRITES.iter().map(|tool| tool.to_string()))
        .collect();
    covered.sort();
    assert_eq!(covered, tools_without_preview());
    assert_eq!(covered.len(), 41);

    let before = tables(&app).await;
    for (tool, arguments) in &calls {
        for flag in [json!(true), json!(false), json!(null)] {
            let mut previewed = arguments.clone();
            previewed["preview"] = flag.clone();
            let message = tool_error(&call(&app, &key, tool, previewed).await);
            assert!(
                message.contains(&format!("{tool} has no preview")),
                "{tool} {flag}: {message}"
            );
            assert!(message.contains("nothing was changed"), "{tool}: {message}");
            assert!(message.contains("without `preview`"), "{tool}: {message}");
        }
    }
    // Nothing was written, by any of them.
    assert_eq!(tables(&app).await, before);
    // Spelled out for the ones that would have hurt most: the deck still exists, its header
    // is unchanged, no deck was created, the snapshot and the game are still there.
    let (status, deck) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    assert_eq!(deck["name"], "Keep me");
    assert_eq!(Deck::find().all(&app.state.db).await.unwrap().len(), 1);
    let snapshots = structured(
        &call(
            &app,
            &key,
            "list_deck_snapshots",
            json!({ "deck_id": deck_id }),
        )
        .await,
    );
    assert!(
        snapshots
            .to_string()
            .contains(&format!("\"snapshot_id\":{snapshot_id}")),
        "{snapshots:?}"
    );
    let game = structured(&call(&app, &key, "get_life_game", json!({ "game_id": game_id })).await);
    assert_eq!(game["status"], "active");
    assert_eq!(game["players"].as_array().unwrap().len(), 2);
    assert_eq!(game["players"][0]["life"], 19);

    // The same arguments without the flag are real calls the tools carry out — the refusal
    // above was the flag, not the arguments.
    for (tool, arguments) in [
        (
            "update_deck",
            json!({ "deck_id": deck_id, "name": "Renamed" }),
        ),
        (
            "delete_deck_snapshot",
            json!({ "deck_id": deck_id, "snapshot_id": snapshot_id }),
        ),
        ("delete_life_game", json!({ "game_id": game_id })),
        ("delete_deck", json!({ "deck_id": deck_id })),
        ("create_deck", json!({ "name": "Made" })),
    ] {
        structured(&call(&app, &key, tool, arguments).await);
    }
    let (status, _) = rest_deck(&app, &session, deck_id).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        LifeSession::find().all(&app.state.db).await.unwrap().len(),
        0
    );
}

#[tokio::test]
async fn a_misspelled_or_null_preview_on_a_preview_tool_writes_nothing() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-previw@example.com").await;
    let items = json!([{ "card_id": WHITE_SENTINEL, "quantity": 2 }]);
    let before = tables(&app).await;

    // A misspelled flag: named, refused, nothing written.
    let message = tool_error(
        &call(
            &app,
            &key,
            "add_cards",
            json!({ "items": items, "previw": true }),
        )
        .await,
    );
    assert!(
        message.contains("add_cards does not take `previw`"),
        "{message}"
    );
    assert!(message.contains("nothing was changed"), "{message}");
    assert!(message.contains("preview"), "{message}");
    // `preview: null` is not "no preview": refused, nothing written.
    let message = tool_error(
        &call(
            &app,
            &key,
            "add_cards",
            json!({ "items": items, "preview": null }),
        )
        .await,
    );
    assert!(message.contains("must be true or false"), "{message}");
    assert!(message.contains("nothing was changed"), "{message}");
    assert_eq!(tables(&app).await, before);
    assert_eq!(held(&app, &key, WHITE_SENTINEL).await, 0);

    // `preview: true` still previews (marked, nothing written) …
    let previewed = structured(
        &call(
            &app,
            &key,
            "add_cards",
            json!({ "items": items, "preview": true }),
        )
        .await,
    );
    assert_eq!(previewed["preview"], true, "{previewed:?}");
    assert_eq!(tables(&app).await, before);
    // … and `preview: false` and an absent flag are still the real write.
    let real = structured(
        &call(
            &app,
            &key,
            "add_cards",
            json!({ "items": items, "preview": false }),
        )
        .await,
    );
    assert!(real.get("preview").is_none(), "{real:?}");
    assert_eq!(held(&app, &key, WHITE_SENTINEL).await, 2);
    structured(&call(&app, &key, "add_cards", json!({ "items": items })).await);
    assert_eq!(held(&app, &key, WHITE_SENTINEL).await, 4);

    // The same on a deck tool: a misspelled flag and a `null` write nothing.
    let deck_id = new_deck(&app, &key, json!({ "name": "Flags" })).await;
    let before = tables(&app).await;
    for (flag, value) in [("previw", json!(true)), ("preview", json!(null))] {
        let mut arguments = json!({ "deck_id": deck_id, "items": [{ "card_id": BLUE_DRAKE }] });
        arguments[flag] = value;
        let message = tool_error(&call(&app, &key, "add_deck_cards", arguments).await);
        assert!(message.contains("nothing was changed"), "{flag}: {message}");
    }
    assert_eq!(tables(&app).await, before);
}

#[tokio::test]
async fn a_read_only_credential_gets_the_write_scope_refusal_first() {
    let app = mcp_app().await;
    let (_, writer) = deck_user(&app, "mcp-flags-owner@example.com").await;
    let deck_id = new_deck(&app, &writer, json!({ "name": "Owned" })).await;
    let (_, read_key) = user_with_key(&app, "mcp-flags-reader@example.com", "read").await;
    let before = tables(&app).await;

    for (tool, arguments) in [
        (
            "delete_deck",
            json!({ "deck_id": deck_id, "preview": true }),
        ),
        (
            "add_cards",
            json!({ "items": [{ "card_id": WHITE_SENTINEL }], "previw": true }),
        ),
        (
            "add_cards",
            json!({ "items": [{ "card_id": WHITE_SENTINEL }], "preview": null }),
        ),
    ] {
        let message = tool_error(&call(&app, &read_key, tool, arguments).await);
        assert!(message.contains("read-only"), "{tool}: {message}");
        assert!(!message.contains("has no preview"), "{tool}: {message}");
        assert!(!message.contains("does not take"), "{tool}: {message}");
    }
    assert_eq!(tables(&app).await, before);
}

/// Every row of the play tables, and the lobby or live table as the assistant's seat reads it
/// (when it has one) — what a refused play call must leave exactly as it was.
async fn play_state(app: &TestApp, key: &str, code: &str, seated: bool) -> String {
    let db = &app.state.db;
    // The lobby before the game, the table (version, seats, log) once it has started.
    let table = if seated {
        let read =
            structured(&call(app, key, "get_play_table", json!({ "room_code": code })).await);
        assert!(
            read.get("lobby").is_some() || read["table"]["version"].is_u64(),
            "{read:?}"
        );
        read.to_string()
    } else {
        String::new()
    };
    format!(
        "{:?}\n{:?}\n{:?}\n{table}",
        PlayRoom::find().all(db).await.unwrap(),
        PlaySeat::find().all(db).await.unwrap(),
        PlayAssistantTombstone::find().all(db).await.unwrap(),
    )
}

/// Each `flag` value under `key` on `arguments` is refused by `tool` with nothing changed.
async fn refused_with_flags(app: &TestApp, key: &str, tool: &str, arguments: &Value) {
    for (flag, value) in [
        ("preview", json!(true)),
        ("preview", json!(false)),
        ("preview", json!(null)),
        ("previw", json!(true)),
    ] {
        let mut flagged = arguments.clone();
        flagged[flag] = value.clone();
        let message = tool_error(&call(app, key, tool, flagged).await);
        assert!(
            message.contains("nothing was changed"),
            "{tool} {flag}={value}: {message}"
        );
        if flag == "preview" {
            assert!(
                message.contains(&format!("{tool} has no preview")),
                "{tool}: {message}"
            );
        } else {
            assert!(
                message.contains("does not take `previw`"),
                "{tool}: {message}"
            );
        }
    }
}

#[tokio::test]
async fn preview_on_a_play_table_write_is_refused_and_the_table_does_not_move() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-play-no-preview@example.com").await;
    let (code, token, host_seat) = open_table(&app, &session, 2).await;
    human_loads(&app, &code, host_seat, &token).await;

    // join_play_room: a refused join takes no seat.
    let before = play_state(&app, &key, &code, false).await;
    refused_with_flags(&app, &key, "join_play_room", &json!({ "room_code": code })).await;
    assert_eq!(play_state(&app, &key, &code, false).await, before);
    // The same arguments without the flag seat the assistant.
    let joined =
        structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);
    assert_eq!(joined["joined"], true, "{joined:?}");

    // load_play_deck: a refused load leaves the seat without a deck.
    let load = json!({ "room_code": code, "precon": ASSISTANT_DECK });
    let before = play_state(&app, &key, &code, true).await;
    refused_with_flags(&app, &key, "load_play_deck", &load).await;
    assert_eq!(play_state(&app, &key, &code, true).await, before);
    let loaded = structured(&call(&app, &key, "load_play_deck", load).await);
    assert_eq!(loaded["seat"]["ready"], true, "{loaded:?}");

    // leave_play_room: a refused leave keeps the seat (and leaves no tombstone).
    let before = play_state(&app, &key, &code, true).await;
    refused_with_flags(&app, &key, "leave_play_room", &json!({ "room_code": code })).await;
    assert_eq!(play_state(&app, &key, &code, true).await, before);

    // play_action: a refused move does not move the table (version and log unchanged) — a
    // concession above all.
    start(&app, &code).await;
    for action in [
        json!({ "type": "draw", "n": 1 }),
        json!({ "type": "concede" }),
    ] {
        let arguments = json!({ "room_code": code, "action": action });
        let before = play_state(&app, &key, &code, true).await;
        refused_with_flags(&app, &key, "play_action", &arguments).await;
        assert_eq!(play_state(&app, &key, &code, true).await, before);
    }
    // Without the flag, the move is made: one version on.
    let version = structured(
        &call(&app, &key, "get_play_table", json!({ "room_code": code })).await,
    )["table"]["version"]
        .as_u64()
        .expect("version");
    let moved = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "draw", "n": 1 } }),
        )
        .await,
    );
    assert_eq!(
        moved["table"]["version"].as_u64(),
        Some(version + 1),
        "{moved:?}"
    );
}
