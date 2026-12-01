//! API-key service backing the public programmatic API.
//!
//! An API key is a user-generated, long-lived opaque credential (the deliberate
//! counterpart to the short-lived access JWT): a signed-in user mints one from the
//! management UI and presents it as `Authorization: Bearer tcgl_<hex>` to reach
//! their own collection / wish-list endpoints from a script.
//!
//! Storage mirrors the refresh/email-token design (see [`super::refresh`]): the
//! key is 32 CSPRNG bytes hex-encoded behind a `tcgl_` label, only its SHA-256 hex
//! digest is persisted, and the plaintext is returned to the caller exactly once
//! (at creation) and never logged. Because the key is already uniformly random a
//! fast cryptographic hash (SHA-256) is the correct choice — argon2 is only for
//! low-entropy passwords — and it lets the auth path resolve a presented key with a
//! single indexed lookup on `token_hash`.
//!
//! Unlike email tokens a key is multi-use and not consumed on use, so resolution is
//! a plain `SELECT`; revocation is a soft `revoked_at` stamp (an audit trail, and
//! an in-flight request sees the revocation), and an optional `expires_at` bounds a
//! key's lifetime.

use chrono::{DateTime, Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, Set, TransactionTrait, prelude::DateTimeUtc,
    sea_query::Expr,
};

use crate::{
    entities::{api_key, prelude::ApiKey, prelude::User, user},
    error::AppError,
};

/// The human-visible label prefixing every key's plaintext (`tcgl_<hex>`). Also
/// what the extractor branches on to tell an API key from a JWT bearer token.
pub const KEY_PLAINTEXT_PREFIX: &str = "tcgl_";

/// How many hex chars of the key follow the `tcgl_` label in the stored display
/// prefix (`tcgl_` + 8 hex = 13 chars). 32 bits is enough to tell keys apart in the
/// UI, far too few to narrow the 256-bit secret.
const PREFIX_DISPLAY_HEX_LEN: usize = 8;

/// Only re-stamp `last_used_at` when the last recorded use is at least this old, so
/// a busy key doesn't incur a DB write on every single authenticated request.
const LAST_USED_THROTTLE_SECONDS: i64 = 60;

/// What an API key is allowed to do. Stored as a string discriminator and checked
/// at the authorization seam so a read-only key can't drive a mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKeyScope {
    /// GET-only: read the owner's collection / wish list.
    Read,
    /// Read plus mutate (upsert holdings, import/sync, save/forget a source).
    ReadWrite,
}

impl ApiKeyScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::ReadWrite => "read_write",
        }
    }

    /// Parse the stored/requested discriminator. Unknown values decay to the
    /// least-privileged `Read` (defence in depth — a garbled scope never grants
    /// write), so callers that must reject an unknown request value validate before
    /// calling here.
    pub fn from_str_lenient(value: &str) -> Self {
        match value {
            "read_write" => Self::ReadWrite,
            _ => Self::Read,
        }
    }

    /// Strict parse for a *request* value: an unrecognised scope is a 422 rather
    /// than a silent downgrade.
    pub fn parse_request(value: &str) -> Result<Self, AppError> {
        match value {
            "read" => Ok(Self::Read),
            "read_write" => Ok(Self::ReadWrite),
            other => Err(AppError::Validation(format!(
                "unknown scope '{other}' (expected 'read' or 'read_write')"
            ))),
        }
    }

    pub fn permits_write(self) -> bool {
        matches!(self, Self::ReadWrite)
    }
}

/// Generate a new opaque API key: the `tcgl_` label + 32 CSPRNG bytes, hex-encoded.
fn generate_key() -> String {
    format!("{KEY_PLAINTEXT_PREFIX}{}", super::secret::generate_secret())
}

/// The stored display prefix: `tcgl_` + the first [`PREFIX_DISPLAY_HEX_LEN`] hex
/// chars, so the UI can identify a key after the secret is gone.
fn display_prefix(plaintext: &str) -> String {
    plaintext
        .chars()
        .take(KEY_PLAINTEXT_PREFIX.len() + PREFIX_DISPLAY_HEX_LEN)
        .collect()
}

