//! HTTP-level tests for the MCP play-table tools (`join_play_room`, `load_play_deck`,
//! `get_play_table`, `play_action`, `leave_play_room`) — playing a game **against your AI
//! assistant**, driving the real router through `/api/mcp` with the human half over REST.
//!
//! What they pin down, in order of how badly a regression would hurt:
//!
//! - **Hidden information.** The assistant's credential is the *user's own account*, yet every
//!   read answers the assistant seat's view only: the user's hand and every library stay
//!   hidden (checked against the table in the clear), a peek answers only the asking call, and
//!   the user's own view is unaffected. The `detail: "summary"` answers of both tools are held
//!   to the same check, a summary `draw` names the drawn card to the assistant, and a card put
//!   where the assistant can't see it is only a removed id.
//! - **The human's seat is never disturbed.** The assistant takes a seat of its own; joining
//!   neither rotates nor re-takes the user's seat, and a later REST join by the user still
//!   finds theirs.
//! - **Authorization by account ownership.** An unknown code, a room the caller is not (or no
//!   longer) at, and a room where the caller has no assistant seat are one not-found — an
//!   account kicked from the table loses its assistant seat with it; a foreign deck is "deck
//!   not found"; a read-only credential reads the table but never moves.
//! - **One choke point.** A move bumps the version by one and reaches a connected socket as a
//!   patch; a refused move changes nothing; the bounded wait (≤ 45 s, 46 refused) returns on
//!   a change, on its timeout, at once when the room closes or leaves memory, and one per seat;
//!   a `your_turn` wait answers at once on the assistant's turn and on the user's chat (its
//!   conditions in full: `handlers::tools::play::registry`'s wait tests).
//! - **A revealed library top is public.** A `reveal_top` / `keep_top_revealed` reaches every
//!   other socket (a spectator's too) and the assistant's reads as whole cards in `library_top`;
//!   a no-look `move_from_library` works through `play_action` and answers no peek.
//! - **Nothing is lost to eviction.** Assistant activity keeps a room in memory, a stale handle
//!   lands its move on the live table, and a reloaded table keeps the assistant seat.

use std::time::{Duration, Instant};

use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};

use super::harness::*;
use super::mcp::{call, mcp_app, structured, token_for, tool_error, user_with_key};
use crate::entities::prelude::{PlayRoom, PlaySeat};
use crate::entities::{play_room, play_seat};
use crate::handlers::tools::play::registry::Outbound;
use crate::play::types::{Action, ServerMessage};

const MCP_RESOURCE: &str = "https://sitemap.test/api/mcp";
/// Two seeded eight-card decks with disjoint card names: the user plays one, the assistant the
/// other, so a name of the user's turning up in the assistant's view could only be a leak.
const HUMAN_DECK: &str = "dummy-base-set-jumpstart-ember-dmb";
pub(super) const ASSISTANT_DECK: &str = "dummy-base-set-jumpstart-tide-dmb";

// ---------- Fixtures ----------

/// A JSON request carrying a seat token (and, optionally, the session it belongs to).
pub(super) fn with_seat(method: &str, uri: &str, seat_token: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("x-play-seat", seat_token)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

/// The user's table, as the REST create answers it: `(code, host seat token, host seat id)`.
pub(super) async fn open_table(
    app: &TestApp,
    session: &str,
    max_players: i32,
) -> (String, String, i64) {
    let (status, _, join) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/tools/mtg/play/rooms",
            session,
            json!({ "format": "constructed", "max_players": max_players }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{join:?}");
    (
        join["room"]["code"].as_str().unwrap().to_string(),
        join["seat_token"].as_str().unwrap().to_string(),
        join["seat"]["id"].as_i64().unwrap(),
    )
}

/// Load a precon into the human's seat over REST.
pub(super) async fn human_loads(app: &TestApp, code: &str, seat_id: i64, token: &str) {
    let (status, _, body) = send(
        app,
        with_seat(
            "POST",
            &format!("/api/tools/mtg/play/rooms/{code}/seats/{seat_id}/deck"),
            token,
            json!({ "source": "precon", "slug": HUMAN_DECK }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

/// Seat the assistant over MCP and load its deck; returns its seat id.
async fn seat_assistant(app: &TestApp, key: &str, code: &str) -> i64 {
    let joined = structured(&call(app, key, "join_play_room", json!({ "room_code": code })).await);
    assert_eq!(joined["joined"], true, "{joined:?}");
    let seat = joined["room"]["your_seat_id"].as_i64().unwrap();
    let loaded = structured(
        &call(
            app,
            key,
            "load_play_deck",
            json!({ "room_code": code, "precon": ASSISTANT_DECK }),
        )
        .await,
    );
    assert_eq!(loaded["seat"]["ready"], true, "{loaded:?}");
    assert_eq!(loaded["seat"]["seat_id"], seat);
    seat
}

pub(super) async fn room_row(app: &TestApp, code: &str) -> play_room::Model {
    PlayRoom::find()
        .filter(play_room::Column::Code.eq(code))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("room row")
}

/// What the host's "start" frame does: build the table from the seats and deal.
pub(super) async fn start(app: &TestApp, code: &str) {
    let row = room_row(app, code).await;
    let seats = crate::handlers::tools::play::seats_of(&app.state.db, row.id)
        .await
        .unwrap();
    let live = app.state.play.room_for(&row);
    app.state
        .play
        .start(&app.state.db, &live, &row, &seats)
        .await
        .expect("start");
}

/// A table with the user (host) and their assistant, started: `(code, host token, host seat,
/// assistant seat, session, key)`.
async fn started_duel(app: &TestApp, email: &str) -> (String, String, i64, i64, String, String) {
    let (session, key) = user_with_key(app, email, "read_write").await;
    let (code, token, host_seat) = open_table(app, &session, 2).await;
    human_loads(app, &code, host_seat, &token).await;
    let assistant = seat_assistant(app, &key, &code).await;
    start(app, &code).await;
    (code, token, host_seat, assistant, session, key)
}

fn table_of(result: &Value) -> Value {
    structured(result)["table"].clone()
}

fn seat_in(table: &Value, seat_id: i64) -> &Value {
    table["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat_id"] == seat_id)
        .expect("seat")
}

/// Every card id a JSON answer mentions under an `"id"` key, anywhere.
fn ids_in(value: &Value, out: &mut Vec<u64>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                if key == "id"
                    && let Some(id) = inner.as_u64()
                {
                    out.push(id);
                }
                ids_in(inner, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| ids_in(item, out)),
        _ => {}
    }
}

/// A tool's arguments as a function of the room code it is given.
type Arguments = fn(&str) -> Value;

// ---------- Tests ----------

#[tokio::test]
async fn the_assistant_sees_only_its_own_seat_never_the_users_hand_or_any_library() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) =
        started_duel(&app, "mcp-play-hidden@example.com").await;

    let table = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    assert_eq!(table["your_seat_id"], assistant);
    assert_eq!(table["status"], "playing");

    // The table in the clear, to prove the view hid what it should.
    let row = room_row(&app, &code).await;
    let state = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .expect("a table");
    let seat_state = |id: i64| state.seats.iter().find(|s| i64::from(s.id) == id).unwrap();
    let hidden: Vec<u32> = seat_state(human)
        .hand
        .iter()
        .chain(seat_state(human).library.iter())
        .chain(seat_state(assistant).library.iter())
        .copied()
        .collect();
    assert!(!hidden.is_empty());
    let mut seen = Vec::new();
    ids_in(&table, &mut seen);
    for id in &hidden {
        assert!(
            !seen.contains(&u64::from(*id)),
            "hidden card {id} reached the assistant"
        );
    }
    // …and no name from the user's deck either (it was dealt seven of its eight cards).
    let text = table.to_string();
    for id in &seat_state(human).hand {
        let name = &state.cards[id].def.name;
        assert!(!text.contains(name.as_str()), "{name} leaked");
    }
    // The user's seat is counts; the assistant's own hand is in full.
    let theirs = seat_in(&table, human);
    assert_eq!(theirs["hand"], json!([]));
    assert_eq!(theirs["hand_count"], 7);
    assert_eq!(theirs["library_count"], 1);
    let mine = seat_in(&table, assistant);
    assert_eq!(mine["is_you"], true);
    assert_eq!(mine["is_assistant"], true);
    assert_eq!(mine["hand"].as_array().unwrap().len(), 7);
    assert!(mine["hand"][0]["name"].is_string());
    assert_eq!(mine["library_count"], 1, "even its own library is a count");

    // The user's own view is unaffected: their hand in full, the assistant's a count.
    let human_view = app
        .state
        .play
        .room_for(&row)
        .snapshot_for(Some(human as i32))
        .await
        .unwrap();
    let human_seat = human_view
        .seats
        .iter()
        .find(|s| i64::from(s.id) == human)
        .unwrap();
    assert_eq!(human_seat.hand.as_ref().unwrap().len(), 7);
    let assistant_seat = human_view
        .seats
        .iter()
        .find(|s| i64::from(s.id) == assistant)
        .unwrap();
    assert!(assistant_seat.is_assistant);
    assert_eq!(assistant_seat.hand.as_ref().unwrap().len(), 0);
    assert_eq!(assistant_seat.hand_count, 7);
}

#[tokio::test]
async fn a_peek_answers_only_the_call_and_a_move_reaches_the_users_socket_as_a_patch() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) =
        started_duel(&app, "mcp-play-fanout@example.com").await;
    let row = room_row(&app, &code).await;
    let live = app.state.play.room_for(&row);
    // The user's browser tab: a registered connection on the user's seat.
    let (_, _conn, mut rx) = app.state.play.register(&live, Some(human as i32));

    let before = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    let version = before["version"].as_u64().unwrap();
    // The first read marked the assistant present (one presence patch to the user's socket).
    while let Ok(frame) = rx.try_recv() {
        let _ = frame;
    }

    let result = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "look_top", "n": 1 } }),
        )
        .await,
    );
    assert_eq!(result["table"]["version"].as_u64().unwrap(), version + 1);
    assert_eq!(result["peek"]["kind"], "look_top");
    assert_eq!(result["peek"]["cards"].as_array().unwrap().len(), 1);

    // The user's socket got exactly the patch (version + 1), never the peek.
    let mut patches = 0;
    while let Ok(frame) = rx.try_recv() {
        match frame {
            Outbound::Frame(ServerMessage::Patch { patch }) => {
                assert_eq!(u64::from(patch.version), version + 1);
                patches += 1;
            }
            Outbound::Frame(ServerMessage::Peek { .. }) => panic!("the peek reached the user"),
            _ => {}
        }
    }
    assert_eq!(patches, 1);

    // A chat line narrates, and lands in the log the user sees.
    let chatted = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "chat", "text": "Your move." } }),
        )
        .await,
    );
    let log = chatted["table"]["log"].as_array().unwrap();
    assert!(
        log.iter()
            .any(|l| l["text"].as_str().unwrap().contains("Your move."))
    );
    let snapshot = live.snapshot_for(Some(human as i32)).await.unwrap();
    assert!(snapshot.log.iter().any(|l| l.text.contains("Your move.")));
    // And the assistant is shown present to the user.
    let seat = snapshot
        .seats
        .iter()
        .find(|s| i64::from(s.id) == assistant)
        .unwrap();
    assert!(seat.connected);
}

