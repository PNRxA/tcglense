//! HTTP handlers for the OAuth 2.1 authorization server (see [`crate::oauth`]). Every route
//! here exists only when OAuth is on (`OAUTH_ENABLED` or `MCP_ENABLED` —
//! `Config::oauth_enabled`; see `router.rs`), and the MCP resource documents only with
//! `MCP_ENABLED`.
//!
//! * [`metadata`] — the root-level `.well-known` discovery documents (public, cacheable);
//! * [`register`] — RFC 7591 dynamic client registration (unauthenticated, per-IP limited);
//! * [`authorize`] — the consent page's preview + approve/deny calls (`SessionUser`);
//! * [`token`] — the token endpoint (unauthenticated, form-encoded, per-IP limited);
//! * [`revoke`] — RFC 7009 revocation (unauthenticated, form-encoded, the token
//!   endpoint's per-IP class);
//! * [`grants`] — the user's list/revoke of the clients they approved (`SessionUser`).
//!
//! None of these is part of the public JSON API, so none is in the OpenAPI document (see
//! `INTENTIONALLY_UNDOCUMENTED` in `openapi.rs`).

pub mod authorize;
pub mod grants;
pub mod metadata;
pub mod register;
pub mod revoke;
pub mod token;

pub use authorize::{authorize, authorize_preview};
pub use grants::{list_oauth_grants, revoke_oauth_grant};
pub use metadata::{
    api_protected_resource_metadata, authorization_server_metadata, protected_resource_metadata,
};
pub use register::register_client;
pub use revoke::revoke;
pub use token::token;
