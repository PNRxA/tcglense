//! The MCP server's sharing and public-profile tools — `get_sharing` / `set_sharing` (the
//! collection, wish-list and deck visibility toggles' cores), `get_public_profile` (the
//! `GET /api/u/{handle}` core) and the `handle` reads on `list_decks`, `get_deck` and
//! `list_product_holdings` (the public deck and sealed-product routes' cores) — driven
//! through the real router over the seeded dummy catalog and checked against the REST
//! surface they share their cores with: the username precondition, owner-scoped deck
//! loads, read-only credentials refused, and private and unknown answering the same
//! not-found everywhere.

use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};

use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};
use super::mcp_decks::{COMMANDER_SLUG, new_deck};
use crate::entities::deck;
use crate::entities::prelude::{CollectionItem, CollectionVisibility, Deck};

/// Dummy Base Set Collector Booster Box (`dmb`).
const COLLECTOR_BOX: &str = "900001";
/// Dummy Base Set Bundle (`dmb`).
const BUNDLE: &str = "900003";

// ---------- helpers ----------

/// Choose a username over REST; the resulting public handle.
async fn set_username(app: &TestApp, session: &str, name: &str) -> String {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            session,
            json!({ "username": name }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["handle"].as_str().expect("handle").to_string()
}

async fn sharing(app: &TestApp, key: &str) -> Value {
    structured(&call(app, key, "get_sharing", json!({})).await)
}

async fn share(app: &TestApp, key: &str, arguments: Value) -> Value {
    structured(&call(app, key, "set_sharing", arguments).await)
}

/// A REST read as the session: `(status, body)`.
async fn rest(app: &TestApp, session: &str, path: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(app, get_with_bearer(path, session)).await;
    (status, body)
}

/// An anonymous read of the public surface: its status.
async fn anonymous(app: &TestApp, path: &str) -> StatusCode {
    send(app, get(path)).await.0
}

/// A failure's message with the handle it echoes blanked — so "unknown" and "private" can be
/// compared for identity.
fn without(message: &str, handle: &str) -> String {
    message.replace(handle, "<handle>")
}

/// `get_public_profile`'s failure for `handle`, the handle blanked.
async fn profile_miss(app: &TestApp, key: &str, handle: &str) -> String {
    let message =
        tool_error(&call(app, key, "get_public_profile", json!({ "handle": handle })).await);
    without(&message, handle)
}

/// A user with a username and a read_write key: `(session, key, handle)`.
async fn named_user(app: &TestApp, email: &str, name: &str) -> (String, String, String) {
    let (session, key) = user_with_key(app, email, "read_write").await;
    let handle = set_username(app, &session, name).await;
    (session, key, handle)
}

// ---------- get_sharing / set_sharing ----------

#[tokio::test]
async fn sharing_needs_a_username_first_and_nothing_is_written_without_one() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-share-anon@example.com", "read_write").await;
    let deck_id = new_deck(&app, &key, json!({ "name": "Unshared" })).await;

    let state = sharing(&app, &key).await;
    assert_eq!(state["handle"], Value::Null);
    assert_eq!(state["profile_url"], Value::Null);
    assert_eq!(state["profile_public"], false);
    assert_eq!(state["collection"], json!({ "public": false, "url": null }));
    assert_eq!(state["wishlist"], json!({ "public": false, "url": null }));
    assert_eq!(state["public_decks"], json!([]));
    assert_eq!(state["public_deck_count"], 0);
    assert!(
        state["note"].as_str().unwrap().contains("username"),
        "{state:?}"
    );

    for (arguments, what) in [
        (
            json!({ "target": "collection", "public": true }),
            "collection",
        ),
        (json!({ "target": "wishlist", "public": true }), "wish list"),
        (
            json!({ "target": "deck", "deck_id": deck_id, "public": true }),
            "deck",
        ),
    ] {
        let message = tool_error(&call(&app, &key, "set_sharing", arguments).await);
        assert!(
            message.contains(&format!("set a username before making a {what} public")),
            "{message}"
        );
        assert!(message.contains("account settings"), "{message}");
        assert!(message.contains("nothing was changed"), "{message}");
    }
    // Nothing was written: no visibility row, the deck still private.
    assert_eq!(
        CollectionVisibility::find()
            .count(&app.state.db)
            .await
            .unwrap(),
        0
    );
    let (_, deck) = rest(&app, &session, &format!("/api/decks/mtg/{deck_id}")).await;
    assert_eq!(deck["is_public"], false);

    // Making something private needs no username (as on REST).
    let out = share(
        &app,
        &key,
        json!({ "target": "collection", "public": false }),
    )
    .await;
    assert_eq!(out["public"], false);
    assert_eq!(out["url"], Value::Null);
}

