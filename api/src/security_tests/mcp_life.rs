//! HTTP-level tests for the MCP life-counter tools (`list_life_games`, `get_life_game`,
//! `get_deck_records`, `start_life_game`, `change_life`, `undo_life_change`,
//! `finish_life_game`), driving the real router through `/api/mcp`: the write-scope seam for
//! all four writes, per-user isolation (a foreign game is the cores' not-found for every tool
//! taking `game_id`), the start → change → undo → finish round trip, the finished-game gate,
//! and `change_life`'s whole-call refusal vs per-item errors. Reuses the MCP suite's helpers.

use sea_orm::{EntityTrait, PaginatorTrait};

use super::harness::*;
use super::mcp::{call, mcp_app, structured, token_for, tool_error, user_with_key};
use crate::entities::prelude::{LifeEvent, LifeSession};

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

/// Start a two-player game over MCP and return the result.
async fn start_duel(app: &TestApp, key: &str) -> Value {
    let result = call(
        app,
        key,
        "start_life_game",
        json!({ "starting_life": 20, "players": [{ "name": "Ann" }, { "name": "Bo" }] }),
    )
    .await;
    structured(&result)
}

fn id(value: &Value) -> i64 {
    value["id"].as_i64().expect("id")
}

fn player(game: &Value, index: usize) -> i64 {
    id(&game["players"][index])
}

async fn counts(app: &TestApp) -> (u64, u64) {
    (
        LifeSession::find().count(&app.state.db).await.unwrap(),
        LifeEvent::find().count(&app.state.db).await.unwrap(),
    )
}

