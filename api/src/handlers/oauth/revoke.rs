//! `POST /api/oauth/revoke` — token revocation (RFC 7009), so a client can end its own
//! grant on logout.
//!
//! Unauthenticated (public clients: possession of the token is the credential),
//! `application/x-www-form-urlencoded`, in the token endpoint's per-IP class. `token` and
//! `client_id` are required; `token_type_hint` is accepted and ignored (one hash lookup
//! covers both kinds). If the token — access or refresh, live, rotated out or expired but
//! still on record — belongs to a grant of that client, the grant is revoked, killing every
//! token it issued. Every well-formed request answers `200` with an empty body, whether or
//! not anything was revoked (an unknown token, another client's, an unknown `client_id`):
//! the endpoint is never an oracle. A malformed one is the RFC 6749 §5.2 error shape.
//! Every answer carries `Cache-Control: no-store` + `Pragma: no-cache`.

use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use crate::{
    oauth::{
        self,
        error::{OAuthFailure, apply_no_store},
    },
    state::AppState,
};

use super::token::{OAuthForm, required};

/// Body ceiling for a revocation request: one token and a client id.
pub const MAX_REVOKE_REQUEST_BYTES: usize = 4 * 1024;

/// The RFC 7009 §2.1 parameters, all optional on the wire so a missing one is a precise
/// `invalid_request`.
#[derive(Debug, Default, Deserialize)]
pub struct RevokeRequest {
    pub token: Option<String>,
    /// `access_token` / `refresh_token` — only a hint (RFC 7009 §2.1), so never trusted
    /// and not even required to be one of those two.
    #[allow(dead_code)]
    pub token_type_hint: Option<String>,
    pub client_id: Option<String>,
}

/// `POST /api/oauth/revoke`
pub async fn revoke(
    State(state): State<AppState>,
    OAuthForm(form): OAuthForm<RevokeRequest>,
) -> Result<Response, OAuthFailure> {
    let token = required(&form.token, "token")?;
    let client_id = required(&form.client_id, "client_id")?;
    if let Some(client) = oauth::clients::find(&state.db, client_id).await? {
        let revoked = oauth::tokens::revoke_by_token(&state.db, token, &client).await?;
        if revoked {
            tracing::debug!(client = client.id, "oauth grant revoked by its client");
        }
    }
    let mut response = StatusCode::OK.into_response();
    apply_no_store(&mut response);
    Ok(response)
}
