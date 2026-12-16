//! The precon catalog stats: `GET /api/games/{game}/stats/precons` is a public,
//! shared-cacheable catalog read — the same for every visitor — over the precon browse's own
//! population, memoised per price epoch and precon rebuild.
//!
//! Drives the real router: over the seeded dummy catalog for the wire shape and the agreement
//! with the browse, and over the "what can I build" fixture (`buildable_precons::seed_buildable`,
//! every number known) for exact values — the fold by card, basic lands and the sideboard left
//! out, unknown ≠ zero in the MSRP comparison — and the memo.

use sea_orm::{ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter};

use super::buildable_precons::{ALPHA, BRAVO, SOL_A, insert_precon, seed_buildable};
use super::harness::*;
use crate::entities::{card, precon_deck};
use crate::test_support::{insert_product, set_product_msrp};

const URL: &str = "/api/games/mtg/stats/precons";

#[tokio::test]
async fn precon_stats_are_public_shared_cacheable_and_agree_with_the_browse_over_the_seed() {
    let app = test_app_with_catalog().await;

    let (status, headers, body) = send(&app, get(URL)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE),
        "the same for every visitor, so browser + CDN cacheable"
    );
    assert!(headers.contains_key("etag"));

    // The population is the browse's: the same count, nothing filtered.
    let (_, _, browse) = send(&app, get("/api/games/mtg/precons")).await;
    let deck_count = body["deck_count"].as_u64().unwrap();
    assert_eq!(deck_count, browse["total"].as_u64().unwrap());
    assert!(deck_count >= 5);

    let sum = |list: &Value, field: &str| -> u64 {
        list.as_array()
            .unwrap()
            .iter()
            .map(|row| row[field].as_u64().unwrap())
            .sum()
    };
    // Every deck is in one year row, one type, one colour identity (or the unknown count) and
    // one value bucket.
    assert_eq!(sum(&body["by_year"], "deck_count"), deck_count);
    assert_eq!(sum(&body["by_type"], "count"), deck_count);
    let colours = body["by_color_identity"].as_array().unwrap();
    assert_eq!(colours.len(), 32);
    assert_eq!(colours[0]["color_identity"], json!([]));
    assert_eq!(
        colours[31]["color_identity"],
        json!(["W", "U", "B", "R", "G"])
    );
    assert_eq!(
        sum(&body["by_color_identity"], "count") + body["color_identity_unknown"].as_u64().unwrap(),
        deck_count
    );
    let years: Vec<&Value> = body["by_year"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["year"])
        .collect();
    assert_eq!(years, [&json!(2019), &json!(2023), &json!(2024)]);
    for row in body["by_year"].as_array().unwrap() {
        assert_eq!(
            sum(&row["by_type"], "count"),
            row["deck_count"].as_u64().unwrap()
        );
    }

    let value = &body["value"];
    assert_eq!(
        [
            "compared",
            "no_product",
            "shared_product",
            "no_msrp",
            "unpriced"
        ]
        .iter()
        .map(|k| value[*k].as_u64().unwrap())
        .sum::<u64>(),
        deck_count,
        "{value}"
    );
    // The seed links two decks to products with an MSRP: one worth more, one less.
    assert_eq!(value["compared"], 2, "{value}");
    assert_eq!(
        (value["above_msrp"].as_u64(), value["below_msrp"].as_u64()),
        (Some(1), Some(1))
    );
    assert_eq!(
        value["top_above"][0]["precon"]["slug"],
        "dummy-universe-commander-dmu"
    );
    assert_eq!(value["top_above"][0]["msrp_usd"], "19.99");
    assert_eq!(
        value["top_above"][0]["value_usd"], value["top_above"][0]["precon"]["price_usd"],
        "the value is the tile's own estimate"
    );
    assert_eq!(
        value["top_below"][0]["precon"]["slug"],
        "dummy-dandan-deck-sld"
    );
    assert!(
        value["top_below"][0]["difference_usd"]
            .as_str()
            .unwrap()
            .starts_with('-')
    );

    // The seed's starter and Jumpstart themes share their non-basic cards.
    let staples = body["staples"].as_array().unwrap();
    assert!(!staples.is_empty(), "{body}");
    assert!(staples.iter().all(|s| s["decks"].as_u64().unwrap() >= 2));
    assert!(staples[0]["card"]["name"].is_string());
    assert_eq!(body["staple_min_decks"], 2);
    assert!(!body["valuable_cards"].as_array().unwrap().is_empty());

    // Signed in or not, the same bytes.
    let (token, _) = register(
        &app,
        "precon-stats@example.com",
        "correct-horse-battery-staple",
    )
    .await;
    let (status, headers, authed) = send(&app, get_with_bearer(URL, &token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(authed, body, "no per-user field");
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE)
    );

    let (status, _, _) = send(&app, get("/api/games/zzz/stats/precons")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Link the fixture's precon `slug` to a fresh product (with `msrp` when given); its row id.
async fn link_product(app: &TestApp, slug: &str, external_id: &str, msrp: Option<&str>) -> i32 {
    let db = &app.state.db;
    let product_id =
        insert_product(db, external_id, &format!("{slug} box"), "bld", "deck", None).await;
    if let Some(msrp) = msrp {
        set_product_msrp(db, external_id, msrp).await;
    }
    link_deck(app, slug, product_id).await;
    product_id
}

/// Point the fixture's precon `slug` at the product row `product_id`.
async fn link_deck(app: &TestApp, slug: &str, product_id: i32) {
    let db = &app.state.db;
    let deck = precon_deck::Entity::find()
        .filter(precon_deck::Column::Slug.eq(slug))
        .one(db)
        .await
        .unwrap()
        .expect("fixture precon");
    precon_deck::ActiveModel {
        id: Set(deck.id),
        product_id: Set(Some(product_id)),
        ..Default::default()
    }
    .update(db)
    .await
    .expect("link product");
}

#[tokio::test]
async fn exact_values_fold_by_card_leave_out_basics_and_the_sideboard_and_count_unknowns() {
    let app = test_app().await;
    let db = &app.state.db;
    seed_buildable(db).await;
    let crypt = card::Entity::find()
        .filter(card::Column::ExternalId.eq("bld-crypt"))
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .id;
    // A deck whose only card is on its sideboard: never part of what it "runs".
    insert_precon(
        db,
        "delta-side-bld",
        "Delta Side",
        "Jumpstart",
        &[("side", crypt, 1, true)],
    )
    .await;
    link_product(&app, ALPHA, "910001", Some("149.99")).await;
    link_product(&app, BRAVO, "910002", None).await;
    link_product(&app, "delta-side-bld", "910003", Some("29.99")).await;
    crate::catalog::precon_values::refresh_precon_values(db)
        .await
        .expect("price the decks");

    let (status, _, body) = send(&app, get(URL)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["deck_count"], 4);
    assert_eq!(
        body["staple_basis"], 3,
        "the sideboard-only deck runs nothing"
    );

    // Sol Ring: two printings in Alpha (one foil) and one in Bravo = 2 decks, 3 copies, shown
    // as the printing run most. Command Tower: Alpha's main + Bravo (its 5 sideboard copies
    // never count). Forest and Wastes are basic lands; Mana Crypt is in one deck proper only
    // (Delta's sideboard copy doesn't make it two).
    let staples: Vec<(String, u64, u64)> = body["staples"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["card"]["name"].as_str().unwrap().to_string(),
                s["decks"].as_u64().unwrap(),
                s["copies"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        staples,
        [
            ("Command Tower".to_string(), 2, 2),
            ("Sol Ring".to_string(), 2, 3)
        ]
    );
    assert_eq!(body["staples"][1]["card"]["id"], SOL_A);
    assert_eq!(body["staples"][0]["share"], 0.6667);

    // The priciest printing-finish: Alpha's foil commander, at its foil price, in one deck.
    let top = &body["valuable_cards"][0];
    assert_eq!(top["card"]["id"], "bld-crypt");
    assert_eq!(top["foil"], true);
    assert_eq!(top["price_usd"], "180.00");
    assert_eq!(top["precon_count"], 1);
    assert_eq!(top["precons"][0]["slug"], ALPHA);
    let sol = body["valuable_cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["card"]["id"] == SOL_A)
        .expect("Sol Ring A is priced");
    assert_eq!(sol["precon_count"], 2);
    assert!(
        body["valuable_cards"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["card"]["id"] != "bld-odd"),
        "an unpriced card is no $0 entry"
    );

    // Alpha: 180 + 1.50 + 5.00 + 10 × 0.10 + 2 × 0.25 + 0.40 = 188.40 against 149.99.
    let value = &body["value"];
    assert_eq!(value["compared"], 1);
    assert_eq!(value["above_msrp"], 1);
    assert_eq!(value["no_msrp"], 1, "Bravo's product has none");
    assert_eq!(value["no_product"], 1, "Charlie links none");
    assert_eq!(value["shared_product"], 0);
    assert_eq!(
        value["unpriced"], 1,
        "Delta has no value — unknown, never $0"
    );
    assert_eq!(value["median_ratio"], 1.2561);
    let row = &value["top_above"][0];
    assert_eq!(row["precon"]["slug"], ALPHA);
    assert_eq!(row["product_id"], "910001");
    assert_eq!(row["value_usd"], "188.40");
    assert_eq!(row["msrp_usd"], "149.99");
    assert_eq!(row["difference_usd"], "38.41");
    assert_eq!(row["ratio"], 1.2561);
    assert!(value["top_below"].as_array().unwrap().is_empty());

    // The fixture's decks are all 2026 Commander/Starter/Jumpstart decks.
    assert_eq!(body["by_year"][0]["year"], 2026);
    assert_eq!(body["by_year"][0]["priced"], 3);
}

#[tokio::test]
async fn a_product_two_decks_share_is_compared_for_neither() {
    let app = test_app().await;
    let db = &app.state.db;
    seed_buildable(db).await;
    // One box shipping two decks: its MSRP is the whole box's, not either deck's.
    let product = link_product(&app, ALPHA, "910001", Some("149.99")).await;
    link_deck(&app, BRAVO, product).await;
    crate::catalog::precon_values::refresh_precon_values(db)
        .await
        .expect("price the decks");

    let (status, _, body) = send(&app, get(URL)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let value = &body["value"];
    assert_eq!(value["shared_product"], 2, "{value}");
    assert_eq!(value["compared"], 0);
    assert_eq!(value["median_ratio"], Value::Null);
    assert!(value["top_above"].as_array().unwrap().is_empty());
    assert!(value["top_below"].as_array().unwrap().is_empty());
    assert_eq!(
        [
            "compared",
            "no_product",
            "shared_product",
            "no_msrp",
            "unpriced"
        ]
        .iter()
        .map(|k| value[*k].as_u64().unwrap())
        .sum::<u64>(),
        body["deck_count"].as_u64().unwrap()
    );
}

#[tokio::test]
async fn the_stats_are_memoised_until_the_price_epoch_or_the_precon_catalog_moves() {
    let app = test_app().await;
    let db = &app.state.db;
    seed_buildable(db).await;
    crate::catalog::precon_values::refresh_precon_values(db)
        .await
        .unwrap();
    let (_, _, first) = send(&app, get(URL)).await;
    let price = |body: &Value| body["valuable_cards"][0]["price_usd"].clone();
    assert_eq!(price(&first), "180.00");

    // A price written without an epoch bump is not seen: the memo answers.
    let crypt = card::Entity::find()
        .filter(card::Column::ExternalId.eq("bld-crypt"))
        .one(db)
        .await
        .unwrap()
        .unwrap();
    card::ActiveModel {
        id: Set(crypt.id),
        price_usd_foil: Set(Some("250.00".to_string())),
        ..Default::default()
    }
    .update(db)
    .await
    .unwrap();
    let (_, _, cached) = send(&app, get(URL)).await;
    assert_eq!(cached, first, "same epoch, same catalog: the memoised body");

    // A bumped epoch (what every price-writing pass does) recomputes.
    app.state.analytics_cache.bump_prices("mtg").await;
    let (_, _, bumped) = send(&app, get(URL)).await;
    assert_eq!(price(&bumped), "250.00");

    // A precon rebuild (a new MAX id) recomputes too, without an epoch bump.
    insert_precon(db, "echo-bld", "Echo", "Jumpstart", &[]).await;
    let (_, _, rebuilt) = send(&app, get(URL)).await;
    assert_eq!(rebuilt["deck_count"], 4);
}
