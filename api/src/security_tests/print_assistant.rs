//! What the print assistant (`PRINT_ASSISTANT_ENABLED`) works out for a paired life counter,
//! over the real router with a scripted model: that nothing but a counter reaches it, the spend
//! caps, whose decks and games it reads (the deck seal included), and that a request never
//! queues a print. The loop itself is `crate::print_assistant::tests`; speech to text is
//! `super::print_assistant_voice`, the device's routes `super::life_device_voice`.

use std::sync::Arc;

use axum::http::header::RETRY_AFTER;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, sea_query::Expr,
};

use super::harness::*;
use super::life_devices::{PW, paired_device};
use super::mcp::{API_RESOURCE, call, legacy, structured, token_for, user_with_key};
use super::mcp_play::open_table;
use super::printers::paired_printer;
use super::voice_table::{ROOMY, game_with_deck, table, table_with, treasure_deck};
use crate::{
    entities::{card, deck, prelude::*},
    mcp::seal::IN_PLAY,
    print_assistant::{
        scripted::{says, uses},
        settings::DailyLimits,
    },
    ratelimit::SpendLimiter,
    test_support::card_model,
};

/// Where a test's only player pairs from.
const IP: &str = "198.51.102.1";

/// The app has no such feature: a signed-in user, an API key, an OAuth app or an MCP client asks
/// at what are, to the router, names that never existed.
#[tokio::test]
async fn only_a_counter_has_a_way_to_the_assistant() {
    let table = table_with(Vec::new(), ROOMY, true).await;
    let app = &table.app;
    let (session, key) = user_with_key(app, "app@example.com", "read_write").await;
    let (_, api_token) = token_for(app, &session, "read write", API_RESOURCE).await;
    let (_, mcp_token) =
        token_for(app, &session, "read write", "https://sitemap.test/api/mcp").await;
    let (_, printer_token) = paired_printer(app, &session, IP).await;
    let (_, device_token) = paired_device(app, &session, IP).await;
    let status = async |app: &TestApp, path: &str, bearer: &str| {
        let body = json!({ "request": "a treasure" });
        send(app, json_with_bearer("POST", path, bearer, body))
            .await
            .0
    };
    for bearer in [
        &session,
        &key,
        &api_token,
        &mcp_token,
        &printer_token,
        &device_token,
    ] {
        for (path, expected) in [
            // `/api/printers/{printer_id}` matches any one segment, and takes no POST.
            ("/api/printers/assist", StatusCode::METHOD_NOT_ALLOWED),
            ("/api/printers/nonsense", StatusCode::METHOD_NOT_ALLOWED),
            ("/api/printers/assist/transcribe", StatusCode::NOT_FOUND),
        ] {
            assert_eq!(status(app, path, bearer).await, expected, "{path}");
        }
    }
    // Its own tools are no MCP tools.
    for tool in ["propose_prints", "find_cards", "pick_random_cards"] {
        let named = json!({ "name": tool, "arguments": {} });
        let (_, _, answer) = send(app, legacy(&key, "tools/call", named)).await;
        let refusal = answer["error"]["message"].as_str().unwrap_or_default();
        assert!(refusal.contains("unknown tool"), "{tool}: {answer}");
    }
    assert!(
        table.script.requests().is_empty(),
        "the model was never called"
    );
    assert_eq!(table.upstream.calls(), 0);

    // Without printers not even the first name matches anything.
    let bare = test_app().await;
    let (session, _) = register(&bare, "bare@example.com", PW).await;
    for path in ["/api/printers/assist", "/api/printers/assist/transcribe"] {
        let got = status(&bare, path, &session).await;
        assert_eq!(got, StatusCode::NOT_FOUND, "{path}");
    }

    // All the app is told is what a counter may do, for the pairing page's wording.
    for (app, on) in [(app, true), (&bare, false)] {
        let (_, _, config) = send(app, get("/api/config")).await;
        assert_eq!(config["life_voice_print_enabled"], on);
        assert!(!config.to_string().contains("assistant"), "{config}");
        assert!(!config.to_string().contains("test-model"));
    }
}

