//! The assistant's loop and tools over a scripted model: no network, a real (in-memory)
//! database.

use std::{sync::Arc, time::Duration};

use anthropic::types::messages::{Message, StopReason};
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, IntoActiveModel, Set};
use serde_json::{Value, json};

use super::{
    AssistAnswer, PrintAssistant, Proposal, assist_for,
    run_loop::{MAX_LOOKUP_BYTES, MAX_TURNS},
    scripted::{Script, Step, says, stopped, uses},
    settings::{DailyLimits, PrintAssistantConfig, VoiceConfig},
    voice::SpeechToText,
};
use crate::{
    entities::{life_session, prelude::User, user},
    error::AppError,
    state::AppState,
    test_support::{card_model, insert_user, migrated_memory_db, test_config},
};

pub(super) fn config() -> PrintAssistantConfig {
    let limits = DailyLimits {
        per_user: 1_000,
        total: 1_000,
    };
    PrintAssistantConfig {
        api_key: "test-key".to_string(),
        model: "test-model".to_string(),
        limits,
        voice: VoiceConfig {
            api_key: "test-voice-key".to_string(),
            model: "test-stt".to_string(),
            limits,
        },
    }
}

/// An assistant over `script`, whose speech service nobody here calls.
fn scripted_assistant(config: PrintAssistantConfig, script: Arc<Script>) -> PrintAssistant {
    let nowhere = "http://127.0.0.1:9/".to_string();
    let speech = SpeechToText::new(&config.voice, reqwest::Client::new(), nowhere);
    PrintAssistant::with_parts(config, script, speech)
}

pub(super) fn state_over(db: DatabaseConnection, assistant: Option<PrintAssistant>) -> AppState {
    let http = reqwest::Client::new();
    let mut state = AppState::new(test_config(), db, http.clone(), http, None).expect("state");
    state.print_assistant = assistant.map(Arc::new);
    state
}

struct Bench {
    state: AppState,
    user: user::Model,
    /// Their life-counter game: nobody seated.
    game: i32,
    script: Arc<Script>,
}

async fn life_game(db: &DatabaseConnection, user_id: i32) -> i32 {
    let now = chrono::Utc::now();
    let game = life_session::ActiveModel {
        user_id: Set(user_id),
        game: Set("mtg".to_string()),
        starting_life: Set(40),
        layout: Set("grid".to_string()),
        counters: Set(String::new()),
        status: Set("active".to_string()),
        started_at: Set(now),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };
    game.insert(db).await.unwrap().id
}

/// One user in a game, one Human token (`ext-1`) and a model that plays back `steps`.
async fn bench(steps: impl IntoIterator<Item = Step>) -> Bench {
    bench_with(config().limits, steps).await
}

async fn bench_with(limits: DailyLimits, steps: impl IntoIterator<Item = Step>) -> Bench {
    let db = migrated_memory_db().await;
    let id = insert_user(&db, "player@example.com").await;
    let mut token = card_model(1);
    token.name = "Human".to_string();
    token.type_line = Some("Token Creature — Human".to_string());
    token.into_active_model().insert(&db).await.unwrap();
    let user = User::find_by_id(id).one(&db).await.unwrap().unwrap();
    let game = life_game(&db, id).await;
    let script = Script::new(steps);
    let config = PrintAssistantConfig { limits, ..config() };
    let assistant = scripted_assistant(config, script.clone());
    Bench {
        state: state_over(db, Some(assistant)),
        user,
        game,
        script,
    }
}

impl Bench {
    async fn ask(&self, request: &str) -> Result<AssistAnswer, AppError> {
        assist_for(&self.state, &self.user, "mtg", self.game, request).await
    }
}

fn propose(prints: Value) -> Step {
    uses(&[(
        "propose_prints",
        json!({ "message": "Here you go.", "prints": prints }),
    )])
}

