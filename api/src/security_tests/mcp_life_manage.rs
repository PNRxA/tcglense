//! HTTP-level tests for the MCP life-counter management tools (`update_life_game`,
//! `delete_life_game`, `add_life_player`, `update_life_player`, `remove_life_player`,
//! `reorder_life_players`), driving the real router through `/api/mcp`: the write-scope seam
//! for all six, per-user isolation (a foreign game is the cores' not-found, the same as an
//! unknown one), a round trip through every tool that never moves a life total, the
//! finished-game gate on the seat tools (and the settings edit / delete it does not gate), and
//! each bound the cores keep (12 seats, a total reorder, the last seat). Reuses the MCP suite's
//! helpers.

use sea_orm::{EntityTrait, PaginatorTrait};

use super::harness::*;
use super::mcp::{call, mcp_app, structured, token_for, tool_error, user_with_key};
use crate::entities::prelude::{LifeEvent, LifeSession, LifeSessionPlayer};

const WHITE_SENTINEL: &str = "dummy-dmb-0001";
const MCP_RESOURCE: &str = "https://sitemap.test/api/mcp";

/// Create a deck for the session's user over REST and return its id.
async fn create_deck(app: &TestApp, session: &str, name: &str) -> i64 {
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", "/api/decks/mtg", session, json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["id"].as_i64().expect("deck id")
}

/// Start a game over MCP with the named players and return it.
async fn start(app: &TestApp, key: &str, names: &[&str]) -> Value {
    let players: Vec<Value> = names.iter().map(|n| json!({ "name": n })).collect();
    structured(
        &call(
            app,
            key,
            "start_life_game",
            json!({ "starting_life": 20, "players": players }),
        )
        .await,
    )
}

fn id(value: &Value) -> i64 {
    value["id"].as_i64().expect("id")
}

fn player(game: &Value, index: usize) -> i64 {
    id(&game["players"][index])
}

