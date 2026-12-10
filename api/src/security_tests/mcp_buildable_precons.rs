//! The MCP side of "what can I build" (issue #762, part 2), driven through the real router
//! over the seeded dummy catalog plus the hand-built precons of [`super::buildable_precons`]:
//! `get_buildable_precons` answering exactly the REST ranking, `get_needed_cards` /
//! `get_buy_list` with `precon` answering the REST detail / buy list, their argument
//! refusals (which spend nothing), and the precon reads charging the REST routes' Analytics
//! class against the very bucket they drain — while `get_needed_cards` over the user's decks
//! stays General.

use super::buildable_precons::{
    ALPHA, BRAVO, CHARLIE, CRYPT, FOREST, ODD, WASTES, hold_fixture, seed_buildable,
};
use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};

async fn rest_get(app: &TestApp, session: &str, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(app, get_with_bearer(uri, session)).await;
    (status, body)
}

/// An MCP app with the fixture precons and a user holding the fixture collection:
/// `(app, session, read_write key)`.
async fn setup(email: &str) -> (TestApp, String, String) {
    let app = mcp_app().await;
    seed_buildable(&app.state.db).await;
    let (session, key) = user_with_key(&app, email, "read_write").await;
    hold_fixture(&app, &session).await;
    (app, session, key)
}

/// `(slug, owned, total, share)` per ranked precon — the REST rows or the tool's.
fn ranked(rows: &Value, nested: bool) -> Vec<(String, i64, i64, f64)> {
    rows.as_array()
        .expect("rows")
        .iter()
        .map(|row| {
            let slug = if nested {
                &row["precon"]["slug"]
            } else {
                &row["slug"]
            };
            (
                slug.as_str().expect("slug").to_string(),
                row["owned"].as_i64().expect("owned"),
                row["total"].as_i64().expect("total"),
                row["share"].as_f64().expect("share"),
            )
        })
        .collect()
}

