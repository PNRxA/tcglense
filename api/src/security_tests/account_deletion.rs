//! Deleting an account (`POST /api/auth/account/delete`): who may ask (a session, with the
//! password typed again), that a refusal deletes nothing, that success ends every credential
//! and removes the account's data and public pages without touching anybody else's, what the
//! online tables do, and the rate limits on the password check.
//!
//! That **every** per-user table is emptied is the schema-driven guard's job
//! (`handlers::account::sweep_tests`); this drives the real router over an account that has one
//! of everything a person can make.

use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, TransactionTrait};

use super::binders::{
    call, create_binder, create_key, id_of, place, sample_card_ids, set_username,
};
use super::card_displays::{PANEL, display_app_with, paired_display};
use super::decks::create_deck;
use super::harness::*;
use super::life_devices::paired_device;
use super::mcp::{API_RESOURCE, status_of, token_for};
use super::mcp_play::{human_loads, open_table, room_row, start};
use super::printers::paired_printer;
use crate::{
    entities::{play_seat, prelude::*, user},
    play::types::RoomStatus,
};

const PW: &str = "correct-horse-battery-staple";
const DELETE: &str = "/api/auth/account/delete";
const ROOMS: &str = "/api/tools/mtg/play/rooms";

fn delete_request(token: &str, password: &str) -> Request<Body> {
    json_with_bearer("POST", DELETE, token, json!({ "password": password }))
}

/// Every device kind and OAuth on, over the seeded catalog.
async fn full_app() -> TestApp {
    let app = display_app_with(true).await;
    crate::catalog::seed_all(&app.state.db).await;
    app
}

async fn user_exists(app: &TestApp, email: &str) -> bool {
    User::find()
        .filter(user::Column::Email.eq(email))
        .count(&app.state.db)
        .await
        .expect("count")
        > 0
}

async fn ok(app: &TestApp, method: &str, uri: &str, token: &str, body: Value) -> Value {
    let (status, out) = call(app, method, uri, token, body).await;
    assert!(status.is_success(), "{method} {uri}: {status} {out:?}");
    out
}

/// One of everything a signed-in person can make.
async fn furnish(app: &TestApp, token: &str, name: &str) -> String {
    let card = sample_card_ids(app, 1).await.remove(0);
    let handle = set_username(app, token, name).await;
    for list in ["collection", "wishlist"] {
        ok(
            app,
            "PUT",
            &format!("/api/{list}/mtg/cards/{card}"),
            token,
            json!({ "quantity": 2, "foil_quantity": 1 }),
        )
        .await;
    }
    ok(
        app,
        "PUT",
        "/api/collection/mtg/visibility",
        token,
        json!({ "public": true }),
    )
    .await;
    let deck = create_deck(app, token, "Doomed").await;
    let (deck, section) = (
        deck["id"].as_i64().expect("deck id"),
        deck["sections"][0]["id"].as_i64().expect("section id"),
    );
    ok(
        app,
        "PUT",
        &format!("/api/decks/mtg/{deck}/cards/{card}"),
        token,
        json!({ "section_id": section, "quantity": 1, "foil_quantity": 0 }),
    )
    .await;
    ok(
        app,
        "POST",
        &format!("/api/decks/mtg/{deck}/snapshots"),
        token,
        json!({}),
    )
    .await;
    let binder = create_binder(app, token, json!({ "name": "Doomed", "linked": false })).await;
    let items = json!([{ "card_id": card, "foil": false }]);
    let (status, body) = place(app, token, id_of(&binder), items, false).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let game = ok(
        app,
        "POST",
        "/api/tools/mtg/life/sessions",
        token,
        json!({ "players": [{ "name": "A" }, { "name": "B" }] }),
    )
    .await;
    assert!(game.is_object());
    ok(
        app,
        "POST",
        "/api/tools/mtg/leagues",
        token,
        json!({ "name": "Doomed", "players": ["A", "B"] }),
    )
    .await;
    ok(
        app,
        "POST",
        "/api/alerts",
        token,
        json!({
            "game": "mtg", "target_kind": "card", "external_id": card,
            "finish": "nonfoil", "direction": "below", "threshold": "5",
        }),
    )
    .await;
    ok(app, "POST", ROOMS, token, json!({ "format": "commander" })).await;
    handle
}

