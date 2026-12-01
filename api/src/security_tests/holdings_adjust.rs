//! The additive holdings write — `POST /api/{collection,wishlist}/{game}/cards/{id}/adjust` —
//! driven through the real router on both surfaces: the auth gate (anonymous 401, read-only
//! key 403), validation (422s), per-user isolation, the shared-core semantics end to end
//! (saturate at zero, both-zero deletes, the `PUT` sees the same row), the analytics-cache
//! bump each surface's breakdown depends on, and atomicity under concurrent `+1`s.

use super::harness::*;

use crate::analytics_cache::HoldingsSurface;
use crate::error::AppError;
use crate::handlers::shared::{HoldingDelta, adjust_card_holding};

const SURFACES: [&str; 2] = ["collection", "wishlist"];

/// Grab `n` real card external ids from the seeded catalog.
async fn sample_card_ids(app: &Router, n: usize) -> Vec<String> {
    let (status, _, body) = send(app, get("/api/games/mtg/cards?page_size=25")).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "listing seeded cards failed: {body:?}"
    );
    let data = body["data"].as_array().expect("cards data array");
    assert!(data.len() >= n, "need >= {n} seeded cards");
    data.iter()
        .take(n)
        .map(|c| c["id"].as_str().expect("card id").to_string())
        .collect()
}

fn entry_path(surface: &str, id: &str) -> String {
    format!("/api/{surface}/mtg/cards/{id}")
}

fn adjust_path(surface: &str, id: &str) -> String {
    format!("/api/{surface}/mtg/cards/{id}/adjust")
}

async fn adjust(
    app: &Router,
    token: &str,
    surface: &str,
    id: &str,
    body: Value,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", &adjust_path(surface, id), token, body),
    )
    .await;
    (status, body)
}

