//! The MCP server's `get_deck_analysis` tool, driven through the real router over the seeded
//! dummy catalog: every kind against the matching REST read (`/api/decks/mtg/{id}/<kind>` —
//! the tool calls the same `owned_deck_*` cores — and, for the precon and public-deck
//! sources, `/api/games/mtg/precons/{slug}/<kind>` and `/api/u/{handle}/decks/{id}/<kind>`),
//! the kinds each source has, the caveats the compact shapes keep (the
//! bracket's `null` and floor, combos' `available`, NULL vs `[]`, capped lists that say so),
//! the kind-specific inputs, isolation between users, read-only credentials, and the
//! **Analytics rate class** the tool charges itself — the same per-user bucket the REST
//! analysis routes drain (30 a minute), so the budget is shared both ways.
//!
//! The harness runs with rate limiting on, so every test keeps each user's analysis calls
//! (MCP and REST together) within the 30-call burst unless the limit is what it tests.

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::harness::*;
use super::mcp::{BLUE_DRAKE, call, legacy, mcp_app, structured, tool_error, user_with_key};
use super::mcp_decks::{COMMANDER_SLUG, deck_user, new_deck};
use crate::entities::card;
use crate::entities::prelude::{Card, Combo, ComboPiece};

const TOOL: &str = "get_deck_analysis";

/// Run one analysis kind over MCP and return its structured result (asserting the envelope).
async fn analyse(app: &TestApp, key: &str, deck_id: i64, kind: &str, extra: Value) -> Value {
    let mut arguments = extra;
    arguments["deck_id"] = json!(deck_id);
    arguments["kind"] = json!(kind);
    let out = structured(&call(app, key, TOOL, arguments).await);
    assert_eq!(out["deck_id"], deck_id, "{out:?}");
    assert_eq!(out["kind"], kind, "{out:?}");
    out[kind].clone()
}

/// The same kind as the REST read: `GET /api/decks/mtg/{deck_id}/{tail}` (200 asserted).
async fn rest(app: &TestApp, session: &str, deck_id: i64, tail: &str) -> Value {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}/{tail}"), session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tail}: {body:?}");
    body
}

/// A REST analysis read's status alone.
async fn rest_status(app: &TestApp, session: &str, deck_id: i64, tail: &str) -> StatusCode {
    send(
        app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}/{tail}"), session),
    )
    .await
    .0
}