#[tokio::test]
async fn set_sharing_is_the_rest_toggle_and_get_sharing_reads_it_back() {
    let app = mcp_app().await;
    let (session, key, handle) = named_user(&app, "mcp-share@example.com", "Sharer").await;
    let deck_id = new_deck(&app, &key, json!({ "from_precon": COMMANDER_SLUG })).await;
    let other_deck = new_deck(&app, &key, json!({ "name": "Kept private" })).await;
    // A display pref the toggle must leave alone.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/collection/mtg/visibility",
            &session,
            json!({ "show_movers": false }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        anonymous(&app, &format!("/api/u/{handle}")).await,
        StatusCode::NOT_FOUND
    );

    let base = format!("https://sitemap.test/u/{handle}");
    let out = share(
        &app,
        &key,
        json!({ "target": "collection", "public": true }),
    )
    .await;
    assert_eq!(out["target"], "collection");
    assert_eq!(out["public"], true);
    assert_eq!(out["handle"], handle.as_str());
    assert_eq!(out["url"], format!("{base}/mtg"));
    assert!(
        out["note"]
            .as_str()
            .unwrap()
            .contains("anyone on the internet")
    );
    assert!(out.get("deck").is_none(), "{out:?}");
    let (_, visibility) = rest(&app, &session, "/api/collection/mtg/visibility").await;
    assert_eq!(visibility["public"], true);
    assert_eq!(
        visibility["show_movers"], false,
        "the display pref is untouched"
    );
    assert_eq!(
        anonymous(&app, &format!("/api/u/{handle}/mtg")).await,
        StatusCode::OK
    );

    let out = share(&app, &key, json!({ "target": "wishlist", "public": true })).await;
    assert_eq!(out["url"], format!("{base}/wishlist/mtg"));
    let (_, visibility) = rest(&app, &session, "/api/wishlist/mtg/visibility").await;
    assert_eq!(visibility["public"], true);

    let out = share(
        &app,
        &key,
        json!({ "target": "deck", "deck_id": deck_id, "public": true }),
    )
    .await;
    assert_eq!(out["url"], format!("{base}/decks/{deck_id}"));
    assert_eq!(out["deck"]["deck_id"], deck_id);
    assert_eq!(out["deck"]["url"], format!("{base}/decks/{deck_id}"));
    assert_eq!(
        anonymous(&app, &format!("/api/u/{handle}/decks/{deck_id}")).await,
        StatusCode::OK
    );
    assert_eq!(
        anonymous(&app, &format!("/api/u/{handle}/decks/{other_deck}")).await,
        StatusCode::NOT_FOUND
    );

    let state = sharing(&app, &key).await;
    assert_eq!(state["handle"], handle.as_str());
    assert_eq!(state["profile_url"], base);
    assert_eq!(state["profile_public"], true);
    assert_eq!(state["note"], Value::Null);
    assert_eq!(state["collection"]["url"], format!("{base}/mtg"));
    assert_eq!(state["wishlist"]["url"], format!("{base}/wishlist/mtg"));
    assert_eq!(state["public_deck_count"], 1);
    assert_eq!(state["decks_truncated"], false);
    assert_eq!(state["public_decks"][0]["deck_id"], deck_id);
    assert_eq!(
        state["public_decks"][0]["url"],
        format!("{base}/decks/{deck_id}")
    );

    // Everything private again: no links, and the profile is the public surface's 404.
    for arguments in [
        json!({ "target": "collection", "public": false }),
        json!({ "target": "wishlist", "public": false }),
        json!({ "target": "deck", "deck_id": deck_id, "public": false }),
    ] {
        let out = share(&app, &key, arguments).await;
        assert_eq!(out["public"], false);
        assert_eq!(out["url"], Value::Null);
        assert!(out["note"].as_str().unwrap().contains("Private"));
    }
    let state = sharing(&app, &key).await;
    assert_eq!(state["profile_public"], false);
    assert_eq!(state["collection"]["url"], Value::Null);
    assert_eq!(state["public_deck_count"], 0);
    assert_eq!(
        anonymous(&app, &format!("/api/u/{handle}")).await,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn set_sharing_loads_the_deck_first_and_refuses_a_bad_shape() {
    let app = mcp_app().await;
    let (_, key, _) = named_user(&app, "mcp-share-owner@example.com", "Keeper").await;
    let (other_session, other_key, _) =
        named_user(&app, "mcp-share-other@example.com", "Other").await;
    let theirs = new_deck(&app, &other_key, json!({ "name": "Theirs" })).await;
    let mine = new_deck(&app, &key, json!({ "name": "Mine" })).await;

    // Another user's deck and an unknown one read the same; nothing is written.
    let foreign = tool_error(
        &call(
            &app,
            &key,
            "set_sharing",
            json!({ "target": "deck", "deck_id": theirs, "public": true }),
        )
        .await,
    );
    let unknown = tool_error(
        &call(
            &app,
            &key,
            "set_sharing",
            json!({ "target": "deck", "deck_id": 999_999, "public": true }),
        )
        .await,
    );
    assert_eq!(foreign, "deck not found");
    assert_eq!(unknown, foreign);
    let (_, deck) = rest(&app, &other_session, &format!("/api/decks/mtg/{theirs}")).await;
    assert_eq!(deck["is_public"], false);

    // A user with no username still gets "deck not found" for a deck that is not theirs —
    // the owner-scoped load comes before the username check.
    let (_, anon_key) = user_with_key(&app, "mcp-share-nameless@example.com", "read_write").await;
    let message = tool_error(
        &call(
            &app,
            &anon_key,
            "set_sharing",
            json!({ "target": "deck", "deck_id": mine, "public": true }),
        )
        .await,
    );
    assert_eq!(message, "deck not found");

    // The shape: a deck needs a deck_id, a list takes none; an unknown target is -32602.
    let message = tool_error(
        &call(
            &app,
            &key,
            "set_sharing",
            json!({ "target": "deck", "public": true }),
        )
        .await,
    );
    assert!(message.contains("needs a deck_id"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "set_sharing",
            json!({ "target": "collection", "deck_id": mine, "public": true }),
        )
        .await,
    );
    assert!(message.contains("only goes with target"), "{message}");
    let (status, _, body) = send(
        &app,
        super::mcp::legacy(
            &key,
            "tools/call",
            json!({
                "name": "set_sharing",
                "arguments": { "target": "profile", "public": true }
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["error"]["code"], -32602, "{body:?}");
    let message = tool_error(
        &call(
            &app,
            &key,
            "set_sharing",
            json!({ "target": "collection", "public": true, "game": "pokemon" }),
        )
        .await,
    );
    assert!(message.contains("unknown game"), "{message}");
    // None of that wrote anything.
    assert_eq!(
        CollectionVisibility::find()
            .count(&app.state.db)
            .await
            .unwrap(),
        0
    );
    let (_, deck) = rest(&app, &other_session, &format!("/api/decks/mtg/{theirs}")).await;
    assert_eq!(deck["is_public"], false);
}

#[tokio::test]
async fn a_read_only_credential_reads_sharing_and_profiles_but_never_sets_sharing() {
    let app = mcp_app().await;
    let (owner_session, owner_key, handle) =
        named_user(&app, "mcp-share-ro-owner@example.com", "Shown").await;
    let deck_id = new_deck(&app, &owner_key, json!({ "name": "Shown deck" })).await;
    share(
        &app,
        &owner_key,
        json!({ "target": "deck", "deck_id": deck_id, "public": true }),
    )
    .await;

    let (session, key) = user_with_key(&app, "mcp-share-ro@example.com", "read").await;
    set_username(&app, &session, "Reader").await;
    structured(&call(&app, &key, "get_sharing", json!({})).await);
    let profile = structured(
        &call(
            &app,
            &key,
            "get_public_profile",
            json!({ "handle": handle }),
        )
        .await,
    );
    assert_eq!(profile["deck_count"], 1);
    for arguments in [
        json!({ "target": "collection", "public": true }),
        json!({ "target": "deck", "deck_id": deck_id, "public": false }),
    ] {
        let message = tool_error(&call(&app, &key, "set_sharing", arguments).await);
        assert!(message.contains("read-only"), "{message}");
        assert!(message.contains("nothing was changed"), "{message}");
    }
    assert_eq!(
        CollectionVisibility::find()
            .count(&app.state.db)
            .await
            .unwrap(),
        0
    );
    let (_, deck) = rest(&app, &owner_session, &format!("/api/decks/mtg/{deck_id}")).await;
    assert_eq!(deck["is_public"], true);
}

// ---------- get_public_profile ----------

#[tokio::test]
async fn get_public_profile_reads_only_what_is_public() {
    let app = mcp_app().await;
    let (_, owner_key, handle) =
        named_user(&app, "mcp-profile-owner@example.com", "Collector").await;
    structured(
        &call(
            &app,
            &owner_key,
            "add_cards",
            json!({ "items": [{ "card_id": super::mcp::WHITE_SENTINEL, "quantity": 3 }] }),
        )
        .await,
    );
    let shown = new_deck(&app, &owner_key, json!({ "from_precon": COMMANDER_SLUG })).await;
    let hidden = new_deck(&app, &owner_key, json!({ "name": "Secret brew" })).await;
    share(
        &app,
        &owner_key,
        json!({ "target": "collection", "public": true }),
    )
    .await;
    share(
        &app,
        &owner_key,
        json!({ "target": "deck", "deck_id": shown, "public": true }),
    )
    .await;

    let (_, viewer) = user_with_key(&app, "mcp-profile-viewer@example.com", "read_write").await;
    // The handle resolves case-insensitively; the answer carries the canonical one.
    let profile = structured(
        &call(
            &app,
            &viewer,
            "get_public_profile",
            json!({ "handle": format!(" {} ", handle.to_uppercase()) }),
        )
        .await,
    );
    let base = format!("https://sitemap.test/u/{handle}");
    assert_eq!(profile["handle"], handle.as_str());
    assert_eq!(profile["username"], "Collector");
    assert!(profile["member_since"].is_string());
    assert_eq!(profile["url"], base);
    assert_eq!(profile["collection"]["unique_cards"], 1);
    assert_eq!(profile["collection"]["total_cards"], 3);
    assert_eq!(profile["collection"]["url"], format!("{base}/mtg"));
    assert_eq!(profile["wishlist"], Value::Null);
    assert_eq!(profile["deck_count"], 1);
    assert_eq!(profile["decks_truncated"], false);
    let decks = profile["decks"].as_array().unwrap();
    assert_eq!(decks.len(), 1);
    assert_eq!(decks[0]["deck_id"], shown);
    assert_eq!(decks[0]["url"], format!("{base}/decks/{shown}"));
    assert_eq!(decks[0]["folder_id"], Value::Null);
    assert!(!profile.to_string().contains("Secret brew"));
    assert!(
        !profile
            .to_string()
            .contains(&format!("\"deck_id\":{hidden}"))
    );
    // No PII rides along.
    assert!(!profile.to_string().contains("example.com"));

    // An unknown handle, a malformed one and a real one that shares nothing: one message.
    let (_, _, quiet) = named_user(&app, "mcp-profile-quiet@example.com", "Quiet").await;
    let quiet_message = profile_miss(&app, &viewer, &quiet).await;
    assert!(
        quiet_message.contains("no public profile"),
        "{quiet_message}"
    );
    assert_eq!(
        profile_miss(&app, &viewer, "nobody-0001").await,
        quiet_message
    );
    assert_eq!(
        profile_miss(&app, &viewer, "not a handle").await,
        quiet_message
    );

    // Bounds: blank and over-long handles are refused as arguments.
    let message = tool_error(
        &call(
            &app,
            &viewer,
            "get_public_profile",
            json!({ "handle": "  " }),
        )
        .await,
    );
    assert!(message.contains("must not be empty"), "{message}");
    let message = tool_error(
        &call(
            &app,
            &viewer,
            "get_public_profile",
            json!({ "handle": "x".repeat(26) }),
        )
        .await,
    );
    assert!(message.contains("at most 25"), "{message}");
}

// ---------- handle on list_decks / get_deck / list_product_holdings ----------

#[tokio::test]
async fn list_decks_and_get_deck_read_another_players_public_decks_by_handle() {
    let app = mcp_app().await;
    let (_, owner_key, handle) = named_user(&app, "mcp-public-decks@example.com", "Brewer").await;
    let shown = new_deck(
        &app,
        &owner_key,
        json!({ "from_precon": COMMANDER_SLUG, "name": "Dragon Tribal" }),
    )
    .await;
    let also = new_deck(&app, &owner_key, json!({ "name": "Elf Tribal" })).await;
    let hidden = new_deck(&app, &owner_key, json!({ "name": "Hidden Tribal" })).await;
    for deck_id in [shown, also] {
        share(
            &app,
            &owner_key,
            json!({ "target": "deck", "deck_id": deck_id, "public": true }),
        )
        .await;
    }

    let (_, viewer) = user_with_key(&app, "mcp-public-viewer@example.com", "read_write").await;
    let base = format!("https://sitemap.test/u/{handle}");
    let listed = structured(&call(&app, &viewer, "list_decks", json!({ "handle": handle })).await);
    let ids: Vec<i64> = listed["decks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["deck_id"].as_i64().unwrap())
        .collect();
    // Public only, most recently updated first (sharing bumped `updated_at`).
    assert_eq!(ids, [also, shown]);
    assert_eq!(listed["total"], 2);
    assert_eq!(listed["has_more"], false);
    // The public form pages too, over the same order.
    let paged = structured(
        &call(
            &app,
            &viewer,
            "list_decks",
            json!({ "handle": handle, "limit": 1, "page": 2 }),
        )
        .await,
    );
    assert_eq!(paged["decks"][0]["deck_id"], shown);
    assert_eq!(
        (paged["total"].clone(), paged["has_more"].clone()),
        (json!(2), json!(false))
    );
    // Folders are private: a folder_id never goes with a handle.
    let message = tool_error(
        &call(
            &app,
            &viewer,
            "list_decks",
            json!({ "handle": handle, "folder_id": 1 }),
        )
        .await,
    );
    assert!(message.contains("folders are private"), "{message}");
    for deck in listed["decks"].as_array().unwrap() {
        let id = deck["deck_id"].as_i64().unwrap();
        assert_eq!(deck["url"], format!("{base}/decks/{id}"));
        assert_eq!(deck["folder_id"], Value::Null);
        assert_eq!(deck["is_public"], true);
    }
    // `query` narrows by name words, as on the user's own list.
    let narrowed = structured(
        &call(
            &app,
            &viewer,
            "list_decks",
            json!({ "handle": handle, "query": "tribal DRAGON" }),
        )
        .await,
    );
    assert_eq!(narrowed["decks"].as_array().unwrap().len(), 1);
    assert_eq!(narrowed["decks"][0]["deck_id"], shown);
    // Without a handle the viewer still reads their own (none).
    let own = structured(&call(&app, &viewer, "list_decks", json!({})).await);
    assert_eq!(own["decks"], json!([]));

    // get_deck by handle: the same read, its link the public page, legality kept.
    let deck = structured(
        &call(
            &app,
            &viewer,
            "get_deck",
            json!({ "handle": handle, "deck_id": shown }),
        )
        .await,
    );
    assert_eq!(deck["deck"]["deck_id"], shown);
    assert_eq!(deck["deck"]["url"], format!("{base}/decks/{shown}"));
    assert_eq!(deck["deck"]["folder_id"], Value::Null);
    assert_eq!(deck["deck"]["card_count"], 33);
    assert_eq!(deck["sections"][0]["name"], "Commander");
    assert!(!deck["cards"].as_array().unwrap().is_empty());
    assert!(deck["legality"].is_object(), "{deck:?}");
    let section = structured(
        &call(
            &app,
            &viewer,
            "get_deck",
            json!({ "handle": handle, "deck_id": shown, "section": "commander" }),
        )
        .await,
    );
    assert_eq!(section["cards"].as_array().unwrap().len(), 1);

    // A private deck, an unknown deck, an unknown handle, and the viewer's own id without
    // the owner's handle: all the one "deck not found".
    let (_, _, nobody_public) = named_user(&app, "mcp-public-none@example.com", "Nobody").await;
    let viewer_deck = new_deck(&app, &viewer, json!({ "name": "Viewer's" })).await;
    for arguments in [
        json!({ "handle": handle, "deck_id": hidden }),
        json!({ "handle": handle, "deck_id": 999_999 }),
        json!({ "handle": "ghost-0001", "deck_id": shown }),
        json!({ "handle": nobody_public, "deck_id": shown }),
        json!({ "handle": handle, "deck_id": viewer_deck }),
        json!({ "deck_id": shown }),
    ] {
        let message = tool_error(&call(&app, &viewer, "get_deck", arguments.clone()).await);
        assert_eq!(message, "deck not found", "{arguments}");
    }
    // list_decks: an unknown handle and one that shares no deck read the same.
    let ghost = tool_error(
        &call(
            &app,
            &viewer,
            "list_decks",
            json!({ "handle": "ghost-0001" }),
        )
        .await,
    );
    let none = tool_error(
        &call(
            &app,
            &viewer,
            "list_decks",
            json!({ "handle": nobody_public }),
        )
        .await,
    );
    assert_eq!(
        without(&ghost, "ghost-0001"),
        without(&none, &nobody_public)
    );
    assert!(ghost.contains("no public decks"), "{ghost}");
    let message = tool_error(
        &call(
            &app,
            &viewer,
            "list_decks",
            json!({ "handle": "x".repeat(26) }),
        )
        .await,
    );
    assert!(message.contains("at most 25"), "{message}");
    // The reads wrote nothing.
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 4);
}

#[tokio::test]
async fn list_product_holdings_reads_another_players_public_lists_by_handle() {
    let app = mcp_app().await;
    let (_, owner_key, handle) = named_user(&app, "mcp-public-sealed@example.com", "Sealer").await;
    for (list, items) in [
        (
            "collection",
            json!([
                { "product_id": COLLECTOR_BOX, "quantity": 2 },
                { "product_id": BUNDLE, "quantity": 1 }
            ]),
        ),
        ("wishlist", json!([{ "product_id": BUNDLE, "quantity": 4 }])),
    ] {
        structured(
            &call(
                &app,
                &owner_key,
                "add_products",
                json!({ "list": list, "items": items }),
            )
            .await,
        );
    }
    share(
        &app,
        &owner_key,
        json!({ "target": "collection", "public": true }),
    )
    .await;

    let (_, viewer) = user_with_key(&app, "mcp-sealed-viewer@example.com", "read_write").await;
    let out = structured(
        &call(
            &app,
            &viewer,
            "list_product_holdings",
            json!({ "handle": handle }),
        )
        .await,
    );
    assert_eq!(out["list"], "collection");
    assert_eq!(out["total"], 2);
    assert_eq!(out["summary"]["unique_products"], 2);
    assert_eq!(out["summary"]["total_products"], 3);
    assert!(
        out["note"]
            .as_str()
            .unwrap()
            .contains("never the cards inside")
    );
    // The same page the public REST route serves.
    let (status, _, rest_page) = send(&app, get(&format!("/api/u/{handle}/mtg/products"))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_page["total"], out["total"]);
    // Filters and paging work as on the user's own list.
    let paged = structured(
        &call(
            &app,
            &viewer,
            "list_product_holdings",
            json!({ "handle": handle, "limit": 1 }),
        )
        .await,
    );
    assert_eq!(paged["products"].as_array().unwrap().len(), 1);
    assert_eq!(paged["has_more"], true);
    let named = structured(
        &call(
            &app,
            &viewer,
            "list_product_holdings",
            json!({ "handle": handle, "query": "bundle" }),
        )
        .await,
    );
    assert_eq!(named["total"], 1);
    assert_eq!(named["products"][0]["product"]["id"], BUNDLE);
    // Without a handle the viewer reads their own (nothing).
    let own = structured(&call(&app, &viewer, "list_product_holdings", json!({})).await);
    assert_eq!(own["total"], 0);

    // The wish list is private: the same answer as an unknown handle's.
    let private = tool_error(
        &call(
            &app,
            &viewer,
            "list_product_holdings",
            json!({ "handle": handle, "list": "wishlist" }),
        )
        .await,
    );
    let unknown = tool_error(
        &call(
            &app,
            &viewer,
            "list_product_holdings",
            json!({ "handle": "ghost-0001", "list": "wishlist" }),
        )
        .await,
    );
    assert_eq!(without(&private, &handle), without(&unknown, "ghost-0001"));
    assert!(private.contains("no public wish list"), "{private}");
    assert!(
        !without(&private, &handle).contains('4'),
        "no count leaks: {private}"
    );

    // Once shared, the wish list reads; the collection made private reads as unknown.
    share(
        &app,
        &owner_key,
        json!({ "target": "wishlist", "public": true }),
    )
    .await;
    let wanted = structured(
        &call(
            &app,
            &viewer,
            "list_product_holdings",
            json!({ "handle": handle, "list": "wishlist" }),
        )
        .await,
    );
    assert_eq!(wanted["products"][0]["quantity"], 4);
    assert_eq!(wanted["summary"]["total_products"], 4);
    share(
        &app,
        &owner_key,
        json!({ "target": "collection", "public": false }),
    )
    .await;
    let hidden = tool_error(
        &call(
            &app,
            &viewer,
            "list_product_holdings",
            json!({ "handle": handle }),
        )
        .await,
    );
    let ghost = tool_error(
        &call(
            &app,
            &viewer,
            "list_product_holdings",
            json!({ "handle": "ghost-0001" }),
        )
        .await,
    );
    assert_eq!(without(&hidden, &handle), without(&ghost, "ghost-0001"));
    assert!(hidden.contains("no public collection"), "{hidden}");
}

#[tokio::test]
async fn every_deck_tool_answers_one_not_found_for_another_games_public_deck() {
    let app = mcp_app().await;
    let (_, owner_key, handle) = named_user(&app, "mcp-public-game@example.com", "Gamer").await;
    let deck_id = new_deck(
        &app,
        &owner_key,
        json!({ "from_precon": COMMANDER_SLUG, "name": "Elsewhere" }),
    )
    .await;
    share(
        &app,
        &owner_key,
        json!({ "target": "deck", "deck_id": deck_id, "public": true }),
    )
    .await;
    let (_, viewer) = user_with_key(&app, "mcp-public-game-viewer@example.com", "read_write").await;

    // Public and readable in its own game first, so what follows is the game check alone.
    let read = structured(
        &call(
            &app,
            &viewer,
            "get_deck",
            json!({ "handle": handle, "deck_id": deck_id }),
        )
        .await,
    );
    assert_eq!(read["deck"]["deck_id"], deck_id);

    // The same public deck, filed under another game (only one game is registered, so the
    // row is moved directly): every handle-taking deck tool answers the one not-found.
    Deck::update_many()
        .col_expr(deck::Column::Game, Expr::value("other-game"))
        .filter(deck::Column::Id.eq(i32::try_from(deck_id).unwrap()))
        .exec(&app.state.db)
        .await
        .unwrap();
    let decks_before = Deck::find().count(&app.state.db).await.unwrap();
    let items_before = CollectionItem::find().count(&app.state.db).await.unwrap();
    for (tool, arguments) in [
        ("get_deck", json!({ "handle": handle, "deck_id": deck_id })),
        (
            "get_deck_analysis",
            json!({ "handle": handle, "deck_id": deck_id, "kind": "stats" }),
        ),
        ("copy_deck", json!({ "handle": handle, "deck_id": deck_id })),
        (
            "add_deck_to_collection",
            json!({ "handle": handle, "deck_id": deck_id }),
        ),
    ] {
        let message = tool_error(&call(&app, &viewer, tool, arguments).await);
        assert_eq!(message, "deck not found", "{tool}");
    }
    // Nothing was copied or added.
    assert_eq!(
        Deck::find().count(&app.state.db).await.unwrap(),
        decks_before
    );
    assert_eq!(
        CollectionItem::find().count(&app.state.db).await.unwrap(),
        items_before
    );
}
