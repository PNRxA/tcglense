//! The catalog-wide market trends: `GET /api/games/{game}/trends` is a public,
//! shared-cacheable catalog read — the same for every visitor — over two date slices of the
//! price history, memoised per price epoch.
//!
//! Drives the real router: over the seeded dummy catalog (a year of walked daily prices per
//! card and product, ending today) for the wire shape, and over hand-built fixtures for exact
//! values, the foil-★ fold, the `day` fallback and the epoch-keyed memo.

use chrono::{Duration, Utc};
use sea_orm::{ActiveModelTrait, ActiveValue::NotSet, EntityTrait, Set};

use super::harness::*;
use crate::entities::{card, card_price_history, product_price_history};
use crate::test_support::{insert_card, insert_product};

fn day(offset: i64) -> String {
    crate::scryfall::format_date(Utc::now().date_naive() - Duration::days(offset))
}

async fn card_history(
    app: &TestApp,
    card_id: i32,
    offset: i64,
    usd: Option<&str>,
    foil: Option<&str>,
) {
    card_price_history::ActiveModel {
        id: NotSet,
        game: Set("mtg".into()),
        card_id: Set(card_id),
        as_of_date: Set(day(offset)),
        price_usd: Set(usd.map(str::to_string)),
        price_usd_foil: Set(foil.map(str::to_string)),
        price_usd_etched: Set(None),
        price_eur: Set(None),
        price_tix: Set(None),
        created_at: Set(Utc::now()),
    }
    .insert(&app.state.db)
    .await
    .expect("insert card history");
}

async fn product_history(app: &TestApp, product_id: i32, offset: i64, usd: &str) {
    product_price_history::ActiveModel {
        id: NotSet,
        game: Set("mtg".into()),
        product_id: Set(product_id),
        as_of_date: Set(day(offset)),
        price_usd: Set(Some(usd.to_string())),
        price_usd_foil: Set(None),
        created_at: Set(Utc::now()),
    }
    .insert(&app.state.db)
    .await
    .expect("insert product history");
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|row| {
            row["card"]["id"]
                .as_str()
                .or(row["product"]["id"].as_str())
                .unwrap()
        })
        .collect()
}

