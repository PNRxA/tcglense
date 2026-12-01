//! Access and refresh tokens: issue a pair, resolve an access token (the seam the REST
//! extractors and the MCP endpoint authenticate through), rotate a refresh token, revoke by
//! token (RFC 7009), prune.
//!
//! Both are opaque `<label><64 hex>` values stored only as SHA-256 hex (see
//! [`crate::auth::secret`]) — the same design, and for the same reasons, as API keys: a
//! uniformly random secret needs a fast hash, not argon2, and a single indexed lookup
//! resolves it. Revocation is the grant's `revoked_at`, judged on every resolution.
//!
//! An access token is **audience-bound** to the resource its grant was approved for
//! ([`OAuthAudience`]): every consumer names the audience it serves —
//! [`resolve_access_token`]`(…, OAuthAudience::Api)` in the REST extractors,
//! `OAuthAudience::Mcp` at the MCP endpoint — and a token for the other one is a `401`.

use chrono::{Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    Set, TransactionTrait, sea_query::Expr,
};

use crate::{
    auth::{
        api_key::ApiKeyScope,
        secret::{generate_secret, sha256_hex},
    },
    entities::{
        oauth_client, oauth_grant, oauth_token,
        prelude::{OauthGrant, OauthToken, User},
        user,
    },
    error::AppError,
};

use super::{
    audience::OAuthAudience,
    error::{OAuthError, OAuthErrorCode, OAuthFailure},
    grants,
    scope::GrantedScope,
};

/// The label prefixing every OAuth access token. Deliberately not `tcgl_` (the API-key
/// label), so an access token can never be mistaken for a key: the REST extractors, the
/// per-user rate limiter and the MCP endpoint all branch on this one separately.
pub const ACCESS_TOKEN_PREFIX: &str = "tcgo_";
/// The label prefixing every OAuth refresh token.
pub const REFRESH_TOKEN_PREFIX: &str = "tcgr_";

/// Access-token lifetime (the `expires_in` of every token response).
pub const ACCESS_TOKEN_TTL: Duration = Duration::hours(1);
/// Refresh-token lifetime, counted from each token's own issue (every use rotates it).
pub const REFRESH_TOKEN_TTL: Duration = Duration::days(60);

/// How long after a refresh token was spent a second presentation is still treated as a
/// benign race (two near-simultaneous refreshes from one client — the loser gets
/// `invalid_grant` but the grant survives) rather than a replay that revokes the grant.
/// The OAuth analogue of `auth::refresh`'s `Superseded` outcome: there the browser keeps
/// its newer cookie; here the client keeps the pair the winning request returned.
pub const REFRESH_REUSE_GRACE: Duration = Duration::seconds(5);

/// Expired refresh tokens are kept this long past their expiry before the prune deletes
/// them, so [`grants::prune_dead`] can tell a long-lapsed grant from a freshly lapsed one.
const EXPIRED_REFRESH_RETENTION: Duration = Duration::days(30);

/// `oauth_tokens.kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Access,
    Refresh,
}

impl TokenKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Access => "access",
            Self::Refresh => "refresh",
        }
    }
}

/// A freshly issued token pair — the plaintexts leave the server exactly once, in the
/// token response.
#[derive(Debug)]
pub struct IssuedTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: i64,
    pub scope: GrantedScope,
}

/// The result of authenticating a presented access token: the owning user, the granted
/// scope (as the API-key scope the REST surface already authorizes with), the grant and
/// the audience it was approved for.
#[derive(Debug, Clone)]
pub struct ResolvedOAuthToken {
    pub user: user::Model,
    pub scope: ApiKeyScope,
    #[cfg_attr(not(test), allow(dead_code))] // read by the MCP endpoint (a later change)
    pub grant_id: i32,
    pub audience: OAuthAudience,
}

