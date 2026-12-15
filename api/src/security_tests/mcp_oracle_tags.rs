//! The MCP server's oracle-tag (function / role) surface (issue #760): `search_oracle_tags`
//! — the twin of `search_art_tags` over the same engine — `get_card`'s `oracle_tags`
//! section, and the workflow `search_oracle_tags`' description teaches: look the role up,
//! then filter `search_cards` / `list_holdings` with `otag:<slug>`. Driven through the real
//! router over the dummy seed's oracle tags (`scryfall/dummy/tags.rs`).

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::harness::{get, send};
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};

const SENTINEL: &str = "dummy-dmb-0001";
const GOLEM: &str = "dummy-dmb-0003";
const PHOENIX: &str = "dummy-dmb-0005";
const ELEMENTAL: &str = "dummy-dmb-0006";
const RELIC_DMB: &str = "dummy-dmb-0080";
const RELIC_DMU: &str = "dummy-dmu-0013";

fn slugs(tags: &Value) -> Vec<&str> {
    tags.as_array()
        .expect("a tag list")
        .iter()
        .map(|t| t["slug"].as_str().expect("slug"))
        .collect()
}

/// The sorted card ids of one result list (`search_cards`' `results[i].cards` or
/// `list_holdings`' `cards`).
fn sorted_ids(cards: &Value) -> Vec<String> {
    let mut ids: Vec<String> = cards
        .as_array()
        .expect("a card list")
        .iter()
        .map(|c| c["id"].as_str().expect("id").to_string())
        .collect();
    ids.sort_unstable();
    ids
}

