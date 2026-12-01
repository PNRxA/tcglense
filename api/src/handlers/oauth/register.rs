//! `POST /api/oauth/register` — RFC 7591 dynamic client registration.
//!
//! Unauthenticated (that is the point: a hosted client registers itself before any user is
//! involved), per-IP rate limited, and small-bodied. Only `redirect_uris` and `client_name`
//! are read; every other standard metadata field (`grant_types`, `response_types`,
//! `token_endpoint_auth_method`, `scope`, `client_uri`, `logo_uri`, `contacts`,
//! `software_id`, …) is tolerated and ignored — in particular a logo or client URI is never
//! stored, so the consent page can never be made to render attacker-chosen media or links.
//! The response states what was actually registered: a public client using
//! `authorization_code` + `refresh_token` with no client authentication.

use axum::{
    Json,
    body::Bytes,
    extract::{State, rejection::BytesRejection},
    http::{HeaderMap, StatusCode, header},
};
use serde::Serialize;
use serde_json::Value;

use crate::{
    oauth::{
        clients,
        error::{OAuthError, OAuthErrorCode, OAuthFailure},
        redirect,
    },
    state::AppState,
};

/// Body ceiling for a registration: ten maximal redirect URIs plus headroom for the
/// ignored metadata, and no more.
pub const MAX_REGISTRATION_BYTES: usize = 32 * 1024;

/// The RFC 7591 §3.2.1 registration response.
#[derive(Debug, Serialize)]
pub struct ClientRegistrationResponse {
    pub client_id: String,
    pub client_id_issued_at: i64,
    pub redirect_uris: Vec<String>,
    pub client_name: Option<String>,
    pub grant_types: [&'static str; 2],
    pub response_types: [&'static str; 1],
    pub token_endpoint_auth_method: &'static str,
}

fn metadata_error(description: &str) -> OAuthError {
    OAuthError::new(OAuthErrorCode::InvalidClientMetadata, description)
}

fn redirect_error(description: &str) -> OAuthError {
    OAuthError::new(OAuthErrorCode::InvalidRedirectUri, description)
}

/// Pull and validate `redirect_uris` (1–[`redirect::MAX_REDIRECT_URIS`] strings, each
/// passing [`redirect::validate_for_registration`]). The original strings are kept verbatim
/// — authorization requests are matched against them exactly.
fn parse_redirect_uris(body: &serde_json::Map<String, Value>) -> Result<Vec<String>, OAuthError> {
    let Some(Value::Array(items)) = body.get("redirect_uris") else {
        return Err(redirect_error(
            "redirect_uris is required and must be an array of URLs",
        ));
    };
    if items.is_empty() {
        return Err(redirect_error("redirect_uris must not be empty"));
    }
    if items.len() > redirect::MAX_REDIRECT_URIS {
        return Err(redirect_error(&format!(
            "at most {} redirect_uris may be registered",
            redirect::MAX_REDIRECT_URIS
        )));
    }
    let mut uris: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        let Value::String(uri) = item else {
            return Err(redirect_error("every redirect_uri must be a string"));
        };
        redirect::validate_for_registration(uri).map_err(|err| redirect_error(&err.0))?;
        if !uris.contains(uri) {
            uris.push(uri.clone());
        }
    }
    Ok(uris)
}

/// `POST /api/oauth/register`
///
/// `201` with the registration on success; `400 {"error": "invalid_redirect_uri" |
/// "invalid_client_metadata", "error_description": …}` otherwise.
pub async fn register_client(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<(StatusCode, Json<ClientRegistrationResponse>), OAuthFailure> {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"));
    if !is_json {
        return Err(metadata_error("Content-Type must be application/json").into());
    }
    let body = body.map_err(|_| metadata_error("the request body could not be read"))?;
    let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(&body) else {
        return Err(metadata_error("the request body must be a JSON object").into());
    };

    let redirect_uris = parse_redirect_uris(&body)?;
    let client_name = match body.get("client_name") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => clients::sanitize_client_name(name),
        Some(_) => return Err(metadata_error("client_name must be a string").into()),
    };

    let registered = clients::register(&state.db, client_name, &redirect_uris).await?;
    Ok((
        StatusCode::CREATED,
        Json(ClientRegistrationResponse {
            client_id: registered.client_id,
            client_id_issued_at: registered.model.created_at.timestamp(),
            redirect_uris,
            client_name: registered.model.client_name,
            grant_types: ["authorization_code", "refresh_token"],
            response_types: ["code"],
            token_endpoint_auth_method: "none",
        }),
    ))
}
