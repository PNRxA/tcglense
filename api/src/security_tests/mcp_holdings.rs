//! The MCP server's holdings reads — `list_holdings` and `get_holdings_analysis` — driven
//! through the real router over the seeded dummy catalog (which carries about a year of daily
//! price history): every page and kind against the matching REST read (the tools call the
//! same cores, so the numbers must agree), the held-copy filters as arguments, the caps, a
//! public list by handle (an unknown handle and a private list are one not-found), isolation
//! between users, read-only credentials, and the **Analytics rate class** the analytics kinds
//! charge themselves — the bucket the REST breakdown / value-history / value-change / movers
//! routes drain (30 a minute) — while `summary` and `sets` stay General.
//!
//! The harness runs with rate limiting on, so every test keeps each user's analytics calls
//! (MCP and REST together) within the 30-call burst unless the limit is what it tests.

use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};

const LIST: &str = "list_holdings";
const ANALYSIS: &str = "get_holdings_analysis";

/// `n` priced card ids from the seeded catalog's listing.
async fn priced_ids(app: &TestApp, n: usize) -> Vec<String> {
    let (status, _, body) = send(app, get("/api/games/mtg/cards?page_size=50")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let ids: Vec<String> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["prices"]["usd"].is_string() && c["prices"]["usd_foil"].is_string())
        .take(n)
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        ids.len(),
        n,
        "the dummy catalog prices {n} cards in both finishes"
    );
    ids
}

/// Add cards over MCP, one call per item: `(id, quantity, foil)` each.
async fn hold(app: &TestApp, key: &str, list: &str, items: &[(&str, i64, bool)]) {
    for (id, quantity, foil) in items {
        let item = json!({ "card_id": id, "quantity": quantity, "foil": foil });
        structured(
            &call(
                app,
                key,
                "add_cards",
                json!({ "list": list, "items": [item] }),
            )
            .await,
        );
    }
}

/// A REST read as the session (200 asserted).
async fn rest(app: &TestApp, token: &str, path: &str) -> Value {
    let (status, _, body) = send(app, get_with_bearer(path, token)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
    body
}

/// An unauthenticated REST read (200 asserted).
async fn public(app: &TestApp, path: &str) -> Value {
    let (status, _, body) = send(app, get(path)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
    body
}

async fn list(app: &TestApp, key: &str, arguments: Value) -> Value {
    structured(&call(app, key, LIST, arguments).await)
}

/// One analysis kind's result (asserting the envelope).
async fn analyse(app: &TestApp, key: &str, kind: &str, extra: Value) -> Value {
    let mut arguments = extra;
    arguments["kind"] = json!(kind);
    let out = structured(&call(app, key, ANALYSIS, arguments).await);
    assert_eq!(out["kind"], kind, "{out:?}");
    out[kind].clone()
}

/// A tool call's raw result (success or tool error).
async fn raw(app: &TestApp, key: &str, tool: &str, arguments: Value) -> Value {
    call(app, key, tool, arguments).await
}

/// `(id, quantity, foil_quantity)` per row, from an MCP page and a REST page.
fn mcp_rows(page: &Value) -> Vec<(Value, Value, Value)> {
    page["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["id"].clone(),
                c["quantity"].clone(),
                c["foil_quantity"].clone(),
            )
        })
        .collect()
}

fn rest_rows(page: &Value) -> Vec<(Value, Value, Value)> {
    page["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["card"]["id"].clone(),
                e["quantity"].clone(),
                e["foil_quantity"].clone(),
            )
        })
        .collect()
}