#[tokio::test]
async fn the_assistant_acts_only_for_its_own_seat_and_never_as_host() {
    let app = mcp_app().await;
    let (code, _, human, _, _, key) = started_duel(&app, "mcp-play-own@example.com").await;
    let row = room_row(&app, &code).await;
    let state = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap();
    let their_card = state
        .seats
        .iter()
        .find(|s| i64::from(s.id) == human)
        .unwrap()
        .hand[0];
    let version = state.version;

    // A card in the user's hand is not the assistant's to move (the same answer a made-up id
    // gets), and nothing changed.
    let message = tool_error(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": {
                "type": "move_card", "card": their_card, "zone": "battlefield"
            } }),
        )
        .await,
    );
    assert!(
        message.contains("no_such_card") || message.contains("not_your_card"),
        "{message}"
    );
    let after = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap();
    // The refused move wrote nothing at all — not even the presence mark, which only an
    // accepted move (or a read) makes.
    assert_eq!(after.version, version);
    assert_eq!(
        after
            .seats
            .iter()
            .find(|s| i64::from(s.id) == human)
            .unwrap()
            .hand
            .len(),
        7
    );

    // Host-only verbs are not in the schema at all: an `end_game` is an invalid argument.
    let (status, _, body) = send(
        &app,
        super::mcp::legacy(
            &key,
            "tools/call",
            json!({ "name": "play_action", "arguments": {
                "room_code": code, "action": { "type": "end_game", "winner": null }
            } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.get("error").is_some(), "{body:?}");
    assert_eq!(
        app.state
            .play
            .room_for(&row)
            .state_in_the_clear()
            .await
            .unwrap()
            .status,
        crate::play::types::RoomStatus::Playing
    );

    // A permanent the user controls: a counter on it is refused (`counter` needs control)…
    let live = app.state.play.room_for(&row);
    app.state
        .play
        .apply_action(
            &live,
            0,
            human as i32,
            Action::MoveCard {
                card: their_card,
                zone: crate::play::types::Zone::Battlefield,
                placement: None,
                x: None,
                y: None,
                face_down: None,
                face: None,
            },
        )
        .await
        .expect("the user plays a card");
    let version = live.state_in_the_clear().await.unwrap().version;
    let refused = tool_error(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": {
                "type": "counter", "card": their_card, "name": "+1/+1", "delta": 1
            } }),
        )
        .await,
    );
    assert!(refused.contains("not_your_card"), "{refused}");
    assert_eq!(live.state_in_the_clear().await.unwrap().version, version);
    // …while `take_control` is the one cross-seat verb the table has (it enforces ownership,
    // not Magic's rules): it lands, one version for the move and one for the presence mark
    // this first accepted move makes.
    let taken = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "take_control", "card": their_card } }),
        )
        .await,
    );
    assert_eq!(
        taken["table"]["version"].as_u64().unwrap(),
        u64::from(version) + 2
    );
    let you = taken["table"]["your_seat_id"].as_i64().unwrap();
    let mine = seat_in(&taken["table"], you)["battlefield"]
        .as_array()
        .unwrap();
    let card = mine
        .iter()
        .find(|c| c["id"] == their_card)
        .expect("the card it took");
    assert_eq!(card["controller"], you);

    // Its own life is its own to change.
    let moved = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "life", "delta": -3 } }),
        )
        .await,
    );
    let you = moved["table"]["your_seat_id"].as_i64().unwrap();
    assert_eq!(seat_in(&moved["table"], you)["life"], 17);
    assert_eq!(seat_in(&moved["table"], human)["life"], 20);
}

