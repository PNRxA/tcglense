//! Authentication for the MCP endpoint: an axum middleware in front of the `rmcp` service.
//!
//! The endpoint accepts **delegated credentials only** — `Authorization: Bearer` carrying
//! either an OAuth access token whose grant is for the MCP resource (`tcgo_…`,
//! [`OAuthAudience::Mcp`]) or an API key (`tcgl_…`). A session JWT, an OAuth token approved
//! for the REST API resource, or anything unknown, expired or revoked is a `401` — and so is
//! a missing header. Every `401` carries the RFC 9728 challenge
//! (`WWW-Authenticate: Bearer resource_metadata="…", scope="read write"`), which is what
//! makes a hosted client (claude.ai, ChatGPT) start its OAuth flow; it is answered here,
//! before the SDK parses any JSON-RPC.
//!
//! On success the middleware inserts an [`McpPrincipal`] into the request extensions; the
//! SDK hands the request's `http::request::Parts` to every request handler (tool calls,
//! prompts and resources), and [`McpPrincipal::from_parts`] reads it back there.
//!
//! The per-user rate limiter runs first (layered outside this middleware) and has already
//! resolved a delegated credential — to its user, without stamping `last_used_at`, or to a
//! miss — and stashed the outcome in the extensions; this middleware consumes it through
//! the same seam as `auth::extractor::resolve_principal` (`auth::bearer`) instead of a
//! second DB round-trip.

use axum::{
    Json,
    extract::{Request, State},
    http::{Extensions, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::auth::bearer::{DelegatedCredential, authenticate_delegated, bearer_token};
use crate::config::Config;
use crate::entities::user;
use crate::error::AppError;
use crate::oauth::OAuthAudience;
use crate::state::AppState;

/// The scopes the MCP resource advertises (and a client should ask for).
pub const CHALLENGE_SCOPE: &str = "read write";

/// Which delegated credential authenticated an MCP request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialKind {
    /// An OAuth access token issued for the MCP resource.
    OAuth,
    /// A `tcgl_` API key.
    ApiKey,
    /// No credential at `/api/mcp` at all: the server itself, running read tools in-process
    /// for a paired life counter's owner (`crate::print_assistant`). Always read-only.
    InApp,
}

/// The authenticated caller of an MCP request: whose holdings the tools read and write,
/// and whether the credential may write (a `read_write` key / a `read write` grant).
#[derive(Debug, Clone)]
pub struct McpPrincipal {
    pub user: user::Model,
    pub can_write: bool,
    pub via: CredentialKind,
}

impl McpPrincipal {
    /// The principal [`require_mcp_credential`] stored on the request, read back from the
    /// HTTP parts the SDK attaches to each call. `None` only if the middleware did not run.
    pub fn from_parts(parts: &axum::http::request::Parts) -> Option<&Self> {
        parts.extensions.get::<Self>()
    }
}

/// The URL of this resource's RFC 9728 metadata document (served by the OAuth discovery
/// routes when `MCP_ENABLED`).
pub fn resource_metadata_url(config: &Config) -> String {
    format!(
        "{}/.well-known/oauth-protected-resource/api/mcp",
        config.public_site_url
    )
}

/// The `WWW-Authenticate` value of a `401`. `invalid_token` is added when a bearer was
/// presented but rejected (RFC 6750 §3.1); a request with no credential gets the bare
/// challenge.
pub fn challenge_header(config: &Config, invalid_token: bool) -> String {
    let mut value = format!(
        "Bearer resource_metadata=\"{}\", scope=\"{CHALLENGE_SCOPE}\"",
        resource_metadata_url(config)
    );
    if invalid_token {
        value.push_str(", error=\"invalid_token\"");
    }
    value
}

/// The `401` every rejected request gets.
fn unauthorized(config: &Config, invalid_token: bool) -> Response {
    let message = if invalid_token {
        "invalid, expired or revoked credential; reconnect, or use a valid TCGLense API key"
    } else {
        "authentication required: connect with OAuth or send `Authorization: Bearer <api key>`"
    };
    let mut response =
        (StatusCode::UNAUTHORIZED, Json(json!({ "error": message }))).into_response();
    if let Ok(value) = HeaderValue::from_str(&challenge_header(config, invalid_token)) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

/// Resolve a presented credential to an [`McpPrincipal`] through the shared delegated
/// seam at [`OAuthAudience::Mcp`] — which consumes the per-user limiter's stash for this
/// exact credential (a live resolution, or the marker of a miss) instead of a second
/// lookup. Every rejection is `AppError::Unauthorized`; a DB failure propagates as itself.
async fn authenticate(
    state: &AppState,
    extensions: &Extensions,
    token: &str,
) -> Result<McpPrincipal, AppError> {
    match authenticate_delegated(state, extensions, token, OAuthAudience::Mcp).await {
        Some(delegated) => Ok(match delegated? {
            DelegatedCredential::ApiKey(resolved) => McpPrincipal {
                user: resolved.user,
                can_write: resolved.scope.permits_write(),
                via: CredentialKind::ApiKey,
            },
            DelegatedCredential::OAuth(resolved) => McpPrincipal {
                user: resolved.user,
                can_write: resolved.scope.permits_write(),
                via: CredentialKind::OAuth,
            },
        }),
        // A session JWT (or anything else): this endpoint takes delegated credentials only.
        None => Err(AppError::Unauthorized(
            "the MCP endpoint accepts an OAuth access token or an API key".to_string(),
        )),
    }
}

/// Axum middleware: authenticate the request or answer the `401` challenge. Runs before the
/// `rmcp` service sees the body.
pub async fn require_mcp_credential(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    // Owned, so no borrow of the headers is held across the await below.
    let Some(token) = bearer_token(request.headers()).map(str::to_owned) else {
        return unauthorized(&state.config, false);
    };
    match authenticate(&state, request.extensions(), &token).await {
        Ok(principal) => {
            request.extensions_mut().insert(principal);
            next.run(request).await
        }
        Err(AppError::Unauthorized(_) | AppError::InvalidCredentials) => {
            unauthorized(&state.config, true)
        }
        Err(other) => other.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_names_the_resource_metadata_and_scope() {
        let config = Config {
            public_site_url: "https://cards.example".to_string(),
            ..crate::test_support::test_config()
        };
        assert_eq!(
            challenge_header(&config, false),
            "Bearer resource_metadata=\"https://cards.example/.well-known/oauth-protected-resource/api/mcp\", scope=\"read write\""
        );
        assert!(challenge_header(&config, true).ends_with(", error=\"invalid_token\""));
    }
}