/// Give the session's user a username; answers their handle.
async fn name(app: &TestApp, session: &str, username: &str) -> String {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            session,
            json!({ "username": username }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["handle"].as_str().unwrap().to_string()
}

/// Flip one of the session's lists (`collection` / `wishlist`) public.
async fn share(app: &TestApp, session: &str, list: &str) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/{list}/mtg/visibility"),
            session,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

#[tokio::test]
async fn list_holdings_pages_like_the_rest_listing() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-hold-list@example.com", "read_write").await;
    let ids = priced_ids(&app, 4).await;
    hold(
        &app,
        &key,
        "collection",
        &[
            (&ids[0], 3, false),
            (&ids[1], 1, false),
            (&ids[1], 2, true),
            (&ids[2], 1, true),
            (&ids[3], 5, false),
        ],
    )
    .await;

    // Default order (most recently changed first), two pages of three.
    let first = list(&app, &key, json!({ "limit": 3 })).await;
    let rest_first = rest(&app, &session, "/api/collection/mtg?page_size=3").await;
    assert_eq!(first["list"], "collection");
    assert!(first["handle"].is_null());
    assert_eq!(mcp_rows(&first), rest_rows(&rest_first));
    assert_eq!(
        (first["total"].clone(), first["has_more"].clone()),
        (json!(4), json!(true))
    );
    let card = &first["cards"][0];
    let rest_card = &rest_first["data"][0]["card"];
    for field in [
        "name",
        "set_code",
        "collector_number",
        "type_line",
        "mana_cost",
    ] {
        assert_eq!(card[field], rest_card[field], "{field}");
    }
    assert_eq!(card["usd"], rest_card["prices"]["usd"]);
    assert_eq!(card["usd_foil"], rest_card["prices"]["usd_foil"]);
    assert!(
        card["url"].as_str().unwrap().ends_with(&format!(
            "/cards/mtg/cards/{}",
            card["id"].as_str().unwrap()
        )),
        "{card:?}"
    );
    let second = list(&app, &key, json!({ "limit": 3, "page": 2 })).await;
    let rest_second = rest(&app, &session, "/api/collection/mtg?page_size=3&page=2").await;
    assert_eq!(mcp_rows(&second), rest_rows(&rest_second));
    assert_eq!(second["has_more"], false);

    // Sort, and the held-copy filters — arguments, never query terms.
    for (arguments, query) in [
        (json!({ "sort": "quantity" }), "sort=quantity"),
        (
            json!({ "sort": "name", "dir": "desc" }),
            "sort=name&dir=desc",
        ),
        (json!({ "finish": "foil" }), "finish=foil"),
        (json!({ "min_copies": 3 }), "min_copies=3"),
        (
            json!({ "finish": "regular", "max_copies": 1 }),
            "finish=regular&max_copies=1",
        ),
    ] {
        let ours = list(&app, &key, arguments.clone()).await;
        let theirs = rest(&app, &session, &format!("/api/collection/mtg?{query}")).await;
        assert_eq!(mcp_rows(&ours), rest_rows(&theirs), "{arguments}");
        assert_eq!(ours["total"], theirs["total"], "{arguments}");
    }
    let foils = list(&app, &key, json!({ "finish": "foil" })).await;
    assert_eq!(foils["total"], 2);

    // A search-syntax query and a set scope narrow like the listing's `q` and `set`.
    let set_code = first["cards"][0]["set_code"].as_str().unwrap().to_string();
    let ours = list(&app, &key, json!({ "set": set_code.to_uppercase() })).await;
    let theirs = rest(
        &app,
        &session,
        &format!("/api/collection/mtg?set={set_code}"),
    )
    .await;
    assert_eq!(mcp_rows(&ours), rest_rows(&theirs));
    let name = first["cards"][0]["name"].as_str().unwrap().to_string();
    let ours = list(&app, &key, json!({ "query": name })).await;
    assert!(ours["total"].as_u64().unwrap() >= 1, "{ours:?}");
    assert!(
        ours["cards"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] == json!(name))
    );

    // The wish list is its own list; another user sees none of this.
    hold(&app, &key, "wishlist", &[(&ids[2], 4, false)]).await;
    let wanted = list(&app, &key, json!({ "list": "wishlist" })).await;
    assert_eq!(wanted["list"], "wishlist");
    assert_eq!(
        mcp_rows(&wanted),
        rest_rows(&rest(&app, &session, "/api/wishlist/mtg").await)
    );
    assert_eq!(wanted["total"], 1);
    let (_, other) = user_with_key(&app, "mcp-hold-list-2@example.com", "read").await;
    let theirs = list(&app, &other, json!({})).await;
    assert_eq!(theirs["total"], 0);
    assert!(theirs["cards"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn list_holdings_refuses_bad_arguments_whole() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-hold-caps@example.com", "read").await;
    for (arguments, phrase) in [
        (json!({ "limit": 0 }), "limit must be between 1 and 100"),
        (json!({ "limit": 101 }), "limit must be between 1 and 100"),
        (json!({ "page": 0 }), "page must be between 1 and 10000"),
        (
            json!({ "page": 10_001 }),
            "page must be between 1 and 10000",
        ),
        (
            json!({ "query": "q".repeat(1001) }),
            "query must be at most 1000",
        ),
        (json!({ "set": "s".repeat(21) }), "set must be at most 20"),
        (
            json!({ "handle": "h".repeat(26) }),
            "handle must be at most 25",
        ),
        (
            json!({ "min_copies": -1 }),
            "min_copies must not be negative",
        ),
        (
            json!({ "min_copies": 3, "max_copies": 2 }),
            "max_copies must be at least min_copies",
        ),
        (json!({ "game": "nope" }), "unknown game"),
    ] {
        let message = tool_error(&raw(&app, &key, LIST, arguments.clone()).await);
        assert!(message.contains(phrase), "{arguments}: {message}");
    }
}

#[tokio::test]
async fn a_handle_reads_only_a_public_list() {
    let app = mcp_app().await;
    let (owner_session, owner_key) =
        user_with_key(&app, "mcp-hold-owner@example.com", "read_write").await;
    let ids = priced_ids(&app, 2).await;
    hold(
        &app,
        &owner_key,
        "collection",
        &[(&ids[0], 2, false), (&ids[1], 1, true)],
    )
    .await;
    hold(&app, &owner_key, "wishlist", &[(&ids[1], 3, false)]).await;
    let handle = name(&app, &owner_session, "hoarder").await;
    share(&app, &owner_session, "collection").await;
    let (_, key) = user_with_key(&app, "mcp-hold-reader@example.com", "read").await;

    // The public collection: the public route's page, summary and sets.
    let ours = list(&app, &key, json!({ "handle": handle })).await;
    assert_eq!(ours["handle"], json!(handle));
    let theirs = public(&app, &format!("/api/u/{handle}/mtg")).await;
    assert_eq!(mcp_rows(&ours), rest_rows(&theirs));
    assert_eq!(ours["total"], 2);
    let summary = analyse(&app, &key, "summary", json!({ "handle": handle })).await;
    let theirs = public(&app, &format!("/api/u/{handle}/mtg/summary")).await;
    assert_eq!(summary["unique_cards"], theirs["unique_cards"]);
    assert_eq!(summary["total_copies"], theirs["total_cards"]);
    assert_eq!(summary["total_value_usd"], theirs["total_value_usd"]);
    let sets = analyse(&app, &key, "sets", json!({ "handle": handle })).await;
    let theirs = public(&app, &format!("/api/u/{handle}/mtg/sets")).await;
    assert_eq!(
        sets["total_sets"].as_u64().unwrap() as usize,
        theirs["data"].as_array().unwrap().len()
    );

    // The private wish list, an unknown handle and a malformed one: one not-found each way.
    let private = tool_error(
        &raw(
            &app,
            &key,
            LIST,
            json!({ "handle": handle, "list": "wishlist" }),
        )
        .await,
    );
    let unknown = tool_error(
        &raw(
            &app,
            &key,
            LIST,
            json!({ "handle": "nobody-0001", "list": "wishlist" }),
        )
        .await,
    );
    let malformed = tool_error(
        &raw(
            &app,
            &key,
            LIST,
            json!({ "handle": "not-a-handle", "list": "wishlist" }),
        )
        .await,
    );
    // Each echoes the handle it was given; past that, one message.
    let blank = |message: &str, handle: &str| message.replace(handle, "<handle>");
    assert_eq!(blank(&private, &handle), blank(&unknown, "nobody-0001"));
    assert_eq!(blank(&private, &handle), blank(&malformed, "not-a-handle"));
    assert!(private.contains("no public wish list found"), "{private}");
    let unknown_collection =
        tool_error(&raw(&app, &key, LIST, json!({ "handle": "nobody-0001" })).await);
    assert!(
        unknown_collection.contains("no public collection found"),
        "{unknown_collection}"
    );
    // The sealed products on the same list answer word for word as its cards do.
    for (arguments, cards) in [
        (json!({ "handle": handle, "list": "wishlist" }), &private),
        (json!({ "handle": "nobody-0001" }), &unknown_collection),
    ] {
        let sealed = tool_error(&raw(&app, &key, "list_product_holdings", arguments.clone()).await);
        assert_eq!(&sealed, cards, "{arguments}");
    }
    let unknown_summary = tool_error(
        &raw(
            &app,
            &key,
            ANALYSIS,
            json!({ "kind": "summary", "handle": "nobody-0001" }),
        )
        .await,
    );
    assert_eq!(unknown_summary, unknown_collection);
    let private_summary = tool_error(
        &raw(
            &app,
            &key,
            ANALYSIS,
            json!({ "kind": "summary", "list": "wishlist", "handle": handle }),
        )
        .await,
    );
    assert_eq!(private_summary, private);

    // Once shared, the wish list reads too.
    share(&app, &owner_session, "wishlist").await;
    let wanted = list(&app, &key, json!({ "handle": handle, "list": "wishlist" })).await;
    let theirs = public(&app, &format!("/api/u/{handle}/wishlist/mtg")).await;
    assert_eq!(mcp_rows(&wanted), rest_rows(&theirs));

    // Only the kinds a profile shares take a handle.
    for kind in ["breakdown", "value_history", "value_change", "movers"] {
        let message = tool_error(
            &raw(
                &app,
                &key,
                ANALYSIS,
                json!({ "kind": kind, "handle": handle }),
            )
            .await,
        );
        assert!(
            message.contains("`handle` applies only to"),
            "{kind}: {message}"
        );
    }
}

#[tokio::test]
async fn summary_sets_and_breakdown_match_rest_on_both_lists() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-hold-analysis@example.com", "read_write").await;
    let ids = priced_ids(&app, 3).await;
    hold(
        &app,
        &key,
        "collection",
        &[(&ids[0], 2, false), (&ids[1], 1, true), (&ids[2], 4, false)],
    )
    .await;
    hold(&app, &key, "wishlist", &[(&ids[0], 1, true)]).await;

    for (list, base) in [
        ("collection", "/api/collection/mtg"),
        ("wishlist", "/api/wishlist/mtg"),
    ] {
        let summary = analyse(&app, &key, "summary", json!({ "list": list })).await;
        let theirs = rest(&app, &session, &format!("{base}/summary")).await;
        assert_eq!(summary["unique_cards"], theirs["unique_cards"], "{list}");
        assert_eq!(summary["total_copies"], theirs["total_cards"], "{list}");
        assert_eq!(
            summary["total_value_usd"], theirs["total_value_usd"],
            "{list}"
        );
        assert_eq!(
            summary["bulk_value_usd"], theirs["bulk_value_usd"],
            "{list}"
        );
        assert!(summary["set"].is_null());

        let sets = analyse(&app, &key, "sets", json!({ "list": list })).await;
        let theirs = rest(&app, &session, &format!("{base}/sets")).await;
        let tiles = theirs["data"].as_array().unwrap();
        assert_eq!(sets["total_sets"].as_u64().unwrap() as usize, tiles.len());
        assert_eq!(sets["has_more"], false);
        for (ours, tile) in sets["sets"].as_array().unwrap().iter().zip(tiles) {
            assert_eq!(ours["code"], tile["code"]);
            assert_eq!(ours["set_cards"], tile["card_count"]);
            assert_eq!(ours["held_cards"], tile["owned_cards"]);
            assert_eq!(ours["held_copies"], tile["owned_copies"]);
            assert_eq!(ours["held_value_usd"], tile["owned_value_usd"]);
            // What each set lacks rides the collection's rows only (always present).
            if list == "collection" {
                assert!(ours["missing_cards"].is_u64(), "{ours:?}");
            } else {
                assert!(ours["missing_cards"].is_null(), "{ours:?}");
                assert!(ours["missing_value_usd"].is_null(), "{ours:?}");
            }
        }

        let breakdown = analyse(&app, &key, "breakdown", json!({ "list": list })).await;
        let theirs = rest(&app, &session, &format!("{base}/breakdown")).await;
        for facet in ["rarity", "color", "card_type", "finish"] {
            assert_eq!(breakdown[facet], theirs[facet], "{list} {facet}");
        }
        assert_eq!(breakdown["unpriced_cards"], theirs["unpriced_cards"]);
        assert_eq!(
            breakdown["summary"]["total_value_usd"],
            theirs["summary"]["total_value_usd"]
        );
        let top: Vec<(Value, Value)> = breakdown["top"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["id"].clone(), t["value_usd"].clone()))
            .collect();
        let rest_top: Vec<(Value, Value)> = theirs["top"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["card"]["id"].clone(), t["value_usd"].clone()))
            .collect();
        assert_eq!(top, rest_top, "{list}");
    }

    // A set-scoped summary is the REST `?set=` read.
    let tiles = rest(&app, &session, "/api/collection/mtg/sets").await;
    let code = tiles["data"][0]["code"].as_str().unwrap().to_string();
    let summary = analyse(&app, &key, "summary", json!({ "set": code.to_uppercase() })).await;
    let theirs = rest(
        &app,
        &session,
        &format!("/api/collection/mtg/summary?set={code}"),
    )
    .await;
    assert_eq!(summary["set"], json!(code));
    assert_eq!(summary["unique_cards"], theirs["unique_cards"]);
    assert_eq!(summary["total_value_usd"], theirs["total_value_usd"]);
}

