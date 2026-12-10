//! The MCP server's Comprehensive Rules surface (issue #761): `search_rules` — a rule
//! number answers that rule with its parents and subrules, words the core search's best
//! hits, headings first — and `search_keywords`' hand-off to it (`rule`). Driven through
//! the real router; the rulebook is the vendored file, so no seed is involved.

use serde_json::{Value, json};

use super::mcp::{WRITE_TOOLS, call, mcp_app, structured, tool_error, user_with_key};
use crate::catalog::rules;
use crate::mcp::tools::rules::MAX_OUTPUT_BYTES;

fn numbers(hits: &Value) -> Vec<String> {
    hits.as_array()
        .expect("a hit list")
        .iter()
        .map(|h| {
            h["number"]
                .as_str()
                .or_else(|| h["term"].as_str())
                .expect("a number or a term")
                .to_string()
        })
        .collect()
}

#[tokio::test]
async fn a_rule_number_answers_that_subrule_with_its_parent_chain() {
    let app = mcp_app().await;
    // A read-only key: `search_rules` is a read, never gated by the write seam.
    let (_, key) = user_with_key(&app, "mcp-rules@example.com", "read").await;
    assert!(!WRITE_TOOLS.contains(&"search_rules"));
    let out = structured(
        &call(
            &app,
            &key,
            "search_rules",
            json!({ "queries": [" 702.19b "] }),
        )
        .await,
    );
    let book = rules::rulebook("mtg").expect("the vendored rulebook");
    assert_eq!(out["effective_date"], book.effective_date());
    assert_eq!(out["source"]["publisher"], "Wizards of the Coast");
    assert!(out.get("truncated").is_none());

    let result = &out["results"][0];
    assert_eq!(result["query"], "702.19b");
    assert_eq!(result["matched_as"], "number");
    assert_eq!(result["rule"]["number"], "702.19b");
    assert_eq!(result["rule"]["kind"], "sub_subrule");
    assert!(
        result["rule"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("trample")),
        "{result}"
    );
    assert_eq!(
        result["rule"]["url"],
        "https://sitemap.test/rules/mtg/702.19b"
    );
    // Section → rule → the heading it sits under.
    let chain: Vec<(&str, &str)> = result["ancestors"]
        .as_array()
        .expect("ancestors")
        .iter()
        .map(|a| (a["number"].as_str().unwrap(), a["text"].as_str().unwrap()))
        .collect();
    assert_eq!(
        chain,
        [
            ("7", "Additional Rules"),
            ("702", "Keyword Abilities"),
            ("702.19", "Trample"),
        ]
    );
    // A leaf: no children, no word-search fields, no error.
    for absent in ["children", "hits", "total", "error", "omitted"] {
        assert!(result.get(absent).is_none(), "{absent}: {result}");
    }
}

#[tokio::test]
async fn words_answer_the_relevant_headings_first() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-rules-words@example.com", "read").await;
    let out = structured(
        &call(
            &app,
            &key,
            "search_rules",
            json!({ "queries": ["layers", "state-based actions"] }),
        )
        .await,
    );
    let layers = &out["results"][0];
    assert_eq!(layers["matched_as"], "words");
    assert!(layers["total"].as_u64().is_some_and(|t| t > 5));
    assert_eq!(layers["has_more"], true);
    let found = numbers(&layers["hits"]);
    assert_eq!(found.len(), 5, "the default limit");
    // The glossary's own term leads, the layer rules' heading right behind it.
    assert_eq!(found[0], "Layer", "{found:?}");
    assert!(
        found.iter().take(3).any(|n| n.starts_with("613")),
        "{found:?}"
    );
    let glossary = &layers["hits"][0];
    assert_eq!(glossary["kind"], "glossary");
    // A glossary term has no page of its own: its link is the rules page searching for it.
    assert_eq!(glossary["url"], "https://sitemap.test/rules/mtg?q=Layer");

    let sba = &out["results"][1];
    let found = numbers(&sba["hits"]);
    assert!(found[..2].contains(&"704".to_string()), "{found:?}");
    let rule = sba["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["number"] == "704")
        .expect("rule 704");
    assert_eq!(rule["heading"], true);
    assert!(rule["child_count"].as_u64().is_some_and(|c| c > 0));
    assert_eq!(rule["url"], "https://sitemap.test/rules/mtg/704");
    assert_eq!(rule["ancestors"][0]["number"], "7");

    // `limit` caps every word query.
    let out = structured(
        &call(
            &app,
            &key,
            "search_rules",
            json!({ "queries": ["creature"], "limit": 2 }),
        )
        .await,
    );
    assert_eq!(numbers(&out["results"][0]["hits"]).len(), 2);
}

