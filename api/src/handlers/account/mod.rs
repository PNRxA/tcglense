//! Deleting an account, for good.
//!
//! `POST /api/auth/account/delete` ([`SessionUser`], the current password in the body) removes
//! the account row and everything that hangs off it, at once and irreversibly — there is no
//! grace period and nothing to restore (`docs/tradeoffs.md`, § Account deletion). One concern
//! per file:
//!
//! * here — the request: who may ask, proving it is really them, and what happens after the
//!   commit (the live play tables, waiting devices, the farewell email, the cookie). The
//!   deletion and what follows it run in a task of their own ([`remove`]), so a client that
//!   hangs up can't stop them half-way;
//! * [`sweep`] — the transaction: the account lock, the generation re-check and every
//!   per-user table, in order. `sweep_tests` fails when a new per-user table isn't in it.
//!
//! **Why the password again.** A session is a bearer token that may be lying around (a shared
//! computer, a stolen access JWT), and this is the one action no recovery flow can undo. Every
//! account that can hold a session has a password: a session is only ever minted by login,
//! registration completion or a CLI exchange approved from a session, and a pending
//! (password-less) registration can do none of those. A lost password is recovered by the
//! ordinary reset first.
//!
//! **No CAPTCHA**, unlike the signed-out auth forms: the caller is authenticated, and the
//! packaged app's webview can't produce a Turnstile token. Password guessing through a stolen
//! session is bounded by the rate classes instead — the login route's own per-IP bucket (so the
//! two are one budget) and the per-user `Credential` class.

pub(crate) mod sweep;
#[cfg(test)]
mod sweep_tests;

use axum::{extract::State, http::StatusCode, response::IntoResponse};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;

use crate::{
    auth::{cookie::removal_cookie, extractor::SessionUser, password::verify_password_bounded},
    email::account_deleted_email,
    entities::user,
    error::AppError,
    extract::JsonBody,
    handlers::{
        auth::{spawn_send, validate_password_max},
        tools::play::account::announce_departure,
    },
    state::AppState,
};

/// Body of `POST /api/auth/account/delete`. No `Debug`: it carries a plaintext password.
#[derive(Deserialize)]
pub struct DeleteAccountRequest {
    /// The account's current password, typed again.
    pub password: String,
}

/// `POST /api/auth/account/delete` -> `204`, with the refresh cookie cleared.
///
/// A wrong password is a **403**, not a 401: the session is fine, and a 401 would send the
/// SPA's auto-refresh off to rotate it and submit the same wrong password again. Nothing is
/// deleted and the cookie is kept on any error.
pub async fn delete_account(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    jar: CookieJar,
    JsonBody(payload): JsonBody<DeleteAccountRequest>,
) -> Result<impl IntoResponse, AppError> {
    validate_password_max(&payload.password)?;
    // `None` is unreachable from a session (see the module docs); refuse it like a mismatch,
    // at a mismatch's cost, rather than letting an account with no password skip the check.
    let hash = user
        .password_hash
        .clone()
        .unwrap_or_else(|| state.dummy_password_hash.to_string());
    let matches = verify_password_bounded(hash, payload.password).await?;
    if !matches || user.password_hash.is_none() {
        return Err(AppError::Forbidden("incorrect password".to_string()));
    }

    remove(state, user).await?;

    // As logout does: clears the refresh cookie when the request carried one, and sends no
    // `Set-Cookie` to a client that holds its credentials some other way.
    Ok((StatusCode::NO_CONTENT, jar.remove(removal_cookie())))
}

/// Delete the account and tell everything that was using it, to the end even when the caller
/// goes away: a dropped request drops its handler, and one dropped right after the commit would
/// leave the account's seats at other people's games never conceding and its closed tables live
/// in memory. The caller still waits for the outcome.
pub(crate) async fn remove(state: AppState, user: user::Model) -> Result<(), AppError> {
    let task = tokio::spawn(async move {
        let removed = sweep::delete_account(&state.db, user.id, user.session_version).await?;

        // Everything below follows the commit: the account is gone whatever happens here.
        // Ends any device long poll waiting on this instance (its re-check finds no device).
        for device_id in removed.devices {
            state.device_signals.wake(device_id);
        }
        announce_departure(&state, removed.play).await;
        spawn_send(&state, account_deleted_email(&user.email));
        tracing::info!(user_id = user.id, "account deleted at its owner's request");
        Ok(())
    });
    task.await
        .map_err(|err| AppError::Internal(format!("the account deletion task failed: {err}")))?
}
