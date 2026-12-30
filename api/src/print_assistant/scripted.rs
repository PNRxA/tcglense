//! A stand-in for Claude in tests: replies played back in order, every request kept.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use anthropic::types::messages::{Message, MessageCreateParams, StopReason, ToolUseBlockParam};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::client::{AssistantModel, ModelError};

/// What the model does next.
pub(crate) enum Step {
    Reply(Box<Message>),
    /// The API is down.
    Fail,
    /// It never answers.
    Hang,
}

#[derive(Default)]
pub(crate) struct Script {
    steps: Mutex<VecDeque<Step>>,
    requests: Mutex<Vec<Value>>,
}

impl Script {
    pub(crate) fn new(steps: impl IntoIterator<Item = Step>) -> Arc<Self> {
        Arc::new(Self {
            steps: Mutex::new(steps.into_iter().collect()),
            requests: Mutex::default(),
        })
    }

    pub(crate) fn push(&self, step: Step) {
        self.steps.lock().unwrap().push_back(step);
    }

    /// Every request body the model was sent.
    pub(crate) fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }

    /// The tool results answered to the model's `turn`th reply (from 0): `(text, is_error)`.
    pub(crate) fn results(&self, turn: usize) -> Vec<(String, bool)> {
        let requests = self.requests();
        let last = requests[turn + 1]["messages"].as_array().unwrap().last();
        last.unwrap()["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|block| block["type"] == "tool_result")
            .map(|block| {
                let content = &block["content"];
                let text = match content.as_str() {
                    Some(text) => text.to_string(),
                    None => content[0]["text"].as_str().unwrap().to_string(),
                };
                (text, block["is_error"] == json!(true))
            })
            .collect()
    }
}

impl AssistantModel for Script {
    fn reply<'a>(
        &'a self,
        params: &'a MessageCreateParams,
    ) -> BoxFuture<'a, Result<Message, ModelError>> {
        self.requests
            .lock()
            .unwrap()
            .push(serde_json::to_value(params).expect("a request serialises"));
        let step = self.steps.lock().unwrap().pop_front();
        Box::pin(async move {
            match step.expect("the script ran out of replies") {
                Step::Reply(message) => Ok(*message),
                Step::Fail => Err(ModelError),
                Step::Hang => std::future::pending().await,
            }
        })
    }
}

/// A reply calling `tools`, in order.
pub(crate) fn uses(tools: &[(&str, Value)]) -> Step {
    let calls: Vec<ToolUseBlockParam> = tools
        .iter()
        .enumerate()
        .map(|(index, (name, input))| {
            ToolUseBlockParam::builder()
                .id(format!("toolu_{index}"))
                .name(*name)
                .input(input.clone())
                .build()
        })
        .collect();
    Step::Reply(Box::new(Message::mock(calls)))
}

/// A reply in words.
pub(crate) fn says(text: &str) -> Step {
    Step::Reply(Box::new(Message::mock(text)))
}

/// A reply that ended for `reason`.
pub(crate) fn stopped(mut step: Step, reason: StopReason) -> Step {
    if let Step::Reply(message) = &mut step {
        message.stop_reason = Some(reason);
    }
    step
}