#[tokio::test]
async fn a_number_the_rules_lack_is_a_per_query_error() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-rules-miss@example.com", "read").await;
    let out = structured(
        &call(
            &app,
            &key,
            "search_rules",
            json!({ "queries": ["999.9z", "rule 704"] }),
        )
        .await,
    );
    let miss = &out["results"][0];
    assert_eq!(miss["matched_as"], "number");
    assert!(
        miss["error"]
            .as_str()
            .is_some_and(|e| e.contains("no rule 999.9z")),
        "{miss}"
    );
    assert!(miss.get("hits").is_none(), "never a word search");
    // The other query still answers; a `rule` prefix is tolerated.
    assert_eq!(out["results"][1]["rule"]["number"], "704");
}

#[tokio::test]
async fn caps_and_an_unknown_game_refuse_the_whole_call() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-rules-caps@example.com", "read").await;
    let eleven: Vec<String> = (0..11).map(|i| format!("q{i}")).collect();
    for (arguments, message) in [
        (json!({ "queries": eleven }), "between 1 and 10"),
        (json!({ "queries": [] }), "between 1 and 10"),
        (json!({ "queries": ["a".repeat(201)] }), "200 characters"),
        (json!({ "queries": ["a ".repeat(33)] }), "32 words"),
        (json!({ "queries": ["layers"], "limit": 21 }), "limit"),
        (json!({ "queries": ["layers"], "limit": 0 }), "limit"),
        (
            json!({ "queries": ["layers"], "game": "pokemon" }),
            "unknown game",
        ),
    ] {
        let result = call(&app, &key, "search_rules", arguments.clone()).await;
        assert!(tool_error(&result).contains(message), "{arguments}");
    }
}

#[tokio::test]
async fn the_per_call_text_bound_holds_on_the_worst_case() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-rules-bound@example.com", "read").await;
    let queries = vec!["707"; 10];
    let out = structured(
        &call(
            &app,
            &key,
            "search_rules",
            json!({ "queries": queries, "limit": 20 }),
        )
        .await,
    );
    let size = out.to_string().len();
    assert!(size <= MAX_OUTPUT_BYTES, "{size} bytes");
    assert_eq!(out["truncated"], true);
    let results = out["results"].as_array().expect("results");
    assert_eq!(results.len(), 10);
    // Rule 707 is ≈23 KB: two fit whole, the third is cut to what fits — its rule and
    // leading children, naming the children it dropped — and the rest are stubs.
    assert!(results[0].get("truncated").is_none(), "the first is whole");
    assert!(results[1].get("truncated").is_none(), "so is the second");
    let third = &results[2];
    assert_eq!(third["truncated"], true);
    assert_eq!(third["rule"]["number"], "707");
    assert!(third["omitted"].as_array().is_some_and(|o| !o.is_empty()));
    let last = &results[9];
    assert_eq!(last["truncated"], true);
    assert!(last.get("rule").is_none());
}

#[tokio::test]
async fn search_keywords_hands_off_to_the_rule() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-rules-keywords@example.com", "read").await;
    let out = structured(
        &call(
            &app,
            &key,
            "search_keywords",
            json!({ "queries": ["trample", "landfall"], "limit": 1 }),
        )
        .await,
    );
    let trample = &out["results"][0]["keywords"][0];
    assert_eq!(trample["name"], "Trample");
    assert_eq!(trample["rule"], "702.19");
    assert_eq!(trample["rule_url"], "https://sitemap.test/rules/mtg/702.19");
    // An ability word has no rule of its own: both fields are absent.
    let landfall = &out["results"][1]["keywords"][0];
    assert_eq!(landfall["name"], "Landfall");
    assert!(landfall.get("rule").is_none() && landfall.get("rule_url").is_none());

    // The number it gives is one `search_rules` answers.
    let rule = structured(
        &call(
            &app,
            &key,
            "search_rules",
            json!({ "queries": [trample["rule"].clone()] }),
        )
        .await,
    );
    assert_eq!(rule["results"][0]["rule"]["text"], "Trample");
}
