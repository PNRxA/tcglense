//! The MCP catalog search and detail tools' paging, sorting and filtering — `search_cards`'
//! `page` (a filtered listing walked to its end), `list_printings`' pages past the `/prints`
//! cap, `search_products`' `sort` / `dir` / `page`, `search_precons`' `page`, `get_product`'s
//! card `query` / `sort` / `dir`, and `get_card`'s store ids and links — driven through the
//! real router over the seeded dummy catalog and checked against the REST routes they share
//! cores with.

use std::collections::HashSet;

use sea_orm::{ActiveValue::NotSet, ColumnTrait, EntityTrait, QueryFilter};

use super::harness::*;
use super::mcp::{WHITE_SENTINEL, call, mcp_app, structured, tool_error, user_with_key};
use crate::entities::card;

/// A REST read's JSON body (asserting 200).
async fn rest(app: &TestApp, path: &str) -> Value {
    let (status, _, body) = send(app, get(path)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
    body
}

fn ids(cards: &Value) -> Vec<String> {
    cards
        .as_array()
        .expect("an array")
        .iter()
        .map(|c| c["id"].as_str().expect("id").to_string())
        .collect()
}

#[tokio::test]
async fn search_cards_pages_a_filtered_listing_to_its_end() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-paging-cards@example.com", "read").await;
    let search = |arguments: Value| {
        let (app, key) = (&app, &key);
        async move { structured(&call(app, key, "search_cards", arguments).await) }
    };

    // Every card of the set, 50 a page, until `has_more` is false.
    let mut seen: Vec<String> = Vec::new();
    let mut page = 1;
    loop {
        let out = search(json!({ "filter": "set:dmb", "limit": 50, "page": page })).await;
        assert_eq!(out["page"], page);
        let result = &out["results"][0];
        assert_eq!(result["query"], "");
        seen.extend(ids(&result["cards"]));
        if result["has_more"] == false {
            break;
        }
        page += 1;
        assert!(page < 20, "runaway paging");
    }
    assert!(page >= 2, "the set should span more than one page of 50");
    let unique: HashSet<&String> = seen.iter().collect();
    assert_eq!(unique.len(), seen.len(), "a card on two pages");
    // The same set the listing holds (one printing per card, as the tool's default).
    let listing = rest(
        &app,
        "/api/games/mtg/cards?q=set%3Admb%20unique%3Acards&page_size=200",
    )
    .await;
    assert_eq!(seen.len() as u64, listing["total"].as_u64().unwrap());
    let listed: HashSet<String> = ids(&listing["data"]).into_iter().collect();
    assert_eq!(unique, listed.iter().collect());

    // Page 2 of 10 is rows 10..20 of the same order.
    let first = search(json!({ "filter": "set:dmb", "limit": 20 })).await;
    let second = search(json!({ "filter": "set:dmb", "limit": 10, "page": 2 })).await;
    assert_eq!(
        ids(&second["results"][0]["cards"]),
        ids(&first["results"][0]["cards"])[10..20]
    );
    assert_eq!(second["results"][0]["has_more"], true);

    // One query with a filter pages too; past the end is an empty page with no
    // "no cards matched" note.
    let past = search(json!({ "queries": ["sentinel"], "filter": "set:dmb", "page": 50 })).await;
    assert_eq!(past["results"][0]["cards"], json!([]));
    assert_eq!(past["results"][0]["has_more"], false);
    assert!(past["results"][0].get("note").is_none(), "{past:?}");
    // The filter's own order directive still applies on every page.
    let priciest = search(json!({ "filter": "set:dmb order:usd", "limit": 5, "page": 2 })).await;
    assert_eq!(priciest["results"][0]["cards"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn search_cards_refuses_paging_a_lookup_and_an_oversized_page() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-paging-refusals@example.com", "read").await;
    for (arguments, expected) in [
        (
            json!({ "queries": ["sentinel"], "page": 2 }),
            "page needs a filter",
        ),
        (
            json!({ "queries": ["a", "b"], "filter": "set:dmb", "page": 2 }),
            "at most one query",
        ),
        (
            json!({ "queries": ["a", "b"], "limit": 11 }),
            "several queries",
        ),
        (json!({ "filter": "set:dmb", "limit": 101 }), "limit"),
        (json!({ "filter": "set:dmb", "page": 0 }), "page"),
        (json!({ "filter": "set:dmb", "page": 1001 }), "page"),
    ] {
        let message = tool_error(&call(&app, &key, "search_cards", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
    // A single name lookup may ask for 50 on page 1.
    let out = structured(
        &call(
            &app,
            &key,
            "search_cards",
            json!({ "queries": ["dummy"], "limit": 50 }),
        )
        .await,
    );
    assert_eq!(out["page"], 1);
    assert!(out["results"][0]["cards"].as_array().unwrap().len() > 10);
}

#[tokio::test]
async fn list_printings_pages_past_the_prints_cap() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-paging-prints@example.com", "read").await;
    // 130 printings of one card — past both a page of 60 and nothing else in the catalog.
    let rows = (0..130).map(|i| {
        let mut row: card::ActiveModel = card::Model {
            external_id: format!("paging-print-{i:03}"),
            oracle_id: Some("paging-oracle".to_string()),
            name: "Paging Plains".to_string(),
            collector_number: (i + 1).to_string(),
            collector_number_int: Some(i + 1),
            ..crate::test_support::card_model(1)
        }
        .into();
        row.id = NotSet;
        row
    });
    card::Entity::insert_many(rows)
        .exec(&app.state.db)
        .await
        .unwrap();

    let page = |page: u32| {
        let (app, key) = (&app, &key);
        async move {
            structured(
                &call(
                    app,
                    key,
                    "list_printings",
                    json!({ "card_id": "paging-print-064", "page": page }),
                )
                .await,
            )
        }
    };
    let mut seen = Vec::new();
    for (n, len, more) in [(1, 60, true), (2, 60, true), (3, 10, false)] {
        let out = page(n).await;
        assert_eq!(out["page"], n);
        assert_eq!(out["total"], 130);
        assert_eq!(out["has_more"], more, "page {n}");
        let ids = ids(&out["printings"]);
        assert_eq!(ids.len(), len, "page {n}");
        seen.extend(ids);
    }
    // The requested printing leads page 1, and every printing appears exactly once.
    assert_eq!(seen[0], "paging-print-064");
    assert_eq!(seen.iter().collect::<HashSet<_>>().len(), 130);
    // Past the end: an empty page, still the exact total.
    let past = page(4).await;
    assert_eq!(past["printings"], json!([]));
    assert_eq!(past["total"], 130);

    let message = tool_error(
        &call(
            &app,
            &key,
            "list_printings",
            json!({ "card_id": WHITE_SENTINEL, "page": 0 }),
        )
        .await,
    );
    assert!(message.contains("page"), "{message}");
}

#[tokio::test]
async fn search_products_sorts_and_pages() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-paging-products@example.com", "read").await;
    let search = |arguments: Value| {
        let (app, key) = (&app, &key);
        async move { structured(&call(app, key, "search_products", arguments).await) }
    };

    // Priciest first, and `dir` flips it — the REST sort's own order.
    let priciest = search(json!({ "sort": "price", "limit": 25 })).await;
    let rest_order = rest(&app, "/api/games/mtg/products?sort=price&page_size=25").await;
    assert_eq!(ids(&priciest["products"]), ids(&rest_order["data"]));
    let prices: Vec<f64> = priciest["products"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["usd"].as_str()?.parse().ok())
        .collect();
    assert!(prices.windows(2).all(|w| w[0] >= w[1]), "{prices:?}");
    let cheapest = search(json!({ "sort": "price", "dir": "asc", "limit": 25 })).await;
    let rest_asc = rest(
        &app,
        "/api/games/mtg/products?sort=price&dir=asc&page_size=25",
    )
    .await;
    assert_eq!(ids(&cheapest["products"]), ids(&rest_asc["data"]));
    let newest = search(json!({ "sort": "released", "limit": 25 })).await;
    let rest_newest = rest(&app, "/api/games/mtg/products?sort=released&page_size=25").await;
    assert_eq!(ids(&newest["products"]), ids(&rest_newest["data"]));

    // Pages of two walk the name order without overlap.
    let all = search(json!({ "limit": 25 })).await;
    let total = all["total"].as_u64().unwrap();
    let mut walked = Vec::new();
    for page in 1.. {
        let out = search(json!({ "limit": 2, "page": page })).await;
        assert_eq!(out["page"], page);
        assert_eq!(out["total"], total);
        walked.extend(ids(&out["products"]));
        if out["has_more"] == false {
            break;
        }
    }
    assert_eq!(walked, ids(&all["products"]));

    let message = tool_error(&call(&app, &key, "search_products", json!({ "page": 0 })).await);
    assert!(message.contains("page"), "{message}");
}

#[tokio::test]
async fn search_precons_pages() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-paging-precons@example.com", "read").await;
    let search = |arguments: Value| {
        let (app, key) = (&app, &key);
        async move { structured(&call(app, key, "search_precons", arguments).await) }
    };
    let slugs = |out: &Value| -> Vec<String> {
        out["precons"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["slug"].as_str().unwrap().to_string())
            .collect()
    };
    let all = search(json!({})).await;
    let first = search(json!({ "limit": 2 })).await;
    let second = search(json!({ "limit": 2, "page": 2 })).await;
    assert_eq!(second["page"], 2);
    assert_eq!(second["total"], all["total"]);
    assert_eq!(second["has_more"], true);
    let mut walked = slugs(&first);
    walked.extend(slugs(&second));
    assert_eq!(walked, slugs(&all)[..4]);
    let last = search(json!({ "limit": 2, "page": 3 })).await;
    assert_eq!(last["has_more"], false);

    let message = tool_error(&call(&app, &key, "search_precons", json!({ "page": 1001 })).await);
    assert!(message.contains("page"), "{message}");
}

#[tokio::test]
async fn get_product_filters_and_sorts_its_cards() {
    const BUNDLE: &str = "900003";
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-paging-product@example.com", "read").await;
    let product = |arguments: Value| {
        let (app, key) = (&app, &key);
        async move { structured(&call(app, key, "get_product", arguments).await) }
    };

    // Priciest first, matching the REST route's order for the same section.
    let pool =
        product(json!({ "product_id": BUNDLE, "section": "booster", "sort": "price" })).await;
    let rest_pool = rest(
        &app,
        &format!("/api/games/mtg/products/{BUNDLE}/cards?section=booster&sort=price&page_size=100"),
    )
    .await;
    let rest_ids: Vec<String> = rest_pool["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["card"]["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids(&pool["cards"]["items"]), rest_ids);
    assert_eq!(pool["cards"]["distinct_cards"], rest_pool["total"]);
    let asc = product(json!({
        "product_id": BUNDLE, "section": "booster", "sort": "price", "dir": "asc"
    }))
    .await;
    // The sort price is the regular one, else the foil one; unpriced cards sort last.
    let prices = |out: &Value| -> Vec<f64> {
        out["cards"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| {
                c["usd"]
                    .as_str()
                    .or(c["usd_foil"].as_str())
                    .and_then(|p| p.parse().ok())
            })
            .collect()
    };
    let desc = prices(&pool);
    assert!(desc.len() >= 2, "{desc:?}");
    assert!(desc.windows(2).all(|w| w[0] >= w[1]), "{desc:?}");
    let ascending = prices(&asc);
    assert!(ascending.windows(2).all(|w| w[0] <= w[1]), "{ascending:?}");

    // A query narrows the cards and the section list alike, to what the REST routes say:
    // one card's name narrows the pool to that card.
    let one = ids(&pool["cards"]["items"])[0].clone();
    let name = rest(&app, &format!("/api/games/mtg/cards/{one}")).await["name"]
        .as_str()
        .unwrap()
        .to_string();
    let narrowed = product(json!({
        "product_id": BUNDLE, "section": "booster", "query": name
    }))
    .await;
    assert_eq!(narrowed["cards"]["query"], name);
    let narrowed_ids = ids(&narrowed["cards"]["items"]);
    assert!(narrowed_ids.contains(&one), "{narrowed_ids:?}");
    assert!(narrowed_ids.len() < rest_ids.len(), "{narrowed_ids:?}");
    let q = name.replace(' ', "%20");
    let rest_narrowed = rest(
        &app,
        &format!("/api/games/mtg/products/{BUNDLE}/cards?section=booster&q={q}&page_size=100"),
    )
    .await;
    assert_eq!(narrowed["cards"]["distinct_cards"], rest_narrowed["total"]);
    let rest_sections = rest(
        &app,
        &format!("/api/games/mtg/products/{BUNDLE}/cards/sections?q={q}"),
    )
    .await;
    let section_counts = |sections: &Value, count: &str| -> Vec<(String, u64)> {
        sections
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["key"].as_str().unwrap().to_string(),
                    s[count].as_u64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(
        section_counts(&narrowed["sections"], "distinct_cards"),
        section_counts(&rest_sections["data"], "total")
    );
    // The sealed wording rule still rides every answer.
    assert!(
        narrowed["note"]
            .as_str()
            .unwrap()
            .starts_with("Only `contains` cards are guaranteed")
    );

    // A malformed query is refused; `dir` needs a `sort`.
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_product",
            json!({ "product_id": BUNDLE, "dir": "asc" }),
        )
        .await,
    );
    assert!(message.contains("`sort`"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_product",
            json!({ "product_id": BUNDLE, "query": "x".repeat(1001) }),
        )
        .await,
    );
    assert!(message.contains("query"), "{message}");
}

#[tokio::test]
async fn get_card_carries_the_store_ids_and_the_card_pages_buy_links() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-paging-stores@example.com", "read").await;
    // Give the card a TCGplayer id but no Cardmarket id.
    card::Entity::update_many()
        .col_expr(
            card::Column::TcgplayerId,
            sea_orm::sea_query::Expr::value(4321),
        )
        .col_expr(
            card::Column::CardmarketId,
            sea_orm::sea_query::Expr::value(Option::<i32>::None),
        )
        .filter(card::Column::ExternalId.eq(WHITE_SENTINEL))
        .exec(&app.state.db)
        .await
        .unwrap();

    let out = structured(&call(&app, &key, "get_card", json!({ "card_id": WHITE_SENTINEL })).await);
    let card = &out["card"];
    let page = rest(&app, &format!("/api/games/mtg/cards/{WHITE_SENTINEL}")).await;
    for id in [
        "tcgplayer_id",
        "tcgplayer_etched_id",
        "cardmarket_id",
        "multiverse_ids",
        "mtgo_id",
        "mtgo_foil_id",
        "arena_id",
    ] {
        assert_eq!(card["store_ids"][id], page[id], "{id}");
    }
    assert_eq!(card["store_ids"]["tcgplayer_id"], 4321);

    let links = card["buy_links"].as_array().expect("buy links");
    let find = |store: &str| {
        links
            .iter()
            .find(|l| l["store"] == store)
            .unwrap_or_else(|| panic!("{store}: {links:?}"))
    };
    assert_eq!(
        find("TCGplayer")["url"],
        "https://www.tcgplayer.com/product/4321"
    );
    assert_eq!(find("TCGplayer")["exact_printing"], true);
    let name = page["name"].as_str().unwrap().replace(' ', "%20");
    assert_eq!(
        find("Cardmarket")["url"],
        format!("https://www.cardmarket.com/en/Magic/Products/Search?searchString={name}")
    );
    assert_eq!(find("Cardmarket")["exact_printing"], false);
    assert_eq!(find("MTG Mate")["region"], "Australia");
    assert_eq!(links.len(), 4);
}