/// The JSON-RPC error code a call answers with (it must not be a tool result).
async fn rpc_error_code(app: &TestApp, token: &str, arguments: Value) -> i64 {
    let (status, _, body) = send(
        app,
        legacy(
            token,
            "tools/call",
            json!({ "name": TOOL, "arguments": arguments }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["error"]["code"].as_i64().expect("a JSON-RPC error")
}

/// A tool call's raw result (success or tool error).
async fn raw(app: &TestApp, key: &str, deck_id: i64, kind: &str) -> Value {
    call(app, key, TOOL, json!({ "deck_id": deck_id, "kind": kind })).await
}

fn ids(cards: &Value, field: &str) -> Vec<String> {
    cards
        .as_array()
        .expect("a list")
        .iter()
        .map(|c| c[field].as_str().expect("id").to_string())
        .collect()
}

/// A compact suggestions answer reports what the REST body does.
fn assert_suggestions_match(ours: &Value, theirs: &Value) {
    for field in [
        "format_key",
        "format_label",
        "color_identity",
        "candidate_count",
        "scanned_count",
        "top",
        "unclassified_count",
        "caveats",
    ] {
        assert_eq!(ours[field], theirs[field], "suggestions.{field}");
    }
    let rest_cards = theirs["cards"].as_array().unwrap();
    assert_eq!(ours["cards"].as_array().unwrap().len(), rest_cards.len());
    for (ours, theirs) in ours["cards"].as_array().unwrap().iter().zip(rest_cards) {
        assert_eq!(ours["id"], theirs["card"]["id"]);
        assert_eq!(ours["usd"], theirs["card"]["prices"]["usd"]);
        for field in ["edhrec_rank", "owned", "roles"] {
            assert_eq!(ours[field], theirs[field], "suggestion card {field}");
        }
    }
    let commanders: Vec<&Value> = theirs["commanders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["name"])
        .collect();
    assert_eq!(
        ours["commanders"]
            .as_array()
            .unwrap()
            .iter()
            .collect::<Vec<_>>(),
        commanders
    );
    let rest_roles = theirs["roles"].as_array().unwrap();
    assert_eq!(ours["roles"].as_array().unwrap().len(), rest_roles.len());
    for (ours, theirs) in ours["roles"].as_array().unwrap().iter().zip(rest_roles) {
        for field in ["role", "label", "in_deck", "count", "card_ids"] {
            assert_eq!(ours[field], theirs[field], "suggestion role {field}");
        }
    }
}

/// The external id of the dummy base card carrying `dummy-oracle-base-{n}` (the dummy
/// Spellbook combos are built over the first six).
async fn base_card(app: &TestApp, n: usize) -> String {
    Card::find()
        .filter(card::Column::OracleId.eq(format!("dummy-oracle-base-{n:04}")))
        .one(&app.state.db)
        .await
        .expect("query")
        .expect("the dummy catalog seeds oracle ids on its first base cards")
        .external_id
}

/// `n` real card ids from the seeded catalog's listing.
async fn catalog_ids(app: &TestApp, n: usize) -> Vec<String> {
    let (status, _, body) = send(app, get(&format!("/api/games/mtg/cards?page_size={n}"))).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let ids = ids(&body["data"], "id");
    assert_eq!(ids.len(), n, "the dummy catalog has at least {n} cards");
    ids
}

#[tokio::test]
async fn every_kind_on_a_commander_deck_matches_the_rest_read() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-analysis@example.com").await;
    // Something to suggest: three ranked cards in the collection.
    call(
        &app,
        &key,
        "add_cards",
        json!({ "items": [
            { "card_id": "dummy-dmb-0001", "quantity": 2 },
            { "card_id": "dummy-dmb-0002" },
            { "card_id": "dummy-dmb-0003" },
        ] }),
    )
    .await;
    let deck_id = new_deck(&app, &key, json!({ "from_precon": COMMANDER_SLUG })).await;
    // The two pieces of the dummy Spellbook's `dummy-1-2` combo, so there is a combo to list.
    let pieces = [base_card(&app, 1).await, base_card(&app, 2).await];
    let added = call(
        &app,
        &key,
        "add_deck_cards",
        json!({ "deck_id": deck_id, "items": [
            { "card_id": pieces[0], "section": "Creatures" },
            { "card_id": pieces[1], "section": "Creatures" },
        ] }),
    )
    .await;
    structured(&added);

    // stats
    let stats = analyse(&app, &key, deck_id, "stats", json!({})).await;
    let rest_stats = rest(&app, &session, deck_id, "stats").await;
    for side in ["deck", "library"] {
        for field in [
            "total_copies",
            "unique_cards",
            "land_copies",
            "average_mana_value",
        ] {
            assert_eq!(
                stats[side][field], rest_stats[side][field],
                "{side}.{field}"
            );
        }
        // The curve is keyed by REST's label, so its open-ended top bucket reads "7+".
        for (list, rest_key) in [
            ("mana_curve", "label"),
            ("colors", "key"),
            ("card_types", "key"),
        ] {
            let ours: Vec<(Value, Value)> = stats[side][list]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| (b["key"].clone(), b["count"].clone()))
                .collect();
            let theirs: Vec<(Value, Value)> = rest_stats[side][list]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| (b[rest_key].clone(), b["count"].clone()))
                .collect();
            assert_eq!(ours, theirs, "{side}.{list}");
        }
        let curve = stats[side]["mana_curve"].as_array().unwrap();
        assert_eq!(curve.len(), 8, "{side}");
        assert_eq!(curve[7]["key"], "7+", "{side}");
        assert_eq!(rest_stats[side]["mana_curve"][7]["key"], "7", "{side}");
        let names = rest_stats[side]["card_odds"].as_array().unwrap();
        assert_eq!(stats[side]["distinct_names"], names.len());
        assert_eq!(stats[side]["most_copied"][0]["name"], names[0]["name"]);
    }
    for field in [
        "name",
        "copies",
        "library_size",
        "cards_seen",
        "at_least_one",
        "curve",
    ] {
        assert_eq!(
            stats["odds"][field], rest_stats["odds"][field],
            "odds.{field}"
        );
    }
    assert!(stats["card_found"].is_null(), "no card was asked for");
    // A named card and depth: the same odds REST computes for the same query.
    let pick = rest_stats["library"]["card_odds"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_string();
    let odds = analyse(
        &app,
        &key,
        deck_id,
        "stats",
        json!({ "card": pick, "cards_seen": 10 }),
    )
    .await;
    let encoded: String = pick
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let rest_odds = rest(
        &app,
        &session,
        deck_id,
        &format!("stats?card={encoded}&cards_seen=10"),
    )
    .await;
    assert_eq!(odds["card_found"], true);
    assert_eq!(odds["odds"]["name"], pick);
    assert_eq!(odds["odds"]["cards_seen"], 10);
    assert_eq!(
        odds["odds"]["at_least_one"],
        rest_odds["odds"]["at_least_one"]
    );

    // mana
    let mana = analyse(&app, &key, deck_id, "mana", json!({})).await;
    let rest_mana = rest(&app, &session, deck_id, "mana").await;
    for field in [
        "deck_size",
        "table_size",
        "library_size",
        "land_count",
        "unchecked_count",
        "caveats",
        "source",
    ] {
        assert_eq!(mana[field], rest_mana[field], "mana.{field}");
    }
    assert!(!mana["caveats"].as_array().unwrap().is_empty());
    let colors = mana["colors"].as_array().unwrap();
    let rest_colors = rest_mana["colors"].as_array().unwrap();
    assert_eq!(colors.len(), rest_colors.len());
    for (ours, theirs) in colors.iter().zip(rest_colors) {
        for field in [
            "color",
            "pips",
            "hybrid_pips",
            "demand_count",
            "demand",
            "sources",
            "land_sources",
            "nonland_sources",
            "source_count",
            "sources_needed",
            "shortfall",
            "status",
            "verdict",
        ] {
            assert_eq!(ours[field], theirs[field], "mana colour {field}");
        }
    }

    // roles
    let roles = analyse(&app, &key, deck_id, "roles", json!({})).await;
    let rest_roles = rest(&app, &session, deck_id, "roles").await;
    assert_eq!(roles["card_count"], rest_roles["card_count"]);
    assert_eq!(
        roles["unclassified_count"],
        rest_roles["unclassified_count"]
    );
    let groups = roles["roles"].as_array().unwrap();
    assert_eq!(groups.len(), 8, "every role is reported");
    for (ours, theirs) in groups.iter().zip(rest_roles["roles"].as_array().unwrap()) {
        for field in ["role", "label", "count", "copies", "cards"] {
            assert_eq!(ours[field], theirs[field], "role {field}");
        }
        assert_eq!(ours["truncated"], false);
    }
    assert!(
        roles.get("card_roles").is_none(),
        "the filter map is dropped"
    );

    // bracket: a Commander deck gets one, and it says it is a floor.
    let bracket = analyse(&app, &key, deck_id, "bracket", json!({})).await;
    let rest_bracket = rest(&app, &session, deck_id, "bracket").await["data"].clone();
    assert!(rest_bracket.is_object(), "{rest_bracket:?}");
    for field in [
        "bracket",
        "label",
        "description",
        "reasons",
        "caveats",
        "exhibition_possible",
        "rules_as_of",
        "rules_source",
    ] {
        assert_eq!(bracket[field], rest_bracket[field], "bracket.{field}");
    }
    assert!(
        bracket["note"]
            .as_str()
            .unwrap()
            .contains("a floor, not a verdict")
    );
    assert!([2, 3, 4, 5].contains(&bracket["bracket"].as_i64().unwrap()));
    for (ours, theirs) in bracket["categories"]
        .as_array()
        .unwrap()
        .iter()
        .zip(rest_bracket["categories"].as_array().unwrap())
    {
        for field in ["signal", "count", "decisive", "cards"] {
            assert_eq!(ours[field], theirs[field], "category {field}");
        }
    }

    // tokens
    let tokens = analyse(&app, &key, deck_id, "tokens", json!({})).await;
    let rest_tokens = rest(&app, &session, deck_id, "tokens").await;
    assert_eq!(tokens["unchecked_count"], rest_tokens["unchecked_count"]);
    let rest_list = rest_tokens["tokens"].as_array().unwrap();
    assert_eq!(tokens["total"], rest_list.len());
    assert_eq!(tokens["truncated"], false);
    for (ours, theirs) in tokens["tokens"].as_array().unwrap().iter().zip(rest_list) {
        for field in ["key", "name", "type_line", "source_count", "sources"] {
            assert_eq!(ours[field], theirs[field], "token {field}");
        }
        // A token printing is a compact line or null — never a dropped key.
        assert_eq!(ours["card"]["id"], theirs["card"]["id"]);
        assert_eq!(ours["card"].is_null(), theirs["card"].is_null());
    }

    // combos
    let combos = analyse(&app, &key, deck_id, "combos", json!({})).await;
    let rest_combos = rest(&app, &session, deck_id, "combos").await;
    for field in [
        "available",
        "combo_count",
        "almost_count",
        "source",
        "source_url",
    ] {
        assert_eq!(combos[field], rest_combos[field], "combos.{field}");
    }
    assert_eq!(combos["available"], true, "the dummy dataset is seeded");
    for list in ["combos", "almost"] {
        assert_eq!(ids(&combos[list], "id"), ids(&rest_combos[list], "id"));
        for (ours, theirs) in combos[list]
            .as_array()
            .unwrap()
            .iter()
            .zip(rest_combos[list].as_array().unwrap())
        {
            for field in ["url", "pieces", "missing", "produces"] {
                assert_eq!(ours[field], theirs[field], "{list} {field}");
            }
        }
    }
    // None of the comparisons above was vacuous.
    assert!(tokens["total"].as_u64().unwrap() > 0, "{tokens:?}");
    assert!(combos["combo_count"].as_i64().unwrap() > 0, "{combos:?}");
    assert!(!mana["colors"].as_array().unwrap().is_empty());

    // pricing: the total is the deck's value, the same figure get_deck reports.
    let pricing = analyse(&app, &key, deck_id, "pricing", json!({})).await;
    let rest_pricing = rest(&app, &session, deck_id, "pricing").await;
    for field in [
        "total_usd",
        "cheapest_total_usd",
        "saving_usd",
        "unpriced_count",
        "swappable_count",
    ] {
        assert_eq!(pricing[field], rest_pricing[field], "pricing.{field}");
    }
    let deck = structured(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(pricing["total_usd"], deck["deck"]["value_usd"]);
    let rest_lines = rest_pricing["lines"].as_array().unwrap();
    assert_eq!(pricing["line_count"], rest_lines.len());
    for (ours, theirs) in pricing["lines"].as_array().unwrap().iter().zip(rest_lines) {
        assert_eq!(ours["card"]["id"], theirs["card"]["id"]);
        for field in ["quantity", "foil_quantity", "price_usd", "saving_usd"] {
            assert_eq!(ours[field], theirs[field], "line {field}");
        }
        assert_eq!(
            ours["cheapest"]["card"]["id"],
            theirs["cheapest"]["card"]["id"]
        );
        assert!(ours["section"].as_str().is_some_and(|s| !s.is_empty()));
    }

    // suggestions: the same body REST serves (the one memoised answer), projected — on
    // this deck (whose white commander is the one in-colour ranked card the user owns, so
    // nothing is left to suggest) and on an open deck that applies no filter.
    let suggestions = analyse(&app, &key, deck_id, "suggestions", json!({})).await;
    let rest_suggestions = rest(&app, &session, deck_id, "suggestions").await;
    assert_suggestions_match(&suggestions, &rest_suggestions);
    assert_eq!(suggestions["color_identity"], json!(["W"]));
    let open = new_deck(&app, &key, json!({ "name": "Open", "format": "Cube" })).await;
    let suggestions = analyse(&app, &key, open, "suggestions", json!({})).await;
    let rest_suggestions = rest(&app, &session, open, "suggestions").await;
    assert_suggestions_match(&suggestions, &rest_suggestions);
    assert_eq!(suggestions["candidate_count"], 3, "{suggestions:?}");
    assert_eq!(suggestions["cards"][0]["id"], "dummy-dmb-0001");
    assert_eq!(suggestions["cards"][0]["owned"], 2);
    assert_eq!(suggestions["cards"][0]["roles"], json!(["ramp"]));

    // goldfish: a seeded hand is REST's hand for the seed, and echoes it.
    let hand = analyse(
        &app,
        &key,
        deck_id,
        "goldfish",
        json!({ "seed": 12345, "mulligans": 1 }),
    )
    .await;
    let rest_hand = rest(&app, &session, deck_id, "goldfish?seed=12345&mulligans=1").await;
    assert_eq!(hand["seed"], 12345);
    assert_eq!(hand["mulligans"], 1);
    assert_eq!(hand["to_bottom"], rest_hand["to_bottom"]);
    assert_eq!(ids(&hand["hand"], "id"), ids(&rest_hand["hand"], "id"));
    assert_eq!(hand["library_size"], rest_hand["library_size"]);
    assert_eq!(hand["library_total"], rest_hand["library_total"]);
    // A seedless hand is random, and its echoed seed replays it.
    let random = analyse(&app, &key, deck_id, "goldfish", json!({})).await;
    let seed = random["seed"].as_u64().expect("an echoed seed");
    let replay = analyse(&app, &key, deck_id, "goldfish", json!({ "seed": seed })).await;
    assert_eq!(ids(&replay["hand"], "id"), ids(&random["hand"], "id"));
    assert_eq!(random["hand"].as_array().unwrap().len(), 7);
}

#[tokio::test]
async fn the_caveats_survive_the_compact_shapes() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-analysis-caveats@example.com").await;

    // An empty deck in an untracked format: nothing to measure is null, never zero.
    let empty = new_deck(&app, &key, json!({ "name": "Empty", "format": "Cube" })).await;
    let bracket = structured(&raw(&app, &key, empty, "bracket").await);
    assert!(
        bracket["bracket"].is_null(),
        "not a Commander deck: {bracket:?}"
    );
    assert!(rest(&app, &session, empty, "bracket").await["data"].is_null());
    let stats = analyse(&app, &key, empty, "stats", json!({ "card": "Nothing" })).await;
    assert!(stats["odds"].is_null(), "an empty library has no odds");
    assert_eq!(stats["card_found"], false);
    assert!(stats["deck"]["average_mana_value"].is_null());
    let pricing = analyse(&app, &key, empty, "pricing", json!({})).await;
    assert!(
        pricing["total_usd"].is_null(),
        "unpriced is null, never 0.00"
    );
    assert_eq!(pricing["lines"], json!([]));
    // No format and no colour to read: the filters not applied are null, not [].
    let suggestions = analyse(&app, &key, empty, "suggestions", json!({})).await;
    assert!(suggestions["format_key"].is_null());
    assert!(suggestions["color_identity"].is_null());
    assert!(!suggestions["caveats"].as_array().unwrap().is_empty());

    // A wide Modern deck: the long lists are capped and say so, the counts stay exact.
    let cards = catalog_ids(&app, 60).await;
    let items: Vec<Value> = cards
        .iter()
        .map(|id| json!({ "card_id": id, "section": "Mainboard" }))
        .collect();
    let wide = new_deck(
        &app,
        &key,
        json!({ "name": "Wide", "format": "Modern", "cards": items }),
    )
    .await;
    let bracket = structured(&raw(&app, &key, wide, "bracket").await);
    assert!(bracket["bracket"].is_null());
    let pricing = analyse(&app, &key, wide, "pricing", json!({})).await;
    let rest_pricing = rest(&app, &session, wide, "pricing").await;
    assert_eq!(pricing["line_count"], 60);
    assert_eq!(rest_pricing["lines"].as_array().unwrap().len(), 60);
    assert_eq!(pricing["lines"].as_array().unwrap().len(), 50);
    assert_eq!(
        (pricing["page"].clone(), pricing["has_more"].clone()),
        (json!(1), json!(true))
    );
    assert_eq!(pricing["total_usd"], rest_pricing["total_usd"]);
    assert_eq!(
        ids(&pricing["lines"], "section"),
        vec!["Mainboard".to_string(); 50]
    );
    // The second page holds the rest, with the whole deck's totals: every row is reachable,
    // in REST's order.
    let second = analyse(&app, &key, wide, "pricing", json!({ "page": 2 })).await;
    assert_eq!(second["lines"].as_array().unwrap().len(), 10);
    assert_eq!(
        (second["page"].clone(), second["has_more"].clone()),
        (json!(2), json!(false))
    );
    for field in [
        "line_count",
        "total_usd",
        "cheapest_total_usd",
        "swappable_count",
    ] {
        assert_eq!(second[field], pricing[field], "page 2 {field}");
    }
    let mut paged: Vec<Value> = pricing["lines"].as_array().unwrap().clone();
    paged.extend(second["lines"].as_array().unwrap().iter().cloned());
    let paged_ids: Vec<&Value> = paged.iter().map(|l| &l["card"]["id"]).collect();
    let rest_ids: Vec<&Value> = rest_pricing["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["card"]["id"])
        .collect();
    assert_eq!(paged_ids, rest_ids);
    let stats = analyse(&app, &key, wide, "stats", json!({})).await;
    assert_eq!(stats["deck"]["most_copied"].as_array().unwrap().len(), 20);
    assert_eq!(stats["deck"]["truncated"], true);
    assert!(stats["deck"]["distinct_names"].as_u64().unwrap() > 20);

    // Combos: `available` passes through, and without the dataset it is false — the
    // (empty) lists are then unknown, not "no combos".
    let combos = analyse(&app, &key, wide, "combos", json!({})).await;
    assert_eq!(combos["available"], true);
    ComboPiece::delete_many().exec(&app.state.db).await.unwrap();
    Combo::delete_many().exec(&app.state.db).await.unwrap();
    let combos = analyse(&app, &key, wide, "combos", json!({})).await;
    let rest_combos = rest(&app, &session, wide, "combos").await;
    assert_eq!(combos["available"], false);
    assert_eq!(rest_combos["available"], false);
    assert_eq!(combos["combos"], json!([]));
    assert_eq!(combos["combo_count"], 0);
}

#[tokio::test]
async fn kind_specific_inputs_are_validated_before_any_charge() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-analysis-inputs@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Inputs" })).await;

    let refused = |arguments: Value| {
        let (app, key) = (&app, &key);
        async move {
            let mut arguments = arguments;
            arguments["deck_id"] = json!(deck_id);
            tool_error(&call(app, key, TOOL, arguments).await)
        }
    };
    // An input for another kind is refused, never ignored.
    for (kind, extra, names) in [
        ("mana", json!({ "seed": 1 }), "goldfish"),
        ("roles", json!({ "mulligans": 1 }), "goldfish"),
        ("goldfish", json!({ "card": "Bolt" }), "stats"),
        ("bracket", json!({ "cards_seen": 7 }), "stats"),
        ("mana", json!({ "draws": 1 }), "goldfish"),
        ("stats", json!({ "opening": 7 }), "goldfish"),
        ("roles", json!({ "sections": ["Mainboard"] }), "stats"),
        (
            "stats",
            json!({ "conditions": [{ "group": "lands" }] }),
            "odds",
        ),
        (
            "goldfish",
            json!({ "conditions": [{ "group": "lands" }] }),
            "odds",
        ),
        ("tokens", json!({ "page": 2 }), "pricing"),
    ] {
        let mut arguments = extra;
        arguments["kind"] = json!(kind);
        let message = refused(arguments).await;
        assert!(message.contains(names), "{kind}: {message}");
        assert!(message.contains(kind), "{kind}: {message}");
    }
    // Ranges and lengths.
    for (extra, field) in [
        (json!({ "kind": "stats", "card": "x".repeat(201) }), "card"),
        (json!({ "kind": "stats", "cards_seen": 0 }), "cards_seen"),
        (json!({ "kind": "stats", "cards_seen": 31 }), "cards_seen"),
        (json!({ "kind": "goldfish", "mulligans": 7 }), "mulligans"),
        (json!({ "kind": "goldfish", "mulligans": -1 }), "mulligans"),
        (json!({ "kind": "goldfish", "seed": -1 }), "seed"),
        (
            json!({ "kind": "goldfish", "seed": 4_294_967_296_i64 }),
            "seed",
        ),
        (json!({ "kind": "goldfish", "draws": 101 }), "draws"),
        (json!({ "kind": "goldfish", "opening": 41 }), "opening"),
        (json!({ "kind": "goldfish", "bottom": ["x"] }), "bottom"),
        (json!({ "kind": "pricing", "page": 0 }), "page"),
        (json!({ "kind": "odds" }), "conditions"),
        (
            json!({ "kind": "odds", "conditions": [{ "group": "lands", "min": 11 }] }),
            "min",
        ),
        (
            json!({ "kind": "odds", "conditions": [{ "group": "role", "role": "ramp", "max": 2 }] }),
            "no max",
        ),
        (
            json!({ "kind": "odds", "conditions": [{ "group": "lands" }], "cards_seen": 31 }),
            "cards_seen",
        ),
    ] {
        let message = refused(extra.clone()).await;
        assert!(message.contains(field), "{extra:?}: {message}");
    }
    let message =
        tool_error(&call(&app, &key, TOOL, json!({ "deck_id": 0, "kind": "stats" })).await);
    assert_eq!(message, "deck_id must be a positive integer");
    // An unknown or missing kind does not deserialise: invalid params.
    assert_eq!(
        rpc_error_code(
            &app,
            &key,
            json!({ "deck_id": deck_id, "kind": "nonsense" })
        )
        .await,
        -32602
    );
    assert_eq!(
        rpc_error_code(&app, &key, json!({ "deck_id": deck_id })).await,
        -32602
    );

    // Over thirty refused calls later the analysis budget is untouched: the shape checks
    // run before the charge.
    for _ in 0..35 {
        refused(json!({ "kind": "stats", "cards_seen": 0 })).await;
    }
    let roles = analyse(&app, &key, deck_id, "roles", json!({})).await;
    assert_eq!(roles["card_count"], 0);
}

#[tokio::test]
async fn another_users_deck_is_not_found_for_every_kind() {
    let app = mcp_app().await;
    let (_, key_a) = deck_user(&app, "mcp-analysis-a@example.com").await;
    let (_, key_b) = deck_user(&app, "mcp-analysis-b@example.com").await;
    let deck_a = new_deck(
        &app,
        &key_a,
        json!({ "name": "A's", "format": "Cube",
                "cards": [{ "card_id": "dummy-dmb-0006", "quantity": 2 }] }),
    )
    .await;
    for kind in [
        "stats",
        "legality",
        "mana",
        "roles",
        "bracket",
        "tokens",
        "combos",
        "pricing",
        "suggestions",
        "goldfish",
    ] {
        let message = tool_error(&raw(&app, &key_b, deck_a, kind).await);
        assert_eq!(message, "deck not found", "{kind}");
    }
    let message = tool_error(&raw(&app, &key_b, 999_999, "stats").await);
    assert_eq!(message, "deck not found");

    // Suggestions read the caller's own collection, never the deck owner's or anyone's.
    call(
        &app,
        &key_b,
        "add_cards",
        json!({ "items": [
            { "card_id": "dummy-dmb-0001" },
            { "card_id": "dummy-dmb-0002" },
            { "card_id": "dummy-dmb-0003" },
        ] }),
    )
    .await;
    let empty_a = new_deck(&app, &key_a, json!({ "name": "Open", "format": "Cube" })).await;
    let mine = analyse(&app, &key_a, empty_a, "suggestions", json!({})).await;
    assert_eq!(mine["candidate_count"], 0, "A owns nothing: {mine:?}");
    assert_eq!(mine["cards"], json!([]));
    let deck_b = new_deck(&app, &key_b, json!({ "name": "Open", "format": "Cube" })).await;
    let theirs = analyse(&app, &key_b, deck_b, "suggestions", json!({})).await;
    assert_eq!(theirs["candidate_count"], 3, "{theirs:?}");
}

#[tokio::test]
async fn a_read_only_credential_can_analyse() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-analysis-ro@example.com", "read").await;
    let (status, _, deck) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &session,
            json!({ "name": "Read me", "format": "Commander" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    let deck_id = deck["id"].as_i64().unwrap();
    for kind in [
        "stats",
        "legality",
        "mana",
        "roles",
        "bracket",
        "tokens",
        "combos",
        "pricing",
        "suggestions",
        "goldfish",
    ] {
        let result = raw(&app, &key, deck_id, kind).await;
        assert_eq!(result["isError"], false, "{kind}: {result:?}");
    }
}

/// A REST analysis read on an exhausted bucket is a 429 — within a couple of tries, since a
/// cell refills every two seconds and the odd one may slip through in between.
async fn assert_rest_limited(app: &TestApp, session: &str, deck_id: i64, tail: &str) {
    for _ in 0..3 {
        if rest_status(app, session, deck_id, tail).await == StatusCode::TOO_MANY_REQUESTS {
            return;
        }
    }
    panic!("the REST {tail} read was never limited");
}

/// The first refused call of a loop (0-based), sending until one is refused.
async fn calls_until_refused(app: &TestApp, key: &str, deck_id: i64) -> (usize, String) {
    for sent in 0..60 {
        let result = raw(app, key, deck_id, "roles").await;
        if result["isError"] == true {
            return (sent, tool_error(&result));
        }
    }
    panic!("the analysis class never limited the tool");
}

#[tokio::test]
async fn the_thirty_first_analysis_call_is_refused_and_computes_nothing() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-analysis-rl@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Limited" })).await;

    // Burst 30, refilling one every two seconds: never refused before the 31st call, and
    // only a few refilled cells can push it later.
    let (refused_at, message) = calls_until_refused(&app, &key, deck_id).await;
    assert!(refused_at >= 30, "refused after only {refused_at} calls");
    assert!(refused_at < 36, "refused only after {refused_at} calls");
    assert!(message.contains("rate limited"), "{message}");
    assert!(message.contains("30 calls a minute"), "{message}");
    assert!(message.contains(" second"), "{message}");
    assert!(message.contains("nothing was computed"), "{message}");
    // Refused before the deck is even loaded: an unknown deck answers the same refusal,
    // not "deck not found".
    let message = tool_error(&raw(&app, &key, 999_999, "pricing").await);
    assert!(message.contains("rate limited"), "{message}");
    // The REST analysis reads share the empty bucket ...
    assert_rest_limited(&app, &session, deck_id, "roles").await;
    // ... while the General-class tools still work.
    let deck = structured(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(deck["deck"]["name"], "Limited");
}

#[tokio::test]
async fn the_analysis_budget_is_shared_with_rest_both_ways() {
    let app = mcp_app().await;

    // REST first: 20 analysis reads, then the tool gets the remaining ~10.
    let (session, key) = deck_user(&app, "mcp-analysis-share-1@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Shared" })).await;
    for i in 0..20 {
        assert_eq!(
            rest_status(&app, &session, deck_id, "stats").await,
            StatusCode::OK,
            "REST read {i}"
        );
    }
    let (refused_at, message) = calls_until_refused(&app, &key, deck_id).await;
    assert!(
        refused_at >= 10,
        "refused after only {refused_at} MCP calls"
    );
    assert!(
        refused_at < 16,
        "the tool has its own bucket ({refused_at} calls)"
    );
    assert!(message.contains("rate limited"), "{message}");
    assert_rest_limited(&app, &session, deck_id, "mana").await;
    let deck = structured(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(deck["deck"]["name"], "Shared");

    // MCP first: 20 tool calls, then REST gets the remaining ~10.
    let (session, key) = deck_user(&app, "mcp-analysis-share-2@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Shared too" })).await;
    for i in 0..20 {
        let result = raw(&app, &key, deck_id, "tokens").await;
        assert_eq!(result["isError"], false, "MCP call {i}: {result:?}");
    }
    let mut passed = 0;
    while rest_status(&app, &session, deck_id, "tokens").await == StatusCode::OK {
        passed += 1;
        assert!(passed < 16, "REST has its own bucket ({passed} reads)");
    }
    assert!(passed >= 10, "limited after only {passed} REST reads");
    let message = tool_error(&raw(&app, &key, deck_id, "tokens").await);
    assert!(message.contains("rate limited"), "{message}");
}