#[tokio::test]
async fn joining_never_touches_the_users_own_seat_and_is_one_seat_per_account() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-play-seat@example.com", "read_write").await;
    let (code, token, host_seat) = open_table(&app, &session, 4).await;
    let hash_before = PlaySeat::find_by_id(host_seat as i32)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap()
        .token_hash;

    let first = structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);
    let assistant = first["room"]["your_seat_id"].as_i64().unwrap();
    assert_ne!(assistant, host_seat);
    assert_eq!(first["joined"], true);
    // A repeat hands the same seat back; lower-case codes resolve too.
    let again = structured(
        &call(
            &app,
            &key,
            "join_play_room",
            json!({ "room_code": code.to_lowercase(), "name": "Other name" }),
        )
        .await,
    );
    assert_eq!(again["joined"], false);
    assert_eq!(again["room"]["your_seat_id"], assistant);
    let assistants = PlaySeat::find()
        .filter(play_seat::Column::AssistantUserId.is_not_null())
        .count(&app.state.db)
        .await
        .unwrap();
    assert_eq!(assistants, 1);

    // The user's seat: same token hash, and the token still authorizes it.
    let row = PlaySeat::find_by_id(host_seat as i32)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        row.token_hash, hash_before,
        "the user's token was not rotated"
    );
    human_loads(&app, &code, host_seat, &token).await;
    // A REST join by the user re-takes *their* seat, never the assistant's.
    let (status, _, rejoin) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/tools/mtg/play/rooms/{code}/join"),
            &session,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rejoin:?}");
    assert_eq!(rejoin["seat"]["id"], host_seat);
    // The lobby shows the assistant seat as such — not a user, not the host.
    let seats = rejoin["room"]["seats"].as_array().unwrap();
    let shown = seats.iter().find(|s| s["id"] == assistant).unwrap();
    assert_eq!(shown["is_assistant"], true);
    assert_eq!(shown["is_user"], false);
    assert_eq!(shown["is_host"], false);
    assert_eq!(shown["display_name"], "Assistant");
    assert_eq!(seats.len(), 2);

    // The host can remove it like any seat.
    let (status, _, _) = send(
        &app,
        Request::builder()
            .method("DELETE")
            .uri(format!(
                "/api/tools/mtg/play/rooms/{code}/seats/{assistant}"
            ))
            .header(AUTHORIZATION, format!("Bearer {session}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let gone = tool_error(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    assert!(gone.contains("room not found"), "{gone}");
}

#[tokio::test]
async fn a_room_you_are_not_at_is_the_unknown_codes_not_found_for_every_play_tool() {
    let app = mcp_app().await;
    let (alice_session, alice) =
        user_with_key(&app, "mcp-play-alice@example.com", "read_write").await;
    let (_, bob) = user_with_key(&app, "mcp-play-bob@example.com", "read_write").await;
    let (code, _, _) = open_table(&app, &alice_session, 4).await;
    seat_assistant(&app, &alice, &code).await;

    let calls: [(&str, Arguments); 5] = [
        ("join_play_room", |c| json!({ "room_code": c })),
        (
            "load_play_deck",
            |c| json!({ "room_code": c, "precon": ASSISTANT_DECK }),
        ),
        ("get_play_table", |c| json!({ "room_code": c })),
        (
            "play_action",
            |c| json!({ "room_code": c, "action": { "type": "pass_turn" } }),
        ),
        ("leave_play_room", |c| json!({ "room_code": c })),
    ];
    for (tool, arguments) in calls {
        let foreign = tool_error(&call(&app, &bob, tool, arguments(&code)).await);
        let unknown = tool_error(&call(&app, &bob, tool, arguments("ZZZZZZ")).await);
        assert!(foreign.contains("room not found"), "{tool}: {foreign}");
        assert_eq!(foreign, unknown, "{tool}: no existence oracle");
    }
    // Bob's calls seated nobody, and Alice's assistant is untouched.
    let seats = PlaySeat::find().count(&app.state.db).await.unwrap();
    assert_eq!(seats, 2);
    let lobby =
        structured(&call(&app, &alice, "get_play_table", json!({ "room_code": code })).await);
    assert_eq!(lobby["lobby"]["seats"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_read_only_credential_reads_the_table_but_never_moves() {
    let app = mcp_app().await;
    let (code, _, _, _, session, _) = started_duel(&app, "mcp-play-ro@example.com").await;
    let (_, token) = token_for(&app, &session, "read", MCP_RESOURCE).await;
    let row = room_row(&app, &code).await;
    let version = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap()
        .version;

    let table = table_of(&call(&app, &token, "get_play_table", json!({ "room_code": code })).await);
    assert_eq!(table["version"].as_u64().unwrap(), u64::from(version));
    for (tool, arguments) in [
        ("join_play_room", json!({ "room_code": code })),
        (
            "load_play_deck",
            json!({ "room_code": code, "precon": ASSISTANT_DECK }),
        ),
        (
            "play_action",
            json!({ "room_code": code, "action": { "type": "draw", "n": 1 } }),
        ),
        ("leave_play_room", json!({ "room_code": code })),
    ] {
        let message = tool_error(&call(&app, &token, tool, arguments).await);
        assert!(message.contains("read-only"), "{tool}: {message}");
    }
    // Not even presence moved: a read-only read changes nothing.
    let after = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap();
    assert_eq!(after.version, version);
}

#[tokio::test]
async fn the_bounded_wait_returns_on_the_opponents_move_and_on_its_timeout() {
    let app = mcp_app().await;
    let (code, _, human, _, _, key) = started_duel(&app, "mcp-play-wait@example.com").await;
    let first = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    let version = first["version"].as_u64().unwrap();

    // Nothing happens: it answers after its wait, with the same version.
    let started = Instant::now();
    let idle = table_of(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "since_version": version, "wait_seconds": 1 }),
        )
        .await,
    );
    assert!(started.elapsed() >= Duration::from_millis(900));
    assert_eq!(idle["version"].as_u64().unwrap(), version);

    // The user moves while the assistant waits: it answers at once with the new version.
    let row = room_row(&app, &code).await;
    let live = app.state.play.room_for(&row);
    let (_, conn, _rx) = app.state.play.register(&live, Some(human as i32));
    let play = app.state.play.clone();
    let mover = live.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        play.apply_action(&mover, conn, human as i32, Action::Draw { n: 1 })
            .await
            .expect("the user's draw");
    });
    let started = Instant::now();
    let moved = table_of(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "since_version": version, "wait_seconds": 20 }),
        )
        .await,
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "it waited out the clock"
    );
    assert!(moved["version"].as_u64().unwrap() > version);
    let theirs = seat_in(&moved, human);
    assert_eq!(theirs["hand_count"], 8);
    assert_eq!(
        theirs["hand"],
        json!([]),
        "a draw shows a count, never the card"
    );

    // A wait past the cap is refused, not clamped.
    let refused = tool_error(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "wait_seconds": 46 }),
        )
        .await,
    );
    assert!(refused.contains("between 0 and 45"), "{refused}");
}

#[tokio::test]
async fn seating_follows_the_lobby_rules_and_leaving_is_lobby_only() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-play-rules@example.com", "read_write").await;
    // A full two-seat table: the user and a guest.
    let (code, _, _) = open_table(&app, &session, 2).await;
    let (status, _, _) = send(
        &app,
        json_post(
            &format!("/api/tools/mtg/play/rooms/{code}/join"),
            json!({ "name": "Guest" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let full = tool_error(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);
    assert!(full.contains("full"), "{full}");

    // Deck arguments: exactly one source.
    let (code, token, host) = open_table(&app, &session, 2).await;
    structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);
    let both = tool_error(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "deck_id": 1, "precon": ASSISTANT_DECK }),
        )
        .await,
    );
    assert!(both.contains("exactly one"), "{both}");
    let loaded = structured(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "precon": ASSISTANT_DECK }),
        )
        .await,
    );
    assert_eq!(loaded["seat"]["deck_card_count"], 8);

    // Once the game has started: no new deck, no leaving (concede instead).
    human_loads(&app, &code, host, &token).await;
    start(&app, &code).await;
    let late = tool_error(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "precon": ASSISTANT_DECK }),
        )
        .await,
    );
    assert!(late.contains("already started"), "{late}");
    let stay = tool_error(&call(&app, &key, "leave_play_room", json!({ "room_code": code })).await);
    assert!(stay.contains("concede"), "{stay}");
    let conceded = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "concede" } }),
        )
        .await,
    );
    assert_eq!(conceded["table"]["status"], "finished");
    assert_eq!(conceded["table"]["winner"], host);

    // In a lobby, leaving gives the seat up.
    let (code, _, _) = open_table(&app, &session, 2).await;
    structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);
    let left = structured(&call(&app, &key, "leave_play_room", json!({ "room_code": code })).await);
    assert_eq!(left["left"], true);
    let gone = tool_error(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    assert!(gone.contains("room not found"), "{gone}");

    // The assistant plays one of the user's own decks too (a deck_id from list_decks).
    let (status, _, deck) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &session,
            json!({ "name": "Empty" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (code, _, _) = open_table(&app, &session, 2).await;
    structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);
    let empty = tool_error(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "deck_id": deck["id"] }),
        )
        .await,
    );
    // The deck resolves (it is the user's) and is refused only for having no cards.
    assert!(empty.contains("no cards"), "{empty}");
}

#[tokio::test]
async fn a_wait_in_the_lobby_ends_when_the_host_starts_the_game() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-play-lobby@example.com", "read_write").await;
    let (code, token, host) = open_table(&app, &session, 2).await;
    human_loads(&app, &code, host, &token).await;
    seat_assistant(&app, &key, &code).await;

    let lobby = structured(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    assert_eq!(lobby["lobby"]["status"], "lobby");
    let you = &lobby["lobby"]["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["is_you"] == true)
        .expect("your seat")
        .clone();
    assert_eq!(you["is_assistant"], true);
    assert_eq!(you["ready"], true);

    // The host starts while the assistant waits: the wait ends with the table.
    let row = room_row(&app, &code).await;
    let seats = crate::handlers::tools::play::seats_of(&app.state.db, row.id)
        .await
        .unwrap();
    let state = app.state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let live = state.play.room_for(&row);
        state
            .play
            .start(&state.db, &live, &row, &seats)
            .await
            .expect("start");
    });
    let started = Instant::now();
    let table = table_of(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "wait_seconds": 20 }),
        )
        .await,
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(table["status"], "playing");
    assert_eq!(table["turn"]["number"], 1);
}

