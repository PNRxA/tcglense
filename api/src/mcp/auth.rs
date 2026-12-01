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
//! SDK hands the request's `http::request::Parts` to every tool call, and
//! [`McpPrincipal::from_parts`] reads it back there.
//!
//! The per-user rate limiter runs first (layered outside this middleware) and has already
//! resolved a delegated credential to its user — without stamping `last_used_at` — and
//! stashed the resolution in the extensions; this middleware consumes it instead of a
//! second DB round-trip (the same pattern as `auth::extractor::resolve_principal`).

use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::auth::api_key::{self, KEY_PLAINTEXT_PREFIX, PreresolvedApiKey};
use crate::config::Config;
use crate::entities::user;
use crate::error::AppError;
use crate::oauth::{self, OAuthAudience, PreresolvedOAuthToken};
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

/// The presented bearer credential, owned (so no `&Request` is held across an await).
/// `None` when there is no `Authorization: Bearer <non-empty>` header at all.
fn bearer(request: &Request) -> Option<String> {
    let value = request
        .headers()
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    value
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// Resolve a presented credential to an [`McpPrincipal`], reusing the per-user limiter's
/// stashed pre-resolution when it was made for this exact credential. Every rejection is
/// `AppError::Unauthorized`; a DB failure propagates as itself.
async fn authenticate(
    state: &AppState,
    token: &str,
    stashed_key: Option<PreresolvedApiKey>,
    stashed_token: Option<PreresolvedOAuthToken>,
) -> Result<McpPrincipal, AppError> {
    if token.starts_with(KEY_PLAINTEXT_PREFIX) {
        let resolved = match stashed_key {
            Some(pre) if pre.matches(token) => {
                // Consuming the resolution is the authentication: stamp here, never in the
                // limiter (whose resolve also runs for requests it then 429s).
                pre.touch(&state.db).await;
                pre.resolved
            }
            _ => api_key::resolve(&state.db, token).await?,
        };
        return Ok(McpPrincipal {
            user: resolved.user,
            can_write: resolved.scope.permits_write(),
            via: CredentialKind::ApiKey,
        });
    }

    if token.starts_with(oauth::ACCESS_TOKEN_PREFIX) && state.config.oauth_enabled() {
        // `authenticate` is the audience check (and the last-used stamp): a token approved
        // for the REST API resource is the same generic 401 as an unknown one.
        let resolved = match stashed_token {
            Some(pre) if pre.matches(token) => {
                pre.authenticate(&state.db, OAuthAudience::Mcp).await?
            }
            _ => oauth::resolve_access_token(&state.db, token, OAuthAudience::Mcp).await?,
        };
        return Ok(McpPrincipal {
            user: resolved.user,
            can_write: resolved.scope.permits_write(),
            via: CredentialKind::OAuth,
        });
    }

    // A session JWT (or anything else): this endpoint takes delegated credentials only.
    Err(AppError::Unauthorized(
        "the MCP endpoint accepts an OAuth access token or an API key".to_string(),
    ))
}

/// Axum middleware: authenticate the request or answer the `401` challenge. Runs before the
/// `rmcp` service sees the body.
pub async fn require_mcp_credential(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(token) = bearer(&request) else {
        return unauthorized(&state.config, false);
    };
    let stashed_key = request.extensions_mut().remove::<PreresolvedApiKey>();
    let stashed_token = request.extensions_mut().remove::<PreresolvedOAuthToken>();
    match authenticate(&state, &token, stashed_key, stashed_token).await {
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
