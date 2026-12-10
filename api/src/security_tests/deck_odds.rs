//! Group draw odds (issue #763): `GET …/odds` on the authed deck surface, its public mirror
//! and the precon twin, driven through the real router over the seeded dummy catalog.
//!
//! The DP itself is checked against brute-force enumeration in `odds/dp.rs`; what these pin
//! is the HTTP contract around it:
//!
//! * a single-card group answers exactly the stats read's curve, and a `lands` group
//!   resolves to the composition's own land count — one fold, never a second reading;
//! * every bound is a `422` before anything is computed;
//! * it is a read like its siblings — `401` without a credential, `404` (never `403`) for
//!   another user's deck, a read-only key may call it;
//! * the public mirror and the precon twin answer what the owner's read (and the deck a
//!   precon copies into) answers.

use super::harness::*;
use super::mcp_decks::COMMANDER_SLUG;

const PW: &str = "correct-horse-battery-staple";

/// Percent-encode a query value (every byte but ASCII alphanumerics).
fn encode(raw: &str) -> String {
    raw.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// `(id, name)` of `n` real cards with distinct names from the seeded catalog.
async fn sample_cards(app: &Router, n: usize) -> Vec<(String, String)> {
    let (status, _, body) = send(app, get("/api/games/mtg/cards?page_size=60")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let mut seen = std::collections::HashSet::new();
    let cards: Vec<(String, String)> = body["data"]
        .as_array()
        .expect("cards")
        .iter()
        .map(|c| {
            (
                c["id"].as_str().unwrap().to_string(),
                c["name"].as_str().unwrap().to_string(),
            )
        })
        .filter(|(_, name)| seen.insert(name.clone()))
        .take(n)
        .collect();
    assert_eq!(cards.len(), n, "the dummy catalog has {n} distinct names");
    cards
}

/// A Commander deck with `cards` (id, quantity) in its seeded "Creatures" section.
async fn deck_with(app: &TestApp, token: &str, cards: &[(&str, i64)]) -> i64 {
    let (status, _, deck) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg",
            token,
            json!({ "name": "Odds", "format": "Commander" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    let deck_id = deck["id"].as_i64().unwrap();
    let section_id = deck["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "Creatures")
        .expect("a Creatures section is seeded")["id"]
        .as_i64()
        .unwrap();
    for (card, quantity) in cards {
        let (status, _, body) = send(
            app,
            json_with_bearer(
                "PUT",
                &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
                token,
                json!({ "quantity": quantity, "foil_quantity": 0, "section_id": section_id }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
    }
    deck_id
}

fn floats(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .expect("a list")
        .iter()
        .map(|v| v.as_f64().expect("a number"))
        .collect()
}

#[tokio::test]
async fn group_odds_resolve_against_the_library_and_agree_with_the_stats_read() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "odds@example.com", PW).await;
    let cards = sample_cards(&app, 3).await;
    let deck_id = deck_with(
        &app,
        &access,
        &[(&cards[0].0, 4), (&cards[1].0, 3), (&cards[2].0, 5)],
    )
    .await;

    // One named card: exactly the stats read's curve for that card.
    let conditions = encode(&format!("1:cards:{}", cards[0].1.to_lowercase()));
    let (status, headers, odds) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/odds?conditions={conditions}&cards_seen=3"),
            &access,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{odds:?}");
    assert_eq!(cache_control(&headers), Some("no-store"), "per-user data");
    let (_, _, stats) = send(
        &app,
        get_with_bearer(
            &format!(
                "/api/decks/mtg/{deck_id}/stats?card={}",
                encode(&cards[0].1)
            ),
            &access,
        ),
    )
    .await;
    assert_eq!(odds["library_size"], 12);
    assert_eq!(odds["library_size"], stats["odds"]["library_size"]);
    assert_eq!(odds["conditions"][0]["copies"], 4);
    assert_eq!(odds["cards_seen"], 3);
    let ours = floats(&odds["curve"]);
    let theirs = floats(&stats["odds"]["curve"]);
    assert_eq!(ours.len(), theirs.len());
    for (a, b) in ours.iter().zip(&theirs) {
        assert!((a - b).abs() < 1e-12, "{ours:?} vs {theirs:?}");
    }
    assert_eq!(odds["probability"], odds["curve"][2]);
    assert_eq!(odds["is_floor"], false);
    assert_eq!(odds["library_section_ids"], stats["library_section_ids"]);
    assert!(
        odds["caveats"][0]
            .as_str()
            .is_some_and(|c| c.contains("command zone")),
        "{odds:?}"
    );

    // Lands resolve to the composition's own land count; a role group is a floor; AND is
    // never likelier than either condition alone.
    let (status, _, odds) = send(
        &app,
        get_with_bearer(
            &format!(
                "/api/decks/mtg/{deck_id}/odds?conditions={}",
                encode("1:lands;1:role:ramp;0-2:section:creatures")
            ),
            &access,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{odds:?}");
    assert_eq!(
        odds["conditions"][0]["copies"],
        stats["library"]["land_copies"]
    );
    assert_eq!(odds["conditions"][0]["label"], "Lands");
    assert_eq!(
        odds["conditions"][1]["group"],
        json!({ "kind": "role", "role": "ramp" })
    );
    assert_eq!(odds["conditions"][1]["is_floor"], true);
    assert_eq!(odds["conditions"][2]["copies"], 12);
    assert_eq!(odds["conditions"][2]["label"], "Section: Creatures");
    assert_eq!(odds["is_floor"], true);
    assert!(
        odds["caveats"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c.as_str().unwrap().contains("can only be higher"))
    );
    let joint = odds["probability"].as_f64().unwrap();
    for condition in odds["conditions"].as_array().unwrap() {
        assert!(joint <= condition["probability"].as_f64().unwrap() + 1e-12);
    }
    assert_eq!(
        odds["cards_seen"], 7,
        "the default depth is an opening hand"
    );

    // A name not in the library is reported back rather than silently matching nothing.
    let (_, _, odds) = send(
        &app,
        get_with_bearer(
            &format!(
                "/api/decks/mtg/{deck_id}/odds?conditions={}",
                encode("1:cards:No Such Card")
            ),
            &access,
        ),
    )
    .await;
    assert_eq!(odds["conditions"][0]["copies"], 0);
    assert_eq!(
        odds["conditions"][0]["unmatched_names"],
        json!(["No Such Card"])
    );
    assert_eq!(odds["probability"], 0.0);
}

#[tokio::test]
async fn out_of_bounds_requests_are_422s() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "odds-bounds@example.com", PW).await;
    let cards = sample_cards(&app, 1).await;
    let deck_id = deck_with(&app, &access, &[(&cards[0].0, 2)]).await;

    let names = vec!["A"; 21].join("|");
    for query in [
        String::new(),
        "conditions=".to_string(),
        format!(
            "conditions={}",
            encode("1:lands;1:lands;1:lands;1:lands;1:lands")
        ),
        format!("conditions={}", encode("9:lands")),
        format!("conditions={}", encode("3-2:lands")),
        format!("conditions={}", encode("0:lands")),
        format!("conditions={}", encode("1-2:role:ramp")),
        format!("conditions={}", encode("1:role:mana")),
        format!("conditions={}", encode(&format!("1:cards:{names}"))),
        format!("conditions={}", encode("1:section:No such section")),
        format!("conditions={}", encode("two:lands")),
        format!("conditions={}&cards_seen=31", encode("1:lands")),
        format!("conditions={}&cards_seen=0", encode("1:lands")),
        format!("conditions={}&sections=1,x", encode("1:lands")),
    ] {
        let (status, _, body) = send(
            &app,
            get_with_bearer(&format!("/api/decks/mtg/{deck_id}/odds?{query}"), &access),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{query}: {body:?}"
        );
    }
    // The four-condition ceiling itself is fine.
    let (status, _, _) = send(
        &app,
        get_with_bearer(
            &format!(
                "/api/decks/mtg/{deck_id}/odds?conditions={}",
                encode("1:lands;1:lands;1:lands;1-8:lands")
            ),
            &access,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn odds_is_a_read_scoped_to_the_callers_deck() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "odds-alice@example.com", PW).await;
    let (bob, _) = register(&app, "odds-bob@example.com", PW).await;
    let cards = sample_cards(&app, 1).await;
    let deck_id = deck_with(&app, &alice, &[(&cards[0].0, 2)]).await;
    let path = format!(
        "/api/decks/mtg/{deck_id}/odds?conditions={}",
        encode("1:lands")
    );

    let (status, headers, _) = send(&app, get(&path)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(cache_control(&headers), Some("no-store"));
    let (status, _, _) = send(&app, get_with_bearer(&path, &bob)).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "never a 403, never an oracle"
    );
    let (status, _, _) = send(
        &app,
        get_with_bearer(
            &format!(
                "/api/decks/mtg/999999/odds?conditions={}",
                encode("1:lands")
            ),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A read-only key may call it: it writes nothing.
    let (status, _, key) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &alice,
            json!({ "name": "k", "scope": "read" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{key:?}");
    let (status, _, body) = send(&app, get_with_bearer(&path, key["key"].as_str().unwrap())).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

#[tokio::test]
async fn a_shared_decks_odds_are_the_owners_and_a_private_one_is_404() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "odds-sharer@example.com", PW).await;
    let cards = sample_cards(&app, 2).await;
    let deck_id = deck_with(&app, &access, &[(&cards[0].0, 3), (&cards[1].0, 2)]).await;
    let query = format!(
        "conditions={}&cards_seen=4",
        encode(&format!("1:cards:{}|{};1:lands", cards[0].1, cards[1].1))
    );

    let (status, headers, _) = send(
        &app,
        get(&format!("/api/u/nobody-0001/decks/{deck_id}/odds?{query}")),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(cache_control(&headers), Some("no-store"));

    let (status, _, user) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &access,
            json!({ "username": "oddsowner" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{user:?}");
    let handle = user["handle"].as_str().unwrap().to_string();
    let public_path = format!("/api/u/{handle}/decks/{deck_id}/odds?{query}");
    // Still private: the same 404.
    let (status, _, _) = send(&app, get(&public_path)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            &access,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, headers, public) = send(&app, get(&public_path)).await;
    assert_eq!(status, StatusCode::OK, "{public:?}");
    assert!(
        cache_control(&headers).is_some_and(|cc| cc.contains("max-age")),
        "a public read is CDN-cacheable like its siblings: {:?}",
        cache_control(&headers)
    );
    let (_, _, owner) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}/odds?{query}"), &access),
    )
    .await;
    assert_eq!(public, owner, "a shared deck is the same deck");
    assert_eq!(public["conditions"][0]["copies"], 5);
    // Bounds are the mirror's too.
    let (status, _, _) = send(
        &app,
        get(&format!(
            "/api/u/{handle}/decks/{deck_id}/odds?conditions=9:lands"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_precons_odds_are_the_odds_of_the_deck_it_copies_into() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "odds-precon@example.com", PW).await;
    let query = format!(
        "conditions={}&cards_seen=10",
        encode("2:lands;1:role:ramp;1:role:card_draw")
    );

    let (status, headers, precon) = send(
        &app,
        get(&format!(
            "/api/games/mtg/precons/{COMMANDER_SLUG}/odds?{query}"
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "anonymous read: {precon:?}");
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE)
    );
    assert_eq!(
        precon["command_zone_copies"], 1,
        "the commander is out of the library: {precon:?}"
    );

    let (_, _, deck) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/precons/{COMMANDER_SLUG}/copy"),
            &access,
            json!({}),
        ),
    )
    .await;
    let deck_id = deck["id"].as_i64().expect("deck id");
    let (status, _, copy) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}/odds?{query}"), &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{copy:?}");
    for field in [
        "library_size",
        "command_zone_copies",
        "cards_seen",
        "probability",
        "curve",
        "conditions",
        "is_floor",
        "caveats",
    ] {
        assert_eq!(precon[field], copy[field], "{field}");
    }

    // A precon's sections are the fixed vocabulary; an unknown one names them.
    let (status, _, body) = send(
        &app,
        get(&format!(
            "/api/games/mtg/precons/{COMMANDER_SLUG}/odds?conditions={}",
            encode("1:section:Mainboard")
        )),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let message = body["error"].as_str().unwrap_or_default();
    assert!(message.contains("Command zone, Deck"), "{body:?}");
    let (status, _, body) = send(
        &app,
        get(&format!(
            "/api/games/mtg/precons/{COMMANDER_SLUG}/odds?conditions={}",
            encode("1:section:deck")
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["conditions"][0]["label"], "Section: Deck");

    let (status, _, _) = send(
        &app,
        get(&format!(
            "/api/games/mtg/precons/no-such-precon/odds?conditions={}",
            encode("1:lands")
        )),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
