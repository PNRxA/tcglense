//! The MCP server's prompts and deck resources, driven through the real router in both
//! protocol eras (the legacy `initialize` era and the stateless 2026-07-28 revision, with its
//! `Mcp-Name` header): the bare capabilities, the six prompts rendered statelessly with their
//! arguments sanitised, the caller's decks listed and read as exactly what `get_deck`
//! answers, one indistinguishable "resource not found" for a foreign, unknown or malformed
//! deck and any other URI, read-only credentials, the 401 challenge before JSON-RPC, and the
//! per-user limiter.

use super::harness::*;
use super::mcp::{
    API_RESOURCE, CHALLENGE, LEGACY, WHITE_SENTINEL, call, legacy, mcp_app, mcp_request, modern,
    structured, token_for, user_with_key, www_authenticate,
};
use super::mcp_decks::new_deck;

/// The six prompts, in their listed order.
const PROMPTS: [&str; 6] = [
    "upgrade_precon",
    "tune_mana_base",
    "review_deck",
    "budget_deck",
    "finish_deck",
    "game_night",
];

/// Send a JSON-RPC request that must answer HTTP 200; the response body.
async fn rpc(app: &TestApp, request: Request<Body>) -> Value {
    let (status, _, body) = send(app, request).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

/// A legacy-era request's `result` (asserting no JSON-RPC error).
async fn legacy_result(app: &TestApp, key: &str, method: &str, params: Value) -> Value {
    let body = rpc(app, legacy(key, method, params)).await;
    assert!(body.get("error").is_none(), "{method}: {body:?}");
    body["result"].clone()
}

/// A 2026-07-28 request's `result` (asserting no JSON-RPC error and a complete result).
async fn modern_result(
    app: &TestApp,
    key: &str,
    method: &str,
    params: Value,
    name: Option<&str>,
) -> Value {
    let body = rpc(app, modern(key, method, params, name)).await;
    assert!(body.get("error").is_none(), "{method}: {body:?}");
    assert_eq!(body["result"]["resultType"], "complete", "{body:?}");
    body["result"].clone()
}

fn deck_uri(deck_id: i64) -> String {
    format!("tcglense://deck/{deck_id}")
}

/// A Modern deck holding two White Sentinels.
async fn deck_with_cards(app: &TestApp, key: &str, name: &str) -> i64 {
    let deck_id = new_deck(app, key, json!({ "name": name, "format": "Modern" })).await;
    structured(
        &call(
            app,
            key,
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [{ "card_id": WHITE_SENTINEL, "quantity": 2 }] }),
        )
        .await,
    );
    deck_id
}

/// The text of a `prompts/get` result's one message.
fn prompt_text(result: &Value) -> String {
    let messages = result["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 1, "{result:?}");
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["content"]["type"], "text");
    messages[0]["content"]["text"]
        .as_str()
        .expect("text")
        .to_string()
}

#[tokio::test]
async fn both_eras_advertise_prompts_and_resources_bare() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-pr-caps@example.com", "read").await;

    let mut capabilities = Vec::new();
    for version in ["2025-06-18", "2025-11-25"] {
        let body = rpc(
            &app,
            mcp_request(
                Some(&key),
                &json!({
                    "jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": {
                        "protocolVersion": version,
                        "capabilities": {},
                        "clientInfo": { "name": "test-client", "version": "1.0.0" }
                    }
                }),
                &[],
            ),
        )
        .await;
        capabilities.push(body["result"]["capabilities"].clone());
    }
    let discovered = modern_result(&app, &key, "server/discover", json!({}), None).await;
    capabilities.push(discovered["capabilities"].clone());

    for caps in capabilities {
        assert!(caps["tools"].is_object(), "{caps:?}");
        // No `listChanged` and no `subscribe`: the endpoint is stateless JSON.
        assert_eq!(caps["prompts"], json!({}), "{caps:?}");
        assert_eq!(caps["resources"], json!({}), "{caps:?}");
    }
    assert!(
        discovered["instructions"]
            .as_str()
            .is_some_and(|i| i.contains("tcglense://deck/{deck_id}")),
        "{discovered:?}"
    );
}

