//! The leagues tool (`/api/tools/{game}/leagues/...`): authentication gating, ownership
//! isolation (a member and a match have no `user_id`, so every route proves the league is the
//! caller's — a foreign id is a 404 on every route, never a 403), read-only-key write gating,
//! the finished-league freeze, and the life-counter round trip the standings are built on:
//! starting a match opens a linked game, finishing it on the life counter moves the standings,
//! deleting it returns the match to pending, and a rematch never joins the league.
//!
//! Drives the real router, so the `no-store` headers and the extractor choices are exercised
//! exactly as in production.

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::harness::*;
use crate::entities::life_session_player;
use crate::entities::prelude::LifeSessionPlayer;

const PW: &str = "correct-horse-battery-staple";

/// Send a bodiless request with a bearer.
async fn bare(app: &TestApp, method: &str, uri: &str, token: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    (status, body)
}

async fn call(
    app: &TestApp,
    method: &str,
    uri: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let (status, _, out) = send(app, json_with_bearer(method, uri, token, body)).await;
    (status, out)
}

/// Create a league and return its detail.
async fn create_league(app: &TestApp, token: &str, body: Value) -> Value {
    let (status, out) = call(app, "POST", "/api/tools/mtg/leagues", token, body).await;
    assert_eq!(status, StatusCode::OK, "create league failed: {out:?}");
    out
}

fn league_id(detail: &Value) -> i64 {
    detail["league"]["id"].as_i64().expect("league id")
}

fn member_id(detail: &Value, name: &str) -> i64 {
    detail["players"]
        .as_array()
        .expect("players")
        .iter()
        .find(|p| p["name"] == name)
        .and_then(|p| p["id"].as_i64())
        .unwrap_or_else(|| panic!("no member {name}: {detail:?}"))
}

fn matches_of(detail: &Value) -> Vec<Value> {
    detail["rounds"]
        .as_array()
        .expect("rounds")
        .iter()
        .flat_map(|r| r["matches"].as_array().cloned().unwrap_or_default())
        .collect()
}

fn standing<'a>(detail: &'a Value, name: &str) -> &'a Value {
    detail["standings"]
        .as_array()
        .expect("standings")
        .iter()
        .find(|s| s["name"] == name)
        .unwrap_or_else(|| panic!("no standing for {name}: {detail:?}"))
}

/// A four-member pod league (pod size 2 so every match is a duel).
async fn duel_league(app: &TestApp, token: &str) -> Value {
    create_league(
        app,
        token,
        json!({ "name": "Tuesday", "pod_size": 2, "starting_life": 20,
                "players": ["Ann", "Bo", "Cy", "Di"] }),
    )
    .await
}

