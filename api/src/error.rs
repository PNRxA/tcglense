use axum::{
    Json,
    http::{StatusCode, header},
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

    /// Input validation failed in a way a client is expected to branch on -> 422 with a
    /// stable machine-readable `code` beside the message (`{"error": "...", "code": "..."}`,
    /// the [`AppError::CredentialRefused`] body shape). The `code` strings are a wire
    /// contract — e.g. `not_in_collection`, a linked binder placement the collection can't
    /// cover (`handlers::binders::allocation`), which the SPA answers by offering to add it.
    #[error("{message}")]
    CodedValidation { code: &'static str, message: String },

    /// A conflicting resource already exists (e.g. duplicate email) -> 409.
    #[error("{0}")]
    Conflict(String),

    /// A conflict a client is expected to branch on -> 409 with a stable machine-readable
    /// `code` beside the message (the [`AppError::CodedValidation`] body shape). The `code`
    /// strings are a wire contract — e.g. `game_finished`, a life-counter device's change to
    /// a game the app finished first (`handlers::life_devices::device`).
    #[error("{message}")]
    CodedConflict { code: &'static str, message: String },

    /// Login credentials did not match -> 401. Deliberately generic so it never
    /// reveals whether the email or the password was wrong.
    #[error("invalid email or password")]
    InvalidCredentials,

    /// Missing / malformed / invalid / expired token -> 401.
    #[error("{0}")]
    Unauthorized(String),

    /// `POST /api/auth/refresh` minted nothing -> 401 with a stable machine-readable `code`
    /// beside the message (the [`AppError::CredentialRefused`] body shape), so the packaged app
    /// can tell the reasons apart without matching English.
    #[error("{}", .0.message())]
    RefreshRefused(RefreshRefusal),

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

    /// A 404 a client is expected to tell apart from every other one -> 404 with a stable
    /// machine-readable `code` beside the message (the [`AppError::CodedValidation`] body
    /// shape). The `code` strings are a wire contract — e.g. `scanner_unavailable`, an
    /// instance with no fingerprint index (`handlers::catalog::scan`).
    #[error("{message}")]
    CodedNotFound { code: &'static str, message: String },

    /// An upstream dependency (e.g. an external collection provider) failed or was
    /// unreachable -> 502 Bad Gateway. The message is safe to show the client; any
    /// sensitive detail is logged at the call site, not carried here.
    #[error("{0}")]
    BadGateway(String),

    /// Too many requests from the client -> 429. Used by the auth rate limiter
    /// (which also sets `Retry-After` on its response directly).
    #[error("{0}")]
    TooManyRequests(String),

    /// A budget the caller has used up -> 429 with `Retry-After`: seconds until it renews.
    /// Used by the paid features' spend caps (`print_assistant`), whose wait can be hours.
    #[error("{message}")]
    BudgetSpent {
        message: String,
        retry_after_secs: u64,
    },

    /// The server is temporarily overloaded and declines the request -> 503 Service
    /// Unavailable (e.g. too many collection imports queued).
    #[error("{0}")]
    ServiceUnavailable(String),

    /// A 503 a client is expected to tell apart from every other one -> 503 with a stable
    /// machine-readable `code` beside the message (the [`AppError::CodedValidation`] body
    /// shape). The `code` strings are a wire contract — e.g. `print_unknown`, a print that may
    /// or may not have been queued (`life_devices::voice`).
    #[error("{message}")]
    CodedUnavailable { code: &'static str, message: String },

    /// Unexpected internal failure -> 500. The detail is logged but never sent
    /// to the client.
    #[error("internal server error")]
    Internal(String),
}

/// Why a refresh was refused — the `code` of an [`AppError::RefreshRefused`] body. Installed
/// apps branch on the strings, so they are a wire contract: never reword or reuse one. The
/// messages are matched too, by the SPA (`stores/auth.ts`, the superseded one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshRefusal {
    /// The request carried no token.
    Missing,
    /// Unknown, expired, revoked or reused: the session is over.
    Invalid,
    /// Already rotated, and its successor is still live: another request got there first.
    Superseded,
}

impl RefreshRefusal {
    /// The stable `code` string on the wire.
    pub fn code(self) -> &'static str {
        match self {
            RefreshRefusal::Missing => "refresh_missing",
            RefreshRefusal::Invalid => "refresh_invalid",
            RefreshRefusal::Superseded => "refresh_superseded",
        }
    }

    /// The human-readable message.
    pub fn message(self) -> &'static str {
        match self {
            RefreshRefusal::Missing => "missing refresh token",
            RefreshRefusal::Invalid => "invalid refresh token",
            RefreshRefusal::Superseded => "refresh token superseded",
        }
    }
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
        if let AppError::BudgetSpent {
            message,
            retry_after_secs,
        } = &self
        {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after_secs.to_string())],
                Json(json!({ "error": message })),
            )
                .into_response();
        }
        if let AppError::RefreshRefused(reason) = &self {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": reason.message(), "code": reason.code() })),
            )
                .into_response();
        }
        if let AppError::CodedValidation { code, message } = &self {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error": message, "code": code })),
            )
                .into_response();
        }
        if let AppError::CodedConflict { code, message } = &self {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "error": message, "code": code })),
            )
                .into_response();
        }
        if let AppError::CodedUnavailable { code, message } = &self {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": message, "code": code })),
            )
                .into_response();
        }
        if let AppError::CodedNotFound { code, message } = &self {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": message, "code": code })),
            )
                .into_response();
        }
        let (status, message) = match &self {
            AppError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg.clone()),
            AppError::UnsupportedMediaType(msg) => {
                (StatusCode::UNSUPPORTED_MEDIA_TYPE, msg.clone())
            }
            AppError::Validation(msg) | AppError::CodedValidation { message: msg, .. } => {
                (StatusCode::UNPROCESSABLE_ENTITY, msg.clone())
            }
            AppError::Conflict(msg) | AppError::CodedConflict { message: msg, .. } => {
                (StatusCode::CONFLICT, msg.clone())
            }
            AppError::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                "invalid email or password".to_string(),
            ),
            AppError::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, msg.clone()),
            AppError::RefreshRefused(reason) => {
                (StatusCode::UNAUTHORIZED, reason.message().to_string())
            }
            AppError::Forbidden(msg) => (StatusCode::FORBIDDEN, msg.clone()),
            AppError::CredentialRefused { message, .. } => (StatusCode::FORBIDDEN, message.clone()),
            AppError::NotFound(msg) | AppError::CodedNotFound { message: msg, .. } => {
                (StatusCode::NOT_FOUND, msg.clone())
            }
            AppError::BadGateway(msg) => (StatusCode::BAD_GATEWAY, msg.clone()),
            AppError::TooManyRequests(msg) | AppError::BudgetSpent { message: msg, .. } => {
                (StatusCode::TOO_MANY_REQUESTS, msg.clone())
            }
            AppError::ServiceUnavailable(msg) | AppError::CodedUnavailable { message: msg, .. } => {
                (StatusCode::SERVICE_UNAVAILABLE, msg.clone())
            }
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
        // SQLSTATE 55P03 (lock_not_available): a `lock_timeout` ran out. The only statements
        // that run under one are an account deletion's, which retries on this
        // (`handlers::account::sweep`) and otherwise answers it: nothing was written.
        if let DbErr::Query(RuntimeErr::SqlxError(e)) | DbErr::Exec(RuntimeErr::SqlxError(e)) = &err
            && e.as_database_error().and_then(|d| d.code()).as_deref() == Some("55P03")
        {
            return AppError::ServiceUnavailable(
                "another change is still being saved; please try again in a moment".to_string(),
            );
        }
        AppError::Internal(format!("database error: {err}"))
    }
}