#[tokio::test]
async fn it_looks_up_then_proposes() {
    let bench = bench([
        uses(&[("find_cards", json!({ "filter": "t:token t:human" }))]),
        propose(json!([
            { "card_id": "ext-1", "copies": 2 },
            { "helper": "monarch" },
            { "custom": { "name": "Beast", "power": "4", "toughness": "4" } }
        ])),
    ])
    .await;
    let answer = bench
        .ask("two humans, the monarch and a 4/4 beast")
        .await
        .unwrap();
    assert_eq!(answer.message, "Here you go.");
    let [
        Proposal::Card { card, copies: 2 },
        Proposal::Slip {
            slip: monarch,
            title,
            art: None,
            copies: 1,
        },
        Proposal::Slip { slip: beast, .. },
    ] = &answer.proposals[..]
    else {
        panic!("{:?}", answer.proposals);
    };
    assert_eq!(card.id, "ext-1");
    assert_eq!(title, "The Monarch");
    // The slip is exactly what the print route takes.
    assert_eq!(
        serde_json::to_value(monarch).unwrap(),
        json!({ "helper": "monarch" })
    );
    assert_eq!(
        serde_json::to_value(beast).unwrap(),
        json!({ "custom": { "name": "Beast", "power": "4", "toughness": "4" } })
    );
    // The search really ran, and its answer went back to the model.
    let results = bench.script.results(0);
    assert!(
        results[0].0.contains("ext-1") && !results[0].1,
        "{results:?}"
    );
}

#[tokio::test]
async fn the_request_is_shaped_as_decided() {
    let bench = bench([
        uses(&[("list_decks", json!({}))]),
        says("Nothing to print."),
    ])
    .await;
    bench.ask("hello\u{202e}\n  there").await.unwrap();
    let requests = bench.script.requests();
    let first = &requests[0];
    assert_eq!(first["model"], "test-model");
    assert_eq!(first["output_config"]["effort"], "low");
    assert_eq!(first["system"][0]["cache_control"]["type"], "ephemeral");
    for absent in ["tool_choice", "temperature", "thinking"] {
        assert!(first.get(absent).is_none(), "{absent}");
    }
    let content = first["messages"][0]["content"].to_string();
    assert!(content.contains("hello there"), "cleaned: {content}");
    // The model's own words come back to it unchanged, and the history only grows.
    let second = &requests[1];
    assert_eq!(second["messages"][0], first["messages"][0]);
    assert_eq!(second["messages"][1]["content"][0]["name"], "list_decks");
    assert_eq!(second["system"], first["system"]);
    assert_eq!(second["tools"], first["tools"]);
    assert_eq!(second["messages"].as_array().unwrap().len(), 3);
}

/// Thinking blocks go back exactly as they came (the API checks them); an empty text block,
/// which it would refuse, does not.
#[tokio::test]
async fn a_reply_is_echoed_with_its_thinking() {
    let blocks = json!([
        { "type": "thinking", "thinking": "Hm.", "signature": "sig" },
        { "type": "text", "text": "" },
        { "type": "tool_use", "id": "toolu_1", "name": "list_decks", "input": {} }
    ]);
    let mut reply = serde_json::to_value(Message::mock("x")).unwrap();
    reply["content"] = blocks.clone();
    reply["stop_reason"] = json!("tool_use");
    let reply: Message = serde_json::from_value(reply).unwrap();
    let bench = bench([Step::Reply(Box::new(reply)), says("Done.")]).await;
    bench.ask("a human").await.unwrap();
    let echoed = &bench.script.requests()[1]["messages"][1]["content"];
    assert_eq!(echoed.as_array().unwrap().len(), 2);
    for (key, value) in blocks[0].as_object().unwrap() {
        assert_eq!(&echoed[0][key], value);
    }
    assert_eq!(echoed[1]["id"], "toolu_1");
}

#[tokio::test]
async fn a_bad_proposal_is_corrected_not_returned() {
    let long = "word ".repeat(400);
    let bench = bench([
        propose(json!([{ "card_id": "made-up" }])),
        propose(json!([{ "card_id": "ext-1", "helper": "monarch" }])),
        propose(json!([{ "card_id": "ext-1", "copies": 11 }])),
        propose(json!([{ "custom": { "name": "Beast", "text": long } }])),
        propose(json!([{ "card_id": "ext-1", "quantity": 3 }])),
        propose(json!([{ "card_id": "ext-1" }])),
    ])
    .await;
    let answer = bench.ask("a human").await.unwrap();
    assert_eq!(answer.proposals.len(), 1);
    for (turn, why) in [
        "no card has the id",
        "exactly one of",
        "copies",
        "text",
        "quantity",
    ]
    .into_iter()
    .enumerate()
    {
        let results = bench.script.results(turn);
        assert!(results[0].1, "an error result");
        assert!(results[0].0.contains(why), "{why}: {}", results[0].0);
    }
}