// ---------- legality, precons and public decks ----------

const JUMPSTART_SLUG: &str = "dummy-base-set-jumpstart-ember-dmb";

/// The fields of each kind's compact answer that must equal its REST read's — the same
/// comparisons as the own-deck test above, compacted so every source can run them.
fn assert_kind_matches(kind: &str, ours: &Value, theirs: &Value) {
    let same = |ours: &Value, theirs: &Value, fields: &[&str], what: &str| {
        for field in fields {
            assert_eq!(ours[*field], theirs[*field], "{what}.{field}");
        }
    };
    match kind {
        "stats" => {
            for side in ["deck", "library"] {
                same(
                    &ours[side],
                    &theirs[side],
                    &[
                        "total_copies",
                        "unique_cards",
                        "land_copies",
                        "average_mana_value",
                    ],
                    side,
                );
            }
            same(
                &ours["odds"],
                &theirs["odds"],
                &[
                    "name",
                    "copies",
                    "library_size",
                    "cards_seen",
                    "at_least_one",
                    "curve",
                ],
                "odds",
            );
        }
        "legality" => {
            let theirs = &theirs["data"];
            if theirs.is_null() {
                assert!(ours.is_null(), "{ours:?}");
                return;
            }
            assert_eq!(ours["format"], theirs["format_label"]);
            same(
                ours,
                theirs,
                &["legal", "violations", "unknown_count"],
                "legality",
            );
            let issues: Vec<(Value, Value, Value)> = theirs["issues"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| {
                    (
                        i["name"].clone(),
                        i["status"].clone(),
                        i["quantity"].clone(),
                    )
                })
                .collect();
            let listed: Vec<(Value, Value, Value)> = ours["issues"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| {
                    (
                        i["name"].clone(),
                        i["status"].clone(),
                        i["quantity"].clone(),
                    )
                })
                .collect();
            assert_eq!(listed, issues);
            assert!(ours.get("card_statuses").is_none(), "{ours:?}");
        }
        "mana" => same(
            ours,
            theirs,
            &[
                "deck_size",
                "table_size",
                "library_size",
                "land_count",
                "caveats",
            ],
            "mana",
        ),
        "roles" => {
            same(ours, theirs, &["card_count", "unclassified_count"], "roles");
            for (ours, theirs) in ours["roles"]
                .as_array()
                .unwrap()
                .iter()
                .zip(theirs["roles"].as_array().unwrap())
            {
                same(ours, theirs, &["role", "count", "copies"], "role");
            }
        }
        "bracket" => {
            let theirs = &theirs["data"];
            if theirs.is_null() {
                assert!(ours.is_null(), "{ours:?}");
                return;
            }
            same(
                ours,
                theirs,
                &[
                    "bracket",
                    "label",
                    "reasons",
                    "caveats",
                    "exhibition_possible",
                    "rules_as_of",
                    "rules_source",
                ],
                "bracket",
            );
            assert!(ours["note"].as_str().unwrap().contains("a floor"));
        }
        "tokens" => {
            assert_eq!(ours["unchecked_count"], theirs["unchecked_count"]);
            assert_eq!(ours["total"], theirs["tokens"].as_array().unwrap().len());
            assert_eq!(ids(&ours["tokens"], "key"), ids(&theirs["tokens"], "key"));
        }
        "combos" => {
            same(
                ours,
                theirs,
                &["available", "combo_count", "almost_count"],
                "combos",
            );
            for list in ["combos", "almost"] {
                assert_eq!(ids(&ours[list], "id"), ids(&theirs[list], "id"), "{list}");
            }
        }
        "pricing" => {
            same(
                ours,
                theirs,
                &[
                    "total_usd",
                    "cheapest_total_usd",
                    "saving_usd",
                    "unpriced_count",
                ],
                "pricing",
            );
            assert_eq!(
                ours["line_count"],
                theirs["lines"].as_array().unwrap().len()
            );
        }
        "odds" => {
            same(
                ours,
                theirs,
                &[
                    "probability",
                    "cards_seen",
                    "curve",
                    "library_size",
                    "command_zone_copies",
                    "is_floor",
                    "caveats",
                ],
                "odds",
            );
            let rest_conditions = theirs["conditions"].as_array().unwrap();
            assert_eq!(
                ours["conditions"].as_array().unwrap().len(),
                rest_conditions.len()
            );
            for (ours, theirs) in ours["conditions"]
                .as_array()
                .unwrap()
                .iter()
                .zip(rest_conditions)
            {
                same(
                    ours,
                    theirs,
                    &["label", "min", "max", "copies", "probability", "is_floor"],
                    "odds condition",
                );
                assert_eq!(ours["group"], theirs["group"]["kind"]);
            }
        }
        "goldfish" => {
            same(
                ours,
                theirs,
                &["seed", "mulligans", "to_bottom", "library_size"],
                "hand",
            );
            assert_eq!(ids(&ours["hand"], "id"), ids(&theirs["hand"], "id"));
        }
        other => panic!("no comparison for {other}"),
    }
}

