//! The consent page's two calls: `POST /api/oauth/authorize/preview` and
//! `POST /api/oauth/authorize`.
//!
//! The browser lands on the SPA's `/oauth/authorize` page with the raw authorization
//! request in its query string; the page (once the user is signed in) relays those
//! parameters here. Both calls run the **same** [`oauth::authorize::validate`] — approving
//! never trusts that a preview happened — and both take [`SessionUser`]: an API key must
//! never be able to approve a grant (a leaked key would otherwise mint itself an OAuth
//! client), exactly as it can't manage keys.
//!
//! Neither call ever redirects the browser itself: each answers JSON naming where the page
//! should send it (`redirect_to`), or an HTTP error the page renders in place (an unknown
//! client or an unregistered redirect URI — the cases that must never redirect). A client
//! error the preview finds after verifying both is data for the page to render — the
//! error, its description, the host — with the error redirect offered behind an explicit
//! click: client registration is open, so a registered redirect URI proves nothing, and a
//! preview that navigated by itself would be an open redirector (RFC 9700 §4.11.2).

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};

use crate::{
    auth::extractor::SessionUser,
    error::AppError,
    extract::JsonBody,
    oauth::{
        self,
        audience::OAuthAudience,
        authorize::{
            AuthorizationError, AuthorizationRequest, CheckedAuthorization, ValidatedAuthorization,
        },
        clients, codes, redirect,
        scope::GrantedScope,
    },
    state::AppState,
};

// ---------- DTOs ----------

/// The raw authorization-request parameters, exactly as the consent page received them in
/// its query string. Every field is optional on the wire — validation decides what a
/// missing one means (an HTTP error for `client_id` / `redirect_uri`, an error redirect for
/// the rest).
#[derive(Debug, Default, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct OAuthAuthorizeParams {
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub client_id: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub response_type: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub scope: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub state: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub code_challenge: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub code_challenge_method: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub resource: Option<String>,
}

impl OAuthAuthorizeParams {
    fn as_request(&self) -> AuthorizationRequest<'_> {
        AuthorizationRequest {
            client_id: self.client_id.as_deref(),
            redirect_uri: self.redirect_uri.as_deref(),
            response_type: self.response_type.as_deref(),
            scope: self.scope.as_deref(),
            state: self.state.as_deref(),
            code_challenge: self.code_challenge.as_deref(),
            code_challenge_method: self.code_challenge_method.as_deref(),
            resource: self.resource.as_deref(),
        }
    }
}

/// The user's answer on the consent page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum OAuthDecision {
    Approve,
    Deny,
}

/// Body of `POST /api/oauth/authorize`: the same parameters as the preview, plus the
/// decision and an optional downgrade of the requested scope.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct OAuthAuthorizeRequest {
    #[serde(flatten)]
    pub params: OAuthAuthorizeParams,
    pub decision: OAuthDecision,
    /// `"read"` or `"read write"`: what the user actually grants. Omitted = everything
    /// requested. It may narrow a `read write` request to `read`, never widen one (`422`).
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub granted_scope: Option<String>,
}

/// Who is asking, for the consent screen. `name` is the client's self-declared display
/// name (sanitised, possibly absent — never trust it as identity); `redirect_host` is
/// where the code will actually be delivered, the one thing the user can verify.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct OAuthClientSummary {
    pub name: Option<String>,
    /// `host[:port]` of the redirect URI this request will deliver the code to.
    pub redirect_host: String,
    /// Whether that redirect URI is on a loopback host (an app on the user's own machine).
    pub loopback: bool,
}

/// Response of `POST /api/oauth/authorize/preview`: either the consent screen's contents,
/// or (for a request the client got wrong) the error to show in place, with where the
/// browser *may* go to report it — only on the user's explicit click, never by itself.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OAuthAuthorizePreview {
    Consent {
        client: OAuthClientSummary,
        /// The normalised requested scopes (`["read"]` or `["read", "write"]`).
        scopes: Vec<String>,
        /// The protected resource the token will be bound to.
        resource: String,
        /// Which resource that is: `"mcp"` (an assistant talking to the MCP endpoint) or
        /// `"api"` (an app calling the REST API, e.g. the command-line client).
        resource_kind: OAuthAudience,
        /// Whether this deployment runs thermal printers (`PRINTERS_ENABLED`), so the grant
        /// also covers the printer routes and tools. Sent with the consent data itself —
        /// never read from a separate config call — so the consent wording that must cover
        /// every power the grant gets can never render without it.
        printers: bool,
    },
    Redirect {
        /// Who asked and where the error would be delivered — the same summary the
        /// consent variant carries (`name` self-reported and sanitised, possibly null).
        client: OAuthClientSummary,
        /// The RFC 6749 §4.1.2.1 error code (e.g. `unsupported_response_type`,
        /// `invalid_request`, `invalid_scope`, `invalid_target`).
        error: String,
        /// Human-readable detail of `error`: a fixed, server-authored string that never
        /// quotes the request. Still rendered as text, never markup.
        error_description: String,
        /// The client's redirect URI carrying `error`, `error_description`, `state` and
        /// `iss` — the target of an explicit "return to the app" click, never followed
        /// automatically.
        redirect_to: String,
    },
}

