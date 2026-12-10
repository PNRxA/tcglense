//! The MCP server's catalog-detail reads: `get_card` (the card page's core plus its bounded
//! `include` sections), `list_sets` / `get_set` (the set list's and set page's cores) and
//! `get_product_analysis` (a sealed product's price history, expected value, one seeded
//! opening and containers), driven through the real router over the seeded dummy catalog —
//! and checked against the REST routes they share cores with, so the two cannot drift.

use super::harness::*;
use super::mcp::user_with_key;
use super::mcp::{WHITE_SENTINEL, WRITE_TOOLS, call, legacy, mcp_app, structured, tool_error};

/// A reprinted card: two printings sharing rulings and one artwork (the art-tag seed's).
const RELIC_DMB: &str = "dummy-dmb-0080";
/// A booster pack: one pack per copy.
const PACK: &str = "900002";
/// The bundle: six of [`PACK`] per copy.
const BUNDLE: &str = "900003";
/// A commander deck: no booster data.
const DECK: &str = "900004";
/// A collector booster box (12 packs per copy).
const COLLECTOR_BOX: &str = "900001";

const TOOLS: [&str; 4] = ["get_card", "list_sets", "get_set", "get_product_analysis"];

/// A REST read's JSON body (asserting 200).
async fn rest(app: &TestApp, path: &str) -> Value {
    let (status, _, body) = send(app, get(path)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
    body
}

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

fn len(value: &Value) -> usize {
    value.as_array().map_or(0, Vec::len)
}

#[tokio::test]
async fn every_catalog_detail_tool_is_a_read_a_read_only_key_can_call() {
    for tool in TOOLS {
        assert!(!WRITE_TOOLS.contains(&tool), "{tool}");
    }
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-detail-ro@example.com", "read").await;
    structured(&call(&app, &key, "get_card", json!({ "card_id": WHITE_SENTINEL })).await);
    structured(&call(&app, &key, "list_sets", json!({})).await);
    structured(&call(&app, &key, "get_set", json!({ "code": "dmb" })).await);
    structured(
        &call(
            &app,
            &key,
            "get_product_analysis",
            json!({ "product_id": PACK, "kind": "containers" }),
        )
        .await,
    );
}

#[tokio::test]
async fn get_card_projects_the_card_pages_detail() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-detail-card@example.com", "read").await;

    let out = structured(&call(&app, &key, "get_card", json!({ "card_id": WHITE_SENTINEL })).await);
    let card = &out["card"];
    let page = rest(&app, &format!("/api/games/mtg/cards/{WHITE_SENTINEL}")).await;
    for field in [
        "id",
        "name",
        "set_code",
        "set_name",
        "collector_number",
        "rarity",
        "mana_cost",
        "type_line",
        "oracle_text",
        "power",
        "toughness",
        "colors",
        "color_identity",
        "legalities",
        "finishes",
        "artist",
        "flavor_text",
        "reserved",
    ] {
        assert_eq!(card[field], page[field], "{field}");
    }
    // Every price the card page has, etched included.
    for price in ["usd", "usd_foil", "usd_etched", "eur", "tix"] {
        assert_eq!(card["prices"][price], page["prices"][price], "{price}");
    }
    assert!(card["keywords"].is_array(), "{card:?}");
    assert_eq!(
        card["url"],
        format!("https://sitemap.test/cards/mtg/cards/{WHITE_SENTINEL}")
    );
    // The dummy catalog has no images.
    assert!(card["image_url"].is_null());
    // Provider ids ride nested under `store_ids` (beside the store links), never flat; no
    // section rides without `include`.
    assert!(card.get("tcgplayer_id").is_none());
    assert!(card["store_ids"].is_object(), "{card:?}");
    assert!(card["buy_links"].is_array(), "{card:?}");
    for section in [
        "rulings",
        "price_history",
        "combos",
        "products",
        "precons",
        "art_tags",
        "oracle_tags",
    ] {
        assert!(out.get(section).is_none(), "{section}");
    }

    // Unknown card: one not-found failure; bad shapes are refused before any read.
    let message =
        tool_error(&call(&app, &key, "get_card", json!({ "card_id": "no-such-card" })).await);
    assert!(message.contains("not found"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_card",
            json!({ "card_id": "x".repeat(201) }),
        )
        .await,
    );
    assert!(message.contains("card_id"), "{message}");
    let message = tool_error(&call(&app, &key, "get_card", json!({ "card_id": "  " })).await);
    assert!(message.contains("card_id"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_card",
            json!({ "card_id": WHITE_SENTINEL, "range": "30d" }),
        )
        .await,
    );
    assert!(message.contains("price_history"), "{message}");
    assert_eq!(
        rpc_error_code(
            &app,
            &key,
            "get_card",
            json!({ "card_id": WHITE_SENTINEL, "include": ["everything"] })
        )
        .await,
        -32602
    );
    assert_eq!(
        rpc_error_code(
            &app,
            &key,
            "get_card",
            json!({ "card_id": WHITE_SENTINEL, "include": ["price_history"], "range": "5y" })
        )
        .await,
        -32602
    );
}

