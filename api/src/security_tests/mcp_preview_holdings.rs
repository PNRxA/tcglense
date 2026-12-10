//! `preview: true` on the collection-side MCP write tools (issue #774) — `add_cards`,
//! `remove_cards`, `change_card_printings`, `add_products`, `remove_products`,
//! `add_deck_to_collection` and `import_collection` — driven through the real router over the
//! seeded dummy catalog.
//!
//! Each pins the same contract: a preview answers exactly what the real call then answers
//! (modulo the `preview: true` marker, which a real call never carries); it leaves every
//! holdings table untouched — rows **and** `updated_at` — bumps no analytics version and
//! queues no import job; items in one preview see each other (two removals of one card) and a
//! failed item does not poison the rest; a read-only credential is refused exactly as for the
//! real call; and the Import-class tools charge their class for a preview too.

use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder,
};

use super::harness::*;
use super::mcp::{
    BLUE_DRAKE, WHITE_SENTINEL, call, mcp_app, structured, tool_error, user_with_key,
};
use super::mcp_decks::COMMANDER_SLUG;
use crate::analytics_cache::HoldingsSurface;
use crate::collection_import::jobs::JobStatus;
use crate::entities::prelude::{
    CollectionItem, CollectionProductItem, User, WishlistItem, WishlistProductItem,
};
use crate::entities::{
    card, collection_item, collection_product_item, user, wishlist_item, wishlist_product_item,
};

/// Two printings of one card in the dummy catalog (see `mcp_card_printings`).
const RELIC_DMB: &str = "dummy-dmb-0080";
const RELIC_DMU: &str = "dummy-dmu-0013";
/// Seeded sealed products.
const COLLECTOR_BOX: &str = "900001";
const PLAY_PACK: &str = "900002";
/// A pasted card list: a foil Sentinel, three Drakes and a line the catalog does not hold.
const LIST: &str = "2 Card One (dmb) 1 *F*\n3x Card Two (DMB) 2\n1 Ghost (zzz) 999\n";

async fn user_id(app: &TestApp, email: &str) -> i32 {
    User::find()
        .filter(user::Column::Email.eq(email))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("registered")
        .id
}

/// A `read_write` user: `(user id, session, key)`.
async fn writer(app: &TestApp, email: &str) -> (i32, String, String) {
    let (session, key) = user_with_key(app, email, "read_write").await;
    (user_id(app, email).await, session, key)
}

/// Every holdings row the user has, on all four tables, `updated_at` included.
async fn snapshot(app: &TestApp, user: i32) -> Vec<String> {
    let db = &app.state.db;
    let mut rows = Vec::new();
    for row in CollectionItem::find()
        .filter(collection_item::Column::UserId.eq(user))
        .order_by_asc(collection_item::Column::Id)
        .all(db)
        .await
        .unwrap()
    {
        rows.push(format!("collection {row:?}"));
    }
    for row in WishlistItem::find()
        .filter(wishlist_item::Column::UserId.eq(user))
        .order_by_asc(wishlist_item::Column::Id)
        .all(db)
        .await
        .unwrap()
    {
        rows.push(format!("wishlist {row:?}"));
    }
    for row in CollectionProductItem::find()
        .filter(collection_product_item::Column::UserId.eq(user))
        .order_by_asc(collection_product_item::Column::Id)
        .all(db)
        .await
        .unwrap()
    {
        rows.push(format!("collection product {row:?}"));
    }
    for row in WishlistProductItem::find()
        .filter(wishlist_product_item::Column::UserId.eq(user))
        .order_by_asc(wishlist_product_item::Column::Id)
        .all(db)
        .await
        .unwrap()
    {
        rows.push(format!("wishlist product {row:?}"));
    }
    rows
}

