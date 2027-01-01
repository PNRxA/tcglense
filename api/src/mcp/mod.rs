//! The remote MCP server (`/api/mcp`, `MCP_ENABLED`): a stateless Streamable-HTTP
//! [Model Context Protocol](https://modelcontextprotocol.io) endpoint that lets an assistant
//! (claude.ai, ChatGPT, Claude Code, …) search the card catalog, its preconstructed decks and
//! its sealed products, read the signed-in user's collection, wish list (cards and sealed
//! products), decks, deck folders and deck analysis, and — with the user's confirmation — add
//! or remove cards and sealed products in the collection or wish list, add a deck or precon
//! to the collection, and create, edit and delete decks, their cards and sections and deck
//! folders; and keep a game on their life counter (start
//! and finish it with confirmation; change and undo life totals and counters as the user
//! states them).
//!
//! The protocol is the official `rmcp` SDK's ([`rmcp::transport::streamable_http_server`]);
//! this module only supplies what is TCGLense's:
//!
//! * [`auth`] — the axum middleware in front of the SDK service: a delegated bearer
//!   (an MCP-audience `tcgo_` OAuth access token or a `tcgl_` API key) becomes an
//!   [`auth::McpPrincipal`] in the request extensions, and anything else is a real `401`
//!   carrying the RFC 9728 `resource_metadata` challenge **before** any JSON-RPC runs;
//! * [`server`] — the `rmcp` server handler: the server instructions, the tool list, the
//!   one dispatch seam (where write scope is enforced for every write tool) and the prompt
//!   and resource handlers' wiring;
//! * [`tools`] — one file per tool family, each calling the in-process cores the REST
//!   handlers use (no HTTP loopback, no duplicated query logic);
//! * [`dto`] — the compact wire shapes the tools answer with;
//! * [`prompts`] — six static, canned workflows over the tools (`prompts/list`,
//!   `prompts/get`): text only, arguments as sanitised, quoted data;
//! * [`resources`] — the caller's own decks as `tcglense://deck/{deck_id}` resources, read
//!   through the `get_deck` tool's own core (no subscriptions, no list-changed).
//!
//! [`service`] builds the SDK service from config: stateless (no `Mcp-Session-Id`), plain
//! JSON replies (no SSE — the production origin sits behind a CDN), a request-body cap, and
//! `Host` / `Origin` validation derived from `PUBLIC_SITE_URL` plus loopback. Both protocol
//! eras are served: the legacy `initialize` handshake (2024-11-05 … 2025-11-25) and the
//! stateless 2026-07-28 revision (`server/discover`, per-request `_meta`).
//!
//! Load-bearing rules: `docs/invariants.md` § "MCP server"; rationale: `docs/tradeoffs.md`
//! § "MCP server"; wire shapes: `docs/api-contracts.md` § "MCP server".

pub mod auth;
pub mod dto;
pub mod prompts;
pub mod resources;
pub mod seal;
pub mod server;
pub mod tools;

use std::sync::Arc;

use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use url::Url;

use crate::config::Config;
use crate::state::AppState;

use server::TcgLenseMcp;

/// The path the endpoint is mounted at (the MCP resource is `{PUBLIC_SITE_URL}` + this).
pub const MCP_PATH: &str = "/api/mcp";

/// Cap on one JSON-RPC POST body. The largest legitimate call (`add_deck_cards` or
/// `create_deck` with 100 items, a 4000-character deck description, or 20 search queries of
/// 200 characters) is a few tens of KiB at most.
pub const MAX_REQUEST_BODY_BYTES: usize = 256 * 1024;

/// Loopback host names always accepted in `Host` (local development, and tooling such as
/// the MCP Inspector's CLI mode or its local proxy, which call the endpoint server-side).
const LOOPBACK_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

/// The SDK service mounted at [`MCP_PATH`]. Built once per router; the per-request handler
/// it creates is a cheap clone of [`TcgLenseMcp`].
pub type McpService = StreamableHttpService<TcgLenseMcp, NeverSessionManager>;

