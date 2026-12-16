//! The life counter's personal play stats (`GET /api/tools/{game}/life/stats`): authentication
//! and the read-only key, the unknown-game 404, the empty answer, **ownership isolation** (another
//! user's games never count, and a seat whose `deck_id` names another user's deck is not "yours"),
//! active games excluded, a deleted deck dropping out, the deck-seat summary pinned equal to the
//! per-deck records' sum, the commander-damage/knockout read off the events, and the per-user
//! Analytics rate class.

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, sea_query::Expr};

use super::harness::*;
use crate::entities::life_session_player;

const PW: &str = "correct-horse-battery-staple";
const STATS: &str = "/api/tools/mtg/life/stats";

async fn start_game(app: &TestApp, token: &str, body: Value) -> Value {
    let (status, _, out) = send(
        app,
        json_with_bearer("POST", "/api/tools/mtg/life/sessions", token, body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "start game failed: {out:?}");
    out
}

fn session_id(detail: &Value) -> i64 {
    detail["session"]["id"].as_i64().expect("session id")
}

fn player_id(detail: &Value, index: usize) -> i64 {
    detail["session"]["players"][index]["id"]
        .as_i64()
        .expect("player id")
}

async fn finish(app: &TestApp, token: &str, session: i64, winner: Option<i64>) {
    let (status, _, out) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/tools/mtg/life/sessions/{session}/finish"),
            token,
            json!({ "winner_player_id": winner }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "finish failed: {out:?}");
}

async fn tap(app: &TestApp, token: &str, session: i64, player: i64, body: Value) {
    let (status, _, out) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/tools/mtg/life/sessions/{session}/players/{player}/life"),
            token,
            body,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "tap failed: {out:?}");
}