#[tokio::test]
async fn get_card_sections_match_their_rest_routes() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-detail-sections@example.com", "read").await;

    // The reprinted relic: rulings, art tags and a price series.
    let relic = structured(
        &call(
            &app,
            &key,
            "get_card",
            json!({
                "card_id": RELIC_DMB,
                "include": ["rulings", "art_tags", "price_history"],
                "range": "30d",
            }),
        )
        .await,
    );
    let rulings = rest(&app, &format!("/api/games/mtg/cards/{RELIC_DMB}/rulings")).await;
    assert!(len(&rulings["data"]) > 0);
    assert_eq!(len(&relic["rulings"]), len(&rulings["data"]));
    assert_eq!(
        relic["rulings"][0]["comment"],
        rulings["data"][0]["comment"]
    );
    let tags = rest(&app, &format!("/api/games/mtg/cards/{RELIC_DMB}/art-tags")).await;
    assert!(len(&tags["data"]) > 0);
    let slugs = |list: &Value| -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|t| t["slug"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(slugs(&relic["art_tags"]), slugs(&tags["data"]));
    let prices = rest(
        &app,
        &format!("/api/games/mtg/cards/{RELIC_DMB}/prices?range=30d"),
    )
    .await;
    let history = &relic["price_history"];
    assert_eq!(history["range"], "30d");
    assert_eq!(history["truncated"], false);
    assert!(len(&history["points"]) > 0);
    assert_eq!(len(&history["points"]), len(&prices["data"]));
    assert_eq!(history["points"][0]["date"], prices["data"][0]["date"]);
    // The default window is a year, downsampled weekly — bounded.
    let year = structured(
        &call(
            &app,
            &key,
            "get_card",
            json!({ "card_id": RELIC_DMB, "include": ["price_history"] }),
        )
        .await,
    );
    assert_eq!(year["price_history"]["range"], "1y");
    assert!(len(&year["price_history"]["points"]) <= 60);

    // Base #1: combos, sealed products and precons.
    let base = structured(
        &call(
            &app,
            &key,
            "get_card",
            json!({
                "card_id": WHITE_SENTINEL,
                "include": ["combos", "products", "precons", "combos"],
            }),
        )
        .await,
    );
    let combos = &base["combos"];
    assert_eq!(combos["available"], true);
    assert_eq!(combos["total"], 2);
    assert_eq!(combos["truncated"], false);
    assert_eq!(combos["combos"][0]["id"], "dummy-1-2");
    assert_eq!(combos["source"], "Commander Spellbook");
    assert!(len(&combos["combos"][0]["pieces"]) >= 2);

    let sealed = rest(
        &app,
        &format!("/api/games/mtg/cards/{WHITE_SENTINEL}/sealed"),
    )
    .await;
    let products = &base["products"];
    assert_eq!(products["total"], len(&sealed["data"]));
    assert_eq!(len(&products["products"]), len(&sealed["data"]));
    assert!(
        products["note"]
            .as_str()
            .unwrap()
            .starts_with("Only `membership: \"contains\"`")
    );
    if let Some(first) = products["products"].as_array().unwrap().first() {
        assert_eq!(first["id"], sealed["data"][0]["product"]["id"]);
        assert_eq!(first["membership"], sealed["data"][0]["membership"]);
        assert!(first["url"].as_str().unwrap().contains("/sealed/mtg/"));
    }

    let precons = rest(
        &app,
        &format!("/api/games/mtg/cards/{WHITE_SENTINEL}/precons"),
    )
    .await;
    assert!(precons["total"].as_u64().unwrap() > 0);
    assert_eq!(base["precons"]["total"], precons["total"]);
    assert_eq!(base["precons"]["page"], 1);
    assert_eq!(
        base["precons"]["precons"][0]["slug"],
        precons["data"][0]["precon"]["slug"]
    );
    assert_eq!(
        base["precons"]["precons"][0]["quantity"],
        precons["data"][0]["quantity"]
    );
    // A page past the end is empty, not an error.
    let far = structured(
        &call(
            &app,
            &key,
            "get_card",
            json!({ "card_id": WHITE_SENTINEL, "include": ["precons"], "precons_page": 50 }),
        )
        .await,
    );
    assert_eq!(len(&far["precons"]["precons"]), 0);
    assert_eq!(far["precons"]["has_more"], false);
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_card",
            json!({ "card_id": WHITE_SENTINEL, "precons_page": 2 }),
        )
        .await,
    );
    assert!(message.contains("precons"), "{message}");
}

