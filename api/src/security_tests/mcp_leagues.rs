//! HTTP-level tests for the MCP league tools (`list_leagues`, `get_league` and the ten league
//! writes), driving the real router through `/api/mcp`: the write-scope seam for every write
//! (a read-only key and a read-only OAuth grant), per-user isolation (a foreign league is the
//! cores' one not-found, indistinguishable from an unknown one), the undeclared-argument guard,
//! and a round trip — a league paired and started over MCP, its game played and finished with
//! the life tools, the standings and deck records derived from it — plus attaching a finished
//! tracked game and the finished league's 409. Reuses the MCP suite's helpers.

use sea_orm::{EntityTrait, PaginatorTrait};

use super::harness::*;
use super::mcp::{call, mcp_app, structured, token_for, tool_error, user_with_key};
use crate::entities::prelude::{League, LeagueMatch, LeaguePlayer, LifeSession};

const MCP_RESOURCE: &str = "https://sitemap.test/api/mcp";

/// Every league write, as a function of the league, player and match ids it names.
type Arguments = Box<dyn Fn(i64, i64, i64) -> Value>;

fn league_writes() -> Vec<(&'static str, Arguments)> {
    vec![
        (
            "create_league",
            Box::new(|_, _, _| json!({ "name": "Another" })),
        ),
        (
            "update_league",
            Box::new(|l, _, _| json!({ "league_id": l, "name": "Renamed" })),
        ),
        (
            "delete_league",
            Box::new(|l, _, _| json!({ "league_id": l })),
        ),
        (
            "add_league_player",
            Box::new(|l, _, _| json!({ "league_id": l, "name": "Newcomer" })),
        ),
        (
            "update_league_player",
            Box::new(|l, p, _| json!({ "league_id": l, "player_id": p, "dropped": true })),
        ),
        (
            "remove_league_player",
            Box::new(|l, p, _| json!({ "league_id": l, "player_id": p })),
        ),
        (
            "pair_league_round",
            Box::new(|l, _, _| json!({ "league_id": l })),
        ),
        (
            "add_league_match",
            Box::new(|l, p, _| json!({ "league_id": l, "player_ids": [p] })),
        ),
        (
            "delete_league_match",
            Box::new(|l, _, m| json!({ "league_id": l, "match_id": m })),
        ),
        (
            "start_league_match",
            Box::new(|l, _, m| json!({ "league_id": l, "match_id": m })),
        ),
    ]
}

/// (leagues, players, matches, games) stored.
async fn counts(app: &TestApp) -> (u64, u64, u64, u64) {
    let db = &app.state.db;
    (
        League::find().count(db).await.unwrap(),
        LeaguePlayer::find().count(db).await.unwrap(),
        LeagueMatch::find().count(db).await.unwrap(),
        LifeSession::find().count(db).await.unwrap(),
    )
}

