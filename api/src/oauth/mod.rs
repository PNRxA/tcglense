//! The OAuth 2.1 authorization server behind the remote MCP endpoint (`MCP_ENABLED`).
//!
//! Hosted MCP clients (claude.ai, ChatGPT, Claude Code) discover this server from the
//! `.well-known` documents ([`metadata`]), register themselves dynamically
//! ([`clients`], RFC 7591 — public clients only, no secrets), send the user's browser to
//! the SPA's `/oauth/authorize` consent page (which validates via [`authorize`] and mints a
//! [`codes`] entry on approval), and exchange the PKCE-protected code at the token endpoint
//! for an access + refresh pair ([`tokens`]) hanging off a per-approval [`grants`] row.
//!
//! Load-bearing rules (full text in `docs/invariants.md` § "OAuth authorization server"):
//!
//! * every credential — client id, code, access token, refresh token — is an opaque
//!   random value stored only as its SHA-256 hex;
//! * access tokens (`tcgo_`) are audience-bound to `{PUBLIC_SITE_URL}/api/mcp` and are
//!   resolved **only** by [`resolve_access_token`] — the REST extractors never learn the
//!   label, so a token is a 401 on every ordinary route;
//! * consent is `SessionUser` (an API key can't approve a grant);
//! * a bad client / redirect URI is an HTTP error, never a redirect;
//! * codes are single-use and a replay revokes the grant; refresh tokens rotate and a
//!   reuse outside a short race window revokes the grant;
//! * a password reset revokes every grant ([`grants::revoke_all_for_user`]).
//!
//! # The MCP endpoint's seam
//!
//! [`resolve_access_token`] (stamps the grant's `last_used_at`, throttled) and
//! [`resolve_for_rate_limit`] + `PreresolvedOAuthToken::{matches, touch}` (no stamp, for
//! the per-user rate limiter to resolve first and stash in the request extensions) mirror
//! `auth::api_key::{resolve, resolve_for_rate_limit, PreresolvedApiKey}` exactly.
//! A presented bearer is an OAuth access token iff it starts with [`ACCESS_TOKEN_PREFIX`].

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

// The MCP endpoint's seam (see the module docs), re-exported at the domain root.
#[allow(unused_imports)] // the seam's consumer (the MCP endpoint) lands in a later change
pub use tokens::{
    ACCESS_TOKEN_PREFIX, PreresolvedOAuthToken, ResolvedOAuthToken, resolve_access_token,
    resolve_for_rate_limit,
};

#[cfg(test)]
mod tests;