#[tokio::test]
async fn the_collection_analytics_match_rest() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-hold-history@example.com", "read_write").await;
    let ids = priced_ids(&app, 3).await;
    hold(
        &app,
        &key,
        "collection",
        &[(&ids[0], 2, false), (&ids[1], 1, true), (&ids[2], 1, false)],
    )
    .await;

    // value_history: the REST `range` series, oldest first, within the point cap.
    for (arguments, range) in [(json!({}), "30d"), (json!({ "range": "1y" }), "1y")] {
        let history = analyse(&app, &key, "value_history", arguments).await;
        let theirs = rest(
            &app,
            &session,
            &format!("/api/collection/mtg/value-history?range={range}"),
        )
        .await;
        assert_eq!(history["range"], range);
        assert_eq!(history["points"], theirs["data"], "{range}");
        assert_eq!(
            history["point_count"],
            theirs["data"].as_array().unwrap().len()
        );
        assert_eq!(history["truncated"], false);
        assert!(!history["points"].as_array().unwrap().is_empty(), "{range}");
    }

    // value_change: the REST payload itself.
    let change = analyse(&app, &key, "value_change", json!({})).await;
    assert_eq!(
        change,
        rest(
            &app,
            &session,
            "/api/collection/mtg/value-change?window=week"
        )
        .await
    );
    let change = analyse(&app, &key, "value_change", json!({ "window": "month" })).await;
    assert_eq!(change["window"], "month");

    // movers: one window's lists, single-copy figures.
    let movers = analyse(&app, &key, "movers", json!({ "window": "year" })).await;
    let theirs = rest(&app, &session, "/api/collection/mtg/movers?window=year").await;
    assert_eq!(movers["window"], "year");
    assert_eq!(movers["as_of"], theirs["as_of"]);
    for (ours, list) in [("card_gainers", "gainers"), ("card_losers", "losers")] {
        let ours: Vec<(Value, Value, Value)> = movers[ours]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (m["id"].clone(), m["change_usd"].clone(), m["foil"].clone()))
            .collect();
        let rest_list: Vec<(Value, Value, Value)> = theirs["year"][list]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["card"]["id"].clone(),
                    m["change_usd"].clone(),
                    m["foil"].clone(),
                )
            })
            .collect();
        assert_eq!(ours, rest_list, "{list}");
    }
    assert_eq!(
        movers["sealed_gainers"].as_array().unwrap().len(),
        theirs["sealed"]["year"]["gainers"]
            .as_array()
            .unwrap()
            .len()
    );

    // The wish list has no price analytics, and a kind's inputs stay with that kind.
    for kind in ["value_history", "value_change", "movers"] {
        let message = tool_error(
            &raw(
                &app,
                &key,
                ANALYSIS,
                json!({ "kind": kind, "list": "wishlist" }),
            )
            .await,
        );
        assert!(message.contains("collection only"), "{kind}: {message}");
    }
    let message = tool_error(
        &raw(
            &app,
            &key,
            ANALYSIS,
            json!({ "kind": "movers", "range": "1y" }),
        )
        .await,
    );
    assert!(message.contains("`range` applies only to"), "{message}");
}