#[tokio::test]
async fn read_only_credentials_can_read_games_but_every_life_write_is_refused() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-life-ro@example.com", "read").await;
    let (_, token) = token_for(&app, &session, "read", MCP_RESOURCE).await;
    // A game started over REST (session credential), so there is something to try to change.
    let (status, _, detail) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/tools/mtg/life/sessions",
            &session,
            json!({ "players": [{ "name": "Ann" }, { "name": "Bo" }] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    let game_id = detail["session"]["id"].as_i64().unwrap();
    let ann = detail["session"]["players"][0]["id"].as_i64().unwrap();

    for (credential, hint) in [(&key, "read_write API key"), (&token, "reconnect")] {
        let listed = structured(&call(&app, credential, "list_life_games", json!({})).await);
        assert_eq!(listed["games"][0]["id"], game_id);
        let got = structured(
            &call(
                &app,
                credential,
                "get_life_game",
                json!({ "game_id": game_id }),
            )
            .await,
        );
        assert_eq!(got["status"], "active");
        structured(&call(&app, credential, "get_deck_records", json!({})).await);

        for (tool, arguments) in [
            ("start_life_game", json!({ "players": [{ "name": "X" }] })),
            (
                "change_life",
                json!({ "game_id": game_id, "changes": [{ "player_id": ann, "delta": -3 }] }),
            ),
            (
                "undo_life_change",
                json!({ "game_id": game_id, "event_id": 1 }),
            ),
            (
                "finish_life_game",
                json!({ "game_id": game_id, "winner_player_id": ann }),
            ),
        ] {
            let message = tool_error(&call(&app, credential, tool, arguments).await);
            assert!(message.contains("read-only"), "{tool}: {message}");
            assert!(message.contains(hint), "{tool}: {message}");
        }
    }
    assert_eq!(counts(&app).await, (1, 0), "nothing was written");
    let got = structured(&call(&app, &key, "get_life_game", json!({ "game_id": game_id })).await);
    assert_eq!(got["status"], "active");
    assert_eq!(got["players"][0]["life"], 20);
}

#[tokio::test]
async fn another_users_game_is_not_found_for_every_tool_that_takes_a_game_id() {
    let app = mcp_app().await;
    let (_, alice) = user_with_key(&app, "mcp-life-alice@example.com", "read_write").await;
    let (_, bob) = user_with_key(&app, "mcp-life-bob@example.com", "read_write").await;
    let game = start_duel(&app, &alice).await;
    let game_id = id(&game);
    let ann = player(&game, 0);
    let changed = structured(
        &call(
            &app,
            &alice,
            "change_life",
            json!({ "game_id": game_id, "changes": [{ "player_id": ann, "delta": -2 }] }),
        )
        .await,
    );
    let event_id = changed["changes"][0]["event_id"].as_i64().unwrap();

    // Every id-taking tool, as a function of the game id it names, so the same call can be made
    // against Alice's game and against an id nobody has.
    type Arguments = Box<dyn Fn(i64) -> Value>;
    let calls: [(&str, Arguments); 5] = [
        ("get_life_game", Box::new(|g| json!({ "game_id": g }))),
        (
            "change_life",
            Box::new(
                move |g| json!({ "game_id": g, "changes": [{ "player_id": ann, "delta": -5 }] }),
            ),
        ),
        (
            "undo_life_change",
            Box::new(move |g| json!({ "game_id": g, "event_id": event_id })),
        ),
        (
            "finish_life_game",
            Box::new(move |g| json!({ "game_id": g, "winner_player_id": ann })),
        ),
        (
            "start_life_game",
            Box::new(|g| json!({ "from_game_id": g })),
        ),
    ];
    const UNKNOWN: i64 = 999_999;
    for (tool, arguments) in &calls {
        let foreign = tool_error(&call(&app, &bob, tool, arguments(game_id)).await);
        assert!(foreign.contains("not found"), "{tool}: {foreign}");
        // An unknown id answers exactly the same — no existence oracle. (Normalised in case the
        // message names the id it was given.)
        let unknown = tool_error(&call(&app, &bob, tool, arguments(UNKNOWN)).await);
        assert_eq!(
            foreign.replace(&game_id.to_string(), "<id>"),
            unknown.replace(&UNKNOWN.to_string(), "<id>"),
            "{tool}: a foreign game and an unknown one must be indistinguishable"
        );
    }

    let listed = structured(&call(&app, &bob, "list_life_games", json!({})).await);
    assert_eq!(listed["games"], json!([]));
    let after =
        structured(&call(&app, &alice, "get_life_game", json!({ "game_id": game_id })).await);
    assert_eq!(after["status"], "active");
    assert_eq!(
        after["players"][0]["life"], 18,
        "Bob's calls changed nothing"
    );
    assert_eq!(after["history"].as_array().unwrap().len(), 1);
    assert_eq!(counts(&app).await, (1, 1), "Bob started no rematch either");
}

#[tokio::test]
async fn start_change_undo_finish_round_trip() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-life-play@example.com", "read_write").await;
    let deck = create_deck(&app, &session, "Atraxa Superfriends").await;
    create_deck(&app, &session, "Krenko Goblins").await;

    // A seat's deck is the deck_id list_decks reports — the one way to name a deck.
    let listed =
        structured(&call(&app, &key, "list_decks", json!({ "query": "superfriends" })).await);
    assert_eq!(listed["decks"].as_array().unwrap().len(), 1, "{listed:?}");
    assert_eq!(listed["decks"][0]["deck_id"], deck);
    let deck_id = listed["decks"][0]["deck_id"].clone();

    let game = structured(
        &call(
            &app,
            &key,
            "start_life_game",
            json!({
                "format": "commander",
                "starting_life": 40,
                "players": [
                    { "name": "Me", "deck_id": deck_id },
                    { "name": "Sam", "commander_card_id": WHITE_SENTINEL },
                ],
            }),
        )
        .await,
    );
    let game_id = id(&game);
    assert_eq!(game["status"], "active");
    assert_eq!(game["format"], "commander");
    assert_eq!(game["counters"], json!(["commander_damage"]));
    assert_eq!(
        game["url"],
        format!("https://sitemap.test/tools/mtg/life/{game_id}")
    );
    assert!(game.get("layout").is_none(), "layout is SPA presentation");
    let (me, sam) = (player(&game, 0), player(&game, 1));
    assert_eq!(game["players"][0]["deck_id"], deck);
    assert_eq!(game["players"][0]["deck_name"], "Atraxa Superfriends");
    assert_eq!(game["players"][0]["life"], 40);
    assert_eq!(game["players"][1]["commander_card_id"], WHITE_SENTINEL);
    assert!(game["players"][1]["commander_name"].is_string());
    assert!(game["players"][1].get("rotation").is_none());
    assert_eq!(game["history"], json!([]));
    assert_eq!(game["history_truncated"], false);

    // The game in progress is found the way the instructions say.
    let active =
        structured(&call(&app, &key, "list_life_games", json!({ "status": "active" })).await);
    assert_eq!(active["games"][0]["id"], game_id);

    // "I'm down 5, and Sam took 5 commander damage from me."
    let changed = structured(
        &call(
            &app,
            &key,
            "change_life",
            json!({ "game_id": game_id, "changes": [
                { "player_id": me, "delta": -5 },
                { "player_id": sam, "counter": "commander_damage", "delta": 5, "source_player_id": me },
            ] }),
        )
        .await,
    );
    let items = changed["changes"].as_array().unwrap();
    assert_eq!(items[0]["player_name"], "Me");
    assert_eq!(items[0]["counter"], "life");
    assert_eq!(items[0]["value"], 35);
    assert_eq!(items[1]["counter"], "commander_damage");
    assert_eq!(items[1]["source_player_name"], "Me");
    assert_eq!(items[1]["value"], 5);
    let life_event = items[0]["event_id"].as_i64().unwrap();
    assert!(items[1]["event_id"].is_i64());

    let got = structured(&call(&app, &key, "get_life_game", json!({ "game_id": game_id })).await);
    assert_eq!(got["players"][0]["life"], 35);
    assert_eq!(
        got["players"][1]["life"], 40,
        "commander damage never moves life"
    );
    assert_eq!(
        got["players"][1]["counters"]["commander_damage"],
        json!([{ "from_player_id": me, "from_player_name": "Me", "value": 5 }])
    );
    let history = got["history"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0]["event_id"], life_event);
    assert_eq!(history[0]["value_after"], 35);
    assert_eq!(history[1]["source_player_id"], me);

    // "Undo that" — the life change, from the middle of the history.
    let undone = structured(
        &call(
            &app,
            &key,
            "undo_life_change",
            json!({ "game_id": game_id, "event_id": life_event }),
        )
        .await,
    );
    assert_eq!(undone["players"][0]["life"], 40);
    assert_eq!(
        undone["players"][1]["counters"]["commander_damage"][0]["value"],
        5
    );
    assert_eq!(undone["history"].as_array().unwrap().len(), 1);

    // An absolute correction: "I'm at 34".
    let set = structured(
        &call(
            &app,
            &key,
            "change_life",
            json!({ "game_id": game_id, "changes": [{ "player_id": me, "set_to": 34 }] }),
        )
        .await,
    );
    assert_eq!(set["changes"][0]["value"], 34);

    let finished = structured(
        &call(
            &app,
            &key,
            "finish_life_game",
            json!({ "game_id": game_id, "winner_player_id": me }),
        )
        .await,
    );
    assert_eq!(finished["status"], "finished");
    assert!(finished["finished_at"].is_string());
    assert_eq!(finished["players"][0]["result"], "win");
    assert_eq!(finished["players"][1]["result"], "loss");

    let records = structured(&call(&app, &key, "get_deck_records", json!({})).await);
    assert_eq!(records["has_more"], false);
    assert_eq!(records["total"], 1);
    assert_eq!(records["records"][0]["deck_id"], deck);
    assert_eq!(records["records"][0]["games"], 1);
    assert_eq!(records["records"][0]["wins"], 1);
    let narrowed = structured(
        &call(
            &app,
            &key,
            "get_deck_records",
            json!({ "deck_id": deck + 1000 }),
        )
        .await,
    );
    assert_eq!(narrowed["records"], json!([]));

    let active =
        structured(&call(&app, &key, "list_life_games", json!({ "status": "active" })).await);
    assert_eq!(active["games"], json!([]));
    let done = structured(
        &call(
            &app,
            &key,
            "list_life_games",
            json!({ "status": "finished" }),
        )
        .await,
    );
    assert_eq!(done["games"][0]["id"], game_id);

    // A rematch copies the table.
    let rematch = structured(
        &call(
            &app,
            &key,
            "start_life_game",
            json!({ "from_game_id": game_id }),
        )
        .await,
    );
    assert_ne!(id(&rematch), game_id);
    assert_eq!(rematch["players"][0]["deck_id"], deck);
    assert_eq!(rematch["players"][0]["life"], 40);
}