/// A league over REST with `names` on its roster and one pending table of the first two:
/// `(league_id, first player id, match id)`.
async fn rest_league(app: &TestApp, session: &str, names: &[&str]) -> (i64, i64, i64) {
    let (status, _, league) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/tools/mtg/leagues",
            session,
            json!({ "name": "Kept", "pod_size": 2, "players": names }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{league:?}");
    let league_id = league["league"]["id"].as_i64().unwrap();
    let first = league["players"][0]["id"].as_i64().unwrap();
    let second = league["players"][1]["id"].as_i64().unwrap();
    let (status, _, paired) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/tools/mtg/leagues/{league_id}/matches"),
            session,
            json!({ "player_ids": [first, second] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paired:?}");
    let match_id = paired["rounds"][0]["matches"][0]["id"].as_i64().unwrap();
    (league_id, first, match_id)
}

#[tokio::test]
async fn a_read_only_credential_reads_leagues_but_every_league_write_is_refused() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-league-ro@example.com", "read").await;
    let (_, token) = token_for(&app, &session, "read", MCP_RESOURCE).await;
    let (league_id, player_id, match_id) = rest_league(&app, &session, &["Ann", "Bo"]).await;
    let before = counts(&app).await;

    for (credential, hint) in [(&key, "read_write API key"), (&token, "reconnect")] {
        let listed = structured(&call(&app, credential, "list_leagues", json!({})).await);
        assert_eq!(listed["total"], 1, "{listed:?}");
        assert_eq!(listed["leagues"][0]["id"], league_id);
        let got = structured(
            &call(
                &app,
                credential,
                "get_league",
                json!({ "league_id": league_id }),
            )
            .await,
        );
        assert_eq!(got["name"], "Kept");
        assert_eq!(got["rounds"][0]["matches"][0]["state"], "pending");
        for (tool, arguments) in league_writes() {
            let message = tool_error(
                &call(
                    &app,
                    credential,
                    tool,
                    arguments(league_id, player_id, match_id),
                )
                .await,
            );
            assert!(message.contains("read-only"), "{tool}: {message}");
            assert!(message.contains(hint), "{tool}: {message}");
        }
    }
    assert_eq!(counts(&app).await, before, "nothing was written");
}

#[tokio::test]
async fn another_users_league_is_not_found_for_every_league_tool() {
    let app = mcp_app().await;
    let (alice_session, _) =
        user_with_key(&app, "mcp-league-alice@example.com", "read_write").await;
    let (_, bob) = user_with_key(&app, "mcp-league-bob@example.com", "read_write").await;
    let (league_id, player_id, match_id) =
        rest_league(&app, &alice_session, &["Ann", "Bo", "Cy"]).await;
    let before = counts(&app).await;

    const UNKNOWN: i64 = 999_999;
    let reads: Vec<(&str, Arguments)> =
        vec![("get_league", Box::new(|l, _, _| json!({ "league_id": l })))];
    for (tool, arguments) in reads.into_iter().chain(league_writes()) {
        if tool == "create_league" {
            continue;
        }
        let foreign =
            tool_error(&call(&app, &bob, tool, arguments(league_id, player_id, match_id)).await);
        assert!(foreign.contains("league not found"), "{tool}: {foreign}");
        let unknown =
            tool_error(&call(&app, &bob, tool, arguments(UNKNOWN, player_id, match_id)).await);
        assert_eq!(
            foreign, unknown,
            "{tool}: foreign and unknown must be indistinguishable"
        );
    }
    let listed = structured(&call(&app, &bob, "list_leagues", json!({})).await);
    assert_eq!(listed["total"], 0, "{listed:?}");

    // Bob's own league cannot reach Alice's players or tables: they are another league's.
    let own = structured(
        &call(
            &app,
            &bob,
            "create_league",
            json!({ "name": "Bob's pod", "players": ["Di", "Ed"] }),
        )
        .await,
    );
    let own_id = own["id"].as_i64().unwrap();
    for (tool, arguments, expected) in [
        (
            "update_league_player",
            json!({ "league_id": own_id, "player_id": player_id, "name": "Stolen" }),
            "player not found",
        ),
        (
            "remove_league_player",
            json!({ "league_id": own_id, "player_id": player_id }),
            "player not found",
        ),
        (
            "start_league_match",
            json!({ "league_id": own_id, "match_id": match_id }),
            "match not found",
        ),
        (
            "delete_league_match",
            json!({ "league_id": own_id, "match_id": match_id }),
            "match not found",
        ),
    ] {
        let message = tool_error(&call(&app, &bob, tool, arguments).await);
        assert!(message.contains(expected), "{tool}: {message}");
    }
    // A foreign player id on a hand-paired table is the core's 422 (the league was found).
    let message = tool_error(
        &call(
            &app,
            &bob,
            "add_league_match",
            json!({ "league_id": own_id, "player_ids": [player_id] }),
        )
        .await,
    );
    assert!(message.contains("member of this league"), "{message}");

    let (leagues, players, matches, games) = counts(&app).await;
    assert_eq!(
        (leagues, players, matches, games),
        (before.0 + 1, before.1 + 2, before.2, before.3),
        "Bob's calls changed nothing of Alice's"
    );
}

#[tokio::test]
async fn a_write_refuses_an_argument_it_does_not_declare_and_writes_nothing() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-league-args@example.com", "read_write").await;
    let league = structured(
        &call(
            &app,
            &key,
            "create_league",
            json!({ "name": "Strict", "players": ["Ann", "Bo"] }),
        )
        .await,
    );
    let league_id = league["id"].as_i64().unwrap();
    let before = counts(&app).await;

    let message = tool_error(
        &call(
            &app,
            &key,
            "pair_league_round",
            json!({ "league_id": league_id, "preview": true }),
        )
        .await,
    );
    assert!(
        message.contains("pair_league_round has no preview"),
        "{message}"
    );
    let message = tool_error(
        &call(
            &app,
            &key,
            "update_league",
            json!({ "league_id": league_id, "status": "finished", "statuss": "active" }),
        )
        .await,
    );
    assert!(message.contains("does not take `statuss`"), "{message}");
    assert!(message.contains("nothing was changed"), "{message}");
    // Exactly one way to add a table, and an edit that names nothing, refused up front.
    let message = tool_error(
        &call(
            &app,
            &key,
            "add_league_match",
            json!({ "league_id": league_id, "player_ids": [1], "game_id": 1 }),
        )
        .await,
    );
    assert!(message.contains("exactly one of player_ids"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "update_league",
            json!({ "league_id": league_id }),
        )
        .await,
    );
    assert!(message.contains("at least one setting"), "{message}");
    assert_eq!(counts(&app).await, before);
    let got = structured(&call(&app, &key, "get_league", json!({ "league_id": league_id })).await);
    assert_eq!(got["status"], "active");
    assert_eq!(got["round_count"], 0);
}