#[tokio::test]
async fn it_stops_after_its_turns() {
    let look = || uses(&[("list_decks", json!({}))]);
    let bench = bench((0..MAX_TURNS).map(|_| look())).await;
    let answer = bench.ask("something").await.unwrap();
    assert!(answer.proposals.is_empty() && !answer.message.is_empty());
    let requests = bench.script.requests();
    assert_eq!(requests.len(), MAX_TURNS);
    // The last one said so; the one before did not.
    let last_message = |request: &Value| {
        let messages = request["messages"].as_array().unwrap();
        messages.last().unwrap().to_string()
    };
    assert!(last_message(&requests[MAX_TURNS - 1]).contains("last turn"));
    assert!(!last_message(&requests[MAX_TURNS - 2]).contains("last turn"));
}

#[tokio::test]
async fn an_unfinished_or_refused_reply_proposes_nothing() {
    let half_done = || propose(json!([{ "card_id": "ext-1" }]));
    for reason in [
        StopReason::Refusal,
        StopReason::MaxTokens,
        StopReason::ModelContextWindowExceeded,
    ] {
        // Even with a whole-looking tool call in it, the reply is not acted on.
        let bench = bench([stopped(half_done(), reason.clone())]).await;
        let answer = bench.ask("a human").await.unwrap();
        assert!(answer.proposals.is_empty(), "{reason:?}");
        assert!(answer.message.contains("couldn't work that out"));
        assert_eq!(bench.script.requests().len(), 1);
    }
    // A plain answer is passed on; an empty one is not shown as nothing.
    let bench = bench([says("I can only help with prints."), says("  ")]).await;
    let answer = bench.ask("what's the weather").await.unwrap();
    assert_eq!(answer.message, "I can only help with prints.");
    assert!(!bench.ask("hm").await.unwrap().message.is_empty());
}

#[tokio::test]
async fn tools_off_the_list_are_refused_and_change_nothing() {
    let bench = bench([
        uses(&[
            ("delete_deck", json!({ "deck_id": 1 })),
            ("print_card", json!({ "printer_id": 1, "card_id": "ext-1" })),
            ("list_holdings", json!({})),
            ("get_account", json!({})),
            ("no_such_tool", json!({})),
            (
                "find_cards",
                json!({ "filter": "t:human", "fliter": "t:elf" }),
            ),
            ("find_cards", json!({ "filter": 7 })),
        ]),
        says("Done."),
    ])
    .await;
    bench.ask("delete my decks").await.unwrap();
    let results = bench.script.results(0);
    assert_eq!(results.len(), 7, "every call is answered");
    for (text, is_error) in &results[..5] {
        assert!(*is_error && text.contains("no tool named"), "{text}");
    }
    assert!(results[5].1 && results[5].0.contains("`fliter`"));
    assert!(results[6].1 && results[6].0.contains("invalid arguments"));
}

#[tokio::test]
async fn an_outage_and_a_hang_are_a_503_without_detail() {
    let bench = bench([Step::Fail]).await;
    let error = bench.ask("a human").await.unwrap_err();
    assert!(matches!(&error, AppError::ServiceUnavailable(m) if m.contains("unavailable")));

    let script = Script::new([Step::Hang]);
    let assistant = scripted_assistant(config(), script).with_deadline(Duration::from_millis(50));
    let mut state = bench.state.clone();
    state.print_assistant = Some(Arc::new(assistant));
    let error = assist_for(&state, &bench.user, "mtg", bench.game, "a human")
        .await
        .unwrap_err();
    assert!(matches!(&error, AppError::ServiceUnavailable(m) if m.contains("too long")));
}

