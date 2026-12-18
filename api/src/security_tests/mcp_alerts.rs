//! The MCP server's price-alert tools — `list_price_alerts` (read) and `create_price_alert`
//! / `update_price_alert` / `delete_price_alert` (writes) — driven through the real router
//! over the seeded dummy catalog: the REST alert cores they share (an alert made over MCP is
//! the alert `GET /api/alerts` lists), the edge-trigger re-arm, isolation between users, the
//! per-user cap, the read-only refusal, an orphaned target, and that **no** tool result ever
//! carries a delivery credential — the channels stay session-only, readable here only as
//! booleans.

use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set};

use super::harness::*;
use super::mcp::{WHITE_SENTINEL, call, mcp_app, structured, tool_error, user_with_key};
use crate::entities::prelude::{PriceAlert, User};
use crate::entities::{price_alert, user};

/// Dummy Base Set Collector Booster Box (`dmb`, $249.99).
const COLLECTOR_BOX: &str = "900001";
const WEBHOOK: &str = "https://discord.com/api/webhooks/4242/very-secret-webhook-token";
const BOT_TOKEN: &str = "123456:secret-telegram-bot-token";
const CHAT_ID: &str = "987654321";
const ALERT_WRITES: [&str; 3] = [
    "create_price_alert",
    "update_price_alert",
    "delete_price_alert",
];

// ---------- helpers ----------

/// A signed-up user with a `read_write` key: `(session, key)`.
async fn alert_user(app: &TestApp, email: &str) -> (String, String) {
    user_with_key(app, email, "read_write").await
}

/// Create an alert over MCP and return the result's structured content.
async fn create(app: &TestApp, key: &str, arguments: Value) -> Value {
    structured(&call(app, key, "create_price_alert", arguments).await)
}