#[tokio::test]
async fn read_only_credentials_read_everything() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-hold-ro@example.com", "read").await;
    let page = list(&app, &key, json!({})).await;
    assert_eq!(page["total"], 0);
    for kind in [
        "summary",
        "sets",
        "breakdown",
        "value_history",
        "value_change",
        "movers",
    ] {
        let result = raw(&app, &key, ANALYSIS, json!({ "kind": kind })).await;
        assert_eq!(result["isError"], false, "{kind}: {result:?}");
    }
    // An empty collection: nothing priced is `null`, never zero.
    let summary = analyse(&app, &key, "summary", json!({})).await;
    assert_eq!(summary["unique_cards"], 0);
    assert!(summary["total_value_usd"].is_null());
}

/// The first refused call of a loop (0-based), sending `kind` until one is refused.
async fn calls_until_refused(app: &TestApp, key: &str, kind: &str) -> (usize, String) {
    for sent in 0..60 {
        let result = raw(app, key, ANALYSIS, json!({ "kind": kind })).await;
        if result["isError"] == true {
            return (sent, tool_error(&result));
        }
    }
    panic!("the analytics class never limited the tool");
}

#[tokio::test]
async fn the_analytics_kinds_spend_the_rest_analytics_budget() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-hold-rl@example.com", "read").await;

    // summary and sets are General on REST too: past the analytics burst, never refused.
    for i in 0..35 {
        let kind = if i % 2 == 0 { "summary" } else { "sets" };
        let result = raw(&app, &key, ANALYSIS, json!({ "kind": kind })).await;
        assert_eq!(result["isError"], false, "{kind} {i}: {result:?}");
    }

    // The analytics kinds: refused from about the 31st call, computing nothing.
    let (refused_at, message) = calls_until_refused(&app, &key, "breakdown").await;
    assert!(refused_at >= 30, "refused after only {refused_at} calls");
    assert!(refused_at < 36, "refused only after {refused_at} calls");
    for phrase in [
        "rate limited",
        "30 calls a minute",
        "nothing was computed",
        "get_holdings_analysis",
    ] {
        assert!(message.contains(phrase), "{phrase}: {message}");
    }
    let message = tool_error(&raw(&app, &key, ANALYSIS, json!({ "kind": "movers" })).await);
    assert!(message.contains("rate limited"), "{message}");

    // The REST analytics reads share the empty bucket ...
    let mut limited = false;
    for _ in 0..3 {
        let (status, _, _) = send(
            &app,
            get_with_bearer("/api/collection/mtg/value-history?range=7d", &session),
        )
        .await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited, "the REST value-history read was never limited");
    // ... while the General kinds and list_holdings still answer.
    let result = raw(&app, &key, ANALYSIS, json!({ "kind": "summary" })).await;
    assert_eq!(result["isError"], false, "{result:?}");
    list(&app, &key, json!({})).await;
}

