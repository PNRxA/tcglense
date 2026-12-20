//! HTTP-level coverage for collection sealed products (#435).

use super::harness::*;
use crate::entities::prelude::{Product, ProductPriceHistory};
use crate::entities::{product, product_price_history};
use crate::test_support::{insert_card, insert_card_set, insert_product};
use chrono::{Duration, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Set};

fn product_path(id: &str) -> String {
    format!("/api/collection/mtg/products/{id}")
}

async fn own_product(app: &Router, token: &str, id: &str, quantity: i64) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &product_path(id),
            token,
            json!({ "quantity": quantity, "foil_quantity": 0 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "own product failed: {body:?}");
}

async fn internal_product_id(db: &sea_orm::DatabaseConnection, external_id: &str) -> i32 {
    Product::find()
        .filter(product::Column::Game.eq("mtg"))
        .filter(product::Column::ExternalId.eq(external_id))
        .one(db)
        .await
        .expect("query product")
        .expect("seeded product exists")
        .id
}

async fn set_product_price_history(
    db: &sea_orm::DatabaseConnection,
    product_id: i32,
    rows: &[(String, Option<&str>)],
) {
    ProductPriceHistory::delete_many()
        .filter(product_price_history::Column::Game.eq("mtg"))
        .filter(product_price_history::Column::ProductId.eq(product_id))
        .exec(db)
        .await
        .expect("wipe product history");
    let now = Utc::now();
    let models = rows
        .iter()
        .map(|(date, usd)| product_price_history::ActiveModel {
            game: Set("mtg".to_string()),
            product_id: Set(product_id),
            as_of_date: Set(date.clone()),
            price_usd: Set(usd.map(str::to_string)),
            price_usd_foil: Set(None),
            created_at: Set(now),
            ..Default::default()
        });
    ProductPriceHistory::insert_many(models)
        .exec(db)
        .await
        .expect("insert controlled product history");
}

fn day_offset(offset: i64) -> String {
    (Utc::now().date_naive() - Duration::days(offset))
        .format("%Y-%m-%d")
        .to_string()
}

