//! Browse mode of the tag vocabulary listings (`/api/games/{game}/{oracle,art}-tags`), both
//! kinds through the one shared core: any of `sort` / `dir` / `page` / `page_size` answers a
//! `Page` (with `total`) in count or name order, `q` filtering; an unknown `sort` / `dir` is a
//! `422`; without those params the legacy `{ data }` body is unchanged.

use super::harness::*;

fn slugs(body: &Value) -> Vec<String> {
    body["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|t| t["slug"].as_str().expect("slug").to_string())
        .collect()
}

#[tokio::test]
async fn the_legacy_listing_is_unchanged_without_browse_params() {
    let app = test_app_with_catalog().await;
    for kind in ["oracle-tags", "art-tags"] {
        let (status, _, body) = send(&app, get(&format!("/api/games/mtg/{kind}"))).await;
        assert_eq!(status, StatusCode::OK);
        let keys: Vec<&String> = body.as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["data"], "{kind}: no page fields: {body}");
        let mut sorted = slugs(&body);
        sorted.sort();
        assert_eq!(slugs(&body), sorted, "{kind}: still slug-ordered");
        // `limit` with `q` is still the lookup, not a page.
        let (_, _, body) = send(&app, get(&format!("/api/games/mtg/{kind}?q=r&limit=1"))).await;
        assert_eq!(body.as_object().unwrap().len(), 1, "{kind}: {body}");
        assert_eq!(body["data"].as_array().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn browse_pages_in_count_or_name_order_for_both_kinds() {
    let app = test_app_with_catalog().await;

    // Count order (the default sort), most first; the seed's counts are distinct.
    let (status, headers, body) = send(&app, get("/api/games/mtg/oracle-tags?page_size=3")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE)
    );
    assert_eq!(slugs(&body), ["removal", "spot-removal", "ramp"]);
    assert_eq!(body["total"], 7);
    assert_eq!(
        (body["page"].as_u64(), body["page_size"].as_u64()),
        (Some(1), Some(3))
    );
    assert_eq!(body["has_more"], true);
    assert_eq!(body["data"][0]["count"], 7_960);
    let (_, _, last) = send(&app, get("/api/games/mtg/oracle-tags?page_size=3&page=3")).await;
    assert_eq!(slugs(&last), ["counterspell"]);
    assert_eq!(last["has_more"], false);
    let (_, _, asc) = send(
        &app,
        get("/api/games/mtg/oracle-tags?sort=count&dir=asc&page_size=2"),
    )
    .await;
    assert_eq!(slugs(&asc), ["counterspell", "mana-rock"]);

    // Name (slug) order, and `q` narrows the page and its total.
    let (_, _, desc) = send(
        &app,
        get("/api/games/mtg/oracle-tags?sort=name&dir=desc&page_size=2"),
    )
    .await;
    assert_eq!(slugs(&desc), ["sweeper", "spot-removal"]);
    let (_, _, filtered) = send(&app, get("/api/games/mtg/oracle-tags?q=re&sort=count")).await;
    assert_eq!(slugs(&filtered), ["removal", "spot-removal"]);
    assert_eq!(filtered["total"], 2);

    // The art twin rides the same core: name order ascending covers the whole list.
    let (_, _, full) = send(&app, get("/api/games/mtg/art-tags")).await;
    let all = slugs(&full);
    let (status, _, page) =
        send(&app, get("/api/games/mtg/art-tags?sort=name&page_size=200")).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(slugs(&page), all);
    assert_eq!(page["total"].as_u64(), Some(all.len() as u64));
    let (_, _, top) = send(&app, get("/api/games/mtg/art-tags?page=1")).await;
    let counts: Vec<i64> = top["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["count"].as_i64().unwrap())
        .collect();
    assert!(counts.windows(2).all(|w| w[0] >= w[1]), "{counts:?}");
}

#[tokio::test]
async fn browse_bounds_and_refusals() {
    let app = test_app_with_catalog().await;
    for kind in ["oracle-tags", "art-tags"] {
        for bad in ["sort=popularity", "dir=up", "sort=name&dir=sideways"] {
            let (status, _, body) = send(&app, get(&format!("/api/games/mtg/{kind}?{bad}"))).await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{kind}?{bad}: {body}"
            );
        }
        // Sizes clamp like every listing's: 0 → 1, a huge one → 200; a far page is empty.
        let (_, _, one) = send(&app, get(&format!("/api/games/mtg/{kind}?page_size=0"))).await;
        assert_eq!(one["page_size"], 1);
        assert_eq!(one["data"].as_array().unwrap().len(), 1);
        let (_, _, big) = send(
            &app,
            get(&format!("/api/games/mtg/{kind}?page_size=100000")),
        )
        .await;
        assert_eq!(big["page_size"], 200);
        let (_, _, far) = send(&app, get(&format!("/api/games/mtg/{kind}?page=999"))).await;
        assert!(far["data"].as_array().unwrap().is_empty());
        assert_eq!(far["has_more"], false);
    }
}

/// No tags imported: a browse page says so with `total: 0` (and an empty list) — the
/// signal the vocabulary page reads.
#[tokio::test]
async fn an_empty_vocabulary_is_total_zero() {
    let app = test_app().await;
    for kind in ["oracle-tags", "art-tags"] {
        let (status, _, body) = send(&app, get(&format!("/api/games/mtg/{kind}?page=1"))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["total"], 0, "{kind}");
        assert!(body["data"].as_array().unwrap().is_empty());
        let (status, _, _) = send(&app, get(&format!("/api/games/nope/{kind}?page=1"))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