/// Response of `POST /api/oauth/authorize`: where the consent page sends the browser next
/// (the client's redirect URI carrying `code` — or `error` — plus `state` and `iss`).
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct OAuthAuthorizeResponse {
    pub redirect_to: String,
}

// ---------- Handlers ----------

/// The consent page's "who is asking" card for `client` delivering to `redirect_uri`.
fn client_summary(
    client: &crate::entities::oauth_client::Model,
    redirect_uri: &str,
) -> OAuthClientSummary {
    OAuthClientSummary {
        name: clients::display_name(client),
        redirect_host: redirect::display_host(redirect_uri),
        loopback: redirect::is_loopback_uri(redirect_uri),
    }
}

fn consent(request: &ValidatedAuthorization, printers: bool) -> OAuthAuthorizePreview {
    OAuthAuthorizePreview::Consent {
        client: client_summary(&request.client, &request.redirect_uri),
        scopes: request.scope.tokens(),
        resource: request.resource.clone(),
        resource_kind: request.audience,
        printers,
    }
}

fn client_error(err: AuthorizationError) -> OAuthAuthorizePreview {
    OAuthAuthorizePreview::Redirect {
        client: client_summary(&err.client, &err.redirect_uri),
        error: err.error.to_string(),
        error_description: err.description,
        redirect_to: err.redirect_to,
    }
}

/// `POST /api/oauth/authorize/preview`
///
/// Validate the authorization request for the signed-in user and describe the consent
/// screen. `400` (no redirect target) for an unknown client or an unregistered redirect
/// URI; `200 {kind: "redirect"}` for any other client error (shown in place; its
/// `redirect_to` is followed only on the user's click); `200 {kind: "consent"}` when the
/// request is good.
pub async fn authorize_preview(
    State(state): State<AppState>,
    SessionUser(_user): SessionUser,
    JsonBody(params): JsonBody<OAuthAuthorizeParams>,
) -> Result<Json<OAuthAuthorizePreview>, AppError> {
    let checked = oauth::authorize::validate(&state.db, &state.config, params.as_request()).await?;
    Ok(Json(match checked {
        CheckedAuthorization::Valid(request) => consent(&request, state.config.printers_enabled),
        CheckedAuthorization::Redirect(err) => client_error(err),
    }))
}

/// Parse the consent page's optional scope downgrade. Only the two exact spellings are
/// accepted; anything wider than the request is a `422`.
fn granted_scope(raw: Option<&str>, requested: GrantedScope) -> Result<GrantedScope, AppError> {
    let granted = match raw {
        None => return Ok(requested),
        Some("read") => GrantedScope::Read,
        Some("read write") => GrantedScope::ReadWrite,
        Some(_) => {
            return Err(AppError::Validation(
                "granted_scope must be 'read' or 'read write'".to_string(),
            ));
        }
    };
    if granted > requested {
        return Err(AppError::Validation(
            "granted_scope may not exceed the requested scope".to_string(),
        ));
    }
    Ok(granted)
}

/// `POST /api/oauth/authorize`
///
/// Re-validate the request, then record the signed-in user's decision. Deny → the client's
/// redirect URI with `error=access_denied`; approve → a single-use code (bound to this
/// user, the client, the exact redirect URI, the PKCE challenge, the granted scope and the
/// resource). Validation runs the preview's same `validate`: an HTTP error, or — for a
/// client error, reachable only after the user clicked Allow/Deny — a `redirect_to`
/// carrying the error.
pub async fn authorize(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    JsonBody(body): JsonBody<OAuthAuthorizeRequest>,
) -> Result<Json<OAuthAuthorizeResponse>, AppError> {
    let issuer = state.config.oauth_issuer();
    let checked =
        oauth::authorize::validate(&state.db, &state.config, body.params.as_request()).await?;
    let request = match checked {
        CheckedAuthorization::Valid(request) => request,
        CheckedAuthorization::Redirect(err) => {
            return Ok(Json(OAuthAuthorizeResponse {
                redirect_to: err.redirect_to,
            }));
        }
    };

    let redirect_to = match body.decision {
        OAuthDecision::Deny => oauth::authorize::error_redirect(
            &request.redirect_uri,
            "access_denied",
            "the user denied the request",
            request.state.as_deref(),
            issuer,
        )?,
        OAuthDecision::Approve => {
            let scope = granted_scope(body.granted_scope.as_deref(), request.scope)?;
            let code =
                codes::issue(&state.db, user.id, user.session_version, &request, scope).await?;
            oauth::authorize::code_redirect(&request, &code, issuer)?
        }
    };
    Ok(Json(OAuthAuthorizeResponse { redirect_to }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn granted_scope_may_narrow_but_never_widen() {
        use GrantedScope::*;
        assert_eq!(granted_scope(None, ReadWrite).unwrap(), ReadWrite);
        assert_eq!(granted_scope(None, Read).unwrap(), Read);
        assert_eq!(granted_scope(Some("read"), ReadWrite).unwrap(), Read);
        assert_eq!(
            granted_scope(Some("read write"), ReadWrite).unwrap(),
            ReadWrite
        );
        assert!(granted_scope(Some("read write"), Read).is_err());
        assert!(granted_scope(Some("write"), ReadWrite).is_err());
        assert!(granted_scope(Some(""), ReadWrite).is_err());
    }
}