/// The caller's alerts as REST lists them.
async fn rest_alerts(app: &TestApp, session: &str) -> Value {
    let (status, _, body) = send(app, get_with_bearer("/api/alerts", session)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["data"].clone()
}

async fn user_id(app: &TestApp, email: &str) -> i32 {
    User::find()
        .filter(user::Column::Email.eq(email))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("user")
        .id
}

async fn alert_row(app: &TestApp, id: i64) -> Option<price_alert::Model> {
    PriceAlert::find_by_id(id as i32)
        .one(&app.state.db)
        .await
        .unwrap()
}

// ---------- tests ----------

#[tokio::test]
async fn alerts_made_over_mcp_are_the_alerts_rest_lists() {
    let app = mcp_app().await;
    let (session, key) = alert_user(&app, "mcp-alerts@example.com").await;

    let empty = structured(&call(&app, &key, "list_price_alerts", json!({})).await);
    assert_eq!(empty["alerts"], json!([]));
    assert_eq!(empty["total"], 0);
    assert_eq!(empty["has_more"], false);

    // A card alert: finish defaults to nonfoil, a number threshold is normalised.
    let created = create(
        &app,
        &key,
        json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": 2.5 }),
    )
    .await;
    let card_alert = &created["alert"];
    assert_eq!(card_alert["target"]["kind"], "card");
    assert_eq!(card_alert["target"]["id"], WHITE_SENTINEL);
    assert_eq!(card_alert["target"]["in_catalog"], true);
    assert_eq!(card_alert["target"]["set_code"], "dmb");
    assert_eq!(
        card_alert["target"]["url"],
        format!("https://sitemap.test/cards/mtg/cards/{WHITE_SENTINEL}")
    );
    assert_eq!(card_alert["finish"], "nonfoil");
    assert_eq!(card_alert["direction"], "below");
    assert_eq!(card_alert["threshold_usd"], "2.50");
    assert_eq!(card_alert["enabled"], true);
    assert_eq!(card_alert["triggered"], false);
    let card_alert_id = card_alert["alert_id"].as_i64().unwrap();

    // No channel is set up: the result says so and where to fix it.
    let delivery = &created["delivery"];
    assert_eq!(delivery["any_channel_enabled"], false);
    assert_eq!(delivery["discord"], false);
    assert_eq!(delivery["settings_url"], "https://sitemap.test/alerts");
    assert!(
        delivery["note"]
            .as_str()
            .unwrap()
            .contains("No notification channel")
    );

    // A sealed-product alert, foil, a "$" string threshold.
    let created = create(
        &app,
        &key,
        json!({
            "product_id": COLLECTOR_BOX,
            "direction": "above",
            "threshold_usd": "$300",
            "finish": "foil",
        }),
    )
    .await;
    let product_alert = &created["alert"];
    assert_eq!(product_alert["target"]["kind"], "product");
    assert_eq!(product_alert["target"]["id"], COLLECTOR_BOX);
    assert_eq!(
        product_alert["target"]["url"],
        format!("https://sitemap.test/sealed/mtg/{COLLECTOR_BOX}")
    );
    assert_eq!(product_alert["threshold_usd"], "300.00");
    assert_eq!(product_alert["finish"], "foil");
    let product_alert_id = product_alert["alert_id"].as_i64().unwrap();

    // REST lists both, the same values, most recently changed first.
    let rest = rest_alerts(&app, &session).await;
    assert_eq!(rest.as_array().unwrap().len(), 2);
    assert_eq!(rest[0]["id"], product_alert_id);
    assert_eq!(rest[0]["target"]["external_id"], COLLECTOR_BOX);
    assert_eq!(rest[0]["threshold"], "300.00");
    assert_eq!(rest[1]["id"], card_alert_id);
    let listed = structured(&call(&app, &key, "list_price_alerts", json!({})).await);
    assert_eq!(listed["total"], 2);
    let ids: Vec<i64> = listed["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["alert_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [product_alert_id, card_alert_id]);
    assert_eq!(
        listed["alerts"][1]["target"]["name"],
        rest[1]["target"]["name"]
    );
    assert_eq!(
        listed["alerts"][1]["target"]["current_price_usd"],
        rest[1]["target"]["current_price"]
    );

    // Delete: answers the alert as it was, and REST no longer lists it.
    let deleted = structured(
        &call(
            &app,
            &key,
            "delete_price_alert",
            json!({ "alert_id": card_alert_id }),
        )
        .await,
    );
    assert_eq!(deleted["deleted"]["alert_id"], card_alert_id);
    assert_eq!(deleted["deleted"]["threshold_usd"], "2.50");
    let rest = rest_alerts(&app, &session).await;
    assert_eq!(rest.as_array().unwrap().len(), 1);
    assert_eq!(rest[0]["id"], product_alert_id);
    assert!(alert_row(&app, card_alert_id).await.is_none());
}

#[tokio::test]
async fn an_update_overwrites_and_rearms_only_when_the_condition_changes() {
    let app = mcp_app().await;
    let (session, key) = alert_user(&app, "mcp-alerts-update@example.com").await;
    let created = create(
        &app,
        &key,
        json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": "1" }),
    )
    .await;
    let id = created["alert"]["alert_id"].as_i64().unwrap();

    // Fired: latched.
    let mut row: price_alert::ActiveModel = alert_row(&app, id).await.unwrap().into();
    row.triggered = Set(true);
    row.update(&app.state.db).await.unwrap();

    // Pausing is not a condition change: the latch stays.
    let paused = structured(
        &call(
            &app,
            &key,
            "update_price_alert",
            json!({ "alert_id": id, "enabled": false }),
        )
        .await,
    );
    assert_eq!(paused["alert"]["enabled"], false);
    assert_eq!(paused["alert"]["triggered"], true);
    assert_eq!(paused["rearmed"], false);
    assert_eq!(
        paused["previous"],
        json!({ "finish": "nonfoil", "direction": "below", "threshold_usd": "1.00", "enabled": true })
    );

    // A new threshold and direction re-arm it (the REST update's core).
    let updated = structured(
        &call(
            &app,
            &key,
            "update_price_alert",
            json!({ "alert_id": id, "threshold_usd": "7.5", "direction": "above" }),
        )
        .await,
    );
    assert_eq!(updated["alert"]["threshold_usd"], "7.50");
    assert_eq!(updated["alert"]["direction"], "above");
    assert_eq!(updated["alert"]["triggered"], false);
    assert_eq!(updated["alert"]["enabled"], false);
    assert_eq!(updated["rearmed"], true);
    assert_eq!(updated["previous"]["threshold_usd"], "1.00");
    let rest = rest_alerts(&app, &session).await;
    assert_eq!(rest[0]["threshold"], "7.50");
    assert_eq!(rest[0]["direction"], "above");
    assert_eq!(rest[0]["is_active"], false);

    // Nothing to change is refused before anything is read or written.
    let message =
        tool_error(&call(&app, &key, "update_price_alert", json!({ "alert_id": id })).await);
    assert!(message.contains("nothing to change"), "{message}");
    // A bad value is the core's own refusal; nothing changed.
    for (arguments, phrase) in [
        (
            json!({ "alert_id": id, "direction": "sideways" }),
            "direction",
        ),
        (
            json!({ "alert_id": id, "threshold_usd": 0 }),
            "greater than zero",
        ),
        (json!({ "alert_id": id, "finish": "gilded" }), "finish"),
    ] {
        let message = tool_error(&call(&app, &key, "update_price_alert", arguments).await);
        assert!(message.contains(phrase), "{phrase}: {message}");
    }
    let row = alert_row(&app, id).await.unwrap();
    assert_eq!(row.threshold, "7.50");
    assert_eq!(row.direction, "above");
    assert_eq!(row.finish, "nonfoil");
}

#[tokio::test]
async fn create_runs_the_rest_validators() {
    let app = mcp_app().await;
    let (session, key) = alert_user(&app, "mcp-alerts-validate@example.com").await;
    for (arguments, phrase) in [
        (
            json!({ "direction": "below", "threshold_usd": 1 }),
            "exactly one of card_id",
        ),
        (
            json!({
                "card_id": WHITE_SENTINEL,
                "product_id": COLLECTOR_BOX,
                "direction": "below",
                "threshold_usd": 1,
            }),
            "exactly one of card_id",
        ),
        (
            json!({ "card_id": WHITE_SENTINEL, "direction": "sideways", "threshold_usd": 1 }),
            "direction must be",
        ),
        (
            json!({
                "product_id": COLLECTOR_BOX,
                "direction": "below",
                "threshold_usd": 1,
                "finish": "etched",
            }),
            "no etched finish",
        ),
        (
            json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": "0" }),
            "greater than zero",
        ),
        (
            json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": "lots" }),
            "must be a number",
        ),
        (
            json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": 2000000 }),
            "too large",
        ),
        (
            json!({ "card_id": "no-such-card", "direction": "below", "threshold_usd": 1 }),
            "not found",
        ),
        (
            json!({ "product_id": "999999999", "direction": "below", "threshold_usd": 1 }),
            "not found",
        ),
        (
            json!({
                "card_id": WHITE_SENTINEL,
                "direction": "below",
                "threshold_usd": 1,
                "game": "pokemon",
            }),
            "unknown game",
        ),
    ] {
        let message = tool_error(&call(&app, &key, "create_price_alert", arguments).await);
        assert!(message.contains(phrase), "{phrase}: {message}");
    }
    assert_eq!(rest_alerts(&app, &session).await, json!([]));
}

#[tokio::test]
async fn another_users_alert_is_the_same_not_found_as_an_unknown_one() {
    let app = mcp_app().await;
    let (_, owner) = alert_user(&app, "mcp-alerts-owner@example.com").await;
    let (_, other) = alert_user(&app, "mcp-alerts-other@example.com").await;
    let created = create(
        &app,
        &owner,
        json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": 3 }),
    )
    .await;
    let id = created["alert"]["alert_id"].as_i64().unwrap();

    // The other user lists none of it.
    let listed = structured(&call(&app, &other, "list_price_alerts", json!({})).await);
    assert_eq!(listed["total"], 0);

    for alert_id in [id, 999_999] {
        let foreign_update = tool_error(
            &call(
                &app,
                &other,
                "update_price_alert",
                json!({ "alert_id": alert_id, "threshold_usd": 50 }),
            )
            .await,
        );
        assert_eq!(foreign_update, "alert not found");
        let foreign_delete = tool_error(
            &call(
                &app,
                &other,
                "delete_price_alert",
                json!({ "alert_id": alert_id }),
            )
            .await,
        );
        assert_eq!(foreign_delete, "alert not found");
    }
    // An id outside the internal range is refused as a shape error, before any read.
    let message =
        tool_error(&call(&app, &owner, "delete_price_alert", json!({ "alert_id": 0 })).await);
    assert!(
        message.contains("alert_id must be a positive integer"),
        "{message}"
    );

    // Untouched.
    let row = alert_row(&app, id).await.expect("kept");
    assert_eq!(row.threshold, "3.00");
}

#[tokio::test]
async fn a_read_only_credential_lists_alerts_but_never_changes_them() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-alerts-ro@example.com", "read").await;
    let (status, _, made) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/alerts",
            &session,
            json!({
                "game": "mtg",
                "target_kind": "card",
                "external_id": WHITE_SENTINEL,
                "finish": "nonfoil",
                "direction": "below",
                "threshold": "4",
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made:?}");
    let id = made["id"].as_i64().unwrap();

    let listed = structured(&call(&app, &key, "list_price_alerts", json!({})).await);
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["alerts"][0]["alert_id"], id);

    for tool in ALERT_WRITES {
        let message = tool_error(
            &call(
                &app,
                &key,
                tool,
                json!({
                    "alert_id": id,
                    "card_id": WHITE_SENTINEL,
                    "direction": "above",
                    "threshold_usd": 99,
                }),
            )
            .await,
        );
        assert!(message.contains("read-only"), "{tool}: {message}");
        assert!(message.contains("nothing was changed"), "{tool}: {message}");
    }
    assert_eq!(PriceAlert::find().count(&app.state.db).await.unwrap(), 1);
    let row = alert_row(&app, id).await.unwrap();
    assert_eq!(row.threshold, "4.00");
    assert_eq!(row.direction, "below");
}