/// Open a table as `host`, seat `player` over REST with their session, load both humans'
/// decks and seat `player`'s assistant: `(code, host session, player seat id, player token)`.
async fn table_with_a_guest_account(
    app: &TestApp,
    host_session: &str,
    player_session: &str,
    player_key: &str,
) -> (String, i64, String) {
    let (code, _, _) = open_table(app, host_session, 4).await;
    let (status, _, join) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/tools/mtg/play/rooms/{code}/join"),
            player_session,
            json!({ "name": "Player" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{join:?}");
    let seat = join["seat"]["id"].as_i64().unwrap();
    let token = join["seat_token"].as_str().unwrap().to_string();
    seat_assistant(app, player_key, &code).await;
    (code, seat, token)
}

/// Every play tool, as `key`, answers `code` exactly as it answers an unknown code.
async fn every_play_tool_reads_it_as_unknown(app: &TestApp, key: &str, code: &str) {
    let calls: [(&str, Arguments); 5] = [
        ("join_play_room", |c| json!({ "room_code": c })),
        (
            "load_play_deck",
            |c| json!({ "room_code": c, "precon": ASSISTANT_DECK }),
        ),
        ("get_play_table", |c| json!({ "room_code": c })),
        (
            "play_action",
            |c| json!({ "room_code": c, "action": { "type": "pass_turn" } }),
        ),
        ("leave_play_room", |c| json!({ "room_code": c })),
    ];
    for (tool, arguments) in calls {
        let gone = tool_error(&call(app, key, tool, arguments(code)).await);
        let unknown = tool_error(&call(app, key, tool, arguments("ZZZZZZ")).await);
        assert!(gone.contains("room not found"), "{tool}: {gone}");
        assert_eq!(gone, unknown, "{tool}: no existence oracle");
    }
}

async fn assistant_seats_of(app: &TestApp, code: &str) -> u64 {
    let row = room_row(app, code).await;
    PlaySeat::find()
        .filter(play_seat::Column::RoomId.eq(row.id))
        .filter(play_seat::Column::AssistantUserId.is_not_null())
        .count(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_account_removed_from_the_table_keeps_no_assistant_seat_there() {
    let app = mcp_app().await;
    let (host, _) = user_with_key(&app, "mcp-play-kick-host@example.com", "read_write").await;
    let (player, key) = user_with_key(&app, "mcp-play-kick-player@example.com", "read_write").await;

    // The host removes the player's own seat: the assistant seat goes with it.
    let (code, seat, _) = table_with_a_guest_account(&app, &host, &player, &key).await;
    assert_eq!(assistant_seats_of(&app, &code).await, 1);
    let (status, _, _) = send(
        &app,
        Request::builder()
            .method("DELETE")
            .uri(format!("/api/tools/mtg/play/rooms/{code}/seats/{seat}"))
            .header(AUTHORIZATION, format!("Bearer {host}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(assistant_seats_of(&app, &code).await, 0);
    every_play_tool_reads_it_as_unknown(&app, &key, &code).await;

    // The player gets up with their own token: the same.
    let (code, seat, token) = table_with_a_guest_account(&app, &host, &player, &key).await;
    let (status, _, _) = send(
        &app,
        with_seat(
            "DELETE",
            &format!("/api/tools/mtg/play/rooms/{code}/seats/{seat}"),
            &token,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(assistant_seats_of(&app, &code).await, 0);
    every_play_tool_reads_it_as_unknown(&app, &key, &code).await;

    // And however the human seat went, an account no longer at the table can't use an
    // assistant seat left behind: every call re-checks it is at the table.
    let (code, seat, _) = table_with_a_guest_account(&app, &host, &player, &key).await;
    PlaySeat::delete_by_id(seat as i32)
        .exec(&app.state.db)
        .await
        .unwrap();
    assert_eq!(assistant_seats_of(&app, &code).await, 1);
    every_play_tool_reads_it_as_unknown(&app, &key, &code).await;
    assert_eq!(
        assistant_seats_of(&app, &code).await,
        1,
        "nothing was seated anew"
    );
}

#[tokio::test]
async fn a_foreign_deck_is_deck_not_found_and_the_seat_keeps_its_deck() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-play-deck-a@example.com", "read_write").await;
    let (bob, _) = user_with_key(&app, "mcp-play-deck-b@example.com", "read_write").await;
    let (status, _, deck) = send(
        &app,
        json_with_bearer("POST", "/api/decks/mtg", &bob, json!({ "name": "Bob's" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");

    let (code, _, _) = open_table(&app, &session, 2).await;
    let seat = seat_assistant(&app, &key, &code).await;
    let before = PlaySeat::find_by_id(seat as i32)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let message = tool_error(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "deck_id": deck["id"] }),
        )
        .await,
    );
    assert!(message.contains("deck not found"), "{message}");
    let after = PlaySeat::find_by_id(seat as i32)
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.deck_json, before.deck_json);
    assert_eq!(after.deck_name, before.deck_name);
    assert_eq!(after.deck_source.as_deref(), Some("precon"));
    assert!(after.ready, "a refused load does not clear ready either");
}

#[tokio::test]
async fn two_joins_at_once_seat_one_assistant() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-play-race@example.com", "read_write").await;
    let (code, _, _) = open_table(&app, &session, 4).await;
    let (a, b) = tokio::join!(
        call(&app, &key, "join_play_room", json!({ "room_code": code })),
        call(&app, &key, "join_play_room", json!({ "room_code": code })),
    );
    let (a, b) = (structured(&a), structured(&b));
    let mut joined = [
        a["joined"].as_bool().unwrap(),
        b["joined"].as_bool().unwrap(),
    ];
    joined.sort();
    assert_eq!(joined, [false, true], "{a:?} {b:?}");
    assert_eq!(a["room"]["your_seat_id"], b["room"]["your_seat_id"]);
    assert_eq!(assistant_seats_of(&app, &code).await, 1);
}

#[tokio::test]
async fn a_move_is_refused_in_the_lobby_and_after_the_game_is_over() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-play-refused@example.com", "read_write").await;
    let (code, token, host) = open_table(&app, &session, 2).await;
    seat_assistant(&app, &key, &code).await;

    // A lobby has no table to move on.
    let lobby = tool_error(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "draw", "n": 1 } }),
        )
        .await,
    );
    assert!(lobby.contains("not_playing"), "{lobby}");

    human_loads(&app, &code, host, &token).await;
    start(&app, &code).await;
    let conceded = table_of(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "concede" } }),
        )
        .await,
    );
    assert_eq!(conceded["status"], "finished");
    let version = conceded["version"].as_u64().unwrap();

    // After the game: refused, nothing moves, and the table (not the lobby) still answers.
    let late = tool_error(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "draw", "n": 1 } }),
        )
        .await,
    );
    assert!(
        late.contains("not_playing") || late.contains("seat_out"),
        "{late}"
    );
    let table = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    assert_eq!(table["status"], "finished");
    assert_eq!(table["version"].as_u64().unwrap(), version);
    let row = room_row(&app, &code).await;
    let state = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap();
    assert_eq!(u64::from(state.version), version);
}

#[tokio::test]
async fn assistant_activity_keeps_a_room_in_memory_and_a_reload_keeps_its_seat() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) =
        started_duel(&app, "mcp-play-evict@example.com").await;
    let row = room_row(&app, &code).await;
    let db = app.state.db.clone();
    call(&app, &key, "get_play_table", json!({ "room_code": code })).await;

    // No socket for ten minutes, but the assistant reads: still in memory.
    let live = app.state.play.room_for(&row);
    app.state.play.age_for_eviction(row.id);
    call(&app, &key, "get_play_table", json!({ "room_code": code })).await;
    app.state.play.sweep(&db).await;
    assert!(app.state.play.holds(&live), "an assistant read is activity");
    // …or moves.
    app.state.play.age_for_eviction(row.id);
    call(
        &app,
        &key,
        "play_action",
        json!({ "room_code": code, "action": { "type": "chat", "text": "still here" } }),
    )
    .await;
    app.state.play.sweep(&db).await;
    assert!(app.state.play.holds(&live), "an assistant move is activity");

    // Truly idle: persisted, then evicted.
    app.state.play.age_for_eviction(row.id);
    app.state.play.sweep(&db).await;
    assert!(!app.state.play.holds(&live), "an idle room is evicted");

    // Reloaded from the row: still an assistant seat, and shown present again on its read.
    let table = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    let seat = seat_in(&table, assistant);
    assert_eq!(seat["is_assistant"], true);
    assert!(table["log"].to_string().contains("still here"), "{table:?}");
    let reloaded = app.state.play.room_for(&row);
    let human_view = reloaded.snapshot_for(Some(human as i32)).await.unwrap();
    let theirs = human_view
        .seats
        .iter()
        .find(|s| i64::from(s.id) == assistant)
        .unwrap();
    assert!(theirs.is_assistant);
    assert!(theirs.connected, "presence came back with the read");
}

#[tokio::test]
async fn a_move_on_a_stale_handle_lands_on_the_live_table() {
    let app = mcp_app().await;
    let (code, _, _, assistant, _, _) = started_duel(&app, "mcp-play-stale@example.com").await;
    let row = room_row(&app, &code).await;
    let db = app.state.db.clone();
    let chat = |text: &str| Action::Chat {
        text: text.to_string(),
    };

    // Evicted with a newer copy hydrated since: the move goes to the newer copy.
    let stale = app.state.play.room_for(&row);
    app.state.play.forget(row.id);
    let fresh = app.state.play.room_for(&row);
    let snapshot = app
        .state
        .play
        .apply_for_caller(&stale, assistant as i32, chat("onto the live one"))
        .await
        .expect("the move")
        .snapshot;
    assert!(app.state.play.holds(&fresh));
    let on_fresh = fresh.state_in_the_clear().await.unwrap();
    assert_eq!(on_fresh.version, snapshot.version);
    assert!(
        on_fresh
            .log
            .iter()
            .any(|l| l.text.contains("onto the live one"))
    );

    // Evicted with nothing newer: the handle is put back, and the move is what gets persisted.
    let stale = app.state.play.room_for(&row);
    app.state.play.forget(row.id);
    app.state
        .play
        .apply_for_caller(&stale, assistant as i32, chat("kept"))
        .await
        .expect("the move");
    assert!(
        app.state.play.holds(&stale),
        "put back rather than orphaned"
    );
    app.state.play.sweep(&db).await;
    app.state.play.forget(row.id);
    let reloaded = app
        .state
        .play
        .room_for(&room_row(&app, &code).await)
        .state_in_the_clear()
        .await
        .unwrap();
    assert!(
        reloaded.log.iter().any(|l| l.text.contains("kept")),
        "persisted"
    );
}

