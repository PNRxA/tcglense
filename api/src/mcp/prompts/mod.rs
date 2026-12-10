//! MCP prompts: six static, canned workflows over the server's own tools (`prompts/list`,
//! `prompts/get`). A prompt is text only — rendering one reads no user data and touches no
//! database; the endpoint's authentication still runs first, like every other method.
//!
//! The registry ([`PROMPTS`]) holds each prompt's name, title, description and arguments;
//! [`workflows`] holds the text. Arguments are user text interpolated as **data**: each is
//! sanitised ([`sanitize_argument`] — whitespace to a plain space; control, bidi and tag
//! characters out; trimmed), capped at
//! [`MAX_ARGUMENT_CHARS`], and shown only as a quoted JSON string. A call naming an unknown
//! prompt, missing a required argument, passing an argument the prompt does not take (MCP
//! clients build arguments from the listed metadata, so an extra one is a client error, not
//! something to drop silently), a non-string value or an over-long one is a JSON-RPC
//! invalid-params error (`-32602`).

pub mod workflows;

use std::collections::HashMap;

use rmcp::{
    ErrorData,
    model::{
        GetPromptRequestParams, GetPromptResult, JsonObject, ListPromptsResult, Prompt,
        PromptArgument, PromptMessage, Role,
    },
};
use serde_json::Value;

use crate::text::is_stripped_from_display;

/// Longest prompt argument, in characters, after sanitising. Room for a deck or precon name
/// (decks cap names well below this) or a budget phrase.
pub const MAX_ARGUMENT_CHARS: usize = 200;

/// One argument a prompt takes.
struct ArgSpec {
    name: &'static str,
    description: &'static str,
    required: bool,
}

/// One prompt: its listing metadata and its renderer.
struct PromptSpec {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    arguments: &'static [ArgSpec],
    render: fn(&Args) -> String,
}

const DECK_ARG: ArgSpec = ArgSpec {
    name: "deck",
    description: "Which of your decks: its name (or part of it) or its deck_id.",
    required: true,
};

const BUDGET_ARG: ArgSpec = ArgSpec {
    name: "budget",
    description: "How much you want to spend, e.g. \"$50\" (optional; asked for when omitted).",
    required: false,
};

/// Every prompt, in a fixed order.
const PROMPTS: &[PromptSpec] = &[
    PromptSpec {
        name: "upgrade_precon",
        title: "Upgrade a precon",
        description: "Find a preconstructed deck, analyse it, propose upgrades within a budget, \
                      then — with your confirmation — copy it into a deck of yours, apply the \
                      swaps and price what is left to buy.",
        arguments: &[
            ArgSpec {
                name: "precon",
                description: "The precon's name (or part of it) or its set.",
                required: true,
            },
            BUDGET_ARG,
        ],
        render: workflows::upgrade_precon,
    },
    PromptSpec {
        name: "tune_mana_base",
        title: "Tune a mana base",
        description: "Check one of your decks' mana and stats, then propose land-count and \
                      colour-source changes and — with your confirmation — make them.",
        arguments: &[DECK_ARG],
        render: workflows::tune_mana_base,
    },
    PromptSpec {
        name: "review_deck",
        title: "Review a deck",
        description: "Review one of your decks: legality, roles, Commander bracket and combos, \
                      with each analysis's caveats. Changes nothing.",
        arguments: &[DECK_ARG],
        render: workflows::review_deck,
    },
    PromptSpec {
        name: "budget_deck",
        title: "Make a deck cheaper",
        description: "Price one of your decks, then propose cheaper printings and stand-ins \
                      and — with your confirmation — swap them in.",
        arguments: &[DECK_ARG, BUDGET_ARG],
        render: workflows::budget_deck,
    },
    PromptSpec {
        name: "finish_deck",
        title: "Finish a deck",
        description: "List the cards one of your decks still needs beyond your collection and \
                      turn them into a buy list. Changes nothing.",
        arguments: &[DECK_ARG],
        render: workflows::finish_deck,
    },
    PromptSpec {
        name: "game_night",
        title: "Game night",
        description: "Find the game being played on your life counter, or start one, and keep \
                      its life totals as you call them out.",
        arguments: &[],
        render: workflows::game_night,
    },
];