#[tokio::test]
async fn without_combo_data_a_cards_combos_are_unknown_not_none() {
    // No catalog seed: one bare card and no combo rows at all.
    let app = test_app_with_mcp().await;
    crate::test_support::insert_card(&app.state.db, "bare-card").await;
    let (_, key) = user_with_key(&app, "mcp-detail-nocombos@example.com", "read").await;
    let out = structured(
        &call(
            &app,
            &key,
            "get_card",
            json!({
                "card_id": "bare-card",
                "include": ["combos", "rulings", "art_tags", "oracle_tags"],
            }),
        )
        .await,
    );
    assert_eq!(out["combos"]["available"], false);
    assert_eq!(out["combos"]["total"], 0);
    assert_eq!(len(&out["rulings"]), 0);
    assert_eq!(len(&out["art_tags"]), 0);
    assert_eq!(len(&out["oracle_tags"]), 0);
}

#[tokio::test]
async fn list_sets_narrows_and_pages_the_set_list() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-detail-sets@example.com", "read").await;

    let every = rest(&app, "/api/games/mtg/sets").await;
    let all = structured(&call(&app, &key, "list_sets", json!({ "limit": 100 })).await);
    assert_eq!(all["total"], len(&every["data"]));
    assert_eq!(all["has_more"], false);
    // Newest first, as the REST list.
    assert_eq!(all["sets"][0]["code"], every["data"][0]["code"]);
    assert_eq!(all["sets"][0]["card_count"], every["data"][0]["card_count"]);
    assert!(all["set_types"].is_object());

    let base = structured(&call(&app, &key, "list_sets", json!({ "query": "base dummy" })).await);
    let codes: Vec<&str> = base["sets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"dmb"), "{codes:?}");
    let dmb = base["sets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["code"] == "dmb")
        .unwrap();
    assert_eq!(dmb["url"], "https://sitemap.test/cards/mtg/sets/dmb");

    let sld = structured(&call(&app, &key, "list_sets", json!({ "query": "SLD" })).await);
    assert_eq!(sld["sets"][0]["code"], "sld");
    assert_eq!(sld["sets"][0]["has_drops"], true);
    let set_type = sld["sets"][0]["set_type"].as_str().unwrap().to_string();
    let typed = structured(&call(&app, &key, "list_sets", json!({ "set_type": set_type })).await);
    assert!(
        typed["sets"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["set_type"] == json!(set_type))
    );

    let one = structured(&call(&app, &key, "list_sets", json!({ "limit": 1 })).await);
    assert_eq!(len(&one["sets"]), 1);
    assert_eq!(one["has_more"], true);
    let second = structured(&call(&app, &key, "list_sets", json!({ "limit": 1, "page": 2 })).await);
    assert_eq!(second["sets"][0]["code"], every["data"][1]["code"]);
    let none = structured(&call(&app, &key, "list_sets", json!({ "query": "zzzz" })).await);
    assert_eq!(none["total"], 0);

    for args in [
        json!({ "limit": 0 }),
        json!({ "limit": 101 }),
        json!({ "page": 0 }),
        json!({ "query": "x".repeat(101) }),
    ] {
        tool_error(&call(&app, &key, "list_sets", args).await);
    }
}

#[tokio::test]
async fn get_set_reads_the_detail_drops_and_treatments_but_no_cards() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-detail-set@example.com", "read").await;

    let dmb = structured(&call(&app, &key, "get_set", json!({ "code": "DMB" })).await);
    let page = rest(&app, "/api/games/mtg/sets/dmb").await;
    assert_eq!(dmb["set"]["code"], "dmb");
    assert_eq!(dmb["set"]["card_count"], page["card_count"]);
    assert_eq!(dmb["set"]["has_subtypes"], page["has_subtypes"]);
    assert!(dmb["drops"].is_null());
    assert!(dmb["note"].as_str().unwrap().contains("set:dmb"));
    if page["has_subtypes"] == true {
        let subtypes = rest(&app, "/api/games/mtg/sets/dmb/subtypes?page_size=100").await;
        assert_eq!(len(&dmb["subtypes"]), len(&subtypes["data"]));
        assert!(dmb["subtypes"][0].get("cards").is_none());
    } else {
        assert!(dmb["subtypes"].is_null());
    }
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_set",
            json!({ "code": "dmb", "drops_page": 2 }),
        )
        .await,
    );
    assert!(message.contains("not grouped into drops"), "{message}");

    let sld = structured(&call(&app, &key, "get_set", json!({ "code": "sld" })).await);
    let drops = rest(&app, "/api/games/mtg/sets/sld/drops?page_size=10").await;
    assert_eq!(sld["drops"]["total"], drops["total"]);
    assert_eq!(sld["drops"]["page"], 1);
    let first = &sld["drops"]["drops"][0];
    assert_eq!(first["title"], drops["data"][0]["title"]);
    assert_eq!(first["card_count"], drops["data"][0]["card_count"]);
    assert_eq!(len(&first["cards"]), len(&drops["data"][0]["cards"]));
    assert_eq!(first["cards_truncated"], false);
    assert!(first["cards"][0]["id"].is_string());
    assert!(first["cards"][0].get("prices").is_none());

    let narrowed = structured(
        &call(
            &app,
            &key,
            "get_set",
            json!({ "code": "sld", "drop": "eldraine" }),
        )
        .await,
    );
    assert_eq!(narrowed["drops"]["total"], 1);
    assert!(
        narrowed["drops"]["drops"][0]["url"]
            .as_str()
            .unwrap()
            .starts_with("https://sitemap.test/cards/mtg/sets/sld?drop=")
    );

    let message = tool_error(&call(&app, &key, "get_set", json!({ "code": "nope" })).await);
    assert!(message.contains("not found"), "{message}");
    let message = tool_error(&call(&app, &key, "get_set", json!({ "code": "x".repeat(21) })).await);
    assert!(message.contains("code"), "{message}");
}

