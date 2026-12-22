//! Opt-in Postgres integration tests. Gated on the `TCGLENSE_TEST_POSTGRES_URL` env
//! var **and** `#[ignore]`, so the default `cargo test` (in-memory SQLite, the
//! `backend-tests` CI job) never runs them and `cargo test -- --ignored` without a
//! Postgres reachable passes trivially (each test early-returns).
//!
//! Run locally against a docker Postgres (see `deploy/docker-compose.yml`) with:
//!   TCGLENSE_TEST_POSTGRES_URL=postgres://postgres:postgres@localhost:5432/postgres \
//!   cargo test -- --ignored
//!
//! Each test carves an isolated database off the base/admin URL (`CREATE DATABASE`),
//! runs the real migrations against it, exercises the code under test on **live
//! Postgres**, and drops the database after. These are the acceptance gate for the
//! backend-aware SQL seam (the search compiler / `issue_with_cooldown` / NULLS-LAST
//! rewrites) and the branched m001/m017 migrations: on a Postgres that hasn't had
//! those fixes they fail, which is the point — they gate a Postgres deploy.
//!
//! The Redis-backed rate-limiter tests live next to the limiter code in
//! `ratelimit.rs` (they need its private internals) and share the same
//! `cargo test -- --ignored` run via `TCGLENSE_TEST_REDIS_URL`; there is deliberately
//! no Redis slot here.

use std::collections::HashSet;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectOptions, ConnectionTrait, Database, DatabaseConnection,
    EntityTrait, PaginatorTrait, QueryFilter, Set, sea_query::OnConflict,
};
use sea_orm_migration::MigratorTrait;
use serde_json::Value;
use tower::ServiceExt;

use crate::auth::email_token::{self, EmailTokenPurpose};
use crate::auth::refresh;
use crate::entities::prelude::{CardPriceHistory, CollectionItem, RefreshToken, SldDropSnapshot};
use crate::entities::{card_price_history, card_set, collection_item, refresh_token, user};
use crate::scryfall::{GAME, sld_persist, snapshot_prices};
use crate::test_support::{insert_card, insert_user, owned_counts, url_encode as enc};
use crate::{build_router, catalog, config::Config, migrator::Migrator, state::AppState};

/// A per-process counter so concurrently-created test databases never collide by name.
static DB_SEQ: AtomicU64 = AtomicU64::new(0);

/// Serialise `CREATE DATABASE` across the parallel test threads. Postgres clones
/// `template1` for a new database and two concurrent clones intermittently error
/// `source database "template1" is being accessed by other users` (SQLSTATE 55006);
/// one-at-a-time creation sidesteps the race without a retry loop. The guard is
/// released before connecting to the new database, so migrations still run in parallel.
static CREATE_DB_LOCK: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));

/// The base/admin Postgres URL (an existing database, e.g. `postgres`), or `None`
/// (skip the test) when the gate env var is unset/blank.
fn test_pg_url() -> Option<String> {
    std::env::var("TCGLENSE_TEST_POSTGRES_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
}

/// Connect options for the integration harness with an **explicitly tiny** pool: many
/// parallel tests each open two pools (admin + test), so the ambient `DB_MAX_CONNECTIONS`
/// default (10) would blow `postgres:17`'s default `max_connections` (100). Two
/// connections per pool is plenty for a single test.
fn it_connect_options(url: &str) -> ConnectOptions {
    let mut opts = crate::db::connect_options(url);
    opts.max_connections(2).min_connections(0);
    opts
}

/// Swap the database name in a `postgres://…[/<db>][?params]` URL, preserving
/// credentials, host, and any query string. The base URL may omit the database path
/// entirely (`postgres://host:port`) — the path slash must be looked up *after* the
/// `scheme://` authority, or a bare URL would be split inside the scheme's own slashes.
fn swap_db_name(base: &str, name: &str) -> String {
    let (head, query) = match base.split_once('?') {
        Some((h, q)) => (h, Some(q)),
        None => (base, None),
    };
    let authority_start = head.find("://").map(|i| i + 3).unwrap_or(0);
    let prefix = match head[authority_start..].find('/') {
        Some(i) => &head[..authority_start + i],
        None => head,
    };
    let mut url = format!("{prefix}/{name}");
    if let Some(q) = query {
        url.push('?');
        url.push_str(q);
    }
    url
}

/// Not gated: `swap_db_name` is a pure function, and both admin-URL shapes (with and
/// without a database path) must produce a well-formed per-test URL.
#[test]
fn swap_db_name_handles_all_admin_url_shapes() {
    assert_eq!(
        swap_db_name("postgres://u:p@host:5433/postgres", "it_1"),
        "postgres://u:p@host:5433/it_1"
    );
    assert_eq!(
        swap_db_name("postgres://u:p@host:5433", "it_1"),
        "postgres://u:p@host:5433/it_1"
    );
    assert_eq!(
        swap_db_name("postgres://host/db?sslmode=disable", "it_1"),
        "postgres://host/it_1?sslmode=disable"
    );
}

/// An isolated, migrated Postgres database for one test, plus the admin connection it
/// was carved from (kept open for teardown).
struct PgTestDb {
    admin: DatabaseConnection,
    conn: DatabaseConnection,
    name: String,
    url: String,
}

impl PgTestDb {
    /// `CREATE` a uniquely-named database off `base`, connect to it, and run every
    /// migration. `CREATE DATABASE` is serialised (see [`CREATE_DB_LOCK`]).
    async fn create(base: &str) -> Self {
        let db = Self::create_unmigrated(base).await;
        Migrator::up(&db.conn, None).await.expect("migrate");
        db
    }

    /// [`Self::create`] without running the migrations — for a test that walks the chain
    /// itself (seeding rows part-way).
    async fn create_unmigrated(base: &str) -> Self {
        let admin = Database::connect(it_connect_options(base))
            .await
            .expect("connect admin");
        // `[a-z0-9_]` only (pid + counter), never user input — safe to interpolate.
        let name = format!(
            "tcglense_it_{}_{}",
            std::process::id(),
            DB_SEQ.fetch_add(1, Ordering::SeqCst)
        );
        {
            let _guard = CREATE_DB_LOCK.lock().await;
            admin
                .execute_unprepared(&format!(r#"CREATE DATABASE "{name}""#))
                .await
                .expect("create database");
        }
        let url = swap_db_name(base, &name);
        let conn = Database::connect(it_connect_options(&url))
            .await
            .expect("connect test db");
        Self {
            admin,
            conn,
            name,
            url,
        }
    }

    fn conn(&self) -> &DatabaseConnection {
        &self.conn
    }

    /// A second pool on the same database with `connections` connections, for a test that
    /// needs more concurrent transactions than [`it_connect_options`]' two. Close it before
    /// [`Self::teardown`].
    async fn wide_pool(&self, connections: u32) -> DatabaseConnection {
        let mut opts = crate::db::connect_options(&self.url);
        opts.max_connections(connections).min_connections(0);
        Database::connect(opts).await.expect("connect wide pool")
    }

    /// Best-effort teardown: close the test pool, terminate any lingering backends on
    /// the database (a leaked connection would block `DROP DATABASE`), then drop it. A
    /// panicking test skips this and leaks a throwaway database in the ephemeral CI
    /// container — harmless (unique names never collide across reruns).
    async fn teardown(self) {
        let _ = self.conn.close().await;
        let _ = self
            .admin
            .execute_unprepared(&format!(
                "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
                 WHERE datname = '{}' AND pid <> pg_backend_pid()",
                self.name
            ))
            .await;
        let _ = self
            .admin
            .execute_unprepared(&format!(r#"DROP DATABASE IF EXISTS "{}""#, self.name))
            .await;
        let _ = self.admin.close().await;
    }
}

/// Build the real router over a Postgres-backed `AppState` (mirrors the security-test
/// harness, but with a caller-supplied `db`). Passes `None` for the Redis connection —
/// the in-memory limiter is exercised, identical behaviour, matching `harness.rs`.
fn pg_router(db: DatabaseConnection) -> Router {
    build_router(pg_state(db))
}

/// The Postgres-backed `AppState` [`pg_router`] serves, for a test that drives an
/// in-process core (an MCP tool's) rather than an HTTP route.
fn pg_state(db: DatabaseConnection) -> AppState {
    let config = Config {
        data_dir: std::env::temp_dir().join("tcglense-it-pg"),
        ..crate::test_support::test_config()
    };
    let http = reqwest::Client::builder().build().expect("http");
    let image_http = reqwest::Client::builder().build().expect("image http");
    AppState::new(config, db, http, image_http, None).expect("state")
}

/// Drive one GET through the router and return `(status, json_body)`.
async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let res = router
        .clone()
        .oneshot(req)
        .await
        .expect("router infallible");
    let status = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.expect("body");
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, json)
}

/// `data.len()` for a `{ data: [...] }` body (0 if absent).
fn data_len(body: &Value) -> usize {
    body["data"].as_array().map(|a| a.len()).unwrap_or(0)
}

/// Whether any card in a `{ data: [...] }` list has a name containing `needle`.
fn any_name_contains(body: &Value, needle: &str) -> bool {
    body["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .any(|c| c["name"].as_str().is_some_and(|n| n.contains(needle)))
        })
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Migrations / schema
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn migrations_apply_and_are_idempotent_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    // `create` already ran the full chain; re-running is a no-op (sea-orm skips applied
    // migrations). Proves the 17-migration chain (incl. the branched m001/m017 PG arms)
    // builds cleanly and is re-runnable — the boot path.
    Migrator::up(db.conn(), None)
        .await
        .expect("re-running migrations is idempotent");
    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn migration_down_up_roundtrip_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    // Reverts all 17 (strongest exercise of the PG `down` arms: m017's DELETE-NULLs +
    // SET NOT NULL — 0 rows on a fresh DB — and m001's DROP TABLE), then re-applies.
    Migrator::down(db.conn(), None).await.expect("migrate down");
    Migrator::up(db.conn(), None)
        .await
        .expect("migrate back up");
    db.teardown().await;
}

/// The printer → paired-device rename (`m…103`) keeps every row, id and cascade on
/// Postgres too (the SQLite leg is the migration's own unit test).
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn paired_devices_rename_preserves_printer_rows_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create_unmigrated(&base).await;
    crate::migrator::paired_devices_preservation::check(db.conn()).await;
    db.teardown().await;
}

/// The card displays' store — lazy upsert, typed NULL binds, the unpair — on Postgres too (the
/// SQLite leg is the module's own unit test).
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn card_display_states_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    crate::card_displays::states::checks::check(db.conn()).await;
    db.teardown().await;
}

/// A print proposed to a life counter is queued once, however many confirmations race for it
/// over two printers (the SQLite leg is in `security_tests::life_device_voice`).
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn life_device_proposals_print_once_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let wide = db.wide_pool(8).await;
    crate::life_devices::proposals::checks::check(&wide).await;
    // A commit that fails (a deferred trigger refuses it) queued nothing, and says so.
    wide.execute_unprepared(
        "CREATE FUNCTION refuse_job() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN RAISE EXCEPTION 'refused at commit'; END $$;
         CREATE CONSTRAINT TRIGGER refuse_job AFTER INSERT ON print_jobs
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION refuse_job();",
    )
    .await
    .expect("trigger");
    let heal = "DROP TRIGGER refuse_job ON print_jobs";
    crate::life_devices::proposals::checks::check_failed_commit(&wide, heal).await;
    wide.close().await.expect("close");
    db.teardown().await;
}

/// Unpairing and the password-reset sweep on Postgres: every kind's rows go, and neither takes
/// its row locks in the opposite order to a card send or a token exchange (40P01).
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn device_unpair_and_sweep_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let wide = db.wide_pool(4).await;
    crate::devices::store::checks::check_lock_order(&wide).await;
    crate::devices::store::checks::check(&wide).await;
    wide.close().await.expect("close");
    db.teardown().await;
}

