//! The catalog almanac: `GET /api/games/{game}/stats/{timeline,records,color-pie}` are public,
//! shared-cacheable catalog reads — the same for every visitor — computed once per catalog
//! epoch into a memo.
//!
//! Drives the real router: over the seeded dummy catalog for the wire shape, and over a
//! hand-built fixture for the counting rules (two units, the one eligibility seam, the joke-set
//! carve-out, the as-of date, `available: false`) and the epoch-keyed memo.

use chrono::{DateTime, Utc};
use sea_orm::{ActiveModelTrait, ActiveValue::NotSet, Set};

use super::harness::*;
use crate::entities::{card, card_set};
use crate::test_support::{card_model, card_set_model};

const PATHS: [&str; 4] = ["timeline", "records", "color-pie", "function-tags"];

fn record<'a>(body: &'a Value, key: &str) -> &'a Value {
    body["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == key)
        .unwrap_or_else(|| panic!("record {key} in {body}"))
}

#[tokio::test]
async fn the_almanac_is_public_shared_cacheable_and_well_formed_over_the_seed() {
    let app = test_app_with_catalog().await;
    let mut bodies = Vec::new();
    for path in PATHS {
        let (status, headers, body) =
            send(&app, get(&format!("/api/games/mtg/stats/{path}"))).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert_eq!(
            cache_control(&headers),
            Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE),
            "{path}: the same for every visitor, so browser + CDN cacheable"
        );
        assert!(headers.contains_key("etag"), "{path}");
        let method = &body["method"];
        assert!(
            method["printings"].as_u64().unwrap() > 0,
            "{path}: {method}"
        );
        assert!(
            method["excluded"]["layout"].as_u64().unwrap() > 0,
            "the seeded tokens are not cards: {method}"
        );
        assert!(
            method["as_of"].is_string(),
            "the seed stamps its sync: {method}"
        );
        bodies.push(body);
    }

    let timeline = &bodies[0];
    let years = timeline["years"].as_array().unwrap();
    assert!(years.iter().any(|y| y["year"] == 2024), "{timeline}");
    assert!(
        years
            .windows(2)
            .all(|w| w[0]["year"].as_i64() < w[1]["year"].as_i64()),
        "oldest first"
    );
    let y2024 = years.iter().find(|y| y["year"] == 2024).unwrap();
    assert!(y2024["new_cards"].as_u64().unwrap() > 0);
    assert!(y2024["avg_mana_value"].is_f64());
    assert!(y2024["creatures_averaged"].as_u64().unwrap() > 0, "{y2024}");
    assert!(!y2024["top_keywords"].as_array().unwrap().is_empty());
    // The reprinted relic's second printing is a 2024 reprint, never a 2024 new card twice.
    assert!(y2024["reprint_printings"].as_u64().unwrap() >= 1);
    assert!(!timeline["keyword_trends"].as_array().unwrap().is_empty());
    for trend in timeline["keyword_trends"].as_array().unwrap() {
        assert_eq!(trend["by_year"].as_array().unwrap().len(), years.len());
    }

    let records = &bodies[1];
    let rulings = record(records, "most_rulings");
    assert_eq!(
        rulings["entries"][0]["card"]["name"],
        "Dummy Reprinted Relic"
    );
    assert_eq!(rulings["entries"][0]["value"], 3.0);
    let printings = record(records, "most_printings");
    // The reprint watch's idol: three printings across its two sets.
    assert_eq!(
        printings["entries"][0]["card"]["name"],
        "Dummy Timeworn Idol"
    );
    assert_eq!(printings["entries"][0]["value"], 3.0);
    for record in records["records"].as_array().unwrap() {
        let entries = record["entries"].as_array().unwrap();
        assert!(!entries.is_empty() && entries.len() <= 5, "{record}");
        assert!(entries[0]["card"]["id"].is_string());
    }

    let pie = &bodies[2];
    assert_eq!(pie["available"], true);
    let ramp = pie["tags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["slug"] == "ramp")
        .expect("the seed tags ramp");
    assert_eq!(ramp["cards"], 3, "{ramp}");
    assert!(
        pie["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["slug"] == "sweeper"),
        "the seed's spelling of board-wipe lands"
    );
    assert!(
        pie["missing_tags"]
            .as_array()
            .unwrap()
            .contains(&json!("tutor"))
    );
    assert!(pie["totals"]["white"].as_u64().unwrap() > 0);

    // The whole vocabulary over the counted cards: the seed's seven tags on seven cards.
    let tags = &bodies[3];
    assert_eq!(tags["available"], true);
    assert_eq!(tags["total_tags"], 7);
    assert_eq!(tags["tagged_cards"], 7);
    assert_eq!(tags["cards"], tags["method"]["cards"]);
    let top: Vec<(&str, u64)> = tags["top"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["slug"].as_str().unwrap(), t["cards"].as_u64().unwrap()))
        .collect();
    assert_eq!(top[0], ("ramp", 3), "{top:?}");
    assert_eq!(
        top[1..3],
        [("mana-rock", 2), ("removal", 2)],
        "ties by slug"
    );
    assert_eq!(tags["top"][1]["label"], "mana rock");
    let trend = &tags["trends"][0];
    assert_eq!(
        trend["by_year"].as_array().unwrap().len(),
        tags["years"].as_array().unwrap().len()
    );
    assert_eq!(trend["by_rarity"].as_array().unwrap().len(), 4);
    assert_eq!(trend["by_type"].as_array().unwrap().len(), 8);
}

