//! The life-counter device's game routes (`/api/life-devices/device/games…`): ownership (a
//! foreign, other-game or deleted session is a 404), list / start, the life write through the
//! adjust core (`change_id` idempotency, `change_id_reused`, `game_finished`), the content
//! version, and the long poll (woken by every life core, ended by unpair / reset). The
//! credential boundaries are `super::life_devices`.

use std::time::{Duration, Instant};

use sea_orm::{ActiveModelTrait, EntityTrait, PaginatorTrait, Set};

use super::harness::*;
use super::life_devices::{PW, device_app, paired_device, reset_password};
use crate::entities::{life_session, prelude::LifeDeviceChange, prelude::LifeEvent};

const GAMES: &str = "/api/life-devices/device/games";

async fn start(app: &TestApp, token: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, out) = send(app, json_with_bearer("POST", GAMES, token, body)).await;
    (status, out)
}

async fn read(app: &TestApp, token: &str, game_id: i64, query: &str) -> (StatusCode, Value) {
    let (status, _, out) = send(
        app,
        get_with_bearer(&format!("{GAMES}/{game_id}{query}"), token),
    )
    .await;
    (status, out)
}

async fn change(
    app: &TestApp,
    token: &str,
    game_id: i64,
    player_id: i64,
    delta: i64,
    change_id: &str,
) -> (StatusCode, Value) {
    let (status, _, out) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("{GAMES}/{game_id}/players/{player_id}/life"),
            token,
            json!({ "delta": delta, "change_id": change_id }),
        ),
    )
    .await;
    (status, out)
}

/// A REST call on the app's own life routes, as the signed-in owner.
async fn rest(app: &TestApp, session: &str, method: &str, path: &str, body: Value) -> Value {
    let (status, _, out) = send(
        app,
        json_with_bearer(
            method,
            &format!("/api/tools/mtg/life/sessions{path}"),
            session,
            body,
        ),
    )
    .await;
    assert!(status.is_success(), "{method} {path}: {status} {out:?}");
    out
}