#[tokio::test]
async fn search_oracle_tags_maps_several_words_to_slugs_with_counts() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-oracle-tags@example.com", "read").await;
    let result = call(
        &app,
        &key,
        "search_oracle_tags",
        json!({ "queries": ["  Ramp ", "removal", "draw", "mana rock", "zzzz no such tag"] }),
    )
    .await;
    let results = structured(&result)["results"].clone();
    assert_eq!(results.as_array().unwrap().len(), 5);

    // Trimmed query echoed; slug, label, card count and the (trimmed) description.
    assert_eq!(results[0]["query"], "Ramp");
    assert_eq!(slugs(&results[0]["tags"]), ["ramp"]);
    let ramp = &results[0]["tags"][0];
    assert_eq!(ramp["label"], "ramp");
    assert_eq!(ramp["count"], 2_412);
    assert!(ramp["description"].is_string(), "{ramp:?}");
    // Starts-with first, then the substring matches by count — and no description key when
    // the tag has none.
    assert_eq!(slugs(&results[1]["tags"]), ["removal", "spot-removal"]);
    assert!(results[1]["tags"][0].get("description").is_none());
    // A label matches too ("card draw", "mana rock").
    assert_eq!(slugs(&results[2]["tags"]), ["card-draw"]);
    assert_eq!(slugs(&results[3]["tags"]), ["mana-rock"]);
    assert_eq!(
        results[3]["tags"][0]["description"],
        "Artifacts that tap for mana."
    );
    // An unknown word is an empty list, not an error.
    assert_eq!(results[4]["tags"], json!([]));
    assert!(results[4].get("error").is_none());

    // `limit` caps each query.
    let result = call(
        &app,
        &key,
        "search_oracle_tags",
        json!({ "queries": ["r"], "limit": 2 }),
    )
    .await;
    assert_eq!(
        structured(&result)["results"][0]["tags"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn search_oracle_tags_refuses_out_of_range_calls_whole() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-oracle-caps@example.com", "read").await;
    let queries: Vec<String> = (0..21).map(|i| format!("q{i}")).collect();
    for (arguments, expected) in [
        (json!({ "queries": queries }), "between 1 and 20"),
        (json!({ "queries": [] }), "between 1 and 20"),
        (json!({ "queries": ["a".repeat(101)] }), "100 characters"),
        (json!({ "queries": ["x"], "limit": 26 }), "limit"),
        (json!({ "queries": ["x"], "limit": 0 }), "limit"),
        (
            json!({ "queries": ["x"], "game": "pokemon" }),
            "unknown game",
        ),
    ] {
        let result = call(&app, &key, "search_oracle_tags", arguments.clone()).await;
        let message = tool_error(&result);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
}

#[tokio::test]
async fn get_card_includes_the_cards_oracle_tags_like_the_rest_route() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-oracle-detail@example.com", "read").await;
    // The relic is tagged mana-rock and its parent ramp; every printing answers the same,
    // most specific (rarest) first — the REST route's own order.
    let (status, _, rest) = send(
        &app,
        get(&format!("/api/games/mtg/cards/{RELIC_DMU}/oracle-tags")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    for card_id in [RELIC_DMB, RELIC_DMU] {
        let out = structured(
            &call(
                &app,
                &key,
                "get_card",
                json!({ "card_id": card_id, "include": ["oracle_tags", "art_tags"] }),
            )
            .await,
        );
        assert_eq!(
            slugs(&out["oracle_tags"]),
            ["mana-rock", "ramp"],
            "{card_id}"
        );
        assert_eq!(slugs(&out["oracle_tags"]), slugs(&rest["data"]));
        assert_eq!(
            out["oracle_tags"][0],
            json!({ "slug": "mana-rock", "label": "mana rock" }),
            "slug + label only"
        );
        assert!(out["art_tags"].is_array(), "{out:?}");
    }
    // A card with no oracle tag: an empty list; without the include, no key.
    let out = structured(
        &call(
            &app,
            &key,
            "get_card",
            json!({ "card_id": "dummy-dmb-0010", "include": ["oracle_tags"] }),
        )
        .await,
    );
    assert_eq!(out["oracle_tags"], json!([]));
    let out = structured(&call(&app, &key, "get_card", json!({ "card_id": SENTINEL })).await);
    assert!(out.get("oracle_tags").is_none());
}

/// A `reversible_card` printing (issue #769) answers `get_card`'s `oracle_tags` exactly as
/// the card's other printings do — its `oracle_id` is its first face's — and the REST read.
#[tokio::test]
async fn get_card_lists_a_reversible_printings_oracle_tags_like_its_cards() {
    use super::oracle_tags::{REVERSIBLE_RELIC, insert_reversible_relic};
    let app = mcp_app().await;
    insert_reversible_relic(&app.state.db).await;
    let (_, key) = user_with_key(&app, "mcp-oracle-reversible@example.com", "read").await;
    let tags_of = |card_id: &'static str| {
        let app = &app;
        let key = &key;
        async move {
            let out = structured(
                &call(
                    app,
                    key,
                    "get_card",
                    json!({ "card_id": card_id, "include": ["oracle_tags"] }),
                )
                .await,
            );
            out["oracle_tags"].clone()
        }
    };
    let reversible = tags_of(REVERSIBLE_RELIC).await;
    assert_eq!(slugs(&reversible), ["mana-rock", "ramp"], "{reversible:?}");
    for printing in [RELIC_DMB, RELIC_DMU] {
        assert_eq!(tags_of(printing).await, reversible, "{printing}");
    }
    let (status, _, rest) = send(
        &app,
        get(&format!(
            "/api/games/mtg/cards/{REVERSIBLE_RELIC}/oracle-tags"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(slugs(&rest["data"]), slugs(&reversible));
}

/// `search_oracle_tags`' workflow end to end: "ramp in Golgari under $2 that I own" — look up
/// the role, filter the catalog with it, then the user's own cards.
#[tokio::test]
async fn a_role_is_looked_up_then_filters_the_catalog_and_the_collection() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-oracle-flow@example.com", "read_write").await;

    let found = structured(
        &call(
            &app,
            &key,
            "search_oracle_tags",
            json!({ "queries": ["ramp"] }),
        )
        .await,
    );
    let slug = found["results"][0]["tags"][0]["slug"]
        .as_str()
        .expect("a ramp tag")
        .to_string();
    assert_eq!(slug, "ramp");

    let search = |filter: String| {
        let (app, key) = (&app, &key);
        async move {
            structured(
                &call(
                    app,
                    key,
                    "search_cards",
                    json!({ "filter": filter, "limit": 100 }),
                )
                .await,
            )["results"][0]
                .clone()
        }
    };
    // Every ramp printing (the relic's reprint pair included, through the mana-rock child
    // tag's parent), one row per card name without `unique:prints`; the aliases agree.
    let prints = search(format!("otag:{slug} unique:prints")).await;
    assert_eq!(
        sorted_ids(&prints["cards"]),
        [SENTINEL, PHOENIX, RELIC_DMB, RELIC_DMU]
    );
    assert_eq!(
        search(format!("otag:{slug}")).await["cards"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    for alias in ["function", "oracletag"] {
        let out = search(format!("{alias}:{slug} unique:prints")).await;
        assert_eq!(
            sorted_ids(&out["cards"]),
            sorted_ids(&prints["cards"]),
            "{alias}"
        );
    }
    // A parent tag includes its children: removal = the sweeper golem + the spot-removal
    // elemental.
    let removal = search("otag:removal".to_string()).await;
    assert_eq!(sorted_ids(&removal["cards"]), [GOLEM, ELEMENTAL]);
    // An unknown tag matches nothing — an empty answer with the note, not an error.
    let unknown = search("otag:no-such-tag".to_string()).await;
    assert_eq!(unknown["cards"], json!([]));
    assert!(
        unknown["note"]
            .as_str()
            .is_some_and(|n| n.contains("search_oracle_tags")),
        "{unknown:?}"
    );

    // Hold three ramp cards (not the relic's other printing) and a removal spell.
    for card_id in [SENTINEL, PHOENIX, GOLEM, RELIC_DMB] {
        structured(
            &call(
                &app,
                &key,
                "add_cards",
                json!({ "items": [{ "card_id": card_id, "quantity": 1 }] }),
            )
            .await,
        );
    }
    let held = |query: &'static str| {
        let (app, key) = (&app, &key);
        async move {
            let out = structured(&call(app, key, "list_holdings", json!({ "query": query })).await);
            sorted_ids(&out["cards"])
        }
    };
    assert_eq!(held("otag:ramp").await, [SENTINEL, PHOENIX, RELIC_DMB]);
    // Golgari colour identity under $2: only the green phoenix.
    assert_eq!(held("otag:ramp id<=bg usd<2").await, [PHOENIX]);
    assert_eq!(held("function:removal").await, [GOLEM]);
    assert!(held("otag:no-such-tag").await.is_empty());
}