/// Render an error and its whole [`source`](std::error::Error::source) chain as one line,
/// joined with `": "` — e.g. `error sending request for url (…): client error (Connect):
/// tcp connect error: Connection refused (os error 111)`. Libraries like `reqwest` print
/// only the top-level message in `Display`, hiding the actual cause (refused / reset / TLS
/// / DNS / timed out) in the chain. A source whose message repeats the previous one is
/// skipped, so a wrapper that already embeds its cause doesn't print it twice.
pub(crate) fn error_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut out = err.to_string();
    let mut previous = out.clone();
    let mut source = err.source();
    while let Some(cause) = source {
        let message = cause.to_string();
        if message != previous && !message.is_empty() {
            out.push_str(": ");
            out.push_str(&message);
        }
        previous = message;
        source = cause.source();
    }
    out
}

#[cfg(test)]
mod chain_tests {
    use super::error_chain;

    #[derive(Debug)]
    struct Layer(&'static str, Option<Box<Layer>>);

    impl std::fmt::Display for Layer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.0)
        }
    }

    impl std::error::Error for Layer {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.1.as_deref().map(|l| l as _)
        }
    }

    #[test]
    fn error_chain_joins_every_source() {
        let err = Layer(
            "error sending request",
            Some(Box::new(Layer(
                "client error (Connect)",
                Some(Box::new(Layer("Connection refused (os error 111)", None))),
            ))),
        );
        assert_eq!(
            error_chain(&err),
            "error sending request: client error (Connect): Connection refused (os error 111)"
        );
    }

    #[test]
    fn error_chain_skips_a_repeated_message_and_handles_no_source() {
        let err = Layer("timed out", Some(Box::new(Layer("timed out", None))));
        assert_eq!(error_chain(&err), "timed out");
        assert_eq!(error_chain(&Layer("alone", None)), "alone");
    }
}