/// How many rows each surface holds, across all accounts.
async fn census(app: &TestApp) -> Vec<(&'static str, u64)> {
    let db = &app.state.db;
    macro_rules! count {
        ($($entity:ident),* $(,)?) => {
            vec![$((stringify!($entity), $entity::find().count(db).await.expect("count"))),*]
        };
    }
    count!(
        CollectionItem,
        WishlistItem,
        CollectionVisibility,
        Deck,
        DeckSection,
        DeckCard,
        DeckSnapshot,
        Binder,
        BinderCard,
        LifeSession,
        LifeSessionPlayer,
        League,
        LeaguePlayer,
        PriceAlert,
        PlayRoom,
        PlaySeat,
        ApiKey,
        OauthGrant,
        OauthToken,
        OauthCode,
        PairedDevice,
        CardDisplayState,
        DevicePairing,
        RefreshToken,
        EmailToken,
        User,
    )
}

#[tokio::test]
async fn only_a_session_may_delete_an_account() {
    let app = full_app().await;
    let (session, _) = register(&app, "kept@example.com", PW).await;
    let (status, headers, _) = send(&app, json_post(DELETE, json!({ "password": PW }))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));

    let key = create_key(&app, &session, "read_write").await;
    let (_, oauth) = token_for(&app, &session, "read write", API_RESOURCE).await;
    for (what, token) in [("api key", &key), ("oauth token", &oauth)] {
        let (status, _, body) = send(&app, delete_request(token, PW)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{what}: {body:?}");
        assert_eq!(body["code"], "session_required", "{what}");
    }
    let (_, printer) = paired_printer(&app, &session, "198.51.100.1").await;
    let (_, counter) = paired_device(&app, &session, "198.51.100.2").await;
    let (_, display) = paired_display(&app, &session, "198.51.100.3").await;
    for token in [&printer, &counter, &display] {
        assert_eq!(
            status_of(&app, delete_request(token, PW)).await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert!(user_exists(&app, "kept@example.com").await);
}

#[tokio::test]
async fn a_wrong_password_deletes_nothing_and_keeps_the_session() {
    let app = full_app().await;
    let (session, refresh) = register(&app, "typo@example.com", PW).await;
    furnish(&app, &session, "typo").await;
    let before = census(&app).await;

    let mut request = delete_request(&session, "not-it-at-all");
    let cookie = format!("tcglense_refresh={refresh}");
    request
        .headers_mut()
        .insert(COOKIE, cookie.parse().expect("header"));
    let (status, headers, body) = send(&app, request).await;
    // 403, never 401: a 401 would make the SPA refresh and submit the password twice.
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body, json!({ "error": "incorrect password" }));
    assert!(headers.get(SET_COOKIE).is_none(), "the cookie is kept");
    // Missing or absurd: refused before any hashing.
    for body in [json!({}), json!({ "password": "x".repeat(2000) })] {
        let (status, _) = call(&app, "POST", DELETE, &session, body).await;
        assert!(status.is_client_error());
    }

    assert_eq!(census(&app).await, before);
    let me = status_of(&app, get_with_bearer("/api/auth/me", &session)).await;
    assert_eq!(me, StatusCode::OK);
    let refreshed = status_of(&app, post_with_cookie("/api/auth/refresh", &refresh)).await;
    assert_eq!(refreshed, StatusCode::OK);
}

#[tokio::test]
async fn deleting_an_account_removes_its_data_and_every_credential() {
    let app = full_app().await;
    let (other, _) = register(&app, "bystander@example.com", PW).await;
    let other_handle = furnish(&app, &other, "bystander").await;
    create_key(&app, &other, "read").await;
    let before = census(&app).await;

    let (session, refresh) = register(&app, "gone@example.com", PW).await;
    let handle = furnish(&app, &session, "leaver").await;
    let profile = format!("/api/u/{handle}");
    assert_eq!(status_of(&app, get(&profile)).await, StatusCode::OK);
    let key = create_key(&app, &session, "read_write").await;
    let (_, oauth) = token_for(&app, &session, "read write", API_RESOURCE).await;
    let (_, printer) = paired_printer(&app, &session, "198.51.100.1").await;
    let (_, counter) = paired_device(&app, &session, "198.51.100.2").await;
    let (_, display) = paired_display(&app, &session, "198.51.100.3").await;
    let printer_poll = || get_with_bearer("/api/printers/device/jobs/next", &printer);
    let counter_list = || get_with_bearer("/api/life-devices/device/games", &counter);
    // The first of these creates the display's state row.
    let display_state = || {
        get_with_bearer(
            &format!("/api/card-displays/device/state?{PANEL}"),
            &display,
        )
    };
    assert!(status_of(&app, display_state()).await.is_success());
    assert!(status_of(&app, printer_poll()).await.is_success());
    assert!(status_of(&app, counter_list()).await.is_success());

    // As a browser sends it: the bearer, and the refresh cookie its path attaches.
    let mut request = delete_request(&session, PW);
    let cookie = format!("tcglense_refresh={refresh}");
    request
        .headers_mut()
        .insert(COOKIE, cookie.parse().expect("header"));
    let (status, headers, body) = send(&app, request).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");
    assert!(refresh_cookie_cleared(&headers));
    assert_eq!(cache_control(&headers), Some("no-store"));

    // Every credential is a plain 401, the refresh cookie and a repeat of the call included.
    for (what, request) in [
        ("jwt", get_with_bearer("/api/auth/me", &session)),
        ("cookie", post_with_cookie("/api/auth/refresh", &refresh)),
        ("api key", get_with_bearer("/api/auth/me", &key)),
        ("oauth", get_with_bearer("/api/auth/me", &oauth)),
        ("printer", printer_poll()),
        ("life counter", counter_list()),
        ("card display", display_state()),
        ("again", delete_request(&session, PW)),
        (
            "login",
            json_post(
                "/api/auth/login",
                json!({ "email": "gone@example.com", "password": PW }),
            ),
        ),
    ] {
        assert_eq!(
            status_of(&app, request).await,
            StatusCode::UNAUTHORIZED,
            "{what}"
        );
    }

    // Nothing of it is left, and the bystander has exactly what it had.
    assert_eq!(census(&app).await, before);
    let (unknown, _, unknown_body) = send(&app, get("/api/u/nobody-0001")).await;
    let (gone, _, gone_body) = send(&app, get(&profile)).await;
    assert_eq!((gone, &gone_body), (unknown, &unknown_body));
    assert_eq!(gone, StatusCode::NOT_FOUND);
    let other_profile = format!("/api/u/{other_handle}");
    assert_eq!(status_of(&app, get(&other_profile)).await, StatusCode::OK);

    // The receipt, with no link in it.
    let emails = delivered_emails(&app).await;
    let receipt = emails
        .iter()
        .find(|e| e.to == "gone@example.com" && e.subject.contains("deleted"))
        .expect("a receipt");
    assert!(!receipt.text.contains("http"));
}

#[tokio::test]
async fn the_address_can_register_again_as_a_different_account() {
    let app = test_app().await;
    let (session, _) = register(&app, "again@example.com", PW).await;
    let (_, _, me) = send(&app, get_with_bearer("/api/auth/me", &session)).await;
    let status = status_of(&app, delete_request(&session, PW)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (fresh, _) = register(&app, "again@example.com", "another-password").await;
    let (_, _, new) = send(&app, get_with_bearer("/api/auth/me", &fresh)).await;
    // Ids are never reused, so the old token (generation 0, like the new account's) can't
    // resolve to it.
    assert_ne!(me["user"]["id"], new["user"]["id"]);
    let old = status_of(&app, get_with_bearer("/api/auth/me", &session)).await;
    assert_eq!(old, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn hosted_tables_close_and_seats_elsewhere_are_given_up() {
    let app = full_app().await;
    let (host, _) = register(&app, "host@example.com", PW).await;
    let (leaver, _) = register(&app, "leaver@example.com", PW).await;
    let (third, _) = register(&app, "third@example.com", PW).await;
    // Take a seat with a deck in it: `(seat, its token)`.
    let sit = async |code: &str, token: &str, name: &str| {
        let uri = format!("{ROOMS}/{code}/join");
        let joined = ok(&app, "POST", &uri, token, json!({ "name": name })).await;
        let seat = joined["seat"]["id"].as_i64().expect("seat");
        human_loads(
            &app,
            code,
            seat,
            joined["seat_token"].as_str().expect("token"),
        )
        .await;
        seat
    };
    let (own, _, _) = open_table(&app, &leaver, 2).await;
    sit(&own, &third, "Third").await;
    let (lobby, _, _) = open_table(&app, &host, 2).await;
    sit(&lobby, &leaver, "Leaver").await;
    // Three at the running game, so it goes on without the leaver.
    let (playing, host_token, host_seat) = open_table(&app, &host, 3).await;
    human_loads(&app, &playing, host_seat, &host_token).await;
    let seat = sit(&playing, &leaver, "Leaver").await;
    sit(&playing, &third, "Third").await;
    start(&app, &playing).await;

    let status = status_of(&app, delete_request(&leaver, PW)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Its own table is gone; the lobby it sat in lost the seat and stays open.
    let own = status_of(&app, get(&format!("{ROOMS}/{own}"))).await;
    assert_eq!(own, StatusCode::NOT_FOUND);
    let (_, _, room) = send(&app, get(&format!("{ROOMS}/{lobby}"))).await;
    assert_eq!(room["seats"].as_array().map(Vec::len), Some(1), "{room:?}");
    // The running game goes on: the leaver conceded, and no row names the account.
    let row = room_row(&app, &playing).await;
    let live = app.state.play.room_for(&row);
    let table = live.state_in_the_clear().await.expect("a table");
    assert_eq!(table.status, RoomStatus::Playing);
    for player in &table.seats {
        assert_eq!(player.out, i64::from(player.id) == seat, "{}", player.name);
    }
    let left = PlaySeat::find()
        .filter(play_seat::Column::RoomId.eq(row.id))
        .count(&app.state.db)
        .await
        .expect("count");
    assert_eq!(left, 2);
}

/// A dropped connection drops the request's future: whatever it was waiting for by then has to
/// finish without it, up to the last thing that follows the commit (the receipt).
#[tokio::test]
async fn a_client_that_hangs_up_does_not_stop_the_deletion_half_way() {
    let app = test_app().await;
    register(&app, "hung-up@example.com", PW).await;
    let user = User::find()
        .filter(user::Column::Email.eq("hung-up@example.com"))
        .one(&app.state.db)
        .await
        .expect("query")
        .expect("user");

    // Hold the pool's only connection, so the deletion is under way but can't get anywhere.
    let busy = app.state.db.begin().await.expect("begin");
    let request = crate::handlers::account::remove(app.state.clone(), user);
    let cut_off = tokio::time::timeout(std::time::Duration::from_millis(20), request).await;
    assert!(cut_off.is_err(), "still waiting when the client hung up");
    busy.rollback().await.expect("rollback");

    let receipt = || {
        let emails = app.mailbox.emails();
        emails.iter().any(|e| e.subject.contains("deleted"))
    };
    for _ in 0..500 {
        if receipt() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(receipt(), "what follows the commit never ran");
    assert!(!user_exists(&app, "hung-up@example.com").await);
}

/// The buckets refill with the clock, so nothing here may take long between the first request
/// that spends a cell and the one that finds none: every spending request is one the route
/// refuses before it hashes a password (the limiters charge it all the same — they run first),
/// and both accounts are registered beforehand.
#[tokio::test]
async fn password_guesses_are_limited_per_account_and_share_logins_budget_per_address() {
    let app = full_app().await; // trusts X-Forwarded-For
    let (session, _) = register(&app, "guessed@example.com", PW).await;
    let (fresh, _) = register(&app, "fresh@example.com", PW).await;
    let attempt = |token: &str, password: &str, ip: &str| {
        let mut request = delete_request(token, password);
        request
            .headers_mut()
            .insert("x-forwarded-for", ip.parse().expect("header"));
        request
    };
    let too_long = "x".repeat(2000);
    // Five a minute for the account, however many addresses they come from.
    for n in 0..5 {
        let request = attempt(&session, &too_long, &format!("203.0.113.{n}"));
        let (status, _, _) = send(&app, request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "guess {n}");
    }
    let (status, headers, _) = send(&app, attempt(&session, PW, "203.0.113.9")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.get("retry-after").is_some());
    // The rest of the account's session is unaffected.
    let me = status_of(&app, get_with_bearer("/api/auth/me", &session)).await;
    assert_eq!(me, StatusCode::OK);

    // Per address it is login's own bucket: ten logins leave none for this route.
    let login = json!({ "email": "guessed@example.com", "password": too_long });
    for _ in 0..10 {
        let request = json_post_from("/api/auth/login", "203.0.113.50", login.clone());
        assert_eq!(
            status_of(&app, request).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    assert_eq!(
        status_of(&app, attempt(&fresh, PW, "203.0.113.50")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert!(user_exists(&app, "guessed@example.com").await);
    assert!(user_exists(&app, "fresh@example.com").await);
}
