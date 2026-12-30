//! What the model may call. An allowlist of the MCP server's **read** tools, with their own
//! definitions and through the server's own dispatch (its argument parsing, its deck seal, its
//! rate classes), run in-process as a principal that can never write; and four tools of our
//! own:
//!
//! * [`find`] — the catalog search, whose rows ([`row`]) tell same-named tokens apart;
//! * [`deck_tokens`] — the tokens one of the caller's decks, or one card, makes;
//! * [`random`] — a random draw, made by the server;
//! * [`propose`] — the prints to offer, which ends the conversation.
//!
//! A name off the list is an error the model reads, whatever tool it would be at the MCP
//! endpoint: nothing here changes data, prints, or reads the collection.

mod deck_tokens;
mod find;
mod propose;
mod random;
mod row;

use std::collections::BTreeSet;

use anthropic::types::messages::{Tool as ModelTool, ToolInputSchema, ToolUnion};
use rmcp::model::{CallToolRequestParams, JsonObject, Tool};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    entities::user,
    error::AppError,
    mcp::{
        auth::{CredentialKind, McpPrincipal},
        server::{TcgLenseMcp, declared_arguments},
        tools::{
            ToolFailure, art_tags, card_detail, decks, keywords, oracle_tags, printings, search,
        },
    },
    state::AppState,
};

use super::AssistAnswer;

/// The one tool that still runs when a conversation has used up its lookups.
pub(super) const PROPOSE: &str = propose::NAME;

/// The MCP server's tools the assistant is given. Reads only, and none that reads the
/// collection, sharing, alerts or the account (pinned by test).
pub(super) const MCP_TOOLS: &[&str] = &[
    card_detail::NAME,
    printings::NAME,
    decks::LIST_NAME,
    decks::GET_NAME,
    oracle_tags::NAME,
    art_tags::NAME,
    keywords::NAME,
];

/// Most bytes of one tool result: a decklist or a page of a search, not a whole set.
pub(super) const MAX_RESULT_BYTES: usize = 24 * 1024;
const CUT_NOTE: &str = "\n… (cut here: ask for less, or narrow the search)";

/// What a tool call came to.
#[derive(Debug)]
pub(super) enum Outcome {
    /// JSON for the model.
    Result(String),
    /// Something the model can read and correct.
    Error(String),
    /// Valid proposals: the conversation is over.
    Proposed(AssistAnswer),
}

/// The tools of one conversation, acting for one user in one game.
pub(super) struct Toolbox {
    state: AppState,
    server: TcgLenseMcp,
    principal: McpPrincipal,
    game: String,
}

/// Every tool the model is offered, the shared ones first.
fn offered() -> Vec<Tool> {
    crate::mcp::server::tool_list()
        .into_iter()
        .filter(|tool| MCP_TOOLS.contains(&tool.name.as_ref()))
        .chain([
            find::tool(),
            deck_tokens::tool(),
            random::tool(),
            propose::tool(),
        ])
        .collect()
}

impl Toolbox {
    pub(super) fn new(state: &AppState, user: &user::Model, game: &str) -> Self {
        Self {
            state: state.clone(),
            server: TcgLenseMcp::new(state.clone()),
            principal: McpPrincipal {
                user: user.clone(),
                can_write: false,
                via: CredentialKind::InApp,
            },
            game: game.to_string(),
        }
    }

    /// The tool list in the Messages API's shape.
    pub(super) fn definitions(&self) -> Result<Vec<ToolUnion>, AppError> {
        offered()
            .into_iter()
            .map(|tool| {
                // The shared tools' texts send their reader to the search this one stands in for.
                let ours = |text: &str| text.replace(search::NAME, find::NAME);
                let schema = ours(&Value::Object((*tool.input_schema).clone()).to_string());
                let schema = serde_json::from_str::<Value>(&schema)
                    .map_err(|err| err.to_string())
                    .and_then(|schema| {
                        ToolInputSchema::try_from(schema).map_err(|err| err.to_string())
                    })
                    .map_err(|err| AppError::Internal(format!("tool schema: {err}")))?;
                let definition = ModelTool::new(tool.name.to_string(), schema)
                    .description(ours(&tool.description.unwrap_or_default()));
                Ok(definition.into())
            })
            .collect()
    }

