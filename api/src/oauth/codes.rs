//! Authorization codes: minted when the user approves on the consent page, exchanged once
//! at the token endpoint.
//!
//! The store mirrors [`crate::auth::cli_auth`]: a 256-bit random code, only its SHA-256 hex
//! persisted, PKCE-bound, the verifier checked **before** the code is spent (a wrong
//! verifier can't burn a legitimate code), and an atomic conditional `UPDATE` on
//! `consumed_at` making the spend single-use. On top of that, OAuth 2.1 §4.1.3: presenting
//! an already-spent code revokes the grant its first exchange created.
//!
//! A password reset must cut off every OAuth client, including one racing it. A code
//! records the approving user's `session_version` (the `cli_auth` idiom), and the exchange
//! takes the reset's per-user lock (`auth::refresh::lock_user_session_state`) before it
//! claims the code and re-checks that generation under it. So whichever of the two commits
//! first, the other sees it: an exchange that wins the lock creates a grant the reset's
//! later sweep revokes; one that waits finds the code spent or its generation moved on.

use chrono::{Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    Set, TransactionTrait, sea_query::Expr,
};

use crate::{
    auth::{
        refresh::lock_user_session_state,
        secret::{generate_secret, sha256_hex},
    },
    entities::{
        oauth_client, oauth_code,
        prelude::{OauthCode, User},
    },
    error::AppError,
};

use super::{
    authorize::{ValidatedAuthorization, resource_matches},
    error::{OAuthError, OAuthErrorCode, OAuthFailure},
    grants, pkce,
    redirect::display_host,
    scope::GrantedScope,
    tokens::{self, IssuedTokens},
};

/// Lifetime of an authorization code: the browser hands it straight to the client's
/// callback, which exchanges it within seconds.
pub const CODE_TTL: Duration = Duration::seconds(120);

/// A spent or expired code is kept this long before the prune deletes it, so a late
/// replay still finds the row and revokes the grant it created.
const CODE_RETENTION: Duration = Duration::hours(24);

/// Mint a code for `user_id` approving `request` with `scope` (possibly narrower than
/// requested). `session_version` is the generation the approving session was validated
/// at (the `SessionUser` extractor checked it), so a reset that commits between that check
/// and this insert still makes the code unexchangeable. Returns the plaintext — the only
/// time it exists outside the redirect.
pub async fn issue(
    db: &DatabaseConnection,
    user_id: i32,
    session_version: i64,
    request: &ValidatedAuthorization,
    scope: GrantedScope,
) -> Result<String, AppError> {
    let plaintext = generate_secret();
    let now = Utc::now();
    oauth_code::ActiveModel {
        code_hash: Set(sha256_hex(&plaintext)),
        user_id: Set(user_id),
        client_id: Set(request.client.id),
        redirect_uri: Set(request.redirect_uri.clone()),
        code_challenge: Set(request.code_challenge.clone()),
        scope: Set(scope.as_oauth_str().to_string()),
        resource: Set(request.resource.clone()),
        session_version: Set(session_version),
        expires_at: Set(now + CODE_TTL),
        consumed_at: Set(None),
        grant_id: Set(None),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await?;
    Ok(plaintext)
}

/// The token request's `authorization_code` parameters.
#[derive(Debug, Clone, Copy)]
pub struct CodeExchange<'a> {
    pub code: &'a str,
    pub redirect_uri: &'a str,
    pub code_verifier: &'a str,
    pub resource: Option<&'a str>,
}

enum ExchangeDecision {
    Issued(IssuedTokens),
    Rejected(OAuthError),
}

/// Exchange a code presented by `client` for a new grant and its first token pair.
///
/// Every failure about the code itself — unknown, spent, expired, another client's, a
/// different `redirect_uri` string, a wrong verifier — is the same `invalid_grant`; a
/// `resource` that differs from the code's is `invalid_target` (checked last, so it reveals
/// nothing about a code the caller couldn't redeem anyway). A spent code additionally
/// revokes the grant its first exchange created. The verifier is checked before the spend,
/// and a code minted before the user's latest password reset is `invalid_grant` too.
pub async fn exchange(
    db: &DatabaseConnection,
    client: &oauth_client::Model,
    params: CodeExchange<'_>,
) -> Result<IssuedTokens, OAuthFailure> {
    let code_hash = sha256_hex(params.code);
    let txn = db.begin().await?;
    let decision = exchange_in_transaction(&txn, &code_hash, client, params).await?;
    txn.commit().await?;
    match decision {
        ExchangeDecision::Issued(issued) => Ok(issued),
        ExchangeDecision::Rejected(err) => Err(err.into()),
    }
}