/// Two printings of one card name in one set (a regular and a showcase-style number).
async fn seed_twin_printings(app: &TestApp) {
    let rows = [("twin-print-001", "1"), ("twin-print-300", "300")].map(|(id, number)| {
        let mut row: card::ActiveModel = card::Model {
            external_id: id.to_string(),
            oracle_id: Some("twin-oracle".to_string()),
            name: "Twin Printing Test".to_string(),
            set_code: "tpq".to_string(),
            set_name: "Twin Printing Set".to_string(),
            collector_number: number.to_string(),
            collector_number_int: number.parse().ok(),
            ..crate::test_support::card_model(1)
        }
        .into();
        row.id = NotSet;
        row
    });
    card::Entity::insert_many(rows)
        .exec(&app.state.db)
        .await
        .unwrap();
}

#[tokio::test]
async fn search_cards_lists_every_printing_of_a_set_only_with_unique_prints() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-unique-prints@example.com", "read").await;
    seed_twin_printings(&app).await;
    let cards = |filter: &'static str| {
        let (app, key) = (&app, &key);
        async move {
            let out =
                structured(&call(app, key, "search_cards", json!({ "filter": filter })).await);
            let mut found = ids(&out["results"][0]["cards"]);
            found.sort();
            found
        }
    };
    // The tool's default is one printing per card: the set's two printings are one row.
    assert_eq!(cards("set:tpq").await.len(), 1);
    assert_eq!(cards("set:tpq (cn:1 or cn:300)").await.len(), 1);
    // `unique:prints` keeps every printing — the set walk and the number lookup alike.
    let both = vec!["twin-print-001".to_string(), "twin-print-300".to_string()];
    assert_eq!(cards("set:tpq unique:prints").await, both);
    assert_eq!(cards("set:tpq unique:prints (cn:1 or cn:300)").await, both);
    // Collector-number order is `order:number`.
    let ordered = structured(
        &call(
            &app,
            &key,
            "search_cards",
            json!({ "filter": "set:tpq unique:prints order:number direction:desc" }),
        )
        .await,
    );
    assert_eq!(
        ids(&ordered["results"][0]["cards"]),
        ["twin-print-300", "twin-print-001"]
    );
}

