//! The public Comprehensive Rules reads (`/api/games/{game}/rules`, `/rules/{number}`):
//! served without auth, shared-cacheable and `ETag`-validated like the keyword glossary,
//! carrying the effective date and attribution on every answer, one `404` for anything
//! unknown and a `422` for an over-long search. Drives the real router in-process; the
//! parser and the search ranking are asserted in `crate::catalog::rules`.

use super::harness::*;
use crate::handlers::cache::PUBLIC_CATALOG_CACHE;

fn assert_attributed(body: &Value) {
    assert_eq!(
        body["effective_date"],
        crate::catalog::rules::mtg::VENDORED_EFFECTIVE_DATE
    );
    assert_eq!(
        body["source"]["name"],
        "Magic: The Gathering Comprehensive Rules"
    );
    assert_eq!(body["source"]["publisher"], "Wizards of the Coast");
    assert_eq!(body["source"]["url"], "https://magic.wizards.com/en/rules");
}

#[tokio::test]
async fn contents_are_public_shared_cacheable_and_attributed() {
    let app = test_app().await;
    let (status, headers, body) = send(&app, get("/api/games/mtg/rules")).await;
    assert_eq!(status, StatusCode::OK);
    // The same posture the keyword glossary has.
    let (_, keyword_headers, _) = send(&app, get("/api/games/mtg/keywords")).await;
    assert_eq!(cache_control(&headers), Some(PUBLIC_CATALOG_CACHE));
    assert_eq!(cache_control(&headers), cache_control(&keyword_headers));
    assert!(headers.contains_key("etag"), "should carry an ETag");

    assert_attributed(&body);
    let sections = body["sections"].as_array().expect("sections");
    assert_eq!(sections.len(), 9);
    assert_eq!(sections[0]["number"], "1");
    assert_eq!(sections[0]["rules"][0]["number"], "100");
    assert_eq!(sections[0]["rules"][0]["text"], "General");
    // No query: no search, but the fields are there (one wire shape).
    assert_eq!(body["query"], Value::Null);
    assert_eq!(body["total"], Value::Null);
    assert_eq!(body["data"], json!([]));
    // A blank query is no query.
    let (_, _, blank) = send(&app, get("/api/games/mtg/rules?q=%20%20")).await;
    assert_eq!(blank["total"], Value::Null);
}

#[tokio::test]
async fn search_answers_headings_first_with_the_contents_alongside() {
    let app = test_app().await;
    let (status, _, body) = send(
        &app,
        get("/api/games/mtg/rules?q=state-based%20actions&limit=3"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_attributed(&body);
    assert_eq!(body["sections"].as_array().unwrap().len(), 9);
    assert_eq!(body["query"], "state-based actions");
    assert!(body["total"].as_u64().unwrap() > 3);
    let hits = body["data"].as_array().unwrap();
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[0]["number"], "704");
    assert_eq!(hits[0]["kind"], "rule");
    assert_eq!(hits[0]["heading"], true);
    assert_eq!(hits[0]["term"], Value::Null);
    assert_eq!(hits[0]["ancestors"][0]["number"], "7");
    // The glossary's own term is a hit too, with no number.
    assert_eq!(hits[1]["number"], Value::Null);
    assert_eq!(hits[1]["term"], "State-Based Actions");
    assert_eq!(hits[1]["kind"], "glossary");

    // A huge limit is clamped, not refused.
    let (status, _, body) = send(&app, get("/api/games/mtg/rules?q=creature&limit=100000")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"].as_array().unwrap().len(), 50);
}

#[tokio::test]
async fn lookup_answers_the_rule_with_its_parents() {
    let app = test_app().await;
    let (status, headers, body) = send(&app, get("/api/games/mtg/rules/702.19b")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cache_control(&headers), Some(PUBLIC_CATALOG_CACHE));
    assert_attributed(&body);
    assert_eq!(body["rule"]["number"], "702.19b");
    assert_eq!(body["rule"]["kind"], "sub_subrule");
    let chain: Vec<&str> = body["ancestors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["number"].as_str().unwrap())
        .collect();
    assert_eq!(chain, ["7", "702", "702.19"]);
    assert_eq!(body["previous"], "702.19a");
    assert_eq!(body["next"], "702.19c");
    assert_eq!(body["descendants_omitted"], false);

    // Spelling tolerance: an upper-case letter and a trailing dot.
    let (status, _, body) = send(&app, get("/api/games/mtg/rules/702.19B.")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["rule"]["number"], "702.19b");

    // A big rule answers its headings, flagged.
    let (_, _, body) = send(&app, get("/api/games/mtg/rules/702")).await;
    assert_eq!(body["descendants_omitted"], true);
    assert!(body["children"].as_array().unwrap().len() > 150);
}

#[tokio::test]
async fn unknowns_are_one_no_store_404() {
    let app = test_app().await;
    for uri in [
        "/api/games/mtg/rules/999.9",
        "/api/games/mtg/rules/702.19zz",
        "/api/games/mtg/rules/trample",
        "/api/games/nope/rules",
        "/api/games/nope/rules/702.19",
    ] {
        let (status, headers, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{uri}");
    }
}

#[tokio::test]
async fn an_overlong_search_is_a_422() {
    let app = test_app().await;
    let long = "a".repeat(201);
    let (status, headers, _) = send(&app, get(&format!("/api/games/mtg/rules?q={long}"))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(cache_control(&headers), Some("no-store"));
    let wordy = vec!["a"; 33].join("%20");
    let (status, _, _) = send(&app, get(&format!("/api/games/mtg/rules?q={wordy}"))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn keywords_carry_their_rule_number() {
    let app = test_app().await;
    let (_, _, body) = send(&app, get("/api/games/mtg/keywords")).await;
    let entries = body["data"].as_array().unwrap();
    let rule = |name: &str| {
        entries
            .iter()
            .find(|e| e["name"] == name)
            .map(|e| e["rule"].clone())
            .unwrap()
    };
    assert_eq!(rule("Trample"), "702.19");
    assert_eq!(rule("Landfall"), Value::Null);
}
