//! The one `Authorization: Bearer` seam: parsing the header and resolving a **delegated**
//! credential (a `tcgl_` API key or a `tcgo_` OAuth access token) to its owner.
//!
//! Three consumers share it so they can never key or authenticate the same request
//! differently: the per-user rate limiter (`ratelimit::per_user`, which resolves first and
//! stashes the outcome in the request extensions), the REST extractors
//! (`auth::extractor::resolve_principal`, at [`OAuthAudience::Api`]) and the MCP endpoint's
//! middleware (`mcp::auth`, at [`OAuthAudience::Mcp`]).
//!
//! The limiter's stash takes one of three shapes, each pinned to the exact credential by
//! its SHA-256 (`matches`), so a mis-wired stash can never authenticate the wrong principal:
//! a [`PreresolvedApiKey`] or [`PreresolvedOAuthToken`] for a live credential, or an
//! [`UnresolvedDelegated`] marker for one the lookup found dead or unknown — which the
//! consumers answer with their usual `401` without querying again, so a junk delegated
//! bearer costs one lookup, not two.

use axum::http::{Extensions, HeaderMap, header::AUTHORIZATION};

use crate::{
    auth::{
        api_key::{self, KEY_PLAINTEXT_PREFIX, PreresolvedApiKey, ResolvedApiKey},
        secret::sha256_hex,
    },
    error::AppError,
    oauth::{self, OAuthAudience, PreresolvedOAuthToken, ResolvedOAuthToken},
    state::AppState,
};

/// The credential of an `Authorization: Bearer <credential>` header: trimmed and non-empty.
/// `None` for no header, a non-UTF-8 value, another scheme or an empty credential.
pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// The per-user limiter's negative result: it looked this delegated credential up and found
/// no live key or token. Stashed in the request extensions so the consumer answers `401`
/// straight away instead of repeating the lookup. Only a definitive miss is stashed — a
/// lookup *error* is not, so the consumer still retries it.
#[derive(Debug, Clone)]
pub struct UnresolvedDelegated {
    /// SHA-256 hex of the presented credential the lookup missed.
    token_hash: String,
}

impl UnresolvedDelegated {
    pub fn for_token(presented: &str) -> Self {
        Self {
            token_hash: sha256_hex(presented),
        }
    }

    /// Whether this marker was made for `presented`.
    pub fn matches(&self, presented: &str) -> bool {
        sha256_hex(presented) == self.token_hash
    }
}

/// A delegated credential authenticated at one audience.
pub enum DelegatedCredential {
    ApiKey(ResolvedApiKey),
    OAuth(ResolvedOAuthToken),
}

fn invalid_api_key() -> AppError {
    AppError::Unauthorized("invalid or expired api key".to_string())
}

fn invalid_access_token() -> AppError {
    AppError::Unauthorized("invalid or expired access token".to_string())
}

/// Whether the limiter already found `token` dead.
fn known_dead(extensions: &Extensions, token: &str) -> bool {
    extensions
        .get::<UnresolvedDelegated>()
        .is_some_and(|miss| miss.matches(token))
}