#[tokio::test]
async fn a_listing_defaults_to_25_a_page_and_takes_up_to_100() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-listing-default@example.com", "read").await;
    let page = |arguments: Value| {
        let (app, key) = (&app, &key);
        async move { structured(&call(app, key, "search_cards", arguments).await) }
    };
    let listing = page(json!({ "filter": "set:dmb unique:prints" })).await;
    assert_eq!(listing["results"][0]["cards"].as_array().unwrap().len(), 25);
    assert_eq!(listing["results"][0]["has_more"], true);
    let big = page(json!({ "filter": "set:dmb unique:prints", "limit": 100 })).await;
    let first_25: Vec<String> = ids(&big["results"][0]["cards"])
        .into_iter()
        .take(25)
        .collect();
    assert_eq!(first_25, ids(&listing["results"][0]["cards"]));
    // A name lookup keeps its five.
    let lookup = page(json!({ "queries": ["dummy"] })).await;
    assert_eq!(lookup["results"][0]["cards"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn compact_listings_drop_the_card_links_for_one_template() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-compact@example.com", "read_write").await;
    let call_out = |tool: &'static str, arguments: Value| {
        let (app, key) = (&app, &key);
        async move { structured(&call(app, key, tool, arguments).await) }
    };
    // (tool, arguments, where the rows are)
    type Rows = fn(&Value) -> &Value;
    let cases: [(&str, Value, Rows); 3] = [
        (
            "search_cards",
            json!({ "filter": "set:dmb", "limit": 5 }),
            |out| &out["results"][0]["cards"],
        ),
        ("search_cards", json!({ "queries": ["sentinel"] }), |out| {
            &out["results"][0]["cards"]
        }),
        (
            "list_printings",
            json!({ "card_id": WHITE_SENTINEL }),
            |out| &out["printings"],
        ),
    ];
    for (tool, arguments, rows) in cases {
        let full = call_out(tool, arguments.clone()).await;
        assert!(full.get("links").is_none(), "{tool}: {full}");
        let mut compact_arguments = arguments.clone();
        compact_arguments["compact"] = json!(true);
        let compact = call_out(tool, compact_arguments).await;
        let links = &compact["links"];
        let page_template = links["card_page"].as_str().expect("card_page");
        let image_template = links["card_image"].as_str().expect("card_image");
        let (full_rows, compact_rows) = (rows(&full), rows(&compact));
        assert!(!full_rows.as_array().unwrap().is_empty(), "{tool}");
        assert_eq!(ids(full_rows), ids(compact_rows), "{tool}: the same rows");
        for (full_row, compact_row) in full_rows
            .as_array()
            .unwrap()
            .iter()
            .zip(compact_rows.as_array().unwrap())
        {
            for gone in ["image_url", "url", "set_name"] {
                assert!(
                    compact_row.get(gone).is_none(),
                    "{tool}: {gone} in {compact_row}"
                );
            }
            for kept in [
                "name",
                "set_code",
                "collector_number",
                "rarity",
                "usd",
                "usd_foil",
            ] {
                assert_eq!(compact_row[kept], full_row[kept], "{tool}: {kept}");
            }
            // Nothing lost: the templates rebuild the full row's links.
            let id = compact_row["id"].as_str().unwrap();
            assert_eq!(full_row["url"], page_template.replace("{id}", id));
            match full_row["image_url"].as_str() {
                Some(image) => {
                    assert_eq!(image, image_template.replace("{id}", id));
                    assert!(compact_row.get("no_image").is_none());
                }
                None => assert_eq!(compact_row["no_image"], true),
            }
        }
    }

    // list_holdings: its rows carry only `url`, which compact drops.
    structured(
        &call(
            &app,
            &key,
            "add_cards",
            json!({ "items": [{ "card_id": WHITE_SENTINEL, "quantity": 2 }] }),
        )
        .await,
    );
    let full = call_out("list_holdings", json!({})).await;
    let compact = call_out("list_holdings", json!({ "compact": true })).await;
    assert!(full.get("links").is_none());
    let row = &compact["cards"][0];
    assert!(row.get("url").is_none(), "{row}");
    assert_eq!(row["quantity"], 2);
    // The dummy catalog is offline (no card has an image): the compact row is marked so
    // `links.card_image` is never applied to it, as search_cards' compact rows are; a
    // non-compact row never carries the marker.
    let (_, _, card) = send(&app, get(&format!("/api/games/mtg/cards/{WHITE_SENTINEL}"))).await;
    assert_eq!(card["has_image"], false, "{card}");
    assert_eq!(row["no_image"], true, "{row}");
    assert!(full["cards"][0].get("no_image").is_none(), "{full}");
    assert_eq!(
        full["cards"][0]["url"],
        compact["links"]["card_page"]
            .as_str()
            .unwrap()
            .replace("{id}", WHITE_SENTINEL)
    );
}

