//! The seam to Claude: one call of the Messages API behind a trait, so the loop is tested with
//! scripted replies and no network.

use std::time::Duration;

use anthropic::{
    CallError, Client,
    types::messages::{Message, MessageCreateParams},
};
use futures_util::future::BoxFuture;

/// One attempt's cap; the loop's own deadline bounds them all together.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The model could not be reached or refused the call. Carries nothing: the detail is logged
/// where it happens (status and request id only) and never shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelError;

pub trait AssistantModel: Send + Sync {
    /// Send the conversation and return the model's next message.
    fn reply<'a>(
        &'a self,
        params: &'a MessageCreateParams,
    ) -> BoxFuture<'a, Result<Message, ModelError>>;
}

/// Claude, through Anthropic's SDK.
pub struct ClaudeModel {
    client: Client,
}

impl ClaudeModel {
    pub fn new(api_key: &str) -> Result<Self, String> {
        // The builder reads nothing from the environment, so the key and the endpoint are
        // exactly the configured ones.
        let client = Client::builder()
            .api_key(api_key)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(CALL_TIMEOUT)
            .max_retries(1)
            .build()
            .map_err(|err| format!("failed to build the Anthropic client: {err}"))?;
        Ok(Self { client })
    }

    #[cfg(test)]
    pub fn over(client: Client) -> Self {
        Self { client }
    }
}

impl AssistantModel for ClaudeModel {
    fn reply<'a>(
        &'a self,
        params: &'a MessageCreateParams,
    ) -> BoxFuture<'a, Result<Message, ModelError>> {
        Box::pin(async move {
            self.client
                .messages()
                .create(params)
                .await
                .map_err(|err| report(&err))
        })
    }
}

/// Log a failed call. Never the error's own text: an API error can quote the request, which
/// holds what the person typed.
fn report(err: &CallError) -> ModelError {
    match err {
        CallError::Api(api) => tracing::warn!(
            status = api.status().as_u16(),
            kind = ?api.kind(),
            request_id = api.request_id().unwrap_or("-"),
            "print assistant: Claude refused the call"
        ),
        CallError::Timeout(_) => tracing::warn!("print assistant: the call to Claude timed out"),
        CallError::Connection(_) => {
            tracing::warn!("print assistant: could not reach the Claude API");
        }
        _ => tracing::warn!("print assistant: the call to Claude failed"),
    }
    ModelError
}