async fn revoke_replayed<C: ConnectionTrait>(
    db: &C,
    code: &oauth_code::Model,
) -> Result<(), AppError> {
    if let Some(grant_id) = code.grant_id {
        tracing::warn!(
            grant_id,
            "oauth authorization code replayed; revoking its grant"
        );
        grants::revoke_by_id(db, grant_id).await?;
    }
    Ok(())
}

async fn exchange_in_transaction<C: ConnectionTrait>(
    db: &C,
    code_hash: &str,
    client: &oauth_client::Model,
    params: CodeExchange<'_>,
) -> Result<ExchangeDecision, AppError> {
    let reject = || Ok(ExchangeDecision::Rejected(OAuthError::invalid_grant()));
    let Some(code) = OauthCode::find()
        .filter(oauth_code::Column::CodeHash.eq(code_hash))
        .one(db)
        .await?
    else {
        return reject();
    };

    if code.consumed_at.is_some() {
        revoke_replayed(db, &code).await?;
        return reject();
    }
    let now = Utc::now();
    if code.expires_at <= now
        || code.client_id != client.id
        || code.redirect_uri != params.redirect_uri
        || !pkce::verify(params.code_verifier, &code.code_challenge)
    {
        return reject();
    }
    if params
        .resource
        .is_some_and(|r| !resource_matches(r, &code.resource))
    {
        return Ok(ExchangeDecision::Rejected(OAuthError::new(
            OAuthErrorCode::InvalidTarget,
            "the resource does not match the authorization request",
        )));
    }

    // Serialise with a password reset on the user row (see the module docs): take the
    // reset's lock, then re-read the session generation under it. A reset that committed
    // first has moved the generation on (and spent the code); one still waiting will see
    // the grant created below and revoke it. The lock is held until the caller commits.
    if !lock_user_session_state(db, code.user_id).await? {
        return reject();
    }
    let current_version = User::find_by_id(code.user_id)
        .one(db)
        .await?
        .map(|user| user.session_version);
    if current_version != Some(code.session_version) {
        return reject();
    }

    // Atomic single-use claim (`cli_auth::consume_code`'s idiom). Losing it means a
    // concurrent redemption of the same code won — a code used twice, so its grant goes.
    let claimed = OauthCode::update_many()
        .col_expr(oauth_code::Column::ConsumedAt, Expr::value(now))
        .filter(oauth_code::Column::Id.eq(code.id))
        .filter(oauth_code::Column::ConsumedAt.is_null())
        .exec(db)
        .await?;
    if claimed.rows_affected != 1 {
        if let Some(current) = OauthCode::find_by_id(code.id).one(db).await? {
            revoke_replayed(db, &current).await?;
        }
        return reject();
    }

    let scope = GrantedScope::from_stored(&code.scope);
    let grant = grants::create(
        db,
        code.user_id,
        client.id,
        scope,
        &code.resource,
        &display_host(&code.redirect_uri),
    )
    .await?;
    OauthCode::update_many()
        .col_expr(oauth_code::Column::GrantId, Expr::value(grant.id))
        .filter(oauth_code::Column::Id.eq(code.id))
        .exec(db)
        .await?;
    let issued = tokens::issue_pair(db, &grant).await?;
    super::clients::touch(db, client.id).await;
    Ok(ExchangeDecision::Issued(issued))
}

/// Delete codes that expired more than [`CODE_RETENTION`] ago (spent or not — both are
/// refused on use; the retention only keeps a late replay able to revoke its grant).
pub async fn prune_dead(db: &DatabaseConnection) -> Result<u64, AppError> {
    let result = OauthCode::delete_many()
        .filter(oauth_code::Column::ExpiresAt.lte(Utc::now() - CODE_RETENTION))
        .exec(db)
        .await?;
    Ok(result.rows_affected)
}