fn names(game: &Value) -> Vec<String> {
    game["players"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect()
}

/// (games, seats, changes) stored.
async fn counts(app: &TestApp) -> (u64, u64, u64) {
    (
        LifeSession::find().count(&app.state.db).await.unwrap(),
        LifeSessionPlayer::find()
            .count(&app.state.db)
            .await
            .unwrap(),
        LifeEvent::find().count(&app.state.db).await.unwrap(),
    )
}

/// Every management tool, as a function of the game and player id it names.
type Arguments = Box<dyn Fn(i64, i64) -> Value>;

fn management_calls(other_player: i64) -> Vec<(&'static str, Arguments)> {
    vec![
        (
            "update_life_game",
            Box::new(|g, _| json!({ "game_id": g, "name": "Renamed" })),
        ),
        ("delete_life_game", Box::new(|g, _| json!({ "game_id": g }))),
        (
            "add_life_player",
            Box::new(|g, _| json!({ "game_id": g, "name": "Newcomer" })),
        ),
        (
            "update_life_player",
            Box::new(|g, p| json!({ "game_id": g, "player_id": p, "name": "Renamed" })),
        ),
        (
            "remove_life_player",
            Box::new(|g, p| json!({ "game_id": g, "player_id": p })),
        ),
        (
            "reorder_life_players",
            Box::new(move |g, p| json!({ "game_id": g, "player_ids": [other_player, p] })),
        ),
    ]
}

#[tokio::test]
async fn read_only_credentials_are_refused_every_management_write_and_nothing_changes() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-lifem-ro@example.com", "read").await;
    let (_, token) = token_for(&app, &session, "read", MCP_RESOURCE).await;
    let (status, _, detail) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/tools/mtg/life/sessions",
            &session,
            json!({ "name": "Kept", "players": [{ "name": "Ann" }, { "name": "Bo" }] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    let game_id = detail["session"]["id"].as_i64().unwrap();
    let ann = detail["session"]["players"][0]["id"].as_i64().unwrap();
    let bo = detail["session"]["players"][1]["id"].as_i64().unwrap();

    for (credential, hint) in [(&key, "read_write API key"), (&token, "reconnect")] {
        for (tool, arguments) in management_calls(bo) {
            let message = tool_error(&call(&app, credential, tool, arguments(game_id, ann)).await);
            assert!(message.contains("read-only"), "{tool}: {message}");
            assert!(message.contains(hint), "{tool}: {message}");
        }
    }
    assert_eq!(counts(&app).await, (1, 2, 0), "nothing was written");
    let got = structured(&call(&app, &key, "get_life_game", json!({ "game_id": game_id })).await);
    assert_eq!(got["name"], "Kept");
    assert_eq!(names(&got), ["Ann", "Bo"]);
}

#[tokio::test]
async fn another_users_game_is_not_found_for_every_management_tool() {
    let app = mcp_app().await;
    let (_, alice) = user_with_key(&app, "mcp-lifem-alice@example.com", "read_write").await;
    let (_, bob) = user_with_key(&app, "mcp-lifem-bob@example.com", "read_write").await;
    let game = start(&app, &alice, &["Ann", "Bo"]).await;
    let game_id = id(&game);
    let (ann, bo) = (player(&game, 0), player(&game, 1));
    let before = counts(&app).await;

    const UNKNOWN: i64 = 999_999;
    for (tool, arguments) in management_calls(bo) {
        let foreign = tool_error(&call(&app, &bob, tool, arguments(game_id, ann)).await);
        assert!(foreign.contains("not found"), "{tool}: {foreign}");
        let unknown = tool_error(&call(&app, &bob, tool, arguments(UNKNOWN, ann)).await);
        assert_eq!(
            foreign.replace(&game_id.to_string(), "<id>"),
            unknown.replace(&UNKNOWN.to_string(), "<id>"),
            "{tool}: a foreign game and an unknown one must be indistinguishable"
        );
    }

    // Bob's own game cannot reach Alice's seats either: a player id from another game is the
    // core's "player not found".
    let own = start(&app, &bob, &["Cy", "Di"]).await;
    let own_id = id(&own);
    for (tool, arguments) in [
        (
            "update_life_player",
            json!({ "game_id": own_id, "player_id": ann, "name": "Stolen" }),
        ),
        (
            "remove_life_player",
            json!({ "game_id": own_id, "player_id": ann }),
        ),
    ] {
        let message = tool_error(&call(&app, &bob, tool, arguments).await);
        assert!(message.contains("player not found"), "{tool}: {message}");
    }
    let message = tool_error(
        &call(
            &app,
            &bob,
            "reorder_life_players",
            json!({ "game_id": own_id, "player_ids": [ann, player(&own, 0)] }),
        )
        .await,
    );
    assert!(message.contains("exactly the game's players"), "{message}");

    let after =
        structured(&call(&app, &alice, "get_life_game", json!({ "game_id": game_id })).await);
    assert_eq!(after["name"], Value::Null);
    assert_eq!(names(&after), ["Ann", "Bo"], "Bob's calls changed nothing");
    let (games, seats, events) = counts(&app).await;
    assert_eq!(
        (games, seats, events),
        (before.0 + 1, before.1 + 2, before.2)
    );
}

#[tokio::test]
async fn manage_a_game_round_trip_never_moves_a_life_total() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-lifem-play@example.com", "read_write").await;
    let deck = create_deck(&app, &session, "Atraxa Superfriends").await;

    let game = start(&app, &key, &["Me", "Sam"]).await;
    let game_id = id(&game);
    let (me, sam) = (player(&game, 0), player(&game, 1));
    structured(
        &call(
            &app,
            &key,
            "change_life",
            json!({ "game_id": game_id, "changes": [
                { "player_id": me, "delta": -3 },
                { "player_id": sam, "delta": -7 },
            ] }),
        )
        .await,
    );

    // The settings edit: name + counters; the format untouched; [] turns counters off later.
    let edited = structured(
        &call(
            &app,
            &key,
            "update_life_game",
            json!({ "game_id": game_id, "name": "Friday pod", "counters": ["poison", "commander_damage"] }),
        )
        .await,
    );
    assert_eq!(edited["name"], "Friday pod");
    assert_eq!(edited["counters"], json!(["commander_damage", "poison"]));
    assert_eq!(edited["players"][0]["life"], 17);
    assert_eq!(edited["players"][1]["life"], 13);
    assert_eq!(edited["history"].as_array().unwrap().len(), 2);
    let message = tool_error(
        &call(
            &app,
            &key,
            "update_life_game",
            json!({ "game_id": game_id }),
        )
        .await,
    );
    assert!(message.contains("at least one"), "{message}");

    // Add a player: their own full life, a commander link, appended last.
    let added = structured(
        &call(
            &app,
            &key,
            "add_life_player",
            json!({ "game_id": game_id, "name": "Kai", "commander_card_id": WHITE_SENTINEL }),
        )
        .await,
    );
    assert_eq!(names(&added), ["Me", "Sam", "Kai"]);
    assert_eq!(added["players"][2]["life"], 20);
    assert_eq!(added["players"][2]["commander_card_id"], WHITE_SENTINEL);
    let kai = player(&added, 2);
    // Both links is refused before anything is read or written.
    let before = counts(&app).await;
    let message = tool_error(
        &call(
            &app,
            &key,
            "add_life_player",
            json!({ "game_id": game_id, "deck_id": deck, "commander_card_id": WHITE_SENTINEL }),
        )
        .await,
    );
    assert!(message.contains("not both"), "{message}");
    assert_eq!(counts(&app).await, before);

    // Edit a player: a rename keeps the link and the rotation; a deck replaces the commander;
    // clear_link removes it. Life never moves.
    let rotation_of = |player_id: i64| {
        let db = app.state.db.clone();
        async move {
            LifeSessionPlayer::find_by_id(player_id as i32)
                .one(&db)
                .await
                .unwrap()
                .unwrap()
                .rotation
        }
    };
    let rotation = rotation_of(kai).await;
    let renamed = structured(
        &call(
            &app,
            &key,
            "update_life_player",
            json!({ "game_id": game_id, "player_id": kai, "name": "Kai L." }),
        )
        .await,
    );
    assert_eq!(renamed["players"][2]["name"], "Kai L.");
    assert_eq!(renamed["players"][2]["commander_card_id"], WHITE_SENTINEL);
    assert_eq!(
        rotation_of(kai).await,
        rotation,
        "the seat keeps its rotation"
    );
    let relinked = structured(
        &call(
            &app,
            &key,
            "update_life_player",
            json!({ "game_id": game_id, "player_id": me, "deck_id": deck }),
        )
        .await,
    );
    assert_eq!(relinked["players"][0]["name"], "Me");
    assert_eq!(relinked["players"][0]["deck_name"], "Atraxa Superfriends");
    assert_eq!(relinked["players"][0]["life"], 17, "never a life change");
    let swapped = structured(
        &call(
            &app,
            &key,
            "update_life_player",
            json!({ "game_id": game_id, "player_id": kai, "deck_id": deck }),
        )
        .await,
    );
    assert_eq!(swapped["players"][2]["deck_id"], deck);
    assert!(
        swapped["players"][2].get("commander_card_id").is_none(),
        "a new link replaces the old"
    );
    let cleared = structured(
        &call(
            &app,
            &key,
            "update_life_player",
            json!({ "game_id": game_id, "player_id": kai, "clear_link": true }),
        )
        .await,
    );
    assert!(cleared["players"][2].get("deck_id").is_none());
    for (arguments, expected) in [
        (
            json!({ "game_id": game_id, "player_id": kai }),
            "give a name",
        ),
        (
            json!({ "game_id": game_id, "player_id": kai, "deck_id": deck, "clear_link": true }),
            "at most one",
        ),
        (
            json!({ "game_id": game_id, "player_id": kai, "deck_id": 999_999 }),
            "deck not found",
        ),
    ] {
        let message = tool_error(&call(&app, &key, "update_life_player", arguments).await);
        assert!(message.contains(expected), "{expected}: {message}");
    }

    // Reorder: a total permutation, nothing else.
    let reordered = structured(
        &call(
            &app,
            &key,
            "reorder_life_players",
            json!({ "game_id": game_id, "player_ids": [kai, sam, me] }),
        )
        .await,
    );
    assert_eq!(names(&reordered), ["Kai L.", "Sam", "Me"]);
    assert_eq!(reordered["players"][2]["life"], 17);
    for player_ids in [json!([kai, sam]), json!([kai, sam, sam]), json!([])] {
        let message = tool_error(
            &call(
                &app,
                &key,
                "reorder_life_players",
                json!({ "game_id": game_id, "player_ids": player_ids }),
            )
            .await,
        );
        assert!(message.contains("player_ids"), "{player_ids}: {message}");
    }

    // Remove Sam: their own changes go with them; the rest keep their totals.
    let (_, _, events_before) = counts(&app).await;
    let removed = structured(
        &call(
            &app,
            &key,
            "remove_life_player",
            json!({ "game_id": game_id, "player_id": sam }),
        )
        .await,
    );
    assert_eq!(names(&removed), ["Kai L.", "Me"]);
    assert_eq!(removed["players"][1]["life"], 17);
    assert_eq!(removed["history"].as_array().unwrap().len(), 1);
    assert_eq!(counts(&app).await.2, events_before - 1);

    // Delete: reports what went, and the game is gone.
    let deleted = structured(
        &call(
            &app,
            &key,
            "delete_life_game",
            json!({ "game_id": game_id }),
        )
        .await,
    );
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["game_id"], game_id);
    assert_eq!(deleted["name"], "Friday pod");
    assert_eq!(deleted["status"], "active");
    assert_eq!(deleted["players"], json!(["Kai L.", "Me"]));
    assert_eq!(deleted["deck_records_changed"], false);
    assert_eq!(counts(&app).await, (0, 0, 0), "seats and history cascade");
    let message =
        tool_error(&call(&app, &key, "get_life_game", json!({ "game_id": game_id })).await);
    assert!(message.contains("not found"), "{message}");
}

