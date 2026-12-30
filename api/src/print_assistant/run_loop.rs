//! One conversation with the model: send, run the tools it asks for, send the results, until
//! it proposes prints, answers in words, or runs out of turns.
//!
//! Every way a turn can end is handled: only `tool_use` runs tools, and only a valid
//! `propose_prints` produces proposals. A refusal, a cut-off reply or a stop reason we don't
//! know ends in a friendly "couldn't work that out" — never in a guess at half a tool call.

use anthropic::types::messages::{
    CacheControl, ContentBlock, ContentBlockParam, EffortLevel, Message, MessageCreateParams,
    MessageParam, OutputConfig, StopReason, TextBlockParam,
};

use crate::error::AppError;

use super::{
    AssistAnswer, clean,
    client::AssistantModel,
    prompt,
    tools::{self, Outcome, Toolbox},
};

/// Most model calls for one request.
pub(super) const MAX_TURNS: usize = 6;
/// Most tool calls run from one reply; the rest are answered with an error.
const MAX_CALLS_PER_TURN: usize = 8;
/// Most bytes of tool results in one conversation: a lookup runs only while a whole result
/// still fits. Every turn sends all of them again, so without this one counted request could
/// cost what hundreds do.
pub(super) const MAX_LOOKUP_BYTES: usize = 96 * 1024;
const LOOKUPS_SPENT: &str = "No more lookups in this conversation: call propose_prints with \
     what you have, or answer in one short sentence.";
const MAX_TOKENS: i64 = 8_000;
/// Longest message shown to the person.
pub(super) const MAX_MESSAGE_CHARS: usize = 300;

const NOT_WORKED_OUT: &str =
    "I couldn't work that out. Try naming the token or card you want to print.";
const LAST_TURN: &str = "This is your last turn: call propose_prints now, or answer in one \
     short sentence.";

/// `text` as the one-line message the person sees.
pub(super) fn shown(text: &str) -> String {
    clean(text).chars().take(MAX_MESSAGE_CHARS).collect()
}

fn opening(
    model: &str,
    toolbox: &Toolbox,
    message: String,
) -> Result<MessageCreateParams, AppError> {
    Ok(
        MessageCreateParams::new(model, [MessageParam::user(message)], MAX_TOKENS)
            // Tools render before the system prompt, so this one breakpoint caches both.
            .system([TextBlockParam::new(prompt::SYSTEM).cache_control(CacheControl::ephemeral())])
            .tools(toolbox.definitions()?)
            .output_config(OutputConfig::new().effort(EffortLevel::Low)),
    )
}

pub(super) async fn run(
    model: &dyn AssistantModel,
    model_id: &str,
    toolbox: &Toolbox,
    message: String,
) -> Result<AssistAnswer, AppError> {
    let mut params = opening(model_id, toolbox, message)?;
    let mut looked_up = 0;
    for turn in 1..=MAX_TURNS {
        let reply = model.reply(&params).await.map_err(|_| {
            AppError::ServiceUnavailable(
                "the print assistant is unavailable right now; try again in a moment".to_string(),
            )
        })?;
        match &reply.stop_reason {
            Some(StopReason::ToolUse) => {}
            Some(StopReason::EndTurn) => {
                let said = shown(&reply.text());
                return Ok(AssistAnswer::message(if said.is_empty() {
                    NOT_WORKED_OUT.to_string()
                } else {
                    said
                }));
            }
            // The model wants to go on: hand its words back as they are.
            Some(StopReason::PauseTurn) => {
                params = params.add_message(echoable(reply));
                continue;
            }
            // A refusal, a cut-off reply (its last tool call may be half-written), or a reason
            // newer than this code.
            _ => return Ok(AssistAnswer::message(NOT_WORKED_OUT)),
        }
        let mut results: Vec<ContentBlockParam> = Vec::new();
        for (index, call) in reply.tool_uses().enumerate() {
            let outcome = if index >= MAX_CALLS_PER_TURN {
                Outcome::Error("Too many tool calls in one turn; this one was not run.".into())
            } else if call.name != tools::PROPOSE
                && looked_up + tools::MAX_RESULT_BYTES > MAX_LOOKUP_BYTES
            {
                Outcome::Error(LOOKUPS_SPENT.into())
            } else {
                toolbox.call(&call.name, &call.input).await
            };
            if let Outcome::Result(content) | Outcome::Error(content) = &outcome {
                looked_up += content.len();
            }
            results.push(match outcome {
                Outcome::Proposed(answer) => return Ok(answer),
                Outcome::Result(content) => call.result(content).into(),
                Outcome::Error(content) => call.error_result(content).into(),
            });
        }
        if results.is_empty() {
            return Ok(AssistAnswer::message(NOT_WORKED_OUT));
        }
        if turn + 1 == MAX_TURNS {
            results.push(TextBlockParam::new(LAST_TURN).into());
        }
        params = params
            .add_message(echoable(reply))
            .add_message(MessageParam::user(results));
    }
    Ok(AssistAnswer::message(NOT_WORKED_OUT))
}

/// The reply to send back: unchanged — thinking blocks included, which the API checks — but
/// for empty text blocks, which it refuses.
fn echoable(mut reply: Message) -> Message {
    reply
        .content
        .retain(|block| !matches!(block, ContentBlock::Text(text) if text.text.trim().is_empty()));
    reply
}
