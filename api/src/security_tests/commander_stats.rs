//! The commander landscape: `GET /api/games/{game}/stats/commander` is a public,
//! shared-cacheable catalog read — the same for every visitor — memoised per price epoch.
//!
//! Drives the real router: over the seeded dummy catalog (whose `dla` set seeds commanders
//! across identities and years, one banned, one legendary land that can't lead, and whose
//! Spellbook seed holds a few combos) for the wire shape, and over hand-built fixtures for
//! the exact fold: one count per card across printings, the folded foil-★ out, the deck rules'
//! eligibility, Commander legality gating, by-year growth, and the epoch-keyed memo.

use sea_orm::{ActiveModelTrait, EntityTrait, Set};

use super::harness::*;
use crate::entities::card;
use crate::test_support::insert_card;

const URI: &str = "/api/games/mtg/stats/commander";

/// The identity bucket spelt `letters` (`""` = colourless).
fn identity<'a>(list: &'a Value, letters: &str) -> &'a Value {
    list.as_array()
        .expect("an identity list")
        .iter()
        .find(|row| {
            row["identity"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| l.as_str().unwrap())
                .collect::<String>()
                == letters
        })
        .unwrap_or_else(|| panic!("no bucket {letters:?}"))
}

#[tokio::test]
async fn the_landscape_is_public_shared_cacheable_and_well_formed_over_the_seed() {
    let app = test_app_with_catalog().await;
    let (status, headers, body) = send(&app, get(URI)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE),
        "the same for every visitor, so browser + CDN cacheable"
    );
    assert!(headers.contains_key("etag"));

    let commanders = &body["commanders"];
    let identities = commanders["identities"].as_array().unwrap();
    assert_eq!(identities.len(), 32, "every identity, always");
    assert_eq!(identities[0]["identity"], json!([]), "colourless first");
    assert_eq!(identities[31]["identity"], json!(["W", "U", "B", "R", "G"]));
    let years = commanders["years"].as_array().unwrap();
    for row in identities {
        assert_eq!(row["by_year"].as_array().unwrap().len(), years.len());
        let dated: u64 = row["by_year"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_u64().unwrap())
            .sum();
        assert_eq!(dated + row["undated"].as_u64().unwrap(), row["count"]);
    }
    let total: u64 = identities
        .iter()
        .map(|r| r["count"].as_u64().unwrap())
        .sum();
    assert_eq!(commanders["total"], total);
    // The seed's `dla` set: eleven legal commanders (a Vehicle, a Background and a "can be
    // your commander" planeswalker among them), one banned, and a legendary land that is
    // not a commander at all; plus the base set's two legendary white promos.
    assert_eq!(commanders["total"], 13, "{commanders}");
    assert_eq!(commanders["banned"], 1);
    assert_eq!(identity(&commanders["identities"], "W")["count"], 3);
    assert_eq!(identity(&commanders["identities"], "B")["banned"], 1);
    assert_eq!(identity(&commanders["identities"], "B")["count"], 0);
    assert_eq!(
        identity(&commanders["identities"], "")["count"],
        1,
        "the Golem, not the land"
    );
    assert_eq!(years.first(), Some(&json!(2019)));
    assert_eq!(years.last(), Some(&json!(2025)));

    // EDHREC popularity, best first, legal commanders only.
    assert_eq!(commanders["ranked_available"], true);
    assert_eq!(commanders["popular_limit"], 5);
    let wu = identity(&commanders["identities"], "WU");
    assert_eq!(wu["popular"][0]["name"], "Dummy Paragon Archon");
    assert_eq!(wu["popular"][0]["edhrec_rank"], 15);
    assert!(wu["popular"][0]["card_id"].is_string());
    assert!(
        identity(&commanders["identities"], "B")["popular"]
            .as_array()
            .unwrap()
            .is_empty(),
        "a banned card is never listed as a popular commander"
    );
    assert_eq!(identity(&commanders["identities"], "RG")["unranked"], 1);

    // Combos: the Spellbook seed is loaded.
    let combos = &body["combos"];
    assert_eq!(combos["available"], true);
    assert!(combos["total"].as_u64().unwrap() > 0);
    let by_identity = combos["by_identity"].as_array().unwrap();
    assert_eq!(by_identity.len(), 32);
    let summed: u64 = by_identity
        .iter()
        .map(|r| r["count"].as_u64().unwrap())
        .sum();
    assert_eq!(summed, combos["total"].as_u64().unwrap());
    assert_eq!(identity(&combos["by_identity"], "WU")["count"], 1);
    let bracket_sum: u64 = combos["by_bracket"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["count"].as_u64().unwrap())
        .sum();
    assert_eq!(bracket_sum, combos["total"].as_u64().unwrap());
    let top = combos["top_cards"].as_array().unwrap();
    assert!(!top.is_empty());
    assert!(
        top.windows(2)
            .all(|w| w[0]["combos"].as_u64() >= w[1]["combos"].as_u64())
    );
    assert!(top[0]["card_id"].is_string(), "the catalog holds the piece");
    assert_eq!(combos["source"], "Commander Spellbook");

    // Game Changers: the avatar (a commander) and the relic (not one), one row per card.
    let changers = &body["game_changers"];
    assert_eq!(changers["available"], true);
    assert_eq!(changers["total"], 2);
    let cards = changers["cards"].as_array().unwrap();
    assert_eq!(cards[0]["name"], "Dummy Paragon Avatar");
    assert_eq!(cards[0]["can_lead"], true);
    assert_eq!(cards[0]["identity"], json!(["W", "U", "B", "R", "G"]));
    assert_eq!(cards[1]["name"], "Dummy Reprinted Relic");
    assert_eq!(cards[1]["can_lead"], false);
}