#[tokio::test]
async fn the_rest_analytics_budget_limits_the_tool() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-hold-rl-2@example.com", "read").await;
    for i in 0..20 {
        let (status, _, body) = send(
            &app,
            get_with_bearer("/api/wishlist/mtg/breakdown", &session),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "REST read {i}: {body:?}");
    }
    let (refused_at, message) = calls_until_refused(&app, &key, "value_change").await;
    assert!(
        refused_at >= 10,
        "refused after only {refused_at} MCP calls"
    );
    assert!(
        refused_at < 16,
        "the tool has its own bucket ({refused_at} calls)"
    );
    assert!(message.contains("rate limited"), "{message}");
}

/// The by-set reads the tool added beside `summary` / `sets` — the bulk cutoff, the
/// by-treatment grouping and the sealed per-set tiles — against the REST reads they wrap,
/// for the user's own lists and a public one by handle; and `get_holdings` by handle.
#[tokio::test]
async fn the_set_groupings_bulk_cutoff_and_public_counts_match_rest() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-hold-groups@example.com", "read_write").await;
    let ids = priced_ids(&app, 3).await;
    hold(
        &app,
        &key,
        "collection",
        &[(&ids[0], 2, false), (&ids[1], 1, true), (&ids[2], 4, false)],
    )
    .await;
    hold(&app, &key, "wishlist", &[(&ids[2], 1, false)]).await;
    structured(
        &call(
            &app,
            &key,
            "add_products",
            json!({ "items": [{ "product_id": "900001", "quantity": 2 }] }),
        )
        .await,
    );

    // A custom bulk cutoff reads REST's figure for the same cutoff, and is named back.
    let out = structured(
        &call(
            &app,
            &key,
            ANALYSIS,
            json!({ "kind": "summary", "bulk_max_cents": 100000 }),
        )
        .await,
    );
    assert_eq!(out["bulk_cutoff_cents"], 100000);
    let theirs = rest(
        &app,
        &session,
        "/api/collection/mtg/summary?bulk_max_cents=100000",
    )
    .await;
    assert_eq!(out["summary"]["bulk_value_usd"], theirs["bulk_value_usd"]);
    assert_eq!(out["summary"]["bulk_value_usd"], theirs["total_value_usd"]);
    let sets = analyse(&app, &key, "sets", json!({ "bulk_max_cents": 0 })).await;
    let tiles = rest(&app, &session, "/api/collection/mtg/sets?bulk_max_cents=0").await;
    for (ours, tile) in sets["sets"]
        .as_array()
        .unwrap()
        .iter()
        .zip(tiles["data"].as_array().unwrap())
    {
        assert_eq!(ours["held_bulk_value_usd"], tile["owned_bulk_value_usd"]);
        assert_eq!(ours["has_drops"], tile["has_drops"]);
        assert_eq!(ours["has_subtypes"], tile["has_subtypes"]);
    }
    let refused = tool_error(
        &raw(
            &app,
            &key,
            ANALYSIS,
            json!({ "kind": "summary", "bulk_max_cents": -1 }),
        )
        .await,
    );
    assert!(refused.contains("between 0 and"), "{refused}");

    // The by-treatment grouping of the first held set: REST's groups, counted exactly.
    let code = sets["sets"][0]["code"].as_str().unwrap().to_string();
    let ours = analyse(&app, &key, "set_subtypes", json!({ "set": code })).await;
    let theirs = rest(
        &app,
        &session,
        &format!("/api/collection/mtg/sets/{code}/subtypes?page_size=10"),
    )
    .await;
    assert_eq!(ours["total_groups"], theirs["total"]);
    assert!(ours["total_groups"].as_u64().unwrap() >= 1);
    for (group, rest_group) in ours["groups"]
        .as_array()
        .unwrap()
        .iter()
        .zip(theirs["data"].as_array().unwrap())
    {
        assert_eq!(group["title"], rest_group["title"]);
        assert_eq!(group["held_cards"], rest_group["card_count"]);
    }
    let refused = tool_error(&raw(&app, &key, ANALYSIS, json!({ "kind": "set_drops" })).await);
    assert!(refused.contains("needs `set`"), "{refused}");

    // The sealed per-set tiles: sealed copies, never cards.
    let ours = analyse(&app, &key, "product_sets", json!({})).await;
    let theirs = rest(&app, &session, "/api/collection/mtg/products/sets").await;
    let tiles = theirs["data"].as_array().unwrap();
    assert_eq!(ours["total_sets"].as_u64().unwrap() as usize, tiles.len());
    assert_eq!(ours["sets"][0]["code"], tiles[0]["code"]);
    assert_eq!(ours["sets"][0]["total_products"], 2);
    assert!(ours["note"].as_str().unwrap().contains("sealed copies"));

    // Public by handle: the shared collection's counts and tiles; the private wish list is
    // the same not-found as an unknown handle.
    let handle = name(&app, &session, "grouper").await;
    share(&app, &session, "collection").await;
    let (_, reader) = user_with_key(&app, "mcp-hold-groups-reader@example.com", "read").await;
    let counts = structured(
        &call(
            &app,
            &reader,
            "get_holdings",
            json!({ "card_ids": [ids[0], ids[1]], "handle": handle }),
        )
        .await,
    );
    assert_eq!(counts["handle"], json!(handle));
    let rows = counts["holdings"].as_array().unwrap();
    assert_eq!(rows[0]["collection"]["quantity"], 2);
    assert_eq!(rows[1]["collection"]["foil_quantity"], 1);
    assert!(rows[0].get("wishlist").is_none());
    let public_sets = analyse(&app, &reader, "product_sets", json!({ "handle": handle })).await;
    assert_eq!(public_sets["total_sets"], ours["total_sets"]);
    let private = tool_error(
        &raw(
            &app,
            &reader,
            "get_holdings",
            json!({ "card_ids": [ids[2]], "handle": handle, "list": "wishlist" }),
        )
        .await,
    );
    let unknown = tool_error(
        &raw(
            &app,
            &reader,
            "get_holdings",
            json!({ "card_ids": [ids[2]], "handle": "nobody-9999", "list": "wishlist" }),
        )
        .await,
    );
    assert_eq!(
        private.replace(&handle, "?"),
        unknown.replace("nobody-9999", "?")
    );
}