#[tokio::test]
async fn a_wait_ends_at_once_when_the_room_closes_or_leaves_memory() {
    let app = mcp_app().await;
    let (code, _, _, _, session, key) = started_duel(&app, "mcp-play-wake@example.com").await;
    let row = room_row(&app, &code).await;
    let version = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await)
        ["version"]
        .as_u64()
        .unwrap();
    let wait = json!({ "room_code": code, "since_version": version, "wait_seconds": 20 });

    // Out of memory (what an eviction does): the waiter wakes and re-reads the live table.
    let started = Instant::now();
    let (answer, ()) = tokio::join!(call(&app, &key, "get_play_table", wait.clone()), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        app.state.play.forget(row.id);
    });
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "it slept on an orphan"
    );
    assert_eq!(table_of(&answer)["version"].as_u64().unwrap(), version);

    // Closed by the host: the waiter wakes to the unknown code's not-found.
    let started = Instant::now();
    let (answer, status) = tokio::join!(call(&app, &key, "get_play_table", wait), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        send(
            &app,
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/tools/mtg/play/rooms/{code}"))
                .header(AUTHORIZATION, format!("Bearer {session}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .0
    });
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "it waited out the clock"
    );
    assert!(tool_error(&answer).contains("room not found"), "{answer:?}");
}

#[tokio::test]
async fn a_wait_in_the_lobby_ends_when_the_assistant_seat_is_removed() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-play-kicked@example.com", "read_write").await;
    let (code, _, _) = open_table(&app, &session, 2).await;
    let seat = seat_assistant(&app, &key, &code).await;
    let started = Instant::now();
    let (answer, status) = tokio::join!(
        call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "wait_seconds": 20 }),
        ),
        async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            send(
                &app,
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/api/tools/mtg/play/rooms/{code}/seats/{seat}"))
                    .header(AUTHORIZATION, format!("Bearer {session}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .0
        }
    );
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(tool_error(&answer).contains("room not found"), "{answer:?}");
}

#[tokio::test]
async fn one_wait_per_seat_a_newer_wait_ends_the_older_one() {
    let app = mcp_app().await;
    let (code, _, _, _, _, key) = started_duel(&app, "mcp-play-one-wait@example.com").await;
    let version = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await)
        ["version"]
        .as_u64()
        .unwrap();
    let wait = |seconds: u32| json!({ "room_code": code, "since_version": version, "wait_seconds": seconds });
    let older = async {
        let started = Instant::now();
        let answer = call(&app, &key, "get_play_table", wait(20)).await;
        (started.elapsed(), answer)
    };
    let newer = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let started = Instant::now();
        let answer = call(&app, &key, "get_play_table", wait(1)).await;
        (started.elapsed(), answer)
    };
    let ((older_took, older), (newer_took, newer)) = tokio::join!(older, newer);
    // The older wait ended as soon as the newer one began, with the table as it stands…
    assert!(older_took < Duration::from_secs(5), "{older_took:?}");
    assert_eq!(table_of(&older)["version"].as_u64().unwrap(), version);
    // …and the newer one waited its own (short) time out.
    assert!(newer_took >= Duration::from_millis(900), "{newer_took:?}");
    assert_eq!(table_of(&newer)["version"].as_u64().unwrap(), version);
}

/// Every card id and name the assistant must not learn from `answer`: the user's hand and
/// every library, read from the table in the clear right now.
async fn assert_hides_the_hidden(app: &TestApp, code: &str, human: i64, answer: &Value) {
    let row = room_row(app, code).await;
    let state = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .expect("a table");
    let mut seen = Vec::new();
    ids_in(answer, &mut seen);
    let text = answer.to_string();
    for seat in &state.seats {
        let hidden = seat.library.iter().chain(
            (i64::from(seat.id) == human)
                .then_some(seat.hand.iter())
                .into_iter()
                .flatten(),
        );
        for id in hidden {
            assert!(
                !seen.contains(&u64::from(*id)),
                "hidden card {id} reached the assistant: {answer}"
            );
            let name = &state.cards[id].def.name;
            // Names, not ids, for the user's hand — the two decks share no card name.
            if i64::from(seat.id) == human {
                assert!(!text.contains(name.as_str()), "{name} leaked: {answer}");
            }
        }
    }
}

/// The table in the clear, made the assistant's turn (the user passes if it is theirs).
async fn make_it_the_turn_of(app: &TestApp, code: &str, seat: i64, other: i64) {
    let row = room_row(app, code).await;
    let live = app.state.play.room_for(&row);
    let active = live.state_in_the_clear().await.unwrap().turn.active_seat;
    if active != Some(seat as i32) {
        app.state
            .play
            .apply_action(&live, 0, other as i32, Action::PassTurn)
            .await
            .expect("the pass");
    }
    assert_eq!(
        live.state_in_the_clear().await.unwrap().turn.active_seat,
        Some(seat as i32)
    );
}

#[tokio::test]
async fn the_summary_answers_hide_what_the_table_hides_and_show_the_assistant_its_draw() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) =
        started_duel(&app, "mcp-play-summary@example.com").await;

    // The read in brief: counts, never cards.
    let read = structured(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "detail": "summary" }),
        )
        .await,
    );
    let summary = &read["summary"];
    assert!(read.get("table").is_none(), "{read}");
    assert_eq!(summary["your_seat_id"], assistant);
    let theirs = seat_in(summary, human);
    assert_eq!(theirs["hand_count"], 7);
    assert_eq!(theirs["library_count"], 1);
    assert!(theirs.get("hand").is_none());
    assert_eq!(seat_in(summary, assistant)["is_you"], true);
    assert!(summary.to_string().len() < 2048, "{summary}");
    assert_hides_the_hidden(&app, &code, human, summary).await;

    // A draw in brief: the drawn card by its table id and name, in the assistant's hand.
    let drawn = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "draw", "n": 1 }, "detail": "summary" }),
        )
        .await,
    );
    assert!(
        drawn.get("table").is_none() && drawn.get("peek").is_none(),
        "{drawn}"
    );
    let summary = &drawn["summary"];
    let row = room_row(&app, &code).await;
    let state = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap();
    let mine = state
        .seats
        .iter()
        .find(|s| i64::from(s.id) == assistant)
        .unwrap();
    let new_card = *mine.hand.last().unwrap();
    assert_eq!(mine.hand.len(), 8);
    let changed = summary["changed_cards"].as_array().unwrap();
    let card = changed
        .iter()
        .find(|c| c["id"] == new_card)
        .expect("the drawn card");
    assert_eq!(card["name"], state.cards[&new_card].def.name.as_str());
    assert_eq!(card["zone"], "hand");
    assert_eq!(card["seat_id"], assistant);
    assert_eq!(summary["removed_card_ids"], json!([]));
    // The summary's version is the table's final one (the first move also marked presence).
    assert_eq!(
        summary["version"].as_u64().unwrap(),
        u64::from(state.version)
    );
    assert_eq!(seat_in(summary, assistant)["hand_count"], 8);
    assert_hides_the_hidden(&app, &code, human, summary).await;

    // A card put where the assistant can't see it (its own library) is a removed id, never a
    // changed card — and the library it went into stays a count.
    let back = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "detail": "summary", "action": {
                "type": "move_card", "card": new_card, "zone": "library", "placement": "bottom"
            } }),
        )
        .await,
    );
    let summary = &back["summary"];
    assert_eq!(summary["changed_cards"], json!([]), "{summary}");
    assert_eq!(summary["removed_card_ids"], json!([new_card]));
    assert_hides_the_hidden(&app, &code, human, summary).await;

    // The user's own moves never show up as the assistant's changes; and a peek still rides
    // beside the summary, only here.
    let peeked = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "detail": "summary", "action": { "type": "look_top", "n": 1 } }),
        )
        .await,
    );
    assert_eq!(peeked["peek"]["cards"].as_array().unwrap().len(), 1);
    assert_eq!(peeked["summary"]["changed_cards"], json!([]));

    // A move with after_log_id answers only the lines since — and counts the ones its five
    // lines had to leave out, so chat between moves can't slip by unnoticed.
    let seen = peeked["summary"]["log"].as_array().unwrap().last().unwrap()["id"]
        .as_u64()
        .unwrap();
    for detail in ["summary", "full"] {
        let moved = structured(
            &call(
                &app,
                &key,
                "play_action",
                json!({ "room_code": code, "detail": detail, "after_log_id": seen,
                        "action": { "type": "chat", "text": "Your go." } }),
            )
            .await,
        );
        let answer = if detail == "summary" {
            &moved["summary"]
        } else {
            &moved["table"]
        };
        let log = answer["log"].as_array().unwrap();
        assert!(
            log.iter().all(|l| l["id"].as_u64().unwrap() > seen),
            "{log:?}"
        );
        assert!(answer.get("omitted").is_none(), "{answer}");
        let missed = structured(
            &call(
                &app,
                &key,
                "play_action",
                json!({ "room_code": code, "detail": detail, "after_log_id": 0,
                        "action": { "type": "chat", "text": "Still there?" } }),
            )
            .await,
        );
        let answer = if detail == "summary" {
            &missed["summary"]
        } else {
            &missed["table"]
        };
        assert_eq!(answer["log"].as_array().unwrap().len(), 5);
        assert!(
            answer["omitted"][0]
                .as_str()
                .unwrap()
                .starts_with("log lines after id 0: 5 of "),
            "{answer}"
        );
    }
}