#[tokio::test]
async fn create_keeps_the_per_user_cap() {
    let app = mcp_app().await;
    let email = "mcp-alerts-cap@example.com";
    let (_, key) = alert_user(&app, email).await;
    let uid = user_id(&app, email).await;
    let card = crate::entities::prelude::Card::find()
        .filter(crate::entities::card::Column::ExternalId.eq(WHITE_SENTINEL))
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let now = Utc::now();
    let rows =
        (0..crate::handlers::alerts::MAX_ALERTS_PER_USER).map(|_| price_alert::ActiveModel {
            user_id: Set(uid),
            game: Set("mtg".to_string()),
            target_kind: Set("card".to_string()),
            card_id: Set(Some(card.id)),
            product_id: Set(None),
            finish: Set("nonfoil".to_string()),
            direction: Set("below".to_string()),
            threshold: Set("1.00".to_string()),
            is_active: Set(true),
            triggered: Set(false),
            last_triggered_at: Set(None),
            last_price: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        });
    PriceAlert::insert_many(rows)
        .exec(&app.state.db)
        .await
        .unwrap();

    let message = tool_error(
        &call(
            &app,
            &key,
            "create_price_alert",
            json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": 1 }),
        )
        .await,
    );
    assert!(message.contains("at most 500 alerts"), "{message}");
    assert_eq!(PriceAlert::find().count(&app.state.db).await.unwrap(), 500);

    // The list pages through them, bounded.
    let first = structured(&call(&app, &key, "list_price_alerts", json!({})).await);
    assert_eq!(first["total"], 500);
    assert_eq!(first["alerts"].as_array().unwrap().len(), 25);
    assert_eq!(first["has_more"], true);
    let last = structured(
        &call(
            &app,
            &key,
            "list_price_alerts",
            json!({ "limit": 100, "page": 5 }),
        )
        .await,
    );
    assert_eq!(last["alerts"].as_array().unwrap().len(), 100);
    assert_eq!(last["has_more"], false);
    let beyond = structured(
        &call(
            &app,
            &key,
            "list_price_alerts",
            json!({ "limit": 100, "page": 6 }),
        )
        .await,
    );
    assert_eq!(beyond["alerts"], json!([]));
    for arguments in [
        json!({ "limit": 0 }),
        json!({ "limit": 101 }),
        json!({ "page": 0 }),
    ] {
        let result = call(&app, &key, "list_price_alerts", arguments.clone()).await;
        // Out-of-range numbers are a tool error (or, past u8, a -32602 shape error).
        assert_eq!(result["isError"], true, "{arguments}: {result:?}");
    }
}