/// The REST tail for a kind (`goldfish` seeded, so the two hands can be compared).
fn rest_tail(kind: &str) -> &str {
    match kind {
        "goldfish" => "goldfish?seed=4242&mulligans=1",
        "odds" => "odds?conditions=2%3Alands%3B1%3Arole%3Aramp&cards_seen=9",
        other => other,
    }
}

/// The tool arguments a kind's comparison runs with.
fn kind_arguments(kind: &str) -> Value {
    match kind {
        "goldfish" => json!({ "kind": kind, "seed": 4242, "mulligans": 1 }),
        "odds" => json!({ "kind": kind, "cards_seen": 9, "conditions": [
            { "group": "lands", "min": 2 },
            { "group": "role", "role": "ramp" },
        ] }),
        _ => json!({ "kind": kind }),
    }
}

#[tokio::test]
async fn legality_on_an_own_deck_is_the_rest_verdict_in_get_decks_shape() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-analysis-legality@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "from_precon": COMMANDER_SLUG })).await;
    // An off-colour card makes the verdict say something.
    let added = call(
        &app,
        &key,
        "add_deck_cards",
        json!({ "deck_id": deck_id, "items": [{ "card_id": BLUE_DRAKE, "section": "Deck" }] }),
    )
    .await;
    structured(&added);

    let legality = analyse(&app, &key, deck_id, "legality", json!({})).await;
    let rest_legality = rest(&app, &session, deck_id, "legality").await;
    assert_kind_matches("legality", &legality, &rest_legality);
    assert!(
        legality.is_object(),
        "a Commander deck is judged: {legality:?}"
    );
    // The very shape — and verdict — get_deck embeds.
    let deck = structured(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(legality, deck["legality"]);

    // A deck with no tracked format: null, never "illegal".
    let open = new_deck(&app, &key, json!({ "name": "No format" })).await;
    let none = analyse(&app, &key, open, "legality", json!({})).await;
    assert!(none.is_null(), "{none:?}");
    assert!(rest(&app, &session, open, "legality").await["data"].is_null());
}