#[tokio::test]
async fn an_unknown_game_is_404() {
    let app = test_app().await;
    let (status, headers, _) = send(&app, get("/api/games/nope/stats/commander")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(cache_control(&headers), Some("no-store"));
}

/// An empty catalog: nothing loaded is said as "not available", never as zeros to be read
/// as "none".
#[tokio::test]
async fn unloaded_datasets_are_unavailable_not_zero() {
    let app = test_app().await;
    let (status, _, body) = send(&app, get(URI)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["commanders"]["total"], 0);
    assert_eq!(body["commanders"]["years"], json!([]));
    assert_eq!(
        body["commanders"]["identities"].as_array().unwrap().len(),
        32
    );
    assert_eq!(body["commanders"]["ranked_available"], false);
    assert_eq!(body["combos"]["available"], false);
    assert_eq!(body["combos"]["by_identity"].as_array().unwrap().len(), 32);
    assert_eq!(body["combos"]["top_cards"], json!([]));
    assert_eq!(body["game_changers"]["available"], false);
    assert_eq!(body["game_changers"]["cards"], json!([]));
}

struct Legend<'a> {
    oracle: Option<&'a str>,
    name: &'a str,
    type_line: Option<&'a str>,
    oracle_text: Option<&'a str>,
    identity: &'a str,
    released: Option<&'a str>,
    commander: Option<&'a str>,
    rank: Option<i32>,
}

impl Default for Legend<'_> {
    fn default() -> Self {
        Self {
            oracle: None,
            name: "Legend",
            type_line: Some("Legendary Creature — Human"),
            oracle_text: Some("Vigilance"),
            identity: "W",
            released: Some("2020-01-01"),
            commander: Some("legal"),
            rank: None,
        }
    }
}