#[tokio::test]
async fn get_buildable_precons_answers_the_rest_ranking() {
    let (app, session, key) = setup("mcp-build@example.com").await;

    let tool = structured(&call(&app, &key, "get_buildable_precons", json!({ "limit": 25 })).await);
    let (status, rest) = rest_get(
        &app,
        &session,
        "/api/collection/mtg/buildable/precons?page_size=25",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(ranked(&tool["precons"], false), ranked(&rest["data"], true));
    assert_eq!(
        (&tool["total"], &tool["has_more"], &tool["sort"]),
        (&rest["total"], &json!(false), &json!("share"))
    );
    // The fixture's lists lead (every dummy precon is missing more); Alpha in full.
    let alpha = tool["precons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["slug"] == ALPHA)
        .expect("alpha");
    assert_eq!(
        (
            &alpha["missing_count"],
            &alpha["missing_cards"],
            &alpha["missing_cheapest_usd"],
            &alpha["missing_unpriced_cards"]
        ),
        (&json!(11), &json!(4), &json!("91.20"), &json!(1))
    );
    assert_eq!(alpha["deck_type"], "Commander Deck");
    assert!(alpha["url"].as_str().unwrap().ends_with(ALPHA), "{alpha:?}");

    // Filters, sort and paging map onto the REST params.
    let tool = structured(
        &call(
            &app,
            &key,
            "get_buildable_precons",
            json!({ "type": "Jumpstart", "query": "lands", "sort": "cost" }),
        )
        .await,
    );
    assert_eq!(ranked(&tool["precons"], false)[0].0, CHARLIE);
    assert_eq!(tool["total"], 1);
    let first = structured(&call(&app, &key, "get_buildable_precons", json!({ "limit": 1 })).await);
    assert_eq!(
        (
            ranked(&first["precons"], false)[0].0.as_str(),
            &first["has_more"]
        ),
        (BRAVO, &json!(true))
    );
    let second = structured(
        &call(
            &app,
            &key,
            "get_buildable_precons",
            json!({ "limit": 1, "page": 2 }),
        )
        .await,
    );
    assert_eq!(ranked(&second["precons"], false)[0].0, CHARLIE);
}

#[tokio::test]
async fn the_needed_and_buy_list_tools_take_a_precon() {
    let (app, session, key) = setup("mcp-build-needed@example.com").await;

    let tool = structured(&call(&app, &key, "get_needed_cards", json!({ "precon": ALPHA })).await);
    let (_, rest) = rest_get(
        &app,
        &session,
        &format!("/api/collection/mtg/buildable/precons/{ALPHA}"),
    )
    .await;
    let ids = |rows: &Value| -> Vec<(String, i64)> {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["card"]["id"].as_str().unwrap().to_string(),
                    r["needed"].as_i64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(ids(&tool["cards"]), ids(&rest["data"]));
    assert_eq!(
        ids(&tool["cards"]),
        [
            (FOREST.to_string(), 7),
            (CRYPT.to_string(), 1),
            (ODD.to_string(), 1),
            (WASTES.to_string(), 2)
        ]
    );
    assert_eq!(tool["totals"], rest["totals"]);
    assert_eq!(tool["deck"], Value::Null);
    assert_eq!(
        (&tool["precon"]["slug"], &tool["precon"]["owned"]),
        (&json!(ALPHA), &json!(6))
    );
    for card in tool["cards"].as_array().unwrap() {
        assert_eq!(
            (&card["decks"], &card["deck_count"]),
            (&json!([]), &json!(0))
        );
    }
    // Without a precon the decks' list is unchanged (the user has no decks).
    let decks = structured(&call(&app, &key, "get_needed_cards", json!({})).await);
    assert_eq!(
        (&decks["cards"], &decks["precon"]),
        (&json!([]), &Value::Null)
    );

    let list = structured(
        &call(
            &app,
            &key,
            "get_buy_list",
            json!({ "source": "precon", "precon": ALPHA }),
        )
        .await,
    );
    let (_, rest) = rest_get(
        &app,
        &session,
        &format!("/api/collection/mtg/buildable/precons/{ALPHA}/buy-list"),
    )
    .await;
    let rows = |rows: &Value| -> Vec<(String, i64)> {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["card_id"].as_str().unwrap().to_string(),
                    r["quantity"].as_i64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(rows(&list["cards"]), rows(&rest["cards"]));
    assert_eq!(
        (&list["source"], &list["total_cards"]),
        (&json!("precon"), &json!(4))
    );
    let link = list["tcgplayer_mass_entry"]["url"]
        .as_str()
        .expect("a Mass Entry link");
    assert!(
        link.contains("1-103"),
        "the Crypt by its TCGplayer id: {link}"
    );

    // An unknown precon is the precon routes' not-found.
    for (tool, arguments) in [
        ("get_needed_cards", json!({ "precon": "no-such-deck" })),
        (
            "get_buy_list",
            json!({ "source": "precon", "precon": "no-such-deck" }),
        ),
    ] {
        let message = tool_error(&call(&app, &key, tool, arguments).await);
        assert!(
            message.contains("preconstructed deck not found"),
            "{tool}: {message}"
        );
    }
}

#[tokio::test]
async fn bad_precon_calls_are_refused_before_spending_the_analytics_budget() {
    let (app, session, key) = setup("mcp-build-rate@example.com").await;

    for _ in 0..12 {
        for (tool, arguments, expected) in [
            ("get_buildable_precons", json!({ "limit": 26 }), "limit"),
            ("get_buildable_precons", json!({ "page": 0 }), "page"),
            (
                "get_needed_cards",
                json!({ "precon": ALPHA, "deck_id": 1 }),
                "no deck_id",
            ),
            (
                "get_needed_cards",
                json!({ "precon": ALPHA, "demand": "max" }),
                "no deck_id",
            ),
            (
                "get_needed_cards",
                json!({ "precon": " " }),
                "must not be empty",
            ),
            (
                "get_buy_list",
                json!({ "source": "precon" }),
                "needs precon",
            ),
            (
                "get_buy_list",
                json!({ "source": "decks", "precon": ALPHA }),
                "for source",
            ),
            (
                "get_buy_list",
                json!({ "source": "precon", "precon": ALPHA, "set": "dmb" }),
                "takes only precon",
            ),
        ] {
            let message = tool_error(&call(&app, &key, tool, arguments.clone()).await);
            assert!(message.contains(expected), "{tool} {arguments}: {message}");
            assert!(!message.contains("rate limited"), "{message}");
        }
    }

    // The Analytics class: a burst of 30 (a refilled cell may let one or two more through),
    // spent by get_buildable_precons and get_needed_cards with a precon alike.
    let mut passed = 0;
    let refusal = loop {
        let (tool, arguments) = if passed % 2 == 0 {
            ("get_buildable_precons", json!({}))
        } else {
            ("get_needed_cards", json!({ "precon": BRAVO }))
        };
        let result = call(&app, &key, tool, arguments).await;
        if result["isError"] == true {
            break tool_error(&result);
        }
        structured(&result);
        passed += 1;
        assert!(passed < 40, "the Analytics class never limited the tools");
    };
    assert!((30..=32).contains(&passed), "{passed}: {refusal}");
    assert!(refusal.contains("rate limited"), "{refusal}");
    assert!(refusal.contains("nothing was read"), "{refusal}");
    // The REST routes share the bucket; the decks' needed list (General) still answers.
    let (status, _) = rest_get(&app, &session, "/api/collection/mtg/buildable/precons").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    structured(&call(&app, &key, "get_needed_cards", json!({})).await);
}