/// A device on a fresh account with a 2-seat game it started: `(session, token, game)`.
async fn setup(app: &TestApp, email: &str, ip: &str) -> (String, String, Value) {
    let (session, _) = register(app, email, PW).await;
    let (_, token) = paired_device(app, &session, ip).await;
    let (status, created) = start(
        app,
        &token,
        json!({ "player_count": 2, "starting_life": 40, "format": "Commander" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:?}");
    (session, token, created["game"].clone())
}

fn id(v: &Value) -> i64 {
    v["id"].as_i64().expect("id")
}

#[tokio::test]
async fn games_are_listed_started_and_rematched_on_the_owners_account_only() {
    let app = device_app().await;
    let (session, token, game) = setup(&app, "ldg-list@example.com", "198.51.102.1").await;

    // The shape: the contract's fields, every seat, defaults filled.
    assert_eq!(game["status"], "active");
    assert_eq!(game["starting_life"], 40);
    assert_eq!(game["format"], "Commander");
    assert_eq!(game["finished_at"], json!(null));
    assert_eq!(game["version"].as_str().unwrap().len(), 16);
    let players = game["players"].as_array().unwrap();
    assert_eq!(players.len(), 2);
    assert_eq!(players[0]["name"], "Player 1");
    assert_eq!(players[1]["position"], 1);
    assert_eq!(players[0]["life"], 40);
    assert_eq!(players[0]["result"], "none");

    // Bounds and the exactly-one rule.
    for body in [
        json!({ "player_count": 0 }),
        json!({ "player_count": 13 }),
        json!({}),
        json!({ "player_count": 2, "from_game_id": id(&game) }),
        json!({ "player_count": 2, "starting_life": 0 }),
        json!({ "player_count": 2, "format": "x".repeat(51) }),
    ] {
        let (status, _) = start(&app, &token, body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    // A rematch copies the seats (names included) and resets life.
    rest(
        &app,
        &session,
        "PUT",
        &format!("/{}/players/{}", id(&game), id(&players[0])),
        json!({ "name": "Alice", "rotation": 0 }),
    )
    .await;
    let (status, rematch) = start(&app, &token, json!({ "from_game_id": id(&game) })).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(rematch["game"]["players"][0]["name"], "Alice");
    assert_eq!(rematch["game"]["starting_life"], 40);

    // Newest first, active only, limit clamped.
    rest(
        &app,
        &session,
        "POST",
        &format!("/{}/finish", id(&game)),
        json!({}),
    )
    .await;
    let (status, _, listed) = send(&app, get_with_bearer(GAMES, &token)).await;
    assert_eq!(status, StatusCode::OK);
    let listed = listed["games"].as_array().unwrap().clone();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["id"], rematch["game"]["id"]);
    // The list and the single read agree, version included.
    let (_, single) = read(&app, &token, id(&rematch["game"]), "").await;
    assert_eq!(single["game"], listed[0]);
    for limit in ["0", "1000"] {
        let (status, _, _) = send(
            &app,
            get_with_bearer(&format!("{GAMES}?limit={limit}"), &token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{limit}");
    }

    // Another account's game: a rematch of it is a 404, as is every route on it.
    let (other, _) = register(&app, "ldg-other@example.com", PW).await;
    let foreign = rest(&app, &other, "POST", "", json!({ "players": [{}, {}] })).await;
    let foreign_id = foreign["session"]["id"].as_i64().unwrap();
    let foreign_seat = foreign["session"]["players"][0]["id"].as_i64().unwrap();
    let (status, _) = start(&app, &token, json!({ "from_game_id": foreign_id })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = read(&app, &token, foreign_id, "?wait=1").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = change(&app, &token, foreign_id, foreign_seat, -1, "foreign-01").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A session of the owner's under another game slug is not a device game.
    let now = chrono::Utc::now();
    let user_id = crate::entities::prelude::User::find()
        .all(&app.state.db)
        .await
        .unwrap()
        .into_iter()
        .find(|u| u.email == "ldg-list@example.com")
        .unwrap()
        .id;
    let other_game = life_session::ActiveModel {
        user_id: Set(user_id),
        game: Set("pokemon".into()),
        starting_life: Set(20),
        layout: Set("rows".into()),
        counters: Set(String::new()),
        status: Set("active".into()),
        started_at: Set(now),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&app.state.db)
    .await
    .unwrap();
    let (status, _) = read(&app, &token, i64::from(other_game.id), "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_life_change_is_the_apps_own_row_and_idempotent_per_change_id() {
    let app = device_app().await;
    let (session, token, game) = setup(&app, "ldg-write@example.com", "198.51.102.2").await;
    let game_id = id(&game);
    let seat = id(&game["players"][0]);
    let other_seat = id(&game["players"][1]);

    // Field bounds first.
    for (delta, change_id) in [
        (0, "abcdefgh-0"),
        (1001, "abcdefgh-1"),
        (-1001, "abcdefgh-2"),
        (-1, "short"),
        (-1, "has space!"),
    ] {
        let (status, body) = change(&app, &token, game_id, seat, delta, change_id).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{delta} {change_id}"
        );
        assert!(body.get("code").is_none());
    }
    // A malformed body is the JsonBody refusal.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("{GAMES}/{game_id}/players/{seat}/life"),
            &token,
            json!({ "delta": -1 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, applied) = change(&app, &token, game_id, seat, -3, "9f2c41d07a3be815-42").await;
    assert_eq!(status, StatusCode::OK, "{applied:?}");
    assert_eq!(applied["duplicate"], false);
    assert_eq!(applied["game"]["players"][0]["life"], 37);
    assert_ne!(applied["game"]["version"], game["version"]);
    let event_id = applied["event_id"].as_i64().unwrap();

    // The app sees the same history row a tap writes.
    let detail = rest(&app, &session, "GET", &format!("/{game_id}"), json!(null)).await;
    let events = detail["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["id"], json!(event_id));
    assert_eq!(events[0]["kind"], "adjust");
    assert_eq!(events[0]["counter"], "life");
    assert_eq!(events[0]["delta"], -3);

    // A retry: nothing applied again, the original row named.
    let (status, again) = change(&app, &token, game_id, seat, -3, "9f2c41d07a3be815-42").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["duplicate"], true);
    assert_eq!(again["event_id"], json!(event_id));
    assert_eq!(again["game"]["players"][0]["life"], 37);
    assert_eq!(LifeEvent::find().count(&app.state.db).await.unwrap(), 1);

    // The same id on another seat is a firmware bug: 422 with its code, nothing applied.
    let (status, reused) =
        change(&app, &token, game_id, other_seat, -1, "9f2c41d07a3be815-42").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reused["code"], "change_id_reused");
    assert_eq!(LifeEvent::find().count(&app.state.db).await.unwrap(), 1);

    // A delta composes with a change made in the app meanwhile.
    rest(
        &app,
        &session,
        "POST",
        &format!("/{game_id}/players/{seat}/life"),
        json!({ "delta": -2 }),
    )
    .await;
    let (_, composed) = change(&app, &token, game_id, seat, 5, "compose-0001").await;
    assert_eq!(composed["game"]["players"][0]["life"], 40);

    // A removed seat is a 404, nothing applied.
    let removed = rest(
        &app,
        &session,
        "POST",
        &format!("/{game_id}/players"),
        json!({}),
    )
    .await;
    let third = removed["session"]["players"][2]["id"].as_i64().unwrap();
    rest(
        &app,
        &session,
        "DELETE",
        &format!("/{game_id}/players/{third}"),
        json!(null),
    )
    .await;
    let (status, _) = change(&app, &token, game_id, third, -1, "removed-0001").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Finished first (in the app): a 409 with its code, even for a retry of an applied one.
    rest(
        &app,
        &session,
        "POST",
        &format!("/{game_id}/finish"),
        json!({}),
    )
    .await;
    for change_id in ["after-finish-1", "9f2c41d07a3be815-42"] {
        let (status, body) = change(&app, &token, game_id, seat, -1, change_id).await;
        assert_eq!(status, StatusCode::CONFLICT, "{change_id}");
        assert_eq!(body["code"], "game_finished");
    }
    // The REST 409 is untouched: no code.
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/tools/mtg/life/sessions/{game_id}/players/{seat}/life"),
            &session,
            json!({ "delta": -1 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body.get("code").is_none());

    // Deleted: 404.
    let (_, token_game) = start(&app, &token, json!({ "player_count": 1 })).await;
    let doomed = id(&token_game["game"]);
    rest(&app, &session, "DELETE", &format!("/{doomed}"), json!(null)).await;
    let (status, _) = change(
        &app,
        &token,
        doomed,
        id(&token_game["game"]["players"][0]),
        -1,
        "deleted-0001",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(LifeDeviceChange::find().count(&app.state.db).await.unwrap() >= 2);
}

#[tokio::test]
async fn the_version_moves_with_what_the_device_shows_only() {
    let app = device_app().await;
    let (session, token, game) = setup(&app, "ldg-version@example.com", "198.51.102.3").await;
    let game_id = id(&game);
    let (a, b) = (id(&game["players"][0]), id(&game["players"][1]));
    let version = |v: &Value| v["game"]["version"].as_str().unwrap().to_string();
    let (_, now) = read(&app, &token, game_id, "").await;
    let mut current = version(&now);

    // Commander damage (the format turned the matrix on) is invisible to the device.
    rest(
        &app,
        &session,
        "POST",
        &format!("/{game_id}/players/{a}/life"),
        json!({ "delta": 3, "counter": "commander_damage", "source_player_id": b }),
    )
    .await;
    let (_, same) = read(&app, &token, game_id, &format!("?since={current}")).await;
    assert_eq!(same, json!({ "changed": false, "game": null }));

    let edits: Vec<(&str, String, Value)> = vec![
        (
            "POST",
            format!("/{game_id}/players/{a}/life"),
            json!({ "delta": -1 }),
        ),
        (
            "PUT",
            format!("/{game_id}/players/{a}"),
            json!({ "name": "Renamed", "rotation": 0 }),
        ),
        (
            "PUT",
            format!("/{game_id}/players/reorder"),
            json!({ "player_ids": [b, a] }),
        ),
        (
            "PUT",
            format!("/{game_id}"),
            json!({ "name": "Friday pod" }),
        ),
        (
            "POST",
            format!("/{game_id}/finish"),
            json!({ "winner_player_id": a }),
        ),
    ];
    for (method, path, body) in edits {
        rest(&app, &session, method, &path, body).await;
        let (status, moved) = read(&app, &token, game_id, &format!("?since={current}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(moved["changed"], true, "{method} {path}");
        assert_ne!(version(&moved), current, "{method} {path}");
        current = version(&moved);
    }
    let (_, finished) = read(&app, &token, game_id, "").await;
    assert_eq!(finished["game"]["status"], "finished");
    assert_eq!(finished["game"]["players"][0]["id"], json!(b));
    assert_eq!(finished["game"]["players"][1]["result"], "win");
}

/// Spawn `GET {game}?since=<current>&wait=<wait>`; returns the join handle.
fn spawn_poll(
    app: &TestApp,
    token: &str,
    game_id: i64,
    since: &str,
    wait: u64,
) -> tokio::task::JoinHandle<(StatusCode, HeaderMap, Value)> {
    let router = app.router.clone();
    let uri = format!("{GAMES}/{game_id}?since={since}&wait={wait}");
    let token = token.to_string();
    tokio::spawn(async move { send(&router, get_with_bearer(&uri, &token)).await })
}

async fn finish_within(
    poll: tokio::task::JoinHandle<(StatusCode, HeaderMap, Value)>,
    started: Instant,
) -> (StatusCode, Value) {
    let (status, _, body) = tokio::time::timeout(Duration::from_secs(5), poll)
        .await
        .expect("woken well before the wait")
        .expect("poll task");
    // Before the poll's first 5 s re-check: a wake ended it.
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    (status, body)
}

#[tokio::test]
async fn the_long_poll_is_woken_by_every_life_core_and_answers_at_once_when_stale() {
    let app = device_app().await;
    let (session, token, game) = setup(&app, "ldg-poll@example.com", "198.51.102.4").await;
    let game_id = id(&game);
    let (a, b) = (id(&game["players"][0]), id(&game["players"][1]));

    // wait=0 on a current version: unchanged at once. A stale or absent `since`: the game.
    let current = game["version"].as_str().unwrap().to_string();
    let (_, same) = read(&app, &token, game_id, &format!("?since={current}&wait=0")).await;
    assert_eq!(same, json!({ "changed": false, "game": null }));
    let (_, stale) = read(&app, &token, game_id, "?since=0000000000000000&wait=25").await;
    assert_eq!(stale["changed"], true);
    assert_eq!(stale["game"]["version"], json!(current));

    let mut current = current;
    // Each REST core in turn ends a 10 s wait at once.
    let edits: Vec<(&str, String, Value)> = vec![
        (
            "POST",
            format!("/{game_id}/players/{a}/life"),
            json!({ "delta": -4 }),
        ),
        (
            "POST",
            format!("/{game_id}/players"),
            json!({ "name": "Carol" }),
        ),
        (
            "PUT",
            format!("/{game_id}/players/{b}"),
            json!({ "name": "Bob", "rotation": 180 }),
        ),
    ];
    for (method, path, body) in edits {
        let poll = spawn_poll(&app, &token, game_id, &current, 10);
        tokio::time::sleep(Duration::from_millis(200)).await;
        let started = Instant::now();
        rest(&app, &session, method, &path, body).await;
        let (status, body) = finish_within(poll, started).await;
        assert_eq!(status, StatusCode::OK, "{method} {path}");
        assert_eq!(body["changed"], true, "{method} {path}");
        current = body["game"]["version"].as_str().unwrap().to_string();
    }

    // An undo wakes it too.
    let detail = rest(&app, &session, "GET", &format!("/{game_id}"), json!(null)).await;
    let event = detail["events"][0]["id"].as_i64().unwrap();
    let poll = spawn_poll(&app, &token, game_id, &current, 10);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    rest(
        &app,
        &session,
        "DELETE",
        &format!("/{game_id}/events/{event}"),
        json!(null),
    )
    .await;
    let (_, body) = finish_within(poll, started).await;
    assert_eq!(body["game"]["players"][0]["life"], 40);
    current = body["game"]["version"].as_str().unwrap().to_string();

    // …and a finish, which carries the results.
    let poll = spawn_poll(&app, &token, game_id, &current, 10);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    rest(
        &app,
        &session,
        "POST",
        &format!("/{game_id}/finish"),
        json!({}),
    )
    .await;
    let (_, body) = finish_within(poll, started).await;
    assert_eq!(body["game"]["status"], "finished");
    assert_eq!(body["game"]["players"][0]["result"], "draw");
    current = body["game"]["version"].as_str().unwrap().to_string();

    // A delete during the wait is a 404.
    let poll = spawn_poll(&app, &token, game_id, &current, 10);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    rest(
        &app,
        &session,
        "DELETE",
        &format!("/{game_id}"),
        json!(null),
    )
    .await;
    let (status, _) = finish_within(poll, started).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_unpair_or_a_password_reset_ends_a_waiting_poll_with_401() {
    let app = device_app().await;
    let (session, token, game) = setup(&app, "ldg-unpair@example.com", "198.51.102.5").await;
    let current = game["version"].as_str().unwrap().to_string();
    let (_, _, list) = send(&app, get_with_bearer("/api/life-devices", &session)).await;
    let device_id = list["devices"][0]["id"].as_i64().unwrap();

    let poll = spawn_poll(&app, &token, id(&game), &current, 10);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/life-devices/{device_id}"),
            &session,
            json!(null),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = finish_within(poll, started).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A second device, then a password reset mid-wait.
    let (_, token) = paired_device(&app, &session, "198.51.102.6").await;
    let poll = spawn_poll(&app, &token, id(&game), &current, 10);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    reset_password(&app, "ldg-unpair@example.com").await;
    let (status, _) = finish_within(poll, started).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_wait_past_the_cap_is_clamped_and_still_answers() {
    let app = device_app().await;
    let (_, token, game) = setup(&app, "ldg-clamp@example.com", "198.51.102.7").await;
    let current = game["version"].as_str().unwrap().to_string();
    // A huge wait is clamped to 25 s; nothing changes, so it answers "unchanged" by then.
    let started = Instant::now();
    let (status, body) = read(
        &app,
        &token,
        id(&game),
        &format!("?since={current}&wait=100000"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "changed": false, "game": null }));
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_secs(24) && waited < Duration::from_secs(30),
        "{waited:?}"
    );
}