/// A freshly-minted key: the plaintext (shown to the user exactly once) and the
/// persisted row (for the creation response metadata).
#[derive(Debug)]
pub struct IssuedApiKey {
    pub plaintext: String,
    pub model: api_key::Model,
}

/// The result of authenticating a presented key: the owning user and the key's scope.
#[derive(Debug, Clone)]
pub struct ResolvedApiKey {
    pub user: user::Model,
    pub scope: ApiKeyScope,
}

/// A [`ResolvedApiKey`] the per-user rate-limit middleware already resolved for the
/// current request, stashed in the request extensions so the auth extractor reuses
/// it instead of repeating the identical lookup (which used to cost a keyed request
/// two extra point SELECTs — issue #413). Request-scoped by construction: extensions
/// die with the request, so there is no staleness window and nothing to invalidate.
///
/// Belt-and-braces, the resolution records which credential it belongs to (its
/// SHA-256, never the plaintext) and the extractor checks [`Self::matches`] before
/// trusting it — so even a future mis-wiring that stashed a resolution for a
/// different token could never authenticate the wrong principal.
#[derive(Debug, Clone)]
pub struct PreresolvedApiKey {
    /// SHA-256 hex of the presented plaintext this resolution was made for.
    token_hash: String,
    /// The live key row, carried so the **consumer** can stamp `last_used_at` at
    /// authentication time via [`Self::touch`]. The middleware that resolves the
    /// key deliberately does not stamp: `last_used_at` documents the key's most
    /// recent *authentication*, so a request the limiter 429s — or one on a route
    /// that never runs an auth extractor — must leave it untouched.
    key: api_key::Model,
    pub resolved: ResolvedApiKey,
}

impl PreresolvedApiKey {
    /// Whether this resolution was made for `presented` (hash comparison — the
    /// plaintext is never stored).
    pub fn matches(&self, presented: &str) -> bool {
        super::secret::sha256_hex(presented) == self.token_hash
    }

    /// Best-effort, throttled `last_used_at` stamp — called by the auth extractor
    /// exactly when a request authenticates with this key (see the `key` field).
    pub async fn touch(&self, db: &DatabaseConnection) {
        touch_last_used(db, self.key.clone()).await;
    }
}

/// Mint a new key for `user_id`, persisting only its hash. Returns the plaintext
/// exactly once (the only time it ever leaves this module).
///
/// This is the bare insert, for callers with no session to check (seeding, tests). The
/// `POST /api/auth/api-keys` handler goes through [`issue_for_session`], which serialises
/// with a password reset.
pub async fn issue_api_key<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    name: &str,
    scope: ApiKeyScope,
    expires_at: Option<DateTimeUtc>,
) -> Result<IssuedApiKey, AppError> {
    let plaintext = generate_key();
    let now = Utc::now();

    let model = api_key::ActiveModel {
        user_id: Set(user_id),
        token_hash: Set(super::secret::sha256_hex(&plaintext)),
        name: Set(name.to_string()),
        key_prefix: Set(display_prefix(&plaintext)),
        scope: Set(scope.as_str().to_string()),
        created_at: Set(now),
        last_used_at: Set(None),
        expires_at: Set(expires_at),
        revoked_at: Set(None),
        ..Default::default()
    }
    .insert(db)
    .await?;

    Ok(IssuedApiKey { plaintext, model })
}

/// The outcome of [`issue_for_session`] for a session that is still current.
#[derive(Debug)]
pub enum SessionKeyIssue {
    Issued(IssuedApiKey),
    /// The user already holds `max_active` live keys; nothing was written.
    AtCap,
}