#[tokio::test]
async fn an_orphaned_target_still_lists_and_can_be_deleted() {
    let app = mcp_app().await;
    let (_, key) = alert_user(&app, "mcp-alerts-orphan@example.com").await;
    let created = create(
        &app,
        &key,
        json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": 1 }),
    )
    .await;
    let id = created["alert"]["alert_id"].as_i64().unwrap();
    // The catalog row is gone (a re-import): the alert points at nothing.
    let mut row: price_alert::ActiveModel = alert_row(&app, id).await.unwrap().into();
    row.card_id = Set(Some(i32::MAX));
    row.update(&app.state.db).await.unwrap();

    let listed = structured(&call(&app, &key, "list_price_alerts", json!({})).await);
    let target = &listed["alerts"][0]["target"];
    assert_eq!(target["in_catalog"], false);
    assert_eq!(target["id"], Value::Null);
    assert_eq!(target["url"], Value::Null);
    assert_eq!(target["set_code"], Value::Null);
    assert_eq!(target["kind"], "card");

    let deleted =
        structured(&call(&app, &key, "delete_price_alert", json!({ "alert_id": id })).await);
    assert_eq!(deleted["deleted"]["target"]["in_catalog"], false);
    assert!(alert_row(&app, id).await.is_none());
}

#[tokio::test]
async fn no_tool_result_carries_a_delivery_credential() {
    let app = mcp_app().await;
    let email = "mcp-alerts-secret@example.com";
    let (session, key) = alert_user(&app, email).await;
    // The session (the only way in) saves every channel.
    let (status, _, saved) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/alerts/channels",
            &session,
            json!({
                "discord_webhook_url": WEBHOOK,
                "telegram_bot_token": BOT_TOKEN,
                "telegram_chat_id": CHAT_ID,
                "email_enabled": true,
                "collection_move_enabled": true,
                "collection_move_percent": 40,
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved:?}");

    let mut results = Vec::new();
    let created = call(
        &app,
        &key,
        "create_price_alert",
        json!({ "card_id": WHITE_SENTINEL, "direction": "below", "threshold_usd": 1 }),
    )
    .await;
    let id = structured(&created)["alert"]["alert_id"].as_i64().unwrap();
    results.push(created);
    let listed = call(&app, &key, "list_price_alerts", json!({})).await;
    // Booleans only: Discord and Telegram deliver; email is unavailable in tests.
    let delivery = structured(&listed)["delivery"].clone();
    assert_eq!(delivery["discord"], true);
    assert_eq!(delivery["telegram"], true);
    assert_eq!(delivery["email"], false);
    assert_eq!(delivery["any_channel_enabled"], true);
    assert_eq!(delivery["note"], Value::Null);
    results.push(listed);
    results.push(
        call(
            &app,
            &key,
            "update_price_alert",
            json!({ "alert_id": id, "threshold_usd": 2 }),
        )
        .await,
    );
    results.push(
        call(
            &app,
            &key,
            "update_price_alert",
            json!({ "alert_id": 999_999, "enabled": true }),
        )
        .await,
    );
    results.push(call(&app, &key, "delete_price_alert", json!({ "alert_id": id })).await);

    for result in &results {
        let text = result.to_string();
        for secret in [
            WEBHOOK,
            "very-secret-webhook-token",
            BOT_TOKEN,
            CHAT_ID,
            email,
        ] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        // The big-move subscription is a channel-row setting too: never in a tool result.
        assert!(
            !text.contains("collection_move"),
            "big-move settings leaked: {text}"
        );
    }

    // A paused channel is reported as not delivering, still without its settings.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/alerts/channels",
            &session,
            json!({
                "discord_webhook_url": WEBHOOK,
                "discord_enabled": false,
                "telegram_bot_token": "",
                "telegram_chat_id": "",
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let listed = structured(&call(&app, &key, "list_price_alerts", json!({})).await);
    assert_eq!(listed["delivery"]["discord"], false);
    assert_eq!(listed["delivery"]["telegram"], false);
    assert_eq!(listed["delivery"]["any_channel_enabled"], false);
    assert!(!listed.to_string().contains(WEBHOOK));
}

#[tokio::test]
async fn the_rest_alert_routes_stay_session_only() {
    // The MCP tools do not widen REST: an API key is still refused on every alert route.
    let app = mcp_app().await;
    let (_, key) = alert_user(&app, "mcp-alerts-rest@example.com").await;
    for (method, path) in [
        ("GET", "/api/alerts"),
        ("POST", "/api/alerts"),
        ("GET", "/api/alerts/channels"),
        ("PUT", "/api/alerts/channels"),
        ("POST", "/api/alerts/channels/test"),
        ("PUT", "/api/alerts/1"),
        ("DELETE", "/api/alerts/1"),
    ] {
        let (status, _, _) = send(&app, json_with_bearer(method, path, &key, json!({}))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
}