async fn get_league(app: &TestApp, token: &str, id: i64) -> Value {
    let (status, _, out) = send(
        app,
        get_with_bearer(&format!("/api/tools/mtg/leagues/{id}"), token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    out
}

/// Start a two-player life game directly on the life counter.
async fn life_game(app: &TestApp, token: &str, names: &[&str]) -> Value {
    let players: Vec<Value> = names.iter().map(|n| json!({ "name": n })).collect();
    let (status, out) = call(
        app,
        "POST",
        "/api/tools/mtg/life/sessions",
        token,
        json!({ "players": players }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    out
}

/// Finish a life game with `winner` (a seat name) winning.
async fn finish_life(app: &TestApp, token: &str, session: &Value, winner: &str) -> Value {
    let id = session["session"]["id"].as_i64().expect("session id");
    let seat = session["session"]["players"]
        .as_array()
        .expect("players")
        .iter()
        .find(|p| p["name"] == winner)
        .and_then(|p| p["id"].as_i64())
        .expect("winner seat");
    let (status, out) = call(
        app,
        "POST",
        &format!("/api/tools/mtg/life/sessions/{id}/finish"),
        token,
        json!({ "winner_player_id": seat }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    out
}

async fn create_key(app: &TestApp, access: &str, scope: &str) -> String {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            access,
            json!({ "name": "k", "scope": scope }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create key failed: {body:?}");
    body["key"].as_str().expect("plaintext key").to_string()
}

#[tokio::test]
async fn leagues_require_authentication_and_are_never_cached() {
    let app = test_app().await;
    for uri in ["/api/tools/mtg/leagues", "/api/tools/mtg/leagues/1"] {
        let (status, headers, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{uri}");
    }
    let (access, _) = register(&app, "cache@example.com", PW).await;
    let (status, headers, body) =
        send(&app, get_with_bearer("/api/tools/mtg/leagues", &access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(body["data"].as_array().map(Vec::len), Some(0));
}

#[tokio::test]
async fn a_league_is_created_with_defaults_and_a_case_insensitive_roster() {
    let app = test_app().await;
    let (access, _) = register(&app, "organiser@example.com", PW).await;

    let detail = create_league(
        &app,
        &access,
        json!({ "name": "Friday pod", "players": ["Ann", "Bo"] }),
    )
    .await;
    let league = &detail["league"];
    assert_eq!(league["pod_size"], 4);
    assert_eq!(league["starting_life"], 40);
    assert_eq!(
        (
            league["win_points"].clone(),
            league["draw_points"].clone(),
            league["loss_points"].clone()
        ),
        (json!(3), json!(1), json!(0))
    );
    assert_eq!(league["status"], "active");
    assert_eq!(league["player_count"], 2);
    assert_eq!(league["round_count"], 0);
    // No games yet: a null win rate, never 0.
    assert!(standing(&detail, "Ann")["win_rate"].is_null());
    assert_eq!(standing(&detail, "Ann")["rank"], 1);
    assert_eq!(
        standing(&detail, "Bo")["rank"],
        1,
        "level members share a rank"
    );

    let id = league_id(&detail);
    // A clash with an existing member is a 409, case-insensitively.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/players"),
        &access,
        json!({ "name": " ann " }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    // A repeat inside one create request is a malformed request.
    let (status, _) = call(
        &app,
        "POST",
        "/api/tools/mtg/leagues",
        &access,
        json!({ "name": "x", "players": ["Al", "AL"] }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    for body in [
        json!({ "name": "" }),
        json!({ "name": "x", "pod_size": 1 }),
        json!({ "name": "x", "pod_size": 13 }),
        json!({ "name": "x", "win_points": 101 }),
        json!({ "name": "x", "starting_life": 0 }),
    ] {
        let (status, out) = call(
            &app,
            "POST",
            "/api/tools/mtg/leagues",
            &access,
            body.clone(),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body} -> {out:?}"
        );
    }
    // The list carries the counts.
    let (_, _, list) = send(&app, get_with_bearer("/api/tools/mtg/leagues", &access)).await;
    assert_eq!(list["data"][0]["player_count"], 2);
    assert_eq!(list["data"][0]["match_count"], 0);
}

#[tokio::test]
async fn rounds_pair_active_members_and_wait_for_the_last_round_to_finish() {
    let app = test_app().await;
    let (access, _) = register(&app, "rounds@example.com", PW).await;
    let detail = create_league(
        &app,
        &access,
        json!({ "name": "Pod", "players": ["Ann", "Bo", "Cy", "Di", "Ed"] }),
    )
    .await;
    let id = league_id(&detail);

    // Five at pod size four is one pod of five, not a three and a two.
    let (status, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &access,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    let round_one = matches_of(&detail);
    assert_eq!(round_one.len(), 1);
    assert_eq!(round_one[0]["players"].as_array().map(Vec::len), Some(5));
    assert_eq!(round_one[0]["state"], "pending");
    assert!(round_one[0]["session_id"].is_null());
    assert!(round_one[0]["players"][0]["result"].is_null());

    // The round still has a pending match: the next one waits.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &access,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Delete it, then draw duels instead: two pairs and a bye.
    let match_id = round_one[0]["id"].as_i64().expect("match id");
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/tools/mtg/leagues/{id}/matches/{match_id}"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &access,
        json!({ "pod_size": 2, "method": "random" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    let pods = matches_of(&detail);
    assert_eq!(pods.len(), 3);
    let byes: Vec<&Value> = pods.iter().filter(|m| m["state"] == "bye").collect();
    assert_eq!(byes.len(), 1);
    // A bye scores a win's points without being a game played.
    let bye_name = byes[0]["players"][0]["name"]
        .as_str()
        .expect("bye name")
        .to_string();
    let row = standing(&detail, &bye_name);
    assert_eq!(
        (
            row["points"].clone(),
            row["byes"].clone(),
            row["played"].clone()
        ),
        (json!(3), json!(1), json!(0))
    );
    assert!(row["win_rate"].is_null());

    // An unknown method, and a league with fewer than two active members, are 422s.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &access,
        json!({ "method": "dutch" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let lonely = create_league(&app, &access, json!({ "name": "Solo", "players": ["Ann"] })).await;
    let lonely_id = league_id(&lonely);
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{lonely_id}/rounds"),
        &access,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_started_match_is_a_linked_life_game_and_its_result_moves_the_standings() {
    let app = test_app().await;
    let (access, _) = register(&app, "start@example.com", PW).await;
    let detail = create_league(
        &app,
        &access,
        json!({ "name": "Duels", "pod_size": 2, "starting_life": 20, "format": "standard",
                "players": ["Ann", "Bo"] }),
    )
    .await;
    let id = league_id(&detail);
    let (_, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &access,
        json!({}),
    )
    .await;
    let match_id = matches_of(&detail)[0]["id"].as_i64().expect("match id");

    let (status, started) = bare(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/{match_id}/start"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{started:?}");
    let session = &started["session"];
    assert_eq!(session["session"]["name"], "Duels — Round 1, Table 1");
    assert_eq!(session["session"]["starting_life"], 20);
    assert_eq!(session["session"]["format"], "standard");
    assert_eq!(session["league"]["match_id"], match_id);
    let seats = session["session"]["players"].as_array().expect("seats");
    assert_eq!(seats.len(), 2);
    assert!(seats.iter().all(|s| s["life"] == 20));
    let session_id = session["session"]["id"].as_i64().expect("session id");
    let started_match = &matches_of(&started["league"])[0];
    assert_eq!(started_match["state"], "active");
    assert_eq!(started_match["session_id"], session_id);
    assert_eq!(started_match["players"][0]["result"], "none");
    assert_eq!(started_match["players"][0]["life"], 20);

    // The life detail links back to the league.
    let (_, _, life) = send(
        &app,
        get_with_bearer(
            &format!("/api/tools/mtg/life/sessions/{session_id}"),
            &access,
        ),
    )
    .await;
    assert_eq!(life["league"]["league_id"], id);
    assert_eq!(life["league"]["round"], 1);
    assert_eq!(life["league"]["table_number"], 1);

    // Starting it again is a 409.
    let (status, _) = bare(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/{match_id}/start"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Finish it on the life counter: the standings pick the result up.
    finish_life(&app, &access, session, "Bo").await;
    let detail = get_league(&app, &access, id).await;
    assert_eq!(matches_of(&detail)[0]["state"], "finished");
    let bo = standing(&detail, "Bo");
    assert_eq!(
        (bo["rank"].clone(), bo["wins"].clone(), bo["points"].clone()),
        (json!(1), json!(1), json!(3))
    );
    assert_eq!(bo["win_rate"], 1.0);
    let ann = standing(&detail, "Ann");
    assert_eq!(
        (ann["losses"].clone(), ann["win_rate"].clone()),
        (json!(1), json!(0.0))
    );
    assert_eq!(detail["league"]["finished_match_count"], 1);
    // No decks were linked: both records are "unknown".
    assert_eq!(detail["decks"].as_array().map(Vec::len), Some(2));
    assert!(detail["decks"][0]["deck_id"].is_null());

    // A rematch of the league game is an ordinary game: it never joins the league.
    let (status, rematch) = call(
        &app,
        "POST",
        "/api/tools/mtg/life/sessions",
        &access,
        json!({ "from_session_id": session_id }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rematch:?}");
    let rematch_id = rematch["session"]["id"].as_i64().expect("rematch id");
    let linked = LifeSessionPlayer::find()
        .filter(life_session_player::Column::SessionId.eq(rematch_id as i32))
        .all(&app.state.db)
        .await
        .expect("seats");
    assert!(
        linked.iter().all(|s| s.league_player_id.is_none()),
        "{linked:?}"
    );
    finish_life(&app, &access, &rematch, "Bo").await;
    let (_, _, life) = send(
        &app,
        get_with_bearer(
            &format!("/api/tools/mtg/life/sessions/{rematch_id}"),
            &access,
        ),
    )
    .await;
    assert!(life["league"].is_null());
    let detail = get_league(&app, &access, id).await;
    assert_eq!(
        standing(&detail, "Bo")["wins"],
        1,
        "the rematch does not count"
    );

    // Deleting the league game returns the match to pending and takes its result away.
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/tools/mtg/life/sessions/{session_id}"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let detail = get_league(&app, &access, id).await;
    let m = &matches_of(&detail)[0];
    assert_eq!(m["state"], "pending");
    assert!(m["session_id"].is_null());
    assert_eq!(standing(&detail, "Bo")["played"], 0);
    assert!(standing(&detail, "Bo")["win_rate"].is_null());
    // ...and it can be started afresh.
    let (status, _) = bare(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/{match_id}/start"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_bye_cannot_be_started_and_a_manual_match_takes_only_members() {
    let app = test_app().await;
    let (access, _) = register(&app, "manual@example.com", PW).await;
    let detail = duel_league(&app, &access).await;
    let id = league_id(&detail);
    let ann = member_id(&detail, "Ann");
    let other = create_league(
        &app,
        &access,
        json!({ "name": "Other", "players": ["Zed"] }),
    )
    .await;
    let zed = member_id(&other, "Zed");

    for (body, why) in [
        (json!({ "player_ids": [] }), "no players"),
        (json!({ "player_ids": [ann, ann] }), "a repeat"),
        (
            json!({ "player_ids": [ann, zed] }),
            "another league's member",
        ),
        (json!({ "player_ids": [ann, 999_999] }), "an unknown id"),
        (json!({ "player_ids": [ann], "round": 0 }), "round 0"),
    ] {
        let (status, out) = call(
            &app,
            "POST",
            &format!("/api/tools/mtg/leagues/{id}/matches"),
            &access,
            body,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{why}: {out:?}");
    }

    let (status, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches"),
        &access,
        json!({ "player_ids": [ann] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    let bye = &matches_of(&detail)[0];
    assert_eq!(bye["state"], "bye");
    assert_eq!(bye["round"], 1);
    let bye_id = bye["id"].as_i64().expect("bye id");
    let (status, _) = bare(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/{bye_id}/start"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // A member who has been paired can't be removed — drop them instead.
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/tools/mtg/leagues/{id}/players/{ann}"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, detail) = call(
        &app,
        "PATCH",
        &format!("/api/tools/mtg/leagues/{id}/players/{ann}"),
        &access,
        json!({ "dropped": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(standing(&detail, "Ann")["dropped"], true);
    // A never-paired member can be removed.
    let di = member_id(&detail, "Di");
    let (status, detail) = bare(
        &app,
        "DELETE",
        &format!("/api/tools/mtg/leagues/{id}/players/{di}"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["players"].as_array().map(Vec::len), Some(3));

    // The next round skips the dropped member: Bo and Cy only.
    let (status, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &access,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    let round_two: Vec<Value> = matches_of(&detail)
        .into_iter()
        .filter(|m| m["round"] == 2)
        .collect();
    assert_eq!(round_two.len(), 1);
    let names: Vec<&str> = round_two[0]["players"]
        .as_array()
        .expect("players")
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert!(!names.contains(&"Ann"), "{names:?}");
}

#[tokio::test]
async fn attaching_a_game_maps_seats_by_name_and_counts_a_finished_result_at_once() {
    let app = test_app().await;
    let (access, _) = register(&app, "attach@example.com", PW).await;
    let (intruder, _) = register(&app, "attach-intruder@example.com", PW).await;
    let detail = duel_league(&app, &access).await;
    let id = league_id(&detail);

    // A finished game where "ann" (any case) is a member and "Fay" is not.
    let game = life_game(&app, &access, &["ANN ", "Fay"]).await;
    finish_life(&app, &access, &game, "Fay").await;
    let session_id = game["session"]["id"].as_i64().expect("session id");

    // Another user's game is a 404, as is an unknown one.
    let foreign = life_game(&app, &intruder, &["Ann", "Bo"]).await;
    let foreign_id = foreign["session"]["id"].as_i64().expect("foreign id");
    for sid in [foreign_id, 999_999] {
        let (status, _) = call(
            &app,
            "POST",
            &format!("/api/tools/mtg/leagues/{id}/matches/attach"),
            &access,
            json!({ "session_id": sid }),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "session {sid}");
    }

    let (status, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/attach"),
        &access,
        json!({ "session_id": session_id }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    // Fay joined the roster; Ann matched her existing member.
    assert_eq!(detail["players"].as_array().map(Vec::len), Some(5));
    let m = &matches_of(&detail)[0];
    assert_eq!(m["state"], "finished");
    assert_eq!(m["session_id"], session_id);
    assert_eq!(standing(&detail, "Fay")["wins"], 1);
    assert_eq!(standing(&detail, "Ann")["losses"], 1);
    // The finished game itself is untouched (still finished, same results).
    let (_, _, life) = send(
        &app,
        get_with_bearer(
            &format!("/api/tools/mtg/life/sessions/{session_id}"),
            &access,
        ),
    )
    .await;
    assert_eq!(life["session"]["status"], "finished");
    assert_eq!(life["league"]["league_id"], id);

    // A game is in at most one match — of any league.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/attach"),
        &access,
        json!({ "session_id": session_id }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let second = duel_league(&app, &access).await;
    let second_id = league_id(&second);
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{second_id}/matches/attach"),
        &access,
        json!({ "session_id": session_id }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Two seats answering to one member is refused, as is a one-seat game.
    let twins = life_game(&app, &access, &["Bo", "bo"]).await;
    let twins_id = twins["session"]["id"].as_i64().expect("id");
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/attach"),
        &access,
        json!({ "session_id": twins_id }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let solo = life_game(&app, &access, &["Bo"]).await;
    let solo_id = solo["session"]["id"].as_i64().expect("id");
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/attach"),
        &access,
        json!({ "session_id": solo_id }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Deleting the match keeps the game and clears its seats' links.
    let match_id = m["id"].as_i64().expect("match id");
    let (status, detail) = bare(
        &app,
        "DELETE",
        &format!("/api/tools/mtg/leagues/{id}/matches/{match_id}"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(standing(&detail, "Fay")["played"], 0);
    let (status, _, _) = send(
        &app,
        get_with_bearer(
            &format!("/api/tools/mtg/life/sessions/{session_id}"),
            &access,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let seats = LifeSessionPlayer::find()
        .filter(life_session_player::Column::SessionId.eq(session_id as i32))
        .all(&app.state.db)
        .await
        .expect("seats");
    assert!(seats.iter().all(|s| s.league_player_id.is_none()));
}

#[tokio::test]
async fn deleting_a_league_keeps_its_games_and_clears_their_links() {
    let app = test_app().await;
    let (access, _) = register(&app, "delete@example.com", PW).await;
    let detail = duel_league(&app, &access).await;
    let id = league_id(&detail);
    let (_, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &access,
        json!({}),
    )
    .await;
    let match_id = matches_of(&detail)[0]["id"].as_i64().expect("match id");
    let (_, started) = bare(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/{match_id}/start"),
        &access,
    )
    .await;
    let session_id = started["session"]["session"]["id"]
        .as_i64()
        .expect("session id");

    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/tools/mtg/leagues/{id}"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/tools/mtg/leagues/{id}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, life) = send(
        &app,
        get_with_bearer(
            &format!("/api/tools/mtg/life/sessions/{session_id}"),
            &access,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the game survives its league");
    assert!(life["league"].is_null());
    let seats = LifeSessionPlayer::find()
        .filter(life_session_player::Column::SessionId.eq(session_id as i32))
        .all(&app.state.db)
        .await
        .expect("seats");
    assert!(seats.iter().all(|s| s.league_player_id.is_none()));
}

#[tokio::test]
async fn a_finished_league_refuses_writes_until_reopened() {
    let app = test_app().await;
    let (access, _) = register(&app, "frozen@example.com", PW).await;
    let detail = duel_league(&app, &access).await;
    let id = league_id(&detail);
    let ann = member_id(&detail, "Ann");
    let (_, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &access,
        json!({}),
    )
    .await;
    let match_id = matches_of(&detail)[0]["id"].as_i64().expect("match id");
    let game = life_game(&app, &access, &["Ann", "Bo"]).await;
    let session_id = game["session"]["id"].as_i64().expect("id");

    let (status, detail) = call(
        &app,
        "PATCH",
        &format!("/api/tools/mtg/leagues/{id}"),
        &access,
        json!({ "status": "finished" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["league"]["status"], "finished");

    let base = format!("/api/tools/mtg/leagues/{id}");
    for (method, uri, body) in [
        ("POST", format!("{base}/players"), json!({ "name": "New" })),
        (
            "PATCH",
            format!("{base}/players/{ann}"),
            json!({ "dropped": true }),
        ),
        ("DELETE", format!("{base}/players/{ann}"), json!(null)),
        ("POST", format!("{base}/rounds"), json!({})),
        (
            "POST",
            format!("{base}/matches"),
            json!({ "player_ids": [ann] }),
        ),
        (
            "POST",
            format!("{base}/matches/attach"),
            json!({ "session_id": session_id }),
        ),
        ("DELETE", format!("{base}/matches/{match_id}"), json!(null)),
        (
            "POST",
            format!("{base}/matches/{match_id}/start"),
            json!(null),
        ),
    ] {
        let (status, out) = if body.is_null() {
            bare(&app, method, &uri, &access).await
        } else {
            call(&app, method, &uri, &access, body).await
        };
        assert_eq!(status, StatusCode::CONFLICT, "{method} {uri}: {out:?}");
    }
    // Reads still work, and reopening lifts the freeze.
    get_league(&app, &access, id).await;
    let (status, _) = call(&app, "PATCH", &base, &access, json!({ "status": "active" })).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &app,
        "POST",
        &format!("{base}/players"),
        &access,
        json!({ "name": "New" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, "PATCH", &base, &access, json!({ "status": "paused" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn another_users_league_match_and_member_are_404_on_every_route() {
    let app = test_app().await;
    let (owner, _) = register(&app, "owner@example.com", PW).await;
    let (intruder, _) = register(&app, "intruder@example.com", PW).await;
    let detail = duel_league(&app, &owner).await;
    let id = league_id(&detail);
    let ann = member_id(&detail, "Ann");
    let (_, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &owner,
        json!({}),
    )
    .await;
    let match_id = matches_of(&detail)[0]["id"].as_i64().expect("match id");
    let own_game = life_game(&app, &intruder, &["Ann", "Bo"]).await;
    let own_session = own_game["session"]["id"].as_i64().expect("id");

    let base = format!("/api/tools/mtg/leagues/{id}");
    let (status, _, _) = send(&app, get_with_bearer(&base, &intruder)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for (method, uri, body) in [
        ("PATCH", base.clone(), json!({ "name": "Pwned" })),
        ("DELETE", base.clone(), json!(null)),
        ("POST", format!("{base}/players"), json!({ "name": "Mole" })),
        (
            "PATCH",
            format!("{base}/players/{ann}"),
            json!({ "name": "Pwned" }),
        ),
        ("DELETE", format!("{base}/players/{ann}"), json!(null)),
        ("POST", format!("{base}/rounds"), json!({})),
        (
            "POST",
            format!("{base}/matches"),
            json!({ "player_ids": [ann] }),
        ),
        (
            "POST",
            format!("{base}/matches/attach"),
            json!({ "session_id": own_session }),
        ),
        ("DELETE", format!("{base}/matches/{match_id}"), json!(null)),
        (
            "POST",
            format!("{base}/matches/{match_id}/start"),
            json!(null),
        ),
    ] {
        let (status, out) = if body.is_null() {
            bare(&app, method, &uri, &intruder).await
        } else {
            call(&app, method, &uri, &intruder, body).await
        };
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}: {out:?}");
    }

    // A member or match of one of the owner's *other* leagues is a 404 under this one too.
    let other = duel_league(&app, &owner).await;
    let other_id = league_id(&other);
    let (_, other) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{other_id}/rounds"),
        &owner,
        json!({}),
    )
    .await;
    let other_match = matches_of(&other)[0]["id"].as_i64().expect("match id");
    let other_member = member_id(&other, "Ann");
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("{base}/players/{other_member}"),
        &owner,
        json!({ "dropped": true }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = bare(
        &app,
        "POST",
        &format!("{base}/matches/{other_match}/start"),
        &owner,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("{base}/matches/{other_match}"),
        &owner,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // An unknown game slug is a 404 too.
    let (status, _, _) = send(&app, get_with_bearer("/api/tools/nope/leagues", &owner)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The owner's league is untouched.
    let detail = get_league(&app, &owner, id).await;
    assert_eq!(detail["league"]["name"], "Tuesday");
    assert_eq!(detail["players"].as_array().map(Vec::len), Some(4));
}

#[tokio::test]
async fn a_read_only_api_key_can_read_a_league_but_not_change_it() {
    let app = test_app().await;
    let (access, _) = register(&app, "keyed-league@example.com", PW).await;
    let detail = duel_league(&app, &access).await;
    let id = league_id(&detail);
    let ann = member_id(&detail, "Ann");
    let read_only = create_key(&app, &access, "read").await;
    let read_write = create_key(&app, &access, "read_write").await;

    for uri in [
        "/api/tools/mtg/leagues".to_string(),
        format!("/api/tools/mtg/leagues/{id}"),
    ] {
        let (status, _, _) = send(&app, get_with_bearer(&uri, &read_only)).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
    }
    let base = format!("/api/tools/mtg/leagues/{id}");
    for (method, uri, body) in [
        (
            "POST",
            "/api/tools/mtg/leagues".to_string(),
            json!({ "name": "x" }),
        ),
        ("PATCH", base.clone(), json!({ "name": "x" })),
        ("DELETE", base.clone(), json!(null)),
        ("POST", format!("{base}/players"), json!({ "name": "x" })),
        (
            "PATCH",
            format!("{base}/players/{ann}"),
            json!({ "dropped": true }),
        ),
        ("DELETE", format!("{base}/players/{ann}"), json!(null)),
        ("POST", format!("{base}/rounds"), json!({})),
        (
            "POST",
            format!("{base}/matches"),
            json!({ "player_ids": [ann] }),
        ),
        (
            "POST",
            format!("{base}/matches/attach"),
            json!({ "session_id": 1 }),
        ),
        ("DELETE", format!("{base}/matches/1"), json!(null)),
        ("POST", format!("{base}/matches/1/start"), json!(null)),
    ] {
        let (status, out) = if body.is_null() {
            bare(&app, method, &uri, &read_only).await
        } else {
            call(&app, method, &uri, &read_only, body).await
        };
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}: {out:?}");
    }
    let (status, _) = call(
        &app,
        "POST",
        &format!("{base}/players"),
        &read_write,
        json!({ "name": "Keyed" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_member_default_deck_seats_them_and_a_deleted_deck_reads_as_unknown() {
    let app = test_app().await;
    let (access, _) = register(&app, "decks-league@example.com", PW).await;
    let (status, _, deck) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &access,
            json!({ "name": "Goblins" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let deck_id = deck["id"].as_i64().expect("deck id");

    let detail = create_league(
        &app,
        &access,
        json!({ "name": "Decks", "pod_size": 2, "players": ["Ann", "Bo"] }),
    )
    .await;
    let id = league_id(&detail);
    let ann = member_id(&detail, "Ann");
    // Both a deck and a commander is a 422; a foreign/unknown deck is a 404.
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/api/tools/mtg/leagues/{id}/players/{ann}"),
        &access,
        json!({ "deck_id": deck_id, "commander_card_id": "x" }),
    )
    .await;
    assert!(
        status == StatusCode::UNPROCESSABLE_ENTITY || status == StatusCode::NOT_FOUND,
        "{status}"
    );
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/api/tools/mtg/leagues/{id}/players/{ann}"),
        &access,
        json!({ "deck_id": 999_999 }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, detail) = call(
        &app,
        "PATCH",
        &format!("/api/tools/mtg/leagues/{id}/players/{ann}"),
        &access,
        json!({ "deck_id": deck_id }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    assert_eq!(detail["players"][0]["deck_name"], "Goblins");

    let (_, detail) = call(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/rounds"),
        &access,
        json!({}),
    )
    .await;
    let match_id = matches_of(&detail)[0]["id"].as_i64().expect("match id");
    let (_, started) = bare(
        &app,
        "POST",
        &format!("/api/tools/mtg/leagues/{id}/matches/{match_id}/start"),
        &access,
    )
    .await;
    let seats = started["session"]["session"]["players"]
        .as_array()
        .expect("seats")
        .clone();
    let ann_seat = seats.iter().find(|s| s["name"] == "Ann").expect("ann seat");
    assert_eq!(ann_seat["deck_id"], deck_id);
    finish_life(&app, &access, &started["session"], "Ann").await;

    let detail = get_league(&app, &access, id).await;
    let record = detail["decks"]
        .as_array()
        .expect("decks")
        .iter()
        .find(|d| d["player_name"] == "Ann")
        .expect("ann record")
        .clone();
    assert_eq!(record["deck_name"], "Goblins");
    assert_eq!(record["wins"], 1);

    // Delete the deck: the record falls into "unknown", the default reads as absent.
    let (status, _) = bare(
        &app,
        "DELETE",
        &format!("/api/decks/mtg/{deck_id}"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let detail = get_league(&app, &access, id).await;
    let record = detail["decks"]
        .as_array()
        .expect("decks")
        .iter()
        .find(|d| d["player_name"] == "Ann")
        .expect("ann record")
        .clone();
    assert!(record["deck_id"].is_null());
    assert!(record["deck_name"].is_null());
    assert_eq!(record["wins"], 1);
    assert!(detail["players"][0]["deck_id"].is_null());
    // Unlinking with null is accepted.
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/api/tools/mtg/leagues/{id}/players/{ann}"),
        &access,
        json!({ "deck_id": null }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

/// Every write's echo carries the league header as stored — its `updated_at` is the value the
/// write itself bumped, the same a following read answers, never the one loaded before it.
#[tokio::test]
async fn every_write_echo_carries_the_stored_updated_at() {
    let app = test_app().await;
    let (access, _) = register(&app, "echo@example.com", PW).await;
    let detail = duel_league(&app, &access).await;
    let id = league_id(&detail);
    let base = format!("/api/tools/mtg/leagues/{id}");

    async fn same_as_get(app: &TestApp, token: &str, id: i64, echo: &Value, what: &str) {
        let read = get_league(app, token, id).await;
        assert_eq!(
            echo["league"]["updated_at"], read["league"]["updated_at"],
            "{what}: echo {echo:?} vs read {read:?}"
        );
    }

    let mut last = detail["league"]["updated_at"].clone();
    let mut check = async |echo: Value, what: &str| {
        same_as_get(&app, &access, id, &echo, what).await;
        assert_ne!(echo["league"]["updated_at"], last, "{what} bumped nothing");
        last = echo["league"]["updated_at"].clone();
        echo
    };

    let (status, echo) = call(
        &app,
        "POST",
        &format!("{base}/players"),
        &access,
        json!({ "name": "Eve" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{echo:?}");
    let echo = check(echo, "add player").await;
    let eve = member_id(&echo, "Eve");

    let (status, echo) = call(
        &app,
        "PATCH",
        &format!("{base}/players/{eve}"),
        &access,
        json!({ "name": "Evie" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{echo:?}");
    check(echo, "update player").await;

    let (status, echo) = bare(&app, "DELETE", &format!("{base}/players/{eve}"), &access).await;
    assert_eq!(status, StatusCode::OK, "{echo:?}");
    check(echo, "remove player").await;

    let (status, echo) = call(&app, "PATCH", &base, &access, json!({ "name": "Wed" })).await;
    assert_eq!(status, StatusCode::OK, "{echo:?}");
    check(echo, "update league").await;

    let (status, echo) = call(&app, "POST", &format!("{base}/rounds"), &access, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{echo:?}");
    check(echo, "draw round").await;

    let ann = member_id(&detail, "Ann");
    let bo = member_id(&detail, "Bo");
    let (status, echo) = call(
        &app,
        "POST",
        &format!("{base}/matches"),
        &access,
        json!({ "player_ids": [ann, bo] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{echo:?}");
    let echo = check(echo, "manual match").await;
    let manual = matches_of(&echo)
        .into_iter()
        .map(|m| m["id"].as_i64().expect("match id"))
        .max()
        .expect("a match");

    let (status, echo) = bare(&app, "DELETE", &format!("{base}/matches/{manual}"), &access).await;
    assert_eq!(status, StatusCode::OK, "{echo:?}");
    check(echo, "delete match").await;

    let game = life_game(&app, &access, &["Ann", "Bo"]).await;
    let session_id = game["session"]["id"].as_i64().expect("session id");
    let (status, echo) = call(
        &app,
        "POST",
        &format!("{base}/matches/attach"),
        &access,
        json!({ "session_id": session_id, "round": 2 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{echo:?}");
    check(echo, "attach").await;

    let pending = matches_of(&get_league(&app, &access, id).await)
        .into_iter()
        .find(|m| m["state"] == "pending")
        .and_then(|m| m["id"].as_i64())
        .expect("a pending match");
    let (status, started) = bare(
        &app,
        "POST",
        &format!("{base}/matches/{pending}/start"),
        &access,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{started:?}");
    check(started["league"].clone(), "start match").await;
}

/// Concurrent draws of the next round serialise on the league's lock: exactly one draws round
/// 1 and every other sees it unfinished (409) — never a duplicate round with every member
/// paired twice. Runs over a file-backed SQLite pool of several connections
/// ([`concurrent_sqlite_db`]), so the requests' transactions really overlap.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_round_draws_draw_exactly_one_round() {
    const N: usize = 6;
    let (db, path) = concurrent_sqlite_db("league-rounds").await;
    let app = test_app_over(test_state_over(db.clone()));
    let token = verified_account_token(&app, "league-race@example.com").await;
    let detail = duel_league(&app, &token).await;
    let id = league_id(&detail);

    let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(N));
    let tasks: Vec<_> = (0..N)
        .map(|_| {
            let router = app.router.clone();
            let token = token.clone();
            let barrier = barrier.clone();
            let uri = format!("/api/tools/mtg/leagues/{id}/rounds");
            tokio::spawn(async move {
                barrier.wait().await;
                let (status, _, body) =
                    send(&router, json_with_bearer("POST", &uri, &token, json!({}))).await;
                (status, body)
            })
        })
        .collect();
    let mut ok = 0;
    for task in tasks {
        let (status, body) = task.await.expect("draw task");
        match status {
            StatusCode::OK => ok += 1,
            StatusCode::CONFLICT => {}
            other => panic!("unexpected {other}: {body:?}"),
        }
    }
    assert_eq!(ok, 1, "exactly one draw wins");

    let after = get_league(&app, &token, id).await;
    let matches = matches_of(&after);
    assert_eq!(matches.len(), 2, "one round of two duels: {after:?}");
    assert!(matches.iter().all(|m| m["round"] == 1), "{after:?}");
    db.close().await.expect("close");
    remove_sqlite_files(&path);
}
