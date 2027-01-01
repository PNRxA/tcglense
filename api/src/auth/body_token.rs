//! A refresh token presented in the JSON body instead of the cookie, by the packaged app — which
//! keeps it in the platform's secure storage and can't send a `SameSite=Lax` cookie cross-origin.

use std::convert::Infallible;

use axum::{
    body::to_bytes,
    extract::{FromRequest, Request},
    http::header::CONTENT_TYPE,
};

use crate::state::AppState;

/// Far more than `{"refresh_token": "<64 hex>"}` needs.
const MAX_BODY_BYTES: usize = 4 * 1024;

/// `Some` when the request names a `refresh_token` in a JSON body — it is then in **body mode**
/// and the cookie plays no part, even if the value is unusable (which is an invalid token, not a
/// reason to fall back). `None` is the cookie path.
///
/// Never rejects, because these routes took no body before: the SPA sends an empty one labelled
/// `application/json`, and any other body was ignored. With `APP_AUTH_REDIRECT_URIS` unset the
/// body isn't even read.
pub struct BodyRefreshToken(pub Option<String>);

impl FromRequest<AppState> for BodyRefreshToken {
    type Rejection = Infallible;

    async fn from_request(req: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let is_json = req
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"));
        if !state.config.app_sign_in_enabled() || !is_json {
            return Ok(Self(None));
        }
        let Ok(bytes) = to_bytes(req.into_body(), MAX_BODY_BYTES).await else {
            return Ok(Self(None));
        };
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
        Ok(Self(match body.get("refresh_token") {
            None | Some(serde_json::Value::Null) => None,
            Some(token) => Some(token.as_str().unwrap_or_default().to_string()),
        }))
    }
}