#[tokio::test]
async fn a_finished_game_refuses_seat_edits_but_can_be_relabelled_and_deleted() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-lifem-done@example.com", "read_write").await;
    let deck = create_deck(&app, &session, "Krenko Goblins").await;
    let game = structured(
        &call(
            &app,
            &key,
            "start_life_game",
            json!({ "players": [{ "name": "Me", "deck_id": deck }, { "name": "Sam" }] }),
        )
        .await,
    );
    let game_id = id(&game);
    let (me, sam) = (player(&game, 0), player(&game, 1));
    structured(
        &call(
            &app,
            &key,
            "finish_life_game",
            json!({ "game_id": game_id, "winner_player_id": me }),
        )
        .await,
    );
    let before = counts(&app).await;

    for (tool, arguments) in [
        (
            "add_life_player",
            json!({ "game_id": game_id, "name": "Late" }),
        ),
        (
            "update_life_player",
            json!({ "game_id": game_id, "player_id": sam, "name": "Renamed" }),
        ),
        // A seat that is not in the game still answers the finished-game conflict first, as
        // the core does.
        (
            "update_life_player",
            json!({ "game_id": game_id, "player_id": 999_999, "name": "Ghost" }),
        ),
        (
            "remove_life_player",
            json!({ "game_id": game_id, "player_id": sam }),
        ),
        (
            "reorder_life_players",
            json!({ "game_id": game_id, "player_ids": [sam, me] }),
        ),
    ] {
        let message = tool_error(&call(&app, &key, tool, arguments).await);
        assert!(message.contains("finished"), "{tool}: {message}");
    }
    assert_eq!(counts(&app).await, before, "nothing was written");

    // Relabelling history is not rewriting it.
    let relabelled = structured(
        &call(
            &app,
            &key,
            "update_life_game",
            json!({ "game_id": game_id, "name": "Grudge match", "format": "commander" }),
        )
        .await,
    );
    assert_eq!(relabelled["name"], "Grudge match");
    assert_eq!(relabelled["status"], "finished");
    assert_eq!(relabelled["players"][0]["result"], "win");
    let records = structured(&call(&app, &key, "get_deck_records", json!({})).await);
    assert_eq!(records["records"][0]["wins"], 1);

    // Deleting it takes its result out of the deck's record.
    let deleted = structured(
        &call(
            &app,
            &key,
            "delete_life_game",
            json!({ "game_id": game_id }),
        )
        .await,
    );
    assert_eq!(deleted["status"], "finished");
    assert_eq!(deleted["deck_records_changed"], true);
    let records = structured(&call(&app, &key, "get_deck_records", json!({})).await);
    assert_eq!(records["records"], json!([]));
}

