//! The **deck seal** (`mcp::seal`, the rule in `handlers::tools::play::seal`): while the
//! user's AI assistant is seated at a table that has not finished, no MCP tool call or
//! resource read on the user's credential reveals a deck loaded at another seat there — driven
//! through the real router, with the human half over REST.
//!
//! What they pin down:
//!
//! - **Every tool is classified** ([`reach`], an exhaustive table over `tool_list()`): a tool
//!   that names a deck is refused by the dispatch's argument guard (and its deck argument is
//!   checked against its own input schema, so the table cannot cheat); a fold across the user's
//!   decks redacts, leaves out or refuses; everything else reveals no deck's cards. A new tool
//!   fails [`every_tool_is_classified_and_every_deck_tool_refuses_the_deck_in_play`] until it is
//!   classified — and if it names a deck, the guard already covers it.
//! - **Scope.** Sealed from the lobby on; the user's other decks and the assistant's own deck
//!   stay readable; REST (session and API key) is untouched; an OAuth token is sealed like a
//!   key; another player's public deck at the table is sealed too.
//! - **It lifts** when the game finishes, when the room is closed, when the assistant seat
//!   leaves, and when the room has been idle past `SEAL_IDLE_LIMIT` — every classified tool
//!   then passes the guard again.

use chrono::Utc;
use sea_orm::{ActiveModelTrait, EntityTrait, PaginatorTrait, Set};

use super::harness::*;
use super::mcp::{
    BLUE_DRAKE, WHITE_SENTINEL, call, legacy, mcp_app, structured, token_for, tool_error,
    user_with_key,
};
use super::mcp_play::{open_table, room_row, start, with_seat};
use crate::entities::play_room;
use crate::entities::prelude::PlayAssistantTombstone;
use crate::mcp::seal::IN_PLAY;

const MCP_RESOURCE: &str = "https://sitemap.test/api/mcp";
/// A precon the lifted `get_needed_cards` / `get_buy_list` can name.
const PRECON: &str = "dummy-base-set-jumpstart-tide-dmb";

// ---------- Fixtures ----------

/// The decks of one sealed table.
#[derive(Clone, Copy)]
struct Ids {
    /// The deck the user loaded at their own seat: sealed.
    sealed: i64,
    /// Another deck of the user's, loaded nowhere: always readable.
    other: i64,
    /// The deck the assistant loaded at its own seat: always readable.
    own: i64,
    /// A snapshot of the sealed deck.
    snapshot: i64,
}

struct Table {
    app: TestApp,
    session: String,
    key: String,
    code: String,
    handle: String,
    ids: Ids,
    /// The user's own seat and its token.
    seat: i64,
    token: String,
    /// The assistant's seat.
    assistant_seat: i64,
}

async fn new_deck(app: &TestApp, key: &str, name: &str, cards: Value) -> i64 {
    let created = structured(
        &call(
            app,
            key,
            "create_deck",
            json!({ "name": name, "format": "Modern" }),
        )
        .await,
    );
    let deck_id = created["deck"]["deck_id"].as_i64().expect("deck_id");
    structured(
        &call(
            app,
            key,
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": cards }),
        )
        .await,
    );
    deck_id
}

/// Give the account a handle and make `deck_id` public: the handle.
async fn publish(app: &TestApp, session: &str, username: &str, deck_id: i64) -> String {
    let (status, _, user) = send(
        app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            session,
            json!({ "username": username }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{user:?}");
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            session,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    user["handle"].as_str().expect("handle").to_string()
}

/// Load one of the seat holder's own decks at their seat over REST (seat token + session).
async fn human_loads_deck(
    app: &TestApp,
    session: &str,
    code: &str,
    seat: i64,
    token: &str,
    deck_id: i64,
) {
    let request = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/tools/mtg/play/rooms/{code}/seats/{seat}/deck"
        ))
        .header("x-play-seat", token)
        .header(AUTHORIZATION, format!("Bearer {session}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "source": "deck", "deck_id": deck_id }).to_string(),
        ))
        .unwrap();
    let (status, _, body) = send(app, request).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

/// A lobby where the user has loaded `sealed` at their seat and their assistant `own` at its
/// seat: sealed already, not yet started.
async fn sealed_lobby(email: &str, username: &str) -> Table {
    sealed_lobby_of(email, username, 2).await
}

/// [`sealed_lobby`] at a table of `max_players` chairs.
async fn sealed_lobby_of(email: &str, username: &str, max_players: i32) -> Table {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, email, "read_write").await;
    let sealed = new_deck(
        &app,
        &key,
        "Krenko",
        json!([
            { "card_id": WHITE_SENTINEL, "quantity": 2 },
            { "card_id": BLUE_DRAKE }
        ]),
    )
    .await;
    let other = new_deck(&app, &key, "Spare", json!([{ "card_id": WHITE_SENTINEL }])).await;
    let own = new_deck(
        &app,
        &key,
        "Assistant's",
        json!([{ "card_id": BLUE_DRAKE, "quantity": 3 }]),
    )
    .await;
    let snapshot = structured(
        &call(&app, &key, "snapshot_deck", json!({ "deck_id": sealed })).await,
    )["snapshot"]["snapshot_id"]
        .as_i64()
        .expect("snapshot_id");
    let handle = publish(&app, &session, username, sealed).await;

    let (code, token, seat) = open_table(&app, &session, max_players).await;
    human_loads_deck(&app, &session, &code, seat, &token, sealed).await;
    let joined =
        structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);
    let assistant_seat = joined["room"]["your_seat_id"].as_i64().expect("seat");
    let loaded = structured(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "deck_id": own }),
        )
        .await,
    );
    assert_eq!(loaded["seat"]["ready"], true, "{loaded:?}");
    Table {
        app,
        session,
        key,
        code,
        handle,
        ids: Ids {
            sealed,
            other,
            own,
            snapshot,
        },
        seat,
        token,
        assistant_seat,
    }
}