#[tokio::test]
async fn trends_are_public_shared_cacheable_and_well_formed_over_the_seed() {
    let app = test_app_with_catalog().await;

    let (status, headers, body) = send(&app, get("/api/games/mtg/trends?window=week")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE),
        "the trends are the same for every visitor, so browser + CDN cacheable"
    );
    assert!(headers.contains_key("etag"));
    assert_eq!(body["window"], "week");
    assert_eq!(body["min_price_usd"], "1.00");

    let singles = &body["singles"];
    assert_eq!(singles["latest"], day(0));
    assert_eq!(singles["as_of"], day(0));
    assert_eq!(singles["baseline"], day(7));
    assert!(
        singles["market"]["priced"].as_u64().unwrap() > 0,
        "{singles}"
    );
    let market = &singles["market"];
    assert_eq!(
        market["priced"].as_u64().unwrap(),
        market["up"].as_u64().unwrap()
            + market["down"].as_u64().unwrap()
            + market["unchanged"].as_u64().unwrap()
    );
    assert_eq!(singles["by_price_tier"].as_array().unwrap().len(), 5);
    assert!(!singles["by_rarity"].as_array().unwrap().is_empty());
    assert_eq!(singles["set_min_priced"], 20);
    let gainers = singles["gainers"].as_array().unwrap();
    let losers = singles["losers"].as_array().unwrap();
    assert!(!gainers.is_empty() && !losers.is_empty(), "{singles}");
    assert!(gainers.len() <= 25 && losers.len() <= 25);
    let change = |row: &Value| row["change_usd"].as_str().unwrap().parse::<f64>().unwrap();
    assert!(gainers.windows(2).all(|w| change(&w[0]) >= change(&w[1])));
    assert!(gainers.iter().all(|row| change(row) > 0.0));
    assert!(losers.iter().all(|row| change(row) < 0.0));
    assert!(gainers[0]["card"]["name"].is_string());
    assert!(gainers[0]["foil"].is_boolean());
    // Every percentage row clears the $1 floor at the baseline.
    for row in singles["pct_gainers"]
        .as_array()
        .unwrap()
        .iter()
        .chain(singles["pct_losers"].as_array().unwrap())
    {
        assert!(row["price_prev"].as_str().unwrap().parse::<f64>().unwrap() >= 1.0);
    }

    let sealed = &body["sealed"];
    assert_eq!(sealed["latest"], day(0));
    assert_eq!(sealed["baseline"], day(7));
    assert!(sealed["market"]["priced"].as_u64().unwrap() > 0, "{sealed}");

    // A higher floor is the same computation, another pick: every % row clears $20.
    let (status, _, body20) =
        send(&app, get("/api/games/mtg/trends?window=week&min_price=20")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body20["min_price_usd"], "20.00");
    assert_eq!(
        body20["singles"]["gainers"], singles["gainers"],
        "$ lists have no floor"
    );
    for row in body20["singles"]["pct_gainers"].as_array().unwrap() {
        assert!(row["price_prev"].as_str().unwrap().parse::<f64>().unwrap() >= 20.0);
    }

    // Every fixed window answers 200; the seed's 365 days don't reach a year back, so `year`
    // is the insufficient-history state: a null baseline and empty lists, never an error.
    for window in ["day", "month"] {
        let (status, _, body) =
            send(&app, get(&format!("/api/games/mtg/trends?window={window}"))).await;
        assert_eq!(status, StatusCode::OK, "{window}: {body}");
        assert!(body["singles"]["baseline"].is_string(), "{window}");
    }
    let (status, _, year) = send(&app, get("/api/games/mtg/trends?window=year")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(year["singles"]["baseline"].is_null());
    assert_eq!(year["singles"]["latest"], day(0));
    assert!(year["singles"]["gainers"].as_array().unwrap().is_empty());
    assert_eq!(year["singles"]["market"]["priced"], 0);
    // ... while the window-independent total is still the whole market, the same as `week`'s.
    assert_eq!(year["singles"]["total"], singles["total"]);
    assert_eq!(year["singles"]["total"]["as_of"], day(0));
    assert!(
        year["singles"]["total"]["priced"].as_u64().unwrap()
            >= singles["market"]["priced"].as_u64().unwrap()
    );
    assert_eq!(year["sealed"]["total"], sealed["total"]);
    assert!(year["singles"]["market"]["change_pct"].is_null());
    assert_eq!(
        year["singles"]["by_price_tier"].as_array().unwrap().len(),
        5
    );
}