/// Both surfaces' analytics body keys: each changes exactly when its holdings version is
/// bumped (the in-memory cache never degrades). The key's last segment is today's UTC date,
/// stripped so a run crossing midnight doesn't read as a bump.
async fn versions(app: &TestApp, user: i32) -> (String, String) {
    let mut keys = Vec::new();
    for surface in [HoldingsSurface::Collection, HoldingsSurface::Wishlist] {
        let key = app
            .state
            .analytics_cache
            .surface_body_key(surface, user, "mtg", "value-history", "")
            .await
            .expect("in-memory analytics cache");
        let (versioned, _day) = key.rsplit_once(':').expect("a dated body key");
        keys.push(versioned.to_owned());
    }
    (keys[0].clone(), keys[1].clone())
}

/// What the user has, and what the analytics caches key on.
async fn state_of(app: &TestApp, user: i32) -> (Vec<String>, (String, String)) {
    (snapshot(app, user).await, versions(app, user).await)
}

/// A successful call's structured result.
async fn ok(app: &TestApp, key: &str, tool: &str, arguments: Value) -> Value {
    structured(&call(app, key, tool, arguments).await)
}

/// `arguments` with `preview: true`.
fn previewed(arguments: &Value) -> Value {
    let mut arguments = arguments.clone();
    arguments["preview"] = json!(true);
    arguments
}

/// Preview `arguments` and assert nothing changed, then make the real call and assert it
/// answers what the preview did (less its marker — and, for an import, its `note`, which
/// says nothing was imported). Returns the real answer.
async fn preview_then_apply(
    app: &TestApp,
    user: i32,
    key: &str,
    tool: &str,
    arguments: Value,
) -> Value {
    let before = state_of(app, user).await;
    let mut preview = ok(app, key, tool, previewed(&arguments)).await;
    assert_eq!(preview["preview"], json!(true), "{tool}: {preview:?}");
    assert_eq!(state_of(app, user).await, before, "{tool}: a preview wrote");

    let real = ok(app, key, tool, arguments).await;
    assert!(real.get("preview").is_none(), "{tool}: {real:?}");
    let marks = preview.as_object_mut().unwrap();
    marks.remove("preview");
    let mut compared = real.clone();
    if tool == "import_collection" {
        // The one value a preview words differently: its next step is the confirmation.
        let note = marks.remove("note").unwrap();
        assert!(
            note.as_str().unwrap().contains("nothing was imported"),
            "{note:?}"
        );
        compared.as_object_mut().unwrap().remove("note");
    }
    assert_eq!(
        preview, compared,
        "{tool}: the preview differs from the real call"
    );
    real
}