/// The cheapest finish of a row's `usd` / `usd_foil`, in cents (`None`: unpriced).
fn cheapest_cents(row: &Value) -> Option<i64> {
    let cents = |v: &Value| {
        v.as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .map(|d| (d * 100.0).round() as i64)
    };
    match (cents(&row["usd"]), cents(&row["usd_foil"])) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// `set_missing`: one set's printings the collection lacks, against the catalog's own
/// listing of the set — exactly its total less what is held, never a held card, valued as the
/// rows sum, the same figures as the `sets` row; collection only, and by handle only once
/// the collection is public.
#[tokio::test]
async fn set_missing_is_the_set_listing_less_what_is_held() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-hold-missing@example.com", "read_write").await;

    // A seeded set, and the catalog listing's exact total for it.
    let (_, _, first) = send(&app, get("/api/games/mtg/cards?page_size=1")).await;
    let code = first["data"][0]["set_code"].as_str().unwrap().to_string();
    let (status, _, listing) = send(
        &app,
        get(&format!("/api/games/mtg/cards?q=set:{code}&page_size=200")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listing:?}");
    let set_total = listing["total"].as_u64().unwrap();
    assert!(
        set_total > 2,
        "the dummy set {code} lists {set_total} cards"
    );
    let held: Vec<String> = listing["data"]
        .as_array()
        .unwrap()
        .iter()
        .take(2)
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    hold(
        &app,
        &key,
        "collection",
        &[(&held[0], 1, false), (&held[1], 2, true)],
    )
    .await;

    // Every page, in the default (priciest first) order.
    let first_page = analyse(
        &app,
        &key,
        "set_missing",
        json!({ "set": code.to_uppercase() }),
    )
    .await;
    assert_eq!(first_page["set"], json!(code));
    assert_eq!(
        (&first_page["sort"], &first_page["page"]),
        (&json!("price"), &json!(1))
    );
    assert_eq!(first_page["held_cards"], 2);
    assert!(
        first_page["url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/sets/{code}"))
    );
    let mut rows: Vec<Value> = first_page["cards"].as_array().unwrap().clone();
    let mut more = first_page["has_more"].as_bool().unwrap();
    let mut page = 1;
    while more {
        page += 1;
        let out = analyse(
            &app,
            &key,
            "set_missing",
            json!({ "set": code, "page": page }),
        )
        .await;
        assert_eq!(out["missing_cards"], first_page["missing_cards"]);
        rows.extend(out["cards"].as_array().unwrap().iter().cloned());
        more = out["has_more"].as_bool().unwrap();
    }
    let missing_cards = first_page["missing_cards"].as_u64().unwrap();
    assert_eq!(missing_cards, set_total - 2);
    assert_eq!(rows.len() as u64, missing_cards);
    assert!(
        rows.iter()
            .all(|r| !held.contains(&r["id"].as_str().unwrap().to_string()))
    );
    // A compact line: no per-row link or image.
    assert!(rows[0].get("url").is_none() && rows[0].get("image").is_none());

    // The value is the rows' cheapest finishes summed; the unpriced are counted apart.
    let prices: Vec<Option<i64>> = rows.iter().map(cheapest_cents).collect();
    let sum: i64 = prices.iter().flatten().sum();
    let unpriced = prices.iter().filter(|p| p.is_none()).count() as u64;
    assert_eq!(first_page["unpriced_missing"].as_u64().unwrap(), unpriced);
    let expected = (unpriced < missing_cards).then(|| format!("{}.{:02}", sum / 100, sum % 100));
    assert_eq!(
        first_page["missing_value_usd"].as_str().map(str::to_string),
        expected
    );
    // Priciest first, unpriced last.
    let priced: Vec<i64> = prices.iter().map_while(|p| *p).collect();
    assert!(priced.windows(2).all(|w| w[0] >= w[1]), "{priced:?}");
    assert!(prices[priced.len()..].iter().all(Option::is_none));

    // Collector order on request: the same rows.
    let by_number = analyse(
        &app,
        &key,
        "set_missing",
        json!({ "set": code, "sort": "number" }),
    )
    .await;
    assert_eq!(by_number["sort"], "number");
    assert_eq!(by_number["missing_cards"], first_page["missing_cards"]);
    assert_eq!(
        by_number["missing_value_usd"],
        first_page["missing_value_usd"]
    );

    // The `sets` row carries the same figures.
    let sets = analyse(&app, &key, "sets", json!({})).await;
    let row = sets["sets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["code"] == json!(code))
        .expect("the held set's row")
        .clone();
    assert_eq!(row["missing_cards"], first_page["missing_cards"]);
    assert_eq!(row["missing_value_usd"], first_page["missing_value_usd"]);

    // Collection only; an unknown set is not found.
    let refused = tool_error(
        &raw(
            &app,
            &key,
            ANALYSIS,
            json!({ "kind": "set_missing", "set": code, "list": "wishlist" }),
        )
        .await,
    );
    assert!(refused.contains("collection only"), "{refused}");
    let unknown = tool_error(
        &raw(
            &app,
            &key,
            ANALYSIS,
            json!({ "kind": "set_missing", "set": "zzzzz" }),
        )
        .await,
    );
    assert!(unknown.contains("not found"), "{unknown}");

    // By handle: a private collection is the listing's own not-found; once shared, the
    // owner's figures.
    let handle = name(&app, &session, "completionist").await;
    let (_, reader) = user_with_key(&app, "mcp-hold-missing-reader@example.com", "read").await;
    let private = tool_error(
        &raw(
            &app,
            &reader,
            ANALYSIS,
            json!({ "kind": "set_missing", "set": code, "handle": handle }),
        )
        .await,
    );
    let listing_private = tool_error(&raw(&app, &reader, LIST, json!({ "handle": handle })).await);
    assert_eq!(private, listing_private);
    share(&app, &session, "collection").await;
    let theirs = analyse(
        &app,
        &reader,
        "set_missing",
        json!({ "set": code, "handle": handle }),
    )
    .await;
    assert_eq!(theirs["missing_cards"], first_page["missing_cards"]);
    assert_eq!(theirs["missing_value_usd"], first_page["missing_value_usd"]);
    // The reader's own (empty) collection lacks the whole set.
    let own = analyse(&app, &reader, "set_missing", json!({ "set": code })).await;
    assert_eq!(own["missing_cards"].as_u64().unwrap(), set_total);
}

/// A held set with no `card_sets` row (metadata not synced yet) still gets a `sets` tile, but
/// `set_missing` can't list it (`set not found`) — so the tile's missing figures are `null`,
/// never totals the listing would then refuse.
#[tokio::test]
async fn a_set_without_metadata_has_null_missing_figures_like_its_set_missing_404() {
    use sea_orm::{ActiveModelTrait, IntoActiveModel};

    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-hold-nometa@example.com", "read_write").await;
    let card = crate::entities::card::Model {
        external_id: "nometa-1".into(),
        set_code: "nometa".into(),
        set_name: "NOMETA".into(),
        price_usd: Some("1.00".into()),
        ..crate::test_support::card_model(990_001)
    };
    card.into_active_model()
        .insert(&app.state.db)
        .await
        .expect("insert card");
    hold(&app, &key, "collection", &[("nometa-1", 1, false)]).await;

    let sets = analyse(&app, &key, "sets", json!({})).await;
    let row = sets["sets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["code"] == json!("nometa"))
        .expect("the metadata-less set's tile")
        .clone();
    assert!(row["missing_cards"].is_null(), "{row:?}");
    assert!(row["missing_value_usd"].is_null(), "{row:?}");

    let refused = tool_error(
        &raw(
            &app,
            &key,
            ANALYSIS,
            json!({ "kind": "set_missing", "set": "nometa" }),
        )
        .await,
    );
    assert!(refused.contains("not found"), "{refused}");
}
