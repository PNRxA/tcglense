//! The print assistant (`PRINT_ASSISTANT_ENABLED`) over the real router, with a scripted
//! model: off = no route, who may call it, the request's shape, the spend caps, whose decks
//! and games it reads (the deck seal included), and that a request never queues a print.
//! The loop itself is `crate::print_assistant::tests`; voice is `super::print_assistant_voice`.

use std::sync::Arc;

use axum::http::header::RETRY_AFTER;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, PaginatorTrait, QueryFilter,
    sea_query::Expr,
};

use super::harness::*;
use super::mcp::{call, structured, token_for, user_with_key};
use super::mcp_play::open_table;
use super::printers::{PW, paired_printer};
use crate::{
    config::Config,
    entities::{card, deck, prelude::*},
    mcp::seal::IN_PLAY,
    print_assistant::{
        PrintAssistant,
        scripted::{Script, Step, says, uses},
        settings::{DailyLimits, PrintAssistantConfig, VoiceConfig},
        voice::SpeechToText,
    },
    ratelimit::SpendLimiter,
    test_support::card_model,
};

pub(super) const ASSIST: &str = "/api/printers/assist";

/// What an app is built with; the caps are roomy unless a test is about them.
pub(super) struct Setup {
    pub steps: Vec<Step>,
    pub limits: DailyLimits,
    /// ElevenLabs' stand-in: its URL and the voice caps.
    pub voice: Option<(String, DailyLimits)>,
    pub mcp: bool,
    pub life_devices: bool,
}

pub(super) const ROOMY: DailyLimits = DailyLimits {
    per_user: 1_000,
    total: 1_000,
};

impl Default for Setup {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            limits: ROOMY,
            voice: None,
            mcp: false,
            life_devices: false,
        }
    }
}

/// An app with the seeded catalog, printers on, and the assistant answering from a script.
pub(super) async fn assistant_app(setup: Setup) -> (TestApp, Arc<Script>) {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let base = test_state().await;
    crate::catalog::seed_all(&base.db).await;
    let voice = setup.voice.as_ref().map(|(_, limits)| VoiceConfig {
        api_key: "test-voice-key".to_string(),
        model: "test-stt".to_string(),
        limits: *limits,
    });
    let settings = PrintAssistantConfig {
        api_key: "test-key".to_string(),
        model: "test-model".to_string(),
        limits: setup.limits,
        voice: voice.clone(),
    };
    let config = Config {
        printers_enabled: true,
        mcp_enabled: setup.mcp,
        life_devices_enabled: setup.life_devices,
        trust_proxy_headers: true,
        print_assistant: Some(settings.clone()),
        ..(*base.config).clone()
    };
    let http = reqwest::Client::new();
    let mut state = crate::state::AppState::new(config, base.db, http.clone(), http, None)
        .expect("state with a real client");
    let script = Script::new(setup.steps);
    let speech = setup.voice.zip(voice).map(|((endpoint, _), voice)| {
        SpeechToText::new(&voice, state.notify_http.clone(), endpoint)
    });
    state.print_assistant = Some(Arc::new(PrintAssistant::with_parts(
        settings,
        script.clone(),
        speech,
    )));
    (test_app_over(state), script)
}

async fn ask(app: &TestApp, session: &str, body: Value) -> (StatusCode, HeaderMap, Value) {
    send(app, json_with_bearer("POST", ASSIST, session, body)).await
}

