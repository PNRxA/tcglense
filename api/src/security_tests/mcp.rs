//! HTTP-level tests for the remote MCP server (`/api/mcp`, `MCP_ENABLED`), driving the real
//! router: authentication (delegated credentials only, the RFC 9728 `401` challenge, OAuth
//! audience separation, revocation, the flags), both protocol eras (the legacy `initialize`
//! handshake and the stateless 2026-07-28 revision), `Host` / `Origin` validation, every tool
//! against the seeded dummy catalog, the write-scope seam, the input caps, and both rate
//! limiters.

use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};

use super::harness::*;
use super::oauth::{
    PW, REDIRECT, VERIFIER, access_of, approve, connected, form, form_post, new_client, params,
    with,
};
use crate::entities::{
    card, card_art_tag, collection_item,
    prelude::{CollectionItem, Deck},
};

const MCP: &str = "/api/mcp";
const HOST: &str = "sitemap.test";
pub(super) const CHALLENGE: &str = "Bearer resource_metadata=\"https://sitemap.test/.well-known/oauth-protected-resource/api/mcp\", scope=\"read write\"";
pub(super) const LEGACY: &str = "2025-06-18";
const MODERN: &str = "2026-07-28";
pub(super) const API_RESOURCE: &str = "https://sitemap.test/api";
pub(super) const WHITE_SENTINEL: &str = "dummy-dmb-0001";
pub(super) const BLUE_DRAKE: &str = "dummy-dmb-0002";
const RELIC_DMB: &str = "dummy-dmb-0080";
const RELIC_DMU: &str = "dummy-dmu-0013";
/// The artwork both relic printings share (the dummy art-tag seed tags it).
const RELIC_ART: &str = "dummy-illustration-relic-0001";

/// Every write tool — the list `server.rs`'s `is_write_tool` admits.
pub(super) const WRITE_TOOLS: &[&str] = &[
    "add_cards",
    "remove_cards",
    "change_card_printings",
    "add_products",
    "remove_products",
    "import_collection",
    "import_deck",
    "create_deck",
    "update_deck",
    "delete_deck",
    "copy_deck",
    "add_deck_cards",
    "remove_deck_cards",
    "move_deck_cards",
    "change_deck_card_printings",
    "create_deck_section",
    "update_deck_section",
    "delete_deck_section",
    "reorder_deck_sections",
    "snapshot_deck",
    "restore_deck_snapshot",
    "delete_deck_snapshot",
    "create_deck_folder",
    "rename_deck_folder",
    "delete_deck_folder",
    "move_deck_to_folder",
    "add_deck_to_collection",
    "fill_binder_gaps",
    "add_binder_gaps_to_wish_list",
    "set_sharing",
    "start_life_game",
    "change_life",
    "undo_life_change",
    "finish_life_game",
    "update_life_game",
    "delete_life_game",
    "add_life_player",
    "update_life_player",
    "remove_life_player",
    "reorder_life_players",
    "create_league",
    "update_league",
    "delete_league",
    "add_league_player",
    "update_league_player",
    "remove_league_player",
    "pair_league_round",
    "add_league_match",
    "delete_league_match",
    "start_league_match",
    "join_play_room",
    "load_play_deck",
    "play_action",
    "leave_play_room",
    "create_price_alert",
    "update_price_alert",
    "delete_price_alert",
];

// ---------- helpers ----------

/// An MCP POST as a client sends it: JSON body, the two-type `Accept`, the public `Host`,
/// an optional bearer, and any extra headers.
pub(super) fn mcp_request(
    token: Option<&str>,
    body: &Value,
    extra: &[(&str, &str)],
) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(MCP)
        .header("host", HOST)
        .header(CONTENT_TYPE, "application/json")
        .header("accept", "application/json, text/event-stream");
    if let Some(token) = token {
        builder = builder.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    for (name, value) in extra {
        builder = builder.header(*name, *value);
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

/// A legacy-era request (after `initialize`, a client sends `MCP-Protocol-Version`).
pub(super) fn legacy(token: &str, method: &str, params: Value) -> Request<Body> {
    mcp_request(
        Some(token),
        &json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }),
        &[("mcp-protocol-version", LEGACY)],
    )
}

/// The request `_meta` every 2026-07-28 request carries.
fn modern_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientInfo": { "name": "test-client", "version": "1.0.0" },
        "io.modelcontextprotocol/clientCapabilities": {}
    })
}

/// A 2026-07-28 request: per-request `_meta` plus the matching standard headers.
pub(super) fn modern(
    token: &str,
    method: &str,
    mut params: Value,
    name: Option<&str>,
) -> Request<Body> {
    params["_meta"] = modern_meta();
    let mut headers = vec![("mcp-protocol-version", MODERN), ("mcp-method", method)];
    if let Some(name) = name {
        headers.push(("mcp-name", name));
    }
    mcp_request(
        Some(token),
        &json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }),
        &headers,
    )
}

/// Call a tool (legacy era) and return the JSON-RPC `result`.
pub(super) async fn call(app: &TestApp, token: &str, tool: &str, arguments: Value) -> Value {
    let (status, _, body) = send(
        app,
        legacy(
            token,
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tool}: {body:?}");
    assert!(body.get("error").is_none(), "{tool}: {body:?}");
    body["result"].clone()
}

/// A successful tool result's structured content (asserting the text block mirrors it).
pub(super) fn structured(result: &Value) -> Value {
    assert_eq!(result["isError"], json!(false), "{result:?}");
    let structured = result["structuredContent"].clone();
    let text = result["content"][0]["text"].as_str().expect("text block");
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), structured);
    structured
}

/// A failed tool result's message.
pub(super) fn tool_error(result: &Value) -> String {
    assert_eq!(result["isError"], json!(true), "{result:?}");
    result["content"][0]["text"]
        .as_str()
        .expect("message")
        .to_string()
}

pub(super) async fn mcp_app() -> TestApp {
    let app = test_app_with_mcp().await;
    crate::catalog::seed_all(&app.state.db).await;
    app
}

/// Sign up and mint an API key of `scope`: `(session, key)`.
pub(super) async fn user_with_key(app: &TestApp, email: &str, scope: &str) -> (String, String) {
    let (session, _) = register(app, email, PW).await;
    let key = api_key(app, &session, scope).await;
    (session, key)
}

async fn api_key(app: &TestApp, session: &str, scope: &str) -> String {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            session,
            json!({ "name": "mcp", "scope": scope }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    body["key"].as_str().expect("key").to_string()
}

/// Approve a grant of `scope` for `resource` as `session` and exchange it:
/// `(client_id, access_token)`.
pub(super) async fn token_for(
    app: &TestApp,
    session: &str,
    scope: &str,
    resource: &str,
) -> (String, String) {
    let client_id = new_client(app, REDIRECT).await;
    let request = with(
        with(params(&client_id), "scope", json!(scope)),
        "resource",
        json!(resource),
    );
    let code = approve(app, session, request).await;
    let (status, _, tokens) = send(
        app,
        form_post(
            "/api/oauth/token",
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code", &code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", VERIFIER),
                ("resource", resource),
            ]),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tokens:?}");
    (client_id, access_of(&tokens))
}

async fn holdings(app: &TestApp, token: &str, ids: &[&str]) -> Value {
    let result = call(app, token, "get_holdings", json!({ "card_ids": ids })).await;
    structured(&result)["holdings"].clone()
}

pub(super) async fn status_of(app: &TestApp, request: Request<Body>) -> StatusCode {
    send(app, request).await.0
}

pub(super) fn www_authenticate(headers: &HeaderMap) -> &str {
    headers
        .get("www-authenticate")
        .and_then(|v| v.to_str().ok())
        .expect("WWW-Authenticate")
}

// ---------- authentication ----------

/// The MCP group's middleware covers `/api/mcp` only: an unmatched path elsewhere is still
/// the router's plain 404, never the MCP 401 challenge (a `Router::layer` on the group would
/// also wrap the fallback, and its auth middleware would then answer every unknown path).
/// And the 404 is the same whichever optional groups are merged: the router's own
/// `no-store` fallback answers it, never a flag-gated group's (axum keeps the fallback of
/// the router merged last, so without that the MCP group's unlayered one would win).
#[tokio::test]
async fn unmatched_paths_stay_404_with_mcp_on() {
    for (oauth, mcp) in [(false, false), (true, false), (false, true)] {
        let app = test_app_with_oauth_flags(oauth, mcp).await;
        for path in [
            "/api/does-not-exist",
            "/nope",
            "/.well-known/openid-configuration",
            "/.well-known/oauth-authorization-server/api/mcp",
        ] {
            let (status, headers, _) = send(&app, get(path)).await;
            let flags = format!("oauth={oauth} mcp={mcp} {path}");
            assert_eq!(status, StatusCode::NOT_FOUND, "{flags}");
            assert!(headers.get("www-authenticate").is_none(), "{flags}");
            assert_eq!(cache_control(&headers), Some("no-store"), "{flags}");
        }
    }
}