#[tokio::test]
async fn product_price_history_and_containers_use_the_product_pages_cores() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-detail-pa@example.com", "read").await;

    let history = structured(
        &call(
            &app,
            &key,
            "get_product_analysis",
            json!({ "product_id": COLLECTOR_BOX, "kind": "price_history", "range": "30d" }),
        )
        .await,
    );
    assert_eq!(history["kind"], "price_history");
    assert_eq!(history["product"]["id"], COLLECTOR_BOX);
    let prices = rest(
        &app,
        &format!("/api/games/mtg/products/{COLLECTOR_BOX}/prices?range=30d"),
    )
    .await;
    assert_eq!(
        len(&history["price_history"]["points"]),
        len(&prices["data"])
    );
    assert!(
        history["note"]
            .as_str()
            .unwrap()
            .contains("one sealed copy")
    );

    let containers = structured(
        &call(
            &app,
            &key,
            "get_product_analysis",
            json!({ "product_id": PACK, "kind": "containers" }),
        )
        .await,
    );
    let list = &containers["containers"];
    assert_eq!(list["total"], 1);
    assert_eq!(list["containers"][0]["id"], BUNDLE);
    assert_eq!(list["containers"][0]["quantity"], 6);
    let none = structured(
        &call(
            &app,
            &key,
            "get_product_analysis",
            json!({ "product_id": BUNDLE, "kind": "containers" }),
        )
        .await,
    );
    assert_eq!(none["containers"]["total"], 0);

    // Unknown product: one not-found failure; kind-only inputs are refused elsewhere.
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_product_analysis",
            json!({ "product_id": "nope", "kind": "containers" }),
        )
        .await,
    );
    assert!(message.contains("not found"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_product_analysis",
            json!({ "product_id": PACK, "kind": "containers", "seed": 1 }),
        )
        .await,
    );
    assert!(message.contains("only to kind \"open\""), "{message}");
    assert_eq!(
        rpc_error_code(
            &app,
            &key,
            "get_product_analysis",
            json!({ "product_id": PACK, "kind": "everything" })
        )
        .await,
        -32602
    );
}

