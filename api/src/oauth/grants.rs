//! Grants: one row per user approval of one client. Every token hangs off a grant, so a
//! grant's `revoked_at` is the single switch that kills all of them — the management
//! list's revoke, a code replay, a refresh-token reuse and a password reset all flip it.

use std::collections::HashSet;

use chrono::{Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
    sea_query::{Expr, Query},
};

use crate::{
    entities::{
        oauth_client, oauth_code, oauth_grant, oauth_token,
        prelude::{OauthClient, OauthCode, OauthGrant, OauthToken},
    },
    error::AppError,
};

use super::{scope::GrantedScope, tokens::TokenKind};

/// Only re-stamp `last_used_at` when the previous stamp is at least this old (the same
/// throttle API keys use), so a chatty client isn't a DB write per request.
const LAST_USED_THROTTLE_SECONDS: i64 = 60;

/// How long a dead grant (revoked, or whose refresh tokens have all expired) is kept before
/// the maintenance prune deletes it (and, by cascade, its tokens).
const DEAD_GRANT_RETENTION: Duration = Duration::days(30);

/// Insert a grant for an approved, just-exchanged code. `redirect_host` is the
/// `host[:port]` of the redirect URI that code was delivered to (what the connected-apps
/// list shows — the same host the consent page displayed).
pub async fn create<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    client_id: i32,
    scope: GrantedScope,
    resource: &str,
    redirect_host: &str,
) -> Result<oauth_grant::Model, AppError> {
    Ok(oauth_grant::ActiveModel {
        user_id: Set(user_id),
        client_id: Set(client_id),
        scope: Set(scope.as_oauth_str().to_string()),
        resource: Set(resource.to_string()),
        redirect_host: Set(redirect_host.to_string()),
        created_at: Set(Utc::now()),
        last_used_at: Set(None),
        revoked_at: Set(None),
        ..Default::default()
    }
    .insert(db)
    .await?)
}

/// Revoke one grant by id, whoever owns it (code replay / refresh reuse). Idempotent.
pub async fn revoke_by_id<C: ConnectionTrait>(db: &C, grant_id: i32) -> Result<(), AppError> {
    OauthGrant::update_many()
        .col_expr(oauth_grant::Column::RevokedAt, Expr::value(Utc::now()))
        .filter(oauth_grant::Column::Id.eq(grant_id))
        .filter(oauth_grant::Column::RevokedAt.is_null())
        .exec(db)
        .await?;
    Ok(())
}

/// Revoke `grant_id` if `user_id` owns it. `false` when no such grant exists for that user
/// (the caller answers 404 without revealing another user's ids); revoking an already
/// revoked grant is an idempotent `true` — mirroring `api_key::revoke`.
pub async fn revoke_for_user(
    db: &DatabaseConnection,
    grant_id: i32,
    user_id: i32,
) -> Result<bool, AppError> {
    let exists = OauthGrant::find_by_id(grant_id)
        .filter(oauth_grant::Column::UserId.eq(user_id))
        .one(db)
        .await?
        .is_some();
    if exists {
        revoke_by_id(db, grant_id).await?;
    }
    Ok(exists)
}

/// Revoke **every** grant a user holds and spend every authorization code still
/// outstanding for them, in the caller's connection — password reset folds this into the
/// same transaction as the session-generation bump and the API-key sweep, so account
/// recovery cuts off every OAuth client too (including one whose code was minted during
/// the compromise and not yet exchanged). Returns the number of grants revoked.
pub async fn revoke_all_for_user<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
) -> Result<u64, AppError> {
    let now = Utc::now();
    let revoked = OauthGrant::update_many()
        .col_expr(oauth_grant::Column::RevokedAt, Expr::value(now))
        .filter(oauth_grant::Column::UserId.eq(user_id))
        .filter(oauth_grant::Column::RevokedAt.is_null())
        .exec(db)
        .await?;
    OauthCode::update_many()
        .col_expr(oauth_code::Column::ConsumedAt, Expr::value(now))
        .filter(oauth_code::Column::UserId.eq(user_id))
        .filter(oauth_code::Column::ConsumedAt.is_null())
        .exec(db)
        .await?;
    Ok(revoked.rows_affected)
}

