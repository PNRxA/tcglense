//! HTTP handlers for the OAuth 2.1 authorization server (see [`crate::oauth`]). Every route
//! here exists only when `MCP_ENABLED` is on (see `router.rs`).
//!
//! * [`metadata`] — the three root-level `.well-known` discovery documents (public,
//!   cacheable);
//! * [`register`] — RFC 7591 dynamic client registration (unauthenticated, per-IP limited);
//! * [`authorize`] — the consent page's preview + approve/deny calls (`SessionUser`);
//! * [`token`] — the token endpoint (unauthenticated, form-encoded, per-IP limited);
//! * [`grants`] — the user's list/revoke of the clients they approved (`SessionUser`).
//!
//! None of these is part of the public JSON API, so none is in the OpenAPI document (see
//! `INTENTIONALLY_UNDOCUMENTED` in `openapi.rs`).

pub mod authorize;
pub mod grants;
pub mod metadata;
pub mod register;
pub mod token;

pub use authorize::{authorize, authorize_preview};
pub use grants::{list_oauth_grants, revoke_oauth_grant};
pub use metadata::{authorization_server_metadata, protected_resource_metadata};
pub use register::register_client;
pub use token::token;
