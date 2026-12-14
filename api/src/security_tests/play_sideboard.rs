//! Loading the cards that start **outside the deck** into a play seat, for all three sources:
//! a companion (the command zone in every format, public, never a commander) and a sideboard
//! (its own hidden zone) are brought to the table; a maybeboard never is — a stored deck's
//! `is_maybeboard` column decides that before the section's name is read, a pasted list's
//! `Maybeboard` header the same. The cap counts everything a seat brings; a list that is only a
//! sideboard has nothing to play with; the lobby shows `deck_card_count` (the deck proper),
//! `sideboard_count` and `companions` through the one `summary_from`.

use crate::play::types::{MAX_DECK_CARDS, Zone};

use super::harness::*;
use super::mcp_play::{room_row, start, with_seat};

const PW: &str = "correct-horse-battery-staple";
/// The seeded starter precon: sixteen main-deck cards and a three-card `side` board.
const STARTER: &str = "dummy-base-set-starter-dmb";

/// Open a table in `format` as `session`'s user: `(code, seat id, seat token)`.
async fn open(app: &TestApp, session: &str, format: &str) -> (String, i64, String) {
    let (status, _, join) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/tools/mtg/play/rooms",
            session,
            json!({ "format": format }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{join:?}");
    (
        join["room"]["code"].as_str().unwrap().to_string(),
        join["seat"]["id"].as_i64().unwrap(),
        join["seat_token"].as_str().unwrap().to_string(),
    )
}

/// Load `body` into a seat (with the session too, for a `deck` source).
async fn load(
    app: &TestApp,
    code: &str,
    seat: i64,
    token: &str,
    session: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut req = with_seat(
        "POST",
        &format!("/api/tools/mtg/play/rooms/{code}/seats/{seat}/deck"),
        token,
        body,
    );
    if let Some(session) = session {
        req.headers_mut()
            .insert(AUTHORIZATION, format!("Bearer {session}").parse().unwrap());
    }
    let (status, _, body) = send(app, req).await;
    (status, body)
}

/// `n` seeded non-token cards with pairwise **different names**, as `(external id, name)` —
/// the dummy catalog reuses names across sets, and these tests tell cards apart by name.
async fn sample_cards(app: &TestApp, n: usize) -> Vec<(String, String)> {
    let (status, _, body) = send(app, get("/api/games/mtg/cards?page_size=100")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let mut out: Vec<(String, String)> = Vec::new();
    for card in body["data"].as_array().unwrap() {
        let name = card["name"].as_str().unwrap().to_string();
        let token = card["type_line"]
            .as_str()
            .is_some_and(|line| line.contains("Token"));
        if !token && !out.iter().any(|(_, seen)| *seen == name) {
            out.push((card["id"].as_str().unwrap().to_string(), name));
        }
    }
    assert!(out.len() >= n, "only {} distinct names", out.len());
    out.truncate(n);
    out
}

/// A section of `deck_id`, created with the given name and maybeboard flag.
async fn section(app: &TestApp, session: &str, deck_id: i64, name: &str, maybe: bool) -> i64 {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/sections"),
            session,
            json!({ "name": name, "is_maybeboard": maybe }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["id"].as_i64().unwrap()
}

async fn put_card(app: &TestApp, session: &str, deck_id: i64, card: &str, section: i64, n: i64) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            session,
            json!({ "quantity": n, "foil_quantity": 0, "section_id": section }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

/// The lobby's view of one seat, read back through the public room read.
async fn lobby_seat(app: &TestApp, code: &str, seat: i64) -> Value {
    let (status, _, body) = send(app, get(&format!("/api/tools/mtg/play/rooms/{code}"))).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == seat)
        .cloned()
        .expect("seat")
}

#[tokio::test]
async fn an_own_deck_seats_its_companion_and_sideboard_but_never_a_maybeboard() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "sideboard-own@example.com", PW).await;
    let cards = sample_cards(&app, 6).await;

    let (status, _, deck) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            &alice,
            json!({ "name": "Lurrus" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    let deck_id = deck["id"].as_i64().unwrap();
    let section_named = |name: &str| {
        deck["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .map(|s| s["id"].as_i64().unwrap())
            .expect(name)
    };
    let (commander, creatures, maybeboard) = (
        section_named("Commander"),
        section_named("Creatures"),
        section_named("Maybeboard"),
    );
    let companion = section(&app, &alice, deck_id, "Companion", false).await;
    let sideboard = section(&app, &alice, deck_id, "Side board", false).await;
    // A maybeboard that happens to be *called* "Sideboard": the column wins, it stays out.
    let flagged = section(&app, &alice, deck_id, "Sideboard", true).await;
    put_card(&app, &alice, deck_id, &cards[0].0, commander, 1).await;
    put_card(&app, &alice, deck_id, &cards[1].0, creatures, 3).await;
    put_card(&app, &alice, deck_id, &cards[2].0, companion, 1).await;
    put_card(&app, &alice, deck_id, &cards[3].0, sideboard, 2).await;
    put_card(&app, &alice, deck_id, &cards[4].0, flagged, 4).await;
    put_card(&app, &alice, deck_id, &cards[5].0, maybeboard, 5).await;

    // Commander: the commander in the command zone, the companion beside it (not a commander),
    // the sideboard counted apart, both maybeboards nowhere.
    let (code, seat, token) = open(&app, &alice, "commander").await;
    let (status, body) = load(
        &app,
        &code,
        seat,
        &token,
        Some(&alice),
        json!({ "source": "deck", "deck_id": deck_id }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck_card_count"], 4, "the deck proper: {body:?}");
    assert_eq!(body["commanders"], json!([cards[0].1]));
    assert_eq!(body["companions"], json!([cards[2].1]));
    assert_eq!(body["sideboard_count"], 2);
    // The lobby read and the pushed frame share `summary_from`: the same fields there.
    let shown = lobby_seat(&app, &code, seat).await;
    assert_eq!(shown["sideboard_count"], 2);
    assert_eq!(shown["companions"], json!([cards[2].1]));
    assert_eq!(shown["deck_card_count"], 4);

    // Constructed: no command zone for a commander (shuffled in), but the companion still
    // starts in the command zone and the sideboard is still a sideboard.
    let (code, seat, token) = open(&app, &alice, "constructed").await;
    let (status, body) = load(
        &app,
        &code,
        seat,
        &token,
        Some(&alice),
        json!({ "source": "deck", "deck_id": deck_id }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck_card_count"], 4);
    assert_eq!(body["commanders"], json!([]));
    assert_eq!(body["companions"], json!([cards[2].1]));
    assert_eq!(body["sideboard_count"], 2);

    // And at the table: a guest sits down with a precon, the game starts, and the zones are
    // filled from those flags.
    let (status, _, guest) = send(
        &app,
        json_post(
            &format!("/api/tools/mtg/play/rooms/{code}/join"),
            json!({ "name": "Guest" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{guest:?}");
    let (status, body) = load(
        &app,
        &code,
        guest["seat"]["id"].as_i64().unwrap(),
        guest["seat_token"].as_str().unwrap(),
        None,
        json!({ "source": "precon", "slug": STARTER }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    start(&app, &code).await;
    let state = app
        .state
        .play
        .room_for(&room_row(&app, &code).await)
        .state_in_the_clear()
        .await
        .expect("a table");
    let mine = state
        .seats
        .iter()
        .find(|s| i64::from(s.id) == seat)
        .unwrap();
    assert_eq!(mine.sideboard.len(), 2);
    assert_eq!(mine.command.len(), 1, "the companion");
    assert_eq!(mine.library.len() + mine.hand.len(), 4);
    let companion_card = &state.cards[&mine.command[0]];
    assert_eq!(companion_card.def.name, cards[2].1);
    assert!(companion_card.def.is_companion && !companion_card.def.is_commander);
    for id in &mine.sideboard {
        assert_eq!(state.cards[id].zone, Zone::Sideboard);
        assert_eq!(state.cards[id].def.name, cards[3].1);
    }
    for name in [&cards[4].1, &cards[5].1] {
        assert!(
            state
                .cards
                .values()
                .filter(|c| i64::from(c.owner) == seat)
                .all(|c| &c.def.name != name),
            "a maybeboard card reached the table: {name}"
        );
    }
}

#[tokio::test]
async fn a_precons_side_board_is_its_sideboard_and_it_has_no_companion() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "sideboard-precon@example.com", PW).await;
    let (code, seat, token) = open(&app, &access, "constructed").await;
    let (status, body) = load(
        &app,
        &code,
        seat,
        &token,
        None,
        json!({ "source": "precon", "slug": STARTER }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck_card_count"], 16);
    assert_eq!(body["sideboard_count"], 3);
    assert_eq!(body["companions"], json!([]));
}

#[tokio::test]
async fn a_pasted_list_brings_its_companion_and_sideboard_and_drops_its_maybeboard() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "sideboard-text@example.com", PW).await;
    let cards = sample_cards(&app, 5).await;
    let name = |i: usize| cards[i].1.clone();
    let (code, seat, token) = open(&app, &access, "commander").await;

    let list = format!(
        "Commander\n1 {}\n\nMainboard\n2 {}\n\nCompanion\n1 {}\n\nSideboard\n3 {}\n\n\
         Maybeboard\n2 {}\n1 Definitely Not A Real Card\n",
        name(0),
        name(1),
        name(2),
        name(3),
        name(4)
    );
    let (status, body) = load(
        &app,
        &code,
        seat,
        &token,
        None,
        json!({ "source": "text", "text": list }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck_card_count"], 3);
    assert_eq!(body["commanders"], json!([name(0)]));
    assert_eq!(body["companions"], json!([name(2)]));
    assert_eq!(body["sideboard_count"], 3);

    // A sideboard or companion is brought to the table, so an unknown name there fails the
    // load, named — never a silently shorter sideboard.
    for header in ["Sideboard", "Companion"] {
        let list = format!(
            "Mainboard\n2 {}\n\n{header}\n1 Definitely Not A Real Card\n",
            name(0)
        );
        let (status, body) = load(
            &app,
            &code,
            seat,
            &token,
            None,
            json!({ "source": "text", "text": list }),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{header}: {body:?}"
        );
        assert!(
            body["error"]
                .as_str()
                .unwrap_or_default()
                .contains("Definitely Not A Real Card"),
            "{body:?}"
        );
    }

    // A list that is only a sideboard (or only a companion) has nothing to play with.
    for list in [
        format!("Sideboard\n2 {}\n", name(0)),
        format!("Companion\n1 {}\n\nSideboard\n1 {}\n", name(0), name(1)),
    ] {
        let (status, body) = load(
            &app,
            &code,
            seat,
            &token,
            None,
            json!({ "source": "text", "text": list }),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
        assert!(
            body["error"]
                .as_str()
                .unwrap_or_default()
                .contains("no cards to play with"),
            "{body:?}"
        );
    }
}

#[tokio::test]
async fn the_card_cap_counts_everything_a_seat_brings() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "sideboard-cap@example.com", PW).await;
    let cards = sample_cards(&app, 3).await;
    let (code, seat, token) = open(&app, &access, "commander").await;

    // One over, with the sideboard and the companion making up the difference.
    let list = format!(
        "Mainboard\n{} {}\n\nCompanion\n1 {}\n\nSideboard\n2 {}\n",
        MAX_DECK_CARDS - 2,
        cards[0].1,
        cards[1].1,
        cards[2].1
    );
    let (status, body) = load(
        &app,
        &code,
        seat,
        &token,
        None,
        json!({ "source": "text", "text": list }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    let message = body["error"].as_str().unwrap_or_default();
    assert!(
        message.contains(&MAX_DECK_CARDS.to_string())
            && message.contains(&(MAX_DECK_CARDS + 1).to_string()),
        "{body:?}"
    );

    // Exactly the cap loads.
    let list = format!(
        "Mainboard\n{} {}\n\nCompanion\n1 {}\n\nSideboard\n2 {}\n",
        MAX_DECK_CARDS - 3,
        cards[0].1,
        cards[1].1,
        cards[2].1
    );
    let (status, body) = load(
        &app,
        &code,
        seat,
        &token,
        None,
        json!({ "source": "text", "text": list }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck_card_count"], (MAX_DECK_CARDS - 3) as i64);
    assert_eq!(body["sideboard_count"], 2);
}