/// One live grant for the management list, with its client.
#[derive(Debug, Clone)]
pub struct GrantWithClient {
    pub grant: oauth_grant::Model,
    pub client: Option<oauth_client::Model>,
}

/// The user's **live** grants, newest first: not revoked, and still holding an unspent,
/// unexpired refresh token (a grant whose refresh chain has lapsed can never mint another
/// access token, so listing it would only invite a pointless revoke).
pub async fn list_live_for_user(
    db: &DatabaseConnection,
    user_id: i32,
) -> Result<Vec<GrantWithClient>, AppError> {
    let rows = OauthGrant::find()
        .filter(oauth_grant::Column::UserId.eq(user_id))
        .filter(oauth_grant::Column::RevokedAt.is_null())
        .order_by_desc(oauth_grant::Column::CreatedAt)
        .order_by_desc(oauth_grant::Column::Id)
        .find_also_related(OauthClient)
        .all(db)
        .await?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i32> = rows.iter().map(|(g, _)| g.id).collect();
    let live: HashSet<i32> = OauthToken::find()
        .select_only()
        .column(oauth_token::Column::GrantId)
        .filter(oauth_token::Column::GrantId.is_in(ids))
        .filter(oauth_token::Column::Kind.eq(TokenKind::Refresh.as_str()))
        .filter(oauth_token::Column::ConsumedAt.is_null())
        .filter(oauth_token::Column::ExpiresAt.gt(Utc::now()))
        .into_tuple::<i32>()
        .all(db)
        .await?
        .into_iter()
        .collect();
    Ok(rows
        .into_iter()
        .filter(|(g, _)| live.contains(&g.id))
        .map(|(grant, client)| GrantWithClient { grant, client })
        .collect())
}

/// Best-effort, throttled `last_used_at` stamp — called when an access token issued under
/// the grant authenticates a request. A failure never fails that request.
pub async fn touch_last_used(db: &DatabaseConnection, grant: &oauth_grant::Model) {
    let now = Utc::now();
    let due = grant
        .last_used_at
        .is_none_or(|prev| (now - prev) >= Duration::seconds(LAST_USED_THROTTLE_SECONDS));
    if !due {
        return;
    }
    let result = OauthGrant::update_many()
        .col_expr(oauth_grant::Column::LastUsedAt, Expr::value(now))
        .filter(oauth_grant::Column::Id.eq(grant.id))
        .exec(db)
        .await;
    if let Err(err) = result {
        tracing::debug!(error = %err, "failed to stamp oauth_grants.last_used_at (non-fatal)");
    }
}

/// Delete grants dead for [`DEAD_GRANT_RETENTION`]: revoked that long ago, or never revoked
/// but older than that and without a single refresh token left (refresh tokens are kept
/// until 30 days past their own expiry — see [`super::tokens::prune_dead`] — so "none left"
/// means the whole chain lapsed at least that long ago). Tokens go with them by cascade.
pub async fn prune_dead(db: &DatabaseConnection) -> Result<u64, AppError> {
    let cutoff = Utc::now() - DEAD_GRANT_RETENTION;
    let revoked = OauthGrant::delete_many()
        .filter(oauth_grant::Column::RevokedAt.lte(cutoff))
        .exec(db)
        .await?;
    let lapsed = OauthGrant::delete_many()
        .filter(oauth_grant::Column::RevokedAt.is_null())
        .filter(oauth_grant::Column::CreatedAt.lte(cutoff))
        .filter(
            oauth_grant::Column::Id.not_in_subquery(
                Query::select()
                    .column(oauth_token::Column::GrantId)
                    .from(oauth_token::Entity)
                    .and_where(oauth_token::Column::Kind.eq(TokenKind::Refresh.as_str()))
                    .to_owned(),
            ),
        )
        .exec(db)
        .await?;
    Ok(revoked.rows_affected + lapsed.rows_affected)
}