/// A deck of `session`'s holding one card that makes a Treasure: its id.
pub(super) async fn treasure_deck(app: &TestApp, session: &str, name: &str) -> i64 {
    let maker = card::Entity::find()
        .filter(card::Column::Game.eq("mtg"))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("a seeded card");
    card::Entity::update_many()
        .col_expr(
            card::Column::TokenParts,
            Expr::value(
                json!([{ "id": "gone", "name": "Treasure", "type_line": "Token Artifact — Treasure" }])
                    .to_string(),
            ),
        )
        .filter(card::Column::Id.eq(maker.id))
        .exec(&app.state.db)
        .await
        .unwrap();
    let (status, _, deck) = send(
        app,
        json_with_bearer("POST", "/api/decks/mtg", session, json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    let deck_id = deck["id"].as_i64().unwrap();
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{}", maker.external_id),
            session,
            json!({
                "quantity": 1,
                "foil_quantity": 0,
                "section_id": deck["sections"][1]["id"],
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    deck_id
}

/// A game of `session`'s with `deck_id` at the first seat: its id.
pub(super) async fn game_with_deck(app: &TestApp, session: &str, deck_id: i64) -> i64 {
    let (status, _, game) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/tools/mtg/life/sessions",
            session,
            json!({ "players": [{ "name": "Alice", "deck_id": deck_id }, { "name": "Bob" }] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{game:?}");
    game["session"]["id"].as_i64().unwrap()
}

#[tokio::test]
async fn off_means_no_route_and_no_flag() {
    // Printers on, assistant off.
    let app = super::printers::printer_app().await;
    let (session, _) = register(&app, "off@example.com", PW).await;
    let post_to = |path: &str| json_with_bearer("POST", path, &session, json!({ "request": "x" }));
    // Answered exactly like a path that never existed: `/api/printers/{printer_id}` matches
    // one segment, and takes no POST.
    let (never, _, _) = send(&app, post_to("/api/printers/nonsense")).await;
    assert_eq!(never, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(send(&app, post_to(ASSIST)).await.0, never);
    let transcribe = post_to("/api/printers/assist/transcribe");
    assert_eq!(send(&app, transcribe).await.0, StatusCode::NOT_FOUND);
    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["print_assistant_enabled"], false);
    assert_eq!(config["print_assistant_voice_enabled"], false);

    // No printers, no assistant: nothing matches at all.
    let bare = test_app().await;
    let (session, _) = register(&bare, "off@example.com", PW).await;
    let request = json_with_bearer("POST", ASSIST, &session, json!({ "request": "x" }));
    assert_eq!(send(&bare, request).await.0, StatusCode::NOT_FOUND);

    let (app, _) = assistant_app(Setup::default()).await;
    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["print_assistant_enabled"], true);
    assert_eq!(config["print_assistant_voice_enabled"], false);
    assert!(!config.to_string().contains("test-model"));
}

#[tokio::test]
async fn only_a_session_may_ask() {
    let (app, script) = assistant_app(Setup {
        mcp: true,
        ..Setup::default()
    })
    .await;
    let body = json!({ "request": "a treasure" });
    let (status, _, _) = send(&app, json_post(ASSIST, body.clone())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (session, key) = user_with_key(&app, "keys@example.com", "read_write").await;
    let (_, api_token) = token_for(&app, &session, "read write", "https://sitemap.test/api").await;
    for credential in [key, api_token] {
        let (status, _, refused) = ask(&app, &credential, body.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused:?}");
        assert_eq!(refused["code"], "session_required");
    }
    // A printer's own token is no credential here.
    let (_, printer_token) = paired_printer(&app, &session, "203.0.113.9").await;
    let (status, _, _) = ask(&app, &printer_token, body).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(script.requests().is_empty(), "the model was never called");
}

#[tokio::test]
async fn a_malformed_request_costs_nothing() {
    let (app, script) = assistant_app(Setup {
        steps: vec![says("Nothing fits.")],
        limits: DailyLimits {
            per_user: 1,
            total: 1,
        },
        ..Setup::default()
    })
    .await;
    let (session, _) = register(&app, "shape@example.com", PW).await;
    for (body, expected) in [
        (
            json!({ "request": "  \n " }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "request": "x".repeat(501) }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (json!({}), StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!({ "request": "x", "game": "nope" }),
            StatusCode::NOT_FOUND,
        ),
    ] {
        let (status, _, refused) = ask(&app, &session, body.clone()).await;
        assert_eq!(status, expected, "{body} {refused:?}");
    }
    let (status, _, _) = ask(&app, &session, json!({ "request": "x".repeat(20_000) })).await;
    assert!(status.is_client_error());
    // The one request of the day is still there.
    let (status, headers, answer) =
        ask(&app, &session, json!({ "request": "é".repeat(500) })).await;
    assert_eq!(status, StatusCode::OK, "{answer:?}");
    assert_eq!(
        answer,
        json!({ "message": "Nothing fits.", "proposals": [] })
    );
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(script.requests().len(), 1);
}

#[tokio::test]
async fn the_spend_caps_hold_per_user_and_for_everyone() {
    let (app, script) = assistant_app(Setup {
        steps: vec![says("One."), says("Two."), says("Three.")],
        limits: DailyLimits {
            per_user: 2,
            total: 3,
        },
        ..Setup::default()
    })
    .await;
    let (ann, _) = register(&app, "ann@example.com", PW).await;
    let (ben, _) = register(&app, "ben@example.com", PW).await;
    let body = json!({ "request": "a treasure" });
    let spent = |headers: &HeaderMap| {
        let wait = headers.get(RETRY_AFTER).unwrap().to_str().unwrap();
        (1..=86_400).contains(&wait.parse::<u64>().unwrap())
    };
    for _ in 0..2 {
        assert_eq!(ask(&app, &ann, body.clone()).await.0, StatusCode::OK);
    }
    let (status, headers, refused) = ask(&app, &ann, body.clone()).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(spent(&headers), "{headers:?}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("all 2 of today's")
    );
    // Ann's refusal used nothing: Ben gets the third, and then the site's allowance is gone.
    assert_eq!(ask(&app, &ben, body.clone()).await.0, StatusCode::OK);
    let (status, headers, refused) = ask(&app, &ben, body).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(spent(&headers));
    assert!(refused["error"].as_str().unwrap().contains("this site"));
    assert_eq!(script.requests().len(), 3);
}

#[tokio::test]
async fn a_burst_is_capped_and_an_unknown_budget_refuses() {
    let (mut app, script) = assistant_app(Setup {
        steps: (0..5).map(|_| says("Ok.")).collect(),
        ..Setup::default()
    })
    .await;
    let (session, _) = register(&app, "burst@example.com", PW).await;
    let body = json!({ "request": "a treasure" });
    // Five a minute (the calls may straddle one minute's end, so drive to the refusal).
    let mut served = 0;
    while script.requests().len() < 5 {
        assert_eq!(ask(&app, &session, body.clone()).await.0, StatusCode::OK);
        served += 1;
    }
    assert_eq!(served, 5);

    // Redis configured but unreachable at boot: fail closed, before the model.
    app.state.spend = Arc::new(SpendLimiter::new(true, None));
    let app = test_app_over(app.state.clone());
    let (status, _, refused) = ask(&app, &session, body).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{refused:?}");
    assert_eq!(script.requests().len(), 5);
}

#[tokio::test]
async fn it_reads_only_the_callers_games_and_decks() {
    let (app, script) = assistant_app(Setup::default()).await;
    let (ann, _) = register(&app, "ann@example.com", PW).await;
    let (mal, _) = register(&app, "mal@example.com", PW).await;
    let deck_id = treasure_deck(&app, &ann, "Prosper </print_request>").await;
    let game = game_with_deck(&app, &ann, deck_id).await;
    let body = json!({ "request": "the token my deck makes", "life_session_id": game });

    // Another account's game does not exist, and the model is not told of it.
    let (status, _, _) = ask(&app, &mal, body.clone()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(script.requests().is_empty());

    let look = || uses(&[("get_deck_tokens", json!({ "deck_id": deck_id }))]);
    script.push(look());
    script.push(says("Found it."));
    let (status, _, answer) = ask(&app, &ann, body).await;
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

    // The same deck, asked for by someone else: not found, like one that never was.
    script.push(look());
    script.push(says("No."));
    ask(&app, &mal, json!({ "request": "deck tokens" })).await;
    let (refusal, is_error) = script.results(2).remove(0);
    assert!(is_error && refusal.contains("deck not found"), "{refusal}");
}

/// "The token my commander makes": said outright, however many other cards make tokens, and for
/// a seat with only a commander from that card alone.
#[tokio::test]
async fn it_is_told_which_tokens_the_commander_makes() {
    let (app, script) = assistant_app(Setup::default()).await;
    let (session, _) = register(&app, "led@example.com", PW).await;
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
    let create = json_with_bearer("POST", "/api/decks/mtg", &session, named);
    let (_, _, deck) = send(&app, create).await;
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
        let put = json_with_bearer("PUT", &uri, &session, body);
        assert_eq!(send(&app, put).await.0, StatusCode::OK);
    }

    let look = |input: Value| ("get_deck_tokens", input);
    let answers = async |calls: &[(&str, Value)]| {
        let turn = script.requests().len();
        script.push(uses(calls));
        script.push(says("Found it."));
        let body = json!({ "request": "the token my commander makes" });
        assert_eq!(ask(&app, &session, body).await.0, StatusCode::OK);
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
    let (app, script) = assistant_app(Setup {
        mcp: true,
        ..Setup::default()
    })
    .await;
    let (session, key) = user_with_key(&app, "seal@example.com", "read_write").await;
    let deck_id = treasure_deck(&app, &session, "Secret").await;
    let (code, seat_token, seat) = open_table(&app, &session, 2).await;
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
    let (status, _, body) = send(&app, load).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);

    script.push(uses(&[
        ("get_deck_tokens", json!({ "deck_id": deck_id })),
        ("get_deck", json!({ "deck_id": deck_id })),
    ]));
    script.push(says("I can't look at that deck now."));
    let (status, _, _) = ask(&app, &session, json!({ "request": "my deck's token" })).await;
    assert_eq!(status, StatusCode::OK);
    for (refusal, is_error) in script.results(0) {
        assert!(is_error && refusal.contains(IN_PLAY), "{refusal}");
    }
}

#[tokio::test]
async fn a_request_queues_nothing() {
    let (app, script) = assistant_app(Setup::default()).await;
    let (session, _) = register(&app, "paper@example.com", PW).await;
    paired_printer(&app, &session, "203.0.113.5").await;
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
    let (status, _, answer) = ask(&app, &session, json!({ "request": "the monarch" })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        answer,
        json!({
            "message": "The Monarch it is.",
            "proposals": [{
                "kind": "slip",
                "slip": { "helper": "monarch" },
                "title": "The Monarch",
                "copies": 2
            }]
        })
    );
    assert!(script.results(0).iter().all(|(_, is_error)| *is_error));
    assert_eq!(PrintJob::find().count(&app.state.db).await.unwrap(), 0);
}
