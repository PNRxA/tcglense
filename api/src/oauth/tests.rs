//! Store-level tests for the OAuth domain (the HTTP flows live in
//! `security_tests::oauth*`): the resolvers' stamping and audience contract, the refresh
//! race window, revocation by token, the password-reset sweep, and the maintenance prunes.

use chrono::{Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    Set, sea_query::Expr,
};

use crate::{
    auth::{api_key::ApiKeyScope, secret::sha256_hex},
    entities::{
        oauth_client, oauth_code, oauth_grant, oauth_token,
        prelude::{OauthClient, OauthCode, OauthGrant, OauthToken, User},
        user,
    },
    test_support::{insert_user, migrated_memory_db},
};

use super::{
    audience::OAuthAudience,
    authorize::ValidatedAuthorization,
    clients, codes,
    codes::CodeExchange,
    error::{OAuthErrorCode, OAuthFailure},
    grants, pkce,
    scope::GrantedScope,
    tokens::{self, REFRESH_REUSE_GRACE},
};

const RESOURCE: &str = "https://tcglense.example/api/mcp";
const API_RESOURCE: &str = "https://tcglense.example/api";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

async fn client(db: &DatabaseConnection) -> oauth_client::Model {
    clients::register(
        db,
        Some("Test".into()),
        &["https://app.example/cb".to_string()],
    )
    .await
    .expect("register")
    .model
}

async fn grant(db: &DatabaseConnection, user_id: i32, client_id: i32) -> oauth_grant::Model {
    grants::create(
        db,
        user_id,
        client_id,
        GrantedScope::ReadWrite,
        RESOURCE,
        "app.example",
    )
    .await
    .expect("grant")
}

async fn token_row(db: &DatabaseConnection, plaintext: &str) -> oauth_token::Model {
    OauthToken::find()
        .filter(oauth_token::Column::TokenHash.eq(sha256_hex(plaintext)))
        .one(db)
        .await
        .expect("query")
        .expect("row")
}

async fn grant_row(db: &DatabaseConnection, id: i32) -> oauth_grant::Model {
    OauthGrant::find_by_id(id)
        .one(db)
        .await
        .expect("query")
        .expect("row")
}

fn expect_grant_error(result: Result<tokens::IssuedTokens, OAuthFailure>) -> OAuthErrorCode {
    match result {
        Err(OAuthFailure::OAuth(err)) => err.code,
        other => panic!("expected an OAuth error, got {other:?}"),
    }
}