/// [`sealed_lobby`], started.
async fn sealed_game(email: &str, username: &str) -> Table {
    let table = sealed_lobby(email, username).await;
    start(&table.app, &table.code).await;
    table
}

/// A JSON-RPC call's whole body (a tool error is a result; a bad argument shape is `error`).
async fn rpc(app: &TestApp, token: &str, method: &str, params: Value) -> Value {
    let (status, _, body) = send(app, legacy(token, method, params)).await;
    assert_eq!(status, StatusCode::OK, "{method}: {body:?}");
    body
}

/// Whether a JSON-RPC body is the seal's refusal.
fn is_seal_refusal(body: &Value) -> bool {
    body["result"]["isError"] == json!(true)
        && body["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains(IN_PLAY))
}

// ---------- The classification ----------

/// How a tool can reach a deck's cards.
enum Reach {
    /// It names a deck by `key` in these arguments: the dispatch's guard refuses it.
    Named(&'static str, Value),
    /// It reads across the user's decks without naming one: its own seal check
    /// ([`assert_folds_sealed`] / [`assert_folds_lifted`]).
    Fold,
    /// It reveals no deck's cards (why).
    Not(&'static str),
}

/// Every tool, classified. A tool missing here panics the walk — classify it.
fn reach(tool: &str, ids: Ids, code: &str) -> Reach {
    let Ids {
        sealed,
        other,
        snapshot,
        ..
    } = ids;
    let deck = |extra: Value| {
        let mut args = json!({ "deck_id": sealed });
        if let (Some(args), Some(extra)) = (args.as_object_mut(), extra.as_object()) {
            args.extend(extra.clone());
        }
        args
    };
    match tool {
        // The card catalog, the collection, sealed products, imports, precons, products.
        "search_cards" | "list_printings" | "search_art_tags" | "search_oracle_tags"
        | "search_keywords" | "search_rules" | "list_releases" | "get_card" | "list_sets"
        | "get_set" | "get_catalog_info" => Reach::Not("the public catalog"),
        "get_holdings"
        | "add_cards"
        | "remove_cards"
        | "change_card_printings"
        | "list_holdings"
        | "get_holdings_analysis"
        | "export_holdings" => Reach::Not("the collection / wish list, never a deck"),
        "get_product_holdings" | "list_product_holdings" | "add_products" | "remove_products" => {
            Reach::Not("sealed products held")
        }
        "import_collection" | "get_import_job" => Reach::Not("collection imports"),
        "import_deck" => Reach::Not("creates a new deck from outside data"),
        "search_precons"
        | "get_precon"
        | "get_buildable_precons"
        | "search_products"
        | "get_product"
        | "get_product_analysis" => {
            Reach::Not("public precons and products against the collection")
        }
        "create_deck" => Reach::Not("a new deck: from nothing, a precon or a sealed opening"),
        // Decks named by id.
        "export_deck" => Reach::Named("deck_id", deck(json!({}))),
        "get_deck" => Reach::Named("deck_id", deck(json!({}))),
        "get_deck_analysis" => Reach::Named("deck_id", deck(json!({ "kind": "stats" }))),
        "compare_decks" => Reach::Named(
            "other_deck_id",
            json!({ "deck_id": other, "other_deck_id": sealed }),
        ),
        "get_needed_cards" => Reach::Named("deck_id", deck(json!({}))),
        "get_buy_list" => Reach::Named("deck_id", deck(json!({ "source": "decks" }))),
        "get_shared_cards" => Reach::Named("deck_ids", json!({ "deck_ids": [other, sealed] })),
        "update_deck" => Reach::Named("deck_id", deck(json!({ "name": "Renamed" }))),
        "copy_deck" => Reach::Named("deck_id", deck(json!({}))),
        "add_deck_cards" | "remove_deck_cards" => Reach::Named(
            "deck_id",
            deck(json!({ "items": [{ "card_id": WHITE_SENTINEL }], "preview": true })),
        ),
        "move_deck_cards" => Reach::Named(
            "deck_id",
            deck(json!({
                "items": [{ "card_id": WHITE_SENTINEL, "to_section": "Sideboard" }],
                "preview": true
            })),
        ),
        "change_deck_card_printings" => Reach::Named(
            "deck_id",
            deck(json!({
                "items": [{ "card_id": WHITE_SENTINEL, "new_card_id": WHITE_SENTINEL }],
                "preview": true
            })),
        ),
        "create_deck_section" => Reach::Named("deck_id", deck(json!({ "name": "Tokens" }))),
        "update_deck_section" => Reach::Named(
            "deck_id",
            deck(json!({ "section": "Tokens", "new_name": "Extras" })),
        ),
        "reorder_deck_sections" => Reach::Named("deck_id", deck(json!({ "sections": ["Main"] }))),
        "list_deck_snapshots" => Reach::Named("deck_id", deck(json!({}))),
        "snapshot_deck" => Reach::Named("deck_id", deck(json!({ "label": "mid-game" }))),
        "restore_deck_snapshot" => Reach::Named(
            "deck_id",
            deck(json!({ "snapshot_id": snapshot, "preview": true })),
        ),
        "move_deck_to_folder" => Reach::Named("deck_id", deck(json!({}))),
        "add_deck_to_collection" => Reach::Named("deck_id", deck(json!({ "preview": true }))),
        "set_sharing" => Reach::Named("deck_id", deck(json!({ "target": "deck", "public": true }))),
        "get_deck_records" => Reach::Named("deck_id", deck(json!({}))),
        "start_life_game" => Reach::Named(
            "deck_id",
            json!({ "players": [{ "name": "Me", "deck_id": sealed }, { "name": "You" }] }),
        ),
        "add_life_player" => Reach::Named("deck_id", deck(json!({ "game_id": 1 }))),
        "update_life_player" => {
            Reach::Named("deck_id", deck(json!({ "game_id": 1, "player_id": 1 })))
        }
        // A league player's default deck, by the key the seal reads.
        "add_league_player" => {
            Reach::Named("deck_id", deck(json!({ "league_id": 1, "name": "Seat" })))
        }
        "update_league_player" => {
            Reach::Named("deck_id", deck(json!({ "league_id": 1, "player_id": 1 })))
        }
        // A mirror match: the assistant can't load the deck in play against it either.
        "load_play_deck" => Reach::Named("deck_id", deck(json!({ "room_code": code }))),
        // The destructive ones, run last by the lifted walk.
        "delete_deck_section" => Reach::Named(
            "deck_id",
            deck(json!({ "section": "Sideboard", "preview": true })),
        ),
        "delete_deck_snapshot" => Reach::Named("deck_id", deck(json!({ "snapshot_id": snapshot }))),
        "delete_deck" => Reach::Named("deck_id", deck(json!({}))),
        // Folds across decks without naming one.
        "list_decks" | "find_decks_with_card" | "get_public_profile" => Reach::Fold,
        // Deck folders: names and counts of decks, never cards.
        "list_deck_folders" | "create_deck_folder" | "rename_deck_folder"
        | "delete_deck_folder" => Reach::Not("folders: names and deck counts"),
        "get_account" | "get_sharing" => Reach::Not("account settings; public decks by name only"),
        "list_life_games"
        | "get_life_game"
        | "change_life"
        | "undo_life_change"
        | "finish_life_game"
        | "update_life_game"
        | "delete_life_game"
        | "remove_life_player"
        | "reorder_life_players" => Reach::Not("life-counter games: a deck by id and name only"),
        "list_leagues"
        | "get_league"
        | "create_league"
        | "update_league"
        | "delete_league"
        | "remove_league_player"
        | "pair_league_round"
        | "add_league_match"
        | "delete_league_match"
        | "start_league_match" => {
            Reach::Not("leagues: a deck by id and name, and its league record, only")
        }
        "join_play_room" | "get_play_table" | "play_action" | "leave_play_room" => {
            Reach::Not("the table itself: view.rs shows the assistant only its own seat's view")
        }
        "list_price_alerts" | "create_price_alert" | "update_price_alert"
        | "delete_price_alert" => Reach::Not("price alerts"),
        "list_binders"
        | "get_binder"
        | "find_binders_with_card"
        | "fill_binder_gaps"
        | "add_binder_gaps_to_wish_list" => {
            Reach::Not("binders: a binder's own slots and gaps, never a deck")
        }
        "list_printers" | "print_card" | "print_slip" | "print_test_page" | "list_print_jobs"
        | "cancel_print_job" => Reach::Not(
            "printers: a printer, its jobs, one catalog card by id or typed text, never a deck",
        ),
        other => panic!(
            "tool `{other}` is not classified: decide in mcp_play_seal::reach whether it can \
             reveal a deck's cards (and how the deck seal covers it)"
        ),
    }
}

/// The run order for the lifted walk: everything, with the destructive deck tools last.
fn walk_order() -> Vec<String> {
    let last = ["delete_deck_section", "delete_deck_snapshot", "delete_deck"];
    let mut names: Vec<String> = crate::mcp::server::tool_list()
        .into_iter()
        .map(|tool| tool.name.to_string())
        .filter(|name| !last.contains(&name.as_str()))
        .collect();
    names.extend(last.iter().map(|name| name.to_string()));
    names
}

/// Every property name of `tool`'s input schema, at any depth.
fn schema_properties(tool: &str) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                if let Some(Value::Object(properties)) = map.get("properties") {
                    out.extend(properties.keys().cloned());
                }
                map.values().for_each(|inner| walk(inner, out));
            }
            Value::Array(items) => items.iter().for_each(|inner| walk(inner, out)),
            _ => {}
        }
    }
    let tool = crate::mcp::server::tool_list()
        .into_iter()
        .find(|t| t.name == tool)
        .expect("tool");
    let mut out = Vec::new();
    walk(&Value::Object((*tool.input_schema).clone()), &mut out);
    out
}

