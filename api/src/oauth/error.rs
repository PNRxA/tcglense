//! OAuth's own error shapes. The token endpoint (RFC 6749 §5.2) and dynamic registration
//! (RFC 7591 §3.2.2) answer `400 {"error": <code>, "error_description": <text>}` — a
//! different body from the app's `{"error": <message>}` [`AppError`](crate::error::AppError)
//! shape, because OAuth client libraries parse the `error` *code*. Every one carries
//! `Cache-Control: no-store` + `Pragma: no-cache` (RFC 6749 §5.1 requires it on token
//! responses; it costs nothing on the rest).

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::json;

/// An RFC 6749 / RFC 7591 error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthErrorCode {
    InvalidRequest,
    InvalidClient,
    InvalidGrant,
    UnsupportedGrantType,
    InvalidScope,
    InvalidTarget,
    InvalidRedirectUri,
    InvalidClientMetadata,
}

impl OAuthErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidClient => "invalid_client",
            Self::InvalidGrant => "invalid_grant",
            Self::UnsupportedGrantType => "unsupported_grant_type",
            Self::InvalidScope => "invalid_scope",
            Self::InvalidTarget => "invalid_target",
            Self::InvalidRedirectUri => "invalid_redirect_uri",
            Self::InvalidClientMetadata => "invalid_client_metadata",
        }
    }
}

/// An OAuth error response: always HTTP 400 with the RFC body and the no-store headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthError {
    pub code: OAuthErrorCode,
    pub description: String,
}

impl OAuthError {
    pub fn new(code: OAuthErrorCode, description: impl Into<String>) -> Self {
        Self {
            code,
            description: description.into(),
        }
    }

    /// The one answer for every failed code exchange / refresh: unknown, spent, expired,
    /// mismatched or revoked all look identical, so the endpoint is no oracle.
    pub fn invalid_grant() -> Self {
        Self::new(
            OAuthErrorCode::InvalidGrant,
            "the authorization grant is invalid, expired or revoked",
        )
    }

    pub fn invalid_request(description: impl Into<String>) -> Self {
        Self::new(OAuthErrorCode::InvalidRequest, description)
    }
}

/// Insert the token-response cache headers (RFC 6749 §5.1) on any response.
pub fn apply_no_store(response: &mut Response) {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
}

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        let mut response = (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": self.code.as_str(),
                "error_description": self.description,
            })),
        )
            .into_response();
        apply_no_store(&mut response);
        response
    }
}

/// A database failure inside an OAuth endpoint. Surfaced through the app's normal 500
/// (the detail is logged, never echoed) — an outage is not an OAuth protocol error.
impl From<crate::error::AppError> for OAuthFailure {
    fn from(err: crate::error::AppError) -> Self {
        Self::App(err)
    }
}

impl From<sea_orm::DbErr> for OAuthFailure {
    fn from(err: sea_orm::DbErr) -> Self {
        Self::App(err.into())
    }
}

impl From<OAuthError> for OAuthFailure {
    fn from(err: OAuthError) -> Self {
        Self::OAuth(err)
    }
}

/// What an OAuth endpoint can fail with: a protocol error (400, RFC body) or an internal
/// failure (the app's 500).
#[derive(Debug)]
pub enum OAuthFailure {
    OAuth(OAuthError),
    App(crate::error::AppError),
}

impl IntoResponse for OAuthFailure {
    fn into_response(self) -> Response {
        let mut response = match self {
            Self::OAuth(err) => return err.into_response(),
            Self::App(err) => err.into_response(),
        };
        apply_no_store(&mut response);
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_spell_the_rfc_names() {
        assert_eq!(OAuthErrorCode::InvalidGrant.as_str(), "invalid_grant");
        assert_eq!(
            OAuthErrorCode::UnsupportedGrantType.as_str(),
            "unsupported_grant_type"
        );
        assert_eq!(
            OAuthErrorCode::InvalidRedirectUri.as_str(),
            "invalid_redirect_uri"
        );
        assert_eq!(
            OAuthErrorCode::InvalidClientMetadata.as_str(),
            "invalid_client_metadata"
        );
        assert_eq!(OAuthErrorCode::InvalidTarget.as_str(), "invalid_target");
    }

    #[test]
    fn the_response_is_a_400_with_no_store() {
        let response = OAuthError::invalid_grant().into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(response.headers()[header::PRAGMA], "no-cache");
    }
}