#[tokio::test]
async fn a_your_turn_wait_answers_at_once_on_your_turn_and_on_the_users_chat() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) =
        started_duel(&app, "mcp-play-your-turn@example.com").await;

    // Already the assistant's turn: the longest wait allowed answers at once.
    make_it_the_turn_of(&app, &code, assistant, human).await;
    let started = Instant::now();
    let now = structured(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "wait_seconds": 45, "wait_until": "your_turn",
                    "detail": "summary" }),
        )
        .await,
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(now["summary"]["turn"]["yours"], true, "{now}");
    let seen = now["summary"]["log"].as_array().unwrap().last().unwrap()["id"]
        .as_u64()
        .unwrap();

    // The user's turn: the assistant waits until the user says something at the table, and
    // gets the lines since the one it last saw.
    let row = room_row(&app, &code).await;
    let live = app.state.play.room_for(&row);
    app.state
        .play
        .apply_action(&live, 0, assistant as i32, Action::PassTurn)
        .await
        .expect("the assistant passes");
    let play = app.state.play.clone();
    let mover = live.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        play.apply_action(&mover, 0, human as i32, Action::Draw { n: 1 })
            .await
            .expect("the user's draw");
        play.apply_action(
            &mover,
            0,
            human as i32,
            Action::Chat {
                text: "Blocking?".to_string(),
            },
        )
        .await
        .expect("the user's chat");
    });
    let started = Instant::now();
    let woke = structured(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "wait_seconds": 45, "wait_until": "your_turn",
                    "detail": "summary", "after_log_id": seen }),
        )
        .await,
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "it waited out the clock"
    );
    let summary = &woke["summary"];
    assert_eq!(summary["turn"]["yours"], false);
    let log = summary["log"].as_array().unwrap();
    assert!(
        log.iter().all(|l| l["id"].as_u64().unwrap() > seen),
        "{log:?}"
    );
    assert!(
        log.iter()
            .any(|l| l["kind"] == "chat" && l["text"].as_str().unwrap().contains("Blocking?")),
        "{log:?}"
    );
    assert!(summary.get("omitted").is_none(), "{summary}");
    assert_hides_the_hidden(&app, &code, human, summary).await;

    // An unknown wait mode or detail is an invalid argument, not a guess.
    for bad in [
        json!({ "room_code": code, "wait_until": "forever" }),
        json!({ "room_code": code, "detail": "everything" }),
    ] {
        let (status, _, body) = send(
            &app,
            super::mcp::legacy(
                &key,
                "tools/call",
                json!({ "name": "get_play_table", "arguments": bad }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["error"]["code"], -32602, "{body:?}");
    }
}

// ---------- Batches, the settle, and lighter rules text ----------

/// The assistant's hand, in the table in the clear.
async fn hand_in_the_clear(app: &TestApp, code: &str, seat: i64) -> Vec<u32> {
    let row = room_row(app, code).await;
    let state = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap();
    state
        .seats
        .iter()
        .find(|s| i64::from(s.id) == seat)
        .unwrap()
        .hand
        .clone()
}

async fn version_in_the_clear(app: &TestApp, code: &str) -> u32 {
    let row = room_row(app, code).await;
    app.state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap()
        .version
}

#[tokio::test]
async fn a_batch_makes_its_moves_in_order_and_answers_their_net_changes_once() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) =
        started_duel(&app, "mcp-play-batch@example.com").await;
    make_it_the_turn_of(&app, &code, assistant, human).await;
    // The first read marks the assistant present, so the batch's versions are its own.
    let read = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    let before = read["version"].as_u64().unwrap();
    let seen = read["log"].as_array().unwrap().last().unwrap()["id"]
        .as_u64()
        .unwrap();
    let hand = hand_in_the_clear(&app, &code, assistant).await;
    let row = room_row(&app, &code).await;
    let live = app.state.play.room_for(&row);
    let (_, _conn, mut rx) = app.state.play.register(&live, Some(human as i32));

    // A turn's start and a cast, in one call: untap, draw, main phase, play a card, tap it,
    // and one chat for what the log can't say.
    let answer = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "detail": "summary", "after_log_id": seen, "actions": [
                { "type": "untap_all" },
                { "type": "draw", "n": 1 },
                { "type": "set_phase", "phase": "main1" },
                { "type": "move_card", "card": hand[0], "zone": "battlefield" },
                { "type": "tap", "card": hand[0], "tapped": true },
                { "type": "chat", "text": "Targeting nothing." },
            ] }),
        )
        .await,
    );
    assert_eq!(answer["applied"], 6, "{answer}");
    assert!(answer.get("refused").is_none(), "{answer}");
    let summary = &answer["summary"];
    assert_eq!(summary["version"].as_u64().unwrap(), before + 6);
    assert_eq!(
        u64::from(version_in_the_clear(&app, &code).await),
        before + 6
    );

    // Net changes: the drawn card in hand, the played card once — on the battlefield, tapped.
    let drawn = *hand_in_the_clear(&app, &code, assistant)
        .await
        .last()
        .unwrap();
    let changed = summary["changed_cards"].as_array().unwrap();
    let played: Vec<&Value> = changed.iter().filter(|c| c["id"] == hand[0]).collect();
    assert_eq!(played.len(), 1, "{changed:?}");
    assert_eq!(played[0]["zone"], "battlefield");
    assert_eq!(played[0]["tapped"], true);
    let drew = changed
        .iter()
        .find(|c| c["id"] == drawn)
        .expect("the drawn card");
    assert_eq!(drew["zone"], "hand");
    assert_eq!(summary["removed_card_ids"], json!([]));
    // Room in the log for the batch's own lines, all after the one it last saw.
    let log = summary["log"].as_array().unwrap();
    assert!(log.len() >= 6, "{log:?}");
    assert!(log.iter().all(|l| l["id"].as_u64().unwrap() > seen));
    assert!(
        log.iter()
            .any(|l| l["text"].as_str().unwrap().contains(" tapped "))
    );
    assert!(
        log.iter()
            .any(|l| l["kind"] == "chat" && l["text"] == "Targeting nothing.")
    );
    assert_hides_the_hidden(&app, &code, human, summary).await;

    // The user's socket got every move as its own patch, one version each, in order.
    let mut versions = Vec::new();
    while let Ok(frame) = rx.try_recv() {
        if let Outbound::Frame(ServerMessage::Patch { patch }) = frame {
            versions.push(u64::from(patch.version));
        }
    }
    assert_eq!(versions, (before + 1..=before + 6).collect::<Vec<_>>());

    // A single move's answer stays as it was: no `applied`.
    let single = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "detail": "summary", "action": { "type": "life", "delta": -1 } }),
        )
        .await,
    );
    assert!(single.get("applied").is_none() && single.get("refused").is_none());
}