#[tokio::test]
async fn the_seat_bounds_hold_twelve_players_and_never_the_last_one() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-lifem-caps@example.com", "read_write").await;
    let game = start(&app, &key, &["Solo"]).await;
    let game_id = id(&game);

    let message = tool_error(
        &call(
            &app,
            &key,
            "remove_life_player",
            json!({ "game_id": game_id, "player_id": player(&game, 0) }),
        )
        .await,
    );
    assert!(message.contains("delete the game instead"), "{message}");

    let mut last = game;
    for n in 2..=12 {
        last = structured(
            &call(
                &app,
                &key,
                "add_life_player",
                json!({ "game_id": game_id, "name": format!("P{n}") }),
            )
            .await,
        );
    }
    assert_eq!(last["players"].as_array().unwrap().len(), 12);
    let message = tool_error(
        &call(
            &app,
            &key,
            "add_life_player",
            json!({ "game_id": game_id, "name": "Thirteenth" }),
        )
        .await,
    );
    assert!(message.contains("at most 12"), "{message}");
    assert_eq!(counts(&app).await.1, 12);

    // More ids than a game can have is refused before the game is read.
    let message = tool_error(
        &call(
            &app,
            &key,
            "reorder_life_players",
            json!({ "game_id": 999_999, "player_ids": (1..=13).collect::<Vec<i64>>() }),
        )
        .await,
    );
    assert!(message.contains("1–12"), "{message}");
}