/// Mint a key for the signed-in session `(user_id, session_version)` — the
/// `POST /api/auth/api-keys` core.
///
/// A `tcgl_` key carries no session generation, so a key minted after a password reset
/// swept the user's keys would outlive the reset. This therefore runs in one transaction
/// that first takes the reset's per-user lock
/// ([`super::refresh::lock_user_session_state`]) and re-reads the generation under it,
/// exactly like [`super::refresh::issue_refresh_token`] and the OAuth code exchange: a
/// create that wins the lock inserts a key the reset's later sweep revokes; one that waits
/// finds the generation moved on and is refused (`401 session has expired`, nothing
/// written). The same lock serialises a user's creates, so the active-key cap check and
/// the insert inside it are atomic (on Postgres the blocked `UPDATE` releases only after
/// the winner commits, and the `COUNT` that follows — a fresh READ COMMITTED snapshot —
/// sees its row; SQLite has a single writer).
pub async fn issue_for_session(
    db: &DatabaseConnection,
    user_id: i32,
    session_version: i64,
    max_active: u64,
    name: &str,
    scope: ApiKeyScope,
    expires_at: Option<DateTimeUtc>,
) -> Result<SessionKeyIssue, AppError> {
    let txn = db.begin().await?;
    if !super::refresh::lock_user_session_state(&txn, user_id).await? {
        txn.rollback().await?;
        return Err(AppError::Unauthorized("user no longer exists".to_string()));
    }
    let current = User::find_by_id(user_id)
        .one(&txn)
        .await?
        .map(|user| user.session_version);
    if current != Some(session_version) {
        txn.rollback().await?;
        return Err(AppError::Unauthorized("session has expired".to_string()));
    }
    if count_active_for_user(&txn, user_id).await? >= max_active {
        txn.rollback().await?;
        return Ok(SessionKeyIssue::AtCap);
    }
    let issued = issue_api_key(&txn, user_id, name, scope, expires_at).await?;
    txn.commit().await?;
    Ok(SessionKeyIssue::Issued(issued))
}

/// Look up the live (non-revoked, non-expired) key row matching `presented` together
/// with its owning user, in **one** round-trip (a `find_also_related` LEFT JOIN via
/// the `api_keys` → `users` relation). Returns the presented key's hash alongside so
/// callers building a [`PreresolvedApiKey`] don't re-hash.
async fn find_live_with_user(
    db: &DatabaseConnection,
    presented: &str,
) -> Result<(String, Option<(api_key::Model, Option<user::Model>)>), AppError> {
    let hash = super::secret::sha256_hex(presented);
    let row = ApiKey::find()
        .filter(api_key::Column::TokenHash.eq(hash.clone()))
        .filter(api_key::Column::RevokedAt.is_null())
        .find_also_related(User)
        .one(db)
        .await?;

    let live = match row {
        Some((row, _)) if is_expired(&row, Utc::now()) => None,
        other => other,
    };
    Ok((hash, live))
}

fn is_expired(row: &api_key::Model, now: DateTime<Utc>) -> bool {
    row.expires_at.is_some_and(|exp| exp <= now)
}

/// SQL predicate matching a *live* key: not revoked, and either non-expiring or not
/// yet past its expiry. Shared by the list + cap-count so both agree with [`resolve`]'s
/// liveness — a dead (revoked or expired) key is neither shown as active nor counted
/// against the cap; the maintenance prune hard-deletes it shortly after.
fn live_filter(now: DateTimeUtc) -> sea_orm::sea_query::SimpleExpr {
    api_key::Column::RevokedAt.is_null().and(
        api_key::Column::ExpiresAt
            .is_null()
            .or(api_key::Column::ExpiresAt.gt(now)),
    )
}

/// Resolve a presented key to its owner + scope (the extractor's authorization
/// path). Rejects an unknown / revoked / expired key, or one whose user is gone,
/// with `Unauthorized`. Best-effort stamps `last_used_at` (throttled).
pub async fn resolve(db: &DatabaseConnection, presented: &str) -> Result<ResolvedApiKey, AppError> {
    let pre = resolve_for_rate_limit(db, presented)
        .await?
        .ok_or_else(|| AppError::Unauthorized("invalid or expired api key".to_string()))?;
    // Direct resolution *is* an authentication, so it stamps immediately (the
    // middleware path defers the stamp to the extractor's consume — see `touch`).
    pre.touch(db).await;
    Ok(pre.resolved)
}