// ---------------------------------------------------------------------------
// Auth / DB semantics
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn email_case_insensitive_uniqueness_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();
    let now = Utc::now();

    let insert = |email: &str| {
        let email = email.to_string();
        async move {
            user::ActiveModel {
                email: Set(email),
                password_hash: Set(Some("x".to_string())),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(conn)
            .await
        }
    };

    insert("foo@x.test").await.expect("first insert");
    // A different-case duplicate must be rejected by the m001 lower(email) functional
    // unique index (Postgres has no COLLATE NOCASE — this is the PG-arm equivalent).
    assert!(
        insert("FOO@x.test").await.is_err(),
        "case-variant email must collide on the lower(email) unique index"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn public_handle_resolves_case_insensitively_on_pg() {
    // The public-collection resolve (issues #361/#362) is dialect-aware: Postgres has no
    // COLLATE NOCASE, so it matches the functional `lower(username)` unique index. This
    // proves both the case-insensitive `(username, discriminator)` uniqueness AND that a
    // case-varied handle in the URL resolves to the owner on the real PG router — the one
    // path the SQLite security tests can't cover.
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();
    let now = Utc::now();

    // A user whose handle is stored case-preserving as "Alice#0007".
    let alice = user::ActiveModel {
        email: Set("alice@x.test".to_string()),
        password_hash: Set(Some("x".to_string())),
        created_at: Set(now),
        updated_at: Set(now),
        username: Set(Some("Alice".to_string())),
        discriminator: Set(Some(7)),
        ..Default::default()
    }
    .insert(conn)
    .await
    .expect("insert alice");

    // A different-case duplicate `(username, discriminator)` must collide on the functional
    // lower(username) unique index (the PG arm of the case-insensitive constraint).
    let dup = user::ActiveModel {
        email: Set("alice2@x.test".to_string()),
        password_hash: Set(Some("x".to_string())),
        created_at: Set(now),
        updated_at: Set(now),
        username: Set(Some("alice".to_string())),
        discriminator: Set(Some(7)),
        ..Default::default()
    }
    .insert(conn)
    .await;
    assert!(
        dup.is_err(),
        "case-variant (username, discriminator) must collide on lower(username)"
    );

    // Own one card and make the mtg collection public.
    let card_id = insert_card(conn, "pub-ext-1").await;
    collection_item::ActiveModel {
        user_id: Set(alice.id),
        game: Set(GAME.to_string()),
        card_id: Set(card_id),
        quantity: Set(2),
        foil_quantity: Set(0),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(conn)
    .await
    .expect("own card");
    crate::entities::collection_visibility::ActiveModel {
        user_id: Set(alice.id),
        game: Set(GAME.to_string()),
        is_public: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(conn)
    .await
    .expect("make public");

    let router = pg_router(db.conn().clone());

    // The handle resolves case-insensitively on Postgres — the exact, lower, and upper
    // spellings all return the owner's one owned card.
    for handle in ["Alice-0007", "alice-0007", "ALICE-0007"] {
        let (status, body) = get(&router, &format!("/api/u/{handle}/mtg")).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "handle {handle} should resolve: {body:?}"
        );
        assert_eq!(
            data_len(&body),
            1,
            "handle {handle} should list the owned card"
        );
    }
    // A wrong discriminator is a 404 (not a different user's collection).
    let (status, _) = get(&router, "/api/u/alice-0008/mtg").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn issue_with_cooldown_holds_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    // Sequential: first issues, an immediate second is inside the cooldown -> None.
    let uid = insert_user(conn, "cd@x.test").await;
    let first = email_token::issue_with_cooldown(conn, uid, EmailTokenPurpose::VerifyEmail)
        .await
        .expect("first issue");
    assert!(first.is_some());
    let second = email_token::issue_with_cooldown(conn, uid, EmailTokenPurpose::VerifyEmail)
        .await
        .expect("second issue");
    assert!(
        second.is_none(),
        "the immediate re-issue is inside the cooldown"
    );

    // The critical concurrency invariant (mirrors the SQLite unit test on real pooled
    // Postgres): a 20-way burst must issue EXACTLY ONE token. On Postgres the atomic
    // `INSERT … WHERE NOT EXISTS` is NOT atomic under READ COMMITTED, so this only holds
    // if the `pg_advisory_xact_lock` path works — this test is that path's only guard.
    let burst_uid = insert_user(conn, "burst@x.test").await;
    let mut handles = Vec::new();
    for _ in 0..20 {
        let conn = conn.clone();
        handles.push(tokio::spawn(async move {
            email_token::issue_with_cooldown(&conn, burst_uid, EmailTokenPurpose::ResetPassword)
                .await
        }));
    }
    let mut issued = 0;
    for handle in handles {
        if handle.await.expect("task").expect("issue").is_some() {
            issued += 1;
        }
    }
    assert_eq!(
        issued, 1,
        "exactly one token may be issued within the cooldown"
    );

    let rows = crate::entities::prelude::EmailToken::find()
        .filter(crate::entities::email_token::Column::UserId.eq(burst_uid))
        .count(conn)
        .await
        .expect("count tokens");
    assert_eq!(rows, 1, "exactly one row lands for the burst user");

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn refresh_rotation_is_single_use_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    let uid = insert_user(conn, "rot@x.test").await;
    let original = refresh::issue_refresh_token(conn, uid, 0, 30)
        .await
        .expect("issue");
    let (first, second) = tokio::join!(
        refresh::rotate(conn, &original, 30),
        refresh::rotate(conn, &original, 30)
    );
    let rotated = match (
        first.expect("first concurrent rotation"),
        second.expect("second concurrent rotation"),
    ) {
        (refresh::RotateOutcome::Rotated(token), refresh::RotateOutcome::Superseded)
        | (refresh::RotateOutcome::Superseded, refresh::RotateOutcome::Rotated(token)) => token,
        _ => panic!("exactly one concurrent Postgres rotation must mint a token"),
    };

    // Replaying the now-superseded original is still benign while its successor lives.
    let replay = refresh::rotate(conn, &original, 30)
        .await
        .expect("benign superseded");
    assert!(
        matches!(replay, refresh::RotateOutcome::Superseded),
        "a superseded refresh token can't be rotated again, but is a benign double-submit"
    );
    // ...while the freshly-minted successor still rotates.
    refresh::rotate(conn, &rotated.plaintext, 30)
        .await
        .expect("successor rotates");

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn refresh_reuse_and_descendant_rotation_are_serialized_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    let uid = insert_user(conn, "reuse-race@x.test").await;
    let t1 = refresh::issue_refresh_token(conn, uid, 0, 30)
        .await
        .expect("issue t1");
    let refresh::RotateOutcome::Rotated(t2) =
        refresh::rotate(conn, &t1, 30).await.expect("rotate t1")
    else {
        panic!("t1 should rotate");
    };
    let refresh::RotateOutcome::Rotated(t3) = refresh::rotate(conn, &t2.plaintext, 30)
        .await
        .expect("rotate t2")
    else {
        panic!("t2 should rotate");
    };
    let family_id = RefreshToken::find()
        .filter(refresh_token::Column::UserId.eq(uid))
        .one(conn)
        .await
        .expect("query t1")
        .expect("t1 row")
        .family_id;

    // Whichever transaction obtains the user-row lock first, replay detection
    // must finish with no active descendant left behind.
    let (reuse, descendant) = tokio::join!(
        refresh::rotate(conn, &t1, 30),
        refresh::rotate(conn, &t3.plaintext, 30)
    );
    assert!(matches!(
        reuse,
        Err(crate::error::AppError::RefreshRefused(_))
    ));
    assert!(
        matches!(
            descendant,
            Ok(_) | Err(crate::error::AppError::RefreshRefused(_))
        ),
        "descendant rotation returned an unexpected error"
    );

    let family = RefreshToken::find()
        .filter(refresh_token::Column::UserId.eq(uid))
        .filter(refresh_token::Column::FamilyId.eq(family_id))
        .all(conn)
        .await
        .expect("query family");
    assert!(
        family.iter().all(|token| token.revoked_at.is_some()),
        "reuse must leave no active token in the raced family"
    );

    db.teardown().await;
}

// ---------------------------------------------------------------------------
// Collection / prices
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn collection_upsert_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    let uid = insert_user(conn, "coll@x.test").await;
    let card_id = insert_card(conn, "coll-ext-1").await;

    // The exact ON CONFLICT upsert `handlers/collection/write.rs` uses, run twice: the
    // second insert conflicts on (user_id, game, card_id) and DO UPDATEs. On Postgres
    // this only works if the arbiter is inferred from the real unique index.
    let upsert = |q: i32, f: i32| {
        let now = Utc::now();
        async move {
            CollectionItem::insert(collection_item::ActiveModel {
                user_id: Set(uid),
                game: Set(GAME.to_string()),
                card_id: Set(card_id),
                quantity: Set(q),
                foil_quantity: Set(f),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            })
            .on_conflict(
                OnConflict::columns([
                    collection_item::Column::UserId,
                    collection_item::Column::Game,
                    collection_item::Column::CardId,
                ])
                .update_columns([
                    collection_item::Column::Quantity,
                    collection_item::Column::FoilQuantity,
                    collection_item::Column::UpdatedAt,
                ])
                .to_owned(),
            )
            .exec(conn)
            .await
            .expect("upsert");
        }
    };

    upsert(2, 0).await;
    upsert(5, 1).await;
    assert_eq!(
        owned_counts(conn, uid, card_id).await,
        Some((5, 1)),
        "the conflicting insert updated the row (not duplicated it)"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn foil_star_consolidation_folds_on_pg() {
    // The issue #209 legacy fold on live Postgres: exercises the correlated-subquery UPDATE,
    // the insert-missing-base SELECT, and `REPLACE`/`LIKE` over the multibyte `★` — all of
    // which the SQLite unit tests cover, but the SQL runs on both backends unbranched.
    use crate::entities::card;
    use sea_orm::IntoActiveModel;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    // A nonfoil base and its separately-modelled foil `★` sibling (share an oracle id).
    let insert = |id: i32, number: &'static str, finishes: &'static str| async move {
        card::Model {
            external_id: format!("ext-{id}"),
            set_code: "sld".into(),
            collector_number: number.into(),
            finishes: Some(finishes.into()),
            oracle_id: Some("ora-1".into()),
            ..crate::test_support::card_model(id)
        }
        .into_active_model()
        .insert(conn)
        .await
        .expect("insert card")
        .id
    };
    let base_id = insert(1, "741", "nonfoil").await;
    let star_id = insert(2, "741★", "foil").await;

    let uid = insert_user(conn, "foilstar@x.test").await;
    // A legacy star holding (stored as regular, pre-#209) and no base holding yet.
    CollectionItem::insert(collection_item::ActiveModel {
        user_id: Set(uid),
        game: Set(GAME.to_string()),
        card_id: Set(star_id),
        quantity: Set(2),
        foil_quantity: Set(0),
        created_at: Set(Utc::now()),
        updated_at: Set(Utc::now()),
        ..Default::default()
    })
    .exec(conn)
    .await
    .expect("insert star holding");

    crate::migrator::consolidate_foil_star_holdings(conn)
        .await
        .expect("fold");

    assert_eq!(
        owned_counts(conn, uid, base_id).await,
        Some((0, 2)),
        "folded to base foil"
    );
    assert_eq!(
        owned_counts(conn, uid, star_id).await,
        None,
        "star holding removed"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn sealed_exclusives_derivation_on_pg() {
    // The booster-exclusivity pass on live Postgres. The SQLite suites cover the rule; what
    // needs a real backend is the SQL that runs on both unbranched — in particular
    // `clear_non_booster_flags`' `NOT IN (SELECT …)` correlated against `products`, which is
    // the only statement in the pass that isn't a plain filtered UPDATE.
    use crate::entities::{product, sealed_content};
    use crate::test_support::{insert_card, insert_product};
    use sea_orm::PaginatorTrait;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    let shared = insert_card(conn, "sf-shared").await;
    let collector_only = insert_card(conn, "sf-collector").await;
    let collector = insert_product(
        conn,
        "100",
        "Collector Booster Pack",
        "mkm",
        "collector_pack",
        Some("24.99"),
    )
    .await;
    let play = insert_product(
        conn,
        "200",
        "Play Booster Pack",
        "mkm",
        "play_pack",
        Some("4.99"),
    )
    .await;

    let seal = |product_id: i32, card_id: i32| async move {
        sealed_content::ActiveModel {
            game: Set(GAME.to_string()),
            product_id: Set(product_id),
            card_id: Set(card_id),
            membership: Set("booster".to_string()),
            foil: Set(false),
            component: Set(None),
            exclusive: Set(false),
            created_at: Set(Utc::now()),
            updated_at: Set(Utc::now()),
            ..Default::default()
        }
        .insert(conn)
        .await
        .expect("insert sealed content");
    };
    seal(collector, shared).await;
    seal(collector, collector_only).await;
    seal(play, shared).await;

    async fn flagged(conn: &DatabaseConnection, product_id: i32) -> u64 {
        use crate::entities::prelude::SealedContent;
        use crate::entities::sealed_content;
        SealedContent::find()
            .filter(sealed_content::Column::ProductId.eq(product_id))
            .filter(sealed_content::Column::Exclusive.eq(true))
            .count(conn)
            .await
            .expect("count flagged rows")
    }

    crate::catalog::sealed_exclusives::refresh_sealed_exclusives(conn, GAME)
        .await
        .expect("derive exclusives");
    assert_eq!(
        flagged(conn, collector).await,
        1,
        "the collector-only card is exclusive to its family"
    );
    assert_eq!(
        flagged(conn, play).await,
        0,
        "the play booster shares its only card"
    );

    // Reclassify the collector product out of the booster families: the pass can no longer
    // load it, so the stale flag has to be cleared by exclusion.
    product::ActiveModel {
        id: Set(collector),
        product_type: Set("bundle".to_string()),
        ..Default::default()
    }
    .update(conn)
    .await
    .expect("reclassify product");

    crate::catalog::sealed_exclusives::refresh_sealed_exclusives(conn, GAME)
        .await
        .expect("re-derive exclusives");
    assert_eq!(
        flagged(conn, collector).await,
        0,
        "a product that left the booster families keeps no flags"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn foil_star_listing_fold_on_pg() {
    // The catalog-listing fold on live Postgres. The pass itself is Rust over a bounded set,
    // so what needs a real backend is (a) `m..076`'s column + index applying, (b) the
    // multibyte `★` surviving the `LIKE`/strip on the star scan, and (c) the two row
    // predicates — `folded_onto_id IS NULL` and the foil-star arm's guarded
    // `cards.id IS NOT NULL AND cards.id IN (SELECT fv.folded_onto_id …)` semi-join with its
    // comma membership test — rendering and behaving as they do on SQLite.
    use crate::entities::card;
    use crate::entities::prelude::Card;
    use sea_orm::IntoActiveModel;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    // (a): the index is there *and* still partial. The predicate is not decoration — it is
    // what keeps the ~106k `NULL`s (the listings' own side, which must never ride an index)
    // out of it, and `has_folded_foil_variant` spells `IS NOT NULL` into its semi-join to
    // stay implied by it. sea-query cannot express a partial `WHERE`, so `m..076` builds this
    // one from a raw string; only a live Postgres can confirm the string took.
    let indexdef: String = conn
        .query_one(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            "SELECT indexdef FROM pg_indexes WHERE indexname = 'idx_cards_folded_onto_id'",
        ))
        .await
        .expect("query pg_indexes")
        .expect("the fold index exists")
        .try_get("", "indexdef")
        .expect("indexdef column");
    assert!(
        indexdef.contains("(folded_onto_id)")
            && indexdef.contains("WHERE (folded_onto_id IS NOT NULL)"),
        "the fold index must stay partial on the non-NULL side: {indexdef}"
    );

    let insert = |id: i32,
                  set_code: &'static str,
                  number: &'static str,
                  finishes: &'static str,
                  oracle: &'static str,
                  border: &'static str,
                  promo: Option<&'static str>| async move {
        card::Model {
            external_id: format!("ext-{id}"),
            set_code: set_code.into(),
            collector_number: number.into(),
            finishes: Some(finishes.into()),
            oracle_id: Some(oracle.into()),
            border_color: Some(border.into()),
            promo_types: promo.map(str::to_string),
            ..crate::test_support::card_model(id)
        }
        .into_active_model()
        .insert(conn)
        .await
        .expect("insert card");
    };
    // The same card in two finishes (folds), a 9ed-shaped pair whose foil is black-bordered
    // where its nonfoil is white (must not fold), and an orphan star.
    insert(
        1,
        "sld",
        "1587",
        "nonfoil",
        "ora-shelter",
        "borderless",
        None,
    )
    .await;
    insert(
        2,
        "sld",
        "1587★",
        "foil",
        "ora-shelter",
        "borderless",
        Some("rainbowfoil"),
    )
    .await;
    insert(3, "9ed", "188", "nonfoil", "ora-chariot", "white", None).await;
    insert(4, "9ed", "188★", "foil", "ora-chariot", "black", None).await;
    insert(5, "sld", "796★", "foil", "ora-vault", "black", None).await;

    let folds = crate::scryfall::refresh_foil_variant_folds(conn, crate::scryfall::GAME)
        .await
        .expect("fold pass");
    assert_eq!(folds, (1, 0), "only the same-printed-card pair folds");

    let listed = |cond| async move {
        let mut got: Vec<String> = Card::find()
            .filter(cond)
            .all(conn)
            .await
            .expect("filter cards")
            .into_iter()
            .map(|c| c.external_id)
            .collect();
        got.sort();
        got
    };

    assert_eq!(
        listed(crate::scryfall::not_folded_foil_variant()).await,
        ["ext-1", "ext-3", "ext-4", "ext-5"],
        "the 9ed foil and the orphan star keep their own tile"
    );
    assert_eq!(
        listed(
            sea_orm::Condition::all().add(crate::scryfall::has_folded_foil_variant(
                crate::db::Dialect::Postgres,
                None
            ))
        )
        .await,
        ["ext-1"],
        "only the base that lost a star answers is:foil on the fold's strength"
    );
    assert_eq!(
        listed(
            sea_orm::Condition::all().add(crate::scryfall::has_folded_foil_variant(
                crate::db::Dialect::Postgres,
                Some("rainbowfoil")
            ))
        )
        .await,
        ["ext-1"],
        "and the treatment leaf sees the folded star's own promo_types"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn price_snapshot_upsert_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();
    catalog::seed_all(conn).await;

    let n = snapshot_prices(conn, GAME, "2099-01-01")
        .await
        .expect("first snapshot");
    assert!(n > 0, "seeded catalog should produce price rows");
    let n2 = snapshot_prices(conn, GAME, "2099-01-01")
        .await
        .expect("second snapshot");
    assert_eq!(
        n, n2,
        "re-snapshotting the same day processes the same rows"
    );

    // The upsert on (game, card_id, as_of_date) means the second run must not duplicate:
    // exactly `n` rows exist for that date.
    let rows_for_date = CardPriceHistory::find()
        .filter(card_price_history::Column::AsOfDate.eq("2099-01-01"))
        .count(conn)
        .await
        .expect("count price rows");
    assert_eq!(
        rows_for_date, n,
        "same-day re-snapshot upserts, never duplicates"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn sld_drop_snapshot_upsert_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    // PgTestDb::create runs every migration, so this also gates the new m000054 table's DDL on
    // Postgres (a PG-incompatible column/index would panic here).
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    let snap = |slug: &str| {
        format!(
            r#"{{"sets":[{{"game":"mtg","set":"sld","drops":[{{"slug":"{slug}","title":"{slug}","collector_numbers":["1"]}}]}}]}}"#
        )
    };

    // Nothing persisted yet.
    assert_eq!(sld_persist::load(conn).await.expect("load empty"), None);

    // Save, then a second save with different content upserts the singleton row in place — this
    // exercises the ON CONFLICT against the snapshot_key unique index on live Postgres.
    sld_persist::save(conn, &snap("a"), "v1")
        .await
        .expect("save 1");
    sld_persist::save(conn, &snap("b"), "v2")
        .await
        .expect("save 2");

    assert_eq!(
        sld_persist::load(conn).await.expect("load"),
        Some(snap("b"))
    );
    let rows = SldDropSnapshot::find().count(conn).await.expect("count");
    assert_eq!(rows, 1, "singleton key upserts, never duplicates");

    db.teardown().await;
}

// ---------------------------------------------------------------------------
// Search battery (router-driven over the seeded dummy catalog). Each case asserts no
// 5xx (catching SQL-dialect *errors*) plus a positive row assertion where a silent
// divergence would otherwise pass unnoticed.
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn search_smoke_battery_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    catalog::seed_all(db.conn()).await;
    let router = pg_router(db.conn().clone());

    let cards = |q: &str| format!("/api/games/mtg/cards?q={}", enc(q));

    // Case-insensitive substring (LOWER LIKE / ILIKE) — silent-wrong on raw PG.
    let (status, body) = get(&router, &cards("sentinel")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(data_len(&body) > 0 && any_name_contains(&body, "Sentinel"));

    // Exact-name match (`!"…"`) — a single unique dummy name.
    let (status, body) = get(&router, &cards("!\"Dummy Foil-Only Showcase\"")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_u64(), Some(1), "exact match hits one card");

    // Regex (`~*`) — matches the double-faced werewolf card.
    let (status, body) = get(&router, &cards("/Werewolf/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(data_len(&body) > 0, "regex matches the transform card");

    // Legality via json ->> — flip one card to a status the dummy scheme never
    // produces in standard (`banned`; the seeded catalog is only ever
    // `legal`/`not_legal` there — see `dummy_legalities`), so the filter must
    // positively match exactly that card and a broken expression returning 0 rows
    // still fails.
    db.conn()
        .execute_unprepared(
            "UPDATE cards SET legalities = '{\"standard\":\"banned\"}', full_art = TRUE \
             WHERE name = 'Dummy Foil-Only Showcase'",
        )
        .await
        .expect("seed legality + full_art on one card");
    let (status, body) = get(&router, &cards("banned:standard")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["total"].as_u64(),
        Some(1),
        "json ->> legality matches the seeded card"
    );

    // Boolean flag `col IS TRUE` — the same seeded card is now the one full-art print
    // outside the dummy Zeta Set, whose six cards are full-art throughout like the real
    // printings (its gallery treatments are the by-drop demo), so that set is excluded.
    let (status, body) = get(&router, &cards("is:fullart -set:slz")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["total"].as_u64(),
        Some(1),
        "IS TRUE matches the seeded card"
    );

    // is:spell — STRPOS + type_line case-fold; instants/sorceries match.
    let (status, body) = get(&router, &cards("is:spell")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(data_len(&body) > 0, "is:spell matches non-land cards");

    // is:permanent — type_line case-fold LIKE.
    let (status, body) = get(&router, &cards("is:permanent")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        data_len(&body) > 0,
        "is:permanent matches creatures/artifacts"
    );

    // cmc parity (integer-guard, no FLOOR) — dummy cmc values include 2 and 4.
    let (status, body) = get(&router, &cards("cmc:even")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(data_len(&body) > 0, "cmc:even matches even-cost cards");

    // Cross-column numeric compare (integer-string guard + CASE-guarded CAST). Dummy
    // power/toughness are NULL → 0 rows, but the query must not error.
    let (status, _) = get(&router, &cards("pow>tou")).await;
    assert_eq!(status, StatusCode::OK, "pow>tou compiles");

    // Tagger art tags (issue #140) — the correlated, game-scoped EXISTS probe on the
    // ingest-expanded card_art_tags, on live Postgres ($N-renumbered binds). `relic`
    // tags the artwork the two reprint printings share; `object` is its seeded
    // ancestor carrying the same expanded row; an unknown tag matches nothing.
    let (status, body) = get(&router, &cards("art:relic")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["total"].as_u64(),
        Some(2),
        "artwork-keyed: both printings match"
    );
    let (status, body) = get(&router, &cards("atag:object")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_u64(), Some(2), "expanded ancestor matches");
    let (status, body) = get(&router, &cards("art:no-such-tag")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["total"].as_u64(),
        Some(0),
        "unknown tag matches nothing"
    );

    // Tagger oracle tags (issue #760) — the same probe over `card_oracle_tags`, joined on
    // `cards.oracle_id`. `ramp` tags the White Sentinel, the Green Phoenix and the relic's
    // shared oracle id (both printings); `removal` is the seeded parent of `spot-removal`
    // and `sweeper`, carrying both children's cards; an unknown tag matches nothing.
    let (status, body) = get(&router, &cards("otag:ramp")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["total"].as_u64(),
        Some(4),
        "oracle-keyed: every printing"
    );
    let (status, body) = get(&router, &cards("function:removal")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_u64(), Some(2), "expanded parent matches");
    let (status, body) = get(&router, &cards("-otag:ramp")).await;
    assert_eq!(status, StatusCode::OK);
    let (_, all) = get(&router, "/api/games/mtg/cards?page_size=1").await;
    assert_eq!(
        body["total"].as_u64(),
        all["total"].as_u64().map(|n| n - 4),
        "negation is total"
    );
    let (status, body) = get(&router, &cards("otag:no-such-tag")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"].as_u64(), Some(0), "unknown oracle tag");

    // Negation totality (F1): the leaf for a numeric-stat range compare is total (0/1,
    // never NULL) because the integer guard is re-ANDed outside the CASE, so `-pow>=5`
    // INCLUDES the NULL-power dummy cards rather than silently dropping them. Every
    // dummy card has NULL power, so the negation returns the whole catalog.
    let (status, neg) = get(&router, &cards("-pow>=5")).await;
    assert_eq!(status, StatusCode::OK, "-pow>=5 compiles");
    let (all_status, all) = get(&router, "/api/games/mtg/cards?page_size=200").await;
    assert_eq!(all_status, StatusCode::OK);
    assert!(
        data_len(&neg) > 0,
        "-pow>=5 matches the NULL-power dummy cards"
    );
    assert_eq!(
        neg["total"].as_u64(),
        all["total"].as_u64(),
        "-pow>=5 includes every (NULL-power) dummy card, not zero"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn invalid_posix_regex_is_422_not_500_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    catalog::seed_all(db.conn()).await;
    let router = pg_router(db.conn().clone());

    // `\p{L}` is a valid Rust-regex (so it clears our pre-validation) but invalid POSIX
    // ARE, so Postgres's `~*` raises SQLSTATE 2201B at execution. The DbErr→AppError
    // mapping must reclassify that as the same 422 a bad pattern gets on SQLite, not a
    // 500 leaking from the public, unauthenticated search box.
    let (status, body) = get(
        &router,
        &format!("/api/games/mtg/cards?q={}", enc("/\\p{L}/")),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid POSIX regex must be 422, not 500: {body:?}"
    );
    assert_eq!(
        body["error"].as_str(),
        Some("invalid regular expression"),
        "422 carries the invalid-regex message: {body:?}"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn unique_cards_dedupes_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    catalog::seed_all(db.conn()).await;
    let router = pg_router(db.conn().clone());

    // The reprinted relic has two printings sharing one oracle_id.
    let (status, body) = get(
        &router,
        &format!(
            "/api/games/mtg/cards?q={}",
            enc("!\"Dummy Reprinted Relic\"")
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["total"].as_u64(),
        Some(2),
        "two printings before de-dup"
    );

    // `unique:cards` collapses them to one — the GROUP BY → min-id IN-subquery rewrite
    // Postgres needs (it rejects the SQLite bare-column GROUP BY form).
    let (status, body) = get(
        &router,
        &format!(
            "/api/games/mtg/cards?q={}",
            enc("!\"Dummy Reprinted Relic\" unique:cards")
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["total"].as_u64(),
        Some(1),
        "unique:cards de-dups the shared oracle_id"
    );

    db.teardown().await;
}

/// The shared card-page seam (narrow sort-free count, ids then rows) returns exactly what
/// SeaORM's paginator did — rows, order, total, past-the-end page — over Postgres' `unique:`
/// fold (the min-id `IN` subquery) for every sort and direction; and `m..089`'s covering
/// listing index exists with its `INCLUDE` payload and partial predicate.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn card_page_seam_matches_paginator_on_pg() {
    use crate::handlers::catalog::card_page_tests::{assert_matches_paginator, seed};

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    seed(db.conn()).await;
    assert_matches_paginator(db.conn(), crate::db::Dialect::Postgres).await;

    let row = db
        .conn()
        .query_one(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            "SELECT indexdef FROM pg_indexes WHERE indexname = 'idx_cards_listing'",
        ))
        .await
        .unwrap()
        .expect("idx_cards_listing exists");
    let def: String = row.try_get("", "indexdef").unwrap();
    assert!(
        def.contains("(game, name, set_code, collector_number_int, id) INCLUDE ("),
        "{def}"
    );
    assert!(def.ends_with("WHERE (folded_onto_id IS NULL)"), "{def}");
    assert!(!def.contains("price"), "never a price column: {def}");
    assert!(!def.contains("updated_at"), "never updated_at: {def}");
    assert!(
        def.contains("illustration_id"),
        "unique:art / art: key: {def}"
    );
    assert!(!def.contains("security_stamp"), "traded out: {def}");

    db.teardown().await;
}

/// The `a=` leaf (one whole credited artist) finds the same rows on Postgres as on SQLite —
/// Postgres' `LOWER()` is Unicode and its `LIKE` case-sensitive, so the case-folding and the
/// escaping are pinned on the backend where they differ.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn artist_exact_leaf_matches_on_pg() {
    use crate::scryfall::search::artist_exact_tests::{assert_artist_cases, seed};

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    seed(db.conn()).await;
    assert_artist_cases(db.conn(), crate::db::Dialect::Postgres).await;
    db.teardown().await;
}

/// The uncorrelated search-leaf and fold rewrites select exactly what the shapes they
/// replaced did, on live Postgres — where the regex subject, the `unique:` fold and the card
/// leg's pushed-down ranking actually differ from SQLite's: `prints`/`sets`/`papersets`, the
/// foil-★ arm and the regex leaves (plain, negated, OR-composed, over a holdings LEFT JOIN with
/// orphaned rows), the `unique:` fold (same `MIN(id)` representatives) and the universal
/// search's card leg (same rows, same order, every arm, several limits). Also that `m..090`'s
/// `(game, oracle_id, set_code)` index exists beside the kept `m..009` one.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn search_rewrites_match_their_originals_on_pg() {
    use crate::handlers::catalog::rewrite_equivalence_tests::{assert_rewrites_match, seed};

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    seed(db.conn()).await;
    db.conn()
        .execute_unprepared("ANALYZE cards")
        .await
        .expect("analyze");
    assert_rewrites_match(db.conn(), crate::db::Dialect::Postgres).await;

    for (index, expected) in [
        (
            "idx_cards_game_oracle_id_set_code",
            "(game, oracle_id, set_code)",
        ),
        ("idx_cards_game_oracle_id", "(game, oracle_id)"),
    ] {
        let row = db
            .conn()
            .query_one(sea_orm::Statement::from_string(
                sea_orm::DatabaseBackend::Postgres,
                format!("SELECT indexdef FROM pg_indexes WHERE indexname = '{index}'"),
            ))
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("{index} exists"));
        let def: String = row.try_get("", "indexdef").unwrap();
        assert!(def.ends_with(expected), "{def}");
    }
    // The m..027 trigram indexes are built on the seam's expression.
    let row = db
        .conn()
        .query_one(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            "SELECT indexdef FROM pg_indexes WHERE indexname = 'idx_cards_oracle_text_trgm'",
        ))
        .await
        .unwrap()
        .expect("idx_cards_oracle_text_trgm exists");
    let def: String = row.try_get("", "indexdef").unwrap();
    assert!(
        def.contains("lower(COALESCE(oracle_text, ''::text)) gin_trgm_ops"),
        "{def}"
    );

    db.teardown().await;
}

/// Run the MCP `search_cards` filter mode's core the way the tool does: the filter compiled
/// once by the listing's compiler, then the listing's builder with the tool's defaults.
async fn filter_mode(
    state: &AppState,
    filter: &str,
    name: Option<&str>,
    limit: usize,
) -> Vec<(String, String)> {
    use crate::handlers::catalog::{CardFilter, filter_cards};
    let filter = CardFilter::parse("mtg", filter, state.dialect()).expect("filter compiles");
    let group = filter_cards(state, "mtg", &filter, name, 0, limit)
        .await
        .expect("filter mode");
    group
        .data
        .into_iter()
        .map(|card| (card.id, card.name))
        .collect()
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn mcp_search_cores_on_pg() {
    use crate::handlers::catalog::{search_art_tags, search_oracle_tags};

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    catalog::seed_all(db.conn()).await;
    let state = pg_state(db.conn().clone());
    const RELIC_DMB: &str = "dummy-dmb-0080";
    const RELIC_DMU: &str = "dummy-dmu-0013";
    let ids = |rows: &[(String, String)]| rows.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    let names = |rows: &[(String, String)]| rows.iter().map(|(_, n)| n.clone()).collect::<Vec<_>>();

    // The `?q=` lookup core: starts-with first, then the substring matches by count.
    let tags = search_art_tags(&state, "mtg", "stone", 10)
        .await
        .expect("lookup");
    let found: Vec<&str> = tags.iter().map(|t| t.slug.as_str()).collect();
    assert_eq!(found, ["stone", "gemstone", "carved-stone"]);
    // Its oracle-tag twin: `re` prefixes `removal`, then the substring match.
    let tags = search_oracle_tags(&state, "mtg", "re", 10)
        .await
        .expect("oracle lookup");
    let found: Vec<&str> = tags.iter().map(|t| t.slug.as_str()).collect();
    assert_eq!(found, ["removal", "spot-removal"]);

    // Filter mode: the `art:` leaf ($N-renumbered binds) ANDed, folded one per card by the
    // `unique:cards` default — the min-id IN-subquery rewrite on Postgres.
    let rows = filter_mode(&state, "art:relic art:glowing-rune", None, 10).await;
    assert_eq!(names(&rows), ["Dummy Reprinted Relic"], "one row per card");
    assert!(
        filter_mode(&state, "art:relic art:squirrel", None, 10)
            .await
            .is_empty()
    );
    // The fold runs over the filtered rows, so `set:` shows that set's printing.
    for (set, id) in [("dmu", RELIC_DMU), ("dmb", RELIC_DMB)] {
        let rows = filter_mode(&state, &format!("art:relic set:{set}"), None, 10).await;
        assert_eq!(ids(&rows), [id], "{set}");
    }
    assert!(
        filter_mode(&state, "art:relic set:zzz", None, 10)
            .await
            .is_empty()
    );
    // `unique:prints` + `order:`/`direction:` override the defaults; a name query narrows.
    let rows = filter_mode(
        &state,
        "art:relic unique:prints order:released direction:desc",
        Some("reprinted RELIC"),
        10,
    )
    .await;
    assert_eq!(ids(&rows), [RELIC_DMU, RELIC_DMB]);
    let rows = filter_mode(
        &state,
        "art:relic unique:prints order:released direction:asc",
        None,
        10,
    )
    .await;
    assert_eq!(ids(&rows), [RELIC_DMB, RELIC_DMU]);

    // The default EDHREC order over two ranked cards: tag the relic painting `animal` too and
    // rank its printings (10) above the sentinel (42); the relic leads.
    {
        use crate::entities::{card, card_art_tag};
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Set, sea_query::Expr};
        card_art_tag::Entity::insert(card_art_tag::ActiveModel {
            id: sea_orm::NotSet,
            game: Set("mtg".to_string()),
            tag_slug: Set("animal".to_string()),
            illustration_id: Set("dummy-illustration-relic-0001".to_string()),
        })
        .exec(db.conn())
        .await
        .expect("tag relic animal");
        card::Entity::update_many()
            .col_expr(card::Column::EdhrecRank, Expr::value(10))
            .filter(card::Column::ExternalId.is_in([RELIC_DMB, RELIC_DMU]))
            .exec(db.conn())
            .await
            .expect("rank relic");
    }
    let rows = filter_mode(&state, "art:animal", None, 10).await;
    assert_eq!(
        names(&rows),
        ["Dummy Reprinted Relic", "Dummy White Sentinel"]
    );
    {
        use crate::entities::card;
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, sea_query::Expr};
        card::Entity::update_many()
            .col_expr(card::Column::EdhrecRank, Expr::value(100))
            .filter(card::Column::ExternalId.is_in([RELIC_DMB, RELIC_DMU]))
            .exec(db.conn())
            .await
            .expect("re-rank relic");
    }
    let rows = filter_mode(&state, "art:animal", None, 10).await;
    assert_eq!(
        names(&rows),
        ["Dummy White Sentinel", "Dummy Reprinted Relic"]
    );
    let rows = filter_mode(&state, "art:animal -t:artifact", None, 10).await;
    assert_eq!(names(&rows), ["Dummy White Sentinel"]);

    db.teardown().await;
}

/// The release calendar's core, as the MCP `list_releases` tool and the REST handler call
/// it: a set with what its catalog group ships, the `sl`-prefix upgrade, and a Secret Lair
/// drop dated off its `sld` cards — on Postgres. (The keyword glossary is a static table, so
/// `search_keywords` has no database leg to exercise here.)
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn mcp_release_calendar_core_on_pg() {
    use crate::handlers::catalog::{ReleaseParams, release_calendar};

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    catalog::seed_all(db.conn()).await;
    let state = pg_state(db.conn().clone());
    let window = |from: &str, to: &str| ReleaseParams {
        from: Some(from.to_string()),
        to: Some(to.to_string()),
    };

    let june = release_calendar(&state, "mtg", &window("2024-06-01", "2024-06-30"))
        .await
        .expect("calendar");
    assert_eq!(june.sets.len(), 1);
    assert_eq!(june.sets[0].set.code, "dmu");
    assert_eq!(june.sets[0].precons.len(), 1);
    assert_eq!(june.sets[0].products.len(), 2);
    assert!(june.secret_lair_drops.is_empty());

    let september = release_calendar(&state, "mtg", &window("2026-09-01", "2026-09-30"))
        .await
        .expect("calendar");
    assert_eq!(september.sets.len(), 1);
    assert!(september.sets[0].secret_lair);
    assert_eq!(september.secret_lair_drops.len(), 1);
    assert_eq!(september.secret_lair_drops[0].title, "Eldraine Wonderland");
    assert_eq!(september.secret_lair_drops[0].released_at, "2026-09-25");
    assert_eq!(
        september.secret_lair_drops[0].first_released_at,
        "2026-09-25"
    );
    // A Friday first date: no usual schedule, so the sale time is said to be unknown.
    assert!(september.secret_lair_drops[0].sale.is_none());
    assert!(september.secret_lair_drops[0].sale_time_unknown);

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn order_usd_sorts_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    catalog::seed_all(db.conn()).await;
    let router = pg_router(db.conn().clone());

    let (status, body) = get(
        &router,
        "/api/games/mtg/cards?sort=usd&dir=asc&page_size=200",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "numeric CAST price sort compiles");
    let data = body["data"].as_array().expect("data array");
    assert!(!data.is_empty(), "the seeded catalog has priced cards");

    // The sort key is `COALESCE(usd, usd_foil)` cast to REAL, NULLS LAST (matches
    // `price_real_expr`). Assert the effective price is non-decreasing and every
    // unpriced (both null) card sorts after every priced one.
    let effective = |card: &Value| -> Option<f64> {
        for key in ["usd", "usd_foil"] {
            if let Some(v) = card["prices"][key]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
            {
                return Some(v);
            }
        }
        None
    };
    let mut prev: Option<f64> = None;
    let mut seen_null = false;
    for card in data {
        match effective(card) {
            Some(v) => {
                assert!(!seen_null, "a priced card sorted after an unpriced one");
                if let Some(p) = prev {
                    assert!(v >= p - 1e-9, "usd asc not non-decreasing: {p} then {v}");
                }
                prev = Some(v);
            }
            None => seen_null = true,
        }
    }

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn card_names_autocomplete_case_insensitive_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    catalog::seed_all(db.conn()).await;
    let router = pg_router(db.conn().clone());

    // A lowercase term must match the title-case names (ILIKE/LOWER); the result is a
    // list of DISTINCT names (the `GROUP BY name` + `ORDER BY MAX(rank)` rewrite that
    // Postgres needs — its DISTINCT form rejects an order-by expr not in the select).
    let (status, body) = get(&router, "/api/games/mtg/card-names?q=sentinel").await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = body["data"]
        .as_array()
        .expect("data array")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(!names.is_empty(), "case-insensitive match returns names");
    assert!(
        names.contains(&"Dummy White Sentinel"),
        "expected the Sentinel card among the suggestions: {names:?}"
    );
    let distinct: HashSet<&&str> = names.iter().collect();
    assert_eq!(names.len(), distinct.len(), "suggestions must be distinct");

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn set_list_nulls_last_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    catalog::seed_all(db.conn()).await;

    // Insert a set with no release date; it must sort LAST under `released_at DESC NULLS
    // LAST` (Postgres defaults DESC to NULLs FIRST, so a bare order_by_desc would put it
    // first — the `order_by_with_nulls(.., Last)` fix is what this pins).
    let now = Utc::now();
    card_set::ActiveModel {
        game: Set(GAME.to_string()),
        code: Set("zzz".to_string()),
        name: Set("Zzz Undated".to_string()),
        card_count: Set(0),
        digital: Set(false),
        released_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db.conn())
    .await
    .expect("insert undated set");

    let router = pg_router(db.conn().clone());
    let (status, body) = get(&router, "/api/games/mtg/sets").await;
    assert_eq!(status, StatusCode::OK);
    let data = body["data"].as_array().expect("data array");
    assert_eq!(
        data.last().and_then(|s| s["code"].as_str()),
        Some("zzz"),
        "the undated set sorts last (NULLS LAST), not first"
    );

    db.teardown().await;
}

// ---------------------------------------------------------------------------
// Sealed products (public catalog) — the PR #184 surface. Seeds the dummy catalog
// (which seeds products + their price history through the same ON CONFLICT upsert
// paths, so this also proves those arbiters resolve on PG) and exercises the two
// backend-aware fragments in the product handler: the case-folded `q` name search
// (LOWER-both) and the nullable, decimal-guarded price sort (CAST + NULLS LAST).
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn products_list_search_and_price_sort_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    catalog::seed_all(db.conn()).await;
    let router = pg_router(db.conn().clone());

    // The full list comes back (the dummy catalog seeds several sealed products).
    let (status, body) = get(&router, "/api/games/mtg/products?page_size=200").await;
    assert_eq!(status, StatusCode::OK);
    assert!(data_len(&body) >= 4, "seeded catalog has sealed products");

    // A lowercase `q` must match the title-cased product names (the LOWER-both fold —
    // silent-wrong on raw PG, whose LIKE is case-sensitive).
    let (status, body) = get(
        &router,
        &format!("/api/games/mtg/products?q={}", enc("commander")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        data_len(&body) > 0 && any_name_contains(&body, "Commander"),
        "case-insensitive product search matches the Commander deck: {body:?}"
    );

    // Price sort asc: the numeric CAST (decimal-shape-guarded on PG, so a non-decimal
    // price string can't error the CAST) must compile, the effective price must be
    // non-decreasing, and the unpriced product parks last (NULLS LAST — Postgres
    // defaults DESC/ASC NULL placement such that a bare order_by would misplace it).
    let (status, body) = get(
        &router,
        "/api/games/mtg/products?sort=price&dir=asc&page_size=200",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "product price CAST sort compiles");
    let data = body["data"].as_array().expect("data array");
    assert!(!data.is_empty(), "the seeded catalog has priced products");

    let effective = |p: &Value| -> Option<f64> {
        for key in ["usd", "usd_foil"] {
            if let Some(v) = p["prices"][key]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
            {
                return Some(v);
            }
        }
        None
    };
    let mut prev: Option<f64> = None;
    let mut seen_null = false;
    for p in data {
        match effective(p) {
            Some(v) => {
                assert!(!seen_null, "a priced product sorted after an unpriced one");
                if let Some(prev) = prev {
                    assert!(
                        v >= prev - 1e-9,
                        "price asc not non-decreasing: {prev} then {v}"
                    );
                }
                prev = Some(v);
            }
            None => seen_null = true,
        }
    }
    assert!(
        seen_null,
        "the null-priced dummy product is present and parked last (NULLS LAST)"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn keyword_trgm_index_serves_kw_on_pg() {
    // `m..078` builds a GIN trigram index on the `kw:` leaf's exact expression. What needs a
    // live backend: (a) the raw `CREATE INDEX` string took, as a `gin_trgm_ops` index on
    // `keywords`; (b) the planner *matches* it against the expression the leaf compiles —
    // Postgres uses an expression index only while the two are identical, and only Postgres
    // can say whether they are (the unit canary pins the leaf's text, not the match); and
    // (c) the listing and its count-free preview answer the same `kw:` rows in the same order.
    use crate::entities::card;
    use sea_orm::{IntoActiveModel, TransactionTrait};

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    // (a)
    let indexdef: String = conn
        .query_one(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            "SELECT indexdef FROM pg_indexes WHERE indexname = 'idx_cards_keywords_trgm'",
        ))
        .await
        .expect("query pg_indexes")
        .expect("the keyword trigram index exists")
        .try_get("", "indexdef")
        .expect("indexdef column");
    assert!(
        indexdef.contains("USING gin")
            && indexdef.contains("gin_trgm_ops")
            && indexdef.contains("keywords"),
        "must be a pg_trgm GIN index over the keywords expression: {indexdef}"
    );

    for (id, keywords, price) in [
        (1, Some("Flying,Trample"), "3.00"),
        (2, Some("Flying"), "12.50"),
        (3, Some("Trample"), "9.99"),
        (4, None, "1.00"),
    ] {
        card::Model {
            external_id: format!("ext-{id}"),
            keywords: keywords.map(str::to_string),
            price_usd: Some(price.to_string()),
            ..crate::test_support::card_model(id)
        }
        .into_active_model()
        .insert(conn)
        .await
        .expect("insert card");
    }

    // (b): with the sequential scan priced out, the plan can only name the index if the
    // planner matched its expression against the leaf's — the same text the migration was
    // rendered from, so this is the textual lock-step proven on the backend it protects.
    // The predicate stands alone: on a four-row table the listing's `game = ?` would let
    // the planner take the cheap `game` b-tree and *filter* the keyword, proving nothing,
    // whereas nothing but the trigram index can serve the keyword expression itself.
    let predicate = format!(
        "{} LIKE '%,flying,%' ESCAPE '\\'",
        crate::scryfall::search::array_member_expr("keywords")
    );
    let txn = conn.begin().await.expect("begin");
    txn.execute_unprepared("SET LOCAL enable_seqscan = off")
        .await
        .expect("disable seq scan for this transaction");
    let plan: Vec<String> = txn
        .query_all(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            format!("EXPLAIN SELECT id FROM cards WHERE {predicate}"),
        ))
        .await
        .expect("explain")
        .iter()
        .map(|row| row.try_get::<String>("", "QUERY PLAN").expect("plan line"))
        .collect();
    txn.rollback().await.expect("rollback");
    assert!(
        plan.iter()
            .any(|line| line.contains("idx_cards_keywords_trgm")),
        "the kw: predicate must be served by the trigram index:\n{}",
        plan.join("\n")
    );

    // (c)
    let router = pg_router(db.conn().clone());
    let q = enc("kw:flying");
    let (status, page) = get(
        &router,
        &format!("/api/games/mtg/cards?q={q}&sort=price&dir=desc&page_size=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let (status, preview) = get(
        &router,
        &format!("/api/games/mtg/cards/preview?q={q}&sort=price&dir=desc&limit=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let ids = |body: &Value| -> Vec<String> {
        body["data"]
            .as_array()
            .expect("data array")
            .iter()
            .map(|row| row["id"].as_str().expect("id").to_string())
            .collect()
    };
    assert_eq!(
        ids(&page),
        vec!["ext-2", "ext-1"],
        "priciest Flying cards first"
    );
    assert_eq!(ids(&preview), ids(&page));
    assert_eq!(page["total"], 2);
    assert_eq!(preview["has_more"], false);
    assert!(preview.get("total").is_none());

    db.teardown().await;
}

// ---------------------------------------------------------------------------
// Atomicity claims (holdings adjust, OAuth codes / refresh / password reset)
// ---------------------------------------------------------------------------

/// `apply_delta`'s "the first statement is the write" on Postgres's READ COMMITTED: N
/// concurrent `+1`s over a pool wide enough for them all to be in flight end at exactly N
/// (an in-transaction read-then-write would lose some), and a concurrent removal storm
/// saturates at zero. Also runs the adjust upsert's table-qualified `ON CONFLICT DO UPDATE`
/// + `CASE` on the real dialect.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn holdings_adjust_is_atomic_on_pg() {
    use crate::entities::wishlist_item;
    use crate::handlers::shared::HoldingDelta;
    use crate::handlers::shared::holdings_adjust::apply_delta;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let uid = insert_user(db.conn(), "adjust-pg@x.test").await;
    let card_id = insert_card(db.conn(), "adjust-pg-1").await;
    let wide = db.wide_pool(8).await;

    const N: i32 = 40;
    let add = |delta: HoldingDelta| {
        let wide = wide.clone();
        tokio::spawn(async move {
            apply_delta::<collection_item::Entity>(&wide, uid, GAME, card_id, delta).await
        })
    };
    let tasks: Vec<_> = (0..N)
        .map(|i| {
            add(if i % 2 == 0 {
                HoldingDelta {
                    quantity: 1,
                    foil_quantity: 0,
                }
            } else {
                HoldingDelta {
                    quantity: 0,
                    foil_quantity: 1,
                }
            })
        })
        .collect();
    for task in tasks {
        task.await.expect("task").expect("adjust");
    }
    assert_eq!(
        owned_counts(db.conn(), uid, card_id).await,
        Some((N / 2, N / 2)),
        "concurrent +1s lost an update"
    );

    // More removals than copies: every one succeeds, the counts floor at zero and the
    // row goes.
    let tasks: Vec<_> = (0..N + 10)
        .map(|_| {
            add(HoldingDelta {
                quantity: -1,
                foil_quantity: -1,
            })
        })
        .collect();
    for task in tasks {
        task.await.expect("task").expect("remove");
    }
    assert_eq!(owned_counts(db.conn(), uid, card_id).await, None);

    // The wish-list table renders from the same statement.
    let tasks: Vec<_> = (0..N)
        .map(|_| {
            let wide = wide.clone();
            tokio::spawn(async move {
                apply_delta::<wishlist_item::Entity>(
                    &wide,
                    uid,
                    GAME,
                    card_id,
                    HoldingDelta {
                        quantity: 1,
                        foil_quantity: 0,
                    },
                )
                .await
            })
        })
        .collect();
    for task in tasks {
        task.await.expect("task").expect("adjust");
    }
    let wanted = crate::entities::prelude::WishlistItem::find()
        .filter(wishlist_item::Column::UserId.eq(uid))
        .one(db.conn())
        .await
        .expect("query")
        .expect("row");
    assert_eq!(wanted.quantity, N);

    wide.close().await.expect("close");
    db.teardown().await;
}

/// The printing move's fixed lock order on Postgres: concurrent opposite moves (A→B beside
/// B→A) for one user, plus adjusts on the source, each lock both rows lower-card-id first, so
/// they serialize instead of deadlocking (40P01). Every call either succeeds or fails only
/// by "not held" / "only N held" — never a database error — and the copies are conserved.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn holdings_move_serializes_opposite_moves_on_pg() {
    use crate::error::AppError;
    use crate::handlers::shared::HoldingDelta;
    use crate::handlers::shared::holdings_adjust::apply_delta;
    use crate::handlers::shared::holdings_move::move_in;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let uid = insert_user(db.conn(), "move-pg@x.test").await;
    let a = insert_card(db.conn(), "move-pg-a").await;
    let b = insert_card(db.conn(), "move-pg-b").await;
    crate::test_support::insert_holding(db.conn(), uid, a, 20, 0).await;
    crate::test_support::insert_holding(db.conn(), uid, b, 20, 0).await;
    let wide = db.wide_pool(8).await;

    const N: usize = 40;
    let tasks: Vec<_> = (0..N)
        .map(|i| {
            let wide = wide.clone();
            let (from, to) = if i % 2 == 0 { (a, b) } else { (b, a) };
            tokio::spawn(async move {
                move_in::<collection_item::Entity>(&wide, uid, GAME, from, to, false, Some(1))
                    .await
                    .map(|_| ())
            })
        })
        .collect();
    // An adjust on each row alongside: one `+1` per row, so the total grows by exactly 2.
    let adjusts: Vec<_> = [a, b]
        .into_iter()
        .map(|card_id| {
            let wide = wide.clone();
            tokio::spawn(async move {
                apply_delta::<collection_item::Entity>(
                    &wide,
                    uid,
                    GAME,
                    card_id,
                    HoldingDelta {
                        quantity: 1,
                        foil_quantity: 0,
                    },
                )
                .await
            })
        })
        .collect();
    for task in tasks {
        match task.await.expect("task") {
            Ok(()) => {}
            // Only the move's own refusals are acceptable, never a DB error (a deadlock).
            Err(AppError::NotFound(_) | AppError::Validation(_)) => {}
            Err(other) => panic!("a concurrent move failed with {other:?}"),
        }
    }
    for task in adjusts {
        task.await.expect("task").expect("adjust");
    }
    let held = |id| owned_counts(db.conn(), uid, id);
    let (qa, _) = held(a).await.unwrap_or((0, 0));
    let (qb, _) = held(b).await.unwrap_or((0, 0));
    assert_eq!(qa + qb, 42, "copies are conserved across concurrent moves");

    wide.close().await.expect("close");
    db.teardown().await;
}

/// The OAuth fixtures these tests share: a client, its validated request, a PKCE verifier.
mod oauth_fixture {
    use super::*;
    use crate::oauth::{
        OAuthAudience, authorize::ValidatedAuthorization, clients, pkce, scope::GrantedScope,
    };

    pub const REDIRECT: &str = "https://app.example/cb";
    pub const RESOURCE: &str = "https://tcglense.example/api/mcp";
    pub const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

    pub async fn client(db: &DatabaseConnection) -> crate::entities::oauth_client::Model {
        clients::register(db, Some("Test".into()), &[REDIRECT.to_string()])
            .await
            .expect("register")
            .model
    }

    pub fn request(client: &crate::entities::oauth_client::Model) -> ValidatedAuthorization {
        ValidatedAuthorization {
            client: client.clone(),
            redirect_uri: REDIRECT.to_string(),
            scope: GrantedScope::ReadWrite,
            audience: OAuthAudience::Mcp,
            resource: RESOURCE.to_string(),
            code_challenge: pkce::challenge_for(VERIFIER),
            state: None,
        }
    }

    pub fn exchange_params(code: &str) -> crate::oauth::codes::CodeExchange<'_> {
        crate::oauth::codes::CodeExchange {
            code,
            redirect_uri: REDIRECT,
            code_verifier: VERIFIER,
            resource: None,
        }
    }

    /// The user's grants that are still live (not revoked).
    pub async fn live_grants(db: &DatabaseConnection, user_id: i32) -> u64 {
        use crate::entities::{oauth_grant, prelude::OauthGrant};
        OauthGrant::find()
            .filter(oauth_grant::Column::UserId.eq(user_id))
            .filter(oauth_grant::Column::RevokedAt.is_null())
            .count(db)
            .await
            .expect("count grants")
    }
}

/// Two concurrent exchanges of one code: exactly one mints tokens, and the loser — a code
/// used twice — revokes the grant the winner created.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn oauth_code_exchange_is_single_use_on_pg() {
    use crate::oauth::{codes, scope::GrantedScope};
    use oauth_fixture::*;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let uid = insert_user(db.conn(), "code-race@x.test").await;
    let client = client(db.conn()).await;
    let wide = db.wide_pool(4).await;
    let code = codes::issue(
        db.conn(),
        uid,
        0,
        &request(&client),
        GrantedScope::ReadWrite,
    )
    .await
    .expect("code");

    let (first, second) = tokio::join!(
        codes::exchange(&wide, &client, exchange_params(&code)),
        codes::exchange(&wide, &client, exchange_params(&code)),
    );
    assert_eq!(
        usize::from(first.is_ok()) + usize::from(second.is_ok()),
        1,
        "exactly one concurrent exchange of a code may succeed"
    );
    assert_eq!(
        live_grants(db.conn(), uid).await,
        0,
        "the replayed code's grant must be revoked"
    );

    wide.close().await.expect("close");
    db.teardown().await;
}

/// A password reset racing a code exchange never leaves a live grant behind, whichever
/// takes the user-row lock first. (1) The reset holds the lock while an exchange starts:
/// the exchange waits, then finds the code spent / its generation moved on. (2) Both
/// started together, many times: whatever the interleaving, no grant survives.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn password_reset_and_code_exchange_are_serialized_on_pg() {
    use crate::oauth::{codes, grants, scope::GrantedScope};
    use oauth_fixture::*;
    use sea_orm::{TransactionTrait, sea_query::Expr};

    /// The reset transaction's OAuth-relevant statements, in its order: lock the user row,
    /// bump the session generation, sweep grants and outstanding codes.
    async fn reset_in<C: ConnectionTrait>(txn: &C, uid: i32) {
        assert!(
            refresh::lock_user_session_state(txn, uid)
                .await
                .expect("lock")
        );
        crate::entities::prelude::User::update_many()
            .col_expr(
                user::Column::SessionVersion,
                Expr::col(user::Column::SessionVersion).add(1),
            )
            .filter(user::Column::Id.eq(uid))
            .exec(txn)
            .await
            .expect("bump");
        grants::revoke_all_for_user(txn, uid).await.expect("sweep");
    }

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let uid = insert_user(db.conn(), "reset-race@x.test").await;
    let client = client(db.conn()).await;
    let wide = db.wide_pool(4).await;

    // (1) Deterministic order: the reset holds the lock across the exchange's start.
    let code = codes::issue(
        db.conn(),
        uid,
        0,
        &request(&client),
        GrantedScope::ReadWrite,
    )
    .await
    .expect("code");
    let txn = wide.begin().await.expect("begin reset");
    reset_in(&txn, uid).await;
    let exchange = {
        let wide = wide.clone();
        let client = client.clone();
        let code = code.clone();
        tokio::spawn(async move {
            codes::exchange(&wide, &client, exchange_params(&code))
                .await
                .is_ok()
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    txn.commit().await.expect("commit reset");
    assert!(
        !exchange.await.expect("exchange task"),
        "an exchange that waited on a reset must fail"
    );
    assert_eq!(live_grants(db.conn(), uid).await, 0);

    // (2) Free-running races at the current generation.
    for round in 0..20 {
        let version = crate::entities::prelude::User::find_by_id(uid)
            .one(db.conn())
            .await
            .expect("query")
            .expect("user")
            .session_version;
        let code = codes::issue(
            db.conn(),
            uid,
            version,
            &request(&client),
            GrantedScope::ReadWrite,
        )
        .await
        .expect("code");
        let reset = async {
            let txn = wide.begin().await.expect("begin reset");
            reset_in(&txn, uid).await;
            txn.commit().await.expect("commit reset");
        };
        let (_, _) = tokio::join!(
            reset,
            codes::exchange(&wide, &client, exchange_params(&code))
        );
        assert_eq!(
            live_grants(db.conn(), uid).await,
            0,
            "round {round}: a grant outlived the password reset"
        );
    }

    wide.close().await.expect("close");
    db.teardown().await;
}

/// A password reset racing an API-key create never leaves a live key behind, whichever
/// takes the user-row lock first — the key twin of
/// `password_reset_and_code_exchange_are_serialized_on_pg`. (1) The reset holds the lock
/// while a create starts: the create waits, then finds the generation moved on. (2) Both
/// started together, many times: whatever the interleaving, no key survives.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn password_reset_and_api_key_create_are_serialized_on_pg() {
    use crate::auth::api_key::{self, ApiKeyScope};
    use crate::entities::{api_key as api_key_entity, prelude::ApiKey};
    use sea_orm::{TransactionTrait, sea_query::Expr};

    /// The reset transaction's key-relevant statements, in its order: lock the user row,
    /// bump the session generation, sweep the keys.
    async fn reset_in<C: ConnectionTrait>(txn: &C, uid: i32) {
        assert!(
            refresh::lock_user_session_state(txn, uid)
                .await
                .expect("lock")
        );
        crate::entities::prelude::User::update_many()
            .col_expr(
                user::Column::SessionVersion,
                Expr::col(user::Column::SessionVersion).add(1),
            )
            .filter(user::Column::Id.eq(uid))
            .exec(txn)
            .await
            .expect("bump");
        api_key::revoke_all_for_user(txn, uid).await.expect("sweep");
    }

    async fn live_keys(db: &DatabaseConnection, uid: i32) -> u64 {
        ApiKey::find()
            .filter(api_key_entity::Column::UserId.eq(uid))
            .filter(api_key_entity::Column::RevokedAt.is_null())
            .count(db)
            .await
            .expect("count keys")
    }

    async fn create(db: &DatabaseConnection, uid: i32, version: i64) -> bool {
        matches!(
            api_key::issue_for_session(db, uid, version, 25, "k", ApiKeyScope::Read, None).await,
            Ok(api_key::SessionKeyIssue::Issued(_))
        )
    }

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let uid = insert_user(db.conn(), "key-reset-race@x.test").await;
    let wide = db.wide_pool(4).await;

    // (1) Deterministic order: the reset holds the lock across the create's start.
    let txn = wide.begin().await.expect("begin reset");
    reset_in(&txn, uid).await;
    let created = {
        let wide = wide.clone();
        tokio::spawn(async move { create(&wide, uid, 0).await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    txn.commit().await.expect("commit reset");
    assert!(
        !created.await.expect("create task"),
        "a create that waited on a reset must fail"
    );
    assert_eq!(live_keys(db.conn(), uid).await, 0);

    // (2) Free-running races at the current generation.
    for round in 0..20 {
        let version = crate::entities::prelude::User::find_by_id(uid)
            .one(db.conn())
            .await
            .expect("query")
            .expect("user")
            .session_version;
        let reset = async {
            let txn = wide.begin().await.expect("begin reset");
            reset_in(&txn, uid).await;
            txn.commit().await.expect("commit reset");
        };
        let (_, _) = tokio::join!(reset, create(&wide, uid, version));
        assert_eq!(
            live_keys(db.conn(), uid).await,
            0,
            "round {round}: a key outlived the password reset"
        );
    }

    wide.close().await.expect("close");
    db.teardown().await;
}

/// Two concurrent refreshes of one token: exactly one rotates, and the loser — inside the
/// reuse grace window — is the benign race that keeps the grant alive.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn oauth_refresh_rotation_race_keeps_the_grant_on_pg() {
    use crate::oauth::{codes, scope::GrantedScope, tokens};
    use oauth_fixture::*;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let uid = insert_user(db.conn(), "refresh-race@x.test").await;
    let client = client(db.conn()).await;
    let wide = db.wide_pool(4).await;
    let code = codes::issue(
        db.conn(),
        uid,
        0,
        &request(&client),
        GrantedScope::ReadWrite,
    )
    .await
    .expect("code");
    let issued = codes::exchange(db.conn(), &client, exchange_params(&code))
        .await
        .map_err(|_| "exchange failed")
        .expect("exchange");

    let (first, second) = tokio::join!(
        tokens::rotate_refresh(&wide, &issued.refresh_token, &client, None, None),
        tokens::rotate_refresh(&wide, &issued.refresh_token, &client, None, None),
    );
    let winner = match (first, second) {
        (Ok(tokens), Err(_)) | (Err(_), Ok(tokens)) => tokens,
        _ => panic!("exactly one concurrent refresh may rotate"),
    };
    assert_eq!(
        live_grants(db.conn(), uid).await,
        1,
        "the benign race kept the grant"
    );
    assert!(
        tokens::rotate_refresh(db.conn(), &winner.refresh_token, &client, None, None)
            .await
            .is_ok(),
        "the winner's successor still rotates"
    );

    wide.close().await.expect("close");
    db.teardown().await;
}

/// The maintenance prunes' `NOT IN` / join-shaped deletes run on the real dialect (the
/// SQLite unit test `oauth::tests::prunes_reap_dead_rows_and_keep_live_ones` pins what each
/// one keeps and reaps).
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn oauth_prunes_run_on_pg() {
    use crate::oauth::{clients, codes, grants, scope::GrantedScope, tokens};
    use oauth_fixture::*;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();
    let uid = insert_user(conn, "prune@x.test").await;
    let client = client(conn).await;
    let code = codes::issue(conn, uid, 0, &request(&client), GrantedScope::ReadWrite)
        .await
        .expect("code");
    codes::exchange(conn, &client, exchange_params(&code))
        .await
        .map_err(|_| "exchange failed")
        .expect("exchange");

    codes::prune_dead(conn).await.expect("codes");
    tokens::prune_dead(conn).await.expect("tokens");
    grants::prune_dead(conn).await.expect("grants");
    clients::prune_unused(conn).await.expect("clients");
    assert_eq!(
        live_grants(conn, uid).await,
        1,
        "a fresh, live grant survives every prune"
    );

    db.teardown().await;
}

// ---------------------------------------------------------------------------
// Play table: the seat joins' unique-index backstops
// ---------------------------------------------------------------------------

/// The four staged collision scenarios (`handlers::tools::play::join_races`) on live
/// Postgres: its unique-violation shape (SQLSTATE 23505, raised inside a transaction that is
/// then aborted) must read as `db::is_unique_violation` exactly as SQLite's 2067 does, and
/// the loser's rollback must leave the connection usable for the re-read.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn play_join_collisions_on_pg() {
    use crate::handlers::tools::play::join_races;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let state = pg_state(db.conn().clone());
    join_races::assistant_index_collision(&state, "PG").await;
    join_races::seat_index_collision_then_retry(&state, "PG").await;
    join_races::seat_index_collision_exhausted(&state, "PG").await;
    join_races::human_join_collision(&state, "PG").await;
    db.teardown().await;
}

/// A genuinely concurrent assistant join on Postgres: eight joins of the same account's
/// assistant at once, over a pool wide enough that their transactions really overlap. Whether
/// a loser is caught by the in-transaction re-check or by `idx_play_seats_room_assistant`,
/// every call answers (none errors), all eight get the same seat, exactly one created it, and
/// one row exists.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn concurrent_assistant_joins_seat_one_on_pg() {
    use crate::entities::prelude::{PlaySeat, User};
    use crate::entities::{play_room, play_seat};
    use crate::handlers::tools::play::assistant::join_as_assistant_for;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let wide = db.wide_pool(8).await;
    let state = pg_state(wide.clone());
    let uid = insert_user(&wide, "play-race@x.test").await;
    let host = User::find_by_id(uid)
        .one(&wide)
        .await
        .expect("read")
        .expect("user");
    let now = Utc::now();
    let room = play_room::ActiveModel {
        code: Set("PGRACE".to_string()),
        game: Set("mtg".to_string()),
        host_user_id: Set(uid),
        label: Set(String::new()),
        format: Set("constructed".to_string()),
        starting_life: Set(20),
        max_players: Set(6),
        status: Set("lobby".to_string()),
        state: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&wide)
    .await
    .expect("room");

    let joins = futures_util::future::join_all(
        (0..8).map(|_| join_as_assistant_for(&state, "mtg", "PGRACE", &host, None)),
    )
    .await;
    let joins: Vec<_> = joins
        .into_iter()
        .map(|join| join.expect("every concurrent join answers"))
        .collect();
    assert_eq!(joins.iter().filter(|join| join.created).count(), 1);
    assert!(joins.iter().all(|join| join.seat.id == joins[0].seat.id));
    let rows = PlaySeat::find()
        .filter(play_seat::Column::RoomId.eq(room.id))
        .filter(play_seat::Column::AssistantUserId.eq(uid))
        .count(&wide)
        .await
        .expect("count");
    assert_eq!(rows, 1);

    wide.close().await.expect("close");
    db.teardown().await;
}

/// The life play stats' event aggregate (`play_stats/chains.rs`) on live Postgres: both
/// groupings answer the brute-force fold, and with the planner steered off the plans a
/// handful of rows invites (seq and bitmap scans — on a real-size dataset it picks the index
/// itself) it reads the events index-only through the covering index.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn life_play_stats_chain_aggregate_on_pg() {
    use crate::db::Dialect;
    use crate::handlers::tools::life::play_stats_chain_tests as chains;
    use sea_orm::{Statement, TransactionTrait};

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();
    let me = chains::seed(conn).await;
    let expected = chains::brute_force(conn, me).await;
    assert_eq!(expected.len(), 18, "{expected:?}");
    assert_eq!(
        chains::aggregate(conn, Dialect::Postgres, me).await,
        expected
    );
    assert_eq!(chains::aggregate(conn, Dialect::Sqlite, me).await, expected);

    // The visibility map (an index-only scan needs it) and statistics.
    conn.execute_unprepared("VACUUM ANALYZE life_events")
        .await
        .expect("vacuum");
    let txn = conn.begin().await.expect("begin");
    for set in ["enable_seqscan", "enable_bitmapscan"] {
        txn.execute_unprepared(&format!("SET LOCAL {set} = off"))
            .await
            .expect("set");
    }
    let built = chains::statement(Dialect::Postgres, conn.get_database_backend(), me);
    let plan: Vec<String> = txn
        .query_all(Statement::from_sql_and_values(
            conn.get_database_backend(),
            format!("EXPLAIN {}", built.sql),
            built.values.map(|v| v.0).unwrap_or_default(),
        ))
        .await
        .expect("explain")
        .iter()
        .map(|row| row.try_get::<String>("", "QUERY PLAN").expect("plan line"))
        .collect();
    txn.rollback().await.expect("rollback");
    assert!(
        plan.iter().any(|l| l.contains("Index Only Scan")
            && l.contains("idx_life_events_session_counter_chain")),
        "the events must be read index-only through the covering index: {plan:?}"
    );

    db.teardown().await;
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn tag_swap_leaves_its_tables_all_visible_on_pg() {
    // The tag ingest's wholesale swap (`scryfall::tags::store::replace_tags`) re-`VACUUM`s
    // both of its tables after the commit, so their index-only scans (the `otag:`/`art:`
    // leaves, the tag browse, the stats walks) start heap-free. Observable only on live
    // Postgres, as `pg_class.relallvisible`: without the pass a freshly loaded (or swapped)
    // table reads 0 there until autovacuum happens by. Deterministic in a quiet test database
    // — the pass runs right after its own commit, and since Postgres 14 the visibility
    // horizon for a user table only counts this database's backends (the harness's own
    // pool, idle). Loaded twice so the second pass also has the first set's dead tuples to
    // clear, which is the daily re-import's shape.
    //
    // Under `synchronous_commit = off` a `VACUUM` can't mark a page all-visible until the
    // inserting commit's WAL is flushed, and this small table's whole `VACUUM` finishes inside
    // `wal_writer_delay` — so on such a cluster this also pins the swap's own synchronous
    // commit (`catalog::commit_swap_synchronously`); on a default cluster it is moot.
    use crate::scryfall::tags::{OracleTags, replace_for_test};
    use sea_orm::{DbBackend, Statement};

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    let targets: Vec<String> = (0..3000).map(|i| format!("oracle-{i:05}")).collect();
    let all: Vec<&str> = targets.iter().map(String::as_str).collect();
    let evens: Vec<&str> = all.iter().copied().step_by(2).collect();
    let odds: Vec<&str> = all.iter().copied().skip(1).step_by(2).collect();

    async fn visibility(conn: &DatabaseConnection, table: &str) -> (i32, i32) {
        let row = conn
            .query_one(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT relpages, relallvisible FROM pg_class WHERE relname = $1",
                [table.into()],
            ))
            .await
            .expect("read pg_class")
            .expect("the table exists");
        (
            row.try_get("", "relpages").expect("relpages"),
            row.try_get("", "relallvisible").expect("relallvisible"),
        )
    }

    // Every round's pass must have run (`relpages > 0` only once the table was analysed, which
    // nothing else does within this test's lifetime). The all-visible outcome is asserted over
    // a few rounds rather than each one: on a cluster shared with other tests (the gated suite
    // runs them concurrently) or running `synchronous_commit = off`, a neighbour's commit can
    // hold one round's `VACUUM` back from marking a page — the next swap's pass catches up,
    // which is exactly the accepted production behaviour.
    let mut all_visible_rounds = 0;
    for round in 0..6 {
        let written = replace_for_test::<OracleTags>(
            conn,
            &[("removal", &all), ("ramp", &evens), ("draw", &odds)],
        )
        .await
        .expect("swap the tags");
        assert_eq!(
            written, 6000,
            "round {round}: every tagging is a mapping row"
        );

        let mut round_visible = true;
        for table in ["card_oracle_tags", "oracle_tags"] {
            let (pages, visible) = visibility(conn, table).await;
            assert!(
                pages > 0,
                "round {round}: {table} was analysed (relpages {pages})"
            );
            round_visible &= visible == pages;
        }
        if round_visible {
            all_visible_rounds += 1;
            // Two, so one is a re-import over the previous set's dead tuples.
            if all_visible_rounds == 2 {
                break;
            }
        }
    }
    assert!(
        all_visible_rounds >= 2,
        "a swap's own VACUUM must leave its tables all-visible ({all_visible_rounds} of 6 rounds did)"
    );

    db.teardown().await;
}

/// The whole-mapping tag read (`scryfall::tags::walk_by_tag`) on live Postgres, where its
/// aggregate is `string_agg` rather than SQLite's `group_concat`: every tag arrives once, in
/// slug order, with exactly its stored targets — across more than one page of tags, and
/// through the row-by-row fallback for a target that contains the separator.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn tag_walk_hands_each_tag_its_stored_rows_on_pg() {
    use crate::scryfall::tags::{OracleTags, replace_for_test, walk_by_tag};
    use std::collections::BTreeMap;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();

    // 520 tags (three pages of 250), each with a different number of targets; one target
    // holds the unit separator the walk joins on.
    let slugs: Vec<String> = (0..520).map(|i| format!("tag-{i:03}")).collect();
    let targets: Vec<Vec<String>> = (0..520)
        .map(|i| {
            (0..=(i % 7))
                .map(|j| format!("oracle-{i:03}-{j}"))
                .collect()
        })
        .collect();
    let mut owned: Vec<(String, Vec<String>)> = slugs.into_iter().zip(targets).collect();
    owned[300].1.push("odd\u{1f}target".to_string());
    let borrowed: Vec<(&str, Vec<&str>)> = owned
        .iter()
        .map(|(slug, targets)| (slug.as_str(), targets.iter().map(String::as_str).collect()))
        .collect();
    let input: Vec<(&str, &[&str])> = borrowed
        .iter()
        .map(|(slug, targets)| (*slug, targets.as_slice()))
        .collect();
    replace_for_test::<OracleTags>(conn, &input)
        .await
        .expect("seed the tags");

    let mut order: Vec<String> = Vec::new();
    let mut walked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    walk_by_tag::<OracleTags>(conn, crate::scryfall::GAME, |slug, targets| {
        order.push(slug.to_string());
        let mut targets: Vec<String> = targets.iter().map(|t| (*t).to_string()).collect();
        targets.sort();
        walked.insert(slug.to_string(), targets);
    })
    .await
    .expect("walk");

    let expected: BTreeMap<String, Vec<String>> = owned
        .into_iter()
        .map(|(slug, mut targets)| {
            targets.sort();
            (slug, targets)
        })
        .collect();
    assert_eq!(order.len(), 520, "every tag exactly once");
    assert!(order.windows(2).all(|w| w[0] < w[1]), "in slug order");
    assert_eq!(walked, expected);

    db.teardown().await;
}

// ---------------------------------------------------------------------------
// Binders: the arrange's two-phase move under Postgres's per-row unique check
// ---------------------------------------------------------------------------

/// `binder_cards` (`position → id`) and `binder_reservations` (`position → id`) of a binder.
async fn binder_layout_on_pg(
    conn: &DatabaseConnection,
    binder_id: i32,
) -> (
    std::collections::BTreeMap<i32, i32>,
    std::collections::BTreeMap<i32, i32>,
) {
    use crate::entities::prelude::{BinderCard, BinderReservation};
    use crate::entities::{binder_card, binder_reservation};
    let cards = BinderCard::find()
        .filter(binder_card::Column::BinderId.eq(binder_id))
        .all(conn)
        .await
        .expect("cards")
        .into_iter()
        .map(|r| (r.position, r.id))
        .collect();
    let gaps = BinderReservation::find()
        .filter(binder_reservation::Column::BinderId.eq(binder_id))
        .all(conn)
        .await
        .expect("gaps")
        .into_iter()
        .map(|r| (r.position, r.id))
        .collect();
    (cards, gaps)
}

#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn binder_arrange_moves_rows_in_place_on_pg() {
    use crate::entities::{binder, binder_card, binder_reservation};
    use crate::handlers::binders::{ArrangeBinderRequest, arrange_request_in};
    use sea_orm::TransactionTrait;

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let conn = db.conn();
    let uid = insert_user(conn, "arrange@x.test").await;
    let card_id = insert_card(conn, "arrange-ext-1").await;
    let now = Utc::now();
    let binder_id = binder::ActiveModel {
        user_id: Set(uid),
        game: Set(GAME.to_string()),
        name: Set("A".to_string()),
        description: Set(None),
        color: Set("#64748b".to_string()),
        rows: Set(3),
        cols: Set(3),
        cover_slots: Set(2),
        linked: Set(false),
        is_public: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(conn)
    .await
    .expect("binder")
    .id;
    // 600 cards on 0..600 (more than one `IN (…)` chunk), a gap on 600, a cover card on -1.
    let rows: Vec<binder_card::ActiveModel> = (-1..600)
        .map(|position| binder_card::ActiveModel {
            binder_id: Set(binder_id),
            position: Set(position),
            card_id: Set(card_id),
            foil: Set(false),
            created_at: Set(now),
            ..Default::default()
        })
        .collect();
    for chunk in rows.chunks(300) {
        crate::entities::prelude::BinderCard::insert_many(chunk.to_vec())
            .exec(conn)
            .await
            .expect("cards");
    }
    binder_reservation::ActiveModel {
        binder_id: Set(binder_id),
        position: Set(600),
        card_id: Set(card_id),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(conn)
    .await
    .expect("gap");
    let (before, _) = binder_layout_on_pg(conn, binder_id).await;

    let run = |body: Value| async move {
        let request: ArrangeBinderRequest = serde_json::from_value(body).expect("request");
        let txn = conn.begin().await.expect("txn");
        let out = arrange_request_in(&txn, binder_id, request)
            .await
            .expect("arrange");
        txn.commit().await.expect("commit");
        out
    };

    // A rightward shift by one: every row lands on its neighbour's old slot.
    assert_eq!(
        run(serde_json::json!({ "op": "shift", "from": 0, "to": 1 })).await,
        (601, 0, 0)
    );
    let (cards, gaps) = binder_layout_on_pg(conn, binder_id).await;
    assert_eq!(cards[&-1], before[&-1], "the cover card stays");
    for position in 0..600 {
        assert_eq!(cards[&(position + 1)], before[&position], "slot {position}");
    }
    assert_eq!(gaps.keys().copied().collect::<Vec<_>>(), [601]);

    // A block move back over the run, a removal with close-up, and a compaction.
    assert_eq!(
        run(serde_json::json!({ "op": "move", "positions": [600, 601], "to": 0 })).await,
        (601, 0, 0)
    );
    let (cards, gaps) = binder_layout_on_pg(conn, binder_id).await;
    assert_eq!(cards[&0], before[&599]);
    assert_eq!(gaps.keys().copied().collect::<Vec<_>>(), [1]);
    // The empty pocket 0 travelled with the rest of the span: slot 2 is empty now.
    assert!(!cards.contains_key(&2));
    assert_eq!(cards[&3], before[&0]);
    assert_eq!(
        run(serde_json::json!({ "op": "remove", "positions": [0, 1, 5], "close_up": true })).await,
        (598, 2, 1)
    );
    let (cards, gaps) = binder_layout_on_pg(conn, binder_id).await;
    assert!(gaps.is_empty());
    assert_eq!(cards.len(), 599, "cover + 598 page cards");
    assert!(!cards.contains_key(&0));
    assert_eq!(cards[&1], before[&0]);
    assert_eq!(cards[&2], before[&1]);
    assert_eq!(cards[&3], before[&3]);
    assert_eq!(
        run(serde_json::json!({ "op": "compact" })).await,
        (598, 0, 0)
    );
    let (cards, _) = binder_layout_on_pg(conn, binder_id).await;
    assert_eq!(cards[&0], before[&0]);
    assert_eq!(cards[&597], before[&598]);
    assert_eq!(cards[&-1], before[&-1], "the cover card never moves");
    assert_eq!(
        run(serde_json::json!({ "op": "compact" })).await,
        (0, 0, 0),
        "already packed"
    );

    db.teardown().await;
}

/// Deleting an account on live Postgres (`handlers::account::sweep`). (1) A request already
/// in flight that inserts a row the sweep can't see yet doesn't outlive it: the deletion waits
/// for it before it reads anything. (2) Racing writers that take the account lock either commit
/// first and are swept or answer 401 — never a row for a user who is gone, the play tables
/// (which have no foreign key to `users`) included; a card on its way to one of the account's
/// displays lands before the display goes, or finds none. The two lock orders a writer can meet the sweep in are
/// [`account_deletion_never_deadlocks_a_writer_on_pg`].
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn account_deletion_leaves_nothing_behind_on_pg() {
    use crate::auth::api_key::{ApiKeyScope, issue_for_session};
    use crate::card_displays::states::{Intent, set_card};
    use crate::devices::DeviceKind;
    use crate::entities::prelude::{ApiKey, CardDisplayState, Deck, PlayRoom, User};
    use crate::entities::{api_key, deck, paired_device, play_room};
    use crate::error::AppError;
    use crate::handlers::account::sweep::delete_account;
    use sea_orm::TransactionTrait;

    fn a_deck(uid: i32) -> deck::ActiveModel {
        deck::ActiveModel {
            user_id: Set(uid),
            game: Set("mtg".to_string()),
            name: Set("Late".to_string()),
            created_at: Set(Utc::now()),
            updated_at: Set(Utc::now()),
            ..Default::default()
        }
    }

    async fn open_room(db: &DatabaseConnection, uid: i32, code: String) -> Result<(), AppError> {
        let txn = db.begin().await?;
        refresh::require_live_account(&txn, uid).await?;
        play_room::ActiveModel {
            code: Set(code),
            game: Set("mtg".to_string()),
            host_user_id: Set(uid),
            label: Set(String::new()),
            format: Set("commander".to_string()),
            starting_life: Set(40),
            max_players: Set(4),
            status: Set("lobby".to_string()),
            created_at: Set(Utc::now()),
            updated_at: Set(Utc::now()),
            ..Default::default()
        }
        .insert(&txn)
        .await?;
        txn.commit().await?;
        Ok(())
    }

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let wide = db.wide_pool(6).await;

    // (1) The deck is inserted but not committed while the sweep runs.
    let uid = insert_user(db.conn(), "in-flight@x.test").await;
    a_deck(uid).insert(db.conn()).await.expect("deck");
    let writer = wide.begin().await.expect("begin");
    a_deck(uid).insert(&writer).await.expect("late deck");
    let deletion = {
        let wide = wide.clone();
        tokio::spawn(async move { delete_account(&wide, uid, 0).await.map(drop) })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    writer.commit().await.expect("commit");
    deletion.await.expect("task").expect("delete");
    let decks = Deck::find().count(db.conn()).await.expect("count");
    assert_eq!(decks, 0, "a deck outlived its account");

    // (2) Free-running races.
    for round in 0..20 {
        let uid = insert_user(db.conn(), &format!("race-{round}@x.test")).await;
        let display = paired_device::ActiveModel {
            user_id: Set(uid),
            name: Set("Desk".to_string()),
            created_at: Set(Utc::now()),
            kind: Set(DeviceKind::CardDisplay.slug().to_string()),
            ..Default::default()
        }
        .insert(db.conn())
        .await
        .expect("display")
        .id;
        let card = Intent {
            game: "mtg".to_string(),
            card_id: "a-card".to_string(),
            face: 0,
            sent_at: Utc::now(),
        };
        let (deleted, session, key, room, sent) = tokio::join!(
            delete_account(&wide, uid, 0),
            refresh::issue_refresh_token(&wide, uid, 0, 30),
            issue_for_session(&wide, uid, 0, 10, "k", ApiKeyScope::Read, None),
            open_room(&wide, uid, format!("R{round:05}")),
            set_card(&wide, display, uid, Some(&card)),
        );
        deleted.expect("delete");
        sent.expect("a send in flight never fails: it lands first or finds no display");
        for outcome in [session.map(drop), key.map(drop), room] {
            assert!(
                matches!(outcome, Ok(()) | Err(AppError::Unauthorized(_))),
                "round {round}: {outcome:?}"
            );
        }
        let users = User::find_by_id(uid).count(db.conn()).await.expect("users");
        let sessions = RefreshToken::find()
            .filter(refresh_token::Column::UserId.eq(uid))
            .count(db.conn())
            .await
            .expect("sessions");
        let keys = ApiKey::find()
            .filter(api_key::Column::UserId.eq(uid))
            .count(db.conn())
            .await
            .expect("keys");
        let rooms = PlayRoom::find()
            .filter(play_room::Column::HostUserId.eq(uid))
            .count(db.conn())
            .await
            .expect("rooms");
        let states = CardDisplayState::find()
            .count(db.conn())
            .await
            .expect("states");
        assert_eq!(
            (users, sessions, keys, rooms, states),
            (0, 0, 0, 0, 0),
            "round {round}"
        );
    }

    wide.close().await.expect("close");
    db.teardown().await;
}

/// A deletion against a multi-row collection write (an import, a placement) in flight, in both
/// orders it can meet one: the writer always commits — Postgres never picks it (or the
/// deletion) as a deadlock victim — and nothing it wrote outlives the account.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn account_deletion_never_deadlocks_a_writer_on_pg() {
    use crate::entities::prelude::User;
    use crate::handlers::account::sweep::delete_account;
    use crate::test_support::insert_holding;
    use sea_orm::{TransactionTrait, sea_query::Expr};
    use std::time::Duration;

    async fn add<C: ConnectionTrait>(db: &C, uid: i32, card: i32) {
        collection_item::ActiveModel {
            user_id: Set(uid),
            game: Set("mtg".to_string()),
            card_id: Set(card),
            quantity: Set(1),
            foil_quantity: Set(0),
            created_at: Set(Utc::now()),
            updated_at: Set(Utc::now()),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("add a card");
    }
    async fn change<C: ConnectionTrait>(db: &C, uid: i32, card: i32) {
        let changed = CollectionItem::update_many()
            .col_expr(collection_item::Column::Quantity, Expr::value(9))
            .filter(collection_item::Column::UserId.eq(uid))
            .filter(collection_item::Column::CardId.eq(card))
            .exec(db)
            .await
            .expect("change a card");
        assert_eq!(changed.rows_affected, 1);
    }

    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let wide = db.wide_pool(6).await;
    let new = insert_card(db.conn(), "new").await;
    let owned = insert_card(db.conn(), "owned").await;

    for insert_first in [true, false] {
        let uid = insert_user(db.conn(), &format!("{insert_first}@x.test")).await;
        insert_holding(db.conn(), uid, owned, 1, 0).await;
        let writer = wide.begin().await.expect("begin");
        // Inserting takes the account row (its foreign key); changing takes only the holding.
        if insert_first {
            add(&writer, uid, new).await;
        } else {
            change(&writer, uid, owned).await;
        }
        let deletion = {
            let wide = wide.clone();
            tokio::spawn(async move { delete_account(&wide, uid, 0).await.map(drop) })
        };
        // Longer than one bounded lock wait, so the second order backs off at least once.
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(!deletion.is_finished(), "the deletion didn't wait");
        if insert_first {
            change(&writer, uid, owned).await;
        } else {
            add(&writer, uid, new).await;
        }
        writer.commit().await.expect("commit");
        deletion.await.expect("task").expect("delete");

        let users = User::find_by_id(uid).count(db.conn()).await.expect("users");
        let held = CollectionItem::find().count(db.conn()).await.expect("held");
        assert_eq!((users, held), (0, 0), "insert first: {insert_first}");
    }

    wide.close().await.expect("close");
    db.teardown().await;
}

/// The collection analytics reads answer the same whether their anchor queries run whole or
/// split by item id over several connections, on live Postgres.
#[tokio::test]
#[ignore = "requires a live Postgres; set TCGLENSE_TEST_POSTGRES_URL, run with --ignored"]
async fn split_anchor_seeks_match_the_single_queries_on_pg() {
    let Some(base) = test_pg_url() else {
        return;
    };
    let db = PgTestDb::create(&base).await;
    let wide = db.wide_pool(8).await;
    crate::handlers::collection::anchor_seeks::tests::assert_split_matches_single(&wide).await;
    wide.close().await.expect("close wide pool");
    db.teardown().await;
}