/// The stored layout and each seat's rotation, in seat order — not on the MCP wire (they are SPA
/// presentation), so read from the rows.
async fn table_of(app: &TestApp, game_id: i64) -> (String, Vec<i32>) {
    use crate::entities::life_session_player;
    use crate::entities::prelude::LifeSessionPlayer;
    use sea_orm::{ColumnTrait, QueryFilter, QueryOrder};
    let session = LifeSession::find_by_id(game_id as i32)
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("session row");
    let rotations = LifeSessionPlayer::find()
        .filter(life_session_player::Column::SessionId.eq(game_id as i32))
        .order_by_asc(life_session_player::Column::Position)
        .all(&app.state.db)
        .await
        .unwrap()
        .into_iter()
        .map(|seat| seat.rotation)
        .collect();
    (session.layout, rotations)
}

/// What a fresh game of `count` seats is laid out as: the core's per-count default layout and
/// that layout's seat rotations.
fn default_table(count: usize) -> (String, Vec<i32>) {
    use crate::handlers::tools::life::{default_layout_for, default_rotation_for};
    let layout = default_layout_for(count);
    let rotations = (0..count)
        .map(|position| default_rotation_for(layout, position, count))
        .collect();
    (layout.to_string(), rotations)
}

#[tokio::test]
async fn a_rematch_with_new_seats_gets_their_default_layout_but_a_copy_keeps_the_old_one() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-life-layout@example.com", "read_write").await;
    let pod = structured(
        &call(
            &app,
            &key,
            "start_life_game",
            json!({ "players": [{ "name": "A" }, { "name": "B" }, { "name": "C" }, { "name": "D" }] }),
        )
        .await,
    );
    let pod_id = id(&pod);
    let four = table_of(&app, pod_id).await;
    assert_eq!(four, default_table(4));
    assert_eq!(four.0, "pinwheel");

    // Two of the pod play again: a two-seat pinwheel (with a sideways seat) is a table the SPA
    // never offers, so the new seat list gets the two-player default instead.
    let duel = structured(
        &call(
            &app,
            &key,
            "start_life_game",
            json!({ "from_game_id": pod_id, "players": [{ "name": "A" }, { "name": "B" }] }),
        )
        .await,
    );
    assert_eq!(duel["players"].as_array().unwrap().len(), 2);
    assert_eq!(table_of(&app, id(&duel)).await, default_table(2));

    // Copying the seats copies the table as it was.
    let again = structured(
        &call(
            &app,
            &key,
            "start_life_game",
            json!({ "from_game_id": pod_id }),
        )
        .await,
    );
    assert_eq!(table_of(&app, id(&again)).await, four);
}