async fn counts(app: &Router, token: &str, surface: &str, id: &str) -> Value {
    let (status, _, body) = send(app, get_with_bearer(&entry_path(surface, id), token)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

#[tokio::test]
async fn adjust_requires_a_writable_credential() {
    let app = test_app_with_catalog().await;
    let id = sample_card_ids(&app, 1).await.remove(0);
    let (access, _) = register(&app, "adjust-auth@example.com", "password123").await;

    // A read-only API key may read but not adjust: 403 (valid credential, wrong scope).
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &access,
            json!({ "name": "ro", "scope": "read" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let read_key = body["key"].as_str().expect("plaintext key").to_string();

    for surface in SURFACES {
        // Anonymous -> 401, and never shared-cached.
        let (status, headers, _) = send(
            &app,
            json_post(&adjust_path(surface, &id), json!({ "quantity_delta": 1 })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{surface}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{surface}");

        let (status, body) = adjust(
            &app,
            &read_key,
            surface,
            &id,
            json!({ "quantity_delta": 1 }),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{surface}: {body:?}");
        assert_eq!(counts(&app, &access, surface, &id).await["quantity"], 0);
    }

    // A read_write key passes the gate.
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &access,
            json!({ "name": "rw", "scope": "read_write" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let write_key = body["key"].as_str().expect("plaintext key").to_string();
    for surface in SURFACES {
        let (status, body) = adjust(
            &app,
            &write_key,
            surface,
            &id,
            json!({ "quantity_delta": 1 }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{surface}: {body:?}");
        assert_eq!(body, json!({ "quantity": 1, "foil_quantity": 0 }));
    }
}

#[tokio::test]
async fn adjust_round_trips_with_the_put_on_both_surfaces() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "adjust-trip@example.com", "password123").await;
    let id = sample_card_ids(&app, 1).await.remove(0);

    for surface in SURFACES {
        // Add from nothing.
        let (status, body) =
            adjust(&app, &token, surface, &id, json!({ "quantity_delta": 2 })).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(body, json!({ "quantity": 2, "foil_quantity": 0 }));

        // A regular -> foil correction in one call.
        let (status, body) = adjust(
            &app,
            &token,
            surface,
            &id,
            json!({ "quantity_delta": -1, "foil_quantity_delta": 1 }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(body, json!({ "quantity": 1, "foil_quantity": 1 }));
        assert_eq!(counts(&app, &token, surface, &id).await, body);

        // The PUT and the adjust address the same row.
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "PUT",
                &entry_path(surface, &id),
                &token,
                json!({ "quantity": 5, "foil_quantity": 0 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (_, body) = adjust(&app, &token, surface, &id, json!({ "quantity_delta": 1 })).await;
        assert_eq!(body, json!({ "quantity": 6, "foil_quantity": 0 }));

        // Removing more than is held saturates at zero, and both-zero deletes the row.
        let (status, body) = adjust(
            &app,
            &token,
            surface,
            &id,
            json!({ "quantity_delta": -100 }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(body, json!({ "quantity": 0, "foil_quantity": 0 }));
        let (_, _, list) = send(
            &app,
            get_with_bearer(&format!("/api/{surface}/mtg"), &token),
        )
        .await;
        assert_eq!(list["total"], 0, "{surface}: the row is gone: {list:?}");

        // A removal on an unheld card is a successful no-op.
        let (status, body) = adjust(
            &app,
            &token,
            surface,
            &id,
            json!({ "foil_quantity_delta": -1 }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(body, json!({ "quantity": 0, "foil_quantity": 0 }));
    }
}

#[tokio::test]
async fn adjust_validates_its_body_and_resolves_the_card_like_the_put() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "adjust-422@example.com", "password123").await;
    let id = sample_card_ids(&app, 1).await.remove(0);

    for surface in SURFACES {
        for body in [
            json!({}),
            json!({ "quantity_delta": 0, "foil_quantity_delta": 0 }),
            json!({ "quantity_delta": 1_000_001 }),
            json!({ "foil_quantity_delta": -1_000_001 }),
            json!({ "quantity_delta": "one" }),
        ] {
            let (status, resp) = adjust(&app, &token, surface, &id, body.clone()).await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{surface} {body}: {resp:?}"
            );
        }

        // A result over the per-finish maximum is refused with nothing written.
        let (status, _) = adjust(
            &app,
            &token,
            surface,
            &id,
            json!({ "quantity_delta": 1_000_000 }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, resp) = adjust(
            &app,
            &token,
            surface,
            &id,
            json!({ "quantity_delta": 1, "foil_quantity_delta": 1 }),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{resp:?}");
        assert_eq!(
            counts(&app, &token, surface, &id).await,
            json!({ "quantity": 1_000_000, "foil_quantity": 0 })
        );

        // Unknown card / game -> 404, exactly as the PUT answers.
        let (status, _) = adjust(
            &app,
            &token,
            surface,
            "no-such-card",
            json!({ "quantity_delta": 1 }),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "POST",
                &format!("/api/{surface}/nope/cards/{id}/adjust"),
                &token,
                json!({ "quantity_delta": 1 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    // The in-process core answers the same: an unknown card is the PUT's 404.
    let err = adjust_card_holding(
        &app.state,
        HoldingsSurface::Wishlist,
        1,
        "mtg",
        "no-such-card",
        HoldingDelta {
            quantity: 1,
            foil_quantity: 0,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::NotFound(_)), "{err:?}");
}

#[tokio::test]
async fn adjust_never_touches_another_users_holdings() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "adjust-alice@example.com", "password123").await;
    let (bob, _) = register(&app, "adjust-bob@example.com", "password123").await;
    let id = sample_card_ids(&app, 1).await.remove(0);

    for surface in SURFACES {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "PUT",
                &entry_path(surface, &id),
                &bob,
                json!({ "quantity": 3, "foil_quantity": 1 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (_, body) = adjust(&app, &alice, surface, &id, json!({ "quantity_delta": 1 })).await;
        assert_eq!(body, json!({ "quantity": 1, "foil_quantity": 0 }));
        let (_, body) = adjust(
            &app,
            &alice,
            surface,
            &id,
            json!({ "quantity_delta": -5, "foil_quantity_delta": -5 }),
        )
        .await;
        assert_eq!(body, json!({ "quantity": 0, "foil_quantity": 0 }));

        assert_eq!(
            counts(&app, &bob, surface, &id).await,
            json!({ "quantity": 3, "foil_quantity": 1 }),
            "{surface}: bob's row is untouched"
        );
    }
}

/// Each surface's breakdown is analytics-cached under that surface's holdings version, so
/// the adjust must bump it exactly as the `PUT` does — or the cached body outlives the edit.
#[tokio::test]
async fn adjust_invalidates_the_surfaces_cached_breakdown() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "adjust-cache@example.com", "password123").await;
    let id = sample_card_ids(&app, 1).await.remove(0);

    for surface in SURFACES {
        let breakdown = format!("/api/{surface}/mtg/breakdown");
        let (status, _, empty) = send(&app, get_with_bearer(&breakdown, &token)).await;
        assert_eq!(status, StatusCode::OK, "{empty:?}");
        assert_eq!(empty["summary"]["total_cards"], 0);

        adjust(&app, &token, surface, &id, json!({ "quantity_delta": 2 })).await;
        let (_, _, after) = send(&app, get_with_bearer(&breakdown, &token)).await;
        assert_eq!(after["summary"]["total_cards"], 2, "{surface}: {after:?}");

        // A removal that deletes the row bumps too.
        adjust(&app, &token, surface, &id, json!({ "quantity_delta": -2 })).await;
        let (_, _, removed) = send(&app, get_with_bearer(&breakdown, &token)).await;
        assert_eq!(
            removed["summary"]["total_cards"], 0,
            "{surface}: {removed:?}"
        );
    }
}

/// A verified, password-holding account planted directly, then signed in through the
/// real `POST /api/auth/login` — for the multi-threaded test below, which can't use
/// `register`: registration mails its completion link from a `tokio::spawn`ed task, and
/// on a multi-thread runtime that task runs on another worker, so `register`'s read of
/// the capture mailbox (after a few `yield_now`s, enough on the default current-thread
/// test runtime) races it and loses whenever that worker isn't scheduled in time — "no
/// email delivered to …" under a loaded full suite. Login sends no mail.
async fn verified_account_token(app: &TestApp, email: &str) -> String {
    use crate::auth::password::hash_password;
    use crate::entities::user;
    use sea_orm::{ActiveModelTrait, Set};

    let now = chrono::Utc::now();
    user::ActiveModel {
        email: Set(email.to_string()),
        password_hash: Set(Some(hash_password("password123").expect("hash"))),
        email_verified_at: Set(Some(now)),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&app.state.db)
    .await
    .expect("insert verified account");
    login(app, email, "password123").await.0
}

/// A fresh **file-backed** SQLite database (WAL, the app's own pragmas) behind a pool of
/// several connections, migrated. The shared in-memory fixture pins its pool to one
/// connection, and an open transaction holds that connection — so there every transaction
/// runs alone and an in-transaction read-modify-write can never interleave. Here they can.
async fn concurrent_sqlite_db(tag: &str) -> (sea_orm::DatabaseConnection, std::path::PathBuf) {
    use sea_orm_migration::MigratorTrait;
    let path = std::env::temp_dir().join(format!(
        "tcglense-adjust-{tag}-{}-{}.db",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ));
    let url = format!("sqlite://{}?mode=rwc", path.display());
    // Migrate over one connection (as the app's SQLite pool is), then reopen it wide.
    let mut opts = crate::db::connect_options(url.clone());
    opts.max_connections(1).min_connections(1);
    let migrating = sea_orm::Database::connect(opts)
        .await
        .expect("connect file-backed sqlite");
    crate::migrator::Migrator::up(&migrating, None)
        .await
        .expect("migrate");
    migrating.close().await.expect("close");
    let mut opts = crate::db::connect_options(url);
    opts.max_connections(8).min_connections(0);
    let db = sea_orm::Database::connect(opts)
        .await
        .expect("connect file-backed sqlite");
    (db, path)
}

fn remove_sqlite_files(path: &std::path::Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

/// The control for [`concurrent_adjusts_are_atomic`]: on the same kind of pool, the
/// forbidden shape — read the count in a transaction, add in Rust, write it back — does go
/// wrong when transactions overlap (forced here with a barrier between the read and the
/// write): SQLite refuses the stale writers (`SQLITE_BUSY_SNAPSHOT`) or an update is lost.
/// So a regression of `apply_delta` to that shape can't pass the test below unnoticed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_concurrency_fixture_catches_a_read_modify_write() {
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, TransactionTrait};
    use std::sync::Arc;

    use crate::entities::{collection_item, prelude::CollectionItem};

    const N: usize = 4;
    let (db, path) = concurrent_sqlite_db("control").await;
    let user_id = crate::test_support::insert_user(&db, "control@example.com").await;
    let card_id = crate::test_support::insert_card(&db, "control-card").await;
    crate::test_support::insert_holding(&db, user_id, card_id, 0, 1).await;

    let barrier = Arc::new(tokio::sync::Barrier::new(N));
    let tasks: Vec<_> = (0..N)
        .map(|_| {
            let db = db.clone();
            let barrier = barrier.clone();
            tokio::spawn(async move {
                let txn = db.begin().await?;
                let row = CollectionItem::find()
                    .filter(collection_item::Column::UserId.eq(user_id))
                    .filter(collection_item::Column::CardId.eq(card_id))
                    .one(&txn)
                    .await?
                    .expect("row");
                barrier.wait().await;
                CollectionItem::update_many()
                    .col_expr(
                        collection_item::Column::Quantity,
                        sea_orm::sea_query::Expr::value(row.quantity + 1),
                    )
                    .filter(collection_item::Column::Id.eq(row.id))
                    .exec(&txn)
                    .await?;
                txn.commit().await?;
                Ok::<(), sea_orm::DbErr>(())
            })
        })
        .collect();
    let mut succeeded = 0;
    for task in tasks {
        if task.await.expect("task").is_ok() {
            succeeded += 1;
        }
    }
    let (quantity, _) = crate::test_support::owned_counts(&db, user_id, card_id)
        .await
        .expect("held");
    assert!(
        succeeded < N || quantity < N as i32,
        "{succeeded} overlapping read-modify-writes all committed and summed to {quantity}: \
         the fixture no longer runs transactions concurrently"
    );
    db.close().await.expect("close");
    remove_sqlite_files(&path);
}

/// The point of the endpoint: concurrent `+1`s through the real router never lose an
/// update — neither the client-side read-modify-write over the `PUT` would, nor a
/// read-then-write inside the server's transaction. The app runs over
/// [`concurrent_sqlite_db`] (several connections), so the requests' transactions really
/// overlap; the control test above shows that this pool catches the in-transaction shape.
/// The same property on Postgres is `integration_pg::holdings_adjust_is_atomic_on_pg`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_adjusts_are_atomic() {
    const N: i64 = 32;
    let (db, path) = concurrent_sqlite_db("race").await;
    let card_id = "adjust-race-card";
    crate::test_support::insert_card(&db, card_id).await;
    let app = test_app_over(test_state_over(db.clone()));
    let token = verified_account_token(&app, "adjust-race@example.com").await;
    let id = card_id.to_string();

    for surface in SURFACES {
        let tasks: Vec<_> = (0..N)
            .map(|i| {
                let router = app.router.clone();
                let token = token.clone();
                let uri = adjust_path(surface, &id);
                // Half add regular copies, half foil, so both upsert columns race.
                let body = if i % 2 == 0 {
                    json!({ "quantity_delta": 1 })
                } else {
                    json!({ "foil_quantity_delta": 1 })
                };
                tokio::spawn(async move {
                    let (status, _, body) =
                        send(&router, json_with_bearer("POST", &uri, &token, body)).await;
                    assert_eq!(status, StatusCode::OK, "{body:?}");
                })
            })
            .collect();
        for task in tasks {
            task.await.expect("adjust task");
        }

        assert_eq!(
            counts(&app, &token, surface, &id).await,
            json!({ "quantity": N / 2, "foil_quantity": N / 2 }),
            "{surface}"
        );
    }
    db.close().await.expect("close");
    remove_sqlite_files(&path);
}
