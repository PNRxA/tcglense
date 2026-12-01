//! The root-level `.well-known` discovery documents. Explicit routes (like the sitemaps) so
//! they win over the combined image's SPA fallback; split deploys proxy the paths to the
//! API. Publicly cacheable: they change only when `PUBLIC_SITE_URL` does.

use axum::{
    Json,
    extract::State,
    http::header,
    response::{IntoResponse, Response},
};

use crate::{
    oauth::{OAuthAudience, metadata},
    state::AppState,
};

/// `Cache-Control` for the discovery documents: an hour in a browser or a shared cache.
/// Short enough that a changed origin propagates the same day; long enough that a client
/// re-discovering on every connection costs the origin nothing.
pub const METADATA_CACHE_CONTROL: &str = "public, max-age=3600";

fn cacheable(body: serde_json::Value) -> Response {
    (
        [(header::CACHE_CONTROL, METADATA_CACHE_CONTROL)],
        Json(body),
    )
        .into_response()
}

/// `GET /.well-known/oauth-authorization-server` — RFC 8414 metadata.
pub async fn authorization_server_metadata(State(state): State<AppState>) -> Response {
    cacheable(metadata::authorization_server(&state.config))
}

/// `GET /.well-known/oauth-protected-resource` and
/// `GET /.well-known/oauth-protected-resource/api/mcp` — RFC 9728 metadata for the MCP
/// resource (identical bodies: the path-suffixed form is what RFC 9728 §3.1 derives from
/// the resource URL, the bare form is what some clients probe first). `MCP_ENABLED` only.
pub async fn protected_resource_metadata(State(state): State<AppState>) -> Response {
    cacheable(metadata::protected_resource(
        &state.config,
        OAuthAudience::Mcp,
    ))
}

/// `GET /.well-known/oauth-protected-resource/api` — RFC 9728 metadata for the REST API
/// resource (`{PUBLIC_SITE_URL}/api`). Whenever OAuth is enabled.
pub async fn api_protected_resource_metadata(State(state): State<AppState>) -> Response {
    cacheable(metadata::protected_resource(
        &state.config,
        OAuthAudience::Api,
    ))
}