#[tokio::test]
async fn an_unknown_game_is_a_404() {
    let app = test_app().await;
    for path in PATHS {
        let (status, _, _) = send(&app, get(&format!("/api/games/nope/stats/{path}"))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

async fn insert_set(app: &TestApp, code: &str, set_type: &str, released: &str) {
    card_set::ActiveModel {
        id: NotSet,
        set_type: Set(Some(set_type.into())),
        released_at: Set(Some(released.into())),
        ..card_set_model(code).into()
    }
    .insert(&app.state.db)
    .await
    .expect("insert set");
}

async fn insert(app: &TestApp, model: card::Model) {
    card::ActiveModel::from(model)
        .insert(&app.state.db)
        .await
        .expect("insert card");
}

fn printing(id: i32, oracle: &str, set: &str, released: &str) -> card::Model {
    card::Model {
        oracle_id: Some(oracle.into()),
        set_code: set.into(),
        released_at: Some(released.into()),
        type_line: Some("Instant".into()),
        colors: Some("R".into()),
        cmc: Some(1.0),
        reprint: Some(false),
        ..card_model(id)
    }
}

/// The counting rules over exact fixtures, and the memo turning over only on an epoch bump.
#[tokio::test]
async fn the_almanac_counts_by_one_seam_and_is_memoised_per_epoch() {
    use crate::catalog::ingest_state::{StateFields, put};

    let app = test_app().await;
    let db = &app.state.db;
    // The card data was refreshed on 2026-03-01: the as-of date.
    let finished: DateTime<Utc> = "2026-03-01T12:00:00Z".parse().unwrap();
    put(
        db,
        StateFields {
            game: "mtg",
            dataset: crate::scryfall::DATASET,
            status: "complete",
            source_updated_at: None,
            detail: "",
            sets_imported: 0,
            cards_imported: 0,
            started_at: finished,
            finished_at: Some(finished),
        },
    )
    .await
    .unwrap();
    insert_set(&app, "lea", "core", "1993-08-05").await;
    insert_set(&app, "m10", "core", "2009-07-17").await;
    insert_set(&app, "new", "expansion", "2026-02-01").await;
    insert_set(&app, "soon", "expansion", "2026-06-01").await;
    insert_set(&app, "unh", "funny", "2004-11-19").await;

    // Bolt: 1993, reprinted 2009 — one card, attributed to 1993.
    insert(
        &app,
        card::Model {
            name: "Lightning Bolt".into(),
            ..printing(1, "bolt", "lea", "1993-08-05")
        },
    )
    .await;
    insert(
        &app,
        card::Model {
            name: "Lightning Bolt".into(),
            reprint: Some(true),
            ..printing(2, "bolt", "m10", "2009-07-17")
        },
    )
    .await;
    // A colossus printed once, and its folded foil-★ twin (not a printing of its own).
    let colossus = card::Model {
        name: "Colossus".into(),
        type_line: Some("Artifact Creature — Golem".into()),
        colors: None,
        cmc: Some(11.0),
        power: Some("15".into()),
        toughness: Some("15".into()),
        keywords: Some("Trample".into()),
        ..printing(3, "colossus", "new", "2026-02-01")
    };
    insert(&app, colossus.clone()).await;
    insert(
        &app,
        card::Model {
            id: 4,
            external_id: "ext-star".into(),
            collector_number: "3★".into(),
            folded_onto_id: Some(3),
            ..colossus.clone()
        },
    )
    .await;
    // Not yet released on the as-of date, a token, and a joke card.
    insert(&app, printing(5, "later", "soon", "2026-06-01")).await;
    insert(
        &app,
        card::Model {
            layout: Some("token".into()),
            ..printing(6, "token", "new", "2026-02-01")
        },
    )
    .await;
    insert(
        &app,
        card::Model {
            name: "Gleemax".into(),
            cmc: Some(1_000_000.0),
            ..printing(7, "gleemax", "unh", "2004-11-19")
        },
    )
    .await;

    let (status, _, timeline) = send(&app, get("/api/games/mtg/stats/timeline")).await;
    assert_eq!(status, StatusCode::OK, "{timeline}");
    let method = &timeline["method"];
    assert_eq!(method["as_of"], "2026-03-01");
    assert_eq!(method["printings"], 4, "{method}");
    assert_eq!(
        method["cards"], 2,
        "bolt + colossus; the joke card is no design"
    );
    assert_eq!(method["excluded"]["folded_variants"], 1);
    assert_eq!(method["excluded"]["future"], 1);
    assert_eq!(method["excluded"]["layout"], 1);
    assert_eq!(timeline["partial_year"], 2026);
    let years: Vec<i64> = timeline["years"]
        .as_array()
        .unwrap()
        .iter()
        .map(|y| y["year"].as_i64().unwrap())
        .collect();
    assert_eq!(
        years,
        vec![1993, 2004, 2009, 2026],
        "the future set is not released"
    );
    let year = |y: i64| {
        timeline["years"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["year"] == y)
            .unwrap()
            .clone()
    };
    assert_eq!(year(1993)["new_cards"], 1);
    assert_eq!(year(2009)["printings"], 1);
    assert_eq!(year(2009)["reprint_printings"], 1);
    assert_eq!(
        year(2009)["new_cards"],
        0,
        "a reprint never counts as a new card"
    );
    assert_eq!(
        year(2004)["printings"],
        1,
        "the joke printing is a printing"
    );
    assert_eq!(year(2004)["new_cards"], 0);
    assert!(
        year(2004)["avg_mana_value"].is_null(),
        "nothing averaged is null, not 0"
    );
    assert_eq!(year(2026)["avg_power"], 15.0);
    assert_eq!(year(2026)["colors"]["colorless"], 1);
    assert_eq!(year(2026)["sets_released"], 1);

    let (_, _, records) = send(&app, get("/api/games/mtg/stats/records")).await;
    let mv = record(&records, "highest_mana_value");
    assert_eq!(
        mv["entries"][0]["card"]["name"], "Colossus",
        "Gleemax is a joke card"
    );
    assert_eq!(mv["entries"][0]["value"], 11.0);
    assert_eq!(
        record(&records, "most_printings")["entries"][0]["card"]["id"],
        "ext-2",
        "the newest printing represents the card"
    );
    let oldest = record(&records, "oldest_never_reprinted");
    assert_eq!(oldest["entries"][0]["value"], 2026.0);
    assert_eq!(oldest["entries"][0]["detail"], "2026-02-01");
    assert!(
        records["unavailable"]
            .as_array()
            .unwrap()
            .contains(&json!("most_rulings")),
        "no rulings imported: unavailable, not zero"
    );

    let (_, _, pie) = send(&app, get("/api/games/mtg/stats/color-pie")).await;
    assert_eq!(
        pie["available"], false,
        "no tags imported: unknown, not zero"
    );
    assert!(pie["tags"].as_array().unwrap().is_empty());
    let (_, _, tags) = send(&app, get("/api/games/mtg/stats/function-tags")).await;
    assert_eq!(tags["available"], false, "{tags}");
    assert_eq!(tags["total_tags"], 0);
    assert!(tags["top"].as_array().unwrap().is_empty());
    assert_eq!(tags["cards"], 2);

    // A card written without an epoch bump is not seen (the memo answers) ...
    insert(&app, printing(8, "shock", "new", "2026-02-01")).await;
    let (_, _, cached) = send(&app, get("/api/games/mtg/stats/timeline")).await;
    assert_eq!(cached, timeline, "same epoch: the memoised body");
    // ... and the bump every sync tick ends with recomputes.
    app.state.analytics_cache.bump_prices("mtg").await;
    let (_, _, fresh) = send(&app, get("/api/games/mtg/stats/timeline")).await;
    assert_eq!(fresh["method"]["printings"], 5);
}

/// The dummy boot seeds *after* `/api/ready` answers, so a catalog read can land mid-seed and
/// memoise a partial catalog (cards in, tags and the ingest stamp not yet). The seed path ends
/// with the same epoch bump a sync tick does, so the next read recomputes over the whole seed
/// — before the fix, the pre-seed answer was served until the TTL.
#[tokio::test]
async fn a_memo_filled_before_the_dummy_seed_turns_over_when_it_finishes() {
    let app = test_app().await;
    let (_, _, early) = send(&app, get("/api/games/mtg/stats/function-tags")).await;
    assert_eq!(early["available"], false, "{early}");
    assert!(early["method"]["as_of"].is_null());
    let (_, _, trends) = send(&app, get("/api/games/mtg/trends")).await;
    assert!(trends["singles"]["latest"].is_null());

    crate::tasks::seed_dummy_catalog(&app.state).await;

    let (_, _, seeded) = send(&app, get("/api/games/mtg/stats/function-tags")).await;
    assert_eq!(seeded["available"], true, "{seeded}");
    assert!(seeded["method"]["as_of"].is_string());
    assert!(seeded["method"]["printings"].as_u64().unwrap() > 0);
    let (_, _, trends) = send(&app, get("/api/games/mtg/trends")).await;
    assert!(
        trends["singles"]["latest"].is_string(),
        "the trends memo turns over too"
    );
}