async fn create_deck(app: &TestApp, token: &str, name: &str, format: Option<&str>) -> Value {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            token,
            json!({ "name": name, "format": format }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create deck failed: {body:?}");
    body
}

async fn deck_id(app: &TestApp, token: &str, name: &str) -> i64 {
    create_deck(app, token, name, None).await["id"]
        .as_i64()
        .expect("deck id")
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

async fn stats(app: &TestApp, token: &str) -> Value {
    let (status, headers, body) = send(app, get_with_bearer(STATS, token)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    body
}

/// The per-deck records summed: `(games, wins, losses, draws)`.
async fn deck_record_sum(app: &TestApp, token: &str) -> (i64, i64, i64, i64) {
    let (status, _, body) = send(app, get_with_bearer("/api/tools/mtg/life/decks", token)).await;
    assert_eq!(status, StatusCode::OK);
    body["data"]
        .as_array()
        .expect("data")
        .iter()
        .fold((0, 0, 0, 0), |acc, r| {
            (
                acc.0 + r["games"].as_i64().unwrap_or(0),
                acc.1 + r["wins"].as_i64().unwrap_or(0),
                acc.2 + r["losses"].as_i64().unwrap_or(0),
                acc.3 + r["draws"].as_i64().unwrap_or(0),
            )
        })
}

fn summary(body: &Value) -> (i64, i64, i64, i64) {
    let s = &body["your_decks"]["summary"];
    (
        s["games"].as_i64().expect("games"),
        s["wins"].as_i64().expect("wins"),
        s["losses"].as_i64().expect("losses"),
        s["draws"].as_i64().expect("draws"),
    )
}

#[tokio::test]
async fn play_stats_need_a_credential_and_a_known_game_and_answer_empty_honestly() {
    let app = test_app().await;
    let (access, _) = register(&app, "stats-auth@example.com", PW).await;

    let (status, headers, _) = send(&app, get(STATS)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));

    let (status, _, _) = send(&app, get_with_bearer("/api/tools/nope/life/stats", &access)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A read: a read-only key may call it. Nothing played = zeros and nulls, never 0%.
    let read_only = create_key(&app, &access, "read").await;
    let body = stats(&app, &read_only).await;
    assert_eq!(body["tracked"]["games"], 0);
    assert!(body["tracked"]["average_seconds"].is_null());
    assert_eq!(body["tracked"]["by_month"], json!([]));
    assert_eq!(body["your_decks"]["summary"]["games"], 0);
    assert!(body["your_decks"]["summary"]["win_rate"].is_null());
    assert!(body["combat"]["dealt_per_game"].is_null());
    assert_eq!(body["combat"]["lethal_sources"], json!([]));
}

#[tokio::test]
async fn only_your_finished_games_and_your_decks_count_and_the_summary_is_the_deck_records_sum() {
    let app = test_app().await;
    let (me, _) = register(&app, "stats-me@example.com", PW).await;
    let (other, _) = register(&app, "stats-other@example.com", PW).await;
    let atraxa = deck_id(&app, &me, "Atraxa").await;
    let krenko = deck_id(&app, &me, "Krenko").await;
    let foreign = deck_id(&app, &other, "Not yours").await;

    // Game 1 (commander, 3 seats): Atraxa wins from seat 1.
    let g1 = start_game(
        &app,
        &me,
        json!({ "format": "Commander", "players": [
            { "name": "Me", "deck_id": atraxa }, { "name": "Bob" }, { "name": "Cat" },
        ] }),
    )
    .await;
    finish(&app, &me, session_id(&g1), Some(player_id(&g1, 0))).await;

    // Game 2 (no format, 2 seats): Krenko from seat 2 loses; a lent Atraxa at seat 1 wins —
    // two of my decks at one table, both count.
    let g2 = start_game(
        &app,
        &me,
        json!({ "players": [
            { "name": "Friend", "deck_id": atraxa }, { "name": "Me", "deck_id": krenko },
        ] }),
    )
    .await;
    finish(&app, &me, session_id(&g2), Some(player_id(&g2, 0))).await;

    // Game 3: a seat whose stored `deck_id` names another user's deck (the API refuses that, so
    // write it underneath) — never "yours", and never a leak of that deck.
    let g3 = start_game(
        &app,
        &me,
        json!({ "players": [{ "name": "Me", "deck_id": krenko }, { "name": "Them" }] }),
    )
    .await;
    life_session_player::Entity::update_many()
        .col_expr(life_session_player::Column::DeckId, Expr::value(foreign))
        .filter(life_session_player::Column::Id.eq(player_id(&g3, 1)))
        .exec(&app.state.db)
        .await
        .expect("plant a foreign deck id");
    finish(&app, &me, session_id(&g3), None).await;

    // An active game never counts.
    start_game(
        &app,
        &me,
        json!({ "players": [{ "name": "Me", "deck_id": atraxa }, { "name": "X" }] }),
    )
    .await;

    // The other user's finished game with their deck never reaches me.
    let theirs = start_game(
        &app,
        &other,
        json!({ "players": [{ "name": "O", "deck_id": foreign }, { "name": "P" }] }),
    )
    .await;
    finish(
        &app,
        &other,
        session_id(&theirs),
        Some(player_id(&theirs, 0)),
    )
    .await;

    let body = stats(&app, &me).await;
    assert_eq!(
        body["tracked"]["games"], 3,
        "active and foreign games excluded"
    );
    assert_eq!(body["tracked"]["timed_games"], 3);
    let months = body["tracked"]["by_month"].as_array().expect("months");
    assert_eq!(months.len(), 1);
    assert_eq!(months[0]["games"], 3);
    assert_eq!(
        body["tracked"]["by_pod_size"],
        json!([{ "players": 2, "games": 2 }, { "players": 3, "games": 1 }])
    );
    assert_eq!(
        body["tracked"]["by_format"],
        json!([{ "format": null, "games": 2 }, { "format": "Commander", "games": 1 }])
    );

    // Atraxa win (g1) + lent Atraxa win (g2) + Krenko loss (g2) + Krenko draw (g3) = 4 seats.
    assert_eq!(summary(&body), (4, 2, 1, 1));
    assert_eq!(summary(&body), deck_record_sum(&app, &me).await);
    assert_eq!(body["your_decks"]["tables"], 3);
    assert_eq!(body["your_decks"]["shared_table_games"], 1);
    assert_eq!(body["your_decks"]["summary"]["win_rate"], 0.5);
    let by_seat = body["your_decks"]["by_seat"].as_array().expect("by_seat");
    assert_eq!(by_seat[0]["position"], 0);
    assert_eq!(by_seat[0]["record"]["games"], 3);
    assert_eq!(by_seat[1]["position"], 1);
    assert_eq!(by_seat[1]["record"]["games"], 1);
    // No deck has a commander: one "no commander" bucket, holding both decks.
    let by_commander = body["your_decks"]["by_commander"].as_array().expect("rows");
    assert_eq!(by_commander.len(), 1);
    assert_eq!(by_commander[0]["commanders"], json!([]));
    assert_eq!(by_commander[0]["decks"], 2);

    // The other user sees only their own game.
    let theirs = stats(&app, &other).await;
    assert_eq!(theirs["tracked"]["games"], 1);
    assert_eq!(summary(&theirs), (1, 1, 0, 0));

    // A deleted deck drops out of the deck-seat scope (the games stay tracked).
    let (status, _, _) = send(
        &app,
        Request::builder()
            .method("DELETE")
            .uri(format!("/api/decks/mtg/{krenko}"))
            .header("authorization", format!("Bearer {me}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let body = stats(&app, &me).await;
    assert_eq!(body["tracked"]["games"], 3);
    assert_eq!(summary(&body), (2, 2, 0, 0));
    assert_eq!(summary(&body), deck_record_sum(&app, &me).await);
}

#[tokio::test]
async fn commander_damage_knockouts_and_who_dealt_them_come_from_the_events() {
    let app = test_app_with_catalog().await;
    let (me, _) = register(&app, "stats-cmdr@example.com", PW).await;

    // A Commander deck whose command zone holds a real card.
    let (status, _, cards) = send(&app, get("/api/games/mtg/cards?page_size=2")).await;
    assert_eq!(status, StatusCode::OK);
    let boss = cards["data"][0]["id"]
        .as_str()
        .expect("card id")
        .to_string();
    let villain = cards["data"][1]["id"]
        .as_str()
        .expect("card id")
        .to_string();
    let villain_name = cards["data"][1]["name"].as_str().expect("name").to_string();
    let deck = create_deck(&app, &me, "Boss deck", Some("Commander")).await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let zone = deck["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .find(|s| s["name"] == "Commander")
        .expect("Commander section")["id"]
        .as_i64()
        .expect("section id");
    let (status, _, out) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{boss}"),
            &me,
            json!({ "quantity": 1, "foil_quantity": 0, "section_id": zone }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");

    let pod = |name: &str| {
        json!({ "format": "Commander", "starting_life": 40, "players": [
            { "name": "Me", "deck_id": deck_id },
            { "name": name, "commander_card_id": villain },
            { "name": "Carol" },
        ] })
    };

    // Game 1: Bob's commander deals 14 + 7 = 21 to me — lethal from one source. I dealt 22 to
    // Carol, who also lost: a knockout by my deck.
    let g1 = start_game(&app, &me, pod("Bob")).await;
    let (s1, mine, bob, carol) = (
        session_id(&g1),
        player_id(&g1, 0),
        player_id(&g1, 1),
        player_id(&g1, 2),
    );
    for delta in [14, 7] {
        let body =
            json!({ "delta": delta, "counter": "commander_damage", "source_player_id": bob });
        tap(&app, &me, s1, mine, body).await;
    }
    let body = json!({ "delta": 22, "counter": "commander_damage", "source_player_id": mine });
    tap(&app, &me, s1, carol, body).await;
    finish(&app, &me, s1, Some(bob)).await;

    // Game 2: 15 from each of two sources is never lethal; I died on life instead.
    let g2 = start_game(&app, &me, pod("bob")).await;
    let (s2, mine, bob, carol) = (
        session_id(&g2),
        player_id(&g2, 0),
        player_id(&g2, 1),
        player_id(&g2, 2),
    );
    for source in [bob, carol] {
        let body =
            json!({ "delta": 15, "counter": "commander_damage", "source_player_id": source });
        tap(&app, &me, s2, mine, body).await;
    }
    tap(&app, &me, s2, mine, json!({ "delta": -40 })).await;
    finish(&app, &me, s2, Some(carol)).await;

    // Game 3: poison (switched on for the game) — and a conceded game with nothing showing.
    let g3 = start_game(
        &app,
        &me,
        json!({ "format": "Commander", "counters": ["commander_damage", "poison"], "players": [
            { "name": "Me", "deck_id": deck_id }, { "name": "Dan" },
        ] }),
    )
    .await;
    let (s3, mine) = (session_id(&g3), player_id(&g3, 0));
    tap(
        &app,
        &me,
        s3,
        mine,
        json!({ "delta": 10, "counter": "poison" }),
    )
    .await;
    finish(&app, &me, s3, Some(player_id(&g3, 1))).await;
    let g4 = start_game(&app, &me, pod("Eve")).await;
    finish(&app, &me, session_id(&g4), Some(player_id(&g4, 1))).await;

    let body = stats(&app, &me).await;
    let combat = &body["combat"];
    assert_eq!(combat["games"], 4);
    assert_eq!(combat["damage_taken"], 21 + 30);
    assert_eq!(combat["damage_dealt"], 22);
    assert_eq!(combat["knockouts"], 1);
    assert_eq!(
        combat["losses"],
        json!({ "commander_damage": 1, "poison": 1, "life": 1, "not_recorded": 1 })
    );
    assert_eq!(combat["lethal_sources_total"], 1);
    assert_eq!(
        combat["lethal_sources"],
        json!([{ "name": "Bob", "playing": villain_name, "knockouts": 1 }])
    );

    // The deck's current command zone names the commander row.
    let rows = body["your_decks"]["by_commander"].as_array().expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["commanders"][0]["card_id"], boss);
    assert_eq!(rows[0]["record"]["games"], 4);
    assert_eq!(rows[0]["record"]["losses"], 4);
    assert_eq!(rows[0]["record"]["win_rate"], 0.0);
}

#[tokio::test]
async fn play_stats_ride_the_analytics_class() {
    let app = test_app().await;
    let (access, _) = register(&app, "stats-rate@example.com", PW).await;

    let mut passed = 0;
    loop {
        let (status, _, _) = send(&app, get_with_bearer(STATS, &access)).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
        assert_eq!(status, StatusCode::OK);
        passed += 1;
        assert!(passed < 40, "the Analytics class never limited the route");
    }
    assert!((30..=32).contains(&passed), "{passed}");
    // The General-class deck record beside it still answers.
    let (status, _, _) = send(&app, get_with_bearer("/api/tools/mtg/life/decks", &access)).await;
    assert_eq!(status, StatusCode::OK);
}