/// A prompt's sanitised arguments, by name (absent when not given or blank).
pub struct Args(HashMap<&'static str, String>);

impl Args {
    /// The sanitised value of `name`, when given.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// The value of `name` as a quoted JSON string literal (quotes and backslashes escaped),
    /// so the user's text is visibly delimited and cannot close its own quotation. An absent
    /// value — never asked for by a renderer, which only quotes what it was given — is `""`.
    pub fn quoted(&self, name: &str) -> String {
        Value::String(self.get(name).unwrap_or_default().to_string()).to_string()
    }
}

/// Sanitise one argument: every Unicode whitespace character other than a plain space
/// (newline, tab, U+0085, U+2028/U+2029 line and paragraph separators, …) becomes a space —
/// one each, runs not collapsed — so nothing can open a new line; every other control
/// character, bidi control and Unicode tag character (U+E0000–U+E007F, which can carry
/// hidden ASCII) is dropped; then trimmed.
pub fn sanitize_argument(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter_map(|c| match c {
            c if c.is_whitespace() && c != ' ' => Some(' '),
            '\u{E0000}'..='\u{E007F}' => None,
            c if is_stripped_from_display(c) => None,
            c => Some(c),
        })
        .collect();
    cleaned.trim().to_string()
}

/// Validate a call's arguments against the prompt's: every key one it takes, every value a
/// string (or `null`, read as absent) of at most [`MAX_ARGUMENT_CHARS`] after sanitising,
/// every required one present and non-blank.
fn parse_arguments(spec: &PromptSpec, arguments: Option<JsonObject>) -> Result<Args, ErrorData> {
    let mut args = HashMap::new();
    for (key, value) in arguments.unwrap_or_default() {
        let Some(arg) = spec.arguments.iter().find(|a| a.name == key) else {
            let taken: Vec<&str> = spec.arguments.iter().map(|a| a.name).collect();
            return Err(ErrorData::invalid_params(
                format!(
                    "prompt {} takes no argument by that name; it takes: {}",
                    spec.name,
                    if taken.is_empty() {
                        "none".to_string()
                    } else {
                        taken.join(", ")
                    }
                ),
                None,
            ));
        };
        let raw = match value {
            Value::String(raw) => raw,
            Value::Null => continue,
            _ => {
                return Err(ErrorData::invalid_params(
                    format!("argument {} must be a string", arg.name),
                    None,
                ));
            }
        };
        let value = sanitize_argument(&raw);
        if value.chars().count() > MAX_ARGUMENT_CHARS {
            return Err(ErrorData::invalid_params(
                format!(
                    "argument {} must be at most {MAX_ARGUMENT_CHARS} characters",
                    arg.name
                ),
                None,
            ));
        }
        if !value.is_empty() {
            args.insert(arg.name, value);
        }
    }
    if let Some(missing) = spec
        .arguments
        .iter()
        .find(|a| a.required && !args.contains_key(a.name))
    {
        return Err(ErrorData::invalid_params(
            format!("missing required argument: {}", missing.name),
            None,
        ));
    }
    Ok(Args(args))
}

/// `prompts/list`: every prompt with its title, description and argument metadata.
pub fn list() -> ListPromptsResult {
    ListPromptsResult::with_all_items(
        PROMPTS
            .iter()
            .map(|spec| {
                let arguments = spec
                    .arguments
                    .iter()
                    .map(|arg| {
                        PromptArgument::new(arg.name)
                            .with_description(arg.description)
                            .with_required(arg.required)
                    })
                    .collect::<Vec<_>>();
                Prompt::new(
                    spec.name,
                    Some(spec.description),
                    (!arguments.is_empty()).then_some(arguments),
                )
                .with_title(spec.title)
            })
            .collect(),
    )
}

/// `prompts/get`: the named prompt rendered with the call's (validated) arguments, as one
/// user message.
pub fn get(request: GetPromptRequestParams) -> Result<GetPromptResult, ErrorData> {
    let Some(spec) = PROMPTS.iter().find(|p| p.name == request.name) else {
        let names: Vec<&str> = PROMPTS.iter().map(|p| p.name).collect();
        return Err(ErrorData::invalid_params(
            format!("unknown prompt; the prompts are: {}", names.join(", ")),
            None,
        ));
    };
    let args = parse_arguments(spec, request.arguments)?;
    Ok(GetPromptResult::new(vec![PromptMessage::new_text(
        Role::User,
        (spec.render)(&args),
    )])
    .with_description(spec.description))
}

#[cfg(test)]
mod tests;