#[tokio::test]
async fn a_batch_stops_at_the_first_refused_move_and_refuses_nothing_applied_as_an_error() {
    let app = mcp_app().await;
    let (code, _, human, _, _, key) = started_duel(&app, "mcp-play-batch-stop@example.com").await;
    // Presence first, so the versions below are the moves'.
    call(&app, &key, "get_play_table", json!({ "room_code": code })).await;
    let their_card = hand_in_the_clear(&app, &code, human).await[0];
    let before = version_in_the_clear(&app, &code).await;

    // Stopped at index 1: the first move stays made, the third never runs — not an error.
    let result = call(
        &app,
        &key,
        "play_action",
        json!({ "room_code": code, "actions": [
            { "type": "chat", "text": "first" },
            { "type": "move_card", "card": their_card, "zone": "battlefield" },
            { "type": "chat", "text": "never" },
        ] }),
    )
    .await;
    assert_ne!(result["isError"], true, "{result}");
    let answer = structured(&result);
    assert_eq!(answer["applied"], 1, "{answer}");
    assert_eq!(answer["refused"]["index"], 1, "{answer}");
    let error = answer["refused"]["error"].as_str().unwrap();
    assert!(
        error.contains("(no_such_card)") || error.contains("(not_your_card)"),
        "{error}"
    );
    assert_eq!(
        answer["table"]["version"].as_u64().unwrap(),
        u64::from(before) + 1
    );
    let row = room_row(&app, &code).await;
    let state = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap();
    assert_eq!(state.version, before + 1);
    assert!(state.log.iter().any(|l| l.text == "first"));
    assert!(!state.log.iter().any(|l| l.text == "never"));

    // Refused at its first move: an error, as for a single move, and nothing changed.
    let message = tool_error(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "actions": [
                { "type": "move_card", "card": their_card, "zone": "battlefield" },
                { "type": "chat", "text": "never either" },
            ] }),
        )
        .await,
    );
    assert!(
        message.starts_with("the first move of `actions` was refused — nothing was changed: "),
        "{message}"
    );
    assert!(
        message.ends_with("(no_such_card)") || message.ends_with("(not_your_card)"),
        "{message}"
    );
    assert_eq!(version_in_the_clear(&app, &code).await, before + 1);
    // The single form's refusal is the engine's message alone, as it always was.
    let single = tool_error(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action":
                { "type": "move_card", "card": their_card, "zone": "battlefield" } }),
        )
        .await,
    );
    assert!(
        single == "no such card (no_such_card)" || single.ends_with("(not_your_card)"),
        "{single}"
    );

    // Malformed calls are refused before anything is applied: both forms, neither, an empty
    // or oversized batch, a peek before the end.
    let chat = json!({ "type": "chat", "text": "x" });
    for (arguments, says) in [
        (
            json!({ "room_code": code, "action": chat, "actions": [chat] }),
            "not both",
        ),
        (json!({ "room_code": code }), "give `action`"),
        (json!({ "room_code": code, "actions": [] }), "1 to 20"),
        (
            json!({ "room_code": code, "actions": vec![chat.clone(); 21] }),
            "1 to 20",
        ),
        (
            json!({ "room_code": code, "actions": [{ "type": "look_top", "n": 1 }, chat] }),
            "only be the last move",
        ),
    ] {
        let message = tool_error(&call(&app, &key, "play_action", arguments).await);
        assert!(message.contains(says), "{says}: {message}");
        assert!(message.contains("nothing was changed"), "{message}");
    }
    assert_eq!(version_in_the_clear(&app, &code).await, before + 1);

    // A peek may end a batch: it rides the answer, after the moves before it.
    let peeked = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "detail": "summary", "actions": [
                { "type": "chat", "text": "scry 1" },
                { "type": "look_top", "n": 1 },
            ] }),
        )
        .await,
    );
    assert_eq!(peeked["applied"], 2);
    assert_eq!(peeked["peek"]["cards"].as_array().unwrap().len(), 1);
}

/// A batch that exiles a card face down and hands the look on (`let_look`): the hand card is
/// re-minted on the way down, so a later move in the same batch naming its old id is refused
/// as an unknown card (the moves before it stay made); the old id rides the assistant's own
/// `removed_card_ids` (its hand held it) and never the user's patch, and the user's patch of
/// the `let_look` shows them the card under its new id.
#[tokio::test]
async fn a_batch_exiles_face_down_lets_the_user_look_and_stops_on_the_old_id() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) =
        started_duel(&app, "mcp-play-batch-let-look@example.com").await;
    make_it_the_turn_of(&app, &code, assistant, human).await;
    call(&app, &key, "get_play_table", json!({ "room_code": code })).await;
    let hand = hand_in_the_clear(&app, &code, assistant).await;
    let old = hand[0];
    let row = room_row(&app, &code).await;
    let live = app.state.play.room_for(&row);
    let (_, _conn, mut rx) = app.state.play.register(&live, Some(human as i32));

    let answer = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "detail": "summary", "actions": [
                { "type": "move_card", "card": old, "zone": "exile", "face_down": true },
                { "type": "let_look", "card": old, "seat": human },
            ] }),
        )
        .await,
    );
    // The new id is not known before the call: a `let_look` naming the old one is refused as
    // an unknown card, after the exile was made.
    assert_eq!(answer["applied"], 1, "{answer}");
    assert_eq!(answer["refused"]["index"], 1, "{answer}");
    assert!(
        answer["refused"]["error"]
            .as_str()
            .unwrap()
            .ends_with("(no_such_card)"),
        "{answer}"
    );
    let state = live.state_in_the_clear().await.unwrap();
    let seat = state
        .seats
        .iter()
        .find(|s| i64::from(s.id) == assistant)
        .unwrap();
    let new = seat.exile[0];
    assert_ne!(new, old, "re-minted on the way down");
    let summary = &answer["summary"];
    assert!(
        summary["removed_card_ids"]
            .as_array()
            .unwrap()
            .contains(&json!(old)),
        "{summary}"
    );
    assert!(
        summary["changed_cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == new && c["visible_to"] == assistant),
        "{summary}"
    );

    // With the new id from the answer: the look handed to the user, in a batch.
    let answer = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "detail": "summary", "actions": [
                { "type": "let_look", "card": new, "seat": human },
                { "type": "chat", "text": "Yours to see." },
            ] }),
        )
        .await,
    );
    assert_eq!(answer["applied"], 2, "{answer}");
    assert!(answer.get("refused").is_none(), "{answer}");
    // The assistant no longer sees what it is; who may look rides along.
    let changed = answer["summary"]["changed_cards"].as_array().unwrap();
    let card = changed.iter().find(|c| c["id"] == new).expect("changed");
    assert_eq!(card["visible_to"], human, "{card}");
    assert!(card.get("card_id").is_none(), "{card}");
    let log = answer["summary"]["log"].as_array().unwrap();
    assert!(
        log.iter().any(|l| l["text"]
            .as_str()
            .unwrap()
            .ends_with(" look at a face-down card in exile")),
        "{log:?}"
    );

    // The user's socket: the exile's patch never names the old id; the let_look's patch
    // shows them the card whole.
    let mut saw_whole = false;
    while let Ok(frame) = rx.try_recv() {
        if let Outbound::Frame(ServerMessage::Patch { patch }) = frame {
            assert!(!patch.removed.contains(&old), "{patch:?}");
            assert!(!patch.cards.iter().any(|c| c.id == old), "{patch:?}");
            if let Some(card) = patch.cards.iter().find(|c| c.id == new)
                && card.def.is_some()
            {
                saw_whole = true;
            }
        }
    }
    assert!(saw_whole, "the user is shown the card it may look at");
}

#[tokio::test]
async fn a_move_with_a_key_it_does_not_take_is_refused_and_nothing_moves() {
    // A misspelled optional field (`facedown`) would otherwise be dropped, and the card exiled
    // face UP — a different, public, non-undoable move. Refused instead, alone or as the
    // second move of a batch (the first never runs: every move is read before any is made).
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) =
        started_duel(&app, "mcp-play-stray-key@example.com").await;
    make_it_the_turn_of(&app, &code, assistant, human).await;
    call(&app, &key, "get_play_table", json!({ "room_code": code })).await;
    let card = hand_in_the_clear(&app, &code, assistant).await[0];
    let before = version_in_the_clear(&app, &code).await;
    let stray = json!({ "type": "move_card", "card": card, "zone": "exile", "facedown": true });
    for arguments in [
        json!({ "room_code": code, "action": stray }),
        json!({ "room_code": code, "actions": [
            { "type": "chat", "text": "never" },
            stray,
        ] }),
        json!({ "room_code": code, "action": { "type": "untap_all", "oops": 1 } }),
    ] {
        let (status, _, body) = send(
            &app,
            super::mcp::legacy(
                &key,
                "tools/call",
                json!({ "name": "play_action", "arguments": arguments }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["error"]["code"], -32602, "{body:?}");
        let message = body["error"]["message"].as_str().unwrap();
        assert!(
            message.contains("`facedown`") || message.contains("`oops`"),
            "{message}"
        );
    }
    assert_eq!(version_in_the_clear(&app, &code).await, before);
    assert_eq!(hand_in_the_clear(&app, &code, assistant).await[0], card);
    let row = room_row(&app, &code).await;
    let state = app
        .state
        .play
        .room_for(&row)
        .state_in_the_clear()
        .await
        .unwrap();
    assert!(!state.log.iter().any(|l| l.text == "never"));
}

#[tokio::test]
async fn a_read_only_credential_is_refused_a_batch_too() {
    let app = mcp_app().await;
    let (code, _, _, _, session, _) = started_duel(&app, "mcp-play-ro-batch@example.com").await;
    let (_, token) = token_for(&app, &session, "read", MCP_RESOURCE).await;
    let before = version_in_the_clear(&app, &code).await;
    let message = tool_error(
        &call(
            &app,
            &token,
            "play_action",
            json!({ "room_code": code, "actions": [
                { "type": "untap_all" }, { "type": "draw", "n": 1 }
            ] }),
        )
        .await,
    );
    assert!(message.contains("read-only"), "{message}");
    assert_eq!(version_in_the_clear(&app, &code).await, before);
}

#[tokio::test]
async fn the_full_table_gives_rules_text_once_per_card_never_a_basic_lands_and_none_on_request() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) = started_duel(&app, "mcp-play-text@example.com").await;
    // Make one card in the assistant's hand a basic land (the seeded catalog has none).
    let hand = hand_in_the_clear(&app, &code, assistant).await;
    let land = hand[0];
    let row = room_row(&app, &code).await;
    app.state
        .play
        .room_for(&row)
        .edit_in_the_clear(|state| {
            if let Some(card) = state.cards.get_mut(&land) {
                card.def.card_id = Some("basic-island".to_string());
                card.def.name = "Island".to_string();
                let face = &mut card.def.faces[0];
                face.name = "Island".to_string();
                face.type_line = Some("Basic Land — Island".to_string());
                face.oracle_text = Some("({T}: Add {U}.)".to_string());
                face.mana_cost = None;
            }
        })
        .await;

    let table = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    let mine = seat_in(&table, assistant)["hand"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(mine.len(), 7);
    let island = mine.iter().find(|c| c["id"] == land).unwrap();
    assert_eq!(island["name"], "Island");
    assert!(island.get("text").is_none(), "{island}");
    // Every other card: the first copy of each catalog card carries its text, later copies
    // none — and seven cards from a four-card deck repeat.
    let mut texted = std::collections::HashSet::new();
    let mut repeats = 0;
    for card in mine.iter().filter(|c| c["id"] != land) {
        let id = card["card_id"].as_str().unwrap().to_string();
        if texted.insert(id) {
            assert!(card["text"].is_string(), "first copy has text: {card}");
        } else {
            repeats += 1;
            assert!(card.get("text").is_none(), "a later copy has none: {card}");
        }
    }
    assert!(repeats > 0, "{mine:?}");
    assert!(table.get("omitted").is_none(), "{table}");

    // card_text false: no rules text anywhere, the rest of each card kept, and no cut noted.
    let bare = table_of(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "card_text": false }),
        )
        .await,
    );
    assert!(!bare.to_string().contains("\"text\":\"("), "{bare}");
    let mine = seat_in(&bare, assistant)["hand"].as_array().unwrap();
    assert!(mine.iter().all(|c| c.get("text").is_none()), "{bare}");
    assert!(mine.iter().all(|c| c["type_line"].is_string()), "{bare}");
    assert!(bare.get("omitted").is_none(), "{bare}");
    assert_hides_the_hidden(&app, &code, human, &bare).await;
}