    /// Run one call.
    pub(super) async fn call(&self, name: &str, input: &Value) -> Outcome {
        let Some(tool) = offered().into_iter().find(|tool| tool.name == name) else {
            return Outcome::Error(format!("There is no tool named {name}."));
        };
        let arguments = match input {
            Value::Object(arguments) => arguments.clone(),
            Value::Null => JsonObject::default(),
            _ => return Outcome::Error("The input must be a JSON object.".to_string()),
        };
        // A misspelt argument would be dropped and the call would answer something else.
        if let Some(message) = undeclared(&arguments, &declared_arguments(&tool)) {
            return Outcome::Error(message);
        }
        let outcome = if name == propose::NAME {
            match parse(arguments) {
                Ok(input) => propose::run(&self.state, &self.game, input)
                    .await
                    .map(Outcome::Proposed),
                Err(failure) => Err(failure),
            }
        } else if name == find::NAME {
            match parse(arguments) {
                Ok(input) => find::run(&self.state, &self.game, input)
                    .await
                    .and_then(result),
                Err(failure) => Err(failure),
            }
        } else if name == random::NAME {
            match parse(arguments) {
                Ok(input) => random::run(&self.state, &self.game, input)
                    .await
                    .and_then(result),
                Err(failure) => Err(failure),
            }
        } else if name == deck_tokens::NAME {
            self.deck_tokens(arguments).await
        } else {
            return self.shared(name, arguments).await;
        };
        outcome.unwrap_or_else(|ToolFailure(message)| Outcome::Error(message))
    }

    async fn deck_tokens(&self, arguments: JsonObject) -> Result<Outcome, ToolFailure> {
        // The dispatch's own context, so a deck in play against the caller's assistant at the
        // online table is as sealed here as at the MCP endpoint.
        let ctx = self
            .server
            .sealed_context(&self.principal, Some(&arguments))
            .await?;
        result(deck_tokens::run(&ctx, &self.game, parse(arguments)?).await?)
    }

    /// One of the MCP server's tools, through its dispatch.
    async fn shared(&self, name: &str, arguments: JsonObject) -> Outcome {
        let request = CallToolRequestParams::new(name.to_string()).with_arguments(arguments);
        // Boxed: the dispatch's future holds the largest tool's.
        let answered = Box::pin(self.server.dispatch(request, &self.principal)).await;
        match answered {
            Err(error) => Outcome::Error(error.message.to_string()),
            Ok(answer) => {
                let failed = answer.is_error == Some(true);
                let text = match answer.structured_content {
                    Some(value) => value.to_string(),
                    None => answer
                        .content
                        .iter()
                        .filter_map(|block| block.as_text().map(|text| text.text.as_str()))
                        .collect::<Vec<_>>()
                        .join("\n"),
                };
                if failed {
                    Outcome::Error(bounded(text))
                } else {
                    Outcome::Result(bounded(text))
                }
            }
        }
    }
}

fn parse<T: DeserializeOwned>(arguments: JsonObject) -> Result<T, ToolFailure> {
    serde_json::from_value(Value::Object(arguments))
        .map_err(|err| ToolFailure::new(format!("invalid arguments: {err}")))
}

fn result<T: Serialize>(value: T) -> Result<Outcome, ToolFailure> {
    serde_json::to_string(&value)
        .map(|text| Outcome::Result(bounded(text)))
        .map_err(|err| ToolFailure::from(AppError::Internal(format!("serialize result: {err}"))))
}

fn undeclared(arguments: &JsonObject, declared: &BTreeSet<String>) -> Option<String> {
    let unknown: Vec<String> = arguments
        .keys()
        .filter(|key| !declared.contains(*key))
        .map(|key| format!("`{key}`"))
        .collect();
    (!unknown.is_empty()).then(|| {
        let known: Vec<&str> = declared.iter().map(String::as_str).collect();
        format!(
            "This tool does not take {}. Its arguments are: {}.",
            unknown.join(", "),
            known.join(", ")
        )
    })
}

/// `text` cut to [`MAX_RESULT_BYTES`] on a character boundary, saying so.
fn bounded(mut text: String) -> String {
    if text.len() > MAX_RESULT_BYTES {
        let mut end = MAX_RESULT_BYTES - CUT_NOTE.len();
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str(CUT_NOTE);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::server::{is_write_tool, tool_list};

    #[test]
    fn the_shared_tools_are_reads_that_exist() {
        let list = tool_list();
        for name in MCP_TOOLS {
            assert!(list.iter().any(|tool| tool.name == *name), "{name}");
            assert!(!is_write_tool(name), "{name} writes");
        }
        assert_eq!(offered().len(), MCP_TOOLS.len() + 4);
    }

    #[test]
    fn our_own_tool_names_are_not_mcp_tools() {
        for name in [find::NAME, deck_tokens::NAME, random::NAME, propose::NAME] {
            assert!(tool_list().iter().all(|tool| tool.name != name), "{name}");
        }
    }

    #[test]
    fn a_long_result_is_cut_on_a_character_and_says_so() {
        let text = "é".repeat(MAX_RESULT_BYTES);
        let cut = bounded(text);
        assert!(cut.len() <= MAX_RESULT_BYTES);
        assert!(cut.ends_with(CUT_NOTE));
        assert_eq!(bounded("short".to_string()), "short");
    }
}