#[tokio::test]
async fn a_precon_is_analysed_like_its_rest_page() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-analysis-precon@example.com").await;

    for kind in [
        "stats", "odds", "legality", "mana", "roles", "bracket", "tokens", "combos", "goldfish",
    ] {
        let mut arguments = kind_arguments(kind);
        arguments["precon"] = json!(COMMANDER_SLUG);
        let out = structured(&call(&app, &key, TOOL, arguments).await);
        assert_eq!(out["precon"], COMMANDER_SLUG, "{out:?}");
        assert_eq!(out["kind"], kind);
        assert!(out.get("deck_id").is_none(), "{out:?}");
        assert!(out.get("handle").is_none(), "{out:?}");
        let (status, _, theirs) = send(
            &app,
            get(&format!(
                "/api/games/mtg/precons/{COMMANDER_SLUG}/{}",
                rest_tail(kind)
            )),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{kind}: {theirs:?}");
        assert_kind_matches(kind, &out[kind], &theirs);
    }

    // A Commander precon is judged as Commander; a Jumpstart theme states no format, so its
    // legality and bracket are null (not "illegal", not bracket 1).
    let verdict = structured(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "precon": COMMANDER_SLUG, "kind": "legality" }),
        )
        .await,
    );
    assert_eq!(verdict["legality"]["format"], "Commander", "{verdict:?}");
    for kind in ["legality", "bracket"] {
        let out = structured(
            &call(
                &app,
                &key,
                TOOL,
                json!({ "precon": JUMPSTART_SLUG, "kind": kind }),
            )
            .await,
        );
        assert!(out[kind].is_null(), "{kind}: {out:?}");
    }

    // A precon's analysis is its copy's: the deck "Copy to my decks" makes reports the same.
    let copy = new_deck(&app, &key, json!({ "from_precon": COMMANDER_SLUG })).await;
    for kind in ["legality", "roles"] {
        let precon = structured(
            &call(
                &app,
                &key,
                TOOL,
                json!({ "precon": COMMANDER_SLUG, "kind": kind }),
            )
            .await,
        );
        let deck = analyse(&app, &key, copy, kind, json!({})).await;
        assert_eq!(precon[kind]["legal"], deck["legal"], "{kind}");
        assert_eq!(precon[kind]["card_count"], deck["card_count"], "{kind}");
    }

    // An unknown slug is the precon routes' own not-found.
    let message = tool_error(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "precon": "no-such-precon", "kind": "stats" }),
        )
        .await,
    );
    assert_eq!(message, "preconstructed deck not found");
}