#[tokio::test]
async fn resolve_stamps_and_the_rate_limit_variant_does_not() {
    let db = migrated_memory_db().await;
    let user_id = insert_user(&db, "seam@example.com").await;
    let c = client(&db).await;
    let g = grant(&db, user_id, c.id).await;
    let issued = tokens::issue_pair(&db, &g).await.expect("issue");
    assert!(issued.access_token.starts_with("tcgo_"));
    assert!(issued.refresh_token.starts_with("tcgr_"));

    let pre = tokens::resolve_for_rate_limit(&db, &issued.access_token)
        .await
        .expect("query")
        .expect("live");
    assert_eq!(pre.resolved.user.id, user_id);
    assert_eq!(pre.resolved.scope, ApiKeyScope::ReadWrite);
    assert!(pre.matches(&issued.access_token));
    assert!(!pre.matches(&issued.refresh_token));
    assert!(grant_row(&db, g.id).await.last_used_at.is_none());
    pre.touch(&db).await;
    assert!(grant_row(&db, g.id).await.last_used_at.is_some());

    let resolved = tokens::resolve_access_token(&db, &issued.access_token, OAuthAudience::Mcp)
        .await
        .expect("resolve");
    assert_eq!(resolved.user.id, user_id);

    // A refresh token, an API-key-shaped value and garbage are not access tokens.
    for bad in [issued.refresh_token.as_str(), "tcgl_abc", "tcgo_nope", ""] {
        assert!(
            tokens::resolve_access_token(&db, bad, OAuthAudience::Mcp)
                .await
                .is_err(),
            "{bad}"
        );
    }

    // An expired access token is dead.
    OauthToken::update_many()
        .col_expr(
            oauth_token::Column::ExpiresAt,
            Expr::value(Utc::now() - Duration::seconds(1)),
        )
        .filter(oauth_token::Column::Kind.eq("access"))
        .exec(&db)
        .await
        .expect("expire");
    assert!(
        tokens::resolve_access_token(&db, &issued.access_token, OAuthAudience::Mcp)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_token_is_refused_at_the_other_audience_even_from_a_stashed_resolution() {
    let db = migrated_memory_db().await;
    let user_id = insert_user(&db, "audience@example.com").await;
    let c = client(&db).await;
    let mcp_grant = grant(&db, user_id, c.id).await;
    let api_grant = grants::create(
        &db,
        user_id,
        c.id,
        GrantedScope::Read,
        API_RESOURCE,
        "app.example",
    )
    .await
    .expect("grant");
    let mcp = tokens::issue_pair(&db, &mcp_grant).await.expect("issue");
    let api = tokens::issue_pair(&db, &api_grant).await.expect("issue");

    // Each resolves at its own audience...
    let resolved = tokens::resolve_access_token(&db, &api.access_token, OAuthAudience::Api)
        .await
        .expect("api token at the api");
    assert_eq!(resolved.audience, OAuthAudience::Api);
    assert_eq!(resolved.scope, ApiKeyScope::Read);
    assert!(
        tokens::resolve_access_token(&db, &mcp.access_token, OAuthAudience::Mcp)
            .await
            .is_ok()
    );
    // ...and is a 401 at the other one.
    for (token, audience) in [
        (&api.access_token, OAuthAudience::Mcp),
        (&mcp.access_token, OAuthAudience::Api),
    ] {
        let err = tokens::resolve_access_token(&db, token, audience)
            .await
            .expect_err("wrong audience");
        assert!(matches!(err, crate::error::AppError::Unauthorized(_)));
    }

    // The rate limiter resolves either (it only keys on the user), but consuming its stash
    // still checks the audience — and a refused authentication stamps nothing.
    let pre = tokens::resolve_for_rate_limit(&db, &api.access_token)
        .await
        .expect("query")
        .expect("live");
    assert_eq!(pre.audience(), OAuthAudience::Api);
    let before = grant_row(&db, api_grant.id).await.last_used_at;
    assert!(pre.authenticate(&db, OAuthAudience::Mcp).await.is_err());
    assert_eq!(grant_row(&db, api_grant.id).await.last_used_at, before);
    assert!(pre.authenticate(&db, OAuthAudience::Api).await.is_ok());

    // A grant whose stored resource names neither audience authenticates nowhere.
    let odd = grants::create(
        &db,
        user_id,
        c.id,
        GrantedScope::Read,
        "https://tcglense.example/elsewhere",
        "app.example",
    )
    .await
    .expect("grant");
    let odd = tokens::issue_pair(&db, &odd).await.expect("issue");
    assert!(
        tokens::resolve_for_rate_limit(&db, &odd.access_token)
            .await
            .expect("query")
            .is_none()
    );
}

#[tokio::test]
async fn revoke_by_token_revokes_only_the_presenting_clients_grant() {
    let db = migrated_memory_db().await;
    let user_id = insert_user(&db, "revoke@example.com").await;
    let c = client(&db).await;
    let other = client(&db).await;
    let g = grant(&db, user_id, c.id).await;
    let issued = tokens::issue_pair(&db, &g).await.expect("issue");

    // Another client, an unknown token and a non-token value change nothing.
    for (token, by) in [
        (issued.refresh_token.as_str(), &other),
        (issued.access_token.as_str(), &other),
        ("tcgr_0000", &c),
        ("tcgl_abc", &c),
        ("", &c),
    ] {
        assert!(
            !tokens::revoke_by_token(&db, token, by)
                .await
                .expect("revoke")
        );
    }
    assert!(grant_row(&db, g.id).await.revoked_at.is_none());

    // A rotated-out refresh token still identifies its grant.
    let rotated = tokens::rotate_refresh(&db, &issued.refresh_token, &c, None, None)
        .await
        .expect("rotate");
    assert!(
        tokens::revoke_by_token(&db, &issued.refresh_token, &c)
            .await
            .expect("revoke")
    );
    assert!(grant_row(&db, g.id).await.revoked_at.is_some());
    assert!(
        tokens::resolve_access_token(&db, &rotated.access_token, OAuthAudience::Mcp)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_double_submit_inside_the_grace_window_leaves_the_grant_alive() {
    let db = migrated_memory_db().await;
    let user_id = insert_user(&db, "race@example.com").await;
    let c = client(&db).await;
    let g = grant(&db, user_id, c.id).await;
    let issued = tokens::issue_pair(&db, &g).await.expect("issue");

    let rotated = tokens::rotate_refresh(&db, &issued.refresh_token, &c, None, None)
        .await
        .expect("rotate");
    // The loser of a near-simultaneous pair: refused, grant untouched.
    let code = expect_grant_error(
        tokens::rotate_refresh(&db, &issued.refresh_token, &c, None, None).await,
    );
    assert_eq!(code, OAuthErrorCode::InvalidGrant);
    assert!(grant_row(&db, g.id).await.revoked_at.is_none());
    assert!(
        tokens::resolve_access_token(&db, &rotated.access_token, OAuthAudience::Mcp)
            .await
            .is_ok()
    );

    // Past the grace window the same presentation is a replay: the grant is revoked.
    OauthToken::update_many()
        .col_expr(
            oauth_token::Column::ConsumedAt,
            Expr::value(Utc::now() - REFRESH_REUSE_GRACE - Duration::seconds(1)),
        )
        .filter(oauth_token::Column::TokenHash.eq(sha256_hex(&issued.refresh_token)))
        .exec(&db)
        .await
        .expect("backdate");
    expect_grant_error(tokens::rotate_refresh(&db, &issued.refresh_token, &c, None, None).await);
    assert!(grant_row(&db, g.id).await.revoked_at.is_some());
    assert!(
        tokens::resolve_access_token(&db, &rotated.access_token, OAuthAudience::Mcp)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn refresh_refuses_another_clients_token_and_a_scope_change() {
    let db = migrated_memory_db().await;
    let user_id = insert_user(&db, "scope@example.com").await;
    let c = client(&db).await;
    let other = client(&db).await;
    let g = grant(&db, user_id, c.id).await;
    let issued = tokens::issue_pair(&db, &g).await.expect("issue");

    assert_eq!(
        expect_grant_error(
            tokens::rotate_refresh(&db, &issued.refresh_token, &other, None, None).await
        ),
        OAuthErrorCode::InvalidGrant
    );
    assert_eq!(
        expect_grant_error(
            tokens::rotate_refresh(
                &db,
                &issued.refresh_token,
                &c,
                Some(GrantedScope::Read),
                None
            )
            .await
        ),
        OAuthErrorCode::InvalidScope
    );
    assert_eq!(
        expect_grant_error(
            tokens::rotate_refresh(
                &db,
                &issued.refresh_token,
                &c,
                None,
                Some("https://evil.example/api/mcp")
            )
            .await
        ),
        OAuthErrorCode::InvalidTarget
    );
    // None of those spent the token: restating the scope and resource still rotates it.
    let rotated = tokens::rotate_refresh(
        &db,
        &issued.refresh_token,
        &c,
        Some(GrantedScope::ReadWrite),
        Some("https://tcglense.example/api/mcp/"),
    )
    .await
    .expect("rotate");
    assert_eq!(rotated.scope, GrantedScope::ReadWrite);
    assert!(
        token_row(&db, &issued.refresh_token)
            .await
            .consumed_at
            .is_some()
    );
}

fn validated(c: &oauth_client::Model) -> ValidatedAuthorization {
    ValidatedAuthorization {
        client: c.clone(),
        redirect_uri: "https://app.example/cb".to_string(),
        scope: GrantedScope::ReadWrite,
        audience: OAuthAudience::Mcp,
        resource: RESOURCE.to_string(),
        code_challenge: pkce::challenge_for(VERIFIER),
        state: None,
    }
}

#[tokio::test]
async fn password_reset_sweep_revokes_grants_and_spends_pending_codes() {
    let db = migrated_memory_db().await;
    let victim = insert_user(&db, "victim@example.com").await;
    let bystander = insert_user(&db, "bystander@example.com").await;
    let c = client(&db).await;
    let g = grant(&db, victim, c.id).await;
    let theirs = grant(&db, bystander, c.id).await;
    let issued = tokens::issue_pair(&db, &g).await.expect("issue");
    let other_issued = tokens::issue_pair(&db, &theirs).await.expect("issue");
    let request = validated(&c);
    let pending = codes::issue(&db, victim, 0, &request, GrantedScope::Read)
        .await
        .expect("code");

    assert_eq!(
        grants::revoke_all_for_user(&db, victim)
            .await
            .expect("sweep"),
        1
    );
    assert!(
        tokens::resolve_access_token(&db, &issued.access_token, OAuthAudience::Mcp)
            .await
            .is_err()
    );
    assert!(
        tokens::resolve_access_token(&db, &other_issued.access_token, OAuthAudience::Mcp)
            .await
            .is_ok()
    );
    let exchange = CodeExchange {
        code: &pending,
        redirect_uri: "https://app.example/cb",
        code_verifier: VERIFIER,
        resource: None,
    };
    assert!(codes::exchange(&db, &c, exchange).await.is_err());
}

/// A code minted at a session generation a password reset has since moved on — the
/// approval raced the reset (the `SessionUser` check passed, the reset's sweep committed,
/// then the code was inserted) — is refused at the exchange, and no grant is created.
#[tokio::test]
async fn a_code_minted_before_a_password_reset_cannot_be_exchanged() {
    let db = migrated_memory_db().await;
    let user_id = insert_user(&db, "raced@example.com").await;
    let c = client(&db).await;
    let request = validated(&c);
    let code = codes::issue(&db, user_id, 0, &request, GrantedScope::ReadWrite)
        .await
        .expect("code");
    // The reset's generation bump (its sweep ran before the code existed, so the code is
    // still unspent).
    User::update_many()
        .col_expr(user::Column::SessionVersion, Expr::value(1i64))
        .filter(user::Column::Id.eq(user_id))
        .exec(&db)
        .await
        .expect("bump");

    let exchange = CodeExchange {
        code: &code,
        redirect_uri: "https://app.example/cb",
        code_verifier: VERIFIER,
        resource: None,
    };
    match codes::exchange(&db, &c, exchange).await {
        Err(OAuthFailure::OAuth(err)) => assert_eq!(err.code, OAuthErrorCode::InvalidGrant),
        other => panic!("expected invalid_grant, got {:?}", other.map(|_| ())),
    }
    assert_eq!(OauthGrant::find().count(&db).await.expect("count"), 0);

    // A code minted at the current generation still exchanges, and the grant records the
    // host the code was delivered to.
    let fresh = codes::issue(&db, user_id, 1, &request, GrantedScope::ReadWrite)
        .await
        .expect("code");
    let exchange = CodeExchange {
        code: &fresh,
        ..exchange
    };
    assert!(codes::exchange(&db, &c, exchange).await.is_ok());
    let grant = OauthGrant::find()
        .one(&db)
        .await
        .expect("query")
        .expect("grant");
    assert_eq!(grant.redirect_host, "app.example");
}

#[tokio::test]
async fn prunes_reap_dead_rows_and_keep_live_ones() {
    let db = migrated_memory_db().await;
    let user_id = insert_user(&db, "prune@example.com").await;
    let now = Utc::now();

    // A client with a live grant survives; a never-used one registered 31 days ago goes;
    // one registered two days ago stays (a client may reuse its saved registration on a
    // later attempt), and so does a grantless old one used recently.
    let kept = client(&db).await;
    let stale = client(&db).await;
    let fresh = client(&db).await;
    let recent = client(&db).await;
    let mut active: oauth_client::ActiveModel = stale.clone().into();
    active.created_at = Set(now - Duration::days(31));
    active.update(&db).await.expect("backdate client");
    let mut active: oauth_client::ActiveModel = fresh.clone().into();
    active.created_at = Set(now - Duration::days(2));
    active.update(&db).await.expect("backdate client");
    let mut active: oauth_client::ActiveModel = recent.clone().into();
    active.created_at = Set(now - Duration::days(90));
    active.last_used_at = Set(Some(now - Duration::days(2)));
    active.update(&db).await.expect("backdate client");
    let mut active: oauth_client::ActiveModel = kept.clone().into();
    active.created_at = Set(now - Duration::days(90));
    active.update(&db).await.expect("backdate client");

    let live = grant(&db, user_id, kept.id).await;
    let live_tokens = tokens::issue_pair(&db, &live).await.expect("issue");
    // A grant revoked 31 days ago, and one never revoked whose refresh chain lapsed long ago.
    let revoked = grant(&db, user_id, kept.id).await;
    let mut active: oauth_grant::ActiveModel = revoked.clone().into();
    active.revoked_at = Set(Some(now - Duration::days(31)));
    active.update(&db).await.expect("revoke");
    let lapsed = grant(&db, user_id, kept.id).await;
    tokens::issue_pair(&db, &lapsed).await.expect("issue");
    let mut active: oauth_grant::ActiveModel = lapsed.clone().into();
    active.created_at = Set(now - Duration::days(120));
    active.update(&db).await.expect("backdate grant");
    OauthToken::update_many()
        .col_expr(
            oauth_token::Column::ExpiresAt,
            Expr::value(now - Duration::days(31)),
        )
        .filter(oauth_token::Column::GrantId.eq(lapsed.id))
        .exec(&db)
        .await
        .expect("expire");

    // An expired access token on the live grant goes; its refresh token stays.
    let mut stale_access: oauth_token::ActiveModel =
        token_row(&db, &live_tokens.access_token).await.into();
    stale_access.expires_at = Set(now - Duration::minutes(1));
    stale_access.update(&db).await.expect("expire access");

    // A code that expired two days ago goes; a just-issued one stays.
    let request = validated(&kept);
    codes::issue(&db, user_id, 0, &request, GrantedScope::Read)
        .await
        .expect("code");
    let old = codes::issue(&db, user_id, 0, &request, GrantedScope::Read)
        .await
        .expect("code");
    OauthCode::update_many()
        .col_expr(
            oauth_code::Column::ExpiresAt,
            Expr::value(now - Duration::days(2)),
        )
        .filter(oauth_code::Column::CodeHash.eq(sha256_hex(&old)))
        .exec(&db)
        .await
        .expect("expire code");

    assert_eq!(codes::prune_dead(&db).await.expect("codes"), 1);
    // The lapsed grant's two tokens (access past expiry, refresh 31 days past) + the live
    // grant's expired access token.
    assert_eq!(tokens::prune_dead(&db).await.expect("tokens"), 3);
    assert_eq!(grants::prune_dead(&db).await.expect("grants"), 2);
    assert_eq!(clients::prune_unused(&db).await.expect("clients"), 1);

    let remaining_grants: Vec<i32> = OauthGrant::find()
        .all(&db)
        .await
        .expect("grants")
        .into_iter()
        .map(|g| g.id)
        .collect();
    assert_eq!(remaining_grants, vec![live.id]);
    let remaining_clients: Vec<i32> = OauthClient::find()
        .all(&db)
        .await
        .expect("clients")
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(remaining_clients.contains(&kept.id));
    assert!(remaining_clients.contains(&fresh.id));
    assert!(remaining_clients.contains(&recent.id));
    assert!(!remaining_clients.contains(&stale.id));
    assert_eq!(OauthCode::find().count(&db).await.expect("count"), 1);
    assert!(
        tokens::rotate_refresh(&db, &live_tokens.refresh_token, &kept, None, None)
            .await
            .is_ok(),
        "the live grant's refresh token survived every prune"
    );
}