#[tokio::test]
async fn the_cheapest_printing_and_a_held_cards_printings_are_one_call_each() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-one-call-recipes@example.com", "read_write").await;
    // A card name with several priced printings in the dummy catalog.
    let (status, _, listing) = send(
        &app,
        get("/api/games/mtg/cards?q=unique%3Aprints%20usd%3E0&page_size=200"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listing:?}");
    let mut by_name: std::collections::HashMap<String, Vec<f64>> = Default::default();
    for card in listing["data"].as_array().unwrap() {
        if let Some(usd) = card["prices"]["usd"].as_str() {
            by_name
                .entry(card["name"].as_str().unwrap().to_string())
                .or_default()
                .push(usd.parse().unwrap());
        }
    }
    let Some((name, prices)) = by_name.into_iter().find(|(_, prices)| prices.len() > 1) else {
        panic!("the dummy catalog has a name with several priced printings");
    };
    let cheapest = prices.iter().copied().fold(f64::INFINITY, f64::min);
    let filter = format!("!\"{name}\" unique:prints order:usd direction:asc");
    let out = structured(
        &call(
            &app,
            &key,
            "search_cards",
            json!({ "filter": filter, "limit": 1 }),
        )
        .await,
    );
    let card = &out["results"][0]["cards"][0];
    assert_eq!(card["name"], name.as_str());
    let usd: f64 = card["usd"].as_str().unwrap().parse().unwrap();
    assert_eq!(usd, cheapest, "{out}");

    // The printings of a held card: list_holdings with the exact name.
    let held = ids(&listing["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["name"] == name.as_str())
        .take(2)
        .cloned()
        .collect::<Value>());
    let items: Vec<Value> = held.iter().map(|id| json!({ "card_id": id })).collect();
    structured(&call(&app, &key, "add_cards", json!({ "items": items })).await);
    structured(
        &call(
            &app,
            &key,
            "add_cards",
            json!({ "items": [{ "card_id": WHITE_SENTINEL }] }),
        )
        .await,
    );
    let listed = structured(
        &call(
            &app,
            &key,
            "list_holdings",
            json!({ "query": format!("!\"{name}\"") }),
        )
        .await,
    );
    let mut listed_ids = ids(&listed["cards"]);
    listed_ids.sort();
    let mut held_sorted = held.clone();
    held_sorted.sort();
    assert_eq!(listed_ids, held_sorted, "{listed}");
}