async fn legend(app: &TestApp, external_id: &str, l: Legend<'_>) -> i32 {
    let db = &app.state.db;
    let id = insert_card(db, external_id).await;
    let mut row: card::ActiveModel = card::Entity::find_by_id(id)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into();
    row.oracle_id = Set(l.oracle.map(str::to_string));
    row.name = Set(l.name.to_string());
    row.type_line = Set(l.type_line.map(str::to_string));
    row.oracle_text = Set(l.oracle_text.map(str::to_string));
    row.color_identity = Set(Some(l.identity.to_string()));
    row.released_at = Set(l.released.map(str::to_string));
    row.legalities = Set(l.commander.map(|s| format!(r#"{{"commander":"{s}"}}"#)));
    row.edhrec_rank = Set(l.rank);
    row.update(db).await.unwrap();
    id
}

#[tokio::test]
async fn one_count_per_card_by_the_deck_rules_and_commander_legality() {
    let app = test_app().await;
    let db = &app.state.db;
    // Three printings of one card: counted once, dated by the earliest, ranked by the best.
    let first = legend(
        &app,
        "a1",
        Legend {
            oracle: Some("o-a"),
            name: "Alpha",
            identity: "W,U",
            released: Some("2011-06-01"),
            rank: Some(40),
            ..Legend::default()
        },
    )
    .await;
    legend(
        &app,
        "a2",
        Legend {
            oracle: Some("o-a"),
            name: "Alpha",
            identity: "W,U",
            released: Some("2022-06-01"),
            rank: Some(30),
            ..Legend::default()
        },
    )
    .await;
    // A folded foil-★ variant of it is not a listed printing — it must not move the year.
    let star = legend(
        &app,
        "a-star",
        Legend {
            oracle: Some("o-a"),
            name: "Alpha",
            identity: "W,U",
            released: Some("1999-01-01"),
            ..Legend::default()
        },
    )
    .await;
    let mut folded: card::ActiveModel = card::Entity::find_by_id(star)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into();
    folded.folded_onto_id = Set(Some(first));
    folded.update(db).await.unwrap();
    // The rules' other ways to lead: a Background, a "can be your commander" walker (the
    // phrase starting a sentence, in capitals), a multi-faced card whose text lives on its
    // faces, and a legendary Vehicle.
    legend(
        &app,
        "bg",
        Legend {
            oracle: Some("o-bg"),
            name: "Patron",
            type_line: Some("Legendary Enchantment — Background"),
            identity: "B",
            released: Some("2022-06-10"),
            ..Legend::default()
        },
    )
    .await;
    legend(
        &app,
        "pw",
        Legend {
            oracle: Some("o-pw"),
            name: "Walker",
            type_line: Some("Planeswalker — Sage"),
            oracle_text: Some("+1: Scry 1.\nCAN BE YOUR COMMANDER."),
            identity: "U",
            released: Some("2014-01-01"),
            rank: Some(3),
            ..Legend::default()
        },
    )
    .await;
    let faced = legend(
        &app,
        "faced",
        Legend {
            oracle: Some("o-faced"),
            name: "Front // Back",
            type_line: Some("Sorcery // Instant"),
            oracle_text: None,
            identity: "R",
            released: Some("2014-01-01"),
            ..Legend::default()
        },
    )
    .await;
    let mut faces: card::ActiveModel = card::Entity::find_by_id(faced)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into();
    faces.card_faces = Set(Some(
        r#"[{"name":"Front","oracle_text":"This card can be your commander."},{"name":"Back","oracle_text":"Draw a card."}]"#
            .to_string(),
    ));
    faces.update(db).await.unwrap();
    // A reversible printing: no top-level type line or text at all, the faces carry both —
    // the prefilter's `type_line IS NULL` arm, judged off the first face.
    let reversible = legend(
        &app,
        "rev",
        Legend {
            oracle: Some("o-rev"),
            name: "Elf Lord // Elf Lord",
            type_line: None,
            oracle_text: None,
            identity: "G",
            released: Some("2018-01-01"),
            ..Legend::default()
        },
    )
    .await;
    let mut both_sides: card::ActiveModel = card::Entity::find_by_id(reversible)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into();
    both_sides.layout = Set(Some("reversible_card".to_string()));
    both_sides.card_faces = Set(Some(
        r#"[{"name":"Elf Lord","type_line":"Legendary Creature — Elf","oracle_text":"Other Elves get +1/+1."},{"name":"Elf Lord","type_line":"Legendary Creature — Elf","oracle_text":"Other Elves get +1/+1."}]"#
            .to_string(),
    ));
    both_sides.update(db).await.unwrap();
    legend(
        &app,
        "veh",
        Legend {
            oracle: Some("o-veh"),
            name: "Barge",
            type_line: Some("Legendary Artifact — Vehicle"),
            identity: "R",
            released: None,
            ..Legend::default()
        },
    )
    .await;
    // Not commanders: a legendary land, a plain creature, a token, a banned legend, and one
    // with no Commander legality datum.
    for (ext, l) in [
        (
            "land",
            Legend {
                oracle: Some("o-land"),
                type_line: Some("Legendary Land"),
                ..Legend::default()
            },
        ),
        (
            "plain",
            Legend {
                oracle: Some("o-plain"),
                type_line: Some("Creature — Bear"),
                ..Legend::default()
            },
        ),
        (
            "token",
            Legend {
                oracle: Some("o-token"),
                type_line: Some("Legendary Token Creature — Spirit"),
                commander: Some("not_legal"),
                ..Legend::default()
            },
        ),
        (
            "banned",
            Legend {
                oracle: Some("o-banned"),
                rank: Some(1),
                commander: Some("banned"),
                ..Legend::default()
            },
        ),
        (
            "unknown",
            Legend {
                oracle: Some("o-unknown"),
                commander: None,
                ..Legend::default()
            },
        ),
    ] {
        legend(&app, ext, l).await;
    }

    let (status, _, body) = send(&app, get(URI)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let commanders = &body["commanders"];
    assert_eq!(commanders["total"], 6, "{commanders}");
    assert_eq!(commanders["banned"], 1);
    assert_eq!(commanders["not_legal"], 1);
    assert_eq!(commanders["unknown_legality"], 1);
    assert_eq!(commanders["undated"], 1, "the Vehicle has no date");
    let years: Vec<i64> = (2011..=2022).collect();
    assert_eq!(
        commanders["years"],
        json!(years),
        "never the folded ★'s 1999"
    );
    let wu = identity(&commanders["identities"], "WU");
    assert_eq!(wu["count"], 1, "three printings, one card");
    assert_eq!(wu["by_year"][0], 1, "dated by its first printing (2011)");
    assert_eq!(
        wu["popular"],
        json!([{ "card_id": "a2", "name": "Alpha", "edhrec_rank": 30 }]),
        "the newest listed printing, the best rank"
    );
    assert_eq!(identity(&commanders["identities"], "U")["count"], 1);
    assert_eq!(identity(&commanders["identities"], "B")["count"], 1);
    let red = identity(&commanders["identities"], "R");
    assert_eq!(red["count"], 2, "the faced card and the Vehicle");
    assert_eq!(red["undated"], 1);
    assert_eq!(red["unranked"], 2);
    assert_eq!(identity(&commanders["identities"], "W")["count"], 0);
    let green = identity(&commanders["identities"], "G");
    assert_eq!(
        green["count"], 1,
        "a face-only type line leads off its first face"
    );
    assert_eq!(green["by_year"][7], 1, "dated 2018 (years start at 2011)");
    assert_eq!(identity(&commanders["identities"], "W")["banned"], 1);
    // Ranks are loaded (some card carries one), Game Changers are not (no card is flagged).
    assert_eq!(commanders["ranked_available"], true);
    assert_eq!(body["game_changers"]["available"], false);
}

#[tokio::test]
async fn the_body_is_memoised_until_the_epoch_moves() {
    let app = test_app().await;
    legend(
        &app,
        "one",
        Legend {
            oracle: Some("o-1"),
            ..Legend::default()
        },
    )
    .await;
    let (_, _, before) = send(&app, get(URI)).await;
    assert_eq!(before["commanders"]["total"], 1);

    legend(
        &app,
        "two",
        Legend {
            oracle: Some("o-2"),
            ..Legend::default()
        },
    )
    .await;
    let (_, _, cached) = send(&app, get(URI)).await;
    assert_eq!(cached, before, "same epoch: the memo, not a recompute");

    app.state.analytics_cache.bump_prices("mtg").await;
    let (_, _, after) = send(&app, get(URI)).await;
    assert_eq!(after["commanders"]["total"], 2, "a bumped epoch recomputes");
}
