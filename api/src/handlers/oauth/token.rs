//! `POST /api/oauth/token` — the token endpoint (RFC 6749 §3.2, OAuth 2.1).
//!
//! Unauthenticated (public clients: the PKCE verifier / the refresh token *is* the
//! credential), `application/x-www-form-urlencoded`, per-IP rate limited. Every answer —
//! success or error — carries `Cache-Control: no-store` and `Pragma: no-cache`, and every
//! error is the RFC 6749 §5.2 shape (`400 {"error", "error_description"}`), including a
//! malformed body or a wrong content type, which [`OAuthForm`] maps onto
//! `invalid_request` instead of the app's usual JSON error.

use axum::{
    Form, Json,
    extract::{FromRequest, Request, State, rejection::FormRejection},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    oauth::{
        self,
        codes::CodeExchange,
        error::{OAuthError, OAuthErrorCode, OAuthFailure, apply_no_store},
        scope,
        tokens::IssuedTokens,
    },
    state::AppState,
};

/// Body ceiling for a token request: a code or refresh token, a ≤128-char verifier and a
/// ≤2000-byte redirect URI fit with room to spare.
pub const MAX_TOKEN_REQUEST_BYTES: usize = 16 * 1024;

/// A form-body extractor whose rejection is an OAuth `invalid_request` rather than axum's
/// plain-text body or the app's `{"error": message}` — an OAuth client parses `error` as a
/// code.
pub struct OAuthForm<T>(pub T);

impl<T, S> FromRequest<S> for OAuthForm<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = OAuthError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Form::<T>::from_request(req, state).await {
            Ok(Form(value)) => Ok(OAuthForm(value)),
            Err(rejection) => {
                tracing::debug!(rejection = %rejection.body_text(), "rejected oauth token body");
                Err(OAuthError::invalid_request(match rejection {
                    FormRejection::InvalidFormContentType(_) => {
                        "Content-Type must be application/x-www-form-urlencoded"
                    }
                    _ => "the request body is malformed (or repeats a parameter)",
                }))
            }
        }
    }
}

/// Every parameter either grant type reads. All optional so a missing one is a precise
/// `invalid_request`, not a generic deserialisation failure.
#[derive(Debug, Default, Deserialize)]
pub struct TokenRequest {
    pub grant_type: Option<String>,
    pub client_id: Option<String>,
    // authorization_code
    pub code: Option<String>,
    pub redirect_uri: Option<String>,
    pub code_verifier: Option<String>,
    // refresh_token
    pub refresh_token: Option<String>,
    pub scope: Option<String>,
    // both (RFC 8707)
    pub resource: Option<String>,
}

/// The RFC 6749 §5.1 success body.
#[derive(Debug, Serialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub token_type: &'static str,
    pub expires_in: i64,
    pub refresh_token: String,
    pub scope: &'static str,
}

impl From<IssuedTokens> for TokenResponse {
    fn from(issued: IssuedTokens) -> Self {
        Self {
            access_token: issued.access_token,
            token_type: "Bearer",
            expires_in: issued.expires_in,
            refresh_token: issued.refresh_token,
            scope: issued.scope.as_oauth_str(),
        }
    }
}

/// A required form parameter: missing or empty → `invalid_request` naming it.
pub(super) fn required<'a>(value: &'a Option<String>, name: &str) -> Result<&'a str, OAuthError> {
    value
        .as_deref()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| OAuthError::invalid_request(format!("{name} is required")))
}

/// `POST /api/oauth/token`
pub async fn token(
    State(state): State<AppState>,
    OAuthForm(form): OAuthForm<TokenRequest>,
) -> Result<Response, OAuthFailure> {
    let grant_type = required(&form.grant_type, "grant_type")?;
    if !matches!(grant_type, "authorization_code" | "refresh_token") {
        return Err(OAuthError::new(
            OAuthErrorCode::UnsupportedGrantType,
            "only authorization_code and refresh_token are supported",
        )
        .into());
    }

    let client_id = required(&form.client_id, "client_id")?;
    let Some(client) = oauth::clients::find(&state.db, client_id).await? else {
        return Err(OAuthError::new(OAuthErrorCode::InvalidClient, "unknown client_id").into());
    };
    let resource = form.resource.as_deref().filter(|r| !r.is_empty());

    let issued = if grant_type == "authorization_code" {
        let params = CodeExchange {
            code: required(&form.code, "code")?,
            redirect_uri: required(&form.redirect_uri, "redirect_uri")?,
            code_verifier: required(&form.code_verifier, "code_verifier")?,
            resource,
        };
        oauth::codes::exchange(&state.db, &client, params).await?
    } else {
        let refresh_token = required(&form.refresh_token, "refresh_token")?;
        // A refresh may restate the grant's scope but not change it (`rotate_refresh`). A
        // `scope` naming neither `read` nor `write` (blank, or only `offline_access`)
        // restates nothing, so it means "unchanged" rather than parse's default.
        let requested_scope = match form.scope.as_deref() {
            Some(raw) if raw.split_ascii_whitespace().any(|t| t != "offline_access") => Some(
                scope::parse(Some(raw)).map_err(|scope::UnknownScope(token)| {
                    OAuthError::new(
                        OAuthErrorCode::InvalidScope,
                        format!("unknown scope '{token}'"),
                    )
                })?,
            ),
            _ => None,
        };
        oauth::tokens::rotate_refresh(&state.db, refresh_token, &client, requested_scope, resource)
            .await?
    };

    let mut response = Json(TokenResponse::from(issued)).into_response();
    apply_no_store(&mut response);
    Ok(response)
}