#[tokio::test]
async fn a_league_table_started_and_finished_over_mcp_scores_the_standings() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-league-play@example.com", "read_write").await;
    let (status, _, deck) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &session,
            json!({ "name": "Atraxa" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    let deck_id = deck["id"].as_i64().unwrap();

    let league = structured(
        &call(
            &app,
            &key,
            "create_league",
            json!({ "name": "Thursday", "pod_size": 2, "starting_life": 20, "players": ["Ann", "Bo"] }),
        )
        .await,
    );
    let league_id = league["id"].as_i64().unwrap();
    assert!(
        league["url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/tools/mtg/leagues/{league_id}")),
        "{league:?}"
    );
    let ann = league["players"][0]["id"].as_i64().unwrap();
    let bo = league["players"][1]["id"].as_i64().unwrap();
    let linked = structured(
        &call(
            &app,
            &key,
            "update_league_player",
            json!({ "league_id": league_id, "player_id": ann, "deck_id": deck_id }),
        )
        .await,
    );
    assert_eq!(linked["players"][0]["deck_id"], deck_id);

    // Pair, start: the answer is the life game, linked back to the league table.
    let paired = structured(
        &call(
            &app,
            &key,
            "pair_league_round",
            json!({ "league_id": league_id, "method": "random" }),
        )
        .await,
    );
    let table = &paired["rounds"][0]["matches"][0];
    assert_eq!(table["state"], "pending", "{paired:?}");
    let match_id = table["id"].as_i64().unwrap();
    let game = structured(
        &call(
            &app,
            &key,
            "start_league_match",
            json!({ "league_id": league_id, "match_id": match_id }),
        )
        .await,
    );
    let game_id = game["id"].as_i64().unwrap();
    assert_eq!(game["league"]["league_id"], league_id, "{game:?}");
    assert_eq!(game["league"]["match_id"], match_id);
    assert_eq!(game["starting_life"], 20);
    let seat_of = |name: &str| {
        game["players"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .map(|p| p["id"].as_i64().unwrap())
            .expect(name)
    };
    let (ann_seat, bo_seat) = (seat_of("Ann"), seat_of("Bo"));
    // A second start is the core's 409; a new round waits for this one.
    let again = tool_error(
        &call(
            &app,
            &key,
            "start_league_match",
            json!({ "league_id": league_id, "match_id": match_id }),
        )
        .await,
    );
    assert!(again.contains("already has a game"), "{again}");
    let waiting = tool_error(
        &call(
            &app,
            &key,
            "pair_league_round",
            json!({ "league_id": league_id }),
        )
        .await,
    );
    assert!(waiting.contains("still has a match to play"), "{waiting}");

    // Played and finished with the life tools.
    structured(
        &call(
            &app,
            &key,
            "change_life",
            json!({ "game_id": game_id, "changes": [{ "player_id": bo_seat, "delta": -20 }] }),
        )
        .await,
    );
    let finished = structured(
        &call(
            &app,
            &key,
            "finish_life_game",
            json!({ "game_id": game_id, "winner_player_id": ann_seat }),
        )
        .await,
    );
    assert_eq!(finished["status"], "finished");

    let got = structured(&call(&app, &key, "get_league", json!({ "league_id": league_id })).await);
    assert_eq!(
        got["rounds"][0]["matches"][0]["state"], "finished",
        "{got:?}"
    );
    assert_eq!(got["rounds"][0]["matches"][0]["session_id"], game_id);
    let row = |id: i64| {
        got["standings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["league_player_id"] == id)
            .cloned()
            .unwrap()
    };
    let (first, second) = (row(ann), row(bo));
    assert_eq!(
        (
            &first["rank"],
            &first["wins"],
            &first["played"],
            &first["points"]
        ),
        (&json!(1), &json!(1), &json!(1), &json!(3))
    );
    assert_eq!(first["win_rate"], 1.0);
    assert_eq!(
        (&second["rank"], &second["losses"], &second["points"]),
        (&json!(2), &json!(1), &json!(0))
    );
    assert_eq!(got["deck_records_total"], 2);
    let atraxa = got["deck_records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["deck_id"] == deck_id)
        .expect("the deck's record");
    assert_eq!((&atraxa["wins"], &atraxa["played"]), (&json!(1), &json!(1)));

    // A finished tracked game attached as a table counts at once; an unknown name joins.
    let other = structured(
        &call(
            &app,
            &key,
            "start_life_game",
            json!({ "starting_life": 20, "players": [{ "name": "bo" }, { "name": "Cy" }] }),
        )
        .await,
    );
    let other_id = other["id"].as_i64().unwrap();
    let bo_other = other["players"][0]["id"].as_i64().unwrap();
    structured(
        &call(
            &app,
            &key,
            "finish_life_game",
            json!({ "game_id": other_id, "winner_player_id": bo_other }),
        )
        .await,
    );
    let attached = structured(
        &call(
            &app,
            &key,
            "add_league_match",
            json!({ "league_id": league_id, "game_id": other_id, "round": 2 }),
        )
        .await,
    );
    assert_eq!(
        attached["players"].as_array().unwrap().len(),
        3,
        "Cy joined"
    );
    let bo_row = attached["standings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["league_player_id"] == bo)
        .cloned()
        .unwrap();
    assert_eq!((&bo_row["wins"], &bo_row["played"]), (&json!(1), &json!(2)));

    // Finished, the league refuses roster and table writes until reopened.
    structured(
        &call(
            &app,
            &key,
            "update_league",
            json!({ "league_id": league_id, "status": "finished" }),
        )
        .await,
    );
    let frozen = tool_error(
        &call(
            &app,
            &key,
            "add_league_player",
            json!({ "league_id": league_id, "name": "Di" }),
        )
        .await,
    );
    assert!(frozen.contains("this league is finished"), "{frozen}");
    let reopened = structured(
        &call(
            &app,
            &key,
            "update_league",
            json!({ "league_id": league_id, "status": "active" }),
        )
        .await,
    );
    assert_eq!(reopened["status"], "active");

    // Deleting the league keeps its games.
    let games_before = LifeSession::find().count(&app.state.db).await.unwrap();
    let deleted = structured(
        &call(
            &app,
            &key,
            "delete_league",
            json!({ "league_id": league_id }),
        )
        .await,
    );
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["match_count"], 2);
    assert_eq!(
        LifeSession::find().count(&app.state.db).await.unwrap(),
        games_before
    );
    let gone = tool_error(&call(&app, &key, "get_league", json!({ "league_id": league_id })).await);
    assert!(gone.contains("league not found"), "{gone}");
}
