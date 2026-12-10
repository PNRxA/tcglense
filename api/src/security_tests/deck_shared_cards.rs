//! Cards shared across decks (issue #762, part 1), driven through the real router over the
//! seeded dummy catalog: `GET /api/decks/{game}/shared-cards` (held cards two or more chosen
//! decks run in more copies than are held — scope by every deck, `deck_ids` or `folder_id`;
//! maybeboards skipped, sideboards counted; ownership by identity, any printing and finish;
//! cross-user isolation; the 404s and 422s; the Analytics rate class) and the needed list's
//! `demand=max` mode beside the default `sum`, on the list and the buy list, scoped and not.

use super::decks::{add_deck_card, add_section, create_deck, create_key, own_card};
use super::harness::*;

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

/// A new deck: `(id, its first section's id, its maybeboard section's id)`.
async fn deck(app: &TestApp, token: &str, name: &str) -> (i64, i64, i64) {
    let deck = create_deck(app, token, name).await;
    let sections = deck["sections"].as_array().expect("sections");
    let maybeboard = sections
        .iter()
        .find(|s| s["is_maybeboard"] == true)
        .expect("a seeded maybeboard");
    (
        deck["id"].as_i64().expect("deck id"),
        sections[0]["id"].as_i64().expect("section id"),
        maybeboard["id"].as_i64().expect("maybeboard id"),
    )
}

/// A `GET` as the user: `(status, body)`.
async fn read(app: &TestApp, token: &str, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(app, get_with_bearer(uri, token)).await;
    (status, body)
}

/// The shared-cards entry whose representative is `card`, if listed.
fn entry<'a>(body: &'a Value, card: &str) -> Option<&'a Value> {
    body["data"]
        .as_array()
        .expect("data array")
        .iter()
        .find(|entry| entry["card"]["id"] == card)
}

/// `(deck id, quantity)` per contending deck of an entry.
fn contenders(entry: &Value) -> Vec<(i64, i64)> {
    entry["decks"]
        .as_array()
        .expect("decks")
        .iter()
        .map(|d| (d["id"].as_i64().unwrap(), d["quantity"].as_i64().unwrap()))
        .collect()
}

// ---------- shared-cards ----------

