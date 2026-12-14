//! The MCP play tools and the cards that start **outside the deck**: the assistant's own
//! sideboard is listed to it with the ids `move_card` takes, every other seat's sideboard is a
//! count and nothing more — in the full table, in the `detail: "summary"` answers, and in a
//! move's own patch — and the user's deck in play (sideboard included) stays sealed.

use super::harness::*;
use super::mcp::{call, mcp_app, structured, tool_error, user_with_key};
use super::mcp_play::{open_table, room_row, start};
use crate::mcp::seal::IN_PLAY;
use crate::play::types::{Action, Zone};

/// The seeded starter precon the assistant plays: sixteen main-deck cards (base set 2–9) and
/// three in its `side` board (base set 10).
const STARTER: &str = "dummy-base-set-starter-dmb";
const USER_MAIN: &str = "dummy-dmu-0003";
/// The user's sideboard card: base set 1, whose name is on no card of the starter — so the
/// name turning up in the assistant's answers could only be a leak.
const USER_SIDE: &str = "dummy-dmb-0001";

/// Every number a JSON answer carries under an `"id"` key, anywhere.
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

fn seat_in(table: &Value, seat_id: i64) -> &Value {
    table["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat_id"] == seat_id)
        .expect("seat")
}

fn seat_of_in(state: &crate::play::types::RoomState, id: i64) -> &crate::play::types::SeatState {
    state.seats.iter().find(|s| i64::from(s.id) == id).unwrap()
}

/// Nothing of the user's sideboard — its ids, its card's name — anywhere in `answer`.
fn assert_no_user_sideboard(answer: &Value, ids: &[u32], name: &str, what: &str) {
    let mut seen = Vec::new();
    ids_in(answer, &mut seen);
    for id in ids {
        assert!(
            !seen.contains(&u64::from(*id)),
            "{what}: sideboard id {id} leaked"
        );
    }
    assert!(!answer.to_string().contains(name), "{what}: {name} leaked");
}

