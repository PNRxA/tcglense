//! The draft table (`/api/tools/{game}/draft/...`) over the real router, and its seats' decks
//! at the play table (`LoadDeckRequest::Draft`, the MCP `load_play_deck`'s `draft_id`).
//!
//! What these pin:
//!
//! * **Session-only.** Anonymous = 401; an API key (even read-write) = 403
//!   `session_required` on every route.
//! * **Ownership.** Another account's draft is the unknown id's one 404 on every route, and
//!   at the play table.
//! * **Hidden information.** While drafting, no bot's picks or deck reach the wire (no card a
//!   bot took that the user hasn't also seen appears anywhere in the body); once complete,
//!   they do.
//! * **One pick per pick number.** A stale `pick_number` is a 409 and changes nothing; a bad
//!   index a 422; a complete draft a 409.
//! * The deal is the opener's (draftable products only, its bounds, the same seed the same
//!   packs), the per-game cap holds, and the full happy path ends in a saved deck in the
//!   sealed pool's layout — basics the catalog lacks reported, never a failure.
//! * At the play table a draft seat loads for its owner only, once complete; over MCP the
//!   assistant may load a bot's seat, never seat 0.
//!
//! Runs over the offline dummy catalog: `900002` is one play booster a copy, `900005` a
//! 36-pack draft box, `900001` a collector box (not draftable), `900004` opens nothing.

use std::collections::HashSet;

use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, Set};

use super::decks::create_key;
use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};
use super::mcp_play::{open_table, with_seat};
use crate::entities::prelude::{Card, DraftSession};
use crate::entities::{card, draft_session};

const PW: &str = "correct-horse-battery-staple";
const PLAY_PACK: &str = "900002";
const DRAFT_BOX: &str = "900005";
const COLLECTOR_BOX: &str = "900001";
const COMMANDER_DECK: &str = "900004";

const BASE: &str = "/api/tools/mtg/draft";

async fn start(app: &TestApp, token: &str, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", &format!("{BASE}/start"), token, body),
    )
    .await;
    (status, body)
}

async fn pick(
    app: &TestApp,
    token: &str,
    id: i64,
    pick_number: i64,
    index: i64,
) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("{BASE}/sessions/{id}/pick"),
            token,
            json!({ "pick_number": pick_number, "index": index }),
        ),
    )
    .await;
    (status, body)
}

/// Draft to the end, always taking the first card; returns the final view.
async fn draft_to_the_end(app: &TestApp, token: &str, mut view: Value) -> Value {
    let id = view["id"].as_i64().unwrap();
    while view["status"] == "drafting" {
        let number = view["pick_number"].as_i64().unwrap();
        let (status, next) = pick(app, token, id, number, 0).await;
        assert_eq!(status, StatusCode::OK, "{next:?}");
        assert_eq!(next["pick_number"].as_i64().unwrap(), number + 1);
        view = next;
    }
    view
}

