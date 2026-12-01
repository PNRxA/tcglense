use axum::{
    extract::FromRequestParts,
    http::{header::AUTHORIZATION, request::Parts},
};
use sea_orm::EntityTrait;

use crate::{
    auth::{
        api_key::{self, ApiKeyScope, KEY_PLAINTEXT_PREFIX},
        jwt::decode_token,
    },
    entities::{prelude::User, user},
    error::{AppError, CredentialRefusal},
    oauth::{self, OAuthAudience},
    state::AppState,
};

/// How a request authenticated: an interactive session (a short-lived access JWT), a
/// long-lived API key (carrying its scope), or an OAuth access token issued for the REST
/// API resource (carrying its grant's scope, mapped onto the API-key scopes). The
/// extractors below key their authorization decisions off this — e.g. only a session may
/// manage keys or approve OAuth consents, and only a `read_write` key / `read write` grant
/// may drive a mutation. The two delegated credentials are separate variants so messages
/// (and any future rule) can tell them apart; today they are authorized identically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    Session,
    ApiKey(ApiKeyScope),
    OAuth(ApiKeyScope),
}

/// An authenticated principal: the resolved user plus how they authenticated.
pub struct Principal {
    pub user: user::Model,
    pub method: AuthMethod,
}

/// Resolve the `Authorization: Bearer <credential>` header to a [`Principal`].
///
/// The credential is an access JWT, an API key or an OAuth access token; they share the
/// header, so we branch on the API key's `tcgl_` label and the OAuth access token's
/// `tcgo_` label (a JWT — three dot-separated base64url segments — can never start with
/// either, so none can collide). An OAuth token is accepted only when OAuth is enabled
/// (otherwise it is a plain 401 with no lookup) and only at [`OAuthAudience::Api`] — a
/// token approved for the MCP endpoint is a 401 here. This is the one
/// seam the [`AuthUser`], [`WritableUser`], and [`SessionUser`] extractors share, so
/// every authenticated route resolves credentials identically.
pub(crate) async fn resolve_principal(
    parts: &Parts,
    state: &AppState,
) -> Result<Principal, AppError> {
    let header = parts
        .headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| AppError::Unauthorized("missing authorization header".to_string()))?;

    let token = header
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| AppError::Unauthorized("malformed authorization header".to_string()))?;

    if token.starts_with(KEY_PLAINTEXT_PREFIX) {
        // The per-user rate-limit middleware already resolved this key (one
        // key ⋈ user round-trip) and stashed the result in the request extensions;
        // reuse it instead of repeating the lookup. The `matches` guard pins the
        // resolution to this exact credential, and the fallback covers every path
        // the middleware doesn't run on (rate limiting disabled, a route outside
        // the limited group, extractor-level tests).
        let resolved = match parts.extensions.get::<api_key::PreresolvedApiKey>() {
            Some(pre) if pre.matches(token) => {
                // Consuming the resolution is the authentication, so the
                // (throttled, best-effort) last-used stamp lands here — never in
                // the middleware, whose resolve also runs for requests the
                // limiter then 429s or that no extractor ever authenticates.
                pre.touch(&state.db).await;
                pre.resolved.clone()
            }
            _ => api_key::resolve(&state.db, token).await?,
        };
        return Ok(Principal {
            user: resolved.user,
            method: AuthMethod::ApiKey(resolved.scope),
        });
    }

    if token.starts_with(oauth::ACCESS_TOKEN_PREFIX) {
        if !state.config.oauth_enabled() {
            return Err(AppError::Unauthorized(
                "invalid or expired access token".to_string(),
            ));
        }
        // Same reuse-the-stash pattern as the API key above; `authenticate` is what
        // checks the audience (and stamps `last_used_at`), so a stashed resolution of an
        // MCP-audience token is refused exactly like a fresh one.
        let resolved = match parts.extensions.get::<oauth::PreresolvedOAuthToken>() {
            Some(pre) if pre.matches(token) => {
                pre.authenticate(&state.db, OAuthAudience::Api).await?
            }
            _ => oauth::resolve_access_token(&state.db, token, OAuthAudience::Api).await?,
        };
        return Ok(Principal {
            user: resolved.user,
            method: AuthMethod::OAuth(resolved.scope),
        });
    }

    let claims = decode_token(token, &state.config)?;
    let user_id: i32 = claims
        .sub
        .parse()
        .map_err(|_| AppError::Unauthorized("invalid token subject".to_string()))?;

    let user = User::find_by_id(user_id)
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::Unauthorized("user no longer exists".to_string()))?;

    // Password reset increments this server-side generation. Comparing it on
    // every authenticated request makes already-minted JWTs stop working
    // immediately instead of remaining live until their `exp` time.
    if claims.session_version != user.session_version {
        return Err(AppError::Unauthorized("session has expired".to_string()));
    }

    Ok(Principal {
        user,
        method: AuthMethod::Session,
    })
}