/// A user with a handle and one public Commander deck (copied from the dummy precon):
/// `(handle, deck_id, session, key)`.
async fn public_deck_owner(
    app: &TestApp,
    email: &str,
    name: &str,
) -> (String, i64, String, String) {
    let (session, key) = deck_user(app, email).await;
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &session,
            json!({ "username": name }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let handle = body["handle"].as_str().expect("a handle").to_string();
    let deck_id = new_deck(app, &key, json!({ "from_precon": COMMANDER_SLUG })).await;
    set_public(app, &session, deck_id, true).await;
    (handle, deck_id, session, key)
}

async fn set_public(app: &TestApp, session: &str, deck_id: i64, public: bool) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            session,
            json!({ "public": public }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

#[tokio::test]
async fn a_public_deck_is_analysed_like_its_share() {
    let app = mcp_app().await;
    let (handle, deck_id, _, _) =
        public_deck_owner(&app, "mcp-analysis-pub-owner@example.com", "pubowner").await;
    let (_, key) = deck_user(&app, "mcp-analysis-pub-reader@example.com").await;

    for kind in [
        "stats", "odds", "legality", "mana", "roles", "bracket", "tokens", "combos", "pricing",
        "goldfish",
    ] {
        let mut arguments = kind_arguments(kind);
        arguments["deck_id"] = json!(deck_id);
        arguments["handle"] = json!(handle);
        let out = structured(&call(&app, &key, TOOL, arguments).await);
        assert_eq!(out["deck_id"], deck_id, "{out:?}");
        assert_eq!(out["handle"], handle.as_str());
        assert!(out.get("precon").is_none(), "{out:?}");
        let (status, _, theirs) = send(
            &app,
            get(&format!(
                "/api/u/{handle}/decks/{deck_id}/{}",
                rest_tail(kind)
            )),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{kind}: {theirs:?}");
        assert_kind_matches(kind, &out[kind], &theirs);
        if kind == "pricing" {
            // Section names, not ids, as on the owner's own pricing rows.
            assert!(
                out[kind]["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|l| l["section"].as_str().is_some_and(|s| !s.is_empty())),
                "{out:?}"
            );
        }
    }

    // Suggestions read the caller's collection: refused for someone else's deck, before
    // anything is read, naming the kinds a public deck has.
    let message = tool_error(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "deck_id": deck_id, "handle": handle, "kind": "suggestions" }),
        )
        .await,
    );
    assert!(
        message.contains("only for the user's own decks"),
        "{message}"
    );
    assert!(message.contains("stats, odds, legality"), "{message}");
}

#[tokio::test]
async fn a_private_or_unknown_public_deck_is_one_not_found() {
    let app = mcp_app().await;
    let (handle, deck_id, session, _) =
        public_deck_owner(&app, "mcp-analysis-priv-owner@example.com", "privowner").await;
    let (other_handle, other_deck, _, _) =
        public_deck_owner(&app, "mcp-analysis-priv-other@example.com", "privother").await;
    let private = deck_id;
    let (_, key) = deck_user(&app, "mcp-analysis-priv-reader@example.com").await;
    let analyse_public = |handle: String, deck_id: i64| {
        let (app, key) = (&app, &key);
        async move {
            tool_error(
                &call(
                    app,
                    key,
                    TOOL,
                    json!({ "deck_id": deck_id, "handle": handle, "kind": "roles" }),
                )
                .await,
            )
        }
    };

    // Made private again: the same not-found as an unknown deck or handle.
    set_public(&app, &session, private, false).await;
    for (handle, deck_id) in [
        (handle.clone(), private),
        (handle.clone(), 999_999),
        // A real public deck under someone else's handle.
        (handle.clone(), other_deck),
        (other_handle.clone(), private),
        ("nobody-0001".to_string(), other_deck),
        ("not a handle".to_string(), other_deck),
    ] {
        assert_eq!(
            analyse_public(handle.clone(), deck_id).await,
            "deck not found",
            "{handle} / {deck_id}"
        );
    }
    // REST's share answers the same 404 for it.
    let (status, _, _) = send(&app, get(&format!("/api/u/{handle}/decks/{private}/roles"))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn sources_and_kinds_are_validated_before_any_charge() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-analysis-sources@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Sources" })).await;
    let refused = |arguments: Value| {
        let (app, key) = (&app, &key);
        async move { tool_error(&call(app, key, TOOL, arguments).await) }
    };

    for arguments in [
        json!({ "kind": "stats" }),
        json!({ "kind": "stats", "deck_id": deck_id, "precon": COMMANDER_SLUG }),
        json!({ "kind": "stats", "deck_id": deck_id, "handle": "a-0001", "precon": "x" }),
        json!({ "kind": "stats", "handle": "a-0001", "precon": COMMANDER_SLUG }),
    ] {
        let message = refused(arguments.clone()).await;
        assert!(
            message.starts_with("give exactly one source"),
            "{arguments:?}: {message}"
        );
    }
    let message = refused(json!({ "kind": "stats", "handle": "a-0001" })).await;
    assert!(message.contains("deck_id"), "{message}");
    let message = refused(json!({ "kind": "stats", "precon": "x".repeat(201) })).await;
    assert!(message.contains("precon"), "{message}");
    let message =
        refused(json!({ "kind": "stats", "deck_id": deck_id, "handle": "x".repeat(26) })).await;
    assert!(message.contains("handle"), "{message}");

    // A kind the source does not have names the ones it does.
    for (kind, contains) in [
        ("pricing", "is not available for a precon"),
        ("suggestions", "only for the user's own decks"),
    ] {
        let message = refused(json!({ "kind": kind, "precon": COMMANDER_SLUG })).await;
        assert!(message.contains(contains), "{kind}: {message}");
        assert!(
            message
                .contains("stats, odds, legality, mana, roles, bracket, tokens, combos, goldfish"),
            "{kind}: {message}"
        );
    }

    // Thirty-five refused calls later the analysis budget is untouched.
    for _ in 0..35 {
        refused(json!({ "kind": "pricing", "precon": COMMANDER_SLUG })).await;
    }
    let roles = analyse(&app, &key, deck_id, "roles", json!({})).await;
    assert_eq!(roles["card_count"], 0);
}

#[tokio::test]
async fn precon_and_public_analysis_spend_the_same_budget() {
    let app = mcp_app().await;
    let (handle, public_id, _, _) =
        public_deck_owner(&app, "mcp-analysis-budget-owner@example.com", "budgetowner").await;
    let (session, key) = deck_user(&app, "mcp-analysis-budget@example.com").await;
    let own = new_deck(&app, &key, json!({ "name": "Mine" })).await;

    // Alternate precon and public-deck reads until one is refused: the one Analytics
    // bucket, burst 30.
    let mut refused = None;
    for sent in 0..60 {
        let arguments = if sent % 2 == 0 {
            json!({ "precon": COMMANDER_SLUG, "kind": "roles" })
        } else {
            json!({ "deck_id": public_id, "handle": handle, "kind": "roles" })
        };
        let result = call(&app, &key, TOOL, arguments).await;
        if result["isError"] == true {
            refused = Some((sent, tool_error(&result)));
            break;
        }
    }
    let (refused_at, message) = refused.expect("the analysis class never limited the tool");
    assert!(refused_at >= 30, "refused after only {refused_at} calls");
    assert!(refused_at < 36, "refused only after {refused_at} calls");
    assert!(message.contains("nothing was computed"), "{message}");
    // Refused before any lookup: an unknown precon gets the refusal, not "not found" ...
    let message = tool_error(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "precon": "no-such-precon", "kind": "stats" }),
        )
        .await,
    );
    assert!(message.contains("rate limited"), "{message}");
    // ... and the owner's REST analysis shares the empty bucket.
    assert_rest_limited(&app, &session, own, "roles").await;
}