#[tokio::test]
async fn no_credential_is_a_401_carrying_the_resource_metadata_challenge() {
    let app = mcp_app().await;
    let (status, headers, body) = send(
        &app,
        mcp_request(
            None,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
            &[],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(www_authenticate(&headers), CHALLENGE);
    assert!(body["error"].is_string(), "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));

    // A non-bearer scheme is the same: no token was presented.
    let (status, headers, _) = send(
        &app,
        mcp_request(None, &json!({}), &[("authorization", "Basic dXNlcjpwdw==")]),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(www_authenticate(&headers), CHALLENGE);
}

#[tokio::test]
async fn a_rejected_credential_is_a_401_with_invalid_token() {
    let app = mcp_app().await;
    let (session, _) = register(&app, "mcp-jwt@example.com", PW).await;
    let invalid = format!("{CHALLENGE}, error=\"invalid_token\"");
    for token in [
        "garbage".to_string(),
        format!("tcgo_{}", "0".repeat(64)),
        format!("tcgl_{}", "0".repeat(64)),
        // A session JWT is a real credential, but not one this endpoint takes.
        session,
    ] {
        let (status, headers, _) = send(&app, legacy(&token, "tools/list", json!({}))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{token}");
        assert_eq!(www_authenticate(&headers), invalid, "{token}");
    }
}

#[tokio::test]
async fn an_api_key_and_an_mcp_token_work_but_an_api_audience_token_does_not() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-auth@example.com", "read_write").await;
    assert_eq!(
        status_of(&app, legacy(&key, "tools/list", json!({}))).await,
        StatusCode::OK
    );

    // A token for the MCP resource, through the real authorize → token flow.
    let (_, _, tokens) = connected(&app, "mcp-oauth@example.com").await;
    let mcp_token = access_of(&tokens);
    assert_eq!(
        status_of(&app, legacy(&mcp_token, "tools/list", json!({}))).await,
        StatusCode::OK
    );

    // A token approved for the REST API resource is refused here (audience separation)…
    let (_, api_token) = token_for(&app, &session, "read write", API_RESOURCE).await;
    let (status, headers, _) = send(&app, legacy(&api_token, "tools/list", json!({}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(www_authenticate(&headers).contains("error=\"invalid_token\""));
    // …while the MCP token is refused on REST.
    assert_eq!(
        status_of(&app, get_with_bearer("/api/collection/mtg", &mcp_token)).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn a_revoked_grants_token_is_refused() {
    let app = mcp_app().await;
    let (_, client_id, tokens) = connected(&app, "mcp-revoke@example.com").await;
    let token = access_of(&tokens);
    assert_eq!(
        status_of(&app, legacy(&token, "tools/list", json!({}))).await,
        StatusCode::OK
    );
    let (status, _, _) = send(
        &app,
        form_post(
            "/api/oauth/revoke",
            &form(&[("token", &token), ("client_id", &client_id)]),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        status_of(&app, legacy(&token, "tools/list", json!({}))).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn without_mcp_enabled_the_endpoint_does_not_exist() {
    for (oauth, mcp) in [(true, false), (false, false)] {
        let app = test_app_with_oauth_flags(oauth, mcp).await;
        let (_, key) = user_with_key(&app, "mcp-off@example.com", "read_write").await;
        assert_eq!(
            status_of(&app, legacy(&key, "tools/list", json!({}))).await,
            StatusCode::NOT_FOUND,
            "OAUTH_ENABLED={oauth}"
        );
    }
}

// ---------- protocol: the legacy (initialize) era ----------

#[tokio::test]
async fn the_legacy_handshake_is_served_statelessly_as_json() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-legacy@example.com", "read_write").await;

    for version in ["2025-06-18", "2025-11-25"] {
        let (status, headers, body) = send(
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
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert!(headers.get("mcp-session-id").is_none(), "stateless");
        assert_eq!(content_type(&headers), Some("application/json"));
        let result = &body["result"];
        assert_eq!(result["protocolVersion"], version);
        assert_eq!(result["serverInfo"]["name"], "tcglense");
        assert!(result["capabilities"]["tools"].is_object(), "{result:?}");
        // Prompts and resources too (`security_tests::mcp_prompts_resources` covers them).
        assert!(result["capabilities"]["prompts"].is_object(), "{result:?}");
        assert!(
            result["capabilities"]["resources"].is_object(),
            "{result:?}"
        );
        assert!(
            result["instructions"]
                .as_str()
                .is_some_and(|i| i.contains("explicit confirmation")),
            "{result:?}"
        );
    }

    // The initialized notification is accepted with no body.
    let (status, headers, _) = send(
        &app,
        mcp_request(
            Some(&key),
            &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            &[("mcp-protocol-version", LEGACY)],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(headers.get("mcp-session-id").is_none());

    // ping
    let (status, _, body) = send(&app, legacy(&key, "ping", json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["result"].is_object(), "{body:?}");

    // GET (the legacy server→client stream) and DELETE (session end) do not exist.
    for method in ["GET", "DELETE"] {
        let request = Request::builder()
            .method(method)
            .uri(MCP)
            .header("host", HOST)
            .header("accept", "text/event-stream")
            .header(AUTHORIZATION, format!("Bearer {key}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            status_of(&app, request).await,
            StatusCode::METHOD_NOT_ALLOWED,
            "{method}"
        );
    }
}

#[tokio::test]
async fn tools_list_names_every_tool_with_schemas_and_annotations() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-list@example.com", "read").await;
    let (status, headers, body) = send(&app, legacy(&key, "tools/list", json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers.get("mcp-session-id").is_none());
    let tools = body["result"]["tools"].as_array().expect("tools");
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "search_cards",
            "list_printings",
            "search_art_tags",
            "search_oracle_tags",
            "search_keywords",
            "search_rules",
            "list_releases",
            "get_card",
            "list_sets",
            "get_set",
            "get_catalog_info",
            "get_holdings",
            "add_cards",
            "remove_cards",
            "change_card_printings",
            "list_holdings",
            "get_holdings_analysis",
            "get_product_holdings",
            "list_product_holdings",
            "add_products",
            "remove_products",
            "import_collection",
            "get_import_job",
            "export_holdings",
            "import_deck",
            "export_deck",
            "search_precons",
            "get_precon",
            "get_buildable_precons",
            "search_products",
            "get_product",
            "get_product_analysis",
            "list_decks",
            "get_deck",
            "get_deck_analysis",
            "compare_decks",
            "get_needed_cards",
            "get_buy_list",
            "find_decks_with_card",
            "get_shared_cards",
            "create_deck",
            "update_deck",
            "delete_deck",
            "copy_deck",
            "add_deck_cards",
            "remove_deck_cards",
            "move_deck_cards",
            "change_deck_card_printings",
            "create_deck_section",
            "update_deck_section",
            "delete_deck_section",
            "reorder_deck_sections",
            "list_deck_snapshots",
            "snapshot_deck",
            "restore_deck_snapshot",
            "delete_deck_snapshot",
            "list_deck_folders",
            "create_deck_folder",
            "rename_deck_folder",
            "delete_deck_folder",
            "move_deck_to_folder",
            "add_deck_to_collection",
            "list_binders",
            "get_binder",
            "find_binders_with_card",
            "fill_binder_gaps",
            "add_binder_gaps_to_wish_list",
            "get_account",
            "get_sharing",
            "set_sharing",
            "get_public_profile",
            "list_life_games",
            "get_life_game",
            "get_deck_records",
            "start_life_game",
            "change_life",
            "undo_life_change",
            "finish_life_game",
            "update_life_game",
            "delete_life_game",
            "add_life_player",
            "update_life_player",
            "remove_life_player",
            "reorder_life_players",
            "list_leagues",
            "get_league",
            "create_league",
            "update_league",
            "delete_league",
            "add_league_player",
            "update_league_player",
            "remove_league_player",
            "pair_league_round",
            "add_league_match",
            "delete_league_match",
            "start_league_match",
            "join_play_room",
            "load_play_deck",
            "get_play_table",
            "play_action",
            "leave_play_room",
            "list_price_alerts",
            "create_price_alert",
            "update_price_alert",
            "delete_price_alert",
        ]
    );
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        assert!(tool["title"].is_string(), "{name}");
        assert!(tool["description"].is_string(), "{name}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        assert!(
            tool["inputSchema"]["properties"]["game"].is_object(),
            "{name}"
        );
        let annotations = &tool["annotations"];
        assert_eq!(
            annotations["openWorldHint"],
            matches!(name, "import_collection" | "import_deck"),
            "{name}"
        );
        let writes = WRITE_TOOLS.contains(&name);
        assert_eq!(annotations["readOnlyHint"], !writes, "{name}");
        if writes {
            assert_eq!(annotations["idempotentHint"], false, "{name}");
            assert_eq!(
                annotations["destructiveHint"],
                matches!(
                    name,
                    "remove_cards"
                        | "change_card_printings"
                        | "remove_products"
                        | "import_collection"
                        | "update_deck"
                        | "delete_deck"
                        | "remove_deck_cards"
                        | "change_deck_card_printings"
                        | "update_deck_section"
                        | "delete_deck_section"
                        | "restore_deck_snapshot"
                        | "delete_deck_snapshot"
                        | "rename_deck_folder"
                        | "delete_deck_folder"
                        | "set_sharing"
                        | "undo_life_change"
                        | "update_life_game"
                        | "delete_life_game"
                        | "update_life_player"
                        | "remove_life_player"
                        | "update_league"
                        | "delete_league"
                        | "update_league_player"
                        | "remove_league_player"
                        | "delete_league_match"
                        | "load_play_deck"
                        | "play_action"
                        | "leave_play_room"
                        | "update_price_alert"
                        | "delete_price_alert"
                ),
                "{name}"
            );
            // The two life-change tools and the four play-table writes are the confirmation
            // carve-outs: the user's stated change, or their request to play in a room, is
            // the instruction. Every other write requires explicit confirmation.
            let confirms = tool["description"]
                .as_str()
                .unwrap()
                .contains("explicit confirmation");
            assert_eq!(
                confirms,
                !matches!(
                    name,
                    "change_life"
                        | "undo_life_change"
                        | "join_play_room"
                        | "load_play_deck"
                        | "play_action"
                        | "leave_play_room"
                ),
                "{name}"
            );
        }
    }
    let search = &tools[0]["inputSchema"]["properties"];
    assert_eq!(search["queries"]["maxItems"], 20);
    // `[]` is valid with a filter, so the schema sets no minimum.
    assert!(search["queries"].get("minItems").is_none(), "{search:?}");
    assert_eq!(search["queries"]["items"]["maxLength"], 200);
    assert_eq!(search["limit"]["maximum"], 100);
    assert_eq!(search["page"]["maximum"], 1000);
    assert_eq!(search["filter"]["maxLength"], 1000);
    assert_eq!(search["compact"]["type"], "boolean");
    // Either `queries` or `filter` may be given, so neither is required by the schema.
    assert!(
        tools[0]["inputSchema"]["required"]
            .as_array()
            .is_none_or(|r| r.is_empty()),
        "{:?}",
        tools[0]["inputSchema"]
    );
    // Looked up by name, so a tool added ahead of it does not move the assertion.
    let by_name = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .map(|t| t["inputSchema"].clone())
            .expect(name)
    };
    let add = by_name("add_cards");
    let keywords = by_name("search_keywords");
    assert_eq!(keywords["properties"]["queries"]["maxItems"], 20);
    assert_eq!(keywords["properties"]["limit"]["maximum"], 25);
    let rules = by_name("search_rules");
    assert_eq!(rules["properties"]["queries"]["maxItems"], 10);
    assert_eq!(rules["properties"]["queries"]["minItems"], 1);
    assert_eq!(rules["properties"]["queries"]["items"]["maxLength"], 200);
    assert_eq!(rules["properties"]["limit"]["maximum"], 20);
    assert_eq!(rules["required"], json!(["queries"]));
    // The two tag lookups share one engine, so one set of caps.
    for lookup in ["search_art_tags", "search_oracle_tags"] {
        let schema = by_name(lookup);
        assert_eq!(schema["properties"]["queries"]["maxItems"], 20, "{lookup}");
        assert_eq!(schema["properties"]["queries"]["minItems"], 1, "{lookup}");
        assert_eq!(
            schema["properties"]["queries"]["items"]["maxLength"], 100,
            "{lookup}"
        );
        assert_eq!(schema["properties"]["limit"]["maximum"], 25, "{lookup}");
        assert_eq!(schema["required"], json!(["queries"]), "{lookup}");
    }
    let releases = &by_name("list_releases");
    assert!(releases["properties"]["from"].is_object());
    assert!(releases["properties"]["to"].is_object());
    assert!(
        releases["required"].as_array().is_none_or(|r| r.is_empty()),
        "{releases:?}"
    );
    assert_eq!(add["properties"]["items"]["maxItems"], 50);
    assert_eq!(add["required"], json!(["items"]));

    let deck_add = by_name("add_deck_cards");
    assert_eq!(deck_add["properties"]["items"]["maxItems"], 100);
    assert_eq!(deck_add["required"], json!(["deck_id", "items"]));
    let product = by_name("get_product");
    // The section values are the schema's enum (the `$ref`'d definition), not prose.
    assert_eq!(
        product["properties"]["section"]["$ref"],
        "#/$defs/ProductSection"
    );
    let sections = product["$defs"]["ProductSection"]["enum"].to_string();
    for key in ["contains", "exclusive", "booster", "variable"] {
        assert!(sections.contains(key), "{sections}");
    }
    let precons = by_name("search_precons");
    assert_eq!(precons["properties"]["limit"]["maximum"], 25);
    assert!(precons["properties"]["type"].is_object(), "{precons:?}");
    let analysis = by_name("get_deck_analysis");
    // Three sources (`deck_id`, `deck_id` + `handle`, `precon`): only the kind is required.
    assert_eq!(analysis["required"], json!(["kind"]));
    for source in ["deck_id", "handle", "precon"] {
        assert!(analysis["properties"][source].is_object(), "{source}");
    }
    let kinds = analysis["properties"]["kind"].to_string();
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
        assert!(kinds.contains(kind), "{kinds}");
    }
    assert_eq!(analysis["properties"]["cards_seen"]["maximum"], 30);
    assert_eq!(analysis["properties"]["mulligans"]["maximum"], 6);
    assert_eq!(analysis["properties"]["card"]["maxLength"], 200);
}

// ---------- protocol: the modern (2026-07-28, stateless) era ----------

#[tokio::test]
async fn the_2026_07_28_era_discovers_lists_and_calls_statelessly() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-modern@example.com", "read_write").await;

    let (status, headers, body) =
        send(&app, modern(&key, "server/discover", json!({}), None)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(content_type(&headers), Some("application/json"));
    assert!(headers.get("mcp-session-id").is_none());
    let result = &body["result"];
    assert_eq!(result["resultType"], "complete");
    let versions = result["supportedVersions"].as_array().expect("versions");
    for version in ["2025-03-26", "2025-06-18", "2025-11-25", MODERN] {
        assert!(
            versions.contains(&json!(version)),
            "{version}: {versions:?}"
        );
    }
    assert!(result["capabilities"]["tools"].is_object());
    assert!(result["capabilities"]["prompts"].is_object());
    assert!(result["capabilities"]["resources"].is_object());
    assert!(result["instructions"].is_string());

    let (status, _, body) = send(&app, modern(&key, "tools/list", json!({}), None)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["result"]["resultType"], "complete");
    assert_eq!(
        body["result"]["tools"].as_array().unwrap().len(),
        crate::mcp::server::tool_list_for(&app.state.config).len()
    );

    let (status, _, body) = send(
        &app,
        modern(
            &key,
            "tools/call",
            json!({ "name": "search_cards", "arguments": { "queries": ["white sentinel dmb 1"] } }),
            Some("search_cards"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let result = &body["result"];
    assert_eq!(result["resultType"], "complete");
    assert_eq!(
        structured(result)["results"][0]["cards"][0]["id"],
        WHITE_SENTINEL
    );
}

// ---------- Host / Origin validation ----------

#[tokio::test]
async fn foreign_origins_and_hosts_are_refused() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-origin@example.com", "read").await;
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });

    // A present, untrusted Origin is a 403.
    let request = mcp_request(Some(&key), &list, &[("origin", "https://evil.example")]);
    assert_eq!(status_of(&app, request).await, StatusCode::FORBIDDEN);

    // No Origin, the site's own origin and a loopback origin pass the Origin check. (A
    // loopback origin passing here is not browser support — there is no CORS for this
    // endpoint beyond the app-wide Vite dev-origin allowance, so a page on any real origin
    // is still blocked by the browser; see
    // `mcp::allowed_origins`.)
    for origin in [
        None,
        Some("https://sitemap.test"),
        Some("http://localhost:6274"),
    ] {
        let extra: Vec<(&str, &str)> = origin.map(|o| ("origin", o)).into_iter().collect();
        let request = mcp_request(Some(&key), &list, &extra);
        assert_eq!(status_of(&app, request).await, StatusCode::OK, "{origin:?}");
    }

    // DNS-rebinding protection: a foreign Host is refused; the public host and loopback pass.
    for (host, expected) in [
        ("evil.example", StatusCode::FORBIDDEN),
        ("sitemap.test", StatusCode::OK),
        ("127.0.0.1:8080", StatusCode::OK),
    ] {
        let mut request = mcp_request(Some(&key), &list, &[]);
        request.headers_mut().insert("host", host.parse().unwrap());
        assert_eq!(status_of(&app, request).await, expected, "{host}");
    }
}

// ---------- tools ----------

#[tokio::test]
async fn search_cards_resolves_several_queries_with_absolute_links() {
    let app = mcp_app().await;
    // Give one card an image so its `image_url` is populated (the dummy seed has none).
    card::Entity::update_many()
        .col_expr(
            card::Column::ImageNormal,
            sea_orm::sea_query::Expr::value("https://img.example/x.jpg"),
        )
        .filter(card::Column::ExternalId.eq(WHITE_SENTINEL))
        .exec(&app.state.db)
        .await
        .unwrap();
    let (_, key) = user_with_key(&app, "mcp-search@example.com", "read").await;

    let result = call(
        &app,
        &key,
        "search_cards",
        json!({ "queries": [
            "  white sentinel dmb 1 ",
            "reprinted relic dmb",
            "zzzz no such card",
            "white sentinel",
            "reprinted relic",
        ] }),
    )
    .await;
    let results = structured(&result)["results"].clone();
    assert_eq!(results.as_array().unwrap().len(), 5);

    // A set code and collector number in the query pick the exact printing.
    assert_eq!(results[0]["query"], "white sentinel dmb 1");
    let sentinel = &results[0]["cards"][0];
    assert_eq!(sentinel["id"], WHITE_SENTINEL);
    assert_eq!(sentinel["name"], "Dummy White Sentinel");
    assert_eq!(sentinel["set_code"], "dmb");
    assert_eq!(sentinel["set_name"], "Dummy Base Set");
    assert_eq!(sentinel["collector_number"], "1");
    assert_eq!(
        sentinel["image_url"],
        "https://sitemap.test/api/games/mtg/cards/dummy-dmb-0001/image?size=normal"
    );
    assert_eq!(
        sentinel["url"],
        "https://sitemap.test/cards/mtg/cards/dummy-dmb-0001"
    );
    for key in ["rarity", "usd", "usd_foil"] {
        assert!(sentinel.get(key).is_some(), "{key}");
    }

    // A set word picks the printing — here the older one, which a bare name would not.
    assert_eq!(results[1]["cards"][0]["id"], RELIC_DMB);
    assert_eq!(results[1]["cards"][0]["set_code"], "dmb");
    assert!(results[1]["cards"][0]["image_url"].is_null());
    assert_eq!(results[2]["cards"], json!([]));
    // Every result says whether more matched; the by-name mode never adds a `note`.
    for result in results.as_array().unwrap() {
        assert_eq!(result["has_more"], false, "{result:?}");
        assert!(result.get("note").is_none(), "{result:?}");
    }
    // `has_more` is per query: "dummy" names many seeded cards, so `limit: 1` leaves some
    // behind; the second query has exactly one match. Two queries in one call, so a
    // misaligned pairing of flags to queries would show too.
    let result = call(
        &app,
        &key,
        "search_cards",
        json!({ "queries": ["dummy", "white sentinel dmb 1"], "limit": 1 }),
    )
    .await;
    let limited = structured(&result)["results"].clone();
    assert_eq!(limited[0]["cards"].as_array().unwrap().len(), 1);
    assert_eq!(limited[0]["has_more"], true, "{limited:?}");
    assert_eq!(limited[1]["cards"].as_array().unwrap().len(), 1);
    assert_eq!(limited[1]["has_more"], false, "{limited:?}");
    // A bare name is one distinct card (one representative printing), not every printing
    // (the seed prints "Dummy White Sentinel" several times; its token is another name).
    let sentinels = results[3]["cards"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["name"] == "Dummy White Sentinel")
        .count();
    assert_eq!(sentinels, 1);
    // A bare name is represented by its **newest** printing (the importers' bare-name
    // rule), not the search fold's lowest-id pick: the relic is printed in `dmb` and the
    // later `dmu`.
    assert_eq!(results[4]["cards"][0]["name"], "Dummy Reprinted Relic");
    assert_eq!(results[4]["cards"][0]["id"], RELIC_DMU);

    // An unknown game is a tool error, not a protocol error.
    let result = call(
        &app,
        &key,
        "search_cards",
        json!({ "queries": ["x"], "game": "pokemon" }),
    )
    .await;
    assert!(tool_error(&result).contains("unknown game"));
}

/// A number beside a word that is exactly a set code sits in that set only, so `tla 129` is the Avatar #129
/// and never an Ou*tla*ws of Thunder Junction #129 whose name sorts first.
#[tokio::test]
async fn search_cards_confines_an_exact_set_code_word_to_that_set() {
    use sea_orm::{ActiveModelTrait, Set};

    let app = mcp_app().await;
    let db = &app.state.db;
    crate::test_support::insert_card_set(db, "tla", "Avatar: The Last Airbender", None).await;
    crate::test_support::insert_card_set(db, "otj", "Outlaws of Thunder Junction", None).await;
    for (id, name, set) in [
        ("temple-tla", "Crescent Island Temple", "tla"),
        ("round-otj", "Another Round", "otj"),
    ] {
        let now = chrono::Utc::now();
        card::ActiveModel {
            game: Set(crate::scryfall::GAME.to_string()),
            external_id: Set(id.to_string()),
            name: Set(name.to_string()),
            set_code: Set(set.to_string()),
            set_name: Set(set.to_uppercase()),
            collector_number: Set("129".to_string()),
            lang: Set("en".to_string()),
            digital: Set(false),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("insert card");
    }
    let (_, key) = user_with_key(&app, "mcp-search-tla@example.com", "read").await;

    let result = call(
        &app,
        &key,
        "search_cards",
        json!({ "queries": ["tla 129", "thunder 129"] }),
    )
    .await;
    let results = structured(&result)["results"].clone();
    let tla = results[0]["cards"].as_array().unwrap();
    assert_eq!(tla.len(), 1, "{results:?}");
    assert_eq!(tla[0]["name"], "Crescent Island Temple");
    assert_eq!(tla[0]["set_code"], "tla");
    assert_eq!(tla[0]["collector_number"], "129");
    // A word that is no code still names the set by its name.
    let thunder = results[1]["cards"].as_array().unwrap();
    assert_eq!(thunder.len(), 1, "{results:?}");
    assert_eq!(thunder[0]["set_code"], "otj");
}

#[tokio::test]
async fn list_printings_lists_the_card_then_its_other_printings() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-prints@example.com", "read").await;
    let result = call(
        &app,
        &key,
        "list_printings",
        json!({ "card_id": RELIC_DMU }),
    )
    .await;
    let out = structured(&result);
    let ids: Vec<&str> = out["printings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [RELIC_DMU, RELIC_DMB]);
    assert_eq!(out["total"], 2);
    assert_eq!(out["has_more"], false);

    let result = call(&app, &key, "list_printings", json!({ "card_id": "nope" })).await;
    assert!(tool_error(&result).contains("not found"));
}

#[tokio::test]
async fn search_art_tags_maps_several_words_to_slugs_with_counts() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-art-tags@example.com", "read").await;
    let result = call(
        &app,
        &key,
        "search_art_tags",
        json!({ "queries": ["  Squirrel ", "stone", "rel", "zzzz no such tag"] }),
    )
    .await;
    let results = structured(&result)["results"].clone();
    assert_eq!(results.as_array().unwrap().len(), 4);

    assert_eq!(results[0]["query"], "Squirrel");
    assert_eq!(
        results[0]["tags"],
        json!([{ "slug": "squirrel", "label": "Squirrel", "count": 23 }]),
        "no description key when the tag has none"
    );
    // Starts-with first, then the substring matches by artwork count (the REST lookup's
    // own order).
    let stone: Vec<&str> = results[1]["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["slug"].as_str().unwrap())
        .collect();
    assert_eq!(stone, ["stone", "gemstone", "carved-stone"]);
    assert_eq!(results[2]["tags"][0]["slug"], "relic");
    assert_eq!(results[2]["tags"][0]["count"], 14);
    assert!(results[2]["tags"][0]["description"].is_string());
    assert_eq!(results[3]["tags"], json!([]));
    assert!(results[3].get("error").is_none());

    // `limit` caps each query.
    let result = call(
        &app,
        &key,
        "search_art_tags",
        json!({ "queries": ["o"], "limit": 2 }),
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

/// `search_keywords`: the glossary's own name search per query — the exact keyword first,
/// every word in any order, an empty list for no match, `limit` and `has_more` — with each
/// entry's kind, explanation and glossary link.
#[tokio::test]
async fn search_keywords_explains_keywords_from_the_glossary() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-keywords@example.com", "read").await;
    let result = call(
        &app,
        &key,
        "search_keywords",
        json!({ "queries": ["  Flying ", "strike first", "zzzz no such keyword"] }),
    )
    .await;
    let results = structured(&result)["results"].clone();
    assert_eq!(results.as_array().unwrap().len(), 3);

    assert_eq!(results[0]["query"], "Flying");
    let flying = &results[0]["keywords"][0];
    assert_eq!(flying["name"], "Flying", "the exact keyword leads");
    assert_eq!(flying["kind"], "ability");
    assert!(flying["text"].as_str().is_some_and(|t| t.contains("block")));
    assert_eq!(
        flying["url"], "https://sitemap.test/keywords/mtg/flying",
        "an absolute link to the glossary page"
    );
    assert!(flying.get("slug").is_none(), "the link carries the slug");
    assert!(results[0]["keywords"].as_array().unwrap().len() <= 3);

    let names: Vec<&str> = results[1]["keywords"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"First strike"), "{names:?}");

    assert_eq!(results[2]["keywords"], json!([]));
    assert_eq!(results[2]["has_more"], false);
    assert!(results[2].get("error").is_none());

    // A parameterized keyword says so; `limit` caps a query and `has_more` reports the cut.
    let out = structured(
        &call(
            &app,
            &key,
            "search_keywords",
            json!({ "queries": ["ward", "cycling"], "limit": 1 }),
        )
        .await,
    );
    assert_eq!(out["results"][0]["keywords"][0]["name"], "Ward");
    assert_eq!(out["results"][0]["keywords"][0]["parameterized"], true);
    assert_eq!(out["results"][1]["keywords"].as_array().unwrap().len(), 1);
    assert_eq!(out["results"][1]["keywords"][0]["name"], "Cycling");
    assert_eq!(out["results"][1]["has_more"], true);
}

/// `list_releases`: the release calendar's core, projected — the resolved window echoed, each
/// set with its link, card count and deck / product names beside exact counts, the `sl`-coded
/// set flagged, and the Secret Lair drops with their links; `usual_sale` only on a drop's real
/// first date, `first_released_at` only for a straggler listing. The seed is far below every
/// cap, so this covers only the uncut shape; the caps are unit-tested through `project`.
#[tokio::test]
async fn list_releases_projects_the_release_calendar() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-releases@example.com", "read").await;
    let releases = |arguments: Value| {
        let app = &app;
        let key = &key;
        async move { structured(&call(app, key, "list_releases", arguments).await) }
    };

    let out = releases(json!({ "from": "2024-06-01", "to": "2024-06-30" })).await;
    assert_eq!(out["from"], "2024-06-01");
    assert_eq!(out["to"], "2024-06-30");
    assert_eq!(out["calendar_url"], "https://sitemap.test/releases/mtg");
    let sets = out["sets"].as_array().unwrap();
    assert_eq!(sets.len(), 1, "{sets:?}");
    let dmu = &sets[0];
    assert_eq!(dmu["code"], "dmu");
    assert_eq!(dmu["name"], "Dummy Universe");
    assert_eq!(dmu["released_at"], "2024-06-20");
    assert!(dmu["card_count"].as_i64().unwrap() > 0);
    assert_eq!(dmu["url"], "https://sitemap.test/cards/mtg/sets/dmu");
    assert!(dmu.get("secret_lair").is_none(), "only a true flag is sent");
    assert_eq!(dmu["precon_count"], 1);
    assert_eq!(dmu["precons"], json!(["Dummy Universe Commander"]));
    assert_eq!(dmu["product_count"], 2);
    assert_eq!(
        dmu["products"],
        json!([
            "Dummy Universe Commander Deck",
            "Dummy Universe Draft Booster Box"
        ])
    );
    assert_eq!(out["secret_lair_drops"], json!([]));
    // Nothing is cut in this small window: no omitted counts and no continuation dates (the
    // caps themselves are exercised through `project` in `mcp::tools::releases`' unit tests).
    for key in [
        "sets_omitted",
        "sets_next_from",
        "secret_lair_drops_omitted",
        "secret_lair_drops_next_from",
    ] {
        assert!(out.get(key).is_none(), "{key}: {out}");
    }

    let out = releases(json!({ "from": "2026-09-01", "to": "2026-09-30" })).await;
    assert_eq!(out["sets"][0]["code"], "slz");
    assert_eq!(out["sets"][0]["secret_lair"], true);
    let drops = out["secret_lair_drops"].as_array().unwrap();
    assert_eq!(drops.len(), 1, "{drops:?}");
    assert_eq!(drops[0]["title"], "Eldraine Wonderland");
    assert_eq!(drops[0]["released_at"], "2026-09-25");
    assert_eq!(
        drops[0]["url"],
        "https://sitemap.test/cards/mtg/sets/sld?drop=Eldraine%20Wonderland"
    );
    // A Friday: no usual sale; the window holds its first date, so no `first_released_at`,
    // and the sale time is said to be unknown.
    assert!(drops[0].get("usual_sale").is_none(), "{:?}", drops[0]);
    assert!(drops[0].get("first_released_at").is_none());
    assert_eq!(drops[0]["sale_time_unknown"], true, "{:?}", drops[0]);

    // The drop sells on Monday 09-28, with straggler cards on Monday 10-05.
    for (numbers, date) in [
        (["1", "2", "3"].as_slice(), "2026-09-28"),
        (["4", "5"].as_slice(), "2026-10-05"),
    ] {
        card::Entity::update_many()
            .col_expr(
                card::Column::ReleasedAt,
                sea_orm::sea_query::Expr::value(Some(date.to_string())),
            )
            .filter(card::Column::SetCode.eq("sld"))
            .filter(card::Column::CollectorNumber.is_in(numbers.iter().copied()))
            .exec(&app.state.db)
            .await
            .unwrap();
    }
    let out = releases(json!({ "from": "2026-09-01", "to": "2026-09-30" })).await;
    let drop = &out["secret_lair_drops"][0];
    assert_eq!(drop["released_at"], "2026-09-28");
    assert_eq!(drop["usual_sale"]["starts_at"], "2026-09-28T16:00:00Z");
    assert_eq!(drop["usual_sale"]["queue_opens_at"], "2026-09-28T15:00:00Z");
    assert!(drop.get("sale_time_unknown").is_none(), "{drop:?}");
    let out = releases(json!({ "from": "2026-10-01", "to": "2026-10-31" })).await;
    let drop = &out["secret_lair_drops"][0];
    assert_eq!(drop["released_at"], "2026-10-05");
    assert_eq!(drop["first_released_at"], "2026-09-28");
    assert!(
        drop.get("usual_sale").is_none(),
        "that sale already happened"
    );
    assert!(
        drop.get("sale_time_unknown").is_none(),
        "a straggler's sale isn't unknown: {drop:?}"
    );

    // No bounds: the core's default window, today through today + 90 days, echoed.
    let out = releases(json!({})).await;
    let from: chrono::NaiveDate = out["from"].as_str().unwrap().parse().unwrap();
    let to: chrono::NaiveDate = out["to"].as_str().unwrap().parse().unwrap();
    assert_eq!((to - from).num_days(), 90);
}

/// `search_cards` filter mode, the art-tag path: `art:` terms AND (hierarchy-expanded), one
/// printing per card — a printing that matched — most popular first, `set:` pinning that
/// set's printing of a shared artwork, a name query narrowing, the grammar's own directives
/// overriding the defaults, an empty result carrying the note, and `has_more`.
#[tokio::test]
async fn search_cards_filter_mode_finds_cards_by_art_and_traits() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-filter@example.com", "read").await;
    let search = |arguments: Value| {
        let app = &app;
        let key = &key;
        async move { structured(&call(app, key, "search_cards", arguments).await) }
    };
    let ids = |result: &Value| -> Vec<String> {
        result["cards"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap().to_string())
            .collect()
    };
    let names = |result: &Value| -> Vec<String> {
        result["cards"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_string())
            .collect()
    };

    // A filter alone: one result group, `query: ""`. The relic's painting is printed twice
    // but the card appears once (the `unique:cards` default), with absolute links.
    let out = search(json!({ "filter": "art:relic" })).await;
    let results = out["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    let only = &results[0];
    assert_eq!(only["query"], "");
    assert_eq!(names(only), ["Dummy Reprinted Relic"]);
    let id = only["cards"][0]["id"].as_str().unwrap();
    assert!([RELIC_DMB, RELIC_DMU].contains(&id), "{id}");
    assert_eq!(
        only["cards"][0]["url"],
        format!("https://sitemap.test/cards/mtg/cards/{id}")
    );
    assert_eq!(only["has_more"], false);
    assert!(only.get("note").is_none(), "{only:?}");

    // Two `art:` terms are an AND; one no artwork carries with the other is empty + note.
    let out = search(json!({ "filter": "art:relic art:glowing-rune" })).await;
    assert_eq!(names(&out["results"][0]), ["Dummy Reprinted Relic"]);
    let out = search(json!({ "filter": "art:relic art:squirrel" })).await;
    assert_eq!(out["results"][0]["cards"], json!([]));
    assert!(
        out["results"][0]["note"]
            .as_str()
            .is_some_and(|n| n.contains("search_art_tags")),
        "{out:?}"
    );
    // A parent tag finds the child-tagged artwork (hierarchy expanded at ingest).
    let out = search(json!({ "filter": "art:animal" })).await;
    assert_eq!(ids(&out["results"][0]), [WHITE_SENTINEL]);
    // An unknown tag or set code matches nothing — an empty answer with the note, not an
    // error.
    for filter in ["art:no-such-tag", "art:relic set:zzz"] {
        let out = search(json!({ "filter": filter })).await;
        assert_eq!(out["results"][0]["cards"], json!([]), "{filter}");
        assert!(out["results"][0]["note"].is_string(), "{filter}");
    }

    // `set:` narrows before the fold, so the shared painting's printing shown is the one in
    // that set (either way round).
    let out = search(json!({ "filter": "art:relic set:dmu" })).await;
    assert_eq!(ids(&out["results"][0]), [RELIC_DMU]);
    let out = search(json!({ "filter": "art:relic set:dmb" })).await;
    assert_eq!(ids(&out["results"][0]), [RELIC_DMB]);

    // Name queries + filter: each query is its own group, every word in the name (a set
    // code here is a name word, not a pin), and no newest-printing swap.
    let out = search(json!({
        "queries": ["RELIC reprinted", "sentinel", "dmb"],
        "filter": "art:object set:dmb"
    }))
    .await;
    let results = out["results"].as_array().unwrap();
    assert_eq!(results[0]["query"], "RELIC reprinted");
    assert_eq!(
        ids(&results[0]),
        [RELIC_DMB],
        "the filter's printing, not the newest"
    );
    assert_eq!(results[1]["cards"], json!([]));
    assert!(results[1]["note"].is_string());
    assert_eq!(results[2]["cards"], json!([]), "no name contains 'dmb'");

    // `unique:prints` lists every matching printing; `order:` / `direction:` are honoured.
    let out = search(json!({
        "queries": ["reprinted relic"],
        "filter": "art:relic unique:prints order:released direction:desc"
    }))
    .await;
    assert_eq!(ids(&out["results"][0]), [RELIC_DMU, RELIC_DMB]);
    let out =
        search(json!({ "filter": "art:relic unique:prints order:released direction:asc" })).await;
    assert_eq!(ids(&out["results"][0]), [RELIC_DMB, RELIC_DMU]);
    let out = search(json!({ "filter": "art:relic unique:prints", "limit": 1 })).await;
    assert_eq!(out["results"][0]["cards"].as_array().unwrap().len(), 1);
    assert_eq!(out["results"][0]["has_more"], true);

    // The default order is EDHREC rank ascending. Tag the relic's painting `animal` too and
    // rank both relic printings (10) above the sentinel (42): the expected order is the
    // opposite of both the fold's group-key order and id order, with both cards ranked, so
    // it only holds if the EDHREC sort runs, ascending.
    card_art_tag::Entity::insert(card_art_tag::ActiveModel {
        id: sea_orm::NotSet,
        game: sea_orm::Set("mtg".to_string()),
        tag_slug: sea_orm::Set("animal".to_string()),
        illustration_id: sea_orm::Set(RELIC_ART.to_string()),
    })
    .exec(&app.state.db)
    .await
    .unwrap();
    card::Entity::update_many()
        .col_expr(
            card::Column::EdhrecRank,
            sea_orm::sea_query::Expr::value(10),
        )
        .filter(card::Column::ExternalId.is_in([RELIC_DMB, RELIC_DMU]))
        .exec(&app.state.db)
        .await
        .unwrap();
    let out = search(json!({ "filter": "art:animal" })).await;
    assert_eq!(
        names(&out["results"][0]),
        ["Dummy Reprinted Relic", "Dummy White Sentinel"]
    );
    assert_eq!(out["results"][0]["has_more"], false);
    let out = search(json!({ "filter": "art:animal", "limit": 1 })).await;
    assert_eq!(names(&out["results"][0]), ["Dummy Reprinted Relic"]);
    assert_eq!(out["results"][0]["has_more"], true);
    // …and re-ranked below the sentinel (100 > 42), the sentinel leads — the opposite of
    // alphabetical order, so a name sort can't pass both steps either.
    card::Entity::update_many()
        .col_expr(
            card::Column::EdhrecRank,
            sea_orm::sea_query::Expr::value(100),
        )
        .filter(card::Column::ExternalId.is_in([RELIC_DMB, RELIC_DMU]))
        .exec(&app.state.db)
        .await
        .unwrap();
    let out = search(json!({ "filter": "art:animal" })).await;
    assert_eq!(
        names(&out["results"][0]),
        ["Dummy White Sentinel", "Dummy Reprinted Relic"]
    );
    // A negated leaf.
    let out = search(json!({ "filter": "art:animal -t:artifact" })).await;
    assert_eq!(ids(&out["results"][0]), [WHITE_SENTINEL]);
}

#[tokio::test]
async fn search_cards_refuses_a_malformed_filter_or_an_empty_call_whole() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-filter-bad@example.com", "read").await;
    // A malformed filter is the compiler's own message, for the whole call.
    let result = call(
        &app,
        &key,
        "search_cards",
        json!({ "queries": ["sentinel"], "filter": "cube:vintage" }),
    )
    .await;
    let message = tool_error(&result);
    assert!(
        !message.is_empty() && !message.contains("internal"),
        "{message}"
    );
    // Neither queries nor a (non-blank) filter.
    for arguments in [
        json!({}),
        json!({ "filter": "   " }),
        json!({ "queries": [] }),
    ] {
        let result = call(&app, &key, "search_cards", arguments.clone()).await;
        assert!(tool_error(&result).contains("queries"), "{arguments}");
    }
}

#[tokio::test]
async fn add_remove_and_get_holdings_move_the_right_list_and_bucket() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-adjust@example.com", "read_write").await;

    // Two regular copies of one card and a foil of another, to the collection (default).
    let result = call(
        &app,
        &key,
        "add_cards",
        json!({ "items": [
            { "card_id": WHITE_SENTINEL, "quantity": 2 },
            { "card_id": BLUE_DRAKE, "foil": true },
        ] }),
    )
    .await;
    let out = structured(&result);
    assert_eq!(out["list"], "collection");
    assert_eq!(out["items"][0]["quantity"], 2);
    assert_eq!(out["items"][0]["foil_quantity"], 0);
    assert_eq!(out["items"][0]["card"]["name"], "Dummy White Sentinel");
    assert_eq!(out["items"][1]["quantity"], 0);
    assert_eq!(out["items"][1]["foil_quantity"], 1);

    // Adding again accumulates (a delta, not a set).
    let result = call(
        &app,
        &key,
        "add_cards",
        json!({ "items": [{ "card_id": WHITE_SENTINEL, "quantity": 3 }] }),
    )
    .await;
    assert_eq!(structured(&result)["items"][0]["quantity"], 5);

    // The wish list is a separate list.
    let result = call(
        &app,
        &key,
        "add_cards",
        json!({ "list": "wishlist", "items": [{ "card_id": WHITE_SENTINEL, "quantity": 4, "foil": true }] }),
    )
    .await;
    assert_eq!(structured(&result)["list"], "wishlist");

    let held = holdings(&app, &key, &[WHITE_SENTINEL, BLUE_DRAKE, "dummy-dmb-0003"]).await;
    assert_eq!(
        held,
        json!([
            { "card_id": WHITE_SENTINEL,
              "collection": { "quantity": 5, "foil_quantity": 0 },
              "wishlist": { "quantity": 0, "foil_quantity": 4 } },
            { "card_id": BLUE_DRAKE,
              "collection": { "quantity": 0, "foil_quantity": 1 },
              "wishlist": { "quantity": 0, "foil_quantity": 0 } },
            { "card_id": "dummy-dmb-0003",
              "collection": { "quantity": 0, "foil_quantity": 0 },
              "wishlist": { "quantity": 0, "foil_quantity": 0 } },
        ])
    );

    // Removal saturates at zero, and a card with nothing left leaves the list.
    let result = call(
        &app,
        &key,
        "remove_cards",
        json!({ "items": [
            { "card_id": WHITE_SENTINEL, "quantity": 100 },
            { "card_id": BLUE_DRAKE, "foil": true },
        ] }),
    )
    .await;
    let out = structured(&result);
    for item in out["items"].as_array().unwrap() {
        assert_eq!(item["quantity"], 0, "{item:?}");
        assert_eq!(item["foil_quantity"], 0, "{item:?}");
    }
    let rows = CollectionItem::find()
        .filter(collection_item::Column::Game.eq("mtg"))
        .count(&app.state.db)
        .await
        .unwrap();
    assert_eq!(rows, 0, "both rows deleted");
    // The wish list was untouched by a collection removal.
    let held = holdings(&app, &key, &[WHITE_SENTINEL]).await;
    assert_eq!(held[0]["wishlist"]["foil_quantity"], 4);
}

#[tokio::test]
async fn one_unknown_card_is_a_per_item_error_and_the_rest_apply() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-unknown@example.com", "read_write").await;
    let result = call(
        &app,
        &key,
        "add_cards",
        json!({ "items": [
            { "card_id": "dummy-nope-9999" },
            { "card_id": WHITE_SENTINEL },
        ] }),
    )
    .await;
    let out = structured(&result);
    let bad = &out["items"][0];
    assert!(bad["card"].is_null());
    assert!(bad["quantity"].is_null());
    assert!(bad["error"].as_str().unwrap().contains("unknown card_id"));
    assert_eq!(out["items"][1]["quantity"], 1);
    assert!(out["items"][1].get("error").is_none());
}

#[tokio::test]
async fn read_only_credentials_can_read_but_never_write() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-ro@example.com", "read").await;
    let (_, token) = token_for(&app, &session, "read", "https://sitemap.test/api/mcp").await;
    let (status, _, deck) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &session,
            json!({ "name": "Read-only target" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    let deck_id = deck["id"].as_i64().expect("deck id");
    let (status, _, binder) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/binders/mtg",
            &session,
            json!({ "name": "Read-only binder", "linked": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{binder:?}");
    let binder_id = binder["id"].as_i64().expect("binder id");

    for (credential, hint) in [(&key, "read_write API key"), (&token, "reconnect")] {
        let result = call(
            &app,
            credential,
            "search_cards",
            json!({ "queries": ["sentinel"] }),
        )
        .await;
        structured(&result);
        let result = call(
            &app,
            credential,
            "search_art_tags",
            json!({ "queries": ["relic"] }),
        )
        .await;
        structured(&result);
        let result = call(
            &app,
            credential,
            "search_oracle_tags",
            json!({ "queries": ["ramp"] }),
        )
        .await;
        structured(&result);
        let result = call(
            &app,
            credential,
            "search_cards",
            json!({ "filter": "art:relic" }),
        )
        .await;
        structured(&result);
        // Every read tool answers a read-only credential.
        let reads = [
            ("list_printings", json!({ "card_id": WHITE_SENTINEL })),
            ("search_keywords", json!({ "queries": ["flying"] })),
            ("search_rules", json!({ "queries": ["702.19b", "layers"] })),
            (
                "list_releases",
                json!({ "from": "2024-06-01", "to": "2024-06-30" }),
            ),
            ("search_precons", json!({})),
            (
                "get_precon",
                json!({ "slug": "dummy-universe-commander-dmu" }),
            ),
            ("search_products", json!({})),
            ("get_product", json!({ "product_id": "900004" })),
            ("list_decks", json!({})),
            ("get_deck", json!({ "deck_id": deck_id })),
            ("get_holdings", json!({ "card_ids": [WHITE_SENTINEL] })),
            ("list_holdings", json!({})),
            ("get_holdings_analysis", json!({ "kind": "summary" })),
            ("get_product_holdings", json!({ "product_ids": ["900001"] })),
            ("list_product_holdings", json!({})),
            (
                "get_deck_analysis",
                json!({ "deck_id": deck_id, "kind": "tokens" }),
            ),
            ("list_deck_folders", json!({})),
            ("list_deck_snapshots", json!({ "deck_id": deck_id })),
            (
                "compare_decks",
                json!({ "deck_id": deck_id, "other_deck_id": deck_id }),
            ),
            ("get_needed_cards", json!({})),
            ("get_buy_list", json!({ "source": "wishlist" })),
            ("find_decks_with_card", json!({ "card_id": WHITE_SENTINEL })),
            ("get_shared_cards", json!({})),
            ("list_binders", json!({})),
            ("get_binder", json!({ "binder_id": binder_id })),
            (
                "find_binders_with_card",
                json!({ "card_id": WHITE_SENTINEL }),
            ),
            ("get_buildable_precons", json!({})),
            ("get_sharing", json!({})),
            ("list_life_games", json!({})),
            ("get_deck_records", json!({})),
            ("get_card", json!({ "card_id": WHITE_SENTINEL })),
            ("list_sets", json!({})),
            ("get_set", json!({ "code": "dmb" })),
            ("get_catalog_info", json!({})),
            ("get_account", json!({})),
            (
                "get_product_analysis",
                json!({ "product_id": "900002", "kind": "containers" }),
            ),
            ("list_price_alerts", json!({})),
            ("list_leagues", json!({})),
            ("export_holdings", json!({})),
            ("export_deck", json!({ "deck_id": deck_id })),
        ];
        // Between them (and the four `search_*` calls above), the reads and the write
        // refusals below cover every listed tool.
        let mut covered: Vec<&str> = reads.iter().map(|(tool, _)| *tool).collect();
        // `get_life_game` needs a game, so its read-only call is in `mcp_life`'s own suite
        // (`read_only_credentials_can_read_games_but_every_life_write_is_refused`).
        covered.extend([
            "search_cards",
            "search_art_tags",
            "search_oracle_tags",
            "get_life_game",
        ]);
        // `get_public_profile` needs someone's public handle, so its read-only call is in
        // `mcp_sharing`'s own suite
        // (`a_read_only_credential_reads_sharing_and_profiles_but_never_sets_sharing`).
        covered.extend(["get_public_profile"]);
        // `get_import_job` needs a link import's job, so its read-only call is in
        // `mcp_transfer`'s own suite (`a_read_only_credential_can_export_but_never_import`).
        covered.push("get_import_job");
        // `get_play_table` needs a play room with an assistant seat, so its read-only call is
        // in `mcp_play`'s own suite (`a_read_only_credential_reads_the_table_but_never_moves`).
        covered.push("get_play_table");
        // `get_league` needs a league, so its read-only call is in `mcp_leagues`' own suite
        // (`a_read_only_credential_reads_leagues_but_every_league_write_is_refused`).
        covered.push("get_league");
        // The printer tools are listed only with `PRINTERS_ENABLED` (off here), so their
        // read-only calls — `list_printers` answering, `print_card` refused — are in
        // `printer_print`'s own suite (`mcp_print_card_needs_write_scope_and_its_declared_arguments`).
        covered.extend(["list_printers", "print_card"]);
        covered.extend(WRITE_TOOLS);
        for name in crate::mcp::server::tool_list()
            .iter()
            .map(|t| t.name.to_string())
        {
            assert!(covered.contains(&name.as_str()), "{name} is not exercised");
        }
        for (tool, arguments) in reads {
            let result = call(&app, credential, tool, arguments).await;
            structured(&result);
        }
        // Every write tool is refused, whatever its arguments.
        for tool in WRITE_TOOLS {
            let result = call(
                &app,
                credential,
                tool,
                json!({
                    "deck_id": deck_id,
                    "name": "Renamed",
                    "items": [{ "card_id": WHITE_SENTINEL, "to_section": "Lands" }]
                }),
            )
            .await;
            let message = tool_error(&result);
            assert!(message.contains("read-only"), "{tool}: {message}");
            assert!(message.contains("nothing was changed"), "{tool}: {message}");
            assert!(message.contains(hint), "{tool}: {message}");
        }
    }
    // Nothing was written: the deck is as the session made it, and there is no other.
    let (status, _, deck) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), &session),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deck["name"], "Read-only target");
    assert_eq!(deck["cards"], json!([]));
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 1);
    let held = holdings(&app, &key, &[WHITE_SENTINEL]).await;
    assert_eq!(held[0]["collection"]["quantity"], 0);
    assert_eq!(
        CollectionItem::find().count(&app.state.db).await.unwrap(),
        0
    );
}

#[tokio::test]
async fn input_caps_are_enforced_and_nothing_is_written() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-caps@example.com", "read_write").await;

    let queries: Vec<String> = (0..21).map(|i| format!("q{i}")).collect();
    let result = call(&app, &key, "search_cards", json!({ "queries": queries })).await;
    assert!(tool_error(&result).contains("at most 20"));
    let result = call(
        &app,
        &key,
        "search_cards",
        json!({ "queries": ["a".repeat(201)] }),
    )
    .await;
    assert!(tool_error(&result).contains("200 characters"));
    let result = call(
        &app,
        &key,
        "search_cards",
        json!({ "queries": ["x", "y"], "limit": 11 }),
    )
    .await;
    assert!(tool_error(&result).contains("limit"));

    let items: Vec<Value> = (0..51)
        .map(|_| json!({ "card_id": WHITE_SENTINEL }))
        .collect();
    let result = call(&app, &key, "add_cards", json!({ "items": items })).await;
    assert!(tool_error(&result).contains("between 1 and 50"));
    let result = call(
        &app,
        &key,
        "add_cards",
        json!({ "items": [
            { "card_id": BLUE_DRAKE },
            { "card_id": WHITE_SENTINEL, "quantity": 101 },
        ] }),
    )
    .await;
    assert!(tool_error(&result).contains("quantity"));
    let ids: Vec<String> = (0..101).map(|i| format!("id{i}")).collect();
    let result = call(&app, &key, "get_holdings", json!({ "card_ids": ids })).await;
    assert!(tool_error(&result).contains("between 1 and 100"));

    let queries: Vec<String> = (0..21).map(|i| format!("q{i}")).collect();
    let result = call(&app, &key, "search_art_tags", json!({ "queries": queries })).await;
    assert!(tool_error(&result).contains("between 1 and 20"));
    let result = call(
        &app,
        &key,
        "search_art_tags",
        json!({ "queries": ["a".repeat(101)] }),
    )
    .await;
    assert!(tool_error(&result).contains("100 characters"));
    let result = call(
        &app,
        &key,
        "search_art_tags",
        json!({ "queries": ["x"], "limit": 26 }),
    )
    .await;
    assert!(tool_error(&result).contains("limit"));
    let result = call(
        &app,
        &key,
        "search_cards",
        json!({ "filter": "f".repeat(1001) }),
    )
    .await;
    assert!(tool_error(&result).contains("filter must be at most 1000"));

    let queries: Vec<String> = (0..21).map(|i| format!("q{i}")).collect();
    let result = call(&app, &key, "search_keywords", json!({ "queries": queries })).await;
    assert!(tool_error(&result).contains("between 1 and 20"));
    let result = call(
        &app,
        &key,
        "search_keywords",
        json!({ "queries": ["a".repeat(101)] }),
    )
    .await;
    assert!(tool_error(&result).contains("100 characters"));
    let result = call(
        &app,
        &key,
        "search_keywords",
        json!({ "queries": ["x"], "limit": 26 }),
    )
    .await;
    assert!(tool_error(&result).contains("limit"));

    // The calendar's own window rules (the core's messages): over 366 days, malformed, and
    // reversed are refused whole.
    for (arguments, message) in [
        (
            json!({ "from": "2026-01-01", "to": "2027-01-02" }),
            "at most 366 days",
        ),
        (json!({ "from": "next week" }), "YYYY-MM-DD"),
        (json!({ "to": "2026/12/01" }), "YYYY-MM-DD"),
        (
            json!({ "from": "2026-02-01", "to": "2026-01-31" }),
            "must not be earlier",
        ),
    ] {
        let result = call(&app, &key, "list_releases", arguments.clone()).await;
        assert!(tool_error(&result).contains(message), "{arguments}");
    }
    for tool in ["list_releases", "search_keywords"] {
        let result = call(
            &app,
            &key,
            tool,
            json!({ "queries": ["x"], "game": "pokemon" }),
        )
        .await;
        assert!(tool_error(&result).contains("unknown game"), "{tool}");
    }
    let queries: Vec<String> = (0..21).map(|i| format!("q{i}")).collect();
    let result = call(
        &app,
        &key,
        "search_cards",
        json!({ "queries": queries, "filter": "t:artifact" }),
    )
    .await;
    assert!(tool_error(&result).contains("at most 20"));
    assert_eq!(
        CollectionItem::find().count(&app.state.db).await.unwrap(),
        0,
        "a rejected call writes nothing, not even its valid items"
    );

    // Arguments of the wrong shape are a protocol-level invalid-params error.
    let (status, _, body) = send(
        &app,
        legacy(
            &key,
            "tools/call",
            json!({ "name": "add_cards", "arguments": { "items": "lots" } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["error"]["code"], -32602, "{body:?}");
}

#[tokio::test]
async fn another_users_holdings_are_untouched() {
    let app = mcp_app().await;
    let (_, alice) = user_with_key(&app, "mcp-alice@example.com", "read_write").await;
    let (_, bob) = user_with_key(&app, "mcp-bob@example.com", "read_write").await;

    call(
        &app,
        &bob,
        "add_cards",
        json!({ "items": [{ "card_id": WHITE_SENTINEL, "quantity": 3 }] }),
    )
    .await;
    let held = holdings(&app, &alice, &[WHITE_SENTINEL]).await;
    assert_eq!(held[0]["collection"]["quantity"], 0);

    // Alice removing "her" copies cannot reach Bob's.
    call(
        &app,
        &alice,
        "remove_cards",
        json!({ "items": [{ "card_id": WHITE_SENTINEL, "quantity": 3 }] }),
    )
    .await;
    let held = holdings(&app, &bob, &[WHITE_SENTINEL]).await;
    assert_eq!(held[0]["collection"]["quantity"], 3);
}

// ---------- rate limiting ----------
//
// Both classes refill continuously (governor's GCRA: one cell every `60s / quota`), and an
// in-process request takes milliseconds, so a few cells come back while a burst is being
// spent. The tests therefore send until the first 429 and bound *when* it arrives, rather
// than pinning it to exactly request `quota + 1`.

#[tokio::test]
async fn unauthenticated_floods_hit_the_per_ip_backstop() {
    let app = mcp_app().await;
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let flood = || mcp_request(None, &list, &[("x-forwarded-for", "203.0.113.50")]);
    // The `Mcp` class allows a burst of 600 per IP; every one of them is a plain 401.
    let mut passed = 0;
    let headers = loop {
        let (status, headers, _) = send(&app, flood()).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            break headers;
        }
        assert_eq!(status, StatusCode::UNAUTHORIZED, "request {passed}");
        passed += 1;
        assert!(passed < 900, "the per-IP class never limited the flood");
    };
    assert!(passed >= 600, "limited after only {passed} requests");
    assert!(headers.get("retry-after").is_some());
    // Another address is unaffected.
    let request = mcp_request(None, &list, &[("x-forwarded-for", "203.0.113.51")]);
    assert_eq!(status_of(&app, request).await, StatusCode::UNAUTHORIZED);
}

/// On `/api/mcp` the per-IP backstop runs **outside** the per-user limiter: a request the
/// IP limiter refuses never reaches the per-user one, so it neither costs that limiter's
/// credential lookup nor draws from the user's bucket. With the opposite order the 300
/// keyed requests from the exhausted address below would drain the user's General bucket
/// (burst 300), and the same key would then be limited from a fresh address too.
#[tokio::test]
async fn the_per_ip_backstop_runs_before_the_per_user_limiter() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-order@example.com", "read").await;
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let from = |ip: &'static str, token: Option<&str>| {
        mcp_request(
            token,
            &list,
            &[("x-forwarded-for", ip), ("mcp-protocol-version", LEGACY)],
        )
    };

    // Exhaust one address's `Mcp` class with credential-less requests.
    let mut sent = 0;
    while status_of(&app, from("203.0.113.60", None)).await != StatusCode::TOO_MANY_REQUESTS {
        sent += 1;
        assert!(sent < 900, "the per-IP class never limited the flood");
    }
    // A burst of keyed requests from it is refused there — and by the IP limiter, before
    // the per-user one (a refilled IP cell may let the odd one through).
    let mut limited = 0;
    for _ in 0..300 {
        if status_of(&app, from("203.0.113.60", Some(&key))).await == StatusCode::TOO_MANY_REQUESTS
        {
            limited += 1;
        }
    }
    assert!(limited >= 250, "only {limited} of 300 were IP-limited");
    // The user's bucket is untouched: the same key from another address goes straight through.
    for i in 0..50 {
        assert_eq!(
            status_of(&app, from("203.0.113.61", Some(&key))).await,
            StatusCode::OK,
            "request {i} from a fresh address was limited — the IP-limited burst drew from \
             the user's bucket"
        );
    }
}

#[tokio::test]
async fn an_mcp_token_shares_the_users_per_user_bucket() {
    let app = mcp_app().await;
    let (session, _, tokens) = connected(&app, "mcp-rl@example.com").await;
    let token = access_of(&tokens);

    // The General class allows a burst of 300 per user. Alternate the session (on a REST
    // read) and the MCP token (on the MCP endpoint): with separate buckets each would get
    // 300 before a 429, so a first 429 well before 600 requests proves they share one. Keep
    // alternating past it: from then on both credentials draw from the same empty bucket,
    // so each sees a 429 (a refilled cell may let the odd request through in between).
    let (mut sent, mut first_429, mut session_429, mut mcp_429) = (0, None, false, false);
    while !(session_429 && mcp_429) {
        let via_mcp = sent % 2 == 1;
        let (status, headers, body) = if via_mcp {
            send(&app, legacy(&token, "ping", json!({}))).await
        } else {
            send(&app, get_with_bearer("/api/auth/me", &session)).await
        };
        if status == StatusCode::TOO_MANY_REQUESTS {
            assert!(headers.get("retry-after").is_some());
            assert_eq!(cache_control(&headers), Some("no-store"));
            first_429.get_or_insert(sent);
            if via_mcp {
                mcp_429 = true;
            } else {
                session_429 = true;
            }
        } else {
            assert_eq!(status, StatusCode::OK, "request {sent}: {body:?}");
        }
        sent += 1;
        assert!(sent < 500, "the two credentials do not share a bucket");
    }
    let first_429 = first_429.expect("limited");
    assert!(first_429 >= 300, "limited after only {first_429} requests");
    assert!(first_429 < 450, "the two credentials do not share a bucket");
}
