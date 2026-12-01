//! Validating an authorization request — the one function the consent *preview* and the
//! *approve/deny* call both run, so approving never trusts that a preview happened.
//!
//! The order follows RFC 6749 §4.1.2.1. A request whose `client_id` is unknown, or whose
//! `redirect_uri` is missing or not registered for that client, is answered with an
//! ordinary HTTP error and **never** a redirect — redirecting there would turn the server
//! into an open redirector carrying an error to an unverified URI. Every later problem
//! (response type, PKCE, scope, resource) is reported *to the client* by redirecting to the
//! now-verified URI with `error`, `error_description`, `state` and `iss` (RFC 9207) — but
//! only once the user has clicked through: registration is open, so a registered redirect
//! URI is not a trusted one, and the preview hands the error to the consent page as data
//! ([`AuthorizationError`]) instead of a URL to follow on its own (RFC 9700 §4.11.2).

use url::Url;

use crate::{config::Config, entities::oauth_client, error::AppError};

use super::{
    audience::{OAuthAudience, UnknownResource},
    clients, pkce, redirect, scope,
};

/// The raw authorization-request parameters, exactly as the SPA's consent page received
/// them in its query string.
#[derive(Debug, Clone, Copy, Default)]
pub struct AuthorizationRequest<'a> {
    pub client_id: Option<&'a str>,
    pub redirect_uri: Option<&'a str>,
    pub response_type: Option<&'a str>,
    pub scope: Option<&'a str>,
    pub state: Option<&'a str>,
    pub code_challenge: Option<&'a str>,
    pub code_challenge_method: Option<&'a str>,
    pub resource: Option<&'a str>,
}

/// A request that passed every check: what a code gets bound to.
#[derive(Debug, Clone)]
pub struct ValidatedAuthorization {
    pub client: oauth_client::Model,
    /// The exact string presented (it must be presented again, identically, at the token
    /// endpoint; for a loopback URI it carries the client's actual port).
    pub redirect_uri: String,
    /// The normalised requested scope (`write` ⇒ `read`).
    pub scope: scope::GrantedScope,
    /// The protected resource the user is asked to approve (see [`OAuthAudience`]).
    pub audience: OAuthAudience,
    /// That resource's canonical URL — what the code (and later the grant) stores.
    pub resource: String,
    pub code_challenge: String,
    pub state: Option<String>,
}

/// A client error found after the client and its redirect URI were verified: what the
/// consent page shows in place, and the error redirect it offers behind an explicit click.
#[derive(Debug, Clone)]
pub struct AuthorizationError {
    /// The verified client (for its self-reported, sanitised display name).
    pub client: oauth_client::Model,
    /// The exact redirect URI presented (and verified as registered).
    pub redirect_uri: String,
    /// The RFC 6749 §4.1.2.1 `error` code.
    pub error: &'static str,
    /// The human-readable `error_description`.
    pub description: String,
    /// `redirect_uri` carrying `error`, `error_description`, `state` and `iss`.
    pub redirect_to: String,
}

/// The outcome of [`validate`] for a request whose client and redirect URI are verified.
#[derive(Debug, Clone)]
pub enum CheckedAuthorization {
    /// Everything holds: show the consent screen / mint the code.
    Valid(ValidatedAuthorization),
    /// A client-side error to report to the client's redirect URI — never by itself: the
    /// preview renders it and the user chooses to go back.
    Redirect(AuthorizationError),
}

/// Whether `presented` names the protected resource `canonical`: same scheme, host
/// (both compared case-insensitively — the URL parser lowercases them), port and path,
/// tolerating one trailing slash on the presented path, with no query or fragment.
pub fn resource_matches(presented: &str, canonical: &str) -> bool {
    let (Ok(p), Ok(c)) = (Url::parse(presented.trim()), Url::parse(canonical)) else {
        return false;
    };
    let path = p.path();
    let path = if path.len() > 1 {
        path.strip_suffix('/').unwrap_or(path)
    } else {
        path
    };
    p.scheme() == c.scheme()
        && p.host_str() == c.host_str()
        && p.port_or_known_default() == c.port_or_known_default()
        && path == c.path()
        && p.query().is_none()
        && p.fragment().is_none()
        && p.username().is_empty()
        && p.password().is_none()
}

/// Build the redirect that reports `error` to the client (RFC 6749 §4.1.2.1 + RFC 9207).
pub fn error_redirect(
    redirect_uri: &str,
    error: &str,
    description: &str,
    state: Option<&str>,
    issuer: &str,
) -> Result<String, AppError> {
    let mut params = vec![("error", error), ("error_description", description)];
    if let Some(state) = state {
        params.push(("state", state));
    }
    params.push(("iss", issuer));
    redirect::build(redirect_uri, &params)
        .ok_or_else(|| AppError::Internal("failed to build oauth redirect".to_string()))
}

/// Build the success redirect carrying the freshly minted `code`.
pub fn code_redirect(
    request: &ValidatedAuthorization,
    code: &str,
    issuer: &str,
) -> Result<String, AppError> {
    let mut params = vec![("code", code)];
    if let Some(state) = request.state.as_deref() {
        params.push(("state", state));
    }
    params.push(("iss", issuer));
    redirect::build(&request.redirect_uri, &params)
        .ok_or_else(|| AppError::Internal("failed to build oauth redirect".to_string()))
}