async fn new_draft(app: &TestApp, token: &str, players: u32, packs: u32, seed: u32) -> Value {
    let (status, body) = start(
        app,
        token,
        json!({ "product_id": PLAY_PACK, "players": players, "packs_per_player": packs, "seed": seed }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    body
}

async fn stored(app: &TestApp, id: i64) -> draft_session::Model {
    DraftSession::find_by_id(i32::try_from(id).unwrap())
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("draft row")
}

#[tokio::test]
async fn every_draft_route_is_session_only() {
    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-session@example.com", PW).await;
    let view = new_draft(&app, &session, 2, 1, 1).await;
    let id = view["id"].as_i64().unwrap();
    let key = create_key(&app, &session, "read_write").await;

    let routes: Vec<(&str, String, Value)> = vec![
        ("GET", format!("{BASE}/products"), Value::Null),
        (
            "POST",
            format!("{BASE}/start"),
            json!({ "product_id": PLAY_PACK }),
        ),
        ("GET", format!("{BASE}/sessions"), Value::Null),
        ("GET", format!("{BASE}/sessions/{id}"), Value::Null),
        (
            "POST",
            format!("{BASE}/sessions/{id}/pick"),
            json!({ "pick_number": 1, "index": 0 }),
        ),
        ("POST", format!("{BASE}/sessions/{id}/deck"), json!({})),
        ("DELETE", format!("{BASE}/sessions/{id}"), Value::Null),
    ];
    for (method, uri, body) in &routes {
        let anonymous = Request::builder()
            .method(*method)
            .uri(uri)
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let (status, headers, _) = send(&app, anonymous).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        assert_eq!(cache_control(&headers), Some("no-store"), "{method} {uri}");

        let (status, _, refused) =
            send(&app, json_with_bearer(method, uri, &key, body.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}: {refused:?}");
        assert_eq!(refused["code"], "session_required", "{method} {uri}");
    }
    // Nothing the key tried happened.
    let row = stored(&app, id).await;
    assert_eq!(row.pick_number, 1);
}

#[tokio::test]
async fn another_accounts_draft_is_not_found_on_every_route() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "draft-alice@example.com", PW).await;
    let (bob, _) = register(&app, "draft-bob@example.com", PW).await;
    let view = new_draft(&app, &alice, 2, 1, 5).await;
    let id = view["id"].as_i64().unwrap();

    for (method, uri, body) in [
        ("GET", format!("{BASE}/sessions/{id}"), Value::Null),
        (
            "POST",
            format!("{BASE}/sessions/{id}/pick"),
            json!({ "pick_number": 1, "index": 0 }),
        ),
        ("POST", format!("{BASE}/sessions/{id}/deck"), json!({})),
        ("DELETE", format!("{BASE}/sessions/{id}"), Value::Null),
        ("GET", format!("{BASE}/sessions/999999"), Value::Null),
    ] {
        let (status, _, body) = send(&app, json_with_bearer(method, &uri, &bob, body)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}: {body:?}");
        assert_eq!(body["error"], "draft not found", "{method} {uri}");
    }
    let (_, _, list) = send(&app, get_with_bearer(&format!("{BASE}/sessions"), &bob)).await;
    assert_eq!(list["data"], json!([]));
    // Alice's draft is untouched.
    assert_eq!(stored(&app, id).await.pick_number, 1);
}

#[tokio::test]
async fn only_draft_style_products_are_listed_and_opened() {
    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-products@example.com", PW).await;
    let (status, _, page) =
        send(&app, get_with_bearer(&format!("{BASE}/products"), &session)).await;
    assert_eq!(status, StatusCode::OK, "{page:?}");
    let ids: HashSet<&str> = page["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(PLAY_PACK) && ids.contains(DRAFT_BOX),
        "{ids:?}"
    );
    assert!(
        !ids.contains(COLLECTOR_BOX) && !ids.contains(COMMANDER_DECK),
        "{ids:?}"
    );
    assert_eq!(page["total"].as_u64().unwrap() as usize, ids.len());
    // Newest release first: the Universe set's draft box (2024-06) before the base set's.
    assert_eq!(page["data"][0]["id"], DRAFT_BOX);
    // A name filter narrows it.
    let (_, _, filtered) = send(
        &app,
        get_with_bearer(&format!("{BASE}/products?q=play%20pack"), &session),
    )
    .await;
    assert_eq!(
        filtered["data"].as_array().unwrap().len(),
        1,
        "{filtered:?}"
    );

    for (body, expected) in [
        (
            json!({ "product_id": COLLECTOR_BOX }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "product_id": COMMANDER_DECK }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (json!({ "product_id": "nope" }), StatusCode::NOT_FOUND),
        (
            json!({ "product_id": PLAY_PACK, "players": 1 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "product_id": PLAY_PACK, "players": 9 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "product_id": PLAY_PACK, "packs_per_player": 0 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "product_id": PLAY_PACK, "packs_per_player": 7 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        // 8 × 6 = 48 packs: two 36-pack boxes, past the opener's 36-pack bound.
        (
            json!({ "product_id": DRAFT_BOX, "players": 8, "packs_per_player": 6 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (status, refused) = start(&app, &session, body.clone()).await;
        assert_eq!(status, expected, "{body}: {refused:?}");
    }
    assert!(
        DraftSession::find()
            .all(&app.state.db)
            .await
            .unwrap()
            .is_empty(),
        "a refused start writes nothing"
    );

    // A whole draft box seats a full table: 8 × 3 = 24 of its 36 packs.
    let (status, view) = start(
        &app,
        &session,
        json!({ "product_id": DRAFT_BOX, "seed": 9 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{view:?}");
    assert_eq!(view["players"], 8);
    assert_eq!(view["packs_per_player"], 3);
    assert_eq!(view["bots"].as_array().unwrap().len(), 7);
}

#[tokio::test]
async fn the_same_seed_deals_the_same_packs() {
    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-seed@example.com", PW).await;
    let first = new_draft(&app, &session, 4, 2, 77).await;
    let again = new_draft(&app, &session, 4, 2, 77).await;
    let other = new_draft(&app, &session, 4, 2, 78).await;
    assert_eq!(first["pack"], again["pack"]);
    assert_eq!(first["seed"], 77);
    assert_ne!(
        stored(&app, first["id"].as_i64().unwrap()).await.state,
        stored(&app, other["id"].as_i64().unwrap()).await.state
    );
    // The stored table is the same deal too.
    assert_eq!(
        stored(&app, first["id"].as_i64().unwrap()).await.state,
        stored(&app, again["id"].as_i64().unwrap()).await.state
    );
}

#[tokio::test]
async fn bots_picks_stay_hidden_until_the_draft_is_complete() {
    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-hidden@example.com", PW).await;
    let mut view = new_draft(&app, &session, 3, 2, 31).await;
    let id = view["id"].as_i64().unwrap();
    let mut checked = 0;

    for _ in 0..5 {
        let number = view["pick_number"].as_i64().unwrap();
        let (status, next) = pick(&app, &session, id, number, 0).await;
        assert_eq!(status, StatusCode::OK, "{next:?}");
        view = next;

        // What the bots took that the user has never held, by external id.
        let row = stored(&app, id).await;
        let table: crate::draft::TableState = serde_json::from_str(&row.state).unwrap();
        let user_seen: HashSet<i32> = table.seats[0]
            .pack
            .iter()
            .chain(table.seats[0].picks.iter())
            .map(|c| c.id)
            .collect();
        let bot_only: Vec<i32> = table.seats[1..]
            .iter()
            .flat_map(|s| s.picks.iter().chain(s.pack.iter()))
            .map(|c| c.id)
            .filter(|id| !user_seen.contains(id))
            .collect();
        let externals: Vec<String> = Card::find()
            .filter(card::Column::Id.is_in(bot_only))
            .all(&app.state.db)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.external_id)
            .collect();
        checked += externals.len();
        let (_, _, read) = send(
            &app,
            get_with_bearer(&format!("{BASE}/sessions/{id}"), &session),
        )
        .await;
        for body in [&view, &read] {
            let text = body.to_string();
            for external in &externals {
                assert!(
                    !text.contains(&format!("\"{external}\"")),
                    "{external} leaked"
                );
            }
            for bot in body["bots"].as_array().unwrap() {
                assert!(bot["picks"].is_null() && bot["deck"].is_null(), "{bot:?}");
                assert!(bot["pick_count"].as_u64().unwrap() >= 1);
            }
            assert!(body["deck"].is_null());
        }
    }

    assert!(
        checked > 0,
        "the check saw no bot-only card, so it proved nothing"
    );

    let done = draft_to_the_end(&app, &session, view).await;
    assert_eq!(done["status"], "complete");
    for bot in done["bots"].as_array().unwrap() {
        let picks = bot["picks"].as_array().expect("picks once complete");
        assert_eq!(picks.len() as u64, bot["pick_count"].as_u64().unwrap());
        assert!(bot["deck"]["spells"].as_u64().unwrap() >= 1, "{bot:?}");
    }
    assert!(done["deck"].is_object());
}

#[tokio::test]
async fn picks_are_optimistic_and_a_finished_draft_refuses_more() {
    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-race@example.com", PW).await;
    let view = new_draft(&app, &session, 2, 1, 3).await;
    let id = view["id"].as_i64().unwrap();
    let pack_size = view["pack"].as_array().unwrap().len() as i64;

    // A bad index is a 422 and changes nothing.
    let (status, _) = pick(&app, &session, id, 1, pack_size).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(stored(&app, id).await.pick_number, 1);

    let (status, after) = pick(&app, &session, id, 1, 0).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(after["picks"].as_array().unwrap().len(), 1);
    // The same pick again — a double click, a second tab — is stale: 409, nothing taken.
    let before = stored(&app, id).await;
    let (status, refused) = pick(&app, &session, id, 1, 0).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused:?}");
    assert_eq!(stored(&app, id).await, before);
    // A pick from the future is stale too.
    let (status, _) = pick(&app, &session, id, 9, 0).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let done = draft_to_the_end(&app, &session, after).await;
    let number = done["pick_number"].as_i64().unwrap();
    let (status, _) = pick(&app, &session, id, number, 0).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(done["pack"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_finished_draft_saves_as_a_pool_deck_and_the_cap_holds() {
    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-save@example.com", PW).await;
    let view = new_draft(&app, &session, 3, 2, 12).await;
    let id = view["id"].as_i64().unwrap();
    let save = |body: Value| {
        json_with_bearer(
            "POST",
            &format!("{BASE}/sessions/{id}/deck"),
            &session,
            body,
        )
    };

    // Not finished yet.
    let (status, _, _) = send(&app, save(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let done = draft_to_the_end(&app, &session, view).await;
    let picked = done["picks"].as_array().unwrap().len() as i64;
    let section_total = |deck: &Value, name: &str| -> i64 {
        let section = deck["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .clone();
        assert_eq!(section["is_maybeboard"], name == "Pool", "{section:?}");
        deck["cards"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["section_id"] == section["id"])
            .map(|c| c["quantity"].as_i64().unwrap() + c["foil_quantity"].as_i64().unwrap())
            .sum()
    };

    // Plain save: everything in Pool, Mainboard empty.
    let (status, _, saved) = send(&app, save(json!({ "name": "My draft" }))).await;
    assert_eq!(status, StatusCode::OK, "{saved:?}");
    assert_eq!(saved["deck"]["name"], "My draft");
    assert_eq!(section_total(&saved["deck"], "Pool"), picked);
    assert_eq!(section_total(&saved["deck"], "Mainboard"), 0);
    assert!(
        saved["note"]
            .as_str()
            .unwrap()
            .contains("not cards you own")
    );

    // Auto-built: the spells in Mainboard, the rest in Pool; the dummy catalog has no basics,
    // so they are reported rather than failing the save.
    let (status, _, built) = send(&app, save(json!({ "auto_build": true }))).await;
    assert_eq!(status, StatusCode::OK, "{built:?}");
    let spells = done["deck"]["spells"].as_i64().unwrap();
    assert_eq!(section_total(&built["deck"], "Mainboard"), spells);
    assert_eq!(section_total(&built["deck"], "Pool"), picked - spells);
    let caveats = built["caveats"].as_array().unwrap();
    assert!(!caveats.is_empty(), "{built:?}");
    assert!(caveats[0].as_str().unwrap().contains("The catalog has no"));
    // The draft remembers its latest deck.
    let (_, _, reread) = send(
        &app,
        get_with_bearer(&format!("{BASE}/sessions/{id}"), &session),
    )
    .await;
    assert_eq!(reread["deck_id"], built["deck"]["id"]);

    // Delete is the owner's, and leaves the deck.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("{BASE}/sessions/{id}"),
            &session,
            Value::Null,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{}", built["deck"]["id"]), &session),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The per-game cap: twenty kept drafts, the twenty-first refused.
    let user_id = crate::entities::prelude::User::find()
        .filter(crate::entities::user::Column::Email.eq("draft-save@example.com"))
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap()
        .id;
    let template = stored(
        &app,
        new_draft(&app, &session, 2, 1, 1).await["id"]
            .as_i64()
            .unwrap(),
    )
    .await;
    for _ in 0..19 {
        draft_session::ActiveModel {
            user_id: Set(user_id),
            game: Set("mtg".to_string()),
            product_id: Set(template.product_id.clone()),
            product_name: Set(template.product_name.clone()),
            seed: Set(1),
            players: Set(2),
            packs_per_player: Set(1),
            status: Set("drafting".to_string()),
            round: Set(1),
            pick_number: Set(1),
            state: Set(template.state.clone()),
            deck_id: Set(None),
            created_at: Set(Utc::now()),
            updated_at: Set(Utc::now()),
            ..Default::default()
        }
        .insert(&app.state.db)
        .await
        .unwrap();
    }
    let (status, refused) = start(&app, &session, json!({ "product_id": PLAY_PACK })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused:?}");
    let (_, _, list) = send(&app, get_with_bearer(&format!("{BASE}/sessions"), &session)).await;
    assert_eq!(list["data"].as_array().unwrap().len(), 20);
}

#[tokio::test]
async fn a_draft_seat_loads_at_the_play_table_for_its_owner_once_complete() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "draft-play-alice@example.com", PW).await;
    let (bob, _) = register(&app, "draft-play-bob@example.com", PW).await;
    let unfinished = new_draft(&app, &alice, 2, 1, 4).await;
    let done = draft_to_the_end(&app, &alice, new_draft(&app, &alice, 3, 1, 8).await).await;
    let draft_id = done["id"].as_i64().unwrap();

    let (code, token, seat_id) = open_table(&app, &alice, 2).await;
    let load = |body: Value| {
        with_seat(
            "POST",
            &format!("/api/tools/mtg/play/rooms/{code}/seats/{seat_id}/deck"),
            &token,
            body,
        )
    };
    let with_session = |mut req: Request<Body>, session: &str| {
        req.headers_mut().insert(
            "authorization",
            format!("Bearer {session}").parse().unwrap(),
        );
        req
    };

    // Unfinished: 409. Out of range: 422. No session on the request: refused.
    let (status, _, body) = send(
        &app,
        with_session(
            load(json!({ "source": "draft", "session_id": unfinished["id"], "seat": 1 })),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let (status, _, _) = send(
        &app,
        with_session(
            load(json!({ "source": "draft", "session_id": draft_id, "seat": 3 })),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _, _) = send(
        &app,
        load(json!({ "source": "draft", "session_id": draft_id, "seat": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Someone else's session on the seat's request: the draft's one not-found.
    let (status, _, body) = send(
        &app,
        with_session(
            load(json!({ "source": "draft", "session_id": draft_id, "seat": 1 })),
            &bob,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");

    // The owner: a bot's auto-built deck, its leftovers in the sideboard.
    let (status, _, seat) = send(
        &app,
        with_session(
            load(json!({ "source": "draft", "session_id": draft_id, "seat": 2 })),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{seat:?}");
    assert_eq!(seat["deck_source"], "draft");
    let bot = &done["bots"][1];
    let stored_seat =
        crate::entities::prelude::PlaySeat::find_by_id(i32::try_from(seat_id).unwrap())
            .one(&app.state.db)
            .await
            .unwrap()
            .unwrap();
    let cards: Vec<crate::play::types::CardDef> =
        serde_json::from_str(stored_seat.deck_json.as_deref().unwrap()).unwrap();
    let main = cards.iter().filter(|c| !c.is_sideboard).count() as u64;
    let side = cards.iter().filter(|c| c.is_sideboard).count() as u64;
    // No basics in the dummy catalog: the main deck is the build's spells.
    assert_eq!(main, bot["deck"]["spells"].as_u64().unwrap());
    assert_eq!(side, bot["deck"]["sideboard"].as_u64().unwrap());
}

#[tokio::test]
async fn the_assistant_loads_a_bots_draft_deck_never_the_users() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "draft-mcp@example.com", "read_write").await;
    let done = draft_to_the_end(&app, &session, new_draft(&app, &session, 3, 1, 21).await).await;
    let draft_id = done["id"].as_i64().unwrap();
    let unfinished = new_draft(&app, &session, 2, 1, 2).await;

    let (code, _, _) = open_table(&app, &session, 2).await;
    let joined =
        structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);
    assert_eq!(joined["joined"], true, "{joined:?}");

    // Seat 0 is the user's own picks: refused before anything is read.
    let refused = tool_error(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "draft_id": draft_id, "draft_seat": 0 }),
        )
        .await,
    );
    assert!(refused.contains("user's own draft"), "{refused}");
    for args in [
        json!({ "room_code": code, "draft_id": draft_id }),
        json!({ "room_code": code, "draft_id": draft_id, "draft_seat": 1, "precon": "x" }),
        json!({ "room_code": code, "draft_id": unfinished["id"], "draft_seat": 1 }),
        json!({ "room_code": code, "draft_id": 999_999, "draft_seat": 1 }),
    ] {
        tool_error(&call(&app, &key, "load_play_deck", args).await);
    }

    let loaded = structured(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "draft_id": draft_id, "draft_seat": 2 }),
        )
        .await,
    );
    assert_eq!(loaded["seat"]["ready"], true, "{loaded:?}");
    let seat = crate::entities::prelude::PlaySeat::find()
        .filter(crate::entities::play_seat::Column::DeckSource.eq("draft"))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("the assistant's seat holds the draft deck");
    assert!(seat.assistant_user_id.is_some());
    assert_eq!(
        seat.deck_ref.as_deref(),
        Some(format!("{draft_id}:2").as_str())
    );
}

#[tokio::test]
async fn the_compare_and_swap_refuses_a_lost_race() {
    use crate::draft::{FactsMap, Table, TableState};
    use crate::handlers::tools::draft::pick::commit_pick;

    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-cas@example.com", PW).await;
    let view = new_draft(&app, &session, 2, 1, 5).await;
    let id = view["id"].as_i64().unwrap();

    // What a racing pick computed from the row it read…
    let read = stored(&app, id).await;
    let state: TableState = serde_json::from_str(&read.state).unwrap();
    let mut table = Table {
        seed: u32::try_from(read.seed).unwrap(),
        rounds: 1,
        round: u32::try_from(read.round).unwrap(),
        complete: false,
        state,
    };
    table.pick(0, &FactsMap::new()).expect("pick");

    // …after another pick won: the row's pick_number moved on, so the swap writes nothing.
    let mut won = read.clone().into_active_model();
    won.pick_number = Set(read.pick_number + 1);
    let won = won.update(&app.state.db).await.unwrap();
    assert!(!commit_pick(&app.state.db, &read, &table).await.unwrap());
    assert_eq!(stored(&app, id).await, won);

    // A finished draft (the status filter) refuses it too, even at the read pick number.
    let mut finished = won.clone().into_active_model();
    finished.pick_number = Set(read.pick_number);
    finished.status = Set("complete".to_string());
    let finished = finished.update(&app.state.db).await.unwrap();
    assert!(!commit_pick(&app.state.db, &read, &table).await.unwrap());
    assert_eq!(stored(&app, id).await, finished);

    // The row as it was read: the swap applies.
    let mut back = finished.into_active_model();
    back.status = Set("drafting".to_string());
    back.update(&app.state.db).await.unwrap();
    assert!(commit_pick(&app.state.db, &read, &table).await.unwrap());
    assert_eq!(stored(&app, id).await.pick_number, read.pick_number + 1);
}

#[tokio::test]
async fn racing_picks_take_exactly_one_card() {
    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-race-many@example.com", PW).await;
    let view = new_draft(&app, &session, 2, 1, 6).await;
    let id = view["id"].as_i64().unwrap();

    let answers =
        futures_util::future::join_all((0..6).map(|_| pick(&app, &session, id, 1, 0))).await;
    let won = answers
        .iter()
        .filter(|(status, _)| *status == StatusCode::OK)
        .count();
    assert_eq!(won, 1, "{answers:?}");
    assert!(
        answers
            .iter()
            .all(|(status, _)| matches!(*status, StatusCode::OK | StatusCode::CONFLICT)),
        "{answers:?}"
    );
    let row = stored(&app, id).await;
    assert_eq!(row.pick_number, 2);
    let state: crate::draft::TableState = serde_json::from_str(&row.state).unwrap();
    assert_eq!(state.seats[0].picks.len(), 1);
}

#[tokio::test]
async fn concurrent_starts_never_pass_the_cap() {
    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-cap-race@example.com", PW).await;
    let template = stored(
        &app,
        new_draft(&app, &session, 2, 1, 1).await["id"]
            .as_i64()
            .unwrap(),
    )
    .await;
    // Nineteen held (the template is one): one slot left.
    for _ in 0..18 {
        let mut copy = template.clone().into_active_model();
        copy.id = sea_orm::ActiveValue::NotSet;
        copy.insert(&app.state.db).await.unwrap();
    }
    let body = json!({ "product_id": PLAY_PACK, "players": 2, "packs_per_player": 1 });
    let answers =
        futures_util::future::join_all((0..5).map(|_| start(&app, &session, body.clone()))).await;
    let created = answers
        .iter()
        .filter(|(status, _)| *status == StatusCode::CREATED)
        .count();
    assert_eq!(created, 1, "{answers:?}");
    assert!(
        answers.iter().all(|(status, _)| matches!(
            *status,
            StatusCode::CREATED | StatusCode::UNPROCESSABLE_ENTITY
        )),
        "{answers:?}"
    );
    let held = DraftSession::find()
        .filter(draft_session::Column::UserId.eq(template.user_id))
        .all(&app.state.db)
        .await
        .unwrap()
        .len();
    assert_eq!(held, 20);
}

#[tokio::test]
async fn a_deleted_deck_reads_as_never_saved_and_the_list_shows_the_pick_in_round() {
    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-stale-deck@example.com", PW).await;

    // Mid-way into round two: the list's pick-in-round matches the session's header.
    let mut view = new_draft(&app, &session, 3, 2, 14).await;
    let id = view["id"].as_i64().unwrap();
    while view["round"] == 1 || view["pick_in_round"] == 1 {
        let number = view["pick_number"].as_i64().unwrap();
        view = pick(&app, &session, id, number, 0).await.1;
    }
    let (_, _, list) = send(&app, get_with_bearer(&format!("{BASE}/sessions"), &session)).await;
    let row = &list["data"][0];
    assert_eq!(row["round"], 2);
    assert_eq!(row["pick_in_round"], view["pick_in_round"]);
    assert!(row["pick_number"].as_u64().unwrap() > row["pick_in_round"].as_u64().unwrap());

    let done = draft_to_the_end(&app, &session, view).await;
    assert!(done["deck_id"].is_null());
    let (status, _, saved) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("{BASE}/sessions/{id}/deck"),
            &session,
            json!({ "auto_build": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved:?}");
    let deck_id = saved["deck"]["id"].clone();
    assert_eq!(
        deck_id_as_read(&app, &session, id).await,
        (deck_id.clone(), deck_id.clone())
    );

    // Delete the deck: the draft stays, and no longer names it.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/{deck_id}"),
            &session,
            Value::Null,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        deck_id_as_read(&app, &session, id).await,
        (Value::Null, Value::Null)
    );
    // The row still holds the id (FK-less); only the wire checks it.
    assert!(stored(&app, id).await.deck_id.is_some());
}

/// A draft's `deck_id` as its view and its list row say it.
async fn deck_id_as_read(app: &TestApp, session: &str, id: i64) -> (Value, Value) {
    let (_, _, view) = send(
        app,
        get_with_bearer(&format!("{BASE}/sessions/{id}"), session),
    )
    .await;
    let (_, _, list) = send(app, get_with_bearer(&format!("{BASE}/sessions"), session)).await;
    (view["deck_id"].clone(), list["data"][0]["deck_id"].clone())
}

#[tokio::test]
async fn a_product_whose_one_copy_is_past_the_opener_bound_is_not_draftable() {
    use crate::entities::prelude::{Product, SealedPack};
    use crate::entities::{product, sealed_pack};

    let app = test_app_with_catalog().await;
    let (session, _) = register(&app, "draft-case@example.com", PW).await;
    // Make the 36-pack draft box a case: one copy past the bound.
    let box_id = Product::find()
        .filter(product::Column::ExternalId.eq(DRAFT_BOX))
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap()
        .id;
    let pack = SealedPack::find()
        .filter(sealed_pack::Column::ProductId.eq(box_id))
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let mut case = pack.into_active_model();
    case.quantity = Set(37);
    case.update(&app.state.db).await.unwrap();

    let (_, _, page) = send(&app, get_with_bearer(&format!("{BASE}/products"), &session)).await;
    let ids: Vec<&str> = page["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert!(
        !ids.contains(&DRAFT_BOX) && ids.contains(&PLAY_PACK),
        "{ids:?}"
    );
    // Even the smallest table is refused, saying why — not "seat fewer players".
    let (status, refused) = start(
        &app,
        &session,
        json!({ "product_id": DRAFT_BOX, "players": 2, "packs_per_player": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let message = refused.to_string();
    assert!(
        message.contains("one copy of this product opens 37 packs"),
        "{message}"
    );
}

#[tokio::test]
async fn a_draft_seat_needs_its_draft_id_over_mcp() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "draft-mcp-seat@example.com", "read_write").await;
    let (status, _, deck) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &session,
            json!({ "name": "Mine" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    let (code, _, _) = open_table(&app, &session, 2).await;
    structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);

    for args in [
        json!({ "room_code": code, "deck_id": deck["id"], "draft_seat": 2 }),
        json!({ "room_code": code, "precon": "some-precon", "draft_seat": 3 }),
        json!({ "room_code": code, "draft_seat": 1 }),
    ] {
        let refused = tool_error(&call(&app, &key, "load_play_deck", args.clone()).await);
        assert!(
            refused.contains("draft_seat goes with draft_id"),
            "{args}: {refused}"
        );
    }
    // Nothing was loaded at the assistant's seat.
    let seat = crate::entities::prelude::PlaySeat::find()
        .filter(crate::entities::play_seat::Column::AssistantUserId.is_not_null())
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("the assistant's seat");
    assert!(
        seat.deck_source.is_none() && seat.deck_json.is_none(),
        "{seat:?}"
    );
}

#[tokio::test]
async fn the_users_draft_seat_seals_its_saved_deck_from_their_assistant() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "draft-seal@example.com", "read_write").await;
    let done = draft_to_the_end(&app, &session, new_draft(&app, &session, 3, 1, 23).await).await;
    let draft_id = done["id"].as_i64().unwrap();
    let (status, _, saved) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("{BASE}/sessions/{draft_id}/deck"),
            &session,
            json!({ "auto_build": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved:?}");
    let saved_id = saved["deck"]["id"].as_i64().unwrap();
    // Before any table, the saved deck reads like any deck.
    structured(&call(&app, &key, "get_deck", json!({ "deck_id": saved_id })).await);

    let (code, token, seat_id) = open_table(&app, &session, 2).await;
    let load_host = |body: Value| {
        let mut req = with_seat(
            "POST",
            &format!("/api/tools/mtg/play/rooms/{code}/seats/{seat_id}/deck"),
            &token,
            body,
        );
        req.headers_mut().insert(
            "authorization",
            format!("Bearer {session}").parse().unwrap(),
        );
        req
    };
    // The user sits down with their own drafted picks (seat 0 — the play page's fallback).
    let (status, _, seat) = send(
        &app,
        load_host(json!({ "source": "draft", "session_id": draft_id, "seat": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{seat:?}");
    structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);

    // The saved deck holds those picks, so it is sealed exactly as a loaded deck is.
    for (tool, args) in [
        ("get_deck", json!({ "deck_id": saved_id })),
        ("get_deck_analysis", json!({ "deck_id": saved_id })),
    ] {
        let refused = tool_error(&call(&app, &key, tool, args).await);
        assert!(
            refused.contains(crate::mcp::seal::IN_PLAY),
            "{tool}: {refused}"
        );
    }
    let listed = structured(&call(&app, &key, "list_decks", json!({})).await);
    let row = listed["decks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["deck_id"] == saved_id)
        .expect("listed")
        .clone();
    assert_eq!(row["in_play"], true, "{row:?}");
    assert!(row.get("card_count").is_none(), "{row:?}");
    // And no MCP path reads the user's picks from the draft itself.
    let refused = tool_error(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "draft_id": draft_id, "draft_seat": 0 }),
        )
        .await,
    );
    assert!(refused.contains("user's own draft"), "{refused}");
    // A bot's seat is not the user's cards: it stays loadable.
    let loaded = structured(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "draft_id": draft_id, "draft_seat": 1 }),
        )
        .await,
    );
    assert_eq!(loaded["seat"]["ready"], true, "{loaded:?}");
    // Still sealed with the assistant seated on a bot's deck from the same draft.
    tool_error(&call(&app, &key, "get_deck", json!({ "deck_id": saved_id })).await);

    // The user swaps to a bot's seat: none of their picks is in play, so the seal lifts.
    let (status, _, _) = send(
        &app,
        load_host(json!({ "source": "draft", "session_id": draft_id, "seat": 2 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    structured(&call(&app, &key, "get_deck", json!({ "deck_id": saved_id })).await);

    // Back to seat 0, but the saved deck since deleted: nothing left to seal, nothing refused.
    let (status, _, _) = send(
        &app,
        load_host(json!({ "source": "draft", "session_id": draft_id, "seat": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    tool_error(&call(&app, &key, "get_deck", json!({ "deck_id": saved_id })).await);
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/{saved_id}"),
            &session,
            Value::Null,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let gone = tool_error(&call(&app, &key, "get_deck", json!({ "deck_id": saved_id })).await);
    assert!(!gone.contains(crate::mcp::seal::IN_PLAY), "{gone}");
}
