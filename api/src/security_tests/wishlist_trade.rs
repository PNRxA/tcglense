//! The trade matcher (`GET /api/wishlist/{game}/trade/{handle}`), driven through the real
//! router over the seeded dummy catalog: both match lists, the suggestion, the finish rule of
//! the two modes, a card matching both ways never entering the suggestion, and the privacy rules — a private friend collection is the unknown handle's
//! one 404, a private friend wish list makes its side `available: false` (and is never read),
//! trading with yourself is a 422, a credential is required and a read-only key may read.

use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::decks::create_key;
use super::harness::*;
use crate::entities::{card, prelude::Card};

const PW: &str = "correct-horse-battery-staple";

/// `n` catalog cards with distinct names (so distinct gameplay identities): their external ids.
async fn distinct_cards(app: &TestApp, n: usize) -> Vec<String> {
    let (_, _, catalog) = send(app, get("/api/games/mtg/cards?page_size=50")).await;
    let mut names = std::collections::HashSet::new();
    let ids: Vec<String> = catalog["data"]
        .as_array()
        .expect("catalog cards")
        .iter()
        .filter(|card| names.insert(card["name"].as_str().expect("name").to_string()))
        .map(|card| card["id"].as_str().expect("id").to_string())
        .take(n)
        .collect();
    assert_eq!(ids.len(), n, "the dummy catalog has {n} distinct names");
    ids
}

/// Pin a printing's regular and foil USD prices (a fixture write straight to the catalog).
async fn set_prices(app: &TestApp, card: &str, usd: Option<&str>, foil: Option<&str>) {
    Card::update_many()
        .col_expr(card::Column::PriceUsd, Expr::value(usd.map(str::to_string)))
        .col_expr(
            card::Column::PriceUsdFoil,
            Expr::value(foil.map(str::to_string)),
        )
        .filter(card::Column::ExternalId.eq(card))
        .exec(&app.state.db)
        .await
        .expect("set prices");
}

async fn put_holding(
    app: &TestApp,
    token: &str,
    surface: &str,
    card: &str,
    regular: i64,
    foil: i64,
) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/{surface}/mtg/cards/{card}"),
            token,
            json!({ "quantity": regular, "foil_quantity": foil }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{surface} {card}: {body:?}");
}

async fn set_username(app: &TestApp, token: &str, name: &str) -> String {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            token,
            json!({ "username": name }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "set username failed: {body:?}");
    body["handle"].as_str().expect("handle").to_string()
}

async fn set_public(app: &TestApp, token: &str, surface: &str, public: bool) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/{surface}/mtg/visibility"),
            token,
            json!({ "public": public }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{surface} visibility: {body:?}");
}

/// A `GET` as the user: `(status, headers, body)`.
async fn trade(app: &TestApp, token: &str, uri: &str) -> (StatusCode, HeaderMap, Value) {
    send(app, get_with_bearer(uri, token)).await
}

/// `(card id, finish, quantity)` per line of a list.
fn lines(list: &Value) -> Vec<(String, String, i64)> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|l| {
            (
                l["card"]["id"].as_str().unwrap().to_string(),
                l["finish"].as_str().unwrap().to_string(),
                l["quantity"].as_i64().unwrap(),
            )
        })
        .collect()
}

fn sorted(mut v: Vec<(String, String, i64)>) -> Vec<(String, String, i64)> {
    v.sort();
    v
}

fn line(card: &str, finish: &str, quantity: i64) -> (String, String, i64) {
    (card.to_string(), finish.to_string(), quantity)
}