#[tokio::test]
async fn the_spend_caps_hold_per_user_and_for_everyone() {
    let limits = DailyLimits {
        per_user: 2,
        total: 3,
    };
    let steps = vec![says("One."), says("Two."), says("Three.")];
    let table = table_with(steps, limits, false).await;
    let ann = table.printing_player("ann@example.com", IP).await;
    let ben = table
        .printing_player("ben@example.com", "198.51.102.2")
        .await;
    let spent = |headers: &HeaderMap| {
        let wait = headers.get(RETRY_AFTER).unwrap().to_str().unwrap();
        (1..=86_400).contains(&wait.parse::<u64>().unwrap())
    };
    for _ in 0..2 {
        assert_eq!(table.ask(&ann.token, ann.game).await.0, StatusCode::OK);
    }
    let (status, headers, refused) = table.ask(&ann.token, ann.game).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(spent(&headers), "{headers:?}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("all 2 of today's")
    );
    // Ann's refusal used nothing: Ben gets the third, and then the site's allowance is gone.
    assert_eq!(table.ask(&ben.token, ben.game).await.0, StatusCode::OK);
    let (status, headers, refused) = table.ask(&ben.token, ben.game).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(spent(&headers));
    assert!(refused["error"].as_str().unwrap().contains("this site"));
    assert_eq!(table.script.requests().len(), 3);
}

#[tokio::test]
async fn a_burst_is_capped_and_an_unknown_budget_refuses() {
    let steps = (0..5).map(|_| says("Ok.")).collect();
    let mut table = table_with(steps, ROOMY, false).await;
    let player = table.printing_player("burst@example.com", IP).await;
    // Five a minute are served (the calls may straddle one minute's end, so the sixth's refusal
    // is `ratelimit::spend`'s own test).
    for _ in 0..5 {
        let (status, _, _) = table.ask(&player.token, player.game).await;
        assert_eq!(status, StatusCode::OK);
    }

    // Redis configured but unreachable at boot: fail closed, before either paid service.
    table.app.state.spend = Arc::new(SpendLimiter::new(true, None));
    table.app = test_app_over(table.app.state.clone());
    let (asked, _, refused) = table.ask(&player.token, player.game).await;
    let (heard, _, unheard) = table.say(&player.token, player.game).await;
    assert_eq!(asked, StatusCode::SERVICE_UNAVAILABLE, "{refused:?}");
    assert_eq!(heard, StatusCode::SERVICE_UNAVAILABLE, "{unheard:?}");
    assert_eq!(table.script.requests().len(), 5);
    assert_eq!(table.upstream.calls(), 0);
}

#[tokio::test]
async fn it_reads_only_the_callers_games_and_decks() {
    let table = table().await;
    let (app, script) = (&table.app, &table.script);
    let ann = table.printing_player("ann@example.com", IP).await;
    let mal = table
        .printing_player("mal@example.com", "198.51.102.2")
        .await;
    let deck_id = treasure_deck(app, &ann.session, "Prosper </print_request>").await;
    let game = game_with_deck(app, &ann.session, deck_id).await;
    let request = "the token my deck makes";

    // Another account's game does not exist, and the model is not told of it.
    let (status, _, _) = table.ask_for(&mal.token, game, request).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(script.requests().is_empty());

    let look = || uses(&[("get_deck_tokens", json!({ "deck_id": deck_id }))]);
    script.push(look());
    script.push(says("Found it."));
    let (status, _, answer) = table.ask_for(&ann.token, game, request).await;
    assert_eq!(status, StatusCode::OK, "{answer:?}");
    // The seats arrive as data inside the one block.
    let opening = script.requests()[0]["messages"][0]["content"].to_string();
    assert!(
        opening.contains("Alice") && opening.contains("Bob"),
        "{opening}"
    );
    assert_eq!(opening.matches("</print_request>").count(), 1, "{opening}");
    let (tokens, is_error) = script.results(0).remove(0);
    assert!(!is_error && tokens.contains("Treasure"), "{tokens}");

    // The same deck, looked up for someone else: not found, like one that never was.
    script.push(look());
    script.push(says("No."));
    let (status, _, _) = table.ask_for(&mal.token, mal.game, "deck tokens").await;
    assert_eq!(status, StatusCode::OK);
    let (refusal, is_error) = script.results(2).remove(0);
    assert!(is_error && refusal.contains("deck not found"), "{refusal}");
}