/// Full resolution for the per-user rate-limit middleware: the same one-round-trip
/// key⋈user lookup as [`resolve`], but an unknown / revoked / expired key (or one
/// whose user is gone) is `Ok(None)` — the middleware passes it through untouched
/// and the extractor, which owns the auth decision, rejects it with the 401. The
/// middleware stashes the returned [`PreresolvedApiKey`] in the request extensions
/// so the extractor consumes this resolution instead of repeating it — one point
/// SELECT per keyed request where there used to be three (issue #413).
///
/// Deliberately does **not** stamp `last_used_at`: this runs before the quota
/// check and before any auth extractor, and the timestamp documents the key's
/// most recent *authentication* — the consumer stamps via
/// [`PreresolvedApiKey::touch`] only when a request actually authenticates.
pub async fn resolve_for_rate_limit(
    db: &DatabaseConnection,
    presented: &str,
) -> Result<Option<PreresolvedApiKey>, AppError> {
    let (token_hash, live) = find_live_with_user(db, presented).await?;
    let Some((row, user)) = live else {
        return Ok(None);
    };
    let Some(user) = user else {
        // A key whose owner row is gone is as dead as a revoked one.
        return Ok(None);
    };

    let scope = ApiKeyScope::from_str_lenient(&row.scope);

    Ok(Some(PreresolvedApiKey {
        token_hash,
        key: row,
        resolved: ResolvedApiKey { user, scope },
    }))
}

/// Best-effort, throttled `last_used_at` stamp. A failure here must never fail the
/// authenticated request (the timestamp is cosmetic), so the error is logged, not
/// propagated.
async fn touch_last_used(db: &DatabaseConnection, row: api_key::Model) {
    let now = Utc::now();
    let due = row
        .last_used_at
        .is_none_or(|prev| (now - prev) >= Duration::seconds(LAST_USED_THROTTLE_SECONDS));
    if !due {
        return;
    }

    let mut active: api_key::ActiveModel = row.into();
    active.last_used_at = Set(Some(now));
    if let Err(err) = active.update(db).await {
        tracing::debug!(error = %err, "failed to stamp api_key.last_used_at (non-fatal)");
    }
}

/// Soft-revoke the key `key_id` owned by `user_id`. Returns `false` when no such
/// key exists for that user (so the caller can 404 without leaking another user's
/// key ids); revoking an already-revoked key is an idempotent `true`.
pub async fn revoke(db: &DatabaseConnection, key_id: i32, user_id: i32) -> Result<bool, AppError> {
    let Some(row) = ApiKey::find_by_id(key_id)
        .filter(api_key::Column::UserId.eq(user_id))
        .one(db)
        .await?
    else {
        return Ok(false);
    };

    if row.revoked_at.is_none() {
        let mut active: api_key::ActiveModel = row.into();
        active.revoked_at = Set(Some(Utc::now()));
        active.update(db).await?;
    }

    Ok(true)
}

/// Soft-revoke **every** live API key a user holds, in one statement. Generic over
/// the connection so password reset can fold it into the same transaction as the
/// refresh-token revocation + session-generation bump (see
/// [`crate::handlers::auth::reset_password`]): account recovery then invalidates
/// *all* of a user's credentials — access JWT, refresh token, and programmatic key
/// — so a key an attacker minted while holding a live session (the `SessionUser`
/// gate on key creation) stops working after the victim resets. Already-revoked keys
/// are left untouched (their stamp is the audit trail). Returns the number revoked.
pub async fn revoke_all_for_user<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
) -> Result<u64, AppError> {
    let result = ApiKey::update_many()
        .col_expr(api_key::Column::RevokedAt, Expr::value(Utc::now()))
        .filter(api_key::Column::UserId.eq(user_id))
        .filter(api_key::Column::RevokedAt.is_null())
        .exec(db)
        .await?;
    Ok(result.rows_affected)
}

/// The user's live (usable) keys, newest first — the management list. Excludes
/// revoked and expired keys, so the list only ever shows keys that actually work.
pub async fn list_active_for_user(
    db: &DatabaseConnection,
    user_id: i32,
) -> Result<Vec<api_key::Model>, AppError> {
    Ok(ApiKey::find()
        .filter(api_key::Column::UserId.eq(user_id))
        .filter(live_filter(Utc::now()))
        .order_by_desc(api_key::Column::CreatedAt)
        .all(db)
        .await?)
}