#[tokio::test]
async fn expected_value_is_an_average_and_its_absence_is_an_answer() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-detail-ev@example.com", "read").await;

    let bundle = structured(
        &call(
            &app,
            &key,
            "get_product_analysis",
            json!({ "product_id": BUNDLE, "kind": "expected_value" }),
        )
        .await,
    );
    let ev = &bundle["expected_value"];
    let rest_ev = rest(&app, &format!("/api/games/mtg/products/{BUNDLE}/ev")).await;
    assert_eq!(ev["available"], true);
    assert_eq!(ev["ev_usd_per_copy"], rest_ev["data"]["ev_usd"]);
    assert_eq!(ev["packs"][0]["packs_per_copy"], 6);
    assert_eq!(
        ev["packs"][0]["expected_cards_per_pack"],
        rest_ev["data"]["packs"][0]["cards_per_pack"]
    );
    assert_eq!(ev["caveats"], rest_ev["data"]["caveats"]);
    assert!(len(&ev["caveats"]) > 0);
    assert!(
        bundle["note"]
            .as_str()
            .unwrap()
            .starts_with("An average over many openings")
    );
    // A pool is a distinct-card count, never a "cards in the box" figure.
    let slot = &ev["packs"][0]["slots"][0];
    assert!(slot["distinct_cards"].is_u64(), "{slot:?}");
    assert!(slot.get("card_count").is_none(), "{slot:?}");

    // A deck opens nothing: an explicit "no expected value", not an error or a zero.
    let deck = structured(
        &call(
            &app,
            &key,
            "get_product_analysis",
            json!({ "product_id": DECK, "kind": "expected_value" }),
        )
        .await,
    );
    assert_eq!(deck["expected_value"]["available"], false);
    assert!(deck["expected_value"]["ev_usd_per_copy"].is_null());
    assert!(
        deck["expected_value"]["reason"]
            .as_str()
            .unwrap()
            .contains("No expected value is available")
    );
}

#[tokio::test]
async fn an_opening_is_one_seeded_simulation_within_the_bounds() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-detail-open@example.com", "read").await;

    let open = |product: &str, extra: Value| {
        let mut args = json!({ "product_id": product, "kind": "open" });
        for (k, v) in extra.as_object().unwrap() {
            args[k] = v.clone();
        }
        args
    };
    let run = structured(
        &call(
            &app,
            &key,
            "get_product_analysis",
            open(BUNDLE, json!({ "seed": 9 })),
        )
        .await,
    );
    let opening = &run["open"];
    assert_eq!(opening["seed"], 9);
    assert_eq!(opening["copies"], 1);
    assert_eq!(len(&opening["packs"]), 6);
    assert!(
        run["note"]
            .as_str()
            .unwrap()
            .starts_with("One simulated opening")
    );
    // The same seed deals the same cards as the REST opener.
    let rest_run = rest(
        &app,
        &format!("/api/games/mtg/products/{BUNDLE}/open?seed=9"),
    )
    .await;
    let dealt = |packs: &Value, key: &str| -> Vec<String> {
        packs
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|p| p["cards"].as_array().unwrap().iter())
            .map(|c| {
                let id = if key == "card" {
                    &c["card"]["id"]
                } else {
                    &c["card_id"]
                };
                id.as_str().unwrap().to_string()
            })
            .collect()
    };
    assert_eq!(
        dealt(&opening["packs"], "mcp"),
        dealt(&rest_run["packs"], "card")
    );
    assert_eq!(opening["value_usd"], rest_run["value_usd"]);
    assert_eq!(opening["caveats"], rest_run["caveats"]);
    // A replay is identical; a seedless run echoes the seed it rolled.
    let again = structured(
        &call(
            &app,
            &key,
            "get_product_analysis",
            open(BUNDLE, json!({ "seed": 9 })),
        )
        .await,
    );
    assert_eq!(again["open"], run["open"]);
    let random = structured(&call(&app, &key, "get_product_analysis", open(PACK, json!({}))).await);
    assert!(random["open"]["seed"].is_u64());

    // Six packs a copy: six copies is exactly the 36-pack bound, seven is refused before
    // anything is drawn.
    let six = structured(
        &call(
            &app,
            &key,
            "get_product_analysis",
            open(BUNDLE, json!({ "seed": 1, "copies": 6 })),
        )
        .await,
    );
    assert_eq!(len(&six["open"]["packs"]), 36);
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_product_analysis",
            open(BUNDLE, json!({ "seed": 1, "copies": 7 })),
        )
        .await,
    );
    assert!(message.contains("too many"), "{message}");
    for copies in [0, 37] {
        let message = tool_error(
            &call(
                &app,
                &key,
                "get_product_analysis",
                open(PACK, json!({ "copies": copies })),
            )
            .await,
        );
        assert!(message.contains("copies"), "{message}");
    }
    // A product with no booster data has nothing to open.
    let message =
        tool_error(&call(&app, &key, "get_product_analysis", open(DECK, json!({}))).await);
    assert!(message.contains("no booster data"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "get_product_analysis",
            open(PACK, json!({ "seed": -1 })),
        )
        .await,
    );
    assert!(message.contains("seed"), "{message}");
}