/// A [`ResolvedOAuthToken`] resolved **without** the `last_used_at` stamp and **without**
/// an audience check — the shape the per-user rate limiter resolves first and stashes in
/// the request extensions, exactly like [`crate::auth::api_key::PreresolvedApiKey`]. The
/// consumer checks [`Self::matches`] against the credential it was handed, then calls
/// [`Self::authenticate`] with the audience it serves (which checks it and stamps).
#[derive(Debug, Clone)]
pub struct PreresolvedOAuthToken {
    token_hash: String,
    grant: oauth_grant::Model,
    pub resolved: ResolvedOAuthToken,
}

impl PreresolvedOAuthToken {
    /// Whether this resolution was made for `presented` (hash comparison).
    pub fn matches(&self, presented: &str) -> bool {
        sha256_hex(presented) == self.token_hash
    }

    /// The resource the token's grant was approved for.
    pub fn audience(&self) -> OAuthAudience {
        self.resolved.audience
    }

    /// Best-effort, throttled `last_used_at` stamp on the grant.
    pub async fn touch(&self, db: &DatabaseConnection) {
        grants::touch_last_used(db, &self.grant).await;
    }

    /// Consume the resolution as an authentication at `audience`: a token issued for the
    /// other resource is the same generic `401` as an unknown one; otherwise the grant's
    /// `last_used_at` is stamped (throttled) and the resolution returned. The only way a
    /// pre-resolution becomes a principal, so no consumer can skip the audience check.
    pub async fn authenticate(
        &self,
        db: &DatabaseConnection,
        audience: OAuthAudience,
    ) -> Result<ResolvedOAuthToken, AppError> {
        if self.audience() != audience {
            return Err(invalid_access_token());
        }
        self.touch(db).await;
        Ok(self.resolved.clone())
    }
}

fn invalid_access_token() -> AppError {
    AppError::Unauthorized("invalid or expired access token".to_string())
}

