//! Tagger oracle (function) tags (issue #760), end to end through the real router — the
//! twin of `art_tags.rs` plus the search coverage `search.rs` carries for `art:`:
//!
//! - `/api/games/{game}/cards/{id}/oracle-tags` is publicly readable + shared-cacheable,
//!   keyed on the card's `oracle_id` (every printing of a card returns the same list),
//!   ordered rarest-tag first; an unknown game/card is a `no-store` 404.
//! - `/api/games/{game}/oracle-tags` lists the whole vocabulary without `q`, ranks `q`
//!   matches starts-with first, caps with `limit`, 404s an unknown game.
//! - `otag:` / `oracletag:` / `function:` match by gameplay identity against the seeded
//!   dummy tags — through the hierarchy, negated, combined, unknown = empty — and the same
//!   leaf filters a user's collection to the cards they hold.

use super::harness::*;
use crate::entities::{card, card_oracle_tag, oracle_tag};
use crate::test_support::url_encode;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, NotSet};

/// Insert a card carrying a specific (optional) `oracle_id`. Oracle tags join on the
/// gameplay identity, not the card row, so the card only needs to exist and resolve.
async fn insert_card_with_oracle(
    db: &sea_orm::DatabaseConnection,
    external_id: &str,
    oracle_id: Option<&str>,
) {
    let now = Utc::now();
    card::ActiveModel {
        game: Set(crate::scryfall::GAME.to_string()),
        external_id: Set(external_id.to_string()),
        oracle_id: Set(oracle_id.map(str::to_string)),
        name: Set(format!("Card {external_id}")),
        set_code: Set("tst".to_string()),
        set_name: Set("Test Set".to_string()),
        collector_number: Set("1".to_string()),
        lang: Set("en".to_string()),
        digital: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("insert card");
}

/// Insert an `oracle_tags` metadata row plus its `card_oracle_tags` mapping onto one
/// gameplay identity — the shape the ingest leaves behind after hierarchy expansion.
async fn insert_tag(
    db: &sea_orm::DatabaseConnection,
    slug: &str,
    label: &str,
    taggings_count: i32,
    oracle_id: &str,
) {
    oracle_tag::ActiveModel {
        id: NotSet,
        game: Set("mtg".to_string()),
        scryfall_id: Set(format!("tag-{slug}")),
        slug: Set(slug.to_string()),
        label: Set(label.to_string()),
        description: Set(None),
        taggings_count: Set(taggings_count),
        created_at: Set(Utc::now()),
    }
    .insert(db)
    .await
    .expect("insert oracle tag");

    card_oracle_tag::ActiveModel {
        id: NotSet,
        game: Set("mtg".to_string()),
        tag_slug: Set(slug.to_string()),
        oracle_id: Set(oracle_id.to_string()),
    }
    .insert(db)
    .await
    .expect("insert oracle tag mapping");
}

#[tokio::test]
async fn card_oracle_tags_are_publicly_readable_shared_cacheable_and_specific_first() {
    let app = test_app().await;
    let db = &app.state.db;

    // Two printings share one gameplay identity; a third card has its own; a fourth has
    // no oracle id at all.
    insert_card_with_oracle(db, "print-a", Some("ora-1")).await;
    insert_card_with_oracle(db, "print-b", Some("ora-1")).await;
    insert_card_with_oracle(db, "other", Some("ora-2")).await;
    insert_card_with_oracle(db, "oracleless", None).await;

    // Insert broadest-first to prove the endpoint re-orders by how many cards each tag
    // covers — the hierarchy ancestor (`removal`) must land behind the specific tag.
    insert_tag(db, "removal", "removal", 900, "ora-1").await;
    insert_tag(db, "spot-removal", "spot removal", 12, "ora-1").await;
    insert_tag(db, "ramp", "ramp", 400, "ora-2").await;

    let (status, headers, body) = send(&app, get("/api/games/mtg/cards/print-a/oracle-tags")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE),
        "card oracle tags must be browser + CDN cacheable"
    );
    let data = body["data"].as_array().unwrap();
    assert_eq!(data.len(), 2, "only this card's tags");
    // Rarest (most specific) first, in the OracleTagEntry wire shape.
    assert_eq!(data[0]["slug"], "spot-removal");
    assert_eq!(data[0]["label"], "spot removal");
    assert_eq!(data[0]["count"], 12);
    assert!(data[0]["description"].is_null());
    assert_eq!(data[1]["slug"], "removal");

    // Every printing of the same card returns the same tags (keyed on oracle id).
    let (_, _, body_b) = send(&app, get("/api/games/mtg/cards/print-b/oracle-tags")).await;
    assert_eq!(body_b["data"], body["data"]);

    // A different card sees only its own tag.
    let (_, _, body_other) = send(&app, get("/api/games/mtg/cards/other/oracle-tags")).await;
    assert_eq!(body_other["data"].as_array().unwrap().len(), 1);
    assert_eq!(body_other["data"][0]["slug"], "ramp");

    // A card with no gameplay identity -> a clean, cacheable empty list, not a 404.
    let (status, headers, body) =
        send(&app, get("/api/games/mtg/cards/oracleless/oracle-tags")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE)
    );
    assert_eq!(body["data"].as_array().unwrap().len(), 0);

    // The kinds never bleed: the art-tag read of the same card is empty.
    let (_, _, art) = send(&app, get("/api/games/mtg/cards/print-a/art-tags")).await;
    assert_eq!(art["data"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn unknown_game_and_card_oracle_tags_are_no_store_404s() {
    let app = test_app().await;
    insert_card_with_oracle(&app.state.db, "known", Some("ora-1")).await;

    for uri in [
        "/api/games/nope/cards/known/oracle-tags",
        "/api/games/mtg/cards/missing/oracle-tags",
        "/api/games/nope/oracle-tags",
    ] {
        let (status, headers, _) = send(&app, get(uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri} should 404");
        assert_eq!(
            cache_control(&headers),
            Some("no-store"),
            "{uri} 404 must be no-store"
        );
    }
}

/// The lookup endpoint over the seeded vocabulary: blank `q` returns the full
/// slug-ordered list (the tag-browser payload), `q` ranks starts-with matches first then
/// by card count, labels match too, `limit` caps and clamps, and the response is the
/// public catalog's cacheable shape.
#[tokio::test]
async fn oracle_tag_lookup_lists_and_ranks_tags() {
    let game = crate::scryfall::GAME;
    let app = test_app_with_catalog().await;

    let (status, headers, body) = send(&app, get(&format!("/api/games/{game}/oracle-tags"))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE)
    );
    let tags = body["data"].as_array().expect("data array");
    let slugs: Vec<&str> = tags.iter().filter_map(|t| t["slug"].as_str()).collect();
    let mut sorted = slugs.clone();
    sorted.sort_unstable();
    assert_eq!(slugs, sorted, "the full listing is slug-ordered: {body:?}");
    for expected in ["ramp", "removal", "card-draw", "spot-removal", "mana-rock"] {
        assert!(slugs.contains(&expected), "{expected} missing: {body:?}");
    }
    // Only oracle tags — never an art tag.
    assert!(!slugs.contains(&"relic"), "{body:?}");
    let ramp = tags.iter().find(|t| t["slug"] == "ramp").expect("ramp");
    assert_eq!(ramp["label"].as_str(), Some("ramp"));
    assert_eq!(ramp["count"].as_i64(), Some(2_412));

    // `re` prefixes `removal` and appears inside `spot-removal`: starts-with first, then
    // the contains-matches by count desc.
    let (status, _, body) = send(&app, get(&format!("/api/games/{game}/oracle-tags?q=re"))).await;
    assert_eq!(status, StatusCode::OK);
    let slugs: Vec<&str> = body["data"]
        .as_array()
        .expect("data")
        .iter()
        .filter_map(|t| t["slug"].as_str())
        .collect();
    assert_eq!(slugs, ["removal", "spot-removal"], "{body:?}");

    // Labels match too (`mana rock` has a space where the slug has a hyphen), and
    // `limit` caps the suggestions; an absurd limit is clamped, not an error.
    let (status, _, body) = send(
        &app,
        get(&format!("/api/games/{game}/oracle-tags?q=Mana%20R&limit=1")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let data = body["data"].as_array().expect("data");
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["slug"], "mana-rock");
    let (status, _, _) = send(
        &app,
        get(&format!("/api/games/{game}/oracle-tags?q=r&limit=100000")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

async fn total(app: &TestApp, q: &str) -> u64 {
    let game = crate::scryfall::GAME;
    let (status, _, body) = send(
        app,
        get(&format!("/api/games/{game}/cards?q={}", url_encode(q))),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{q}: {body:?}");
    body["total"].as_u64().expect("total")
}

/// `otag:` (and aliases) match by tagged **gameplay identity** against the seeded dummy
/// oracle tags: a tag matches every printing of a tagged card, a parent tag matches its
/// children's cards (the ingest-expanded hierarchy), negation stays total, the leaf
/// combines with others, and an unknown tag matches nothing (200, not 422).
#[tokio::test]
async fn oracle_tag_search_matches_by_card() {
    let app = test_app_with_catalog().await;
    let seeded_total = total(&app, "").await;

    // `ramp`: the White Sentinel, the Green Phoenix and both Reprinted Relic printings.
    for q in ["otag:ramp", "oracletag:ramp", "function:ramp", "otag:RAMP"] {
        assert_eq!(total(&app, q).await, 4, "{q}");
    }
    // The child tag narrows; the parent covers both of its children's cards.
    assert_eq!(total(&app, "otag:mana-rock").await, 3);
    assert_eq!(total(&app, "otag:spot-removal").await, 1);
    assert_eq!(total(&app, "otag:sweeper").await, 1);
    assert_eq!(total(&app, "otag:removal").await, 2);
    assert_eq!(total(&app, "otag:\"spot removal\"").await, 1, "label form");
    // Parent without one child: the other child's card.
    assert_eq!(total(&app, "otag:removal -otag:spot-removal").await, 1);
    // Combined with ordinary leaves: the ramp that is an artifact (Phoenix + relics).
    assert_eq!(total(&app, "otag:ramp t:artifact").await, 3);
    assert_eq!(total(&app, "otag:ramp or otag:counterspell").await, 5);
    // Negation is total: everything but the four ramp printings.
    assert_eq!(total(&app, "-otag:ramp").await, seeded_total - 4);
    assert_eq!(total(&app, "otag!=ramp").await, seeded_total - 4);
    // Unknown tag: an empty result, not an error (as `art:`).
    assert_eq!(total(&app, "otag:no-such-tag").await, 0);
    // Art and oracle tags are separate vocabularies.
    assert_eq!(total(&app, "art:ramp").await, 0);
    assert_eq!(total(&app, "otag:relic").await, 0);

    // The exact cards: `otag:card-draw` is the Red Wraith.
    let (_, _, body) = send(
        &app,
        get(&format!(
            "/api/games/mtg/cards?q={}",
            url_encode("otag:card-draw")
        )),
    )
    .await;
    assert_eq!(body["data"][0]["name"], "Dummy Red Wraith", "{body:?}");
}

/// The compiler is shared with the holdings search, so `otag:` filters a collection to
/// the held cards carrying the tag — the issue's "ramp in Golgari under $2 that I own".
#[tokio::test]
async fn oracle_tag_search_filters_a_collection_to_held_cards() {
    let app = test_app_with_catalog().await;
    let (token, _) = register(&app, "ramper@example.com", "password123").await;

    // Held: the White Sentinel (ramp, white, $0.25), the Green Phoenix (ramp, green,
    // $1.25), the Black Golem (removal) and a Reprinted Relic printing (ramp, colourless,
    // $20). Not held: the other relic printing.
    for id in [
        "dummy-dmb-0001",
        "dummy-dmb-0005",
        "dummy-dmb-0003",
        "dummy-dmb-0080",
    ] {
        let (status, _, body) = send(
            &app,
            json_with_bearer(
                "PUT",
                &format!("/api/collection/mtg/cards/{id}"),
                &token,
                json!({ "quantity": 1, "foil_quantity": 0 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "hold {id}: {body:?}");
    }

    let held = |q: &'static str| {
        let app = &app;
        let token = &token;
        async move {
            let (status, _, body) = send(
                app,
                get_with_bearer(
                    &format!("/api/collection/mtg?q={}&page_size=50", url_encode(q)),
                    token,
                ),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{q}: {body:?}");
            let mut ids: Vec<String> = body["data"]
                .as_array()
                .expect("data")
                .iter()
                .map(|row| row["card"]["id"].as_str().expect("card id").to_string())
                .collect();
            ids.sort_unstable();
            ids
        }
    };

    // Every held ramp card — the unheld relic printing never appears.
    assert_eq!(
        held("otag:ramp").await,
        ["dummy-dmb-0001", "dummy-dmb-0005", "dummy-dmb-0080"]
    );
    // Narrowed to Golgari colour identity under $2: only the Phoenix.
    assert_eq!(held("otag:ramp id<=bg usd<2").await, ["dummy-dmb-0005"]);
    assert_eq!(held("function:removal").await, ["dummy-dmb-0003"]);
    assert!(held("otag:no-such-tag").await.is_empty());
}

/// The Reprinted Relic's oracle id, which the dummy seed tags `mana-rock` + `ramp` and hangs
/// its rulings off (`scryfall/dummy/catalog.rs`).
const RELIC_ORACLE: &str = "dummy-oracle-reprint-0001";
/// The seeded relic printings, in either set.
const RELIC_PRINTINGS: [&str; 2] = ["dummy-dmb-0080", "dummy-dmu-0013"];
/// The reversible printing the tests below add, and its own (otherwise empty) set code.
pub(super) const REVERSIBLE_RELIC: &str = "revrelic";
const REVERSIBLE_SET: &str = "rvx";

/// Add a `reversible_card` printing of the seeded Reprinted Relic, shaped as the catalog
/// stores one (issue #769): Scryfall's top level carries no `oracle_id`, so the mapper takes
/// the first face's — the relic's own — and the row repeats the card's name either side of a
/// `//`, with no top-level type line or mana value (they live on the faces).
pub(super) async fn insert_reversible_relic(db: &sea_orm::DatabaseConnection) {
    let now = Utc::now();
    card::ActiveModel {
        game: Set(crate::scryfall::GAME.to_string()),
        external_id: Set(REVERSIBLE_RELIC.to_string()),
        oracle_id: Set(Some(RELIC_ORACLE.to_string())),
        name: Set("Dummy Reprinted Relic // Dummy Reprinted Relic".to_string()),
        layout: Set(Some("reversible_card".to_string())),
        set_code: Set(REVERSIBLE_SET.to_string()),
        set_name: Set("Reversible Test Set".to_string()),
        collector_number: Set("1".to_string()),
        lang: Set("en".to_string()),
        digital: Set(false),
        card_faces: Set(Some(
            r#"[{"name":"Dummy Reprinted Relic","type_line":"Artifact"},{"name":"Dummy Reprinted Relic","type_line":"Artifact"}]"#
                .to_string(),
        )),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("insert reversible printing");
}

/// A reversible printing carries its card's oracle tags (issue #769): `otag:` matches it,
/// `-otag:` excludes it, and its card read lists exactly what the card's other printings do.
#[tokio::test]
async fn a_reversible_printing_carries_its_cards_oracle_tags() {
    let app = test_app_with_catalog().await;
    let seeded_total = total(&app, "").await;
    insert_reversible_relic(&app.state.db).await;

    let set = format!("set:{REVERSIBLE_SET}");
    assert_eq!(
        total(&app, &set).await,
        1,
        "the reversible printing is listed"
    );
    assert_eq!(total(&app, &format!("{set} otag:ramp")).await, 1);
    assert_eq!(total(&app, &format!("{set} otag:mana-rock")).await, 1);
    assert_eq!(total(&app, &format!("{set} -otag:ramp")).await, 0);
    // The catalog-wide counts move by exactly this printing.
    assert_eq!(total(&app, "otag:ramp").await, 5);
    assert_eq!(total(&app, "-otag:ramp").await, seeded_total + 1 - 5);

    let tags_of = |id: &'static str| {
        let app = &app;
        async move {
            let (status, _, body) =
                send(app, get(&format!("/api/games/mtg/cards/{id}/oracle-tags"))).await;
            assert_eq!(status, StatusCode::OK, "{id}: {body:?}");
            body["data"].clone()
        }
    };
    let reversible = tags_of(REVERSIBLE_RELIC).await;
    let slugs: Vec<&str> = reversible
        .as_array()
        .expect("data")
        .iter()
        .filter_map(|t| t["slug"].as_str())
        .collect();
    assert_eq!(slugs, ["mana-rock", "ramp"], "{reversible:?}");
    for printing in RELIC_PRINTINGS {
        assert_eq!(tags_of(printing).await, reversible, "{printing}");
    }
}

/// The same oracle id makes it a full member of its card's group (issue #769): `/prints`
/// lists it among the card's printings and it lists them, its rulings are the card's, and
/// `prints:` / `unique:cards` count and fold it with them.
#[tokio::test]
async fn a_reversible_printing_is_a_member_of_its_cards_printings() {
    let app = test_app_with_catalog().await;
    let unique_ramp = total(&app, "otag:ramp unique:cards").await;
    insert_reversible_relic(&app.state.db).await;

    let prints_of = |id: &'static str| {
        let app = &app;
        async move {
            let (status, _, body) =
                send(app, get(&format!("/api/games/mtg/cards/{id}/prints"))).await;
            assert_eq!(status, StatusCode::OK, "{id}: {body:?}");
            let mut ids: Vec<String> = body["data"]
                .as_array()
                .expect("data")
                .iter()
                .map(|c| c["id"].as_str().expect("id").to_string())
                .collect();
            ids.sort_unstable();
            ids
        }
    };
    assert_eq!(prints_of(REVERSIBLE_RELIC).await, RELIC_PRINTINGS);
    for printing in RELIC_PRINTINGS {
        assert!(
            prints_of(printing)
                .await
                .contains(&REVERSIBLE_RELIC.to_string()),
            "{printing} lists the reversible printing"
        );
    }

    // Rulings key on the oracle id too: the reversible printing answers the card's.
    let rulings_of = |id: &'static str| {
        let app = &app;
        async move {
            let (status, _, body) =
                send(app, get(&format!("/api/games/mtg/cards/{id}/rulings"))).await;
            assert_eq!(status, StatusCode::OK, "{id}: {body:?}");
            body
        }
    };
    let rulings = rulings_of(REVERSIBLE_RELIC).await;
    assert!(
        !rulings["data"].as_array().expect("data").is_empty(),
        "{rulings:?}"
    );
    assert_eq!(rulings, rulings_of(RELIC_PRINTINGS[0]).await);

    // Three printings of the card now, and one card: `prints=3` keeps the reversible one
    // (never the NULL-oracle fixed count of 1), and `unique:cards` folds it into its card.
    let set = format!("set:{REVERSIBLE_SET}");
    assert_eq!(total(&app, &format!("{set} prints=3")).await, 1);
    assert_eq!(total(&app, &format!("{set} prints=1")).await, 0);
    assert_eq!(total(&app, &format!("{set} sets=3")).await, 1);
    assert_eq!(total(&app, "otag:ramp unique:cards").await, unique_ramp);
}