/// Build the MCP service for this instance's config.
pub fn service(state: &AppState) -> McpService {
    let handler = TcgLenseMcp::new(state.clone());
    StreamableHttpService::new(
        move || Ok(handler.clone()),
        Arc::new(NeverSessionManager::default()),
        transport_config(&state.config),
    )
}

/// The transport configuration: stateless, JSON-only, body-capped, `Host`- and
/// `Origin`-validated from `PUBLIC_SITE_URL`.
fn transport_config(config: &Config) -> StreamableHttpServerConfig {
    StreamableHttpServerConfig::default()
        // Stateless: no `Mcp-Session-Id` is issued or honoured, so every request stands
        // alone (any instance can answer it) and GET/DELETE are 405. The 2026-07-28
        // revision is stateless by definition; this makes the legacy era stateless too.
        .with_legacy_session_mode(false)
        // Answer each request with one `application/json` body instead of an SSE stream.
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_max_request_body_bytes(MAX_REQUEST_BODY_BYTES)
        .with_allowed_hosts(allowed_hosts(config))
        .with_allowed_origins(allowed_origins(config))
        // Validation stays on even if the list above were ever empty.
        .enforce_origin_validation()
}

/// `Host` values accepted (DNS-rebinding protection): the public site's host (any port —
/// an entry without a port matches every port) plus the loopback names.
pub fn allowed_hosts(config: &Config) -> Vec<String> {
    let mut hosts: Vec<String> = LOOPBACK_HOSTS.iter().map(|h| h.to_string()).collect();
    if let Some(host) = Url::parse(&config.public_site_url).ok().and_then(|url| {
        url.host_str()
            .map(|h| h.trim_matches(['[', ']']).to_string())
    }) && !hosts.contains(&host)
    {
        hosts.push(host);
    }
    hosts
}

/// `Origin` values accepted (a present, untrusted `Origin` is a 403; an absent one passes):
/// the public site's exact origin, and any loopback origin on any port — a local tool that
/// forwards its page's `Origin` must not be refused here.
///
/// This is **not** browser support. The app has no CORS for this endpoint (the router's one
/// `CorsLayer` allows only the Vite dev origin here; `CORS_ALLOWED_ORIGINS` is for the
/// first-party app's REST calls and skips it), so a web page calling `/api/mcp` — or the
/// OAuth discovery, registration and token endpoints — directly from another origin is
/// blocked by the browser whatever this list says. Browser-based MCP clients that call the
/// endpoint from a page are unsupported; the MCP Inspector works in CLI mode or through its
/// local proxy (which call server-side, with no `Origin`), and hosted clients (claude.ai,
/// ChatGPT) and Claude Code call server-side or natively.
pub fn allowed_origins(config: &Config) -> Vec<String> {
    let mut origins = Vec::new();
    if let Ok(url) = Url::parse(&config.public_site_url)
        && let Some(host) = url.host_str()
        && let Some(port) = url.port_or_known_default()
    {
        origins.push(format!("{}://{host}:{port}", url.scheme()));
    }
    for scheme in ["http", "https"] {
        for host in ["localhost", "127.0.0.1", "[::1]"] {
            origins.push(format!("{scheme}://{host}:*"));
        }
    }
    origins
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(site: &str) -> Config {
        Config {
            public_site_url: site.to_string(),
            ..crate::test_support::test_config()
        }
    }

    #[test]
    fn hosts_are_the_public_host_plus_loopback() {
        assert_eq!(
            allowed_hosts(&config("https://cards.example")),
            ["localhost", "127.0.0.1", "::1", "cards.example"]
        );
        // A loopback site is not listed twice.
        assert_eq!(
            allowed_hosts(&config("http://localhost:5173")),
            ["localhost", "127.0.0.1", "::1"]
        );
    }

    #[test]
    fn origins_pin_the_public_origin_with_its_port() {
        let origins = allowed_origins(&config("https://cards.example"));
        assert_eq!(origins[0], "https://cards.example:443");
        assert!(origins.contains(&"http://localhost:*".to_string()));
        assert!(origins.contains(&"http://[::1]:*".to_string()));
        assert_eq!(
            allowed_origins(&config("http://127.0.0.1:8081"))[0],
            "http://127.0.0.1:8081"
        );
    }
}
