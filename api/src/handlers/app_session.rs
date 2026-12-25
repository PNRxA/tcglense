//! The packaged app's session: the same rows, rotation and revocation as a browser's, with the
//! refresh token carried in JSON bodies instead of the `tcglense_refresh` cookie.
//!
//! Nothing here touches a cookie, and nothing outside it puts a refresh token in a body. That
//! split is the rule: a token that arrived in a cookie is never answered in a body, because the
//! cookie is `HttpOnly` precisely so page JavaScript can't read it.

use axum::{
    Json,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{
    auth::{
        jwt::encode_token,
        refresh::{RotateOutcome, rotate},
    },
    error::{AppError, RefreshRefusal},
    handlers::auth::UserResponse,
    state::AppState,
};

/// A session whose holder keeps the refresh token itself: the answer to an app sign-in code
/// (`/api/auth/cli/token`) and to a refresh that presented its token in the body. The next
/// refresh must present **this** `refresh_token`; the one before it is spent.
///
/// No `Debug`: it holds a credential.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AppSessionResponse {
    pub access_token: String,
    pub refresh_token: String,
    pub user: UserResponse,
}

/// `POST /api/auth/refresh` in body mode: rotate the presented token and answer its successor in
/// the body. The same `401`s as the cookie path and codes ([`RefreshRefusal`]), with no `Set-Cookie` on any of them.
pub async fn refresh_in_body(state: &AppState, presented: &str) -> Response {
    let outcome = rotate(&state.db, presented, state.config.refresh_token_expiry_days).await;
    let rotated = match outcome {
        Ok(RotateOutcome::Rotated(rotated)) => rotated,
        Ok(RotateOutcome::Superseded) => {
            return AppError::RefreshRefused(RefreshRefusal::Superseded).into_response();
        }
        Err(err) => return err.into_response(),
    };
    match encode_token(&rotated.user, &state.config) {
        Ok(access_token) => Json(AppSessionResponse {
            access_token,
            refresh_token: rotated.plaintext,
            user: rotated.user.into(),
        })
        .into_response(),
        Err(err) => err.into_response(),
    }
}
