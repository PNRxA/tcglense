//! The reprint statistics: `GET /api/games/{game}/stats/reprints` is a public,
//! shared-cacheable catalog read — the same for every visitor — folded once per price epoch.
//!
//! Drives the real router over the seeded dummy catalog (whose `dmo`/`dmr` sets exist for this
//! surface) for the wire shape, and over hand-built rows for the printing definition and the
//! epoch-keyed memo.

use sea_orm::{ActiveModelTrait, EntityTrait, Set};

use super::harness::*;
use crate::entities::{card, card_set};
use crate::test_support::{insert_card, insert_card_set};

fn names(list: &Value, side: &str) -> Vec<String> {
    list["top"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|row| row[side]["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn reprint_stats_are_public_shared_cacheable_and_read_the_seed() {
    let app = test_app_with_catalog().await;

    let (status, headers, body) = send(&app, get("/api/games/mtg/stats/reprints")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE),
        "the same for every visitor, so browser + CDN cacheable"
    );
    assert!(headers.contains_key("etag"));

    let most = &body["most_reprinted"];
    assert_eq!(
        names(most, "card"),
        [
            "Dummy Timeworn Idol",
            "Dummy Reprinted Relic",
            "Dummy Forgotten Tome"
        ]
    );
    let idol = &most["top"][0];
    assert_eq!(idol["printings"], 3);
    assert_eq!(idol["sets"], 2);
    assert_eq!(idol["first_printed"], "2003-10-03");
    assert_eq!(idol["last_printed"], "2025-11-14");
    assert_eq!(idol["card"]["set_code"], "dmr", "the newest printing");
    assert_eq!(idol["cheapest_usd"], "6.50");
    assert_eq!(most["reprinted"], 3);
    assert!(most["cards"].as_u64().unwrap() > 50, "{most}");

    let basics = &body["basic_lands"];
    assert_eq!(names(basics, "card"), ["Island", "Plains"]);
    assert_eq!(basics["cards"], 2);
    assert_eq!(basics["printings"], 4);

    let due = &body["due_for_reprint"];
    assert_eq!(due["min_price_usd"], "5.00");
    assert_eq!(
        names(due, "card"),
        ["Dummy Forgotten Tome", "Dummy Timeworn Idol"]
    );
    assert_eq!(due["top"][0]["last_printed"], "2003-10-03");
    assert_eq!(due["eligible"], 2);

    let never = &body["never_reprinted"];
    assert_eq!(never["top"][0]["card"]["name"], "Dummy Lone Monolith");
    assert_eq!(never["top"][0]["cheapest_usd"], "95.00");
    assert!(never["top"].as_array().unwrap().len() <= 25);
    assert!(never["eligible"].as_u64().unwrap() >= never["top"].as_array().unwrap().len() as u64);

    let reserved = &body["reserved_list"];
    assert_eq!(reserved["cards"], 1);
    assert_eq!(reserved["priced"], 1);
    assert_eq!(reserved["unpriced"], 0);
    assert_eq!(reserved["total_usd"], "0.75");
    assert_eq!(reserved["top"][0]["cheapest_usd"], "0.75");

    let gaps = &body["price_gaps"];
    assert_eq!(
        names(gaps, "low"),
        [
            "Dummy Reprinted Relic",
            "Dummy Timeworn Idol",
            "Dummy Forgotten Tome"
        ]
    );
    let idol_gap = &gaps["top"][1];
    assert_eq!(idol_gap["low_usd"], "6.50");
    assert_eq!(idol_gap["high_usd"], "22.00");
    assert_eq!(idol_gap["gap_usd"], "15.50");
    assert_eq!(idol_gap["ratio"], 3.38);
    assert_eq!(idol_gap["high"]["collector_number"], "4");
    assert_eq!(gaps["eligible"], 3);
    assert_eq!(gaps["implausible"], 0);

    // The memoised body: byte-identical on a second read.
    let (_, _, again) = send(&app, get("/api/games/mtg/stats/reprints")).await;
    assert_eq!(again, body);

    let (status, _, _) = send(&app, get("/api/games/nope/stats/reprints")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Insert a printing with the columns the fold reads.
async fn printing(
    app: &TestApp,
    external_id: &str,
    oracle: &str,
    set_code: &str,
    released: &str,
    usd: Option<&str>,
) -> i32 {
    let db = &app.state.db;
    let id = insert_card(db, external_id).await;
    let mut row: card::ActiveModel = card::Entity::find_by_id(id)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into();
    row.oracle_id = Set(Some(oracle.to_string()));
    row.name = Set(format!("Card {oracle}"));
    row.set_code = Set(set_code.to_string());
    row.released_at = Set(Some(released.to_string()));
    row.price_usd = Set(usd.map(str::to_string));
    row.update(db).await.unwrap();
    id
}

async fn update(app: &TestApp, id: i32, change: impl FnOnce(&mut card::ActiveModel)) {
    let db = &app.state.db;
    let mut row: card::ActiveModel = card::Entity::find_by_id(id)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into();
    change(&mut row);
    row.update(db).await.unwrap();
}

#[tokio::test]
async fn the_printing_definition_and_the_epoch_memo() {
    let app = test_app().await;
    insert_card_set(&app.state.db, "aaa", "Alpha Test", Some("1993-08-05")).await;

    let a1 = printing(&app, "a1", "a", "aaa", "1993-08-05", Some("40.00")).await;
    printing(&app, "a2", "a", "bbb", "1999-01-01", Some("8.00")).await;
    // A folded foil-★ variant of a1, a digital and an oversized row: none is a printing.
    let star = printing(&app, "a-star", "a", "aaa", "2024-01-01", Some("1.00")).await;
    update(&app, star, |row| row.folded_onto_id = Set(Some(a1))).await;
    let digital = printing(&app, "a-dig", "a", "ccc", "2024-01-01", Some("1.00")).await;
    update(&app, digital, |row| row.digital = Set(true)).await;
    let big = printing(&app, "a-big", "a", "ddd", "2024-01-01", Some("1.00")).await;
    update(&app, big, |row| row.oversized = Set(Some(true))).await;
    // An unpriced reserved card: counted, never $0.
    let rl = printing(&app, "rl", "rl", "aaa", "1993-08-05", None).await;
    update(&app, rl, |row| row.reserved = Set(Some(true))).await;

    // A token-layout card and a card in a memorabilia set, each with three widely priced
    // printings: counted, either would top most reprinted and the price gaps.
    for (n, (set, usd)) in [("t1", "1.00"), ("t2", "500.00"), ("t3", "900.00")]
        .into_iter()
        .enumerate()
    {
        let id = printing(
            &app,
            &format!("tok{n}"),
            "tok",
            set,
            "2020-01-01",
            Some(usd),
        )
        .await;
        update(&app, id, |row| row.layout = Set(Some("token".into()))).await;
    }
    let mem = insert_card_set(&app.state.db, "mem", "Memorabilia", Some("1994-01-01")).await;
    let mut mem_set: card_set::ActiveModel = card_set::Entity::find_by_id(mem)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap()
        .into();
    mem_set.set_type = Set(Some("memorabilia".into()));
    mem_set.update(&app.state.db).await.unwrap();
    for (n, usd) in ["2.00", "700.00", "800.00"].into_iter().enumerate() {
        printing(
            &app,
            &format!("mem{n}"),
            "memo",
            "mem",
            "1994-01-01",
            Some(usd),
        )
        .await;
    }

    let (status, _, body) = send(&app, get("/api/games/mtg/stats/reprints")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let text = serde_json::to_string(&body).unwrap();
    assert!(
        !text.contains("Card tok"),
        "no token-layout printing: {body}"
    );
    assert!(
        !text.contains("Card memo"),
        "no memorabilia printing: {body}"
    );
    // Totals count "a" (two printings) and "rl" (one) only.
    assert_eq!(body["most_reprinted"]["cards"], 2, "{body}");
    assert_eq!(body["most_reprinted"]["reprinted"], 1);
    assert_eq!(body["most_reprinted"]["printings"], 3);
    assert_eq!(body["price_gaps"]["eligible"], 1);
    assert_eq!(body["price_gaps"]["implausible"], 0);
    let top = &body["most_reprinted"]["top"][0];
    assert_eq!(top["printings"], 2, "{body}");
    assert_eq!(top["last_printed"], "1999-01-01");
    assert_eq!(top["cheapest_usd"], "8.00");
    assert_eq!(body["due_for_reprint"]["top"][0]["card"]["id"], "a2");
    assert_eq!(body["price_gaps"]["top"][0]["gap_usd"], "32.00");
    let reserved = &body["reserved_list"];
    assert_eq!(reserved["cards"], 1);
    assert_eq!(reserved["unpriced"], 1);
    assert_eq!(reserved["total_usd"], "0.00");
    assert!(reserved["top"].as_array().unwrap().is_empty());

    // A price written without an epoch bump is not seen (the memo answers) ...
    update(&app, a1, |row| row.price_usd = Set(Some("100.00".into()))).await;
    let (_, _, cached) = send(&app, get("/api/games/mtg/stats/reprints")).await;
    assert_eq!(cached, body, "same epoch: the memoised body");

    // ... and a bumped epoch (what the sync tick does) refolds.
    app.state.analytics_cache.bump_prices("mtg").await;
    let (_, _, fresh) = send(&app, get("/api/games/mtg/stats/reprints")).await;
    assert_eq!(fresh["price_gaps"]["top"][0]["gap_usd"], "92.00");
}

#[tokio::test]
async fn an_empty_catalog_is_a_well_formed_200() {
    let app = test_app().await;
    let (status, _, body) = send(&app, get("/api/games/mtg/stats/reprints")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["most_reprinted"]["cards"], 0);
    assert!(body["most_reprinted"]["top"].as_array().unwrap().is_empty());
    assert_eq!(body["reserved_list"]["total_usd"], "0.00");
    assert!(body["price_gaps"]["top"].as_array().unwrap().is_empty());
}