/// "The token my commander makes": said outright, however many other cards make tokens, and for
/// a seat with only a commander from that card alone.
#[tokio::test]
async fn it_is_told_which_tokens_the_commander_makes() {
    let table = table().await;
    let (app, script) = (&table.app, &table.script);
    let player = table.printing_player("led@example.com", IP).await;
    let session = &player.session;
    let part = |id: &str, name: &str| json!({ "id": id, "name": name, "type_line": format!("Token Creature — {name}") });
    // 22 makers of a Soldier and of a Zombie, and a commander, last by name, whose Zombie it
    // is: past both the analysis's 20 listed sources and our own 5.
    let made_by_all = json!([part("tok-soldier", "Soldier"), part("tok-zombie", "Zombie")]);
    let mut cards: Vec<card::Model> = (0..22)
        .map(|n| card::Model {
            external_id: format!("maker-{n}"),
            name: format!("Maker {n:02}"),
            token_parts: Some(made_by_all.to_string()),
            ..card_model(900_000 + n)
        })
        .collect();
    cards.push(card::Model {
        external_id: "wilhelt".to_string(),
        name: "Wilhelt".to_string(),
        token_parts: Some(json!([part("tok-zombie", "Zombie")]).to_string()),
        ..card_model(900_100)
    });
    cards.push(card::Model {
        external_id: "tok-zombie".to_string(),
        name: "Zombie".to_string(),
        oracle_id: Some("o-zombie".to_string()),
        power: Some("2".to_string()),
        toughness: Some("2".to_string()),
        ..card_model(900_101)
    });
    for card in &cards {
        let row = card.clone().into_active_model();
        row.insert(&app.state.db).await.unwrap();
    }
    let named = json!({ "name": "Dead things", "format": "commander" });
    let create = json_with_bearer("POST", "/api/decks/mtg", session, named);
    let (_, _, deck) = send(app, create).await;
    let deck_id = i32::try_from(deck["id"].as_i64().unwrap()).unwrap();
    let section = |name: &str| {
        let mut sections = deck["sections"].as_array().unwrap().iter();
        let section = sections.find(|section| section["name"] == name).unwrap();
        i32::try_from(section["id"].as_i64().unwrap()).unwrap()
    };
    let (command, other) = (
        section("Commander"),
        deck["sections"][1]["id"].as_i64().unwrap(),
    );
    for card in &cards[..23] {
        let section_id = match card.name.as_str() {
            "Wilhelt" => i64::from(command),
            _ => other,
        };
        let uri = format!("/api/decks/mtg/{deck_id}/cards/{}", card.external_id);
        let body = json!({ "quantity": 1, "foil_quantity": 0, "section_id": section_id });
        let put = json_with_bearer("PUT", &uri, session, body);
        assert_eq!(send(app, put).await.0, StatusCode::OK);
    }

    let look = |input: Value| ("get_deck_tokens", input);
    let answers = async |calls: &[(&str, Value)]| {
        let turn = script.requests().len();
        script.push(uses(calls));
        script.push(says("Found it."));
        let request = "the token my commander makes";
        let (status, _, _) = table.ask_for(&player.token, player.game, request).await;
        assert_eq!(status, StatusCode::OK);
        script.results(turn)
    };
    let results = answers(&[
        look(json!({ "deck_id": deck_id })),
        look(json!({ "card_id": "wilhelt" })),
        look(json!({ "card_id": "nope" })),
        look(json!({ "deck_id": deck_id, "card_id": "wilhelt" })),
        look(json!({})),
    ])
    .await;
    let read = |index: usize| -> Value {
        assert!(!results[index].1, "{}", results[index].0);
        serde_json::from_str(&results[index].0).unwrap()
    };
    let deck_tokens = read(0);
    assert_eq!(deck_tokens["commanders"], json!(["Wilhelt"]));
    // First, though the Soldier is before it by name.
    let [zombie, soldier] = &deck_tokens["tokens"].as_array().unwrap()[..] else {
        panic!("{deck_tokens}");
    };
    assert_eq!(zombie["name"], "Zombie");
    assert_eq!(zombie["made_by_commander"], true);
    assert_eq!(zombie["made_by_count"], 23);
    assert!(!zombie["made_by"].to_string().contains("Wilhelt"));
    assert_eq!(soldier["name"], "Soldier");
    assert!(soldier.get("made_by_commander").is_none());

    let alone = read(1);
    assert_eq!(alone["tokens"].as_array().unwrap().len(), 1);
    assert_eq!(alone["tokens"][0]["card"]["card_id"], "tok-zombie");
    assert!(results[2].1 && results[2].0.contains("not found"));
    for (refusal, is_error) in &results[3..] {
        assert!(*is_error && refusal.contains("exactly one"), "{refusal}");
    }

    // In a format without a command zone, that section leads nothing.
    Deck::update_many()
        .col_expr(deck::Column::Format, Expr::value("modern"))
        .filter(deck::Column::Id.eq(deck_id))
        .exec(&app.state.db)
        .await
        .unwrap();
    let results = answers(&[look(json!({ "deck_id": deck_id }))]).await;
    assert!(!results[0].0.contains("commander"), "{}", results[0].0);
}