/// How many live (usable) keys the user currently holds — the per-user cap check.
/// Counts only keys that still work (not revoked, not expired), matching the list, so
/// an already-dead key never blocks a new one; pruning hard-deletes it shortly after.
pub async fn count_active_for_user<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
) -> Result<u64, AppError> {
    Ok(ApiKey::find()
        .filter(api_key::Column::UserId.eq(user_id))
        .filter(live_filter(Utc::now()))
        .count(db)
        .await?)
}

/// Delete keys that are already dead — expired or revoked — to bound table growth.
/// Both are rejected on use regardless, so removing them changes no behaviour.
/// Returns the number of rows pruned.
pub async fn prune_dead(db: &DatabaseConnection) -> Result<u64, AppError> {
    let result = ApiKey::delete_many()
        .filter(
            api_key::Column::ExpiresAt
                .lte(Utc::now())
                .or(api_key::Column::RevokedAt.is_not_null()),
        )
        .exec(db)
        .await?;
    Ok(result.rows_affected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{insert_user, migrated_memory_db};

    async fn setup_db() -> DatabaseConnection {
        migrated_memory_db().await
    }

    #[test]
    fn generated_keys_are_prefixed_distinct_and_hash_is_deterministic() {
        let a = generate_key();
        let b = generate_key();
        assert!(a.starts_with("tcgl_"));
        // "tcgl_" (5) + 32 bytes -> 64 hex chars.
        assert_eq!(a.len(), 5 + 64);
        assert_ne!(a, b);
        assert_eq!(
            crate::auth::secret::sha256_hex(&a),
            crate::auth::secret::sha256_hex(&a)
        );
        assert_ne!(
            crate::auth::secret::sha256_hex(&a),
            crate::auth::secret::sha256_hex(&b)
        );
        // The display prefix is the label + 8 hex chars and is a strict prefix.
        let prefix = display_prefix(&a);
        assert_eq!(prefix.len(), 5 + 8);
        assert!(a.starts_with(&prefix));
    }

    #[test]
    fn scope_round_trips_and_defaults_to_least_privilege() {
        assert_eq!(ApiKeyScope::from_str_lenient("read"), ApiKeyScope::Read);
        assert_eq!(
            ApiKeyScope::from_str_lenient("read_write"),
            ApiKeyScope::ReadWrite
        );
        // Unknown -> Read (never silently grants write).
        assert_eq!(ApiKeyScope::from_str_lenient("garbage"), ApiKeyScope::Read);
        assert!(!ApiKeyScope::Read.permits_write());
        assert!(ApiKeyScope::ReadWrite.permits_write());
        assert!(ApiKeyScope::parse_request("nope").is_err());
    }

    #[tokio::test]
    async fn issue_then_resolve_returns_owner_and_scope() {
        let db = setup_db().await;
        let user_id = insert_user(&db, "keys@example.com").await;

        let issued = issue_api_key(&db, user_id, "ci", ApiKeyScope::ReadWrite, None)
            .await
            .expect("issue");
        assert!(issued.plaintext.starts_with("tcgl_"));
        assert_eq!(issued.model.scope, "read_write");
        assert!(issued.model.last_used_at.is_none());

        let resolved = resolve(&db, &issued.plaintext).await.expect("resolve");
        assert_eq!(resolved.user.id, user_id);
        assert_eq!(resolved.scope, ApiKeyScope::ReadWrite);

        // last_used_at is stamped on first resolve.
        let row = ApiKey::find_by_id(issued.model.id)
            .one(&db)
            .await
            .expect("query")
            .expect("row");
        assert!(row.last_used_at.is_some());

        // The rate-limiter helper returns the same user, and its stashed resolution
        // is pinned to the presented credential (and only that credential).
        let pre = resolve_for_rate_limit(&db, &issued.plaintext)
            .await
            .expect("resolve")
            .expect("live key");
        assert_eq!(pre.resolved.user.id, user_id);
        assert_eq!(pre.resolved.scope, ApiKeyScope::ReadWrite);
        assert!(pre.matches(&issued.plaintext));
        assert!(!pre.matches("tcgl_somethingelse"));

        // The middleware resolve alone must NOT stamp last_used_at — the timestamp
        // records authentications, and a resolved key may still be 429'd or never
        // reach an auth extractor. Only the consumer's touch() stamps.
        let fresh = issue_api_key(&db, user_id, "untouched", ApiKeyScope::Read, None)
            .await
            .expect("issue");
        let pre = resolve_for_rate_limit(&db, &fresh.plaintext)
            .await
            .expect("resolve")
            .expect("live key");
        let row = ApiKey::find_by_id(fresh.model.id)
            .one(&db)
            .await
            .expect("query")
            .expect("row");
        assert!(
            row.last_used_at.is_none(),
            "resolve_for_rate_limit alone must not stamp last_used_at"
        );
        pre.touch(&db).await;
        let row = ApiKey::find_by_id(fresh.model.id)
            .one(&db)
            .await
            .expect("query")
            .expect("row");
        assert!(row.last_used_at.is_some(), "touch() stamps at consume time");
    }

    #[tokio::test]
    async fn unknown_and_revoked_and_expired_keys_are_rejected() {
        let db = setup_db().await;
        let user_id = insert_user(&db, "reject@example.com").await;

        // Unknown.
        assert!(resolve(&db, "tcgl_deadbeef").await.is_err());
        assert!(
            resolve_for_rate_limit(&db, "tcgl_deadbeef")
                .await
                .unwrap()
                .is_none()
        );

        // Revoked.
        let issued = issue_api_key(&db, user_id, "revoke-me", ApiKeyScope::Read, None)
            .await
            .expect("issue");
        assert!(revoke(&db, issued.model.id, user_id).await.expect("revoke"));
        assert!(resolve(&db, &issued.plaintext).await.is_err());
        assert!(
            resolve_for_rate_limit(&db, &issued.plaintext)
                .await
                .unwrap()
                .is_none()
        );

        // Expired (planted in the past).
        let expired = issue_api_key(
            &db,
            user_id,
            "expired",
            ApiKeyScope::Read,
            Some(Utc::now() - Duration::hours(1)),
        )
        .await
        .expect("issue");
        assert!(resolve(&db, &expired.plaintext).await.is_err());
    }

    #[tokio::test]
    async fn revoke_is_scoped_and_idempotent() {
        let db = setup_db().await;
        let owner = insert_user(&db, "owner@example.com").await;
        let other = insert_user(&db, "other@example.com").await;

        let issued = issue_api_key(&db, owner, "k", ApiKeyScope::Read, None)
            .await
            .expect("issue");

        // Another user cannot revoke it (and learns nothing — false, not an error).
        assert!(!revoke(&db, issued.model.id, other).await.expect("revoke"));
        // A non-existent id for the real owner is likewise false.
        assert!(!revoke(&db, 999_999, owner).await.expect("revoke"));

        // The owner revokes it, and a second revoke is an idempotent true.
        assert!(revoke(&db, issued.model.id, owner).await.expect("revoke"));
        assert!(revoke(&db, issued.model.id, owner).await.expect("revoke"));
    }

    #[tokio::test]
    async fn revoke_all_for_user_kills_every_live_key_and_spares_other_users() {
        let db = setup_db().await;
        let victim = insert_user(&db, "victim@example.com").await;
        let other = insert_user(&db, "bystander@example.com").await;

        let k1 = issue_api_key(&db, victim, "one", ApiKeyScope::ReadWrite, None)
            .await
            .expect("issue");
        let k2 = issue_api_key(&db, victim, "two", ApiKeyScope::Read, None)
            .await
            .expect("issue");
        let others = issue_api_key(&db, other, "theirs", ApiKeyScope::ReadWrite, None)
            .await
            .expect("issue");

        // A bulk revoke (as password reset performs) revokes exactly the victim's live
        // keys and reports the count.
        assert_eq!(
            revoke_all_for_user(&db, victim).await.expect("revoke all"),
            2
        );

        // Both of the victim's keys now fail to resolve (401), so a key minted during a
        // compromise can't outlive the reset...
        assert!(resolve(&db, &k1.plaintext).await.is_err());
        assert!(resolve(&db, &k2.plaintext).await.is_err());
        // ...while an unrelated user's key keeps working.
        assert!(resolve(&db, &others.plaintext).await.is_ok());

        // Idempotent: a second sweep finds nothing live left to revoke.
        assert_eq!(
            revoke_all_for_user(&db, victim).await.expect("revoke all"),
            0
        );
    }

    /// The password-reset race, made deterministic: a create whose `SessionUser` was
    /// extracted before a reset bumped the generation (and swept the keys) must not land a
    /// key that outlives the reset.
    #[tokio::test]
    async fn a_create_with_a_stale_session_generation_mints_nothing() {
        let db = setup_db().await;
        let user_id = insert_user(&db, "raced-key@example.com").await;
        let stale = User::find_by_id(user_id)
            .one(&db)
            .await
            .expect("query")
            .expect("user")
            .session_version;
        // The reset's generation bump (its sweep already ran — there was nothing to sweep).
        User::update_many()
            .col_expr(user::Column::SessionVersion, Expr::value(stale + 1))
            .filter(user::Column::Id.eq(user_id))
            .exec(&db)
            .await
            .expect("bump");

        match issue_for_session(
            &db,
            user_id,
            stale,
            25,
            "late",
            ApiKeyScope::ReadWrite,
            None,
        )
        .await
        {
            Err(AppError::Unauthorized(msg)) => assert_eq!(msg, "session has expired"),
            other => panic!("expected 401, got {other:?}"),
        }
        assert_eq!(ApiKey::find().count(&db).await.expect("count"), 0);

        // At the current generation the key is minted.
        match issue_for_session(&db, user_id, stale + 1, 25, "ok", ApiKeyScope::Read, None)
            .await
            .expect("issue")
        {
            SessionKeyIssue::Issued(issued) => {
                assert_eq!(issued.model.user_id, user_id);
                assert!(resolve(&db, &issued.plaintext).await.is_ok());
            }
            SessionKeyIssue::AtCap => panic!("unexpected cap"),
        }

        // A user that no longer exists is refused too.
        assert!(matches!(
            issue_for_session(&db, 999_999, 0, 25, "gone", ApiKeyScope::Read, None).await,
            Err(AppError::Unauthorized(_))
        ));
    }

    #[tokio::test]
    async fn a_session_create_at_the_cap_writes_nothing() {
        let db = setup_db().await;
        let user_id = insert_user(&db, "cap-key@example.com").await;
        for i in 0..2 {
            assert!(matches!(
                issue_for_session(
                    &db,
                    user_id,
                    0,
                    2,
                    &format!("k{i}"),
                    ApiKeyScope::Read,
                    None
                )
                .await
                .expect("issue"),
                SessionKeyIssue::Issued(_)
            ));
        }
        assert!(matches!(
            issue_for_session(&db, user_id, 0, 2, "over", ApiKeyScope::Read, None)
                .await
                .expect("issue"),
            SessionKeyIssue::AtCap
        ));
        assert_eq!(ApiKey::find().count(&db).await.expect("count"), 2);
    }

    #[tokio::test]
    async fn list_and_count_show_only_live_keys_and_prune_reclaims() {
        let db = setup_db().await;
        let user_id = insert_user(&db, "list@example.com").await;

        let live = issue_api_key(&db, user_id, "live", ApiKeyScope::Read, None)
            .await
            .expect("issue");
        let revoked = issue_api_key(&db, user_id, "revoked", ApiKeyScope::Read, None)
            .await
            .expect("issue");
        let _expired = issue_api_key(
            &db,
            user_id,
            "expired",
            ApiKeyScope::Read,
            Some(Utc::now() - Duration::hours(1)),
        )
        .await
        .expect("issue");
        revoke(&db, revoked.model.id, user_id)
            .await
            .expect("revoke");

        // List/count show only usable keys — the revoked and expired ones (both dead,
        // both rejected by `resolve`) are excluded, so just the live key remains.
        let listed = list_active_for_user(&db, user_id).await.expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, live.model.id);
        assert_eq!(count_active_for_user(&db, user_id).await.expect("count"), 1);

        // Prune drops the dead rows (revoked + expired), leaving just the live key.
        let pruned = prune_dead(&db).await.expect("prune");
        assert_eq!(pruned, 2);
        let remaining = ApiKey::find().all(&db).await.expect("all");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, live.model.id);
    }
}