#[tokio::test]
async fn the_assistant_lists_its_own_sideboard_and_only_counts_the_users() {
    let app = mcp_app().await;
    let (session, key) = user_with_key(&app, "mcp-play-sideboard@example.com", "read_write").await;

    // The user's own deck: a main deck and a two-card sideboard.
    let created = structured(
        &call(
            &app,
            &key,
            "create_deck",
            json!({ "name": "With a sideboard", "format": "Modern" }),
        )
        .await,
    );
    let deck_id = created["deck"]["deck_id"].as_i64().unwrap();
    structured(
        &call(
            &app,
            &key,
            "add_deck_cards",
            json!({ "deck_id": deck_id, "items": [
                { "card_id": USER_MAIN, "quantity": 10 },
                { "card_id": USER_SIDE, "quantity": 2, "section": "Sideboard" },
            ] }),
        )
        .await,
    );

    let (code, token, human) = open_table(&app, &session, 2).await;
    let request = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/tools/mtg/play/rooms/{code}/seats/{human}/deck"
        ))
        .header("x-play-seat", &token)
        .header(AUTHORIZATION, format!("Bearer {session}"))
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "source": "deck", "deck_id": deck_id }).to_string(),
        ))
        .unwrap();
    let (status, _, body) = send(&app, request).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck_card_count"], 10);
    assert_eq!(body["sideboard_count"], 2);

    // The assistant sits down with the starter: its load answers its sideboard's count.
    let joined =
        structured(&call(&app, &key, "join_play_room", json!({ "room_code": code })).await);
    let assistant = joined["room"]["your_seat_id"].as_i64().unwrap();
    let loaded = structured(
        &call(
            &app,
            &key,
            "load_play_deck",
            json!({ "room_code": code, "precon": STARTER }),
        )
        .await,
    );
    assert_eq!(loaded["seat"]["deck_card_count"], 16, "{loaded:?}");
    assert_eq!(loaded["seat"]["sideboard_count"], 3, "{loaded:?}");
    // The lobby shows the user's sideboard as a count too (public, as the lobby tile is).
    let lobby = structured(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await);
    let user_tile = lobby["lobby"]["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["seat_id"] == human)
        .unwrap()
        .clone();
    assert_eq!(user_tile["sideboard_count"], 2, "{lobby:?}");

    // The user's deck — sideboard and all — is sealed while the assistant sits here.
    let refused = tool_error(&call(&app, &key, "get_deck", json!({ "deck_id": deck_id })).await);
    assert!(refused.contains(IN_PLAY), "{refused}");

    start(&app, &code).await;
    let row = room_row(&app, &code).await;
    let live = app.state.play.room_for(&row);
    let state = live.state_in_the_clear().await.expect("a table");
    let seat_of = |id: i64| state.seats.iter().find(|s| i64::from(s.id) == id).unwrap();
    let user_sideboard: Vec<u32> = seat_of(human).sideboard.clone();
    let own_sideboard: Vec<u32> = seat_of(assistant).sideboard.clone();
    assert_eq!(user_sideboard.len(), 2);
    assert_eq!(own_sideboard.len(), 3);
    let side_name = state.cards[&user_sideboard[0]].def.name.clone();

    // The full table: its own sideboard listed with ids; the user's only counted.
    let table = structured(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await)
        ["table"]
        .clone();
    let mine = seat_in(&table, assistant);
    assert_eq!(mine["sideboard_count"], 3);
    let listed: Vec<u64> = mine["sideboard"]
        .as_array()
        .expect("its own sideboard")
        .iter()
        .map(|c| c["id"].as_u64().unwrap())
        .collect();
    assert_eq!(
        listed,
        own_sideboard
            .iter()
            .map(|id| u64::from(*id))
            .collect::<Vec<_>>()
    );
    assert!(mine["sideboard"][0]["name"].is_string());
    let theirs = seat_in(&table, human);
    assert_eq!(theirs["sideboard_count"], 2);
    assert!(theirs.get("sideboard").is_none(), "{theirs:?}");
    assert_no_user_sideboard(&table, &user_sideboard, &side_name, "table");

    // The summary: counts for everyone.
    let summary = structured(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "detail": "summary" }),
        )
        .await,
    )["summary"]
        .clone();
    assert_eq!(seat_in(&summary, human)["sideboard_count"], 2);
    assert_eq!(seat_in(&summary, assistant)["sideboard_count"], 3);
    assert_no_user_sideboard(&summary, &user_sideboard, &side_name, "summary");

    // The user wishes a card out of their sideboard into their hand (their socket's move):
    // the assistant's next reads say only that a card moved and the count dropped.
    let version = state.version;
    app.state
        .play
        .apply_for_caller(
            &live,
            human as i32,
            Action::MoveCard {
                card: user_sideboard[0],
                zone: Zone::Hand,
                placement: None,
                x: None,
                y: None,
                face_down: None,
                face: None,
            },
        )
        .await
        .expect("the user's move");
    let summary = structured(
        &call(
            &app,
            &key,
            "get_play_table",
            json!({ "room_code": code, "detail": "summary", "since_version": version }),
        )
        .await,
    )["summary"]
        .clone();
    assert_eq!(seat_in(&summary, human)["sideboard_count"], 1);
    assert_no_user_sideboard(
        &summary,
        &user_sideboard,
        &side_name,
        "summary after a wish",
    );
    assert!(
        summary.to_string().contains("moved a card to the hand"),
        "{summary:?}"
    );
    let table = structured(&call(&app, &key, "get_play_table", json!({ "room_code": code })).await)
        ["table"]
        .clone();
    assert_no_user_sideboard(&table, &user_sideboard, &side_name, "table after a wish");

    // The assistant wishes one of its own: the move's summary shows it the card in its hand…
    let wished = own_sideboard[0];
    let moved = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({
                "room_code": code,
                "detail": "summary",
                "action": { "type": "move_card", "card": wished, "zone": "hand" },
            }),
        )
        .await,
    )["summary"]
        .clone();
    let changed = moved["changed_cards"].as_array().unwrap();
    assert!(
        changed
            .iter()
            .any(|c| c["id"] == wished && c["zone"] == "hand"),
        "{moved:?}"
    );
    assert_eq!(seat_in(&moved, assistant)["sideboard_count"], 2);
    assert_no_user_sideboard(&moved, &user_sideboard, &side_name, "a move's summary");
    // …and puts it back: it is still its own to see, in its sideboard.
    let moved = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({
                "room_code": code,
                "detail": "summary",
                "action": { "type": "move_card", "card": wished, "zone": "sideboard" },
            }),
        )
        .await,
    )["summary"]
        .clone();
    assert!(
        moved["changed_cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == wished && c["zone"] == "sideboard"),
        "{moved:?}"
    );

    // The user's sideboard ids answer the assistant exactly like a made-up id.
    for card in [user_sideboard[1], 4_000_000_001] {
        let refused = tool_error(
            &call(
                &app,
                &key,
                "play_action",
                json!({
                    "room_code": code,
                    "action": { "type": "move_card", "card": card, "zone": "hand" },
                }),
            )
            .await,
        );
        assert!(refused.contains("no_such_card"), "{refused}");
    }

    // A batch carries sideboard moves both ways: two of its own out to its hand in one call…
    let pair = [own_sideboard[1], own_sideboard[2]];
    let to = |zone: &str| {
        pair.iter()
            .map(|card| json!({ "type": "move_card", "card": card, "zone": zone }))
            .collect::<Vec<_>>()
    };
    let out = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "detail": "summary", "actions": to("hand") }),
        )
        .await,
    );
    assert_eq!(out["applied"], 2, "{out:?}");
    assert!(out.get("refused").is_none(), "{out:?}");
    let summary = &out["summary"];
    for card in pair {
        assert!(
            summary["changed_cards"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["id"] == card && c["zone"] == "hand"),
            "{summary:?}"
        );
    }
    assert_eq!(seat_in(summary, assistant)["sideboard_count"], 1);
    assert_no_user_sideboard(&out, &user_sideboard, &side_name, "a batch's summary");
    // …and both back in another, the full table listing them in its sideboard again.
    let back = structured(
        &call(
            &app,
            &key,
            "play_action",
            json!({ "room_code": code, "actions": to("sideboard") }),
        )
        .await,
    );
    assert_eq!(back["applied"], 2, "{back:?}");
    let mine = seat_in(&back["table"], assistant);
    assert_eq!(mine["sideboard_count"], 3);
    let listed: Vec<u64> = mine["sideboard"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_u64().unwrap())
        .collect();
    assert!(pair.iter().all(|card| listed.contains(&u64::from(*card))));
    assert_no_user_sideboard(&back, &user_sideboard, &side_name, "a batch's table");

    // A batch naming the user's sideboard card answers exactly like one naming a made-up id.
    // As its first move: the same error, and nothing changes (not even the version).
    let versions = || async { live.state_in_the_clear().await.unwrap().version };
    let first_refused = |card: u32| {
        let (app, key, code) = (&app, &key, &code);
        async move {
            tool_error(
                &call(
                    app,
                    key,
                    "play_action",
                    json!({
                        "room_code": code,
                        "actions": [
                            { "type": "move_card", "card": card, "zone": "hand" },
                            { "type": "draw", "n": 1 },
                        ],
                    }),
                )
                .await,
            )
        }
    };
    let before = versions().await;
    let foreign = first_refused(user_sideboard[1]).await;
    assert_eq!(versions().await, before, "nothing applied");
    let made_up = first_refused(4_000_000_001).await;
    assert_eq!(versions().await, before, "nothing applied");
    assert_eq!(foreign, made_up);
    assert!(foreign.contains("no_such_card"), "{foreign}");
    assert!(foreign.contains("nothing was changed"), "{foreign}");
    // Later in a batch: the moves before it stand, the batch stops there, and the answer —
    // `applied`, `refused` and all — is the made-up id's, with no trace of the user's card.
    let stopped = |card: u32| {
        let (app, key, code) = (&app, &key, &code);
        async move {
            structured(
                &call(
                    app,
                    key,
                    "play_action",
                    json!({
                        "room_code": code,
                        "detail": "summary",
                        "actions": [
                            { "type": "chat", "text": "one moment" },
                            { "type": "move_card", "card": card, "zone": "hand" },
                            { "type": "draw", "n": 1 },
                        ],
                    }),
                )
                .await,
            )
        }
    };
    let hand_before = live.state_in_the_clear().await.unwrap();
    let hand_len = |state: &crate::play::types::RoomState| {
        state
            .seats
            .iter()
            .find(|s| i64::from(s.id) == assistant)
            .unwrap()
            .hand
            .len()
    };
    let hand_count = hand_len(&hand_before);
    let foreign = stopped(user_sideboard[1]).await;
    let made_up = stopped(4_000_000_001).await;
    for answer in [&foreign, &made_up] {
        assert_eq!(answer["applied"], 1, "{answer:?}");
        assert_eq!(answer["refused"]["index"], 1, "{answer:?}");
        assert!(
            answer["summary"].get("changed_cards").is_none()
                || answer["summary"]["changed_cards"]
                    .as_array()
                    .is_some_and(|c| c.is_empty()),
            "a chat changes no card: {answer:?}"
        );
    }
    assert_eq!(foreign["refused"], made_up["refused"]);
    assert_no_user_sideboard(&foreign, &user_sideboard, &side_name, "a stopped batch");
    let after = live.state_in_the_clear().await.unwrap();
    // Each call made its chat (and a presence mark) — the draws after the refusal never ran,
    // and the user's sideboard card stayed where it was.
    assert_eq!(hand_len(&after), hand_count, "the draw never ran");
    assert_eq!(seat_of_in(&after, human).sideboard, [user_sideboard[1]]);

    // The user's own view: the assistant's sideboard is a count, no card of it.
    let users = live.snapshot_for(Some(human as i32)).await.unwrap();
    let assistant_seat = users
        .seats
        .iter()
        .find(|s| i64::from(s.id) == assistant)
        .unwrap();
    assert_eq!(assistant_seat.sideboard_count, 3);
    assert!(assistant_seat.sideboard.is_empty());
    assert!(users.cards.iter().all(|c| !own_sideboard.contains(&c.id)));
}
