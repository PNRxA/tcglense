//! The signed-in user's OAuth grants (`/api/auth/oauth-grants`): which assistants they
//! approved, and revoking one. Mirrors the API-key list/revoke handlers — `SessionUser`
//! (neither an API key nor an OAuth token can enumerate or revoke grants), metadata only,
//! foreign/unknown id → 404.

use axum::{Json, extract::State, http::StatusCode};
use sea_orm::prelude::DateTimeUtc;
use serde::Serialize;

use crate::{
    auth::extractor::SessionUser,
    error::AppError,
    extract::Path,
    oauth::{OAuthAudience, clients, grants, redirect},
    state::AppState,
};

/// One approved client, as the account settings list shows it. Never carries a token,
/// a hash or the client id.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct OAuthGrantInfo {
    pub id: i32,
    /// The client's self-declared name (sanitised; may be absent).
    pub client_name: Option<String>,
    /// `host[:port]` of the client's (first) registered redirect URI.
    pub redirect_host: String,
    /// `"read"` or `"read write"`.
    pub scope: String,
    /// The resource the grant was approved for: `"mcp"` or `"api"`.
    pub resource_kind: OAuthAudience,
    pub created_at: DateTimeUtc,
    pub last_used_at: Option<DateTimeUtc>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct OAuthGrantList {
    pub data: Vec<OAuthGrantInfo>,
}

/// `GET /api/auth/oauth-grants` — the caller's live grants, newest first.
pub async fn list_oauth_grants(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
) -> Result<Json<OAuthGrantList>, AppError> {
    let data = grants::list_live_for_user(&state.db, user.id)
        .await?
        .into_iter()
        // A grant whose stored resource names neither audience authenticates nowhere (it
        // can't happen — only `OAuthAudience::canonical_url` writes the column).
        .filter_map(|row| Some((OAuthAudience::of_stored(&row.grant.resource)?, row)))
        .map(|(resource_kind, row)| {
            let (client_name, redirect_host) = row
                .client
                .as_ref()
                .map(|client| {
                    let host = clients::redirect_uris(client)
                        .first()
                        .map(|uri| redirect::display_host(uri))
                        .unwrap_or_default();
                    (client.client_name.clone(), host)
                })
                .unwrap_or_default();
            OAuthGrantInfo {
                id: row.grant.id,
                client_name,
                redirect_host,
                scope: row.grant.scope,
                resource_kind,
                created_at: row.grant.created_at,
                last_used_at: row.grant.last_used_at,
            }
        })
        .collect();
    Ok(Json(OAuthGrantList { data }))
}

/// `DELETE /api/auth/oauth-grants/{id}` — revoke one of the caller's grants (and with it
/// every access and refresh token it issued). `204`, idempotent; `404` for an unknown id or
/// another user's grant.
pub async fn revoke_oauth_grant(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, AppError> {
    if grants::revoke_for_user(&state.db, id, user.id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::NotFound("oauth grant not found".to_string()))
    }
}