#[tokio::test]
async fn another_users_deck_is_not_found_and_has_no_records() {
    let app = mcp_app().await;
    let (alice_session, alice) =
        user_with_key(&app, "mcp-life-deck-alice@example.com", "read_write").await;
    let (_, bob) = user_with_key(&app, "mcp-life-deck-bob@example.com", "read_write").await;
    let deck = create_deck(&app, &alice_session, "Alice's Elves").await;
    // Give Alice's deck a record, so an empty answer to Bob means "not yours", not "no games".
    let game = structured(
        &call(
            &app,
            &alice,
            "start_life_game",
            json!({ "players": [{ "name": "Alice", "deck_id": deck }, { "name": "Cat" }] }),
        )
        .await,
    );
    let alice_seat = player(&game, 0);
    structured(
        &call(
            &app,
            &alice,
            "finish_life_game",
            json!({ "game_id": id(&game), "winner_player_id": alice_seat }),
        )
        .await,
    );
    let mine =
        structured(&call(&app, &alice, "get_deck_records", json!({ "deck_id": deck })).await);
    assert_eq!(mine["records"][0]["games"], 1);
    let before = counts(&app).await;

    let message = tool_error(
        &call(
            &app,
            &bob,
            "start_life_game",
            json!({ "players": [{ "name": "Bob", "deck_id": deck }] }),
        )
        .await,
    );
    assert!(message.contains("not found"), "{message}");
    assert_eq!(
        counts(&app).await,
        before,
        "Bob's refused start wrote nothing"
    );

    let theirs =
        structured(&call(&app, &bob, "get_deck_records", json!({ "deck_id": deck })).await);
    assert_eq!(theirs["records"], json!([]));
    let all = structured(&call(&app, &bob, "get_deck_records", json!({})).await);
    assert_eq!(all["records"], json!([]));
}