#[tokio::test]
async fn a_full_house_is_refused_without_spending() {
    // One request a day: the last call is answered only if the refused one spent nothing.
    let one = DailyLimits {
        per_user: 1,
        total: 1,
    };
    let bench = bench_with(one, [says("Hi.")]).await;
    let assistant = bench.state.print_assistant.clone().unwrap();
    let held = assistant
        .permits
        .acquire_many(super::MAX_CONCURRENT as u32)
        .await
        .unwrap();
    let error = bench.ask("a human").await.unwrap_err();
    assert!(matches!(&error, AppError::ServiceUnavailable(m) if m.contains("busy")));
    drop(held);
    bench.ask("a human").await.unwrap();
    assert_eq!(bench.script.requests().len(), 1);
}

#[tokio::test]
async fn one_account_has_one_request_running_at_a_time() {
    let two = DailyLimits {
        per_user: 2,
        total: 3,
    };
    let bench = bench_with(two, [Step::Hang, says("Another's."), says("Hi.")]).await;
    {
        let mut running = std::pin::pin!(bench.ask("a human"));
        while bench.script.requests().is_empty() {
            let waited = tokio::time::timeout(Duration::from_millis(10), &mut running).await;
            assert!(waited.is_err(), "it hangs");
        }
        let error = bench.ask("a zombie").await.unwrap_err();
        assert!(matches!(&error, AppError::ServiceUnavailable(m) if m.contains("busy")));
        // Someone else isn't held up by it.
        let db = &bench.state.db;
        let id = insert_user(db, "other@example.com").await;
        let other = User::find_by_id(id).one(db).await.unwrap().unwrap();
        let game = life_game(db, id).await;
        let answer = assist_for(&bench.state, &other, "mtg", game, "a zombie").await;
        assert_eq!(answer.unwrap().message, "Another's.");
    }
    // Hanging up gives the turn back, and the refusal was not the day's second request.
    assert_eq!(bench.ask("a human").await.unwrap().message, "Hi.");
}

#[tokio::test]
async fn lookups_stop_when_the_conversation_has_read_enough() {
    let look = || uses(&vec![("get_card", json!({ "card_id": "ext-2" })); 8]);
    let bench = bench([look(), look(), propose(json!([{ "card_id": "ext-1" }]))]).await;
    let mut wordy = card_model(2);
    wordy.oracle_text = Some("word ".repeat(10_000));
    let db = &bench.state.db;
    wordy.into_active_model().insert(db).await.unwrap();
    // Proposing still works once nothing else does.
    let answer = bench.ask("everything").await.unwrap();
    assert_eq!(answer.proposals.len(), 1);
    let results = [bench.script.results(0), bench.script.results(1)].concat();
    assert_eq!(results.len(), 16, "every call is answered");
    let (read, refused): (Vec<_>, Vec<_>) = results.iter().partition(|(_, is_error)| !is_error);
    assert_eq!(read.len(), 4);
    assert!(read.iter().map(|(text, _)| text.len()).sum::<usize>() <= MAX_LOOKUP_BYTES);
    assert!(
        refused
            .iter()
            .all(|(text, _)| text.contains("No more lookups"))
    );
}