#[tokio::test]
async fn prompts_list_and_render_statelessly_in_both_eras() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-pr-prompts@example.com", "read_write").await;

    let legacy_list = legacy_result(&app, &key, "prompts/list", json!({})).await;
    let modern_list = modern_result(&app, &key, "prompts/list", json!({}), None).await;
    for list in [&legacy_list, &modern_list] {
        let names: Vec<&str> = list["prompts"]
            .as_array()
            .expect("prompts")
            .iter()
            .map(|p| p["name"].as_str().expect("name"))
            .collect();
        assert_eq!(names, PROMPTS);
        assert!(list.get("nextCursor").is_none(), "{list:?}");
    }
    let upgrade = &legacy_list["prompts"][0];
    assert!(upgrade["title"].is_string() && upgrade["description"].is_string());
    assert_eq!(
        upgrade["arguments"],
        json!([
            {
                "name": "precon",
                "description": upgrade["arguments"][0]["description"],
                "required": true
            },
            {
                "name": "budget",
                "description": upgrade["arguments"][1]["description"],
                "required": false
            }
        ])
    );

    // The deck argument arrives sanitised (newline → space, bidi control and bell gone) and
    // quoted; the same call answers the same text in either era.
    let params = json!({
        "name": "review_deck",
        "arguments": { "deck": "  Atraxa\nSuperfriends\u{202E}\u{7} " }
    });
    let old = legacy_result(&app, &key, "prompts/get", params.clone()).await;
    let new = modern_result(&app, &key, "prompts/get", params, Some("review_deck")).await;
    let text = prompt_text(&old);
    assert_eq!(text, prompt_text(&new));
    assert!(text.contains("\"Atraxa Superfriends\""), "{text}");
    assert!(!text.contains('\u{202E}') && !text.contains('\u{7}'));
    assert!(text.contains("explicit confirmation"), "{text}");
    assert!(old["description"].is_string());

    // A prompt with no arguments, with none sent at all.
    let night = modern_result(
        &app,
        &key,
        "prompts/get",
        json!({ "name": "game_night" }),
        Some("game_night"),
    )
    .await;
    assert!(prompt_text(&night).contains("`list_life_games`"));
}

#[tokio::test]
async fn a_bad_prompt_call_is_invalid_params_in_both_eras() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-pr-bad@example.com", "read").await;
    for (name, arguments, needle) in [
        ("nope", json!({}), "unknown prompt"),
        ("review_deck", json!({}), "missing required argument: deck"),
        (
            "review_deck",
            json!({ "deck": "\n\u{202E}" }),
            "missing required argument: deck",
        ),
        (
            "review_deck",
            json!({ "deck": "x", "extra": "y" }),
            "takes no argument",
        ),
        (
            "review_deck",
            json!({ "deck": "x".repeat(201) }),
            "at most 200 characters",
        ),
    ] {
        let params = json!({ "name": name, "arguments": arguments });
        for body in [
            rpc(&app, legacy(&key, "prompts/get", params.clone())).await,
            rpc(
                &app,
                modern(&key, "prompts/get", params.clone(), Some(name)),
            )
            .await,
        ] {
            assert_eq!(body["error"]["code"], -32602, "{name}: {body:?}");
            let message = body["error"]["message"].as_str().expect("message");
            assert!(message.contains(needle), "{name}: {message}");
        }
    }
    // The 2026-07-28 era requires `Mcp-Name` to match the prompt's name.
    let (status, _, _) = send(
        &app,
        modern(
            &key,
            "prompts/get",
            json!({ "name": "review_deck", "arguments": { "deck": "x" } }),
            Some("finish_deck"),
        ),
    )
    .await;
    assert_ne!(status, StatusCode::OK);
}

