//! The MCP tools, one file per family. Each exposes its input type (deserialised from the
//! call's `arguments`, with a JSON Schema derived from it), its [`rmcp::model::Tool`]
//! definition and a `run` function over the in-process cores the REST handlers use.
//!
//! A tool returns `Result<impl Serialize, ToolFailure>`: the `Ok` value becomes the
//! result's `structuredContent` (plus a text block with the same JSON); a [`ToolFailure`]
//! becomes a result with `isError: true` and the message, which the assistant can read and
//! act on. JSON-RPC errors are reserved for a call the server cannot route or whose
//! arguments do not deserialise (`-32602`, in `server.rs`).

pub mod adjust;
pub mod art_tags;
pub mod holdings;
pub mod keywords;
pub mod life;
pub mod printings;
pub mod releases;
pub mod search;

use std::sync::Arc;

use rmcp::model::{JsonObject, ToolAnnotations};
use rmcp::schemars::JsonSchema;

use crate::catalog;
use crate::error::AppError;
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::auth::McpPrincipal;
use super::dto::Links;

/// The game a tool works on when the call names none.
pub const DEFAULT_GAME: &str = "mtg";

/// What every tool call runs with.
pub struct ToolContext<'a> {
    pub state: &'a AppState,
    pub principal: &'a McpPrincipal,
    pub links: &'a Links,
}

/// A tool-level failure: reported to the assistant as `isError: true` with this message.
#[derive(Debug)]
pub struct ToolFailure(pub String);

impl ToolFailure {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl From<AppError> for ToolFailure {
    fn from(error: AppError) -> Self {
        Self(app_error_message(&error))
    }
}

/// The message an [`AppError`] reports to the assistant. An internal failure is logged
/// here and reported generically (its detail never leaves the server).
pub fn app_error_message(error: &AppError) -> String {
    if let AppError::Internal(detail) = error {
        tracing::error!(%detail, "MCP tool call failed");
    }
    error.to_string()
}

/// Resolve the optional `game` argument (default [`DEFAULT_GAME`]) to a known game slug.
pub fn resolve_game(game: Option<&str>) -> Result<String, ToolFailure> {
    let game = game
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .unwrap_or(DEFAULT_GAME);
    require_game(game).map_err(|_| {
        let known: Vec<&str> = catalog::GAMES.iter().map(|g| g.id).collect();
        ToolFailure::new(format!(
            "unknown game '{game}'; supported games: {}",
            known.join(", ")
        ))
    })?;
    Ok(game.to_string())
}

/// The JSON Schema of a tool's input type (draft 2020-12, as the MCP spec requires).
pub fn input_schema<T: JsonSchema + 'static>() -> Arc<JsonObject> {
    rmcp::handler::server::common::schema_for_type::<T>()
}

/// Annotations for a read-only tool over the closed catalog / the user's own data.
pub fn read_only(title: &str) -> ToolAnnotations {
    ToolAnnotations::with_title(title)
        .read_only(true)
        .open_world(false)
}

/// Annotations for a write tool. Writes apply deltas, so a repeat is never a no-op
/// (`idempotentHint: false`).
pub fn write(title: &str, destructive: bool) -> ToolAnnotations {
    ToolAnnotations::with_title(title)
        .read_only(false)
        .destructive(destructive)
        .idempotent(false)
        .open_world(false)
}