#[tokio::test]
async fn collection_products_are_private_and_no_store() {
    let app = test_app().await;
    for uri in [
        "/api/collection/mtg/products",
        "/api/collection/mtg/products/summary",
        "/api/collection/mtg/products/sets",
        "/api/collection/mtg/products/100",
    ] {
        let (status, headers, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{uri}");
    }
    let (status, headers, _) = send(
        &app,
        json_post(
            "/api/collection/mtg/products/owned",
            json!({ "ids": ["100"] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));
}

#[tokio::test]
async fn set_get_list_summary_counts_and_remove_round_trip() {
    let app = test_app().await;
    let db = &app.state.db;
    let (token, _) = register(&app, "sealed-owner@example.com", "password123").await;
    insert_product(
        db,
        "100",
        "Collector Booster Box",
        "mkm",
        "collector_display",
        Some("249.99"),
    )
    .await;
    insert_product(db, "200", "Bundle", "mkm", "bundle", Some("39.99")).await;

    let (status, _, body) = send(&app, get_with_bearer(&product_path("200"), &token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["quantity"], 0);

    own_product(&app, &token, "100", 2).await;

    let (_, _, body) = send(&app, get_with_bearer(&product_path("100"), &token)).await;
    assert_eq!(body["quantity"], 2);

    let (status, headers, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(body["total"], 1);
    assert_eq!(body["data"][0]["product"]["id"], "100");
    assert_eq!(body["data"][0]["quantity"], 2);

    let (_, _, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products/summary", &token),
    )
    .await;
    assert_eq!(body["unique_products"], 1);
    assert_eq!(body["total_products"], 2);
    assert_eq!(body["total_value_usd"], "499.98");

    let (_, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/collection/mtg/products/owned",
            &token,
            json!({ "ids": ["100", "200", "unknown"] }),
        ),
    )
    .await;
    assert_eq!(body["data"]["100"]["quantity"], 2);
    assert!(body["data"].get("200").is_none());

    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            &product_path("100"),
            &token,
            json!({ "quantity": 0, "foil_quantity": 0 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (_, _, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products", &token),
    )
    .await;
    assert_eq!(body["total"], 0);
}

#[tokio::test]
async fn sealed_holdings_feed_value_history_and_movers() {
    let app = test_app().await;
    let db = &app.state.db;
    let (token, _) = register(&app, "sealed-analytics@example.com", "password123").await;
    insert_product(
        db,
        "100",
        "Gainer Box",
        "mkm",
        "collector_display",
        Some("20.00"),
    )
    .await;
    insert_product(
        db,
        "200",
        "Loser Box",
        "mkm",
        "draft_display",
        Some("15.00"),
    )
    .await;
    own_product(&app, &token, "100", 2).await;
    own_product(&app, &token, "200", 1).await;

    // Today's capture is unchanged. The 1D movers should therefore fall back to yesterday's
    // movement against the previous available capture (three days ago; two days ago is
    // deliberately absent, so that baseline is reached by carry-forward). The ten-day-old rows
    // keep the three-days-ago snapshot reachable only as the day-before-yesterday anchor (it
    // is neither the week anchor nor the earliest price), so the day assertions only pass when
    // that anchor resolves correctly — and they give the week window a newest-anchor movement
    // to pin the non-fallback sealed ranking. The ten-day and three-day prices deliberately
    // differ: `priced_at` carries forward, so equal ones would let a wrong baseline resolve to
    // the ten-day row and report the same numbers, leaving the fallback pinned by nothing.
    let (today, yesterday, three_days_ago, ten_days_ago) =
        (day_offset(0), day_offset(1), day_offset(3), day_offset(10));
    set_product_price_history(
        db,
        internal_product_id(db, "100").await,
        &[
            (ten_days_ago.clone(), Some("5.00")),
            (three_days_ago.clone(), Some("10.00")),
            (yesterday.clone(), Some("20.00")),
            (today.clone(), Some("20.00")),
        ],
    )
    .await;
    set_product_price_history(
        db,
        internal_product_id(db, "200").await,
        &[
            (ten_days_ago, Some("30.00")),
            (three_days_ago.clone(), Some("20.00")),
            (yesterday.clone(), Some("15.00")),
            (today.clone(), Some("15.00")),
        ],
    )
    .await;

    let (status, _, history) = send(
        &app,
        get_with_bearer("/api/collection/mtg/value-history", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "value history failed: {history:?}");
    let today_point = history["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|point| point["date"] == today)
        .expect("today's point");
    assert!(
        today_point["value_usd"].is_null(),
        "no cards means no card line"
    );
    assert_eq!(today_point["sealed_value_usd"], "55.00", "2×$20 + 1×$15");
    // Three days back rather than yesterday: yesterday's capture is flat against today's (the
    // fallback needs it that way), so only a day whose prices actually differ can show the
    // holdings being revalued at the historic price instead of today's.
    let earlier_point = history["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|point| point["date"] == three_days_ago)
        .expect("the three-days-ago point");
    assert_eq!(
        earlier_point["sealed_value_usd"], "40.00",
        "current sealed holdings are revalued before their add date: 2×$10 + 1×$20"
    );

    let (status, _, movers) =
        send(&app, get_with_bearer("/api/collection/mtg/movers", &token)).await;
    assert_eq!(status, StatusCode::OK, "movers failed: {movers:?}");
    assert!(
        movers["as_of"].is_null(),
        "sealed history must not change card as_of"
    );
    assert_eq!(movers["day"]["gainers"], json!([]));
    assert_eq!(movers["sealed"]["as_of"], today);
    assert_eq!(movers["sealed"]["day_as_of"], yesterday);
    let gainer = &movers["sealed"]["day"]["gainers"][0];
    assert_eq!(gainer["product"]["id"], "100");
    assert_eq!(
        gainer["change_usd"], "10.00",
        "one box's gain, not doubled by owning two"
    );
    let loser = &movers["sealed"]["day"]["losers"][0];
    assert_eq!(loser["product"]["id"], "200");
    assert_eq!(loser["change_usd"], "-5.00");
    // The week window ranks on the non-fallback path: today's capture against the
    // ten-day-old carry-forward, anchored at the sealed series' own newest snapshot.
    let week_gainer = &movers["sealed"]["week"]["gainers"][0];
    assert_eq!(week_gainer["product"]["id"], "100");
    assert_eq!(
        week_gainer["change_usd"], "15.00",
        "a box gained $15 since d10 (never scaled by the two owned)"
    );
    let week_loser = &movers["sealed"]["week"]["losers"][0];
    assert_eq!(week_loser["product"]["id"], "200");
    assert_eq!(
        week_loser["change_usd"], "-15.00",
        "one box lost $15 since d10"
    );
    // The sealed `%` lists: both baselines clear the default $1 floor, so each box leads its
    // own list by percent — $5 -> $20 is +300%, $30 -> $15 is -50%.
    assert_eq!(
        movers["min_price_usd"], "1.00",
        "one floor for cards and sealed"
    );
    let week = &movers["sealed"]["week"];
    assert_eq!(week["pct_gainers"].as_array().unwrap().len(), 1);
    assert_eq!(week["pct_gainers"][0]["product"]["id"], "100");
    assert_eq!(week["pct_gainers"][0]["change_pct"], 300.0);
    assert_eq!(week["pct_losers"].as_array().unwrap().len(), 1);
    assert_eq!(week["pct_losers"][0]["product"]["id"], "200");
    assert_eq!(week["pct_losers"][0]["change_pct"], -50.0);
    // The 1D fallback's `%` lists ride the same fallback anchor as its `$` lists:
    // $10 -> $20 is +100%, $20 -> $15 is -25%.
    let day = &movers["sealed"]["day"];
    assert_eq!(day["pct_gainers"][0]["product"]["id"], "100");
    assert_eq!(day["pct_gainers"][0]["change_pct"], 100.0);
    assert_eq!(day["pct_losers"][0]["product"]["id"], "200");
    assert_eq!(day["pct_losers"][0]["change_pct"], -25.0);
}

/// The sealed half of the value change is anchored at the **product** series' own newest
/// snapshot (a day behind the cards here), and the rolled-up total sums the two kinds' figures
/// while taking the later reference date.
#[tokio::test]
async fn sealed_holdings_feed_the_value_change_and_roll_into_the_total() {
    let app = test_app().await;
    let db = &app.state.db;
    let (token, _) = register(&app, "sealed-value-change@example.com", "password123").await;
    insert_product(db, "300", "Moving Box", "mkm", "bundle", Some("33.00")).await;
    own_product(&app, &token, "300", 3).await;

    // Sealed captures lag the cards by a day: newest is yesterday, baseline two days ago.
    let (today, yesterday, two_days_ago) = (day_offset(0), day_offset(1), day_offset(2));
    set_product_price_history(
        db,
        internal_product_id(db, "300").await,
        &[
            (two_days_ago.clone(), Some("30.00")),
            (yesterday.clone(), Some("33.00")),
        ],
    )
    .await;

    // Cards only: nothing owned -> null; the total is the sealed figures alone.
    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/value-change?window=day", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(
        body["cards"]["as_of"].is_null(),
        "no cards -> null cards kind"
    );
    let sealed = &body["sealed"];
    assert_eq!(
        sealed["as_of"], yesterday,
        "the product series' own newest snapshot"
    );
    assert_eq!(sealed["value_usd"], "99.00", "3 × 33");
    assert_eq!(sealed["change_usd"], "9.00", "3 × (33 - 30)");
    assert_eq!(sealed["previous_usd"], "90.00");
    assert_eq!(sealed["change_pct"].as_f64().expect("pct"), 10.0);
    assert_eq!(body["total"]["as_of"], yesterday);
    assert_eq!(body["total"]["value_usd"], "99.00");
    assert_eq!(body["total"]["change_usd"], "9.00");

    // Now add a card captured today: the total takes the later `as_of` and sums both kinds.
    let internal_card_id = insert_card(db, "value-change-card").await;
    let (status, _, put) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/collection/mtg/cards/value-change-card",
            &token,
            json!({ "quantity": 1, "foil_quantity": 0 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "own card failed: {put:?}");
    let now = Utc::now();
    crate::entities::prelude::CardPriceHistory::insert_many(
        [(yesterday.clone(), "5.00"), (today.clone(), "4.00")].map(|(date, usd)| {
            crate::entities::card_price_history::ActiveModel {
                game: Set("mtg".to_string()),
                card_id: Set(internal_card_id),
                as_of_date: Set(date),
                price_usd: Set(Some(usd.to_string())),
                price_usd_foil: Set(None),
                price_eur: Set(None),
                price_tix: Set(None),
                created_at: Set(now),
                ..Default::default()
            }
        }),
    )
    .exec(db)
    .await
    .expect("insert card history");

    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/value-change?window=day", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["cards"]["as_of"], today);
    assert_eq!(body["cards"]["value_usd"], "4.00");
    assert_eq!(body["cards"]["change_usd"], "-1.00");
    // Each kind measured to its own newest snapshot; the total reports the later date.
    assert_eq!(body["sealed"]["as_of"], yesterday);
    assert_eq!(body["sealed"]["change_usd"], "9.00");
    let total = &body["total"];
    assert_eq!(total["as_of"], today);
    assert_eq!(total["value_usd"], "103.00", "4 + 99");
    assert_eq!(total["change_usd"], "8.00", "-1 + 9");
    assert_eq!(total["previous_usd"], "95.00");
    let pct = total["change_pct"].as_f64().expect("pct");
    assert!((pct - (800.0 / 9500.0 * 100.0)).abs() < 1e-9, "{pct}");
}

#[tokio::test]
async fn ranged_value_history_carries_a_pre_cutoff_sealed_price_for_a_new_holding() {
    let app = test_app().await;
    let db = &app.state.db;
    let (token, _) = register(&app, "sealed-range-anchor@example.com", "password123").await;
    insert_product(db, "300", "Sparse Box", "mkm", "bundle", Some("25.00")).await;
    own_product(&app, &token, "300", 1).await;

    let product_id = internal_product_id(db, "300").await;
    set_product_price_history(db, product_id, &[(day_offset(8), Some("25.00"))]).await;

    let (status, _, history) = send(
        &app,
        get_with_bearer("/api/collection/mtg/value-history?range=7d", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "value history failed: {history:?}");
    assert_eq!(history["data"][0]["date"], day_offset(7));
    assert_eq!(history["data"][0]["sealed_value_usd"], "25.00");
}

#[tokio::test]
async fn collection_and_wishlist_product_holdings_are_independent_and_user_scoped() {
    let app = test_app().await;
    let db = &app.state.db;
    let (alice, _) = register(&app, "sealed-alice@example.com", "password123").await;
    let (bob, _) = register(&app, "sealed-bob@example.com", "password123").await;
    insert_product(db, "100", "Bundle", "mkm", "bundle", Some("39.99")).await;

    own_product(&app, &alice, "100", 3).await;

    let (_, _, body) = send(&app, get_with_bearer(&product_path("100"), &bob)).await;
    assert_eq!(body["quantity"], 0, "another user's holding leaked");
    let (_, _, body) = send(
        &app,
        get_with_bearer("/api/wishlist/mtg/products/100", &alice),
    )
    .await;
    assert_eq!(body["quantity"], 0, "collection write changed wish list");

    let (_, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/wishlist/mtg/products/100",
            &alice,
            json!({ "quantity": 1, "foil_quantity": 0 }),
        ),
    )
    .await;
    let (_, _, body) = send(&app, get_with_bearer(&product_path("100"), &alice)).await;
    assert_eq!(body["quantity"], 3, "wish-list write changed collection");
}

#[tokio::test]
async fn validation_and_unknown_resources_match_card_holdings() {
    let app = test_app().await;
    let db = &app.state.db;
    let (token, _) = register(&app, "sealed-errors@example.com", "password123").await;
    insert_product(db, "100", "Bundle", "mkm", "bundle", Some("39.99")).await;

    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &product_path("missing"),
            &token,
            json!({ "quantity": -1, "foil_quantity": 0 }),
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation precedes lookup"
    );

    let (status, _, _) = send(&app, get_with_bearer(&product_path("missing"), &token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        &app,
        get_with_bearer("/api/collection/nope/products", &token),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn product_sets_aggregate_newest_first() {
    let app = test_app().await;
    let db = &app.state.db;
    let (token, _) = register(&app, "product-sets-owner@example.com", "password123").await;

    // Two catalog sets with distinct release dates so the tile order is deterministic:
    // "new" (2024-06) must lead "old" (2024-01).
    insert_card_set(db, "new", "Newest Set", Some("2024-06-01")).await;
    insert_card_set(db, "old", "Oldest Set", Some("2024-01-01")).await;

    // Two products in the newest set, one in the older set.
    insert_product(
        db,
        "10",
        "Zebra Box",
        "new",
        "collector_display",
        Some("10.00"),
    )
    .await;
    insert_product(db, "11", "alpha bundle", "new", "bundle", Some("5.00")).await;
    insert_product(
        db,
        "20",
        "Gamma Deck",
        "old",
        "commander_deck",
        Some("3.00"),
    )
    .await;

    // 2 regular + 1 foil of "10" (the foil finish is unpriced, so it lifts total_products but
    // not value), 1 of "11", 4 of "20".
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            &product_path("10"),
            &token,
            json!({ "quantity": 2, "foil_quantity": 1 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "own 10 failed: {body:?}");
    own_product(&app, &token, "11", 1).await;
    own_product(&app, &token, "20", 4).await;

    let (status, headers, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products/sets", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sets failed: {body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    // Unpaginated `{ data: [...] }`: one tile per set, no `total`/`page` envelope.
    let sets = body["data"].as_array().unwrap();
    assert_eq!(sets.len(), 2, "two sets => two tiles");

    // Newest set leads, with its catalog name and per-set aggregates.
    let newest = &sets[0];
    assert_eq!(newest["code"], "new");
    assert_eq!(newest["name"], "Newest Set");
    assert_eq!(newest["unique_products"], 2);
    assert_eq!(newest["total_products"], 4, "2+1 foil of 10, plus 1 of 11");
    assert_eq!(
        newest["total_value_usd"], "25.00",
        "2×$10 + 1×$5 (foil unpriced)"
    );
    // A tile carries no embedded products — only aggregates.
    assert!(newest.get("products").is_none());

    // The older set follows.
    let oldest = &sets[1];
    assert_eq!(oldest["code"], "old");
    assert_eq!(oldest["name"], "Oldest Set");
    assert_eq!(oldest["unique_products"], 1);
    assert_eq!(oldest["total_products"], 4);
    assert_eq!(oldest["total_value_usd"], "12.00", "4×$3");
}

#[tokio::test]
async fn product_sets_unknown_set_has_null_name_and_orders_by_product_date() {
    let app = test_app().await;
    let db = &app.state.db;
    let (token, _) = register(&app, "product-sets-unknown@example.com", "password123").await;

    // A known set with an OLD release date, and a product in a set that has no `card_sets`
    // row at all. The unknown tile falls back to the newest release date among its held
    // products (insert_product stamps "2024-02-09"), which beats the known set's 2024-01-01.
    insert_card_set(db, "kn", "Known Set", Some("2024-01-01")).await;
    insert_product(db, "10", "Known Box", "kn", "bundle", Some("1.00")).await;
    insert_product(db, "20", "Ghost Box", "ghost", "bundle", Some("2.00")).await;
    own_product(&app, &token, "10", 1).await;
    own_product(&app, &token, "20", 1).await;

    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products/sets", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "sets failed: {body:?}");
    let sets = body["data"].as_array().unwrap();
    assert_eq!(sets.len(), 2);

    // The unknown set sorts FIRST: its product-date fallback (2024-02-09) outranks the known
    // set's own release date (2024-01-01) — so the fallback is used, not treated as date-less.
    assert_eq!(sets[0]["code"], "ghost");
    assert!(
        sets[0]["name"].is_null(),
        "a set with no catalog row has a null name: {:?}",
        sets[0]
    );
    assert_eq!(sets[1]["code"], "kn");
    assert_eq!(sets[1]["name"], "Known Set");
}

/// The flat products list narrows to one set via `?set=`, excluding other-set holdings; an
/// unknown set is an empty page (`total` 0), and the filter paginates within the set.
#[tokio::test]
async fn products_filter_by_set() {
    let app = test_app().await;
    let db = &app.state.db;
    let (token, _) = register(&app, "product-filter-owner@example.com", "password123").await;

    insert_card_set(db, "new", "Newest Set", Some("2024-06-01")).await;
    insert_card_set(db, "old", "Oldest Set", Some("2024-01-01")).await;
    // Two products in "new" (owned in order so 11 is the newer, recency-leading row), one in "old".
    insert_product(
        db,
        "10",
        "New Box",
        "new",
        "collector_display",
        Some("10.00"),
    )
    .await;
    insert_product(db, "11", "New Bundle", "new", "bundle", Some("5.00")).await;
    insert_product(db, "20", "Old Box", "old", "bundle", Some("3.00")).await;
    own_product(&app, &token, "10", 1).await;
    own_product(&app, &token, "11", 1).await;
    own_product(&app, &token, "20", 1).await;

    // `?set=new` returns only that set's two products, excluding the "old" holding.
    let (status, headers, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products?set=new", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "filtered list failed: {body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(body["total"], 2, "only the two 'new' products");
    let ids: Vec<&str> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["product"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["11", "10"],
        "recency order within the set; 'old' excluded"
    );

    // An unknown/unheld set code is an empty page, not an error.
    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products?set=ghost", &token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 0);
    assert!(body["data"].as_array().unwrap().is_empty());

    // The filter paginates: page 1 of size 1 within "new" is the newest of the two, more to come.
    let (_, _, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products?set=new&page_size=1", &token),
    )
    .await;
    assert_eq!(body["total"], 2, "total is the filtered count");
    assert_eq!(body["has_more"], true);
    let page1 = body["data"].as_array().unwrap();
    assert_eq!(page1.len(), 1);
    assert_eq!(page1[0]["product"]["id"], "11");

    // Page 2: the remaining "new" product, no more.
    let (_, _, body) = send(
        &app,
        get_with_bearer(
            "/api/collection/mtg/products?set=new&page=2&page_size=1",
            &token,
        ),
    )
    .await;
    assert_eq!(body["total"], 2);
    assert_eq!(body["has_more"], false);
    let page2 = body["data"].as_array().unwrap();
    assert_eq!(page2.len(), 1);
    assert_eq!(page2[0]["product"]["id"], "10");
}

/// The product-sets tiles are scoped to the caller's own collection: they never fold in a
/// wish-list want or another user's holding.
#[tokio::test]
async fn product_sets_are_isolated_from_wishlist_and_other_users() {
    let app = test_app().await;
    let db = &app.state.db;
    let (alice, _) = register(&app, "product-sets-alice@example.com", "password123").await;
    let (bob, _) = register(&app, "product-sets-bob@example.com", "password123").await;
    insert_card_set(db, "new", "Newest Set", Some("2024-06-01")).await;
    insert_product(db, "10", "Owned Box", "new", "bundle", Some("10.00")).await;
    insert_product(db, "20", "Wanted Box", "new", "bundle", Some("5.00")).await;

    // Alice owns 10 and wants 20 (wish list). Her collection tiles show only the owned one.
    own_product(&app, &alice, "10", 2).await;
    let (_, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/wishlist/mtg/products/20",
            &alice,
            json!({ "quantity": 1, "foil_quantity": 0 }),
        ),
    )
    .await;

    let (status, _, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products/sets", &alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let sets = body["data"].as_array().unwrap();
    assert_eq!(
        sets.len(),
        1,
        "the wanted product must not appear in the collection tiles"
    );
    assert_eq!(sets[0]["code"], "new");
    assert_eq!(
        sets[0]["unique_products"], 1,
        "only the owned product, not the wanted one"
    );

    // Bob owns nothing: an empty list, not Alice's tile.
    let (_, _, body) = send(
        &app,
        get_with_bearer("/api/collection/mtg/products/sets", &bob),
    )
    .await;
    assert!(body["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn sealed_movers_day_falls_back_across_a_missing_capture_day() {
    let app = test_app().await;
    let db = &app.state.db;
    let (token, _) = register(&app, "sealed-movers-gap@example.com", "password123").await;
    insert_product(
        db,
        "100",
        "Gap Box",
        "mkm",
        "collector_display",
        Some("20.00"),
    )
    .await;
    own_product(&app, &token, "100", 2).await;

    // The feed skipped yesterday and three days ago. The newest capture repeats the one before
    // it, so 1D falls back — but onto a baseline no anchor column holds: `prev_day` stops at the
    // two-days-ago row, and the next-oldest anchor is the ten-day week one. Only the gap path's
    // own baseline fetch reaches the four-day row, and the four- and ten-day prices differ so
    // that carrying forward from the wrong one cannot report these numbers.
    let (d0, d2, d4, d10) = (day_offset(0), day_offset(2), day_offset(4), day_offset(10));
    set_product_price_history(
        db,
        internal_product_id(db, "100").await,
        &[
            (d10, Some("3.00")),
            (d4, Some("5.00")),
            (d2.clone(), Some("8.00")),
            (d0.clone(), Some("8.00")),
        ],
    )
    .await;

    let (status, _, body) = send(&app, get_with_bearer("/api/collection/mtg/movers", &token)).await;
    assert_eq!(status, StatusCode::OK, "movers failed: {body:?}");
    assert_eq!(
        body["sealed"]["as_of"], d0,
        "longer windows keep the newest anchor"
    );
    assert_eq!(
        body["sealed"]["day_as_of"], d2,
        "1D reports the previous available capture"
    );
    let gainer = &body["sealed"]["day"]["gainers"][0];
    assert_eq!(gainer["product"]["id"], "100");
    assert_eq!(
        gainer["price_prev"], "5.00",
        "one box at the four-day row (never scaled by the two owned)"
    );
    assert_eq!(gainer["price_now"], "8.00");
    assert_eq!(gainer["change_usd"], "3.00");
    assert!(
        body["sealed"]["day"]["losers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}