#[tokio::test]
async fn resources_are_the_callers_decks_read_exactly_as_get_deck() {
    let app = mcp_app().await;
    let (_, alice) = user_with_key(&app, "mcp-pr-alice@example.com", "read_write").await;
    let (_, bob) = user_with_key(&app, "mcp-pr-bob@example.com", "read_write").await;
    let first = deck_with_cards(&app, &alice, "Alice One").await;
    let second = new_deck(&app, &alice, json!({ "name": "Alice Two" })).await;
    let bobs = new_deck(&app, &bob, json!({ "name": "Bob's" })).await;

    // The list: only Alice's decks, most recently updated first, as JSON resources.
    let listed = legacy_result(&app, &alice, "resources/list", json!({})).await;
    assert!(listed.get("nextCursor").is_none(), "{listed:?}");
    assert!(
        listed.get("cacheScope").is_none(),
        "legacy peers get no cache hints"
    );
    let resources = listed["resources"].as_array().expect("resources");
    let uris: Vec<&str> = resources
        .iter()
        .map(|r| r["uri"].as_str().unwrap())
        .collect();
    assert_eq!(uris, [deck_uri(second), deck_uri(first)]);
    assert_eq!(resources[1]["name"], "Alice One");
    assert_eq!(resources[1]["title"], "Alice One");
    assert_eq!(resources[1]["mimeType"], "application/json");
    assert_eq!(resources[1]["description"], "Modern deck, 2 cards");
    assert_eq!(resources[0]["description"], "No format deck, 0 cards");
    assert!(!uris.contains(&deck_uri(bobs).as_str()));

    let modern_list = modern_result(&app, &alice, "resources/list", json!({}), None).await;
    assert_eq!(modern_list["resources"], listed["resources"]);
    // Per-user data: never marked shareable.
    assert_eq!(modern_list["cacheScope"], "private");
    assert_eq!(modern_list["ttlMs"], 0);

    // Exactly one template, in both eras.
    for templates in [
        legacy_result(&app, &alice, "resources/templates/list", json!({})).await,
        modern_result(&app, &alice, "resources/templates/list", json!({}), None).await,
    ] {
        let templates = templates["resourceTemplates"]
            .as_array()
            .expect("templates");
        assert_eq!(templates.len(), 1, "{templates:?}");
        assert_eq!(templates[0]["uriTemplate"], "tcglense://deck/{deck_id}");
        assert_eq!(templates[0]["mimeType"], "application/json");
    }

    // A read is the get_deck tool's structured output, byte for byte the same JSON.
    let tool = structured(&call(&app, &alice, "get_deck", json!({ "deck_id": first })).await);
    let uri = deck_uri(first);
    let old = legacy_result(&app, &alice, "resources/read", json!({ "uri": uri })).await;
    let new = modern_result(
        &app,
        &alice,
        "resources/read",
        json!({ "uri": uri }),
        Some(&uri),
    )
    .await;
    assert_eq!(new["cacheScope"], "private");
    assert_eq!(new["ttlMs"], 0);
    for read in [old, new] {
        let contents = read["contents"].as_array().expect("contents");
        assert_eq!(contents.len(), 1, "{read:?}");
        assert_eq!(contents[0]["uri"], uri);
        assert_eq!(contents[0]["mimeType"], "application/json");
        let text = contents[0]["text"].as_str().expect("text");
        assert_eq!(serde_json::from_str::<Value>(text).unwrap(), tool);
    }
    assert_eq!(tool["cards"][0]["id"], WHITE_SENTINEL);
}