/// The `error_description` for `invalid_scope`. Every description `validate` reports is a
/// fixed, server-authored string that never quotes request input (see `validate`).
pub const INVALID_SCOPE_DESCRIPTION: &str =
    "unknown scope; supported scopes are read, write and offline_access";

/// Validate an authorization request (see the module docs for the order and outcomes).
///
/// Every `error_description` it reports — in the preview's data and the redirect URL alike —
/// is a fixed, server-authored string that never embeds request-supplied content.
pub async fn validate(
    db: &sea_orm::DatabaseConnection,
    config: &Config,
    request: AuthorizationRequest<'_>,
) -> Result<CheckedAuthorization, AppError> {
    // 1. The client and its redirect URI — failures here never redirect.
    let client = match request.client_id.filter(|s| !s.is_empty()) {
        Some(client_id) => clients::find(db, client_id).await?,
        None => None,
    };
    let Some(client) = client else {
        return Err(AppError::BadRequest(
            "unknown or missing client_id".to_string(),
        ));
    };
    let registered = clients::redirect_uris(&client);
    let Some(redirect_uri) = request
        .redirect_uri
        .filter(|uri| redirect::matches_registered(&registered, uri))
    else {
        return Err(AppError::BadRequest(
            "redirect_uri is missing or not registered for this client".to_string(),
        ));
    };

    // 2. Everything else is reported to the (now trusted) redirect URI.
    let issuer = config.oauth_issuer();
    let state = request.state;
    let redirect_error = |error: &'static str, description: &str| {
        let redirect_to = error_redirect(redirect_uri, error, description, state, issuer)?;
        Ok(CheckedAuthorization::Redirect(AuthorizationError {
            client: client.clone(),
            redirect_uri: redirect_uri.to_string(),
            error,
            description: description.to_string(),
            redirect_to,
        }))
    };

    if request.response_type != Some("code") {
        return redirect_error(
            "unsupported_response_type",
            "only response_type=code is supported",
        );
    }
    let Some(code_challenge) = request.code_challenge.filter(|c| !c.is_empty()) else {
        return redirect_error("invalid_request", "code_challenge is required (PKCE)");
    };
    if request.code_challenge_method != Some(pkce::METHOD_S256) {
        return redirect_error("invalid_request", "code_challenge_method must be S256");
    }
    if !pkce::is_valid_challenge(code_challenge) {
        return redirect_error(
            "invalid_request",
            "code_challenge must be a base64url-encoded SHA-256 digest",
        );
    }
    let scope = match scope::parse(request.scope) {
        Ok(scope) => scope,
        // A fixed, server-authored description — never the offending token: the preview
        // renders it on the real site beside the "Return to {host}" button, so an echo would
        // let an (openly registered) client put its own prose in the site's mouth.
        Err(scope::UnknownScope(_)) => {
            return redirect_error("invalid_scope", INVALID_SCOPE_DESCRIPTION);
        }
    };
    let audience = match OAuthAudience::from_requested(config, request.resource) {
        Ok(audience) => audience,
        Err(UnknownResource) => return redirect_error("invalid_target", "unknown resource"),
    };

    Ok(CheckedAuthorization::Valid(ValidatedAuthorization {
        client,
        redirect_uri: redirect_uri.to_string(),
        scope,
        audience,
        resource: audience.canonical_url(config),
        code_challenge: code_challenge.to_string(),
        state: state.map(str::to_string),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANON: &str = "https://tcglense.example/api/mcp";

    #[test]
    fn resource_matching_tolerates_case_and_one_trailing_slash() {
        for ok in [
            "https://tcglense.example/api/mcp",
            "https://tcglense.example/api/mcp/",
            "HTTPS://TCGLense.Example/api/mcp",
            "https://tcglense.example:443/api/mcp",
        ] {
            assert!(resource_matches(ok, CANON), "{ok} should match");
        }
        for bad in [
            "https://tcglense.example/api/mcp//",
            "https://tcglense.example/api/MCP",
            "https://tcglense.example/api",
            "https://tcglense.example/api/mcp?x=1",
            "https://tcglense.example/api/mcp#f",
            "http://tcglense.example/api/mcp",
            "https://tcglense.example:8443/api/mcp",
            "https://evil.example/api/mcp",
            "not a url",
        ] {
            assert!(!resource_matches(bad, CANON), "{bad} must not match");
        }
    }

    #[test]
    fn error_redirect_carries_error_state_and_iss() {
        let url = error_redirect(
            "https://claude.ai/cb?app=1",
            "invalid_scope",
            INVALID_SCOPE_DESCRIPTION,
            Some("xyz"),
            "https://tcglense.example",
        )
        .expect("build");
        let parsed = Url::parse(&url).expect("parse");
        let pairs: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
        assert_eq!(
            pairs,
            vec![
                ("app".into(), "1".into()),
                ("error".into(), "invalid_scope".into()),
                ("error_description".into(), INVALID_SCOPE_DESCRIPTION.into()),
                ("state".into(), "xyz".into()),
                ("iss".into(), "https://tcglense.example".into()),
            ]
        );
        // No state → no state parameter at all.
        let url = error_redirect("https://claude.ai/cb", "x", "y", None, "https://i").unwrap();
        assert!(!url.contains("state="));
    }
}