// ---------- The checks ----------

/// During the game: every tool that names the sealed deck is refused by the seal (not "not
/// found", and naming the table), and the folds hide it.
async fn assert_sealed(table: &Table, token: &str) {
    let Table { app, code, ids, .. } = table;
    let mut named = 0;
    for name in walk_order() {
        match reach(&name, *ids, code) {
            Reach::Named(key, arguments) => {
                assert!(
                    schema_properties(&name).iter().any(|p| p == key),
                    "{name} does not take `{key}`: the table must use its real deck argument"
                );
                let body = rpc(
                    app,
                    token,
                    "tools/call",
                    json!({ "name": name, "arguments": arguments }),
                )
                .await;
                assert!(is_seal_refusal(&body), "{name} was not sealed: {body:?}");
                let text = body["result"]["content"][0]["text"].as_str().unwrap();
                assert!(text.contains(code.as_str()), "{name}: {text}");
                assert!(!text.contains("not found"), "{name}: {text}");
                named += 1;
            }
            Reach::Fold | Reach::Not(_) => {}
        }
    }
    assert!(named >= 30, "{named}");
    assert_folds_sealed(table, token).await;
    assert_resources_sealed(table, token).await;
    assert_untouched_decks_readable(table, token).await;
}

/// After the seal lifts: every classified tool passes the guard again (a tool may still fail
/// for its own reasons — a lobby-only action after the game, an unknown life game — but never
/// as in play), the reads answer, and the folds show the deck whole.
async fn assert_lifted(table: &Table) {
    let Table {
        app,
        key,
        code,
        ids,
        ..
    } = table;
    assert_folds_lifted(table).await;
    let uri = format!("tcglense://deck/{}", ids.sealed);
    let read = rpc(app, key, "resources/read", json!({ "uri": uri })).await;
    assert!(read.get("error").is_none(), "{read:?}");
    for name in walk_order() {
        if let Reach::Named(_, arguments) = reach(&name, *ids, code) {
            let body = rpc(
                app,
                key,
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            )
            .await;
            assert!(!is_seal_refusal(&body), "{name} is still sealed: {body:?}");
            // The reads answer in full.
            if matches!(
                name.as_str(),
                "get_deck"
                    | "export_deck"
                    | "get_deck_analysis"
                    | "compare_decks"
                    | "list_deck_snapshots"
                    | "get_deck_records"
                    | "get_needed_cards"
                    | "get_buy_list"
                    | "get_shared_cards"
            ) {
                assert_eq!(body["result"]["isError"], json!(false), "{name}: {body:?}");
            }
        }
    }
}