#[tokio::test]
async fn a_settling_wait_answers_after_the_quiet_and_its_bound_is_checked() {
    let app = mcp_app().await;
    let (code, _, human, _, _, key) = started_duel(&app, "mcp-play-settle@example.com").await;
    let first = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    let version = first["version"].as_u64().unwrap();

    // Out of range is refused, not clamped.
    let refused = tool_error(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "wait_seconds": 10, "settle_seconds": 16 }),
        )
        .await,
    );
    assert!(refused.contains("between 0 and 15"), "{refused}");

    // The user makes two quick changes: one answer, a quiet second after the last of them.
    let row = room_row(&app, &code).await;
    let live = app.state.play.room_for(&row);
    let play = app.state.play.clone();
    let mover = live.clone();
    tokio::spawn(async move {
        for _ in 0..2 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            play.apply_action(&mover, 0, human as i32, Action::Life { delta: -1 })
                .await
                .expect("the user's life change");
        }
    });
    let started = Instant::now();
    let settled = structured(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "since_version": version, "wait_seconds": 20,
                    "settle_seconds": 1, "detail": "summary" }),
        )
        .await,
    );
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(1300), "{took:?}");
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert_eq!(settled["summary"]["version"].as_u64().unwrap(), version + 2);
    assert_eq!(seat_in(&settled["summary"], human)["life"], 18);
}

#[tokio::test]
async fn a_revealed_library_top_reaches_every_other_seat_and_the_assistant_alike() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) =
        started_duel(&app, "mcp-play-reveal@example.com").await;
    let row = room_row(&app, &code).await;
    let live = app.state.play.room_for(&row);
    // A spectator's socket and the user's own: the assistant's reveal reaches both as a card.
    let (_, _spectator, mut watcher) = app.state.play.register(&live, None);
    let (_, conn, mut rx) = app.state.play.register(&live, Some(human as i32));
    let _ = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    while rx.try_recv().is_ok() {}
    while watcher.try_recv().is_ok() {}

    let state = live.state_in_the_clear().await.unwrap();
    let seat_state = |id: i64| state.seats.iter().find(|s| i64::from(s.id) == id).unwrap();
    let mine = seat_state(assistant).library[0];
    let theirs = seat_state(human).library[0];
    let my_name = state.cards[&mine].def.name.clone();
    let their_name = state.cards[&theirs].def.name.clone();

    let revealed = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "action": { "type": "reveal_top", "n": 1 } }),
        )
        .await,
    );
    let table = &revealed["table"];
    assert_eq!(seat_in(table, assistant)["library_top"][0]["id"], mine);
    assert_eq!(seat_in(table, assistant)["library_top"][0]["name"], my_name);
    assert!(revealed.get("peek").is_none());
    for socket in [&mut rx, &mut watcher] {
        let mut shown = false;
        while let Ok(frame) = socket.try_recv() {
            if let Outbound::Frame(ServerMessage::Patch { patch }) = frame {
                let seat = patch
                    .seats
                    .iter()
                    .find(|s| i64::from(s.id) == assistant)
                    .unwrap();
                assert_eq!(seat.library_top, vec![mine]);
                let card = patch.cards.iter().find(|c| c.id == mine).expect("sent");
                assert!(card.revealed && card.def.is_some());
                shown = true;
            }
        }
        assert!(shown, "the reveal reached the socket");
    }
    let snapshot = live.snapshot_for(Some(human as i32)).await.unwrap();
    assert!(
        snapshot
            .cards
            .iter()
            .any(|c| c.id == mine && c.def.is_some())
    );

    // The user's standing reveal reaches the assistant's table, its summary and nothing more.
    app.state
        .play
        .apply_action(
            &live,
            conn,
            human as i32,
            Action::KeepTopRevealed { on: true },
        )
        .await
        .expect("the user's keep_top_revealed");
    let table = table_of(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    let top = &seat_in(&table, human)["library_top"];
    assert_eq!(top.as_array().unwrap().len(), 1);
    assert_eq!(top[0]["id"], theirs);
    assert_eq!(top[0]["name"], their_name);
    let brief = structured(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "detail": "summary" }),
        )
        .await,
    );
    assert_eq!(
        seat_in(&brief["summary"], human)["library_top"],
        json!([theirs])
    );
    // Its hand is still a count to the assistant.
    assert_eq!(seat_in(&table, human)["hand"], json!([]));
}

#[tokio::test]
async fn move_from_library_mills_through_play_action_with_no_peek() {
    let app = mcp_app().await;
    let (code, _, human, assistant, _, key) = started_duel(&app, "mcp-play-mill@example.com").await;
    let row = room_row(&app, &code).await;
    let live = app.state.play.room_for(&row);
    let state = live.state_in_the_clear().await.unwrap();
    let assistant_seat = state
        .seats
        .iter()
        .find(|s| i64::from(s.id) == assistant)
        .unwrap();
    let top = assistant_seat.library[0];
    let name = state.cards[&top].def.name.clone();
    let version = state.version;

    // A refused shape changes nothing.
    let refused = call(
        &app,
        &key,
        "play_action",
        json!({ "room_code": code, "action": {
            "type": "move_from_library", "n": 1, "zone": "graveyard", "face_down": true
        } }),
    )
    .await;
    assert!(tool_error(&refused).contains("invalid"), "{refused:?}");
    let unchanged = live.state_in_the_clear().await.unwrap();
    assert_eq!(unchanged.cards, state.cards);

    let milled = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "detail": "summary", "action": {
                "type": "move_from_library", "n": 3, "zone": "graveyard", "from": "top"
            } }),
        )
        .await,
    );
    assert!(milled.get("peek").is_none(), "{milled}");
    let summary = &milled["summary"];
    let changed = summary["changed_cards"].as_array().unwrap();
    let card = changed
        .iter()
        .find(|c| c["id"] == top)
        .expect("the milled card");
    assert_eq!(card["zone"], "graveyard");
    assert_eq!(card["name"], name);
    // A one-card library: clamped to the one card there. (The first accepted move also marks
    // the seat present, which logs a line of its own after it.)
    let me = seat_in(summary, assistant)["name"].as_str().unwrap();
    let line = format!("{me} put the top card of their library into their graveyard: {name}");
    assert!(
        summary["log"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["text"] == line.as_str()),
        "{summary}"
    );
    let after = live.state_in_the_clear().await.unwrap();
    let seat = after
        .seats
        .iter()
        .find(|s| i64::from(s.id) == assistant)
        .unwrap();
    assert!(seat.library.is_empty());
    assert_eq!(seat.graveyard[0], top);
    assert!(seat.peeked.is_empty());
    assert!(after.version > version);
    // The user sees it in the assistant's graveyard.
    let snapshot = live.snapshot_for(Some(human as i32)).await.unwrap();
    assert!(
        snapshot
            .cards
            .iter()
            .any(|c| c.id == top && c.zone == crate::play::types::Zone::Graveyard)
    );
}
