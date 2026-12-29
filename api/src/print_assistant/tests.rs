//! The assistant's loop and tools over a scripted model: no network, a real (in-memory)
//! database.

use std::{sync::Arc, time::Duration};

use anthropic::types::messages::{Message, StopReason};
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, IntoActiveModel};
use serde_json::{Value, json};

use super::{
    AssistAnswer, AssistRequest, PrintAssistant, Proposal, assist_for,
    run_loop::MAX_TURNS,
    scripted::{Script, Step, says, stopped, uses},
    settings::{DailyLimits, PrintAssistantConfig},
};
use crate::{
    entities::{prelude::User, user},
    error::AppError,
    state::AppState,
    test_support::{card_model, insert_user, migrated_memory_db, test_config},
};

pub(super) fn config() -> PrintAssistantConfig {
    PrintAssistantConfig {
        api_key: "test-key".to_string(),
        model: "test-model".to_string(),
        limits: DailyLimits {
            per_user: 1_000,
            total: 1_000,
        },
        voice: None,
    }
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
    script: Arc<Script>,
}

/// One user, one Human token (`ext-1`) and a model that plays back `steps`.
async fn bench(steps: impl IntoIterator<Item = Step>) -> Bench {
    let db = migrated_memory_db().await;
    let id = insert_user(&db, "player@example.com").await;
    let mut token = card_model(1);
    token.name = "Human".to_string();
    token.type_line = Some("Token Creature — Human".to_string());
    token.into_active_model().insert(&db).await.unwrap();
    let user = User::find_by_id(id).one(&db).await.unwrap().unwrap();
    let script = Script::new(steps);
    let assistant = PrintAssistant::with_parts(config(), script.clone(), None);
    Bench {
        state: state_over(db, Some(assistant)),
        user,
        script,
    }
}

impl Bench {
    async fn ask(&self, request: &str) -> Result<AssistAnswer, AppError> {
        let request = AssistRequest {
            request: request.to_string(),
            game: None,
            life_session_id: None,
        };
        assist_for(&self.state, &self.user, request).await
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
        uses(&[("search_cards", json!({ "filter": "t:token t:human" }))]),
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
                "search_cards",
                json!({ "filter": "t:human", "fliter": "t:elf" }),
            ),
            ("search_cards", json!({ "filter": 7 })),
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
    let assistant =
        PrintAssistant::with_parts(config(), script, None).with_deadline(Duration::from_millis(50));
    let mut state = bench.state.clone();
    state.print_assistant = Some(Arc::new(assistant));
    let request = AssistRequest {
        request: "a human".to_string(),
        game: None,
        life_session_id: None,
    };
    let error = assist_for(&state, &bench.user, request).await.unwrap_err();
    assert!(matches!(&error, AppError::ServiceUnavailable(m) if m.contains("too long")));
}

#[tokio::test]
async fn a_full_house_is_refused_without_spending() {
    let bench = bench([says("Hi.")]).await;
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