/// The folds while sealed: `list_decks` / `get_public_profile` header-only, `find_decks_with_card`
/// without it, the cross-deck shortfalls refused — and everything around them still answering.
async fn assert_folds_sealed(table: &Table, token: &str) {
    let Table {
        app,
        code,
        handle,
        ids,
        ..
    } = table;
    let listed = structured(&call(app, token, "list_decks", json!({})).await);
    let row = deck_row(&listed["decks"], ids.sealed);
    assert_eq!(row["in_play"], true, "{row:?}");
    assert_eq!(row["room_code"], code.as_str());
    for hidden in [
        "card_count",
        "color_identity",
        "commanders",
        "value_usd",
        "description",
    ] {
        assert!(row.get(hidden).is_none(), "{hidden} leaked: {row:?}");
    }
    let spare = deck_row(&listed["decks"], ids.other);
    assert!(
        spare.get("in_play").is_none() && spare["card_count"].is_i64(),
        "{spare:?}"
    );

    let public = structured(&call(app, token, "list_decks", json!({ "handle": handle })).await);
    assert_eq!(deck_row(&public["decks"], ids.sealed)["in_play"], true);
    let profile = structured(
        &call(
            app,
            token,
            "get_public_profile",
            json!({ "handle": handle }),
        )
        .await,
    );
    let row = deck_row(&profile["decks"], ids.sealed);
    assert_eq!(row["in_play"], true);
    assert!(row.get("card_count").is_none(), "{row:?}");

    // Both the sealed deck and the spare hold Sentinels: only the spare is searched.
    let found = structured(
        &call(
            app,
            token,
            "find_decks_with_card",
            json!({ "card_id": WHITE_SENTINEL }),
        )
        .await,
    );
    let decks: Vec<i64> = found["decks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["deck"]["deck_id"].as_i64().unwrap())
        .collect();
    assert_eq!(decks, vec![ids.other], "{found:?}");
    assert_eq!(found["total"], 1);
    assert_eq!(found["not_searched"], json!([ids.sealed]));
    // A card the sealed deck holds and no other: the same not_searched, nothing more.
    let drake = structured(
        &call(
            app,
            token,
            "find_decks_with_card",
            json!({ "card_id": BLUE_DRAKE }),
        )
        .await,
    );
    assert_eq!(drake["not_searched"], json!([ids.sealed]), "{drake:?}");

    for (tool, arguments) in [
        ("get_needed_cards", json!({})),
        ("get_needed_cards", json!({ "deck_id": ids.other })),
        ("get_buy_list", json!({ "source": "decks" })),
        ("get_shared_cards", json!({})),
    ] {
        let refused = tool_error(&call(app, token, tool, arguments.clone()).await);
        assert!(refused.contains(IN_PLAY), "{tool} {arguments}: {refused}");
        assert!(refused.contains("across the user's decks"), "{refused}");
    }
    // What folds no sealed deck still answers.
    for (tool, arguments) in [
        ("get_needed_cards", json!({ "precon": PRECON })),
        ("get_buy_list", json!({ "source": "wishlist" })),
        (
            "get_shared_cards",
            json!({ "deck_ids": [ids.other, ids.own] }),
        ),
    ] {
        structured(&call(app, token, tool, arguments).await);
    }
}

async fn assert_folds_lifted(table: &Table) {
    let Table { app, key, ids, .. } = table;
    let listed = structured(&call(app, key, "list_decks", json!({})).await);
    let row = deck_row(&listed["decks"], ids.sealed);
    assert!(row.get("in_play").is_none(), "{row:?}");
    assert!(row["card_count"].as_i64().is_some_and(|n| n > 0), "{row:?}");
    let found = structured(
        &call(
            app,
            key,
            "find_decks_with_card",
            json!({ "card_id": WHITE_SENTINEL }),
        )
        .await,
    );
    assert_eq!(found["total"], 2, "{found:?}");
    assert!(found.get("not_searched").is_none(), "{found:?}");
    structured(&call(app, key, "get_needed_cards", json!({})).await);
    structured(&call(app, key, "get_buy_list", json!({ "source": "decks" })).await);
    structured(&call(app, key, "get_shared_cards", json!({})).await);
}

/// The deck resources: the sealed deck listed header-only and refused on read (not "resource
/// not found"); the others read.
async fn assert_resources_sealed(table: &Table, token: &str) {
    let Table { app, code, ids, .. } = table;
    let listed = rpc(app, token, "resources/list", json!({})).await;
    let resources = listed["result"]["resources"].as_array().expect("resources");
    let sealed_uri = format!("tcglense://deck/{}", ids.sealed);
    let entry = resources
        .iter()
        .find(|r| r["uri"] == sealed_uri.as_str())
        .expect("the sealed deck is listed");
    let description = entry["description"].as_str().unwrap();
    assert!(description.contains("in play against you"), "{description}");
    assert!(description.contains(code.as_str()), "{description}");
    assert!(!description.contains("cards"), "{description}");

    let read = rpc(app, token, "resources/read", json!({ "uri": sealed_uri })).await;
    let message = read["error"]["message"].as_str().expect("an error");
    assert!(message.contains(IN_PLAY), "{read:?}");
    assert_ne!(message, "resource not found");
    for readable in [ids.other, ids.own] {
        let uri = format!("tcglense://deck/{readable}");
        let read = rpc(app, token, "resources/read", json!({ "uri": uri })).await;
        assert!(read.get("error").is_none(), "{read:?}");
    }
}

/// The decks the seal never covers: another deck of the user's, and the assistant's own.
async fn assert_untouched_decks_readable(table: &Table, token: &str) {
    let Table { app, ids, .. } = table;
    for deck_id in [ids.other, ids.own] {
        let deck = structured(&call(app, token, "get_deck", json!({ "deck_id": deck_id })).await);
        assert_eq!(deck["deck"]["deck_id"], deck_id);
        structured(&call(app, token, "export_deck", json!({ "deck_id": deck_id })).await);
        structured(
            &call(
                app,
                token,
                "get_deck_analysis",
                json!({ "deck_id": deck_id, "kind": "stats" }),
            )
            .await,
        );
    }
    structured(
        &call(
            app,
            token,
            "compare_decks",
            json!({ "deck_id": ids.other, "other_deck_id": ids.own }),
        )
        .await,
    );
}

fn deck_row(decks: &Value, deck_id: i64) -> &Value {
    decks
        .as_array()
        .expect("decks")
        .iter()
        .find(|d| d["deck_id"] == deck_id)
        .unwrap_or_else(|| panic!("deck {deck_id} not listed: {decks:?}"))
}

async fn rest_deck_status(app: &TestApp, bearer: &str, deck_id: i64) -> StatusCode {
    send(
        app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), bearer),
    )
    .await
    .0
}