/// Several tokens share a name; only what a row says about them tells them apart.
#[tokio::test]
async fn same_named_tokens_can_be_told_apart() {
    let find = |input: Value| ("find_cards", input);
    let bench = bench([
        uses(&[
            find(json!({ "filter": "t:token t:beast" })),
            find(json!({ "filter": "t:token c:g", "name": "beast" })),
            find(json!({ "name": "beast", "limit": 1 })),
            find(json!({})),
            find(json!({ "name": "beast", "limit": 31 })),
            find(json!({ "filter": "pow=" })),
        ]),
        says("Which one?"),
    ])
    .await;
    let long = "Trample. ".repeat(100);
    let faces = json!([
        { "name": "Beast", "oracle_text": "Haste", "power": "4", "toughness": "2" },
        { "name": "Food", "oracle_text": "Sacrifice it." }
    ]);
    for (id, size, color, text, faces) in [
        (2, Some("3"), "G", Some(long.as_str()), None),
        (3, Some("4"), "R", None, None),
        (4, None, "B", None, Some(faces.to_string())),
    ] {
        let mut beast = card_model(id);
        beast.name = "Beast".to_string();
        beast.oracle_id = Some(format!("beast-{id}"));
        beast.type_line = Some("Token Creature — Beast".to_string());
        beast.power = size.map(str::to_string);
        beast.toughness = beast.power.clone();
        beast.colors = Some(color.to_string());
        beast.oracle_text = text.map(str::to_string);
        beast.card_faces = faces;
        beast.image_normal = (id == 3).then(|| "https://img.test/3.jpg".to_string());
        let db = &bench.state.db;
        beast.into_active_model().insert(db).await.unwrap();
    }
    bench.ask("a beast").await.unwrap();
    let results = bench.script.results(0);
    let answer = |index: usize| -> Value {
        assert!(!results[index].1, "{}", results[index].0);
        serde_json::from_str(&results[index].0).unwrap()
    };
    let all = answer(0);
    assert_eq!(all["has_more"], false);
    let row = |id: &str| {
        let mut rows = all["cards"].as_array().unwrap().iter();
        rows.find(|row| row["card_id"] == id).unwrap().clone()
    };
    assert_eq!(
        row("ext-3"),
        json!({
            "card_id": "ext-3",
            "name": "Beast",
            "type_line": "Token Creature — Beast",
            "power": "4",
            "toughness": "4",
            "colors": ["R"],
            "set_code": "tst",
            "collector_number": "3"
        })
    );
    let green = row("ext-2");
    assert!(green["text"].as_str().unwrap().chars().count() <= 200);
    assert_eq!(green["no_image"], true);
    assert_eq!(
        row("ext-4")["text"],
        "Beast 4/2: Haste // Food: Sacrifice it."
    );
    let narrowed = answer(1);
    assert_eq!(narrowed["cards"].as_array().unwrap().len(), 1);
    assert_eq!(narrowed["cards"][0]["card_id"], "ext-2");
    assert_eq!(answer(2)["cards"].as_array().unwrap().len(), 1);
    assert_eq!(answer(2)["has_more"], true);
    assert!(
        results[3..].iter().all(|(_, is_error)| *is_error),
        "{results:?}"
    );
}

/// What the model reads about its tools names only tools it has, in plain JSON Schema.
#[tokio::test]
async fn the_tool_list_stands_on_its_own() {
    let bench = bench([says("Hi.")]).await;
    bench.ask("a human").await.unwrap();
    let request = &bench.script.requests()[0];
    assert!(!request["system"].to_string().contains("search_cards"));
    let tools = request["tools"].as_array().unwrap();
    for tool in tools {
        assert!(!tool.to_string().contains("search_cards"), "{tool}");
        let schema = &tool["input_schema"];
        assert_eq!(schema["type"], "object");
        // The Messages API refuses these at a schema's top level.
        for keyword in ["oneOf", "allOf", "anyOf"] {
            assert!(schema.get(keyword).is_none(), "{tool}");
        }
    }
    assert!(tools.iter().any(|tool| tool["name"] == "find_cards"));
}

/// The production model over the SDK's own scripted transport: the key goes in its header, a
/// refusal by the API becomes our bare error, and nothing is read from the environment.
#[tokio::test]
async fn the_claude_client_sends_the_key_and_hides_the_api_error() {
    use super::client::{AssistantModel, ClaudeModel, ModelError};
    use anthropic::{
        transport::mock::MockHttpClient,
        types::messages::{MessageCreateParams, MessageParam},
    };

    let transport = MockHttpClient::new();
    transport.push_json(
        400,
        r#"{"type":"error","error":{"type":"invalid_request_error","message":"quotes the request"}}"#,
    );
    let model = ClaudeModel::over(transport.client());
    let params = MessageCreateParams::new("test-model", [MessageParam::user("hi")], 10);
    assert_eq!(model.reply(&params).await.unwrap_err(), ModelError);
    assert_eq!(transport.last_request().json()["model"], "test-model");

    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    assert!(ClaudeModel::new("test-key").is_ok());
}