#[tokio::test]
async fn trade_matches_both_ways_and_suggests_a_fair_trade() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "trade-alice@example.com", PW).await;
    let (bob, _) = register(&app, "trade-bob@example.com", PW).await;
    let alice_handle = set_username(&app, &alice, "alice").await;
    let bob_handle = set_username(&app, &bob, "bob").await;

    let cards = distinct_cards(&app, 6).await;
    let (dear, near, cheap, unpriced, bulk, secret) = (
        &cards[0], &cards[1], &cards[2], &cards[3], &cards[4], &cards[5],
    );
    set_prices(&app, dear, Some("10.00"), None).await;
    set_prices(&app, near, Some("9.50"), None).await;
    set_prices(&app, cheap, Some("3.00"), None).await;
    set_prices(&app, unpriced, None, None).await;
    set_prices(&app, bulk, Some("1.00"), None).await;
    set_prices(&app, secret, Some("4.00"), None).await;

    // Alice wants `dear`, `unpriced` and two `bulk`; Bob holds 3 `dear`, the `unpriced` one,
    // one `bulk` — and `secret`, which Alice doesn't want.
    for (card, n) in [(dear, 1), (unpriced, 1), (bulk, 2)] {
        put_holding(&app, &alice, "wishlist", card, n, 0).await;
    }
    for (card, n) in [(dear, 3), (unpriced, 1), (bulk, 1), (secret, 1)] {
        put_holding(&app, &bob, "collection", card, n, 0).await;
    }
    // Bob wants `near` and two `cheap`; Alice holds one of each.
    for (card, n) in [(near, 1), (cheap, 2)] {
        put_holding(&app, &bob, "wishlist", card, n, 0).await;
        put_holding(&app, &alice, "collection", card, 1, 0).await;
    }
    set_public(&app, &bob, "collection", true).await;

    let uri = format!("/api/wishlist/mtg/trade/{bob_handle}");

    // Bob's wish list is private: that side is unavailable — not an empty match — and
    // nothing of it is on the wire; with one side empty there is no suggestion.
    let (status, headers, body) = trade(&app, &alice, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(body["handle"], bob_handle.as_str());
    assert_eq!(body["mode"], "card");
    assert_eq!(body["receive"]["available"], true);
    assert_eq!(body["give"]["available"], false);
    assert_eq!(body["give"]["data"], json!([]));
    assert_eq!(body["give"]["totals"]["lines"], 0);
    assert!(body["suggestion"].is_null());
    let raw = body.to_string();
    for private in [near, cheap] {
        assert!(!raw.contains(private.as_str()), "{private} leaked: {raw}");
    }
    assert!(
        !raw.contains(secret.as_str()),
        "an unwanted holding is never listed"
    );
    assert_eq!(
        sorted(lines(&body["receive"]["data"])),
        sorted(vec![
            line(dear, "regular", 1),
            line(unpriced, "regular", 1),
            line(bulk, "regular", 1),
        ])
    );
    assert_eq!(
        body["receive"]["totals"],
        json!({
            "lines": 3, "copies": 3, "value_usd": "11.00", "unpriced_lines": 1,
            "unpriced_copies": 1, "truncated": false
        })
    );
    let dear_line = body["receive"]["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["card"]["id"] == dear.as_str())
        .unwrap();
    assert_eq!(
        (
            &dear_line["held"],
            &dear_line["wanted"],
            &dear_line["unit_usd"],
            &dear_line["total_usd"]
        ),
        (&json!(3), &json!(1), &json!("10.00"), &json!("10.00"))
    );
    let unpriced_line = body["receive"]["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["card"]["id"] == unpriced.as_str())
        .unwrap();
    assert!(
        unpriced_line["unit_usd"].is_null(),
        "unpriced is null, never 0.00"
    );
    assert!(unpriced_line["total_usd"].is_null());

    // Bob makes his wish list public: the other side answers, and a fair trade is suggested.
    set_public(&app, &bob, "wishlist", true).await;
    let (status, _, body) = trade(&app, &alice, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["give"]["available"], true);
    assert_eq!(
        sorted(lines(&body["give"]["data"])),
        sorted(vec![line(near, "regular", 1), line(cheap, "regular", 1)])
    );
    assert_eq!(body["give"]["totals"]["value_usd"], "12.50");
    // Receive {10.00, 1.00}, give {9.50, 3.00}: $10.00 for $9.50 is the most value within
    // the $1.00 tolerance; the unpriced card is never in it.
    let s = &body["suggestion"];
    assert_eq!(lines(&s["receive"]["data"]), [line(dear, "regular", 1)]);
    assert_eq!(lines(&s["give"]["data"]), [line(near, "regular", 1)]);
    assert_eq!(s["receive"]["total_usd"], "10.00");
    assert_eq!(s["give"]["total_usd"], "9.50");
    assert_eq!(s["difference_usd"], "0.50");
    assert_eq!(s["favours"], "you");
    assert_eq!(s["balanced"], true);
    assert_eq!(s["tolerance_usd"], "1.00");
    assert_eq!(s["resolution_cents"], 1);
    assert_eq!(s["receive"]["capped"], false);

    // Bob's view of the same trade is the mirror image.
    set_public(&app, &alice, "collection", true).await;
    let (status, _, mirror) = trade(
        &app,
        &bob,
        &format!("/api/wishlist/mtg/trade/{alice_handle}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{mirror:?}");
    // Alice's wish list is private: Bob's give side (her wants) is unavailable.
    assert_eq!(mirror["give"]["available"], false);
    assert_eq!(
        sorted(lines(&mirror["receive"]["data"])),
        sorted(vec![line(near, "regular", 1), line(cheap, "regular", 1)])
    );
}

#[tokio::test]
async fn printing_mode_needs_the_exact_printing_and_finish() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "trade-mode-a@example.com", PW).await;
    let (bob, _) = register(&app, "trade-mode-b@example.com", PW).await;
    let bob_handle = set_username(&app, &bob, "bobmode").await;
    let (status, _, printings) = send(
        &app,
        get("/api/games/mtg/cards?name=Dummy%20Reprinted%20Relic&page_size=10"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let printings = printings["data"].as_array().expect("printings");
    assert_eq!(printings.len(), 2, "expected a reprint pair");
    let first = printings[0]["id"].as_str().unwrap().to_string();
    let second = printings[1]["id"].as_str().unwrap().to_string();
    set_prices(&app, &first, Some("2.00"), Some("8.00")).await;
    set_prices(&app, &second, Some("1.00"), Some("5.00")).await;

    // Alice wants one foil of the first printing; Bob holds a regular of it and a foil of the
    // second.
    put_holding(&app, &alice, "wishlist", &first, 0, 1).await;
    put_holding(&app, &bob, "collection", &first, 1, 0).await;
    put_holding(&app, &bob, "collection", &second, 0, 1).await;
    set_public(&app, &bob, "collection", true).await;

    // Card mode: any printing, either finish — Bob's cheapest priced copy goes first.
    let uri = format!("/api/wishlist/mtg/trade/{bob_handle}");
    let (status, _, body) = trade(&app, &alice, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        lines(&body["receive"]["data"]),
        [line(&first, "regular", 1)]
    );
    assert_eq!(body["receive"]["data"][0]["unit_usd"], "2.00");
    assert_eq!(body["receive"]["data"][0]["wanted"], 1);

    // Printing mode: only a foil of the first printing would do, and Bob has none.
    let (status, _, body) = trade(&app, &alice, &format!("{uri}?mode=printing")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["mode"], "printing");
    assert_eq!(body["receive"]["data"], json!([]));
    assert!(body["receive"]["totals"]["value_usd"].is_null());

    // Once Bob holds that foil, it matches at the foil price.
    put_holding(&app, &bob, "collection", &first, 1, 2).await;
    let (_, _, body) = trade(&app, &alice, &format!("{uri}?mode=printing")).await;
    assert_eq!(lines(&body["receive"]["data"]), [line(&first, "foil", 1)]);
    assert_eq!(body["receive"]["data"][0]["unit_usd"], "8.00");
    assert_eq!(body["receive"]["data"][0]["held"], 2);
    // Card mode now prefers the exact printing and finish Alice listed.
    let (_, _, body) = trade(&app, &alice, &uri).await;
    assert_eq!(lines(&body["receive"]["data"]), [line(&first, "foil", 1)]);

    let (status, _, _) = trade(&app, &alice, &format!("{uri}?mode=oracle")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_card_on_both_wish_lists_and_in_both_collections_is_never_suggested() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "trade-both-a@example.com", PW).await;
    let (bob, _) = register(&app, "trade-both-b@example.com", PW).await;
    let bob_handle = set_username(&app, &bob, "bobboth").await;
    let cards = distinct_cards(&app, 3).await;
    let (shared, mine, theirs) = (&cards[0], &cards[1], &cards[2]);
    for card in [shared, mine, theirs] {
        set_prices(&app, card, Some("5.00"), Some("5.00")).await;
    }
    // We both want `shared` and both hold it; Alice also wants `mine` (Bob holds it) and Bob
    // `theirs` (Alice holds it). Picking `shared` both ways would "trade" $10 for $10.
    for (who, card) in [(&alice, mine), (&bob, theirs)] {
        put_holding(&app, who, "wishlist", card, 1, 0).await;
    }
    for (who, card) in [(&bob, mine), (&alice, theirs)] {
        put_holding(&app, who, "collection", card, 1, 0).await;
    }
    for who in [&alice, &bob] {
        put_holding(&app, who, "wishlist", shared, 1, 0).await;
        put_holding(&app, who, "collection", shared, 1, 0).await;
    }
    set_public(&app, &bob, "collection", true).await;
    set_public(&app, &bob, "wishlist", true).await;
    let uri = format!("/api/wishlist/mtg/trade/{bob_handle}");

    let picked = |s: &Value, side: &str| -> Vec<String> {
        lines(&s[side]["data"]).into_iter().map(|l| l.0).collect()
    };
    for mode in ["card", "printing"] {
        let (status, _, body) = trade(&app, &alice, &format!("{uri}?mode={mode}")).await;
        assert_eq!(status, StatusCode::OK, "{mode}: {body:?}");
        // The match lists still carry `shared` both ways — they are true matches.
        assert_eq!(
            sorted(lines(&body["receive"]["data"])),
            sorted(vec![line(shared, "regular", 1), line(mine, "regular", 1)]),
            "{mode}"
        );
        assert_eq!(
            sorted(lines(&body["give"]["data"])),
            sorted(vec![line(shared, "regular", 1), line(theirs, "regular", 1)]),
            "{mode}"
        );
        // The suggestion never swaps it: one-for-one on the other two.
        let s = &body["suggestion"];
        assert_eq!(picked(s, "receive"), [mine.clone()], "{mode}");
        assert_eq!(picked(s, "give"), [theirs.clone()], "{mode}");
        assert_eq!(s["receive"]["total_usd"], "5.00");
        assert_eq!(body["both_ways_left_out"], 1, "{mode}");
    }

    // Printing mode: the regular for the foil of the same printing is a real trade, so it
    // may be suggested; card mode still calls it the same card both ways.
    put_holding(&app, &alice, "wishlist", shared, 0, 1).await;
    put_holding(&app, &bob, "collection", shared, 0, 1).await;
    put_holding(&app, &alice, "wishlist", mine, 0, 0).await;
    put_holding(&app, &bob, "wishlist", theirs, 0, 0).await;
    let (_, _, body) = trade(&app, &alice, &format!("{uri}?mode=printing")).await;
    assert_eq!(body["both_ways_left_out"], 0, "{body:?}");
    let s = &body["suggestion"];
    assert_eq!(lines(&s["receive"]["data"]), [line(shared, "foil", 1)]);
    assert_eq!(lines(&s["give"]["data"]), [line(shared, "regular", 1)]);
    // Card mode: only the no-op is left on either side, so there is no suggestion at all.
    let (_, _, body) = trade(&app, &alice, &uri).await;
    assert_eq!(body["receive"]["totals"]["lines"], 1, "{body:?}");
    assert_eq!(body["give"]["totals"]["lines"], 1);
    assert!(body["suggestion"].is_null(), "{body:?}");
    assert_eq!(body["both_ways_left_out"], 1);
}

#[tokio::test]
async fn a_private_collection_is_an_unknown_handle_and_self_is_refused() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "trade-priv-a@example.com", PW).await;
    let (bob, _) = register(&app, "trade-priv-b@example.com", PW).await;
    let alice_handle = set_username(&app, &alice, "alicepriv").await;
    let bob_handle = set_username(&app, &bob, "bobpriv").await;
    let cards = distinct_cards(&app, 1).await;
    put_holding(&app, &alice, "wishlist", &cards[0], 1, 0).await;
    put_holding(&app, &bob, "collection", &cards[0], 1, 0).await;
    // A public wish list doesn't open a private collection.
    set_public(&app, &bob, "wishlist", true).await;

    let (status, headers, private) = trade(
        &app,
        &alice,
        &format!("/api/wishlist/mtg/trade/{bob_handle}"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{private:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    let (status, _, unknown) = trade(&app, &alice, "/api/wishlist/mtg/trade/nobody-9999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, garbage) =
        trade(&app, &alice, "/api/wishlist/mtg/trade/not%20a%20handle").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        private, unknown,
        "a private collection reads exactly as an unknown handle"
    );
    assert_eq!(private, garbage);
    assert_eq!(private["error"], "collection not found");

    // Yourself: 422, public collection or not.
    let self_uri = format!("/api/wishlist/mtg/trade/{alice_handle}");
    let (status, _, _) = trade(&app, &alice, &self_uri).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    set_public(&app, &alice, "collection", true).await;
    let (status, _, _) = trade(&app, &alice, &self_uri).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // An unknown game is the game routes' 404.
    set_public(&app, &bob, "collection", true).await;
    let (status, _, _) = trade(
        &app,
        &alice,
        &format!("/api/wishlist/nope/trade/{bob_handle}"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn trade_needs_a_credential_and_a_read_only_key_may_read() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "trade-auth-a@example.com", PW).await;
    let (bob, _) = register(&app, "trade-auth-b@example.com", PW).await;
    let bob_handle = set_username(&app, &bob, "bobauth").await;
    set_public(&app, &bob, "collection", true).await;
    let uri = format!("/api/wishlist/mtg/trade/{bob_handle}");

    let (status, headers, _) = send(&app, get(&uri)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));

    let read_only = create_key(&app, &alice, "read").await;
    let (status, _, body) = trade(&app, &read_only, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["receive"]["data"], json!([]));
    assert!(body["suggestion"].is_null());

    // The per-user Analytics class: shared with the wish-list breakdown.
    let mut passed = 1;
    loop {
        let (status, _, _) = trade(&app, &alice, &uri).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
        assert_eq!(status, StatusCode::OK);
        passed += 1;
        assert!(passed < 40, "the Analytics class never limited the route");
    }
    assert!((30..=32).contains(&passed), "{passed}");
    let (status, _, _) = trade(&app, &alice, "/api/wishlist/mtg/breakdown").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let (status, _, _) = trade(&app, &alice, "/api/wishlist/mtg").await;
    assert_eq!(status, StatusCode::OK);
}