// ---------- the library and hand inputs ----------

/// A deck's sections as REST lists them: `(id, name)` in display order.
async fn deck_sections(app: &TestApp, session: &str, deck_id: i64) -> Vec<(i64, String)> {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), session),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .map(|s| {
            (
                s["id"].as_i64().expect("an id"),
                s["name"].as_str().expect("a name").to_string(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_library_and_hand_inputs_reach_the_rest_cores() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-analysis-library@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "from_precon": COMMANDER_SLUG })).await;
    let sections = deck_sections(&app, &session, deck_id).await;
    assert!(sections.len() >= 2, "{sections:?}");
    // Every section, the command zone included — named in lower case, which resolves.
    let names: Vec<String> = sections.iter().map(|(_, n)| n.to_lowercase()).collect();
    let id_list = sections
        .iter()
        .map(|(id, _)| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let display: Vec<&str> = sections.iter().map(|(_, n)| n.as_str()).collect();

    // stats: the library REST builds from the same ids, named back.
    let stats = analyse(&app, &key, deck_id, "stats", json!({ "sections": names })).await;
    let rest_stats = rest(
        &app,
        &session,
        deck_id,
        &format!("stats?sections={id_list}"),
    )
    .await;
    assert_eq!(
        stats["library"]["total_copies"],
        rest_stats["library"]["total_copies"]
    );
    assert_eq!(
        stats["odds"]["library_size"],
        rest_stats["odds"]["library_size"]
    );
    assert_eq!(stats["library_sections"], json!(display));
    // The default library leaves the command zone out, and says which sections it used.
    let default = analyse(&app, &key, deck_id, "stats", json!({})).await;
    assert!(
        default["library"]["total_copies"].as_i64() < stats["library"]["total_copies"].as_i64()
    );
    assert!(default["library_sections"].as_array().unwrap().len() < sections.len());

    // goldfish: draws, opening and sections reach the core — REST's hand for the same query.
    let tail = format!("goldfish?seed=777&mulligans=1&draws=3&opening=8&sections={id_list}");
    let hand = analyse(
        &app,
        &key,
        deck_id,
        "goldfish",
        json!({ "seed": 777, "mulligans": 1, "draws": 3, "opening": 8, "sections": names }),
    )
    .await;
    let rest_hand = rest(&app, &session, deck_id, &tail).await;
    assert_eq!(ids(&hand["hand"], "id"), ids(&rest_hand["hand"], "id"));
    assert_eq!(hand["hand"].as_array().unwrap().len(), 11);
    assert_eq!(
        (hand["draws"].clone(), hand["opening"].clone()),
        (json!(3), json!(8))
    );
    assert_eq!(hand["library_total"], rest_hand["library_total"]);
    assert_eq!(hand["to_bottom"], 1);
    assert_eq!(hand["sections"], json!(display));

    // bottom: the London mulligan's card goes under, exactly as REST bottoms it.
    let bottom = hand["hand"][0]["id"].as_str().expect("a card").to_string();
    let bottomed = analyse(
        &app,
        &key,
        deck_id,
        "goldfish",
        json!({ "seed": 777, "mulligans": 1, "opening": 8, "sections": names, "bottom": [bottom] }),
    )
    .await;
    let rest_bottomed = rest(
        &app,
        &session,
        deck_id,
        &format!("goldfish?seed=777&mulligans=1&opening=8&sections={id_list}&bottom={bottom}"),
    )
    .await;
    assert_eq!(ids(&bottomed["bottomed"], "id"), [bottom.clone()]);
    assert_eq!(
        ids(&bottomed["hand"], "id"),
        ids(&rest_bottomed["hand"], "id")
    );
    assert_eq!(bottomed["hand"].as_array().unwrap().len(), 7);
    assert_eq!(bottomed["to_bottom"], 0);

    // A card not in the hand is the core's 422, as a tool failure.
    let message = tool_error(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "deck_id": deck_id, "kind": "goldfish", "seed": 777, "mulligans": 1,
                    "bottom": ["no-such-card"] }),
        )
        .await,
    );
    assert!(message.contains("not in the hand"), "{message}");
    // An unknown section is refused, naming the deck's sections.
    let message = tool_error(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "deck_id": deck_id, "kind": "stats", "sections": ["Nope"] }),
        )
        .await,
    );
    assert!(message.contains("no section named 'Nope'"), "{message}");
    assert!(message.contains(&display.join(", ")), "{message}");
    // Another user's deck is "deck not found" — never a list of its sections.
    let (_, other) = deck_user(&app, "mcp-analysis-library-other@example.com").await;
    let message = tool_error(
        &call(
            &app,
            &other,
            TOOL,
            json!({ "deck_id": deck_id, "kind": "goldfish", "sections": ["Nope"] }),
        )
        .await,
    );
    assert_eq!(message, "deck not found");

    // A precon's sections are its fixed vocabulary.
    let precon = structured(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "precon": COMMANDER_SLUG, "kind": "stats", "sections": ["Command zone", "Deck"] }),
        )
        .await,
    );
    let (status, _, rest_precon) = send(
        &app,
        get(&format!(
            "/api/games/mtg/precons/{COMMANDER_SLUG}/stats?sections=0,1"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest_precon:?}");
    assert_eq!(
        precon["stats"]["library"]["total_copies"],
        rest_precon["library"]["total_copies"]
    );
    assert_eq!(
        precon["stats"]["library_sections"],
        json!(["Command zone", "Deck"])
    );
    let message = tool_error(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "precon": COMMANDER_SLUG, "kind": "goldfish", "sections": ["Mainboard"] }),
        )
        .await,
    );
    assert!(
        message.contains("Command zone, Deck, Sideboard"),
        "{message}"
    );
}