/// Authenticate `token` as a delegated credential, `OAuth` tokens at `audience`.
///
/// `None` when the token carries neither delegated label (a session JWT, or anything else
/// — the caller decides). A `tcgo_` token while OAuth is off is a plain `401` with no
/// lookup. Otherwise the limiter's stash for this exact credential is consumed when there
/// is one (a live resolution stamps `last_used_at` here, at authentication, never in the
/// limiter; a miss is the `401`), and a fresh lookup happens only when there is none (the
/// limiter off, a route outside it, extractor-level tests).
pub async fn authenticate_delegated(
    state: &AppState,
    extensions: &Extensions,
    token: &str,
    audience: OAuthAudience,
) -> Option<Result<DelegatedCredential, AppError>> {
    if token.starts_with(KEY_PLAINTEXT_PREFIX) {
        if known_dead(extensions, token) {
            return Some(Err(invalid_api_key()));
        }
        let resolved = match extensions.get::<PreresolvedApiKey>() {
            Some(pre) if pre.matches(token) => {
                pre.touch(&state.db).await;
                Ok(pre.resolved.clone())
            }
            _ => api_key::resolve(&state.db, token).await,
        };
        return Some(resolved.map(DelegatedCredential::ApiKey));
    }

    if token.starts_with(oauth::ACCESS_TOKEN_PREFIX) {
        if !state.config.oauth_enabled() || known_dead(extensions, token) {
            return Some(Err(invalid_access_token()));
        }
        // `authenticate` is the audience check (and the last-used stamp), so a stashed
        // resolution of a token for the other resource is refused exactly like a fresh one.
        let resolved = match extensions.get::<PreresolvedOAuthToken>() {
            Some(pre) if pre.matches(token) => pre.authenticate(&state.db, audience).await,
            _ => oauth::resolve_access_token(&state.db, token, audience).await,
        };
        return Some(resolved.map(DelegatedCredential::OAuth));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_str(value).expect("header"));
        headers
    }

    #[test]
    fn parses_only_a_non_empty_bearer_credential() {
        assert_eq!(bearer_token(&headers("Bearer abc")), Some("abc"));
        assert_eq!(bearer_token(&headers("Bearer  abc  ")), Some("abc"));
        assert_eq!(bearer_token(&headers("Bearer ")), None);
        assert_eq!(bearer_token(&headers("Basic abc")), None);
        assert_eq!(bearer_token(&HeaderMap::new()), None);
    }

    #[test]
    fn a_miss_marker_matches_only_its_own_credential() {
        let miss = UnresolvedDelegated::for_token("tcgo_one");
        assert!(miss.matches("tcgo_one"));
        assert!(!miss.matches("tcgo_two"));
    }

    async fn state() -> AppState {
        let config = crate::config::Config {
            oauth_explicitly_enabled: true,
            ..crate::test_support::test_config()
        };
        let db = crate::test_support::migrated_memory_db().await;
        let http = reqwest::Client::builder().build().expect("http");
        AppState::new(config, db, http.clone(), http, None).expect("state")
    }

    async fn live_key(state: &AppState) -> String {
        let user_id = crate::test_support::insert_user(&state.db, "bearer@example.com").await;
        api_key::issue_api_key(&state.db, user_id, "k", api_key::ApiKeyScope::Read, None)
            .await
            .expect("key")
            .plaintext
    }

    /// The limiter's miss marker is what answers: a stashed miss for *this* credential is
    /// the 401 without a lookup — proved by stashing one for a key that is actually live —
    /// while a marker for another credential is ignored and the key resolves.
    #[tokio::test]
    async fn a_stashed_miss_for_this_credential_is_a_401_without_a_lookup() {
        let state = state().await;
        let key = live_key(&state).await;

        let mut extensions = Extensions::new();
        extensions.insert(UnresolvedDelegated::for_token(&key));
        let answer = authenticate_delegated(&state, &extensions, &key, OAuthAudience::Api).await;
        assert!(matches!(answer, Some(Err(AppError::Unauthorized(_)))));

        let mut extensions = Extensions::new();
        extensions.insert(UnresolvedDelegated::for_token("tcgl_someone_else"));
        let answer = authenticate_delegated(&state, &extensions, &key, OAuthAudience::Api).await;
        assert!(matches!(answer, Some(Ok(DelegatedCredential::ApiKey(_)))));

        // The same for an OAuth token's label (the marker short-circuits before any query).
        let mut extensions = Extensions::new();
        extensions.insert(UnresolvedDelegated::for_token("tcgo_junk"));
        let answer =
            authenticate_delegated(&state, &extensions, "tcgo_junk", OAuthAudience::Mcp).await;
        assert!(matches!(answer, Some(Err(AppError::Unauthorized(_)))));

        // Neither label: not a delegated credential, the caller decides.
        assert!(
            authenticate_delegated(&state, &Extensions::new(), "a.b.c", OAuthAudience::Api)
                .await
                .is_none()
        );
    }
}