/// Authenticates a **read** request via `Authorization: Bearer <token>`, accepting
/// either an interactive session JWT or **any** valid API key (read or read_write).
/// The wrapped `user::Model` is the request's owner, scoping every query. This is
/// the extractor for read endpoints (and the batch-count POSTs, which are reads).
pub struct AuthUser(pub user::Model);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(AuthUser(resolve_principal(parts, state).await?.user))
    }
}

/// Authenticates a **mutating** request. Accepts a session JWT, a `read_write` API key
/// or an OAuth token whose grant includes `write`; a valid but **read-only** key or
/// grant is authenticated yet not permitted, so it
/// is rejected with `403 Forbidden` (not 401 — the credential is real, it just lacks
/// the scope). Every collection/wish-list write handler uses this instead of
/// [`AuthUser`], so a read-only key can never drive a mutation.
pub struct WritableUser(pub user::Model);

impl FromRequestParts<AppState> for WritableUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let principal = resolve_principal(parts, state).await?;
        match principal.method {
            AuthMethod::ApiKey(scope) if !scope.permits_write() => {
                return Err(refused(
                    CredentialRefusal::ReadOnlyCredential,
                    "this api key is read-only; a read_write key is required to modify data",
                ));
            }
            AuthMethod::OAuth(scope) if !scope.permits_write() => {
                return Err(refused(
                    CredentialRefusal::ReadOnlyCredential,
                    "this app was granted read-only access; re-authorise it with write \
                     access to modify data",
                ));
            }
            AuthMethod::Session | AuthMethod::ApiKey(_) | AuthMethod::OAuth(_) => {}
        }
        Ok(WritableUser(principal.user))
    }
}

/// Authenticates a request that must come from a real interactive **session** (a
/// JWT), never a delegated credential. An otherwise-valid API key **or OAuth access
/// token** is rejected with `403 Forbidden`. Used for API-key management
/// (create/list/revoke), OAuth consent and grant management, and every other
/// session-only route, so a compromised key or token can neither mint more credentials
/// nor enumerate/revoke its siblings.
pub struct SessionUser(pub user::Model);

impl FromRequestParts<AppState> for SessionUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let principal = resolve_principal(parts, state).await?;
        match principal.method {
            AuthMethod::Session => Ok(SessionUser(principal.user)),
            AuthMethod::ApiKey(_) => Err(refused(
                CredentialRefusal::SessionRequired,
                "api keys cannot manage api keys; sign in to manage keys",
            )),
            AuthMethod::OAuth(_) => Err(refused(
                CredentialRefusal::SessionRequired,
                "an app's oauth access token cannot use this route; sign in to TCGLense \
                 to do this yourself",
            )),
        }
    }
}

/// Authenticates a request that **may** be anonymous: a guest-facing route that still wants
/// to know who the caller is when they happen to be signed in.
///
/// The play table is the surface that needs it — a room's join / deck-load / socket routes
/// are usable by a guest with nothing but a display name, yet a signed-in joiner must be
/// recognised so their seat is tied to their account (and so "load one of *my* decks" can
/// mean anything at all). No `Authorization` header at all is `None`; a header that is
/// present but bad is still the usual `401`, never silently a guest — otherwise an expired
/// token would quietly downgrade a player to an anonymous stranger mid-session.
///
/// Session-only in the same sense as [`SessionUser`]: a valid API key or OAuth access token
/// is a `403`, because play is an interactive SPA feature and a delegated credential has no
/// business taking a seat.
pub struct MaybeUser(pub Option<user::Model>);

impl FromRequestParts<AppState> for MaybeUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if parts.headers.get(AUTHORIZATION).is_none() {
            return Ok(MaybeUser(None));
        }
        let principal = resolve_principal(parts, state).await?;
        match principal.method {
            AuthMethod::Session => Ok(MaybeUser(Some(principal.user))),
            AuthMethod::ApiKey(_) => Err(refused(
                CredentialRefusal::SessionRequired,
                "api keys cannot join a play table; sign in to take a seat",
            )),
            AuthMethod::OAuth(_) => Err(refused(
                CredentialRefusal::SessionRequired,
                "an app's oauth access token cannot join a play table; sign in to take a seat",
            )),
        }
    }
}

/// A delegated credential's `403`, carrying the stable `code` clients branch on.
fn refused(reason: CredentialRefusal, message: &str) -> AppError {
    AppError::CredentialRefused {
        reason,
        message: message.to_string(),
    }
}
