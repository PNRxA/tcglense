use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use thiserror::Error;

/// Application-wide error type. Every variant maps to a specific HTTP status
/// and a JSON body of the shape `{ "error": "<message>" }`.
#[derive(Debug, Error)]
pub enum AppError {
    /// Malformed request (e.g. syntactically invalid JSON body) -> 400 Bad Request.
    #[error("{0}")]
    BadRequest(String),

    /// Unsupported request media type (e.g. missing JSON Content-Type) -> 415.
    #[error("{0}")]
    UnsupportedMediaType(String),

    /// Input validation failed -> 422 Unprocessable Entity.
    #[error("{0}")]
    Validation(String),

    /// A conflicting resource already exists (e.g. duplicate email) -> 409.
    #[error("{0}")]
    Conflict(String),

    /// Login credentials did not match -> 401. Deliberately generic so it never
    /// reveals whether the email or the password was wrong.
    #[error("invalid email or password")]
    InvalidCredentials,

    /// Missing / malformed / invalid / expired token -> 401.
    #[error("{0}")]
    Unauthorized(String),

    /// The credentials are valid but the account may not proceed yet (e.g. its
    /// email address is unverified) -> 403 Forbidden. Distinct from 401 so the
    /// SPA's "access token expired" auto-refresh logic never fires on it.
    #[error("{0}")]
    Forbidden(String),

    /// A real, valid **delegated** credential (an API key or an OAuth access token) that this
    /// route refuses -> 403 Forbidden with a stable machine-readable `code` beside the
    /// message (`{"error": "...", "code": "..."}`, the maintenance response's shape), so a
    /// client can tell "sign in instead" from "needs write access" without matching English.
    /// Raised only by the auth extractors.
    #[error("{message}")]
    CredentialRefused {
        reason: CredentialRefusal,
        message: String,
    },

    /// Resource not found -> 404. Used by the card-catalog endpoints (unknown
    /// game/set/card) and available to future collection endpoints.
    #[error("{0}")]
    NotFound(String),

    /// An upstream dependency (e.g. an external collection provider) failed or was
    /// unreachable -> 502 Bad Gateway. The message is safe to show the client; any
    /// sensitive detail is logged at the call site, not carried here.
    #[error("{0}")]
    BadGateway(String),

    /// Too many requests from the client -> 429. Used by the auth rate limiter
    /// (which also sets `Retry-After` on its response directly).
    #[error("{0}")]
    TooManyRequests(String),

    /// The server is temporarily overloaded and declines the request -> 503 Service
    /// Unavailable (e.g. too many collection imports queued).
    #[error("{0}")]
    ServiceUnavailable(String),

    /// Unexpected internal failure -> 500. The detail is logged but never sent
    /// to the client.
    #[error("internal server error")]
    Internal(String),
}

/// Why an otherwise-valid delegated credential was refused — the `code` of an
/// [`AppError::CredentialRefused`] body. The strings are a wire contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialRefusal {
    /// A session-only route (`SessionUser`, or `MaybeUser` with a credential present) was
    /// called with an API key or an OAuth token: sign in to the site instead.
    SessionRequired,
    /// A write route (`WritableUser`) was called with a read-only API key or a `read`-only
    /// OAuth grant.
    ReadOnlyCredential,
}

impl CredentialRefusal {
    /// The stable `code` string on the wire.
    pub fn code(self) -> &'static str {
        match self {
            CredentialRefusal::SessionRequired => "session_required",
            CredentialRefusal::ReadOnlyCredential => "read_only_credential",
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        if let AppError::CredentialRefused { reason, message } = &self {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": message, "code": reason.code() })),
            )
                .into_response();
        }
        let (status, message) = match &self {
            AppError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg.clone()),
            AppError::UnsupportedMediaType(msg) => {
                (StatusCode::UNSUPPORTED_MEDIA_TYPE, msg.clone())
            }
            AppError::Validation(msg) => (StatusCode::UNPROCESSABLE_ENTITY, msg.clone()),
            AppError::Conflict(msg) => (StatusCode::CONFLICT, msg.clone()),
            AppError::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                "invalid email or password".to_string(),
            ),
            AppError::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, msg.clone()),
            AppError::Forbidden(msg) => (StatusCode::FORBIDDEN, msg.clone()),
            AppError::CredentialRefused { message, .. } => (StatusCode::FORBIDDEN, message.clone()),
            AppError::NotFound(msg) => (StatusCode::NOT_FOUND, msg.clone()),
            AppError::BadGateway(msg) => (StatusCode::BAD_GATEWAY, msg.clone()),
            AppError::TooManyRequests(msg) => (StatusCode::TOO_MANY_REQUESTS, msg.clone()),
            AppError::ServiceUnavailable(msg) => (StatusCode::SERVICE_UNAVAILABLE, msg.clone()),
            AppError::Internal(detail) => {
                // Log the real detail server-side, return a generic message.
                tracing::error!(error = %detail, "internal server error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal server error".to_string(),
                )
            }
        };

        (status, Json(json!({ "error": message }))).into_response()
    }
}

impl From<sea_orm::DbErr> for AppError {
    fn from(err: sea_orm::DbErr) -> Self {
        use sea_orm::{DbErr, RuntimeErr};
        // Postgres raises SQLSTATE 2201B (invalid_regular_expression) when a user's
        // `/regex/` search filter is a valid Rust-regex (so it passed our pre-validation)
        // but invalid POSIX ARE — e.g. `\p{L}` or a named group. Classify it as the same
        // 422 the SQLite path returns for a bad pattern rather than leaking a 500 from
        // the public, unauthenticated search box. (The SQLite REGEXP UDF never raises
        // 2201B, so this only ever fires on Postgres.)
        if let DbErr::Query(RuntimeErr::SqlxError(e)) = &err
            && e.as_database_error().and_then(|d| d.code()).as_deref() == Some("2201B")
        {
            return AppError::Validation("invalid regular expression".to_string());
        }
        AppError::Internal(format!("database error: {err}"))
    }
}