#[tokio::test]
async fn a_finished_game_refuses_every_change_and_undo() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-life-done@example.com", "read_write").await;
    let game = start_duel(&app, &key).await;
    let (game_id, ann) = (id(&game), player(&game, 0));
    let changed = structured(
        &call(
            &app,
            &key,
            "change_life",
            json!({ "game_id": game_id, "changes": [{ "player_id": ann, "delta": -3 }] }),
        )
        .await,
    );
    let event_id = changed["changes"][0]["event_id"].as_i64().unwrap();
    structured(
        &call(
            &app,
            &key,
            "finish_life_game",
            json!({ "game_id": game_id, "draw": true }),
        )
        .await,
    );

    for (tool, arguments) in [
        (
            "change_life",
            json!({ "game_id": game_id, "changes": [{ "player_id": ann, "delta": -1 }] }),
        ),
        (
            "undo_life_change",
            json!({ "game_id": game_id, "event_id": event_id }),
        ),
        (
            "finish_life_game",
            json!({ "game_id": game_id, "winner_player_id": ann }),
        ),
    ] {
        let message = tool_error(&call(&app, &key, tool, arguments).await);
        assert!(message.contains("finished"), "{tool}: {message}");
    }
    let got = structured(&call(&app, &key, "get_life_game", json!({ "game_id": game_id })).await);
    assert_eq!(got["players"][0]["life"], 17);
    assert_eq!(got["players"][0]["result"], "draw");
    assert_eq!(counts(&app).await, (1, 1));
}

