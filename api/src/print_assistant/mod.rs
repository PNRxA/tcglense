//! The **print assistant**: what someone at the table says to their paired life counter — "two
//! treasures", "a random human token", "the zombie token my commander makes" — turned into
//! prints to confirm. Claude works in a small server-side tool loop over the same lookups the
//! MCP server offers, then **proposes**; the person confirms on the counter. Nothing in here can
//! print, or change anything at all.
//!
//! * [`assist_for`] / [`voice::transcribe_for`] — the two cores, free of HTTP types. A paired
//!   life counter's voice routes (`life_devices::voice`) are their only caller.
//! * [`run_loop`] — the bounded loop over one conversation: turns, deadline, stop reasons.
//! * [`tools`] — what the model may call: an allowlist of the MCP server's read tools, run
//!   in-process through its own dispatch, plus four tools of our own.
//! * [`prompt`] — the system prompt, and the person's request as delimited data.
//! * [`seats`] — the life-counter game a request is made at.
//! * [`client`] — the seam to Claude (a trait, so tests script the replies).
//! * [`voice`] — speech to text (ElevenLabs), only ever answering text.
//! * [`limits`] — the spend caps in front of both paid services.
//! * [`settings`] — the environment, resolved and checked at boot.
//!
//! On iff `PRINT_ASSISTANT_ENABLED`, which needs everything a spoken print does (printers,
//! life-counter devices, both services' keys and a model). Neither the request, the transcript,
//! the audio nor a key is ever logged.

pub mod client;
mod limits;
mod prompt;
mod run_loop;
mod seats;
pub mod settings;
mod tools;
pub mod voice;

#[cfg(test)]
pub(crate) mod scripted;
#[cfg(test)]
mod tests;

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use tokio::sync::Semaphore;

use crate::{
    entities::user,
    error::AppError,
    handlers::{printers::dto::SlipRequest, shared::CardResponse},
    ratelimit::SpendPool,
    state::AppState,
    text::is_stripped_from_display,
};

use client::{AssistantModel, ClaudeModel};
use settings::PrintAssistantConfig;
use voice::SpeechToText;

/// Longest request, in characters (after cleaning).
pub const MAX_REQUEST_CHARS: usize = 500;
/// Most prints one answer proposes.
pub const MAX_PROPOSALS: usize = 5;

/// Requests worked on at once in this process; one more is refused, not queued.
const MAX_CONCURRENT: usize = 8;
/// How long one request may take, model and lookups together.
const DEADLINE: Duration = Duration::from_secs(45);

/// The running assistant: the paid clients and what bounds them. `None` in
/// [`AppState::print_assistant`] while the feature is off.
pub struct PrintAssistant {
    pub(crate) config: PrintAssistantConfig,
    model: Arc<dyn AssistantModel>,
    speech: SpeechToText,
    permits: Semaphore,
    /// Who has a request being worked on: one each, so no account can hold every permit.
    asking: Mutex<HashSet<i32>>,
    deadline: Duration,
}

impl PrintAssistant {
    /// The production wiring. `Err` (a client that can't be built) fails the boot.
    pub fn from_config(
        config: &PrintAssistantConfig,
        http: reqwest::Client,
    ) -> Result<Self, String> {
        let model = ClaudeModel::new(&config.api_key)?;
        let speech = SpeechToText::new(&config.voice, http, voice::ENDPOINT.to_string());
        Ok(Self::with_parts(config.clone(), Arc::new(model), speech))
    }

    pub(crate) fn with_parts(
        config: PrintAssistantConfig,
        model: Arc<dyn AssistantModel>,
        speech: SpeechToText,
    ) -> Self {
        Self {
            config,
            model,
            speech,
            permits: Semaphore::new(MAX_CONCURRENT),
            asking: Mutex::default(),
            deadline: DEADLINE,
        }
    }

    /// Take `user_id`'s one turn, given back when the guard drops — however the request ends,
    /// a client that hung up included. `None` while they already have one.
    fn turn_of(&self, user_id: i32) -> Option<Turn<'_>> {
        let mut asking = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
        // Only a turn really taken makes a guard: dropping one gives the turn back.
        asking.insert(user_id).then(|| Turn {
            asking: &self.asking,
            user_id,
        })
    }

    #[cfg(test)]
    pub(crate) fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }
}

/// One account's running request.
struct Turn<'a> {
    asking: &'a Mutex<HashSet<i32>>,
    user_id: i32,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut asking = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
        asking.remove(&self.user_id);
    }
}

/// One proposed print. Nothing has been printed.
#[derive(Debug, Clone)]
pub enum Proposal {
    /// A catalog card, for `printers::print::render_card_for`.
    Card {
        card: Box<CardResponse>,
        copies: i32,
    },
    /// A slip, already validated, for `printers::print::render_slip_for`.
    Slip {
        slip: Box<SlipRequest>,
        title: String,
        /// The card whose art it prints.
        art: Option<crate::printers::print::ArtLabel>,
        copies: i32,
    },
}

#[derive(Debug, Clone)]
pub struct AssistAnswer {
    /// A sentence for the person.
    pub message: String,
    /// At most [`MAX_PROPOSALS`]; empty when nothing suitable was found.
    pub proposals: Vec<Proposal>,
}

impl AssistAnswer {
    fn message(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            proposals: Vec::new(),
        }
    }
}

fn off() -> AppError {
    AppError::NotFound("the print assistant is not enabled".to_string())
}

fn busy() -> AppError {
    AppError::ServiceUnavailable(
        "the print assistant is busy right now; try again in a moment".to_string(),
    )
}

/// `text` as one line of plain characters: control and bidi controls dropped (a line break
/// becomes a space) and runs of whitespace folded.
pub(crate) fn clean(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !is_stripped_from_display(*c))
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Answer one request `user` made at their life-counter game `session_id` (of `game`), whose
/// seats give it context: the shape, a free slot, the spend caps, then — and only then — the
/// database and the model.
pub async fn assist_for(
    state: &AppState,
    user: &user::Model,
    game: &str,
    session_id: i32,
    request: &str,
) -> Result<AssistAnswer, AppError> {
    let assistant = state.print_assistant.as_ref().ok_or_else(off)?;
    let text = clean(request);
    if text.is_empty() || text.chars().count() > MAX_REQUEST_CHARS {
        return Err(AppError::Validation(format!(
            "request must be 1 to {MAX_REQUEST_CHARS} characters"
        )));
    }
    // A refusal here costs nobody a request, so both come before the charge.
    let _turn = assistant.turn_of(user.id).ok_or_else(busy)?;
    let _permit = assistant.permits.try_acquire().map_err(|_| busy())?;
    limits::charge(state, SpendPool::Assist, user.id, assistant.config.limits).await?;
    let seats = seats::load(state, user.id, game, session_id).await?;
    let toolbox = tools::Toolbox::new(state, user, game);
    let conversation = run_loop::run(
        assistant.model.as_ref(),
        &assistant.config.model,
        &toolbox,
        prompt::user_message(&text, &seats),
    );
    match tokio::time::timeout(assistant.deadline, conversation).await {
        Ok(answer) => answer,
        Err(_) => {
            tracing::warn!("print assistant request hit its deadline");
            Err(AppError::ServiceUnavailable(
                "that took too long to work out; try again, or ask for it more simply".to_string(),
            ))
        }
    }
}