#[tokio::test]
async fn shared_cards_lists_held_cards_the_decks_contend_for() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "shared@example.com", PW).await;
    let cards = distinct_cards(&app, 5).await;
    let (contended, unowned, solo, covered, considered) =
        (&cards[0], &cards[1], &cards[2], &cards[3], &cards[4]);

    let (a, a_main, a_maybe) = deck(&app, &access, "Alpha").await;
    let (b, b_main, b_maybe) = deck(&app, &access, "Bravo").await;
    let (c, _, _) = deck(&app, &access, "Charlie").await;
    let c_side = add_section(&app, &access, c, "Sideboard").await;

    // `contended`: one in A's deck proper, one in B's, one in C's sideboard (sideboards
    // count), and one in A's maybeboard (never counts). One held.
    add_deck_card(&app, &access, a, a_main, contended, 1).await;
    add_deck_card(&app, &access, b, b_main, contended, 1).await;
    add_deck_card(&app, &access, c, c_side, contended, 1).await;
    add_deck_card(&app, &access, a, a_maybe, contended, 1).await;
    own_card(&app, &access, contended, 1).await;
    // `unowned`: two decks, none held — a purchase, not a contention.
    add_deck_card(&app, &access, a, a_main, unowned, 1).await;
    add_deck_card(&app, &access, b, b_main, unowned, 1).await;
    // `solo`: one deck wants more than is held — short, not contended.
    add_deck_card(&app, &access, a, a_main, solo, 3).await;
    own_card(&app, &access, solo, 1).await;
    // `covered`: two decks, enough held.
    add_deck_card(&app, &access, a, a_main, covered, 1).await;
    add_deck_card(&app, &access, b, b_main, covered, 1).await;
    own_card(&app, &access, covered, 2).await;
    // `considered`: held once, in one deck proper and another's maybeboard only.
    add_deck_card(&app, &access, a, a_main, considered, 1).await;
    add_deck_card(&app, &access, b, b_maybe, considered, 1).await;
    own_card(&app, &access, considered, 1).await;

    let (status, headers, body) = send(
        &app,
        get_with_bearer("/api/decks/mtg/shared-cards", &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(body["deck_count"], 3);
    assert!(body["folder"].is_null());
    assert_eq!(body["data"].as_array().unwrap().len(), 1, "{body:?}");
    let shared = entry(&body, contended).expect("the contended card");
    assert_eq!(
        (&shared["owned"], &shared["required"], &shared["short_by"]),
        (&json!(1), &json!(3), &json!(2))
    );
    // Every contending deck, by name, with its copies and the card ids it runs.
    assert_eq!(contenders(shared), [(a, 1), (b, 1), (c, 1)]);
    for d in shared["decks"].as_array().unwrap() {
        assert_eq!(d["card_ids"], json!([contended]), "{d:?}");
    }
    assert_eq!(body["totals"], json!({ "cards": 1, "copies_short": 2 }));

    // Scoped to two decks: their demand only.
    let (status, body) = read(
        &app,
        &access,
        &format!("/api/decks/mtg/shared-cards?deck_ids={a},{b},{a}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck_count"], 2);
    let shared = entry(&body, contended).expect("still contended between A and B");
    assert_eq!(
        (&shared["required"], &shared["short_by"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(contenders(shared), [(a, 1), (b, 1)]);

    // Scoped to one deck: nothing can contend.
    let (status, body) = read(
        &app,
        &access,
        &format!("/api/decks/mtg/shared-cards?deck_ids={c}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["deck_count"], 1);
    assert_eq!(body["data"], json!([]));

    // Holding enough clears it.
    own_card(&app, &access, contended, 3).await;
    let (_, body) = read(&app, &access, "/api/decks/mtg/shared-cards").await;
    assert_eq!(body["data"], json!([]));
    assert_eq!(body["totals"], json!({ "cards": 0, "copies_short": 0 }));
}

/// Ownership folds by gameplay identity — any printing, foil and regular copies together —
/// and each deck names the printings it runs, so a deck page can match its own row.
#[tokio::test]
async fn shared_cards_fold_ownership_by_identity_and_name_each_decks_printings() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "shared-printings@example.com", PW).await;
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

    let (a, a_main, _) = deck(&app, &access, "Relic A").await;
    let (b, b_main, _) = deck(&app, &access, "Relic B").await;
    add_deck_card(&app, &access, a, a_main, &first, 2).await;
    add_deck_card(&app, &access, b, b_main, &second, 1).await;
    // One foil copy of the first printing: it covers either printing in either deck.
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/collection/mtg/cards/{first}"),
            &access,
            json!({ "quantity": 0, "foil_quantity": 1 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let (status, body) = read(&app, &access, "/api/decks/mtg/shared-cards").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let shared = entry(&body, &first).expect("the most-run printing represents the card");
    assert_eq!(
        (&shared["owned"], &shared["required"], &shared["short_by"]),
        (&json!(1), &json!(3), &json!(2))
    );
    let decks = shared["decks"].as_array().unwrap();
    assert_eq!(decks[0]["id"], a);
    assert_eq!(decks[0]["card_ids"], json!([first]));
    assert_eq!(decks[1]["id"], b);
    assert_eq!(decks[1]["card_ids"], json!([second]));
}

#[tokio::test]
async fn shared_cards_scope_by_folder_and_refuse_bad_scopes() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "shared-scope@example.com", PW).await;
    let (other, _) = register(&app, "shared-scope-other@example.com", PW).await;
    let cards = distinct_cards(&app, 1).await;
    let card = &cards[0];

    let (a, a_main, _) = deck(&app, &access, "Filed A").await;
    let (b, b_main, _) = deck(&app, &access, "Filed B").await;
    let (loose, loose_main, _) = deck(&app, &access, "Loose").await;
    for (id, section) in [(a, a_main), (b, b_main), (loose, loose_main)] {
        add_deck_card(&app, &access, id, section, card, 1).await;
    }
    own_card(&app, &access, card, 1).await;
    let (status, _, folder) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/folders",
            &access,
            json!({ "name": "Game night" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{folder:?}");
    let folder_id = folder["id"].as_i64().unwrap();
    for id in [a, b] {
        let (status, _, _) = send(
            &app,
            json_with_bearer(
                "PUT",
                &format!("/api/decks/mtg/{id}/folder"),
                &access,
                json!({ "folder_id": folder_id }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    // The folder's two decks: two copies wanted, one held.
    let (status, body) = read(
        &app,
        &access,
        &format!("/api/decks/mtg/shared-cards?folder_id={folder_id}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["deck_count"], 2);
    assert_eq!(
        body["folder"],
        json!({ "id": folder_id, "name": "Game night" })
    );
    let shared = entry(&body, card).expect("contended in the folder");
    assert_eq!(contenders(shared), [(a, 1), (b, 1)]);
    assert_eq!(shared["short_by"], 1);

    // Another user's deck or folder is the routes' own 404 — never a partial answer — and
    // their own read never shows this user's decks.
    let (other_deck, _, _) = deck(&app, &other, "Theirs").await;
    for (uri, message) in [
        (
            format!("/api/decks/mtg/shared-cards?deck_ids={a},{other_deck}"),
            "deck not found",
        ),
        (
            "/api/decks/mtg/shared-cards?deck_ids=999999".to_string(),
            "deck not found",
        ),
        (
            format!("/api/decks/mtg/shared-cards?folder_id={folder_id}"),
            "folder not found",
        ),
    ] {
        let token = if message == "folder not found" {
            &other
        } else {
            &access
        };
        let (status, body) = read(&app, token, &uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {body:?}");
        assert_eq!(body["error"], message, "{uri}");
    }
    let (status, body) = read(&app, &other, "/api/decks/mtg/shared-cards").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"], json!([]));
    assert_eq!(body["deck_count"], 1);

    // Both filters, an empty or malformed list, too many ids: 422. A non-numeric folder id
    // is a bad query string (400).
    let many: Vec<String> = (1..=201).map(|i| i.to_string()).collect();
    for uri in [
        format!("/api/decks/mtg/shared-cards?deck_ids={a}&folder_id={folder_id}"),
        "/api/decks/mtg/shared-cards?deck_ids=".to_string(),
        "/api/decks/mtg/shared-cards?deck_ids=1,x".to_string(),
        format!("/api/decks/mtg/shared-cards?deck_ids={}", many.join(",")),
    ] {
        let (status, body) = read(&app, &access, &uri).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {body:?}");
    }
    let (status, _) = read(&app, &access, "/api/decks/mtg/shared-cards?folder_id=x").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = read(&app, &access, "/api/decks/nope/shared-cards").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn shared_cards_need_a_credential_any_key_may_read_and_the_class_is_analytics() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "shared-auth@example.com", PW).await;

    let (status, headers, _) = send(&app, get("/api/decks/mtg/shared-cards")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));

    // A read: a read-only key may call it.
    let read_only = create_key(&app, &access, "read").await;
    let (status, body) = read(&app, &read_only, "/api/decks/mtg/shared-cards").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["data"], json!([]));
    assert_eq!(body["deck_count"], 0);

    // The per-user Analytics class: a burst of 30 (the call above spent one; a refilled
    // cell may let one or two more through), shared with the needed buy list, while the
    // General-class needed list still answers.
    let mut passed = 1;
    loop {
        let (status, _) = read(&app, &access, "/api/decks/mtg/shared-cards").await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
        assert_eq!(status, StatusCode::OK);
        passed += 1;
        assert!(passed < 40, "the Analytics class never limited the route");
    }
    assert!((30..=32).contains(&passed), "{passed}");
    let (status, _) = read(&app, &access, "/api/decks/mtg/needed/buy-list").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let (status, _) = read(&app, &access, "/api/decks/mtg/needed").await;
    assert_eq!(status, StatusCode::OK);
}

// ---------- needed: demand=max ----------

/// `(needed, required, owned)` of a needed-list entry for `card`, if listed.
fn need(body: &Value, card: &str) -> Option<(i64, i64, i64)> {
    body["data"]
        .as_array()
        .expect("data array")
        .iter()
        .find(|entry| entry["card"]["id"] == card)
        .map(|e| {
            (
                e["needed"].as_i64().unwrap(),
                e["required"].as_i64().unwrap(),
                e["owned"].as_i64().unwrap(),
            )
        })
}

#[tokio::test]
async fn needed_demand_max_reads_the_hungriest_deck_and_judges_a_scope_alone() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "need-max@example.com", PW).await;
    let cards = distinct_cards(&app, 2).await;
    let (ring, crypt) = (&cards[0], &cards[1]);

    // Four decks want one `ring` each, one held: sum needs 3, max needs none.
    let mut decks = Vec::new();
    for name in ["One", "Two", "Three", "Four"] {
        let (id, main, maybe) = deck(&app, &access, name).await;
        add_deck_card(&app, &access, id, main, ring, 1).await;
        decks.push((id, main, maybe));
    }
    own_card(&app, &access, ring, 1).await;
    // `crypt`: deck One wants 3 (two sections add up), deck Two wants 1, one held.
    let (one, one_main, _) = decks[0];
    let one_side = add_section(&app, &access, one, "Sideboard").await;
    add_deck_card(&app, &access, one, one_main, crypt, 2).await;
    add_deck_card(&app, &access, one, one_side, crypt, 1).await;
    let (two, two_main, two_maybe) = decks[1];
    add_deck_card(&app, &access, two, two_main, crypt, 1).await;
    // A maybeboard never counts, under either mode.
    add_deck_card(&app, &access, two, two_maybe, crypt, 4).await;
    own_card(&app, &access, crypt, 1).await;

    let (status, sum) = read(&app, &access, "/api/decks/mtg/needed").await;
    assert_eq!(status, StatusCode::OK, "{sum:?}");
    assert_eq!(need(&sum, ring), Some((3, 4, 1)));
    assert_eq!(need(&sum, crypt), Some((3, 4, 1)));
    let (_, explicit) = read(&app, &access, "/api/decks/mtg/needed?demand=sum").await;
    assert_eq!(explicit, sum, "sum is the default");

    let (status, max) = read(&app, &access, "/api/decks/mtg/needed?demand=max").await;
    assert_eq!(status, StatusCode::OK, "{max:?}");
    assert_eq!(
        need(&max, ring),
        None,
        "moving the one copy covers every deck"
    );
    assert_eq!(
        need(&max, crypt),
        Some((2, 3, 1)),
        "the hungriest deck's 3 (its two sections), less the 1 held"
    );
    assert_eq!(max["totals"]["cards"], 1);
    assert_eq!(max["totals"]["copies"], 2);
    // The per-copy price is the `sum` list's, charged on the smaller shortfall.
    let per_copy = |body: &Value, card: &str, field: &str| -> Option<f64> {
        let entry = body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["card"]["id"] == card)?;
        let total: f64 = entry[field].as_str()?.parse().ok()?;
        Some(total / entry["needed"].as_f64()?)
    };
    for field in ["held_usd", "cheapest_usd"] {
        assert_eq!(
            per_copy(&sum, crypt, field).map(|p| (p * 100.0).round()),
            per_copy(&max, crypt, field).map(|p| (p * 100.0).round()),
            "{field}"
        );
    }

    // Scoped under max: each deck on its own. Deck One lacks 2 of its 3; deck Two's one
    // copy is covered by the held one (under sum it is Two's share of the shortfall).
    let (_, scoped) = read(
        &app,
        &access,
        &format!("/api/decks/mtg/needed?demand=max&deck_id={one}"),
    )
    .await;
    assert_eq!(scoped["deck"]["id"], one);
    assert_eq!(need(&scoped, crypt), Some((2, 3, 1)));
    assert_eq!(need(&scoped, ring), None);
    let (_, scoped) = read(
        &app,
        &access,
        &format!("/api/decks/mtg/needed?demand=max&deck_id={two}"),
    )
    .await;
    assert_eq!(need(&scoped, crypt), None);
    let (_, scoped_sum) = read(
        &app,
        &access,
        &format!("/api/decks/mtg/needed?deck_id={two}"),
    )
    .await;
    assert_eq!(need(&scoped_sum, crypt), Some((1, 1, 1)));

    // Printing mode composes with it.
    let (status, printing) = read(
        &app,
        &access,
        "/api/decks/mtg/needed?demand=max&mode=printing",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(need(&printing, crypt), Some((2, 3, 1)));

    // The buy list carries the same `max` shortfall.
    let (status, buy) = read(&app, &access, "/api/decks/mtg/needed/buy-list?demand=max").await;
    assert_eq!(status, StatusCode::OK, "{buy:?}");
    let rows = buy["cards"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{buy:?}");
    assert_eq!(rows[0]["card_id"], crypt.as_str());
    assert_eq!(rows[0]["quantity"], 2);

    // An unknown mode is a bad query string; a foreign deck is still the 404.
    let (status, _) = read(&app, &access, "/api/decks/mtg/needed?demand=min").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (other, _) = register(&app, "need-max-other@example.com", PW).await;
    let (status, _) = read(
        &app,
        &other,
        &format!("/api/decks/mtg/needed/buy-list?demand=max&deck_id={one}"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
