//! The OAuth 2.1 authorization server (`OAUTH_ENABLED`, implied by `MCP_ENABLED` — see
//! `Config::oauth_enabled`).
//!
//! Clients — hosted MCP clients (claude.ai, ChatGPT, Claude Code) and the project's
//! command-line client — discover this server from the `.well-known` documents
//! ([`metadata`]), register themselves dynamically ([`clients`], RFC 7591 — public clients
//! only, no secrets), send the user's browser to the SPA's `/oauth/authorize` consent page
//! (which validates via [`authorize`] and mints a [`codes`] entry on approval), and
//! exchange the PKCE-protected code at the token endpoint for an access + refresh pair
//! ([`tokens`]) hanging off a per-approval [`grants`] row. A client ends its own grant
//! through the RFC 7009 revocation endpoint ([`tokens::revoke_by_token`]).
//!
//! Load-bearing rules (full text in `docs/invariants.md` § "OAuth authorization server"):
//!
//! * every credential — client id, code, access token, refresh token — is an opaque
//!   random value stored only as its SHA-256 hex;
//! * there are two protected resources ([`audience`]): the MCP endpoint
//!   (`{PUBLIC_SITE_URL}/api/mcp`, only with `MCP_ENABLED`) and the REST API
//!   (`{PUBLIC_SITE_URL}/api`). A grant is bound to the one the user approved, and its
//!   `tcgo_` access tokens are refused at the other — every consumer resolves through
//!   [`resolve_access_token`] / [`PreresolvedOAuthToken::authenticate`] naming its own
//!   [`OAuthAudience`];
//! * on REST routes an API-audience token is a delegated credential with API-key
//!   semantics (`AuthMethod::OAuth(scope)`): scope is the extractor, `SessionUser`
//!   refuses it;
//! * consent is `SessionUser` (neither an API key nor an OAuth token can approve a grant);
//! * a bad client / redirect URI is an HTTP error, never a redirect;
//! * codes are single-use and a replay revokes the grant; refresh tokens rotate and a
//!   reuse outside a short race window revokes the grant;
//! * a password reset revokes every grant ([`grants::revoke_all_for_user`]).
//!
//! # The token consumers' seam
//!
//! [`resolve_access_token`] (checks the audience, stamps the grant's `last_used_at`,
//! throttled) and [`resolve_for_rate_limit`] + `PreresolvedOAuthToken::{matches,
//! authenticate}` (resolve for any audience without stamping, for the per-user rate limiter
//! to stash in the request extensions; the consumer then authenticates at its audience)
//! mirror `auth::api_key::{resolve, resolve_for_rate_limit, PreresolvedApiKey}`.
//! A presented bearer is an OAuth access token iff it starts with [`ACCESS_TOKEN_PREFIX`].

pub mod audience;
pub mod authorize;
pub mod clients;
pub mod codes;
pub mod error;
pub mod grants;
pub mod metadata;
pub mod pkce;
pub mod redirect;
pub mod scope;
pub mod tokens;

// The token consumers' seam (see the module docs), re-exported at the domain root.
pub use audience::OAuthAudience;
#[allow(unused_imports)] // `ResolvedOAuthToken` is named by the MCP endpoint (a later change)
pub use tokens::{
    ACCESS_TOKEN_PREFIX, PreresolvedOAuthToken, ResolvedOAuthToken, resolve_access_token,
    resolve_for_rate_limit,
};

#[cfg(test)]
mod tests;
