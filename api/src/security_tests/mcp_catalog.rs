//! The MCP server's catalog reads beyond cards: `search_precons` / `get_precon` (the precon
//! browse's cores) and `search_products` / `get_product` (the sealed browse's and product
//! page's cores), driven through the real router over the seeded dummy catalog — five precons
//! and seven sealed products, the bundle (900003) carrying a composition, an unlisted land
//! pack, an inherited booster pool and a `variable` insert.

use super::harness::*;
use super::mcp::{call, legacy, mcp_app, structured, tool_error, user_with_key};

const COMMANDER_SLUG: &str = "dummy-universe-commander-dmu";
const COMMANDER_PRODUCT: &str = "900004";
const BUNDLE: &str = "900003";
const LAND_PACK: &str = "Dummy Base Set Land Pack";

/// A tool call whose arguments do not deserialise: the JSON-RPC error's code.
async fn rpc_error_code(app: &TestApp, token: &str, tool: &str, arguments: Value) -> i64 {
    let (status, _, body) = send(
        app,
        legacy(
            token,
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["error"]["code"].as_i64().expect("a JSON-RPC error")
}

fn slugs(precons: &Value) -> Vec<&str> {
    precons
        .as_array()
        .expect("precons")
        .iter()
        .map(|p| p["slug"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn search_precons_filters_sorts_and_pages() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-precons@example.com", "read").await;

    // No filter: every precon, newest first.
    let all = structured(&call(&app, &key, "search_precons", json!({})).await);
    assert_eq!(all["total"], 5);
    assert_eq!(all["has_more"], false);
    let first = &all["precons"][0];
    assert_eq!(first["slug"], COMMANDER_SLUG);
    assert_eq!(first["deck_type"], "Commander Deck");
    assert_eq!(first["set_name"], "Dummy Universe");
    // The face card is the name of the card that fronts the deck, as a plain string.
    assert!(first["face_card"].is_string(), "{first:?}");
    assert!(first["card_count"].as_i64().unwrap() > 0);
    assert_eq!(
        first["url"],
        format!("https://sitemap.test/decks/mtg/precons/{COMMANDER_SLUG}")
    );
    // The compact shape: no face-card payload, no game, and no field that claims the face
    // card is a commander (a Jumpstart theme's face card is not one).
    assert!(first.get("commander").is_none(), "{first:?}");
    assert!(first.get("game").is_none(), "{first:?}");

    let dandan =
        structured(&call(&app, &key, "search_precons", json!({ "query": "dandan" })).await);
    assert_eq!(slugs(&dandan["precons"]), ["dummy-dandan-deck-sld"]);

    let base = structured(&call(&app, &key, "search_precons", json!({ "set": "DMB" })).await);
    assert_eq!(base["total"], 3);

    let jumpstart = structured(
        &call(
            &app,
            &key,
            "search_precons",
            json!({ "type": "Jumpstart", "sort": "name" }),
        )
        .await,
    );
    assert_eq!(
        slugs(&jumpstart["precons"]),
        [
            "dummy-base-set-jumpstart-ember-dmb",
            "dummy-base-set-jumpstart-tide-dmb"
        ]
    );

    let one = structured(&call(&app, &key, "search_precons", json!({ "limit": 1 })).await);
    assert_eq!(one["precons"].as_array().unwrap().len(), 1);
    assert_eq!(one["total"], 5);
    assert_eq!(one["has_more"], true);

    for limit in [0, 26] {
        let message =
            tool_error(&call(&app, &key, "search_precons", json!({ "limit": limit })).await);
        assert!(message.contains("limit"), "{message}");
    }
    let message = tool_error(
        &call(
            &app,
            &key,
            "search_precons",
            json!({ "query": "x".repeat(201) }),
        )
        .await,
    );
    assert!(message.contains("query"), "{message}");
    // `sort` is an enum: an unknown value does not deserialise.
    assert_eq!(
        rpc_error_code(&app, &key, "search_precons", json!({ "sort": "bogus" })).await,
        -32602
    );
}

#[tokio::test]
async fn get_precon_lists_single_finish_rows_by_board_and_links_the_product() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-precon@example.com", "read").await;

    let precon =
        structured(&call(&app, &key, "get_precon", json!({ "slug": COMMANDER_SLUG })).await);
    assert_eq!(precon["slug"], COMMANDER_SLUG);
    assert_eq!(precon["format"], "commander");
    assert_eq!(precon["truncated"], false);
    let cards = precon["cards"].as_array().expect("cards");
    // Commander, then the eleven singles, then the basics in both finishes.
    assert_eq!(cards.len(), 14);
    assert_eq!(cards[0]["board"], "commander");
    assert_eq!(cards[0]["id"], "dummy-dmu-0001");
    assert_eq!(cards[0]["foil"], true);
    // A Commander precon's face card is its commander.
    assert_eq!(precon["face_card"], cards[0]["name"]);
    assert!(cards[1..].iter().all(|c| c["board"] == "main"));
    // A row is one finish: the same printing twice, 20 regular + 1 foil.
    let basics: Vec<(i64, bool)> = cards
        .iter()
        .filter(|c| c["id"] == "dummy-dmb-0001")
        .map(|c| {
            (
                c["quantity"].as_i64().unwrap(),
                c["foil"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(basics.len(), 2, "{cards:?}");
    assert!(basics.contains(&(20, false)) && basics.contains(&(1, true)));
    // The compact card line: identity and prices, no links.
    let line = &cards[0];
    for field in [
        "name",
        "set_code",
        "collector_number",
        "type_line",
        "mana_cost",
    ] {
        assert!(line[field].is_string(), "{field}: {line:?}");
    }
    assert!(line.get("image_url").is_none() && line.get("url").is_none());

    let product = &precon["product"];
    assert_eq!(product["id"], COMMANDER_PRODUCT);
    assert_eq!(product["usd"], "44.99");
    assert_eq!(
        product["url"],
        format!("https://sitemap.test/sealed/mtg/{COMMANDER_PRODUCT}")
    );

    // The starter deck has a sideboard and ships in no product.
    let starter = structured(
        &call(
            &app,
            &key,
            "get_precon",
            json!({ "slug": "dummy-base-set-starter-dmb" }),
        )
        .await,
    );
    assert!(starter["product"].is_null());
    assert_eq!(starter["format"], Value::Null);
    assert!(
        starter["cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["board"] == "side" && c["quantity"] == 3)
    );

    let message = tool_error(&call(&app, &key, "get_precon", json!({ "slug": "nope" })).await);
    assert!(message.contains("not found"), "{message}");
    let message =
        tool_error(&call(&app, &key, "get_precon", json!({ "slug": "x".repeat(201) })).await);
    assert!(message.contains("slug"), "{message}");
}

#[tokio::test]
async fn search_products_filters_and_links_our_page() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-products@example.com", "read").await;

    let base = structured(&call(&app, &key, "search_products", json!({ "set": "dmb" })).await);
    assert_eq!(base["total"], 3);
    let ids: Vec<&str> = base["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    for id in ["900001", "900002", "900003"] {
        assert!(ids.contains(&id), "{ids:?}");
    }
    let collector = base["products"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "900001")
        .unwrap();
    assert_eq!(collector["usd"], "249.99");
    assert_eq!(collector["product_type"], "collector_display");
    assert_eq!(collector["url"], "https://sitemap.test/sealed/mtg/900001");

    let commander = structured(
        &call(
            &app,
            &key,
            "search_products",
            json!({ "query": "commander deck", "type": "commander_deck" }),
        )
        .await,
    );
    assert_eq!(commander["total"], 1);
    assert_eq!(commander["products"][0]["id"], COMMANDER_PRODUCT);

    let paged = structured(&call(&app, &key, "search_products", json!({ "limit": 2 })).await);
    assert_eq!(paged["products"].as_array().unwrap().len(), 2);
    assert_eq!(paged["has_more"], true);

    for limit in [0, 26] {
        let message =
            tool_error(&call(&app, &key, "search_products", json!({ "limit": limit })).await);
        assert!(message.contains("limit"), "{message}");
    }
}

#[tokio::test]
async fn get_product_reads_composition_sections_and_one_page_with_the_note() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-product@example.com", "read").await;

    let bundle =
        structured(&call(&app, &key, "get_product", json!({ "product_id": BUNDLE })).await);
    assert_eq!(bundle["product"]["id"], BUNDLE);
    assert_eq!(
        bundle["product"]["url"],
        format!("https://sitemap.test/sealed/mtg/{BUNDLE}")
    );
    assert!(
        bundle["note"]
            .as_str()
            .unwrap()
            .starts_with("Only `contains` cards are guaranteed")
    );

    // The composition: the linked play pack, the unlisted land pack, the promo card, extras.
    let components = bundle["components"].as_array().expect("components");
    assert_eq!(components.len(), 5, "{components:?}");
    assert_eq!(components[0]["kind"], "sealed");
    assert_eq!(components[0]["quantity"], 6);
    assert_eq!(components[0]["product_id"], "900002");
    assert_eq!(components[1]["name"], LAND_PACK);
    assert!(components[1].get("product_id").is_none(), "{components:?}");
    assert_eq!(components[2]["card_id"], "dummy-dmb-0078");
    assert!(bundle["precons"].as_array().unwrap().is_empty());

    // The manifest names a distinct-card count, never a "how many cards" total.
    let sections = bundle["sections"].as_array().expect("sections");
    for section in sections {
        assert!(section["distinct_cards"].is_u64(), "{section:?}");
        assert!(section.get("total").is_none(), "{section:?}");
    }
    let find = |key: &str, component: Option<&str>| {
        sections
            .iter()
            .find(|s| s["key"] == key && s["component"].as_str() == component)
            .unwrap_or_else(|| panic!("{key} {component:?}: {sections:?}"))
    };
    assert_eq!(find("contains", None)["distinct_cards"], 2);
    assert_eq!(find("contains", Some(LAND_PACK))["distinct_cards"], 5);
    assert_eq!(find("variable", Some(LAND_PACK))["distinct_cards"], 1);
    let booster = find("booster", None);
    assert_eq!(booster["distinct_cards"], 5);
    assert_eq!(booster["inherited"], true);

    // The default page is the guaranteed section, each card once, with no quantity.
    let cards = &bundle["cards"];
    assert_eq!(cards["section"], "contains");
    assert_eq!(cards["page"], 1);
    assert_eq!(cards["has_more"], false);
    let items = cards["items"].as_array().expect("items");
    let ids: Vec<&str> = items.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert!(
        ids.contains(&"dummy-dmb-0080") && ids.contains(&"dummy-dmb-0078"),
        "{ids:?}"
    );
    for item in items {
        assert_eq!(item["membership"], "contains");
        assert!(item["foil_only"].is_boolean());
        assert!(item.get("quantity").is_none(), "{item:?}");
    }

    // Another section, and one unlisted component's cards.
    let pool = structured(
        &call(
            &app,
            &key,
            "get_product",
            json!({ "product_id": BUNDLE, "section": "booster" }),
        )
        .await,
    );
    let pool_ids: Vec<&str> = pool["cards"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(pool_ids.len(), 5, "{pool_ids:?}");
    assert!(pool_ids.contains(&"dummy-dmb-0001"));
    let lands = structured(
        &call(
            &app,
            &key,
            "get_product",
            json!({ "product_id": BUNDLE, "component": LAND_PACK }),
        )
        .await,
    );
    // A component alone is the whole component — its `contains` cards and the one it may
    // include — each marked with its membership; no section is echoed.
    assert_eq!(lands["cards"]["component"], LAND_PACK);
    assert!(lands["cards"]["section"].is_null(), "{lands:?}");
    let land_items = lands["cards"]["items"].as_array().unwrap();
    assert_eq!(land_items.len(), 6, "{land_items:?}");
    let membership = |m: &str| land_items.iter().filter(|c| c["membership"] == m).count();
    assert_eq!((membership("contains"), membership("variable")), (5, 1));
    // With a section, just that section of the component.
    let land_contains = structured(
        &call(
            &app,
            &key,
            "get_product",
            json!({ "product_id": BUNDLE, "component": LAND_PACK, "section": "contains" }),
        )
        .await,
    );
    assert_eq!(land_contains["cards"]["section"], "contains");
    assert_eq!(land_contains["cards"]["items"].as_array().unwrap().len(), 5);
    // A component that names nothing is simply an empty page.
    let none = structured(
        &call(
            &app,
            &key,
            "get_product",
            json!({ "product_id": BUNDLE, "component": "No Such Pack" }),
        )
        .await,
    );
    assert_eq!(none["cards"]["items"], json!([]));

    // A deck product lists the precon it ships, for exact counts.
    let deck = structured(
        &call(
            &app,
            &key,
            "get_product",
            json!({ "product_id": COMMANDER_PRODUCT }),
        )
        .await,
    );
    assert_eq!(deck["precons"][0]["slug"], COMMANDER_SLUG);
    assert!(deck["precons"][0]["card_count"].as_i64().unwrap() > 0);

    // Refusals: an unknown section does not deserialise; an unknown product, a bad page or
    // an over-long id is a tool error.
    assert_eq!(
        rpc_error_code(
            &app,
            &key,
            "get_product",
            json!({ "product_id": BUNDLE, "section": "everything" }),
        )
        .await,
        -32602
    );
    let message =
        tool_error(&call(&app, &key, "get_product", json!({ "product_id": "999999" })).await);
    assert!(message.contains("not found"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_product",
            json!({ "product_id": BUNDLE, "page": 0 }),
        )
        .await,
    );
    assert!(message.contains("page"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_product",
            json!({ "product_id": "9".repeat(201) }),
        )
        .await,
    );
    assert!(message.contains("product_id"), "{message}");
}