#[tokio::test]
async fn bad_params_are_422_and_an_unknown_game_404() {
    let app = test_app_with_catalog().await;
    for uri in [
        "/api/games/mtg/trends?window=all_time",
        "/api/games/mtg/trends?window=fortnight",
        "/api/games/mtg/trends?min_price=3",
        "/api/games/mtg/trends?min_price=1.00",
    ] {
        let (status, headers, body) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {body}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{uri}");
    }
    let (status, _, _) = send(&app, get("/api/games/nope/trends")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_empty_catalog_is_a_well_formed_200() {
    let app = test_app().await;
    let (status, _, body) = send(&app, get("/api/games/mtg/trends")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["window"], "week", "the default window");
    for series in ["singles", "sealed"] {
        assert!(body[series]["latest"].is_null());
        assert!(body[series]["baseline"].is_null());
        assert!(body[series]["gainers"].as_array().unwrap().is_empty());
        assert_eq!(body[series]["market"]["total_now"], "0.00");
        let total = &body[series]["total"];
        assert!(total["as_of"].is_null(), "{total}");
        assert_eq!(total["priced"], 0);
        assert_eq!(total["total_usd"], "0.00");
    }
}

/// The compared `market` sums only the pairs a window compares, so it shrinks as the window
/// lengthens; the `total` is every item priced on the latest complete date — one copy each,
/// regular else foil, the folded foil-★ out — and is the same for every window and floor,
/// a window with no baseline included.
#[tokio::test]
async fn the_total_market_value_is_the_same_for_every_window() {
    let app = test_app().await;
    let db = &app.state.db;
    // `a` is priced on all three dates; `b` only on the latest two (new to the history);
    // `gone` only a week back (not priced today); `foily` is foil-only; `star` is a foil-★
    // variant folded onto `a`.
    let a = insert_card(db, "a").await;
    let b = insert_card(db, "b").await;
    let gone = insert_card(db, "gone").await;
    let foily = insert_card(db, "foily").await;
    let star = insert_card(db, "star").await;
    let mut folded: card::ActiveModel = card::Entity::find_by_id(star)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into();
    folded.folded_onto_id = Set(Some(a));
    folded.update(db).await.unwrap();
    for offset in [1, 8] {
        card_history(&app, a, offset, Some("10.00"), Some("30.00")).await;
    }
    for offset in [0, 1, 8] {
        card_history(&app, star, offset, None, Some("500.00")).await;
    }
    card_history(&app, a, 0, Some("12.00"), Some("30.00")).await;
    for offset in [0, 1] {
        card_history(&app, b, offset, Some("2.00"), None).await;
        card_history(&app, foily, offset, None, Some("4.00")).await;
    }
    card_history(&app, gone, 8, Some("50.00"), None).await;
    let p = insert_product(db, "p", "Box", "tst", "Booster Box", None).await;
    let q = insert_product(db, "q", "Case", "tst", "Booster Case", None).await;
    product_history(&app, p, 8, "100.00").await;
    product_history(&app, p, 0, "110.00").await;
    product_history(&app, q, 0, "40.00").await;

    let mut seen = Vec::new();
    for (window, floor) in [
        ("day", "1"),
        ("week", "1"),
        ("week", "100"),
        ("three_year", "1"),
    ] {
        let uri = format!("/api/games/mtg/trends?window={window}&min_price={floor}");
        let (status, _, body) = send(&app, get(&uri)).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        let singles = &body["singles"];
        assert_eq!(
            singles["total"],
            json!({ "as_of": day(0), "priced": 3, "total_usd": "18.00" }),
            "{uri}: a $12 + b $2 + foily $4 — never the folded star or the unpriced `gone`"
        );
        assert_eq!(
            body["sealed"]["total"],
            json!({ "as_of": day(0), "priced": 2, "total_usd": "150.00" }),
            "{uri}"
        );
        seen.push((
            window,
            singles["market"]["priced"].clone(),
            singles["market"]["total_now"].clone(),
            singles["baseline"].clone(),
        ));
    }
    // The compared figure is what moves with the window: `day` pairs a, b and foily, `week`
    // only a, and `three_year` has no baseline at all.
    assert_eq!(seen[0].1, 3);
    assert_eq!(seen[0].2, "18.00");
    assert_eq!(seen[1].1, 1);
    assert_eq!(seen[1].2, "12.00");
    assert!(seen[3].3.is_null());
    assert_eq!(seen[3].1, 0);
}

#[tokio::test]
async fn exact_values_folds_the_day_fallback_and_the_epoch_memo() {
    let app = test_app().await;
    let db = &app.state.db;

    // `a`: $10 -> $14 regular. `b`: $2.00 -> $1.50. `star`: a foil-★ variant folded onto `a`,
    // whose own wild move must never surface. Today's capture repeats yesterday's prices (an
    // unchanged feed), so `day` falls back to yesterday vs the day before.
    let a = insert_card(db, "a").await;
    let b = insert_card(db, "b").await;
    let star = insert_card(db, "star").await;
    let mut folded: card::ActiveModel = card::Entity::find_by_id(star)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into();
    folded.folded_onto_id = Set(Some(a));
    folded.update(db).await.unwrap();
    for (id, prices) in [
        (a, [("10.00", 2), ("14.00", 1), ("14.00", 0)]),
        (b, [("2.00", 2), ("1.50", 1), ("1.50", 0)]),
        (star, [("1.00", 2), ("90.00", 1), ("90.00", 0)]),
    ] {
        for (usd, offset) in prices {
            card_history(&app, id, offset, Some(usd), None).await;
        }
    }
    let product = insert_product(db, "p1", "Box", "tst", "Booster Box", Some("100.00")).await;
    product_history(&app, product, 1, "100.00").await;
    product_history(&app, product, 0, "120.00").await;

    let (status, _, body) = send(&app, get("/api/games/mtg/trends?window=day")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let singles = &body["singles"];
    assert_eq!(singles["latest"], day(0));
    assert_eq!(
        singles["as_of"],
        day(1),
        "the flat latest capture fell back a day"
    );
    assert_eq!(singles["baseline"], day(2));
    assert_eq!(ids(&singles["gainers"]), vec!["a"]);
    assert_eq!(singles["gainers"][0]["price_prev"], "10.00");
    assert_eq!(singles["gainers"][0]["price_now"], "14.00");
    assert_eq!(singles["gainers"][0]["change_usd"], "4.00");
    assert_eq!(singles["gainers"][0]["change_pct"], 40.0);
    assert_eq!(ids(&singles["losers"]), vec!["b"]);
    assert_eq!(singles["losers"][0]["change_usd"], "-0.50");
    assert_eq!(ids(&singles["pct_gainers"]), vec!["a"]);
    let market = &singles["market"];
    assert_eq!(
        market["priced"], 2,
        "the folded star is not its own printing"
    );
    assert_eq!(market["up"], 1);
    assert_eq!(market["down"], 1);
    assert_eq!(market["total_prev"], "12.00");
    assert_eq!(market["total_now"], "15.50");
    assert_eq!(market["change_usd"], "3.50");
    // Two printings: far under the set minimum, so no set ranks.
    assert!(singles["sets_up"].as_array().unwrap().is_empty());

    // Sealed moved on its own latest capture: no fallback.
    let sealed = &body["sealed"];
    assert_eq!(sealed["as_of"], day(0));
    assert_eq!(sealed["baseline"], day(1));
    assert_eq!(ids(&sealed["gainers"]), vec!["p1"]);
    assert_eq!(sealed["gainers"][0]["change_usd"], "20.00");

    // A price written without an epoch bump is not seen (the memo answers) ...
    let mut row: card_price_history::ActiveModel = card_price_history::Entity::find()
        .all(db)
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.card_id == b && r.as_of_date == day(0))
        .unwrap()
        .into();
    row.price_usd = Set(Some("9.00".into()));
    row.update(db).await.unwrap();
    let (_, _, cached) = send(&app, get("/api/games/mtg/trends?window=day")).await;
    assert_eq!(cached, body, "same epoch: the memoised body");

    // ... and a bumped epoch (what every price-writing pass does) recomputes: `b` now moved
    // today, so `day` compares the latest capture again.
    app.state.analytics_cache.bump_prices("mtg").await;
    let (_, _, fresh) = send(&app, get("/api/games/mtg/trends?window=day")).await;
    assert_eq!(fresh["singles"]["as_of"], day(0));
    assert_eq!(fresh["singles"]["baseline"], day(1));
    assert_eq!(ids(&fresh["singles"]["gainers"]), vec!["b"]);
    assert_eq!(fresh["singles"]["gainers"][0]["change_usd"], "7.50");
}

/// The daily capture writes a day in autocommitted batches, so while the first capture of a
/// new day runs, the newest date holds only some entities' rows. The trends compare the
/// latest **stamped** (completely captured) day instead, so a request landing mid-capture never
/// reads — or memoises — a partial slice; once the capture is stamped (and the tick's epoch
/// bump lands) the new day is the latest.
#[tokio::test]
async fn a_partially_captured_day_is_never_the_latest() {
    use crate::catalog::capture_state::{CARD_CAPTURE, PRODUCT_CAPTURE, record_completed};

    let app = test_app().await;
    let db = &app.state.db;
    let a = insert_card(db, "a").await;
    let b = insert_card(db, "b").await;
    // Two complete days a week apart: `a` $10 -> $12, `b` $5 -> $4.
    for (id, then, now) in [(a, "10.00", "12.00"), (b, "5.00", "4.00")] {
        card_history(&app, id, 8, Some(then), None).await;
        card_history(&app, id, 1, Some(now), None).await;
    }
    let p = insert_product(db, "p", "Box", "tst", "Booster Box", Some("100.00")).await;
    let q = insert_product(db, "q", "Case", "tst", "Booster Case", Some("50.00")).await;
    for (id, then, now) in [(p, "100.00", "110.00"), (q, "50.00", "40.00")] {
        product_history(&app, id, 8, then).await;
        product_history(&app, id, 1, now).await;
    }
    record_completed(db, "mtg", CARD_CAPTURE, &day(1), 2).await;
    record_completed(db, "mtg", PRODUCT_CAPTURE, &day(1), 2).await;

    // Today's capture is half-way: only `a` and `p` have a row yet.
    card_history(&app, a, 0, Some("99.00"), None).await;
    product_history(&app, p, 0, "999.00").await;

    let (status, _, body) = send(&app, get("/api/games/mtg/trends?window=week")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let singles = &body["singles"];
    assert_eq!(
        singles["latest"],
        day(1),
        "the partial day is not the latest"
    );
    assert_eq!(singles["baseline"], day(8));
    assert_eq!(
        singles["market"]["priced"], 2,
        "the whole slice is compared"
    );
    assert_eq!(singles["market"]["total_now"], "16.00");
    let sealed = &body["sealed"];
    assert_eq!(sealed["latest"], day(1));
    assert_eq!(sealed["market"]["priced"], 2);
    assert_eq!(sealed["market"]["total_now"], "150.00");

    // The capture finishes and is stamped; the tick's bump turns the memo over.
    card_history(&app, b, 0, Some("1.00"), None).await;
    product_history(&app, q, 0, "1.00").await;
    record_completed(db, "mtg", CARD_CAPTURE, &day(0), 2).await;
    record_completed(db, "mtg", PRODUCT_CAPTURE, &day(0), 2).await;
    app.state.analytics_cache.bump_prices("mtg").await;
    let (_, _, body) = send(&app, get("/api/games/mtg/trends?window=week")).await;
    let singles = &body["singles"];
    assert_eq!(singles["latest"], day(0));
    assert_eq!(
        singles["baseline"],
        day(8),
        "the newest capture at or before a week back"
    );
    assert_eq!(singles["market"]["priced"], 2);
    assert_eq!(singles["market"]["total_now"], "100.00");
    assert_eq!(body["sealed"]["latest"], day(0));
    assert_eq!(body["sealed"]["market"]["total_now"], "1000.00");
}

/// Two guards drop a pair before it is compared, so it is absent from every list and every
/// count: an item released after the baseline (its baseline price was preorder pricing — the
/// printing's own date, else its set's; a product's own date) and an implausible pair (a
/// sub-dime price against one ≥ 500× it — an upstream placeholder, not a market move).
#[tokio::test]
async fn pre_release_baselines_and_implausible_pairs_are_not_compared() {
    use crate::test_support::insert_card_set;

    let app = test_app().await;
    let db = &app.state.db;
    insert_card_set(db, "new", "New Set", Some(&day(3))).await;
    let dated = |id: i32, released: Option<String>, set: Option<&'static str>| async move {
        let mut model: card::ActiveModel = card::Entity::find_by_id(id)
            .one(db)
            .await
            .unwrap()
            .unwrap()
            .into();
        model.released_at = Set(released);
        if let Some(set) = set {
            model.set_code = Set(set.to_string());
        }
        model.update(db).await.unwrap();
    };
    // `old` $10 -> $12 (no release date: compared). `fresh` released 3 days ago, $50 -> $10.
    // `inset` has no date of its own but sits in a set released 3 days ago, $40 -> $8.
    // `edge` released on the baseline itself, $20 -> $18 (compared). `mox` $0.03 -> $3,669.99.
    let old = insert_card(db, "old").await;
    let fresh = insert_card(db, "fresh").await;
    let inset = insert_card(db, "inset").await;
    let edge = insert_card(db, "edge").await;
    let mox = insert_card(db, "mox").await;
    dated(fresh, Some(day(3)), None).await;
    dated(inset, None, Some("new")).await;
    dated(edge, Some(day(8)), None).await;
    for (id, then, now) in [
        (old, "10.00", "12.00"),
        (fresh, "50.00", "10.00"),
        (inset, "40.00", "8.00"),
        (edge, "20.00", "18.00"),
        (mox, "0.03", "3669.99"),
    ] {
        card_history(&app, id, 8, Some(then), None).await;
        card_history(&app, id, 0, Some(now), None).await;
    }
    // A product released 3 days ago (preorder $200 -> $120) and one long out ($100 -> $110).
    let pre = insert_product(db, "pre", "New Box", "tst", "Booster Box", None).await;
    let mut model: crate::entities::product::ActiveModel =
        crate::entities::product::Entity::find_by_id(pre)
            .one(db)
            .await
            .unwrap()
            .unwrap()
            .into();
    model.released_at = Set(Some(day(3)));
    model.update(db).await.unwrap();
    let box_ = insert_product(db, "box", "Old Box", "tst", "Booster Box", None).await;
    for (id, then, now) in [(pre, "200.00", "120.00"), (box_, "100.00", "110.00")] {
        product_history(&app, id, 8, then).await;
        product_history(&app, id, 0, now).await;
    }

    let (status, _, body) = send(&app, get("/api/games/mtg/trends?window=week")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let singles = &body["singles"];
    assert_eq!(singles["baseline"], day(8));
    assert_eq!(ids(&singles["gainers"]), vec!["old"]);
    assert_eq!(ids(&singles["losers"]), vec!["edge"]);
    assert_eq!(ids(&singles["pct_gainers"]), vec!["old"]);
    assert_eq!(ids(&singles["pct_losers"]), vec!["edge"]);
    let market = &singles["market"];
    assert_eq!(market["priced"], 2, "{market}");
    assert_eq!(market["total_prev"], "30.00");
    assert_eq!(market["total_now"], "30.00");
    let sealed = &body["sealed"];
    assert_eq!(ids(&sealed["gainers"]), vec!["box"]);
    assert!(sealed["losers"].as_array().unwrap().is_empty(), "{sealed}");
    assert_eq!(sealed["market"]["priced"], 1);
}

/// Set (or clear) a product's own release date.
async fn date_product(app: &TestApp, id: i32, released: Option<String>) {
    let db = &app.state.db;
    let mut model: crate::entities::product::ActiveModel =
        crate::entities::product::Entity::find_by_id(id)
            .one(db)
            .await
            .unwrap()
            .unwrap()
            .into();
    model.released_at = Set(released);
    model.update(db).await.unwrap();
}

/// A product with no release date of its own takes its set's: undated in a set released after
/// the baseline, it is not compared; undated in a set long out, it is.
#[tokio::test]
async fn an_undated_product_falls_back_to_its_sets_release_date() {
    use crate::test_support::insert_card_set;

    let app = test_app().await;
    let db = &app.state.db;
    insert_card_set(db, "new", "New Set", Some(&day(3))).await;
    insert_card_set(db, "old", "Old Set", Some(&day(400))).await;
    // `pre` (undated, new set) preorder $200 -> $120; `box` (undated, old set) $100 -> $110.
    let pre = insert_product(db, "pre", "New Box", "new", "Booster Box", None).await;
    let box_ = insert_product(db, "box", "Old Box", "old", "Booster Box", None).await;
    for id in [pre, box_] {
        date_product(&app, id, None).await;
    }
    for (id, then, now) in [(pre, "200.00", "120.00"), (box_, "100.00", "110.00")] {
        product_history(&app, id, 8, then).await;
        product_history(&app, id, 0, now).await;
    }

    let (status, _, body) = send(&app, get("/api/games/mtg/trends?window=week")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let sealed = &body["sealed"];
    assert_eq!(sealed["baseline"], day(8));
    assert_eq!(ids(&sealed["gainers"]), vec!["box"]);
    assert!(sealed["losers"].as_array().unwrap().is_empty(), "{sealed}");
    assert_eq!(sealed["market"]["priced"], 1, "{sealed}");
    assert_eq!(sealed["market"]["total_prev"], "100.00");
}

/// When the latest capture moved nothing, `day` falls back to the previous capture against its
/// own predecessor — and the release guard follows the comparison to that earlier baseline: an
/// item released between the two baselines is not compared in the fallback.
#[tokio::test]
async fn the_day_fallback_guards_releases_against_its_own_baseline() {
    let app = test_app().await;
    let db = &app.state.db;
    // `a` $10 -> $14 -> $14. `fresh`, released on the first baseline (yesterday, after the
    // fallback's baseline), preorder $50 -> $10 -> $10. Today repeats yesterday: no movers.
    let a = insert_card(db, "a").await;
    let fresh = insert_card(db, "fresh").await;
    let mut model: card::ActiveModel = card::Entity::find_by_id(fresh)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into();
    model.released_at = Set(Some(day(1)));
    model.update(db).await.unwrap();
    for (id, prices) in [
        (a, [("10.00", 2), ("14.00", 1), ("14.00", 0)]),
        (fresh, [("50.00", 2), ("10.00", 1), ("10.00", 0)]),
    ] {
        for (usd, offset) in prices {
            card_history(&app, id, offset, Some(usd), None).await;
        }
    }

    let (status, _, body) = send(&app, get("/api/games/mtg/trends?window=day")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let singles = &body["singles"];
    assert_eq!(
        singles["as_of"],
        day(1),
        "the flat latest capture fell back"
    );
    assert_eq!(singles["baseline"], day(2));
    assert_eq!(ids(&singles["gainers"]), vec!["a"]);
    assert!(
        singles["losers"].as_array().unwrap().is_empty(),
        "{singles}"
    );
    assert_eq!(singles["market"]["priced"], 1, "{singles}");
    assert_eq!(singles["market"]["total_prev"], "10.00");
}
