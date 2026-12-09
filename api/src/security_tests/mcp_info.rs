//! The MCP server's two small facts tools, driven through the real router over the seeded
//! dummy catalog: `get_catalog_info` answers exactly what the REST vocabulary and status
//! routes publish (the same cores), minus the status route's free-text detail; `get_account`
//! reads the connected user's username, handle and display currency — never their email.

use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};

#[tokio::test]
async fn get_catalog_info_answers_what_the_rest_routes_publish() {
    let app = mcp_app().await;
    let (_, key) = user_with_key(&app, "mcp-info@example.com", "read").await;

    let info = structured(&call(&app, &key, "get_catalog_info", json!({})).await);
    assert_eq!(info["game"], "mtg");

    // The format vocabulary is `/formats`' own table.
    let (status, _, formats) = send(&app, get("/api/games/mtg/formats")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["formats"], formats["data"]);
    assert_eq!(info["formats"][0]["key"], "standard");

    // The product and precon types are the facets' `types` halves, with exact totals.
    let (status, _, products) = send(&app, get("/api/games/mtg/products/facets")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["product_types"]["types"], products["data"]["types"]);
    assert_eq!(
        info["product_types"]["total"],
        products["data"]["types"].as_array().expect("types").len()
    );
    assert_eq!(info["product_types"]["truncated"], false);
    let (status, _, precons) = send(&app, get("/api/games/mtg/precons/facets")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["precon_types"]["types"], precons["data"]["types"]);
    assert!(info["precon_types"]["types"][0]["type"].is_string());
    assert_eq!(info["precon_types"]["truncated"], false);

    // Freshness mirrors `/status` for the card data — without its free-text detail — and
    // adds the sealed syncs' state and the newest price snapshots.
    let (status, _, card_status) = send(&app, get("/api/games/mtg/status")).await;
    assert_eq!(status, StatusCode::OK);
    let cards = &info["freshness"]["cards"];
    for field in [
        "status",
        "finished_at",
        "source_updated_at",
        "sets_imported",
        "cards_imported",
    ] {
        assert_eq!(cards[field], card_status[field], "{field}");
    }
    assert!(cards.get("detail").is_none(), "{cards:?}");
    let freshness = &info["freshness"];
    for dataset in ["sealed_products", "sealed_contents"] {
        assert!(freshness[dataset]["status"].is_string(), "{dataset}");
        assert!(freshness[dataset].get("detail").is_none(), "{dataset}");
        assert!(
            freshness[dataset].get("source_updated_at").is_none(),
            "{dataset}"
        );
    }
    for snapshot in ["card_prices_as_of", "sealed_prices_as_of"] {
        let value = &freshness[snapshot];
        assert!(
            value.is_null() || value.is_string(),
            "{snapshot}: {value:?}"
        );
    }
    assert!(info["note"].as_str().unwrap().contains("USD"));

    // `include` narrows the answer to the sections named.
    let only = structured(
        &call(
            &app,
            &key,
            "get_catalog_info",
            json!({ "include": ["product_types"] }),
        )
        .await,
    );
    assert!(only["product_types"].is_object());
    for absent in ["formats", "precon_types", "freshness"] {
        assert!(only.get(absent).is_none(), "{absent}: {only:?}");
    }
    let empty = call(&app, &key, "get_catalog_info", json!({ "include": [] })).await;
    assert!(tool_error(&empty).contains("at least one section"));
    let unknown = call(&app, &key, "get_catalog_info", json!({ "game": "nope" })).await;
    assert!(tool_error(&unknown).contains("unknown game"));
}

#[tokio::test]
async fn get_account_reads_the_handle_and_currency_but_never_the_email() {
    let app = mcp_app().await;
    let email = "mcp-account@example.com";
    let (session, key) = user_with_key(&app, email, "read").await;

    // Before a username is chosen: no handle, the default USD with no rate feed needed.
    let account = structured(&call(&app, &key, "get_account", json!({})).await);
    assert_eq!(account["username"], Value::Null);
    assert_eq!(account["handle"], Value::Null);
    assert_eq!(account["currency"], "USD");
    assert_eq!(account["usd_rate"], 1.0);
    assert_eq!(account["rate_as_of"], Value::Null);
    assert!(account["note"].as_str().unwrap().contains("USD"));
    let text = account.to_string();
    assert!(!text.contains(email), "{text}");
    assert!(account.get("email").is_none());
    assert!(account.get("id").is_none());

    // A chosen username reads back with its handle, on the same (read-only) key.
    let (status, _, user) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &session,
            json!({ "username": "infoalice" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{user:?}");
    let account = structured(&call(&app, &key, "get_account", json!({})).await);
    assert_eq!(account["username"], "infoalice");
    assert_eq!(account["handle"], user["handle"]);
    assert!(!account.to_string().contains(email));
}