#[tokio::test]
async fn a_malformed_change_refuses_the_whole_call_but_a_bad_item_fails_alone() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-life-caps@example.com", "read_write").await;
    let game = start_duel(&app, &key).await;
    let (game_id, ann, bo) = (id(&game), player(&game, 0), player(&game, 1));

    let too_many: Vec<Value> = (0..21)
        .map(|_| json!({ "player_id": ann, "delta": -1 }))
        .collect();
    let message = tool_error(
        &call(
            &app,
            &key,
            "change_life",
            json!({ "game_id": game_id, "changes": too_many }),
        )
        .await,
    );
    assert!(message.contains("between 1 and 20"), "{message}");
    for bad in [
        json!({ "player_id": bo, "delta": 1001 }),
        json!({ "player_id": bo, "delta": -1, "set_to": 3 }),
        json!({ "player_id": bo }),
        json!({ "player_id": bo, "counter": "commander_damage", "delta": 2 }),
        json!({ "player_id": bo, "counter": "poison", "set_to": -1 }),
    ] {
        let message = tool_error(
            &call(
                &app,
                &key,
                "change_life",
                json!({ "game_id": game_id, "changes": [{ "player_id": ann, "delta": -1 }, bad] }),
            )
            .await,
        );
        assert!(message.starts_with("change 2:"), "{message}");
    }
    let message = tool_error(
        &call(
            &app,
            &key,
            "change_life",
            json!({ "game_id": game_id, "changes": [] }),
        )
        .await,
    );
    assert!(message.contains("between 1 and 20"), "{message}");
    assert_eq!(counts(&app).await, (1, 0), "a refused call writes nothing");

    // Past validation, each item stands alone: an unknown player and an untracked counter
    // fail on their own items while the valid one applies.
    let out = structured(
        &call(
            &app,
            &key,
            "change_life",
            json!({ "game_id": game_id, "changes": [
                { "player_id": 999_999, "delta": -1 },
                { "player_id": ann, "counter": "poison", "delta": 1 },
                { "player_id": bo, "delta": -4 },
            ] }),
        )
        .await,
    );
    let items = out["changes"].as_array().unwrap();
    assert!(items[0]["error"].as_str().unwrap().contains("not found"));
    assert!(items[0]["value"].is_null());
    assert!(items[0]["event_id"].is_null());
    assert!(items[1]["error"].as_str().unwrap().contains("poison"));
    assert_eq!(items[2]["value"], 16);
    assert!(items[2].get("error").is_none());
    assert_eq!(counts(&app).await, (1, 1));

    // Arguments of the wrong shape (an unknown counter) are a protocol-level -32602.
    let (status, _, body) = send(
        &app,
        super::mcp::legacy(
            &key,
            "tools/call",
            json!({ "name": "change_life", "arguments": {
                "game_id": game_id,
                "changes": [{ "player_id": ann, "counter": "stun", "delta": 1 }],
            } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["error"]["code"], -32602, "{body:?}");

    // finish_life_game needs exactly one of a winner or a draw.
    let message = tool_error(
        &call(
            &app,
            &key,
            "finish_life_game",
            json!({ "game_id": game_id }),
        )
        .await,
    );
    assert!(message.contains("exactly one"), "{message}");
    // So is a list over its cap.
    let message = tool_error(&call(&app, &key, "list_life_games", json!({ "limit": 21 })).await);
    assert!(message.contains("limit"), "{message}");
}

/// The ids on one page of `list_life_games` / one page of a game's history.
fn ids_of(list: &Value, key: &str) -> Vec<i64> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|v| v[key].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn older_games_and_older_history_are_reachable_page_by_page() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-life-paging@example.com", "read_write").await;

    // 23 games, then a page of 10 walks back through them: 10 + 10 + 3, newest first, no
    // game repeated or skipped, the total exact on every page.
    let mut started = Vec::new();
    for _ in 0..23 {
        started.push(id(&start_duel(&app, &key).await));
    }
    let mut seen = Vec::new();
    for (page, len, more) in [(1, 10, true), (2, 10, true), (3, 3, false)] {
        let listed = structured(
            &call(
                &app,
                &key,
                "list_life_games",
                json!({ "limit": 10, "page": page }),
            )
            .await,
        );
        assert_eq!(listed["total"], 23);
        assert_eq!(listed["page"], page);
        assert_eq!(listed["has_more"], more);
        let games = ids_of(&listed["games"], "id");
        assert_eq!(games.len(), len);
        seen.extend(games);
    }
    seen.sort_unstable();
    let mut expected = started.clone();
    expected.sort_unstable();
    assert_eq!(seen, expected, "every game exactly once across the pages");

    // The status filter holds across pages: finish one, and only it is "finished".
    let finished_id = started[0];
    let game = structured(
        &call(
            &app,
            &key,
            "get_life_game",
            json!({ "game_id": finished_id }),
        )
        .await,
    );
    structured(
        &call(
            &app,
            &key,
            "finish_life_game",
            json!({ "game_id": finished_id, "winner_player_id": player(&game, 0) }),
        )
        .await,
    );
    let done = structured(
        &call(
            &app,
            &key,
            "list_life_games",
            json!({ "status": "finished" }),
        )
        .await,
    );
    assert_eq!(done["total"], 1);
    assert_eq!(done["games"][0]["id"], finished_id);
    let active = structured(
        &call(
            &app,
            &key,
            "list_life_games",
            json!({ "status": "active", "limit": 20, "page": 2 }),
        )
        .await,
    );
    assert_eq!(active["total"], 22);
    assert_eq!(active["games"].as_array().unwrap().len(), 2);
    assert_eq!(active["has_more"], false);

    // 35 changes on one game: page 1 is the newest 30, page 2 the first 5 — and the very first
    // change, only reachable there, can be undone.
    let game_id = started[1];
    let game = structured(&call(&app, &key, "get_life_game", json!({ "game_id": game_id })).await);
    let ann = player(&game, 0);
    let mut event_ids = Vec::new();
    for count in [20, 15] {
        let changes: Vec<Value> = (0..count)
            .map(|_| json!({ "player_id": ann, "delta": -1 }))
            .collect();
        let changed = structured(
            &call(
                &app,
                &key,
                "change_life",
                json!({ "game_id": game_id, "changes": changes }),
            )
            .await,
        );
        event_ids.extend(ids_of(&changed["changes"], "event_id"));
    }
    let newest =
        structured(&call(&app, &key, "get_life_game", json!({ "game_id": game_id })).await);
    assert_eq!(newest["history_total"], 35);
    assert_eq!(newest["history_page"], 1);
    assert_eq!(newest["history_truncated"], true);
    assert_eq!(
        ids_of(&newest["history"], "event_id"),
        event_ids[5..].to_vec()
    );
    let older = structured(
        &call(
            &app,
            &key,
            "get_life_game",
            json!({ "game_id": game_id, "history_page": 2 }),
        )
        .await,
    );
    assert_eq!(older["history_total"], 35);
    assert_eq!(older["history_truncated"], false);
    assert_eq!(
        ids_of(&older["history"], "event_id"),
        event_ids[..5].to_vec()
    );

    let undone = structured(
        &call(
            &app,
            &key,
            "undo_life_change",
            json!({ "game_id": game_id, "event_id": event_ids[0] }),
        )
        .await,
    );
    assert_eq!(undone["players"][0]["life"], 20 - 34);
    // A write answers with the newest page only.
    assert_eq!(undone["history_total"], 34);
    assert_eq!(undone["history_page"], 1);
    assert_eq!(undone["history"].as_array().unwrap().len(), 30);

    // Every new page argument is bounded.
    for (tool, args) in [
        ("list_life_games", json!({ "page": 0 })),
        ("list_life_games", json!({ "page": 10_001 })),
        (
            "get_life_game",
            json!({ "game_id": game_id, "history_page": 0 }),
        ),
        ("get_deck_records", json!({ "page": 1001 })),
    ] {
        let message = tool_error(&call(&app, &key, tool, args).await);
        assert!(
            message.contains("page must be between 1 and"),
            "{tool}: {message}"
        );
    }
}