#[tokio::test]
async fn a_public_decks_hand_takes_every_input() {
    let app = mcp_app().await;
    let (handle, deck_id, session, _) =
        public_deck_owner(&app, "mcp-analysis-pub-hand@example.com", "pubhand").await;
    let sections = deck_sections(&app, &session, deck_id).await;
    let (_, key) = deck_user(&app, "mcp-analysis-pub-hand-reader@example.com").await;
    let (first_id, first_name) = sections[0].clone();

    let out = structured(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "deck_id": deck_id, "handle": handle, "kind": "goldfish", "seed": 99,
                    "draws": 2, "opening": 5, "sections": [first_name] }),
        )
        .await,
    );
    let (status, _, theirs) = send(
        &app,
        get(&format!(
            "/api/u/{handle}/decks/{deck_id}/goldfish?seed=99&draws=2&opening=5&sections={first_id}"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{theirs:?}");
    assert_eq!(
        ids(&out["goldfish"]["hand"], "id"),
        ids(&theirs["hand"], "id")
    );
    assert_eq!(out["goldfish"]["sections"], json!([first_name]));
    assert_eq!(out["goldfish"]["library_total"], theirs["library_total"]);
}

/// The odds kind end to end on one of the user's own decks: the REST read's answer for the
/// same conditions, a section group by name, a foreign deck's one not-found — and the
/// conditions refused (before the charge) under every other kind, which the unit tests pin.
#[tokio::test]
async fn odds_conditions_reach_the_rest_core() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-analysis-odds@example.com").await;
    let (_, other) = deck_user(&app, "mcp-analysis-odds-b@example.com").await;
    let deck_id = new_deck(&app, &key, json!({ "from_precon": COMMANDER_SLUG })).await;

    let odds = analyse(&app, &key, deck_id, "odds", kind_arguments("odds")).await;
    let rest_odds = rest(&app, &session, deck_id, rest_tail("odds")).await;
    assert_kind_matches("odds", &odds, &rest_odds);
    assert_eq!(odds["conditions"][1]["role"], "ramp");
    assert_eq!(odds["is_floor"], true);
    assert!(
        odds["library_sections"]
            .as_array()
            .is_some_and(|s| !s.is_empty())
    );

    // A cards group, a section group and a library override, by name.
    let sections = deck_sections(&app, &session, deck_id).await;
    let (_, first_name) = sections
        .iter()
        .find(|(_, name)| name != "Commander")
        .expect("a section besides the command zone")
        .clone();
    let out = analyse(
        &app,
        &key,
        deck_id,
        "odds",
        json!({
            "sections": [first_name.clone()],
            "conditions": [
                { "group": "section", "section": first_name.to_lowercase(), "min": 1 },
                { "group": "cards", "names": ["No Such Card"], "min": 0, "max": 0 },
            ],
        }),
    )
    .await;
    assert_eq!(out["library_sections"], json!([first_name]));
    assert_eq!(out["conditions"][0]["copies"], out["library_size"]);
    assert_eq!(
        out["conditions"][1]["unmatched_names"],
        json!(["No Such Card"])
    );
    let message = tool_error(
        &call(
            &app,
            &key,
            TOOL,
            json!({ "deck_id": deck_id, "kind": "odds",
                    "conditions": [{ "group": "section", "section": "Nope" }] }),
        )
        .await,
    );
    assert!(message.contains("no section named"), "{message}");

    // Someone else's deck is the one not-found.
    let message = tool_error(
        &call(&app, &other, TOOL, {
            let mut arguments = kind_arguments("odds");
            arguments["deck_id"] = json!(deck_id);
            arguments
        })
        .await,
    );
    assert_eq!(message, "deck not found");
}