/// The resulting `(quantity, foil_quantity)` of each item of an adjust answer (`null` on an
/// item error).
fn counts(out: &Value) -> Vec<(Value, Value)> {
    out["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (item["quantity"].clone(), item["foil_quantity"].clone()))
        .collect()
}

#[tokio::test]
async fn card_adjust_previews_answer_the_real_call_and_write_nothing() {
    let app = mcp_app().await;
    let (user, _, key) = writer(&app, "preview-cards@example.com").await;
    ok(
        &app,
        &key,
        "add_cards",
        json!({ "items": [{ "card_id": WHITE_SENTINEL, "quantity": 4 }] }),
    )
    .await;

    // Two removals of one card see each other (4 → 1 → 0, the row deleted), an unknown id
    // is its own item's error, and the item after it still applies.
    let removed = preview_then_apply(
        &app,
        user,
        &key,
        "remove_cards",
        json!({ "items": [
            { "card_id": WHITE_SENTINEL, "quantity": 3 },
            { "card_id": WHITE_SENTINEL, "quantity": 3 },
            { "card_id": "dummy-nope-9999" },
            { "card_id": BLUE_DRAKE }
        ] }),
    )
    .await;
    assert_eq!(
        counts(&removed),
        vec![
            (json!(1), json!(0)),
            (json!(0), json!(0)),
            (Value::Null, Value::Null),
            (json!(0), json!(0)),
        ]
    );
    assert!(
        removed["items"][2]["error"]
            .as_str()
            .unwrap()
            .contains("unknown card_id")
    );

    // Additions accumulate within the call, on either finish, on the wish list too.
    let before_wishlist_add = versions(&app, user).await;
    let added = preview_then_apply(
        &app,
        user,
        &key,
        "add_cards",
        json!({ "list": "wishlist", "items": [
            { "card_id": BLUE_DRAKE },
            { "card_id": BLUE_DRAKE, "quantity": 2, "foil": true },
            { "card_id": BLUE_DRAKE, "quantity": 5 }
        ] }),
    )
    .await;
    assert_eq!(added["list"], "wishlist");
    // The real wish-list card write bumps that surface's version — so the helper's "a preview
    // bumps nothing" check is one that can fail.
    assert_ne!(
        versions(&app, user).await.1,
        before_wishlist_add.1,
        "a real wish-list card write bumps its analytics version"
    );
    assert_eq!(
        counts(&added),
        vec![
            (json!(1), json!(0)),
            (json!(1), json!(2)),
            (json!(6), json!(2)),
        ]
    );
    // An add then a removal within one call: the removal sees the add.
    let before_collection_add = versions(&app, user).await;
    let again = preview_then_apply(
        &app,
        user,
        &key,
        "add_cards",
        json!({ "items": [{ "card_id": WHITE_SENTINEL, "quantity": 2 }] }),
    )
    .await;
    assert_eq!(counts(&again), vec![(json!(2), json!(0))]);
    assert_ne!(
        versions(&app, user).await.0,
        before_collection_add.0,
        "a real collection card write bumps its analytics version"
    );
    let gone = preview_then_apply(
        &app,
        user,
        &key,
        "remove_cards",
        json!({ "items": [{ "card_id": WHITE_SENTINEL, "quantity": 5 }] }),
    )
    .await;
    assert_eq!(counts(&gone), vec![(json!(0), json!(0))]);
}

#[tokio::test]
async fn a_printing_change_preview_chains_moves_and_isolates_a_refused_one() {
    let app = mcp_app().await;
    let (user, _, key) = writer(&app, "preview-printings@example.com").await;
    ok(
        &app,
        &key,
        "add_cards",
        json!({ "items": [
            { "card_id": RELIC_DMB, "quantity": 3 },
            { "card_id": RELIC_DMB, "foil": true }
        ] }),
    )
    .await;

    // A→B for two, a refused move (more than held, after the first), B→A for one (it sees
    // the first move's copies), and a different card refused — then a foil move.
    let moved = preview_then_apply(
        &app,
        user,
        &key,
        "change_card_printings",
        json!({ "items": [
            { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "quantity": 2 },
            { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "quantity": 5 },
            { "card_id": RELIC_DMU, "new_card_id": RELIC_DMB, "quantity": 1 },
            { "card_id": WHITE_SENTINEL, "new_card_id": RELIC_DMU },
            { "card_id": RELIC_DMB, "new_card_id": RELIC_DMU, "foil": true }
        ] }),
    )
    .await;
    let items = moved["items"].as_array().unwrap();
    assert_eq!(items[0]["moved"], 2);
    assert_eq!(items[0]["from_counts"]["quantity"], 1);
    assert_eq!(items[0]["to_counts"]["quantity"], 2);
    assert!(
        items[1]["error"]
            .as_str()
            .unwrap()
            .contains("only 1 regular"),
        "{moved:?}"
    );
    assert_eq!(items[2]["moved"], 1);
    assert_eq!(items[2]["from_counts"]["quantity"], 1);
    assert_eq!(items[2]["to_counts"]["quantity"], 2);
    assert!(items[3]["error"].is_string(), "{moved:?}");
    assert_eq!(items[4]["moved"], 1);
    assert_eq!(items[4]["to_counts"]["foil_quantity"], 1);
}

#[tokio::test]
async fn product_adjust_previews_answer_the_real_call_and_write_nothing() {
    let app = mcp_app().await;
    let (user, _, key) = writer(&app, "preview-products@example.com").await;
    ok(
        &app,
        &key,
        "add_products",
        json!({ "items": [{ "product_id": COLLECTOR_BOX, "quantity": 4 }] }),
    )
    .await;

    let removed = preview_then_apply(
        &app,
        user,
        &key,
        "remove_products",
        json!({ "items": [
            { "product_id": COLLECTOR_BOX, "quantity": 3 },
            { "product_id": "999999999" },
            { "product_id": COLLECTOR_BOX, "quantity": 3 }
        ] }),
    )
    .await;
    assert_eq!(
        counts(&removed),
        vec![
            (json!(1), json!(0)),
            (Value::Null, Value::Null),
            (json!(0), json!(0)),
        ]
    );

    let added = preview_then_apply(
        &app,
        user,
        &key,
        "add_products",
        json!({ "list": "wishlist", "items": [
            { "product_id": PLAY_PACK, "quantity": 2 },
            { "product_id": PLAY_PACK, "foil": true }
        ] }),
    )
    .await;
    assert_eq!(
        counts(&added),
        vec![(json!(2), json!(0)), (json!(2), json!(1))]
    );
}

#[tokio::test]
async fn an_add_to_collection_preview_answers_the_real_call_and_writes_nothing() {
    let app = mcp_app().await;
    let (user, _, key) = writer(&app, "preview-d2c@example.com").await;
    ok(
        &app,
        &key,
        "add_cards",
        json!({ "items": [{ "card_id": WHITE_SENTINEL }] }),
    )
    .await;

    let real = preview_then_apply(
        &app,
        user,
        &key,
        "add_deck_to_collection",
        json!({ "precon": COMMANDER_SLUG }),
    )
    .await;
    assert!(
        real["added_to_collection"]["distinct_cards"]
            .as_u64()
            .unwrap()
            > 0,
        "{real:?}"
    );

    // The user's own deck (a copy of the precon) previews the same way.
    let created = ok(
        &app,
        &key,
        "create_deck",
        json!({ "from_precon": COMMANDER_SLUG }),
    )
    .await;
    let deck_id = created["deck"]["deck_id"].clone();
    preview_then_apply(
        &app,
        user,
        &key,
        "add_deck_to_collection",
        json!({ "deck_id": deck_id }),
    )
    .await;

    // A refused source is refused the same way in a preview.
    let message = tool_error(
        &call(
            &app,
            &key,
            "add_deck_to_collection",
            json!({ "deck_id": 999_999, "preview": true }),
        )
        .await,
    );
    assert!(message.contains("deck not found"), "{message}");
}

#[tokio::test]
async fn an_import_preview_answers_the_real_import_in_every_mode_and_writes_nothing() {
    let app = mcp_app().await;
    let (user, _, key) = writer(&app, "preview-import@example.com").await;
    ok(
        &app,
        &key,
        "add_cards",
        json!({ "items": [
            { "card_id": RELIC_DMB, "quantity": 2 },
            { "card_id": BLUE_DRAKE, "quantity": 1 }
        ] }),
    )
    .await;

    for mode in ["merge", "overwrite"] {
        let real = preview_then_apply(
            &app,
            user,
            &key,
            "import_collection",
            json!({ "content": LIST, "mode": mode }),
        )
        .await;
        assert_eq!(real["result"]["mode"], mode);
        assert_eq!(real["status"], "complete");
    }

    // Replace: the preview says what would be removed (the Relic), and removes nothing.
    let before = state_of(&app, user).await;
    let preview = ok(
        &app,
        &key,
        "import_collection",
        json!({ "content": LIST, "mode": "replace", "preview": true }),
    )
    .await;
    assert_eq!(preview["result"]["removed_cards"], 1, "{preview:?}");
    assert!(
        preview["note"]
            .as_str()
            .unwrap()
            .contains("nothing was imported"),
        "{preview:?}"
    );
    assert_eq!(state_of(&app, user).await, before);
    let real = ok(
        &app,
        &key,
        "import_collection",
        json!({ "content": LIST, "mode": "replace" }),
    )
    .await;
    assert_eq!(real["result"], preview["result"]);
    assert_ne!(
        real["note"], preview["note"],
        "a preview's note says nothing was imported"
    );

    // The wipe guard holds for a preview: a replace matching nothing is refused the same way.
    let before = state_of(&app, user).await;
    let message = tool_error(
        &call(
            &app,
            &key,
            "import_collection",
            json!({ "content": "1 Ghost (zzz) 999\n", "mode": "replace", "preview": true }),
        )
        .await,
    );
    assert!(
        message.contains("your collection was left unchanged"),
        "{message}"
    );
    assert_eq!(state_of(&app, user).await, before);
}

#[tokio::test]
async fn a_link_import_cannot_be_previewed_and_queues_nothing() {
    let app = mcp_app().await;
    let (user, _, key) = writer(&app, "preview-link@example.com").await;
    let first = app
        .state
        .imports
        .insert_for_test(user, "mtg", JobStatus::Queued);

    let message = tool_error(
        &call(
            &app,
            &key,
            "import_collection",
            json!({
                "url": "https://archidekt.com/collection/v2/12345",
                "provider": "archidekt",
                "preview": true
            }),
        )
        .await,
    );
    assert!(
        message.contains("preview is not available for a link import"),
        "{message}"
    );
    // No job was created between the two test jobs.
    let next = app
        .state
        .imports
        .insert_for_test(user, "mtg", JobStatus::Queued);
    assert_eq!(next, first + 1);
    assert!(snapshot(&app, user).await.is_empty());
}

#[tokio::test]
async fn a_preview_rolls_back_the_star_fold_it_plans_against() {
    let app = mcp_app().await;
    let db = &app.state.db;
    // A foil-★ printing with its nonfoil base, folded at import time.
    crate::test_support::card_set_model("zst")
        .into_active_model()
        .insert(db)
        .await
        .expect("insert set");
    for (id, collector_number, finishes) in [(990_101, "7", "nonfoil"), (990_102, "7★", "foil")] {
        card::Model {
            set_code: "zst".into(),
            collector_number: collector_number.into(),
            finishes: Some(finishes.into()),
            oracle_id: Some("ora-preview-star".into()),
            ..crate::test_support::card_model(id)
        }
        .into_active_model()
        .insert(db)
        .await
        .expect("insert card");
    }
    let (user, _, key) = writer(&app, "preview-star@example.com").await;
    // A manual add of the star card: the import folds it onto its base as foil.
    ok(
        &app,
        &key,
        "add_cards",
        json!({ "items": [{ "card_id": "ext-990102", "quantity": 2 }] }),
    )
    .await;

    let real = preview_then_apply(
        &app,
        user,
        &key,
        "import_collection",
        json!({ "content": "1 Card (zst) 7\n" }),
    )
    .await;
    assert_eq!(real["result"]["matched_cards"], 1, "{real:?}");
    // The real import folded the star (the preview's fold was rolled back — its star row
    // survived the preview): one base row, the import's regular copy beside the star's two
    // copies as foil.
    let rows = snapshot(&app, user).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(
        rows[0].contains("quantity: 1, foil_quantity: 2"),
        "{rows:?}"
    );
}

#[tokio::test]
async fn a_read_only_credential_is_refused_a_preview_and_nothing_is_written() {
    let app = mcp_app().await;
    let email = "preview-ro@example.com";
    let (session, key) = user_with_key(&app, email, "read_write").await;
    let user = user_id(&app, email).await;
    ok(
        &app,
        &key,
        "add_cards",
        json!({ "items": [{ "card_id": RELIC_DMB, "quantity": 2 }] }),
    )
    .await;
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &session,
            json!({ "name": "ro", "scope": "read" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let read_key = body["key"].as_str().unwrap().to_string();

    let before = state_of(&app, user).await;
    for (tool, arguments) in [
        (
            "add_cards",
            json!({ "items": [{ "card_id": WHITE_SENTINEL }] }),
        ),
        (
            "remove_cards",
            json!({ "items": [{ "card_id": RELIC_DMB }] }),
        ),
        (
            "change_card_printings",
            json!({ "items": [{ "card_id": RELIC_DMB, "new_card_id": RELIC_DMU }] }),
        ),
        (
            "add_products",
            json!({ "items": [{ "product_id": COLLECTOR_BOX }] }),
        ),
        (
            "remove_products",
            json!({ "items": [{ "product_id": COLLECTOR_BOX }] }),
        ),
        (
            "add_deck_to_collection",
            json!({ "precon": COMMANDER_SLUG }),
        ),
        (
            "import_collection",
            json!({ "content": LIST, "mode": "replace" }),
        ),
    ] {
        let message = tool_error(&call(&app, &read_key, tool, previewed(&arguments)).await);
        assert!(message.contains("read-only"), "{tool}: {message}");
    }
    assert_eq!(state_of(&app, user).await, before);
}

/// Call `tool` as a preview until it is refused: `(previews that passed, the refusal)`.
async fn preview_until_refused(
    app: &TestApp,
    key: &str,
    tool: &str,
    arguments: Value,
) -> (usize, String) {
    let mut passed = 0;
    loop {
        let result = call(app, key, tool, previewed(&arguments)).await;
        if result["isError"] == true {
            return (passed, tool_error(&result));
        }
        assert_eq!(structured(&result)["preview"], true);
        passed += 1;
        assert!(
            passed < 20,
            "{tool}: the Import class never limited a preview"
        );
    }
}

#[tokio::test]
async fn previews_spend_the_import_budget_like_the_real_calls() {
    let app = mcp_app().await;
    for (email, tool, arguments) in [
        (
            "preview-rate-import@example.com",
            "import_collection",
            json!({ "content": LIST }),
        ),
        (
            "preview-rate-d2c@example.com",
            "add_deck_to_collection",
            json!({ "precon": COMMANDER_SLUG }),
        ),
    ] {
        let (user, session, key) = writer(&app, email).await;
        let (passed, refusal) = preview_until_refused(&app, &key, tool, arguments.clone()).await;
        assert!(
            (10..=12).contains(&passed),
            "{tool}: {passed} previews passed a 10-a-minute class"
        );
        assert!(refusal.contains("rate limited"), "{tool}: {refusal}");
        assert!(snapshot(&app, user).await.is_empty(), "{tool}");
        // The budget is the REST import routes' too: their next request is a 429.
        let request = Request::builder()
            .method("POST")
            .uri("/api/collection/mtg/import/text?mode=merge")
            .header(AUTHORIZATION, format!("Bearer {session}"))
            .header(CONTENT_TYPE, "text/plain")
            .body(Body::from("1 Card One (dmb) 1\n"))
            .unwrap();
        let (status, _, _) = send(&app, request).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{tool}");
    }
}

/// Issue #774's open question — "SQLite holds its write lock for the length of a previewed
/// transaction" — measured on a **file-backed** SQLite database (WAL, the app's own connect
/// options): each preview's wall time through the real router, and the longest a separate
/// connection's `BEGIN IMMEDIATE` (a writer) waited while it ran, beside the real call's.
/// Not part of the default suite: `cargo test measure_preview -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement for issue #774; run with --ignored --nocapture"]
async fn measure_preview_lock_hold_on_file_backed_sqlite() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use sea_orm::{ConnectionTrait, Database, TransactionTrait};
    use sea_orm_migration::MigratorTrait;

    let dir = std::env::temp_dir().join(format!("tcgl-preview-measure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("measure.db");
    for stale in ["measure.db", "measure.db-wal", "measure.db-shm"] {
        let _ = std::fs::remove_file(dir.join(stale));
    }
    let url = format!("sqlite://{}?mode=rwc", path.display());
    let db = Database::connect(crate::db::connect_options(url.clone()))
        .await
        .unwrap();
    crate::migrator::Migrator::up(&db, None).await.unwrap();
    crate::catalog::seed_all(&db).await;
    // 4,000 more cards (set `tst`, collector number = id) for the big imports.
    const FIRST: i32 = 2_000_000;
    let txn = db.begin().await.unwrap();
    let models: Vec<card::ActiveModel> = (FIRST..FIRST + 4000)
        .map(|id| crate::test_support::card_model(id).into_active_model())
        .collect();
    for chunk in models.chunks(200) {
        card::Entity::insert_many(chunk.to_vec())
            .exec(&txn)
            .await
            .unwrap();
    }
    txn.commit().await.unwrap();

    let config = crate::config::Config {
        data_dir: std::env::temp_dir().join("tcglense-security-tests"),
        public_site_url: "https://sitemap.test".to_string(),
        trust_proxy_headers: true,
        mcp_enabled: true,
        ..crate::test_support::test_config()
    };
    let http = reqwest::Client::builder().build().unwrap();
    let state =
        crate::state::AppState::new(config, db, http.clone(), http, None).expect("app state");
    let app = test_app_over(state);

    // A writer on its own connection, looping `BEGIN IMMEDIATE` / `COMMIT` while a call runs.
    let mut probe_opts = crate::db::connect_options(url.clone());
    probe_opts.max_connections(1).min_connections(1);
    let probe = Database::connect(probe_opts).await.unwrap();
    async fn measure(
        app: &TestApp,
        probe: &sea_orm::DatabaseConnection,
        key: &str,
        tool: &'static str,
        arguments: Value,
    ) {
        let probe = probe.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let writer = tokio::spawn(async move {
            let (mut longest, mut rounds) = (Duration::ZERO, 0u32);
            while !flag.load(Ordering::Relaxed) {
                let started = Instant::now();
                probe.execute_unprepared("BEGIN IMMEDIATE").await.unwrap();
                probe.execute_unprepared("COMMIT").await.unwrap();
                longest = longest.max(started.elapsed());
                rounds += 1;
                tokio::time::sleep(Duration::from_micros(200)).await;
            }
            (longest, rounds)
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let started = Instant::now();
        let result = call(app, key, tool, arguments.clone()).await;
        let wall = started.elapsed();
        stop.store(true, Ordering::Relaxed);
        let (longest, rounds) = writer.await.unwrap();
        assert_eq!(result["isError"], false, "{tool}: {result:?}");
        println!(
            "{tool:<24} preview={:<5} wall {:>8.1} ms   longest writer wait {:>7.1} ms ({rounds} probes)",
            arguments.get("preview").is_some(),
            wall.as_secs_f64() * 1000.0,
            longest.as_secs_f64() * 1000.0,
        );
    }

    let lines = |range: std::ops::Range<i32>| -> String {
        range.map(|id| format!("1 Card (tst) {id}\n")).collect()
    };
    let import_2000 = lines(FIRST..FIRST + 2000);
    // One user throughout: registration is per-IP limited, and the imports and the
    // add-to-collection share one 10-a-minute Import budget (seven calls here).
    let (_, _, key) = writer(&app, "measure@example.com").await;
    // 1,000 held cards for the merge to land on (half overlapping); after the real merge,
    // the replace removes the 500 the import lacks.
    ok(
        &app,
        &key,
        "import_collection",
        json!({ "content": lines(FIRST + 1500..FIRST + 2500) }),
    )
    .await;
    for mode in ["merge", "replace"] {
        let arguments = json!({ "content": import_2000, "mode": mode });
        measure(
            &app,
            &probe,
            &key,
            "import_collection",
            previewed(&arguments),
        )
        .await;
        measure(&app, &probe, &key, "import_collection", arguments).await;
    }

    let arguments = json!({ "precon": COMMANDER_SLUG });
    measure(
        &app,
        &probe,
        &key,
        "add_deck_to_collection",
        previewed(&arguments),
    )
    .await;
    measure(&app, &probe, &key, "add_deck_to_collection", arguments).await;

    let items: Vec<Value> = (FIRST..FIRST + 50)
        .map(|id| json!({ "card_id": format!("ext-{id}"), "quantity": 2 }))
        .collect();
    let arguments = json!({ "items": items });
    measure(&app, &probe, &key, "add_cards", previewed(&arguments)).await;
    measure(&app, &probe, &key, "add_cards", previewed(&arguments)).await;
    measure(&app, &probe, &key, "add_cards", arguments.clone()).await;
    measure(&app, &probe, &key, "remove_cards", previewed(&arguments)).await;

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}