#[tokio::test]
async fn a_foreign_unknown_or_malformed_uri_is_one_resource_not_found() {
    let app = mcp_app().await;
    let (_, alice) = user_with_key(&app, "mcp-pr-owner@example.com", "read_write").await;
    let (_, bob) = user_with_key(&app, "mcp-pr-other@example.com", "read_write").await;
    let alices = new_deck(&app, &alice, json!({ "name": "Private" })).await;

    let uris = [
        deck_uri(alices),
        deck_uri(999_999),
        "tcglense://deck/abc".to_string(),
        "tcglense://deck/0".to_string(),
        format!("tcglense://deck/0{alices}"),
        format!("tcglense://deck/{alices}/"),
        format!("tcglense://card/{WHITE_SENTINEL}"),
        format!("https://sitemap.test/decks/mtg/{alices}"),
        String::new(),
    ];
    for (era, code) in [("legacy", -32002), ("modern", -32602)] {
        for uri in &uris {
            let request = if era == "legacy" {
                legacy(&bob, "resources/read", json!({ "uri": uri }))
            } else {
                modern(&bob, "resources/read", json!({ "uri": uri }), Some(uri))
            };
            let body = rpc(&app, request).await;
            // The whole error object, so nothing (code, message, data) can tell them apart.
            assert_eq!(
                body["error"],
                json!({ "code": code, "message": "resource not found" }),
                "{era} {uri}: {body:?}"
            );
        }
    }
    // Alice reads her own.
    let own = legacy_result(
        &app,
        &alice,
        "resources/read",
        json!({ "uri": deck_uri(alices) }),
    );
    assert_eq!(own.await["contents"][0]["uri"], deck_uri(alices));
}

#[tokio::test]
async fn a_read_only_credential_lists_and_reads_resources_and_gets_prompts() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-pr-ro@example.com", "read").await;
    let (status, _, created) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &session,
            json!({ "name": "Read Me" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created:?}");
    let deck_id = created["id"].as_i64().expect("id");

    let listed = legacy_result(&app, &key, "resources/list", json!({})).await;
    assert_eq!(listed["resources"][0]["uri"], deck_uri(deck_id));
    let read = legacy_result(
        &app,
        &key,
        "resources/read",
        json!({ "uri": deck_uri(deck_id) }),
    )
    .await;
    let deck: Value =
        serde_json::from_str(read["contents"][0]["text"].as_str().expect("text")).unwrap();
    assert_eq!(deck["deck"]["name"], "Read Me");
    let prompt = legacy_result(
        &app,
        &key,
        "prompts/get",
        json!({ "name": "finish_deck", "arguments": { "deck": "Read Me" } }),
    )
    .await;
    assert!(prompt_text(&prompt).contains("\"Read Me\""));
}

#[tokio::test]
async fn prompts_and_resources_are_behind_the_401_challenge() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-pr-401@example.com", "read_write").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Guarded" })).await;
    let (_, api_token) = token_for(&app, &session, "read write", API_RESOURCE).await;
    let invalid = format!("{CHALLENGE}, error=\"invalid_token\"");

    for (method, params) in [
        ("prompts/list", json!({})),
        ("prompts/get", json!({ "name": "game_night" })),
        ("resources/list", json!({})),
        ("resources/templates/list", json!({})),
        ("resources/read", json!({ "uri": deck_uri(deck_id) })),
    ] {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let no_credential = mcp_request(None, &body, &[("mcp-protocol-version", LEGACY)]);
        let (status, headers, _) = send(&app, no_credential).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method}");
        assert_eq!(www_authenticate(&headers), CHALLENGE, "{method}");
        // A session JWT and an API-audience OAuth token are not MCP credentials.
        for token in [&session, &api_token] {
            let (status, headers, _) = send(&app, legacy(token, method, params.clone())).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method}");
            assert_eq!(www_authenticate(&headers), invalid, "{method}");
        }
    }
}

/// Prompt and resource reads ride the per-user General bucket like every request (burst
/// 300; a refilled cell may let the odd one through, so the first 429 is bounded, not
/// pinned).
#[tokio::test]
async fn prompts_and_resources_draw_from_the_per_user_bucket() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-pr-limit@example.com", "read").await;
    let mut sent = 0;
    let headers = loop {
        let request = if sent % 2 == 0 {
            legacy(&key, "prompts/get", json!({ "name": "game_night" }))
        } else {
            legacy(&key, "resources/list", json!({}))
        };
        let (status, headers, body) = send(&app, request).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            break headers;
        }
        assert_eq!(status, StatusCode::OK, "request {sent}: {body:?}");
        sent += 1;
        assert!(
            sent < 450,
            "the per-user bucket never limited these methods"
        );
    };
    assert!(sent >= 300, "limited after only {sent} requests");
    assert!(headers.get("retry-after").is_some());
}