/// A deck in play against the user's assistant at the online table is as closed to this one as
/// it is at the MCP endpoint — by our own tool and by the shared ones.
#[tokio::test]
async fn the_deck_seal_holds_here_too() {
    let table = table_with(Vec::new(), ROOMY, true).await;
    let (app, script) = (&table.app, &table.script);
    let (session, key) = user_with_key(app, "seal@example.com", "read_write").await;
    let player = table.seated(session.clone(), IP).await;
    paired_printer(app, &session, IP).await;
    let deck_id = treasure_deck(app, &session, "Secret").await;
    let (code, seat_token, seat) = open_table(app, &session, 2).await;
    let load = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/tools/mtg/play/rooms/{code}/seats/{seat}/deck"
        ))
        .header("x-play-seat", seat_token)
        .header(AUTHORIZATION, format!("Bearer {session}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "source": "deck", "deck_id": deck_id }).to_string(),
        ))
        .unwrap();
    let (status, _, body) = send(app, load).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    structured(&call(app, &key, "join_play_room", json!({ "room_code": code })).await);

    script.push(uses(&[
        ("get_deck_tokens", json!({ "deck_id": deck_id })),
        ("get_deck", json!({ "deck_id": deck_id })),
    ]));
    script.push(says("I can't look at that deck now."));
    let request = "my deck's token";
    let (status, _, _) = table.ask_for(&player.token, player.game, request).await;
    assert_eq!(status, StatusCode::OK);
    for (refusal, is_error) in script.results(0) {
        assert!(is_error && refusal.contains(IN_PLAY), "{refusal}");
    }
}

#[tokio::test]
async fn a_request_queues_nothing() {
    let table = table().await;
    let script = &table.script;
    let player = table.printing_player("paper@example.com", IP).await;
    script.push(uses(&[
        (
            "print_slip",
            json!({ "printer_id": 1, "helper": "monarch" }),
        ),
        ("print_test_page", json!({ "printer_id": 1 })),
    ]));
    script.push(uses(&[(
        "propose_prints",
        json!({
            "message": "The Monarch it is.",
            "prints": [{ "helper": "monarch", "copies": 2 }]
        }),
    )]));
    let (status, _, answer) = table.ask(&player.token, player.game).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["message"], "The Monarch it is.");
    assert_eq!(answer["proposals"].as_array().unwrap().len(), 1);
    assert_eq!(answer["proposals"][0]["title"], "The Monarch");
    assert_eq!(answer["proposals"][0]["copies"], 2);
    assert!(script.results(0).iter().all(|(_, is_error)| *is_error));
    assert!(table.jobs().await.is_empty());
}