async fn insert_token<C: ConnectionTrait>(
    db: &C,
    grant_id: i32,
    kind: TokenKind,
) -> Result<String, AppError> {
    let (prefix, ttl) = match kind {
        TokenKind::Access => (ACCESS_TOKEN_PREFIX, ACCESS_TOKEN_TTL),
        TokenKind::Refresh => (REFRESH_TOKEN_PREFIX, REFRESH_TOKEN_TTL),
    };
    let plaintext = format!("{prefix}{}", generate_secret());
    let now = Utc::now();
    oauth_token::ActiveModel {
        grant_id: Set(grant_id),
        kind: Set(kind.as_str().to_string()),
        token_hash: Set(sha256_hex(&plaintext)),
        expires_at: Set(now + ttl),
        consumed_at: Set(None),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await?;
    Ok(plaintext)
}

/// Issue an access + refresh pair under `grant`, in the caller's connection (the code
/// exchange and the refresh rotation both run it inside their claiming transaction, so a
/// failed insert un-spends the code / refresh token).
pub async fn issue_pair<C: ConnectionTrait>(
    db: &C,
    grant: &oauth_grant::Model,
) -> Result<IssuedTokens, AppError> {
    let access_token = insert_token(db, grant.id, TokenKind::Access).await?;
    let refresh_token = insert_token(db, grant.id, TokenKind::Refresh).await?;
    Ok(IssuedTokens {
        access_token,
        refresh_token,
        expires_in: ACCESS_TOKEN_TTL.num_seconds(),
        scope: GrantedScope::from_stored(&grant.scope),
    })
}

/// Resolve a presented access token for the per-user rate limiter, **for any audience**:
/// unknown / expired / revoked-grant / ownerless / an unclassifiable stored resource →
/// `Ok(None)` (the consumer owns the 401). Does **not** stamp `last_used_at` nor check
/// the audience — see [`PreresolvedOAuthToken::authenticate`].
pub async fn resolve_for_rate_limit(
    db: &DatabaseConnection,
    presented: &str,
) -> Result<Option<PreresolvedOAuthToken>, AppError> {
    if !presented.starts_with(ACCESS_TOKEN_PREFIX) {
        return Ok(None);
    }
    let token_hash = sha256_hex(presented);
    let Some((token, Some(grant))) = OauthToken::find()
        .filter(oauth_token::Column::TokenHash.eq(&token_hash))
        .filter(oauth_token::Column::Kind.eq(TokenKind::Access.as_str()))
        .find_also_related(OauthGrant)
        .one(db)
        .await?
    else {
        return Ok(None);
    };
    if token.expires_at <= Utc::now() || grant.revoked_at.is_some() {
        return Ok(None);
    }
    let Some(audience) = OAuthAudience::of_stored(&grant.resource) else {
        return Ok(None);
    };
    let Some(user) = User::find_by_id(grant.user_id).one(db).await? else {
        return Ok(None);
    };
    let scope = GrantedScope::from_stored(&grant.scope).to_api_key_scope();
    let grant_id = grant.id;
    Ok(Some(PreresolvedOAuthToken {
        token_hash,
        grant,
        resolved: ResolvedOAuthToken {
            user,
            scope,
            grant_id,
            audience,
        },
    }))
}

/// Resolve a presented access token to its owner + scope **at `audience`** — the
/// authentication seam of every token consumer (`OAuthAudience::Api` in the REST
/// extractors, `OAuthAudience::Mcp` at the MCP endpoint). Unknown, expired, issued under
/// a revoked grant, or issued for the other resource → `401` (one message for all).
/// Best-effort stamps the grant's `last_used_at` (throttled to once a minute).
pub async fn resolve_access_token(
    db: &DatabaseConnection,
    presented: &str,
    audience: OAuthAudience,
) -> Result<ResolvedOAuthToken, AppError> {
    resolve_for_rate_limit(db, presented)
        .await?
        .ok_or_else(invalid_access_token)?
        .authenticate(db, audience)
        .await
}

/// RFC 7009 revocation: if `presented` is an access or refresh token on record (live,
/// rotated out or expired alike) whose grant belongs to `client`, revoke that grant —
/// killing every token it issued. Anything else (an unknown token, another client's, a
/// value with neither label) changes nothing. Returns whether a grant was matched, for
/// tests and logs only: the endpoint answers the same either way.
pub async fn revoke_by_token(
    db: &DatabaseConnection,
    presented: &str,
    client: &oauth_client::Model,
) -> Result<bool, AppError> {
    if !(presented.starts_with(ACCESS_TOKEN_PREFIX) || presented.starts_with(REFRESH_TOKEN_PREFIX))
    {
        return Ok(false);
    }
    let Some((_, Some(grant))) = OauthToken::find()
        .filter(oauth_token::Column::TokenHash.eq(sha256_hex(presented)))
        .find_also_related(OauthGrant)
        .one(db)
        .await?
    else {
        return Ok(false);
    };
    if grant.client_id != client.id {
        return Ok(false);
    }
    grants::revoke_by_id(db, grant.id).await?;
    Ok(true)
}

/// What the rotation transaction decided. Rejections are data until after commit, so a
/// reuse-triggered grant revocation is never rolled back just because the answer is an
/// error (the `auth::refresh` pattern).
enum RotateDecision {
    Rotated(IssuedTokens),
    Rejected(OAuthError),
}

/// Rotate a refresh token presented by `client`: spend it atomically and issue a new
/// access + refresh pair in the same transaction.
///
/// * unknown / expired / another client's / under a revoked grant → `invalid_grant`;
/// * already spent within [`REFRESH_REUSE_GRACE`] → `invalid_grant`, grant untouched (a
///   benign double-submit);
/// * already spent before that → `invalid_grant` **and the grant is revoked** (reuse of a
///   rotated-out token means it leaked — RFC 9700 §4.14.2);
/// * `requested_scope` differing from the grant's → `invalid_scope` (narrowing on refresh
///   is not supported: the client re-authorizes for a narrower grant instead);
/// * `resource` not the grant's → `invalid_target`.
pub async fn rotate_refresh(
    db: &DatabaseConnection,
    presented: &str,
    client: &oauth_client::Model,
    requested_scope: Option<GrantedScope>,
    resource: Option<&str>,
) -> Result<IssuedTokens, OAuthFailure> {
    if !presented.starts_with(REFRESH_TOKEN_PREFIX) {
        return Err(OAuthError::invalid_grant().into());
    }
    let token_hash = sha256_hex(presented);
    let txn = db.begin().await?;
    let decision =
        rotate_in_transaction(&txn, &token_hash, client, requested_scope, resource).await?;
    txn.commit().await?;
    match decision {
        RotateDecision::Rotated(issued) => Ok(issued),
        RotateDecision::Rejected(err) => Err(err.into()),
    }
}

async fn rotate_in_transaction<C: ConnectionTrait>(
    db: &C,
    token_hash: &str,
    client: &oauth_client::Model,
    requested_scope: Option<GrantedScope>,
    resource: Option<&str>,
) -> Result<RotateDecision, AppError> {
    let reject = || Ok(RotateDecision::Rejected(OAuthError::invalid_grant()));
    let Some((token, Some(grant))) = OauthToken::find()
        .filter(oauth_token::Column::TokenHash.eq(token_hash))
        .filter(oauth_token::Column::Kind.eq(TokenKind::Refresh.as_str()))
        .find_also_related(OauthGrant)
        .one(db)
        .await?
    else {
        return reject();
    };
    if grant.client_id != client.id || grant.revoked_at.is_some() {
        return reject();
    }

    let now = Utc::now();
    if let Some(consumed_at) = token.consumed_at {
        if now - consumed_at > REFRESH_REUSE_GRACE {
            tracing::warn!(
                grant_id = grant.id,
                "oauth refresh token reused after rotation; revoking the grant"
            );
            grants::revoke_by_id(db, grant.id).await?;
        }
        return reject();
    }
    if token.expires_at <= now {
        return reject();
    }

    let grant_scope = GrantedScope::from_stored(&grant.scope);
    if requested_scope.is_some_and(|s| s != grant_scope) {
        return Ok(RotateDecision::Rejected(OAuthError::new(
            OAuthErrorCode::InvalidScope,
            "a refresh may not change the grant's scope",
        )));
    }
    if resource.is_some_and(|r| !super::authorize::resource_matches(r, &grant.resource)) {
        return Ok(RotateDecision::Rejected(OAuthError::new(
            OAuthErrorCode::InvalidTarget,
            "the resource does not match the grant",
        )));
    }

    // Atomic single-use claim. A concurrent rotation that won first leaves zero rows here
    // (on Postgres this statement waits for the winner's commit): a benign race, so the
    // loser is refused without touching the grant.
    let claimed = OauthToken::update_many()
        .col_expr(oauth_token::Column::ConsumedAt, Expr::value(now))
        .filter(oauth_token::Column::Id.eq(token.id))
        .filter(oauth_token::Column::ConsumedAt.is_null())
        .exec(db)
        .await?;
    if claimed.rows_affected != 1 {
        return reject();
    }

    let issued = issue_pair(db, &grant).await?;
    super::clients::touch(db, client.id).await;
    Ok(RotateDecision::Rotated(issued))
}

/// Delete dead tokens: access tokens past expiry, and refresh tokens more than
/// [`EXPIRED_REFRESH_RETENTION`] past theirs. A spent-but-unexpired refresh token is kept —
/// it is what detects a later replay.
pub async fn prune_dead(db: &DatabaseConnection) -> Result<u64, AppError> {
    let now = Utc::now();
    let access = OauthToken::delete_many()
        .filter(oauth_token::Column::Kind.eq(TokenKind::Access.as_str()))
        .filter(oauth_token::Column::ExpiresAt.lte(now))
        .exec(db)
        .await?;
    let refresh = OauthToken::delete_many()
        .filter(oauth_token::Column::Kind.eq(TokenKind::Refresh.as_str()))
        .filter(oauth_token::Column::ExpiresAt.lte(now - EXPIRED_REFRESH_RETENTION))
        .exec(db)
        .await?;
    Ok(access.rows_affected + refresh.rows_affected)
}