// ---------- Tests ----------

#[tokio::test]
async fn every_tool_is_classified_and_every_deck_tool_refuses_the_deck_in_play() {
    let table = sealed_game("seal-walk@example.com", "sealwalk").await;
    // The walk covers every tool (a new one panics in `reach` until classified).
    for tool in crate::mcp::server::tool_list() {
        if let Reach::Not(why) = reach(&tool.name, table.ids, &table.code) {
            assert!(!why.is_empty(), "{}: say why it reveals no deck", tool.name);
        }
    }
    assert_sealed(&table, &table.key).await;

    // REST is untouched: the session and the same API key read the deck in full.
    assert_eq!(
        rest_deck_status(&table.app, &table.session, table.ids.sealed).await,
        StatusCode::OK
    );
    assert_eq!(
        rest_deck_status(&table.app, &table.key, table.ids.sealed).await,
        StatusCode::OK
    );

    // Every credential at /api/mcp is sealed alike: an MCP-audience OAuth token too.
    let (_, oauth) = token_for(&table.app, &table.session, "read", MCP_RESOURCE).await;
    let refused = tool_error(
        &call(
            &table.app,
            &oauth,
            "get_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );
    assert!(refused.contains(IN_PLAY), "{refused}");
}

#[tokio::test]
async fn the_seal_holds_from_the_lobby() {
    let table = sealed_lobby("seal-lobby@example.com", "seallobby").await;
    // Sealed before the host starts: the assistant could otherwise read it just before.
    assert_sealed(&table, &table.key).await;
}

#[tokio::test]
async fn the_seal_lifts_when_the_game_finishes() {
    let table = sealed_game("seal-finish@example.com", "sealfinish").await;
    let refused = tool_error(
        &call(
            &table.app,
            &table.key,
            "get_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );
    assert!(refused.contains(IN_PLAY), "{refused}");
    // The assistant concedes a duel: the game is over in memory at once (the row follows at
    // the next sweep), and the seal reads the live table.
    let conceded = structured(
        &call(
            &table.app,
            &table.key,
            "play_action",
            json!({ "room_code": table.code, "action": { "type": "concede" } }),
        )
        .await,
    );
    assert_eq!(conceded["table"]["status"], "finished");
    assert_eq!(room_row(&table.app, &table.code).await.status, "playing");
    assert_lifted(&table).await;
}

#[tokio::test]
async fn the_seal_lifts_when_the_room_is_closed() {
    let table = sealed_game("seal-close@example.com", "sealclose").await;
    let refused = tool_error(
        &call(
            &table.app,
            &table.key,
            "export_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );
    assert!(refused.contains(IN_PLAY), "{refused}");
    let (status, _, _) = send(
        &table.app,
        Request::builder()
            .method("DELETE")
            .uri(format!("/api/tools/mtg/play/rooms/{}", table.code))
            .header(AUTHORIZATION, format!("Bearer {}", table.session))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_lifted(&table).await;
}

#[tokio::test]
async fn a_room_idle_past_the_limit_seals_nothing_until_it_moves_again() {
    let table = sealed_game("seal-idle@example.com", "sealidle").await;
    let row = room_row(&table.app, &table.code).await;
    backdate_past_the_idle_limit(&table.app, row.id).await;
    structured(
        &call(
            &table.app,
            &table.key,
            "get_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );
    // Activity at the table (here: a REST touch, as any write does) seals it again.
    crate::handlers::tools::play::registry::touch_room(&table.app.state.db, row.id)
        .await
        .unwrap();
    let refused = tool_error(
        &call(
            &table.app,
            &table.key,
            "get_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );
    assert!(refused.contains(IN_PLAY), "{refused}");
    // Idle again: the whole walk passes the seal.
    backdate_past_the_idle_limit(&table.app, row.id).await;
    assert_lifted(&table).await;
}

async fn backdate_past_the_idle_limit(app: &TestApp, room_id: i32) {
    let idle = Utc::now()
        - crate::handlers::tools::play::seal::SEAL_IDLE_LIMIT
        - chrono::Duration::minutes(1);
    play_room::ActiveModel {
        id: Set(room_id),
        updated_at: Set(idle),
        ..Default::default()
    }
    .update(&app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn another_players_public_deck_at_the_table_is_sealed_too() {
    let table = sealed_lobby("seal-host@example.com", "sealhost").await;
    // A second account with a public deck sits at a second, wider table of the host's, where
    // the host's assistant takes a seat too.
    let app = &table.app;
    let (guest_session, guest_key) =
        user_with_key(app, "seal-guest@example.com", "read_write").await;
    let guest_deck = new_deck(
        app,
        &guest_key,
        "Guest list",
        json!([{ "card_id": WHITE_SENTINEL }]),
    )
    .await;
    let guest_handle = publish(app, &guest_session, "sealguest", guest_deck).await;

    let (code, _, _) = open_table(app, &table.session, 4).await;
    let (status, _, join) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/tools/mtg/play/rooms/{code}/join"),
            &guest_session,
            json!({ "name": "Guest" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{join:?}");
    let seat = join["seat"]["id"].as_i64().unwrap();
    let token = join["seat_token"].as_str().unwrap().to_string();
    human_loads_deck(app, &guest_session, &code, seat, &token, guest_deck).await;
    structured(
        &call(
            app,
            &table.key,
            "join_play_room",
            json!({ "room_code": code }),
        )
        .await,
    );

    // The host's assistant can't read the guest's public deck by handle…
    for (tool, arguments) in [
        (
            "get_deck",
            json!({ "deck_id": guest_deck, "handle": guest_handle }),
        ),
        (
            "get_deck_analysis",
            json!({ "deck_id": guest_deck, "handle": guest_handle, "kind": "stats" }),
        ),
        (
            "copy_deck",
            json!({ "deck_id": guest_deck, "handle": guest_handle }),
        ),
    ] {
        let refused = tool_error(&call(app, &table.key, tool, arguments).await);
        assert!(refused.contains(IN_PLAY), "{tool}: {refused}");
    }
    let listed = structured(
        &call(
            app,
            &table.key,
            "list_decks",
            json!({ "handle": guest_handle }),
        )
        .await,
    );
    assert_eq!(deck_row(&listed["decks"], guest_deck)["in_play"], true);
    // …but the guest's own credential (no assistant of theirs is seated) reads it freely.
    structured(
        &call(
            app,
            &guest_key,
            "get_deck",
            json!({ "deck_id": guest_deck }),
        )
        .await,
    );
}

// ---------- Leaving, kicking, swapping decks, being out of the game ----------

/// A guest (no account) takes a chair over REST and loads a precon: its seat id.
async fn guest_sits_down(app: &TestApp, code: &str) -> i64 {
    let (status, _, join) = send(
        app,
        Request::builder()
            .method("POST")
            .uri(format!("/api/tools/mtg/play/rooms/{code}/join"))
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "name": "Guest" }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{join:?}");
    let seat = join["seat"]["id"].as_i64().unwrap();
    let token = join["seat_token"].as_str().unwrap();
    let (status, _, body) = send(
        app,
        with_seat(
            "POST",
            &format!("/api/tools/mtg/play/rooms/{code}/seats/{seat}/deck"),
            token,
            json!({ "source": "precon", "slug": PRECON }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    seat
}

async fn tombstones(app: &TestApp) -> u64 {
    PlayAssistantTombstone::find()
        .count(&app.state.db)
        .await
        .unwrap()
}

async fn leave(table: &Table) {
    structured(
        &call(
            &table.app,
            &table.key,
            "leave_play_room",
            json!({ "room_code": table.code }),
        )
        .await,
    );
}

#[tokio::test]
async fn leaving_the_lobby_keeps_the_seal_and_a_rejoin_replaces_it_until_a_game_starts_without_it()
{
    let table = sealed_lobby_of("seal-rejoin@example.com", "sealrejoin", 3).await;
    // Leave through the MCP tool: the seal stays — the whole walk is still refused.
    leave(&table).await;
    assert_eq!(tombstones(&table.app).await, 1);
    assert_sealed(&table, &table.key).await;

    // Rejoin: the live seat replaces the tombstone, still sealed.
    structured(
        &call(
            &table.app,
            &table.key,
            "join_play_room",
            json!({ "room_code": table.code }),
        )
        .await,
    );
    assert_eq!(tombstones(&table.app).await, 0);
    let refused = tool_error(
        &call(
            &table.app,
            &table.key,
            "get_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );
    assert!(refused.contains(IN_PLAY), "{refused}");

    // Leave again, and the host starts the game without the assistant: nothing is left to
    // protect (a started game can't be joined), so the tombstone no longer seals.
    leave(&table).await;
    guest_sits_down(&table.app, &table.code).await;
    start(&table.app, &table.code).await;
    assert_eq!(tombstones(&table.app).await, 1);
    assert_lifted(&table).await;
}

#[tokio::test]
async fn a_tombstone_lifts_when_the_room_is_closed() {
    let table = sealed_lobby("seal-tomb-close@example.com", "sealtombclose").await;
    leave(&table).await;
    let refused = tool_error(
        &call(
            &table.app,
            &table.key,
            "export_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );
    assert!(refused.contains(IN_PLAY), "{refused}");
    let (status, _, _) = send(
        &table.app,
        Request::builder()
            .method("DELETE")
            .uri(format!("/api/tools/mtg/play/rooms/{}", table.code))
            .header(AUTHORIZATION, format!("Bearer {}", table.session))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        tombstones(&table.app).await,
        0,
        "the tombstone goes with the room"
    );
    assert_lifted(&table).await;
}

#[tokio::test]
async fn the_host_removing_the_assistant_seat_over_rest_leaves_no_tombstone() {
    let table = sealed_lobby("seal-kick@example.com", "sealkick").await;
    let (status, _, _) = send(
        &table.app,
        Request::builder()
            .method("DELETE")
            .uri(format!(
                "/api/tools/mtg/play/rooms/{}/seats/{}",
                table.code, table.assistant_seat
            ))
            .header(AUTHORIZATION, format!("Bearer {}", table.session))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(tombstones(&table.app).await, 0);
    assert_lifted(&table).await;
}

#[tokio::test]
async fn swapping_the_users_deck_moves_the_seal_and_a_precon_ends_it() {
    let table = sealed_lobby("seal-swap@example.com", "sealswap").await;
    // The swap's folds read the newly sealed deck by handle too: make it public.
    let (status, _, body) = send(
        &table.app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{}/visibility", table.ids.other),
            &table.session,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    human_loads_deck(
        &table.app,
        &table.session,
        &table.code,
        table.seat,
        &table.token,
        table.ids.other,
    )
    .await;
    // The old deck reads again; the new one is sealed across the whole walk.
    structured(
        &call(
            &table.app,
            &table.key,
            "get_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );
    let swapped = Table {
        ids: Ids {
            sealed: table.ids.other,
            other: table.ids.sealed,
            ..table.ids
        },
        ..table
    };
    assert_sealed(&swapped, &swapped.key).await;

    // A precon at the user's seat names no deck of theirs: nothing is sealed.
    let (status, _, body) = send(
        &swapped.app,
        with_seat(
            "POST",
            &format!(
                "/api/tools/mtg/play/rooms/{}/seats/{}/deck",
                swapped.code, swapped.seat
            ),
            &swapped.token,
            json!({ "source": "precon", "slug": PRECON }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_lifted(&swapped).await;
}

#[tokio::test]
async fn an_assistant_out_of_a_bigger_game_is_no_longer_sealed() {
    let table = sealed_lobby_of("seal-out@example.com", "sealout", 3).await;
    guest_sits_down(&table.app, &table.code).await;
    start(&table.app, &table.code).await;
    let conceded = structured(
        &call(
            &table.app,
            &table.key,
            "play_action",
            json!({ "room_code": table.code, "action": { "type": "concede" } }),
        )
        .await,
    );
    // Three seats: the game goes on without the assistant.
    assert_eq!(conceded["table"]["status"], "playing");
    structured(
        &call(
            &table.app,
            &table.key,
            "get_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );

    // Not in memory, the row (still `playing`) is all the seal has: sealed again…
    let row = room_row(&table.app, &table.code).await;
    table.app.state.play.sweep(&table.app.state.db).await;
    table.app.state.play.forget(row.id);
    let refused = tool_error(
        &call(
            &table.app,
            &table.key,
            "get_deck",
            json!({ "deck_id": table.ids.sealed }),
        )
        .await,
    );
    assert!(refused.contains(IN_PLAY), "{refused}");
    // …until a read of the table brings it back into memory, where the seat is out.
    structured(
        &call(
            &table.app,
            &table.key,
            "get_play_table",
            json!({ "room_code": table.code }),
        )
        .await,
    );
    assert_lifted(&table).await;
}
