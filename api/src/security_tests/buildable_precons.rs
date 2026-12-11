//! "What can I build" (issue #762, part 2), driven through the real router over a hand-built
//! catalog whose every number is known: `GET /api/collection/{game}/buildable/precons` (the
//! precons ranked against the caller's collection — copies of the deck proper, owned by
//! identity over any printing and finish capped per card, basic lands split out of the share,
//! the missing cost at the cheapest printing with unpriced cards counted, never $0; the
//! browse's filters and paging; both orders), `…/{slug}` (the missing cards as needed-list
//! rows, agreeing with the ranking row) and `…/{slug}/buy-list`; cross-user isolation; the
//! analytics cache following a collection write and a precon rebuild; credentials (401, a
//! read-only key reads); the Analytics rate class; and the public precon payload staying
//! anonymous, CDN-cached and free of any per-user field.

use chrono::Utc;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, DatabaseConnection};

use super::decks::create_key;
use super::harness::*;
use crate::entities::{card, precon_deck, precon_deck_card};

const PW: &str = "correct-horse-battery-staple";

/// The Commander precon: Mana Crypt (foil) in the command zone; Sol Ring ×2 (one regular
/// printing, one foil of another), 10 Forests, 2 Wastes, a Command Tower and an unpriced,
/// oracle-less Odd Card in the main; 5 Command Towers on the sideboard (never counted).
pub(super) const ALPHA: &str = "alpha-commander-bld";
/// A starter: one Sol Ring and one Command Tower.
pub(super) const BRAVO: &str = "bravo-starter-bld";
/// A Jumpstart theme of nothing but 4 Forests.
pub(super) const CHARLIE: &str = "charlie-lands-bld";

/// Card external ids of the fixture.
pub(super) const SOL_A: &str = "bld-sol-a";
pub(super) const SOL_B: &str = "bld-sol-b";
pub(super) const FOREST: &str = "bld-forest";
pub(super) const WASTES: &str = "bld-wastes";
pub(super) const TOWER: &str = "bld-tower";
pub(super) const CRYPT: &str = "bld-crypt";
/// A cheaper Mana Crypt reprint no precon lists — the catalog-wide floor.
pub(super) const CRYPT_REPRINT: &str = "bld-crypt-b";
pub(super) const ODD: &str = "bld-odd";

#[allow(clippy::too_many_arguments)]
async fn insert_card(
    db: &DatabaseConnection,
    external_id: &str,
    oracle_id: Option<&str>,
    name: &str,
    type_line: &str,
    usd: Option<&str>,
    usd_foil: Option<&str>,
    tcgplayer_id: Option<i32>,
) -> i32 {
    let now = Utc::now();
    card::ActiveModel {
        game: Set("mtg".to_string()),
        external_id: Set(external_id.to_string()),
        oracle_id: Set(oracle_id.map(str::to_string)),
        name: Set(name.to_string()),
        type_line: Set(Some(type_line.to_string())),
        set_code: Set("bld".to_string()),
        set_name: Set("Build Set".to_string()),
        collector_number: Set(external_id.to_string()),
        lang: Set("en".to_string()),
        digital: Set(false),
        price_usd: Set(usd.map(str::to_string)),
        price_usd_foil: Set(usd_foil.map(str::to_string)),
        tcgplayer_id: Set(tcgplayer_id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("insert card")
    .id
}

/// Insert a precon and its rows: `(board, card id, quantity, foil)`.
pub(super) async fn insert_precon(
    db: &DatabaseConnection,
    slug: &str,
    name: &str,
    deck_type: &str,
    rows: &[(&str, i32, i32, bool)],
) {
    let now = Utc::now();
    let precon = precon_deck::ActiveModel {
        game: Set("mtg".to_string()),
        slug: Set(slug.to_string()),
        name: Set(name.to_string()),
        set_code: Set("bld".to_string()),
        deck_type: Set(deck_type.to_string()),
        released_at: Set(Some("2026-01-01".to_string())),
        color_identity: Set(Some(String::new())),
        card_count: Set(rows
            .iter()
            .filter(|(board, ..)| *board != "side")
            .map(|(_, _, q, _)| q)
            .sum()),
        sideboard_count: Set(0),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("insert precon");
    for (position, (board, card_id, quantity, foil)) in rows.iter().enumerate() {
        precon_deck_card::ActiveModel {
            precon_deck_id: Set(precon.id),
            card_id: Set(*card_id),
            board: Set((*board).to_string()),
            quantity: Set(*quantity),
            foil: Set(*foil),
            position: Set(position as i32),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("insert precon card");
    }
}

/// The fixture catalog: the cards and the three precons above.
pub(super) async fn seed_buildable(db: &DatabaseConnection) {
    let sol_a = insert_card(
        db,
        SOL_A,
        Some("o-sol"),
        "Sol Ring",
        "Artifact",
        Some("1.50"),
        None,
        Some(101),
    )
    .await;
    let sol_b = insert_card(
        db,
        SOL_B,
        Some("o-sol"),
        "Sol Ring",
        "Artifact",
        Some("3.00"),
        Some("5.00"),
        Some(102),
    )
    .await;
    let forest = insert_card(
        db,
        FOREST,
        Some("o-forest"),
        "Forest",
        "Basic Land — Forest",
        Some("0.10"),
        None,
        None,
    )
    .await;
    let wastes = insert_card(
        db,
        WASTES,
        Some("o-wastes"),
        "Wastes",
        "Basic Land",
        Some("0.25"),
        None,
        None,
    )
    .await;
    let tower = insert_card(
        db,
        TOWER,
        Some("o-tower"),
        "Command Tower",
        "Land",
        Some("0.40"),
        None,
        None,
    )
    .await;
    let crypt = insert_card(
        db,
        CRYPT,
        Some("o-crypt"),
        "Mana Crypt",
        "Artifact",
        Some("150.00"),
        Some("180.00"),
        Some(103),
    )
    .await;
    insert_card(
        db,
        CRYPT_REPRINT,
        Some("o-crypt"),
        "Mana Crypt",
        "Artifact",
        Some("90.00"),
        None,
        None,
    )
    .await;
    let odd = insert_card(
        db,
        ODD,
        None,
        "Odd Card",
        "Creature — Elf",
        None,
        None,
        None,
    )
    .await;
    insert_precon(
        db,
        ALPHA,
        "Alpha Commander",
        "Commander Deck",
        &[
            ("commander", crypt, 1, true),
            ("main", sol_a, 1, false),
            ("main", sol_b, 1, true),
            ("main", forest, 10, false),
            ("main", wastes, 2, false),
            ("main", tower, 1, false),
            ("main", odd, 1, false),
            ("side", tower, 5, false),
        ],
    )
    .await;
    insert_precon(
        db,
        BRAVO,
        "Bravo Starter",
        "Starter Deck",
        &[("main", sol_a, 1, false), ("main", tower, 1, false)],
    )
    .await;
    insert_precon(
        db,
        CHARLIE,
        "Charlie Lands",
        "Jumpstart",
        &[("main", forest, 4, false)],
    )
    .await;
}

/// An app over the fixture catalog alone.
async fn buildable_app() -> TestApp {
    let app = test_app().await;
    seed_buildable(&app.state.db).await;
    app
}

/// Set the caller's absolute regular + foil counts of a card.
pub(super) async fn hold(app: &TestApp, token: &str, card: &str, regular: i64, foil: i64) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/collection/mtg/cards/{card}"),
            token,
            json!({ "quantity": regular, "foil_quantity": foil }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "hold {card}: {body:?}");
}

/// The fixture collection: two Sol Rings (as foils of the second printing — any printing,
/// any finish covers the list's), 3 Forests, one Command Tower.
pub(super) async fn hold_fixture(app: &TestApp, token: &str) {
    hold(app, token, SOL_B, 0, 2).await;
    hold(app, token, FOREST, 3, 0).await;
    hold(app, token, TOWER, 1, 0).await;
}

async fn read(app: &TestApp, token: &str, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(app, get_with_bearer(uri, token)).await;
    (status, body)
}

/// The slugs of a ranking page, in order.
pub(super) fn slugs(page: &Value) -> Vec<String> {
    page["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|row| row["precon"]["slug"].as_str().expect("slug").to_string())
        .collect()
}

/// The ranking row of `slug`.
fn row<'a>(page: &'a Value, slug: &str) -> &'a Value {
    page["data"]
        .as_array()
        .expect("data")
        .iter()
        .find(|row| row["precon"]["slug"] == slug)
        .unwrap_or_else(|| panic!("{slug} ranked: {page:?}"))
}

#[tokio::test]
async fn the_ranking_counts_copies_by_identity_splits_basics_and_counts_unpriced() {
    let app = buildable_app().await;
    let (access, _) = register(&app, "build@example.com", PW).await;
    hold_fixture(&app, &access).await;

    let (status, headers, page) = send(
        &app,
        get_with_bearer("/api/collection/mtg/buildable/precons", &access),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    assert_eq!(
        (&page["total"], &page["page"], &page["has_more"]),
        (&json!(3), &json!(1), &json!(false))
    );
    // By the share of non-basic cards held: Bravo complete, Charlie (basics only — its share
    // is over every card) 3 of 4, Alpha 3 of 5.
    assert_eq!(slugs(&page), [BRAVO, CHARLIE, ALPHA]);

    let alpha = row(&page, ALPHA);
    // 17 copies (the sideboard's five Towers never count): Crypt 1, Sol Ring 2, Forest 10,
    // Wastes 2, Tower 1, Odd 1. Owned: both Sol Rings (foils of another printing), 3 of the
    // Forests (capped: never more than the list wants), the Tower.
    assert_eq!(
        (&alpha["total"], &alpha["owned"], &alpha["missing_count"]),
        (&json!(17), &json!(6), &json!(11))
    );
    assert_eq!(alpha["missing_cards"], 4, "Crypt, Forest, Wastes, Odd");
    // Basics — the Forests and Wastes ("Basic Land") — are out of the share.
    assert_eq!(
        (
            &alpha["nonbasic_total"],
            &alpha["nonbasic_owned"],
            &alpha["nonbasic_missing_count"]
        ),
        (&json!(5), &json!(3), &json!(2))
    );
    assert_eq!(alpha["share"], 0.6);
    // The Crypt at its cheapest printing anywhere ($90 — a reprint the list doesn't run),
    // 7 Forests at $0.10, 2 Wastes at $0.25; the Odd Card has no price and is counted.
    assert_eq!(alpha["missing_cheapest_usd"], "91.20");
    assert_eq!(alpha["missing_unpriced_cards"], 1);
    // The tile is the public precon tile.
    assert_eq!(alpha["precon"]["name"], "Alpha Commander");
    assert_eq!(alpha["precon"]["deck_type"], "Commander Deck");
    assert!(
        alpha["precon"].get("id").is_none(),
        "internal ids never reach the wire"
    );

    let bravo = row(&page, BRAVO);
    assert_eq!(
        (&bravo["owned"], &bravo["total"], &bravo["share"]),
        (&json!(2), &json!(2), &json!(1.0))
    );
    // Nothing missing: no cost, never "0.00".
    assert_eq!(bravo["missing_cheapest_usd"], Value::Null);
    assert_eq!(bravo["missing_unpriced_cards"], 0);

    let charlie = row(&page, CHARLIE);
    assert_eq!(
        (&charlie["nonbasic_total"], &charlie["share"]),
        (&json!(0), &json!(0.75))
    );
    assert_eq!(charlie["missing_cheapest_usd"], "0.10");
}

#[tokio::test]
async fn cost_orders_by_what_finishing_costs_and_an_unpriced_floor_comes_last() {
    let app = buildable_app().await;
    let (access, _) = register(&app, "build-cost@example.com", PW).await;
    hold_fixture(&app, &access).await;

    let (status, page) = read(
        &app,
        &access,
        "/api/collection/mtg/buildable/precons?sort=cost",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page:?}");
    // Bravo complete, Charlie $0.10, Alpha last: its $91.20 is a floor (the Odd Card).
    assert_eq!(slugs(&page), [BRAVO, CHARLIE, ALPHA]);
    // Nothing held at all: every list is missing everything — Bravo $1.90 known, Charlie
    // $0.40 known, Alpha a floor.
    let (other, _) = register(&app, "build-cost-empty@example.com", PW).await;
    let (_, page) = read(
        &app,
        &other,
        "/api/collection/mtg/buildable/precons?sort=cost",
    )
    .await;
    assert_eq!(slugs(&page), [CHARLIE, BRAVO, ALPHA]);
    assert_eq!(
        row(&page, BRAVO)["missing_cheapest_usd"],
        "1.90",
        "Sol Ring $1.50 + Tower $0.40"
    );
    // An unknown sort is a bad request, never a silent default.
    let (status, _) = read(
        &app,
        &access,
        "/api/collection/mtg/buildable/precons?sort=price",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_ranking_takes_the_browse_filters_and_pages() {
    let app = buildable_app().await;
    let (access, _) = register(&app, "build-filter@example.com", PW).await;
    hold_fixture(&app, &access).await;
    let base = "/api/collection/mtg/buildable/precons";

    let (_, page) = read(&app, &access, &format!("{base}?type=Commander%20Deck")).await;
    assert_eq!(slugs(&page), [ALPHA]);
    let (_, page) = read(&app, &access, &format!("{base}?q=lands%20charlie")).await;
    assert_eq!(slugs(&page), [CHARLIE]);
    let (_, page) = read(&app, &access, &format!("{base}?set=BLD&q=bravo")).await;
    assert_eq!(slugs(&page), [BRAVO]);
    let (_, page) = read(&app, &access, &format!("{base}?set=zzz")).await;
    assert_eq!((&page["total"], &page["data"]), (&json!(0), &json!([])));

    // Paging: one a page, the exact total, has_more until the last.
    let (_, page) = read(&app, &access, &format!("{base}?page_size=1&page=2")).await;
    assert_eq!(slugs(&page), [CHARLIE]);
    assert_eq!(
        (&page["total"], &page["page_size"], &page["has_more"]),
        (&json!(3), &json!(1), &json!(true))
    );
    let (_, page) = read(&app, &access, &format!("{base}?page_size=1&page=3")).await;
    assert_eq!(
        (slugs(&page), &page["has_more"]),
        (vec![ALPHA.to_string()], &json!(false))
    );
    // The browse's bounds: a page size past the cap clamps to 200, a page past the end is
    // empty, an absurd page clamps rather than overflowing.
    let (_, page) = read(&app, &access, &format!("{base}?page_size=5000")).await;
    assert_eq!(page["page_size"], 200);
    let (_, page) = read(&app, &access, &format!("{base}?page=99")).await;
    assert_eq!(
        (&page["data"], &page["has_more"]),
        (&json!([]), &json!(false))
    );
    let (status, _) = read(&app, &access, &format!("{base}?page=18446744073709551615")).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = read(&app, &access, "/api/collection/nope/buildable/precons").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// `(card id, needed, required, owned)` per missing-card row.
fn needs(body: &Value) -> Vec<(String, i64, i64, i64)> {
    body["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|row| {
            (
                row["card"]["id"].as_str().expect("id").to_string(),
                row["needed"].as_i64().expect("needed"),
                row["required"].as_i64().expect("required"),
                row["owned"].as_i64().expect("owned"),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_detail_is_the_needed_fold_and_agrees_with_the_ranking_row() {
    let app = buildable_app().await;
    let (access, _) = register(&app, "build-detail@example.com", PW).await;
    hold_fixture(&app, &access).await;

    let (status, headers, detail) = send(
        &app,
        get_with_bearer(
            &format!("/api/collection/mtg/buildable/precons/{ALPHA}"),
            &access,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    // By name: the Forests, the Crypt, the Odd Card, the Wastes — each the needed list's row.
    assert_eq!(
        needs(&detail),
        [
            (FOREST.to_string(), 7, 10, 3),
            (CRYPT.to_string(), 1, 1, 0),
            (ODD.to_string(), 1, 1, 0),
            (WASTES.to_string(), 2, 2, 0),
        ]
    );
    for entry in detail["data"].as_array().unwrap() {
        assert_eq!(
            entry["decks"],
            json!([]),
            "a precon is no deck of the caller's"
        );
    }
    let crypt = &detail["data"][1];
    // Priced as the list holds it (a foil Crypt) and at the cheapest printing anywhere.
    assert_eq!(
        (&crypt["held_usd"], &crypt["cheapest_usd"]),
        (&json!("180.00"), &json!("90.00"))
    );
    assert_eq!(
        detail["data"][2]["cheapest_usd"],
        Value::Null,
        "unpriced, never $0"
    );

    // The summary is the ranking's row, and the totals are its missing figures.
    let (_, page) = read(&app, &access, "/api/collection/mtg/buildable/precons").await;
    assert_eq!(&detail["summary"], row(&page, ALPHA));
    let summary = &detail["summary"];
    let totals = &detail["totals"];
    assert_eq!(totals["copies"], summary["missing_count"]);
    assert_eq!(totals["cards"], summary["missing_cards"]);
    assert_eq!(totals["cheapest_usd"], summary["missing_cheapest_usd"]);
    assert_eq!(
        totals["cheapest_unpriced_cards"],
        summary["missing_unpriced_cards"]
    );

    // A complete precon: an empty list, no cost.
    let (_, bravo) = read(
        &app,
        &access,
        &format!("/api/collection/mtg/buildable/precons/{BRAVO}"),
    )
    .await;
    assert_eq!(
        (&bravo["data"], &bravo["totals"]["cheapest_usd"]),
        (&json!([]), &Value::Null)
    );

    // The buy list: the same shortfall as bulk-buy rows (regular copies), no products.
    let (status, list) = read(
        &app,
        &access,
        &format!("/api/collection/mtg/buildable/precons/{ALPHA}/buy-list"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    let rows: Vec<(String, i64, i64, Value)> = list["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .map(|r| {
            (
                r["card_id"].as_str().unwrap().to_string(),
                r["quantity"].as_i64().unwrap(),
                r["foil_quantity"].as_i64().unwrap(),
                r["tcgplayer_id"].clone(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (FOREST.to_string(), 7, 0, Value::Null),
            (CRYPT.to_string(), 1, 0, json!(103)),
            (ODD.to_string(), 1, 0, Value::Null),
            (WASTES.to_string(), 2, 0, Value::Null),
        ]
    );
    assert_eq!(
        (&list["products"], &list["truncated"], &list["total_cards"]),
        (&json!([]), &json!(false), &json!(4))
    );

    // Basic or not is each precon's own call, so the summary still equals the ranking row
    // when two precons run one identity through printings that disagree. Delta runs Forest
    // as a printing with no type line anywhere (not basic for Delta) while Alpha and Charlie
    // run the basic printing; Echo runs Wastes as a reversible printing whose type line is
    // only on its faces (basic, read off the first face, as deck analysis reads it).
    let db = &app.state.db;
    let untyped = |external_id: &str, oracle: &str, name: &str, faces: Option<&str>| {
        let now = Utc::now();
        card::ActiveModel {
            game: Set("mtg".to_string()),
            external_id: Set(external_id.to_string()),
            oracle_id: Set(Some(oracle.to_string())),
            name: Set(name.to_string()),
            type_line: Set(None),
            card_faces: Set(faces.map(str::to_string)),
            set_code: Set("bld".to_string()),
            set_name: Set("Build Set".to_string()),
            collector_number: Set(external_id.to_string()),
            lang: Set("en".to_string()),
            digital: Set(false),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
    };
    let bare_forest = untyped("bld-forest-bare", "o-forest", "Forest // Forest", None)
        .insert(db)
        .await
        .expect("insert card")
        .id;
    let faces = r#"[{"name":"Wastes","type_line":"Basic Land"},{"name":"Wastes","type_line":"Basic Land"}]"#;
    let reversible_wastes = untyped(
        "bld-wastes-rev",
        "o-wastes",
        "Wastes // Wastes",
        Some(faces),
    )
    .insert(db)
    .await
    .expect("insert card")
    .id;
    insert_precon(
        db,
        "delta-bare-bld",
        "Delta Bare",
        "Starter Deck",
        &[("main", bare_forest, 2, false)],
    )
    .await;
    insert_precon(
        db,
        "echo-reversible-bld",
        "Echo Reversible",
        "Starter Deck",
        &[("main", reversible_wastes, 2, false)],
    )
    .await;
    let (_, page) = read(&app, &access, "/api/collection/mtg/buildable/precons").await;
    for slug in [
        ALPHA,
        BRAVO,
        CHARLIE,
        "delta-bare-bld",
        "echo-reversible-bld",
    ] {
        let (status, detail) = read(
            &app,
            &access,
            &format!("/api/collection/mtg/buildable/precons/{slug}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{slug}: {detail:?}");
        assert_eq!(&detail["summary"], row(&page, slug), "{slug}");
    }
    // Delta's Forests are its non-basic cards (3 held cover 2); Echo's Wastes are basic.
    let delta = row(&page, "delta-bare-bld");
    assert_eq!(
        (
            &delta["nonbasic_total"],
            &delta["nonbasic_owned"],
            &delta["share"]
        ),
        (&json!(2), &json!(2), &json!(1.0))
    );
    let echo = row(&page, "echo-reversible-bld");
    assert_eq!(
        (&echo["total"], &echo["nonbasic_total"], &echo["share"]),
        (&json!(2), &json!(0), &json!(0.0))
    );

    // Unknown precon or game: the precon routes' 404.
    for uri in [
        "/api/collection/mtg/buildable/precons/no-such-deck".to_string(),
        "/api/collection/mtg/buildable/precons/no-such-deck/buy-list".to_string(),
        format!("/api/collection/nope/buildable/precons/{ALPHA}"),
    ] {
        let (status, body) = read(&app, &access, &uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {body:?}");
    }
}

#[tokio::test]
async fn only_the_callers_collection_is_read() {
    let app = buildable_app().await;
    let (alice, _) = register(&app, "build-alice@example.com", PW).await;
    let (bob, _) = register(&app, "build-bob@example.com", PW).await;
    hold_fixture(&app, &alice).await;
    // Bob holds the Crypt and every Wastes; none of it is Alice's.
    hold(&app, &bob, CRYPT, 1, 0).await;
    hold(&app, &bob, WASTES, 2, 0).await;

    let (_, page) = read(&app, &alice, "/api/collection/mtg/buildable/precons").await;
    assert_eq!(row(&page, ALPHA)["owned"], 6);
    let (_, detail) = read(
        &app,
        &alice,
        &format!("/api/collection/mtg/buildable/precons/{ALPHA}"),
    )
    .await;
    assert!(needs(&detail).iter().any(|(card, ..)| card == CRYPT));

    let (_, page) = read(&app, &bob, "/api/collection/mtg/buildable/precons").await;
    let alpha = row(&page, ALPHA);
    assert_eq!(
        (&alpha["owned"], &alpha["nonbasic_owned"]),
        (&json!(3), &json!(1))
    );
    let (_, detail) = read(
        &app,
        &bob,
        &format!("/api/collection/mtg/buildable/precons/{ALPHA}"),
    )
    .await;
    assert!(
        !needs(&detail)
            .iter()
            .any(|(card, ..)| card == CRYPT || card == WASTES)
    );
}

#[tokio::test]
async fn the_cached_ranking_follows_a_collection_write_and_a_precon_rebuild() {
    let app = buildable_app().await;
    let (access, _) = register(&app, "build-cache@example.com", PW).await;
    hold_fixture(&app, &access).await;
    let uri = "/api/collection/mtg/buildable/precons";

    let (_, before) = read(&app, &access, uri).await;
    assert_eq!(row(&before, ALPHA)["owned"], 6);
    // The same request again is the cached body.
    let (_, again) = read(&app, &access, uri).await;
    assert_eq!(before, again);

    // A collection write bumps the holdings version: the next read is fresh.
    hold(&app, &access, CRYPT_REPRINT, 1, 0).await;
    let (_, after) = read(&app, &access, uri).await;
    let alpha = row(&after, ALPHA);
    assert_eq!(
        (&alpha["owned"], &alpha["missing_cheapest_usd"]),
        (&json!(7), &json!("1.20"))
    );

    // A precon written by the sync (no user write, no price-epoch bump yet) is a new catalog
    // version: it reaches the ranking at once.
    let tower = {
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
        crate::entities::prelude::Card::find()
            .filter(card::Column::ExternalId.eq(TOWER))
            .one(&app.state.db)
            .await
            .unwrap()
            .unwrap()
            .id
    };
    insert_precon(
        &app.state.db,
        "delta-tower-bld",
        "Delta Tower",
        "Jumpstart",
        &[("main", tower, 1, false)],
    )
    .await;
    let (_, rebuilt) = read(&app, &access, uri).await;
    assert_eq!(rebuilt["total"], 4);
    assert_eq!(row(&rebuilt, "delta-tower-bld")["share"], 1.0);
}

#[tokio::test]
async fn a_precon_with_nothing_in_the_deck_proper_is_not_ranked() {
    let app = buildable_app().await;
    let (access, _) = register(&app, "build-empty@example.com", PW).await;
    let tower = {
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
        crate::entities::prelude::Card::find()
            .filter(card::Column::ExternalId.eq(TOWER))
            .one(&app.state.db)
            .await
            .unwrap()
            .unwrap()
            .id
    };
    // Only a sideboard: nothing to build.
    insert_precon(
        &app.state.db,
        "echo-side-bld",
        "Echo Side",
        "Jumpstart",
        &[("side", tower, 2, false)],
    )
    .await;
    let (_, page) = read(&app, &access, "/api/collection/mtg/buildable/precons").await;
    assert!(
        !slugs(&page).contains(&"echo-side-bld".to_string()),
        "{page:?}"
    );
    // Its detail still answers, with nothing missing.
    let (status, detail) = read(
        &app,
        &access,
        "/api/collection/mtg/buildable/precons/echo-side-bld",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&detail["summary"]["total"], &detail["data"]),
        (&json!(0), &json!([]))
    );
}

#[tokio::test]
async fn the_reads_need_a_credential_any_key_may_read_and_the_class_is_analytics() {
    let app = buildable_app().await;
    let (access, _) = register(&app, "build-auth@example.com", PW).await;
    for uri in [
        "/api/collection/mtg/buildable/precons".to_string(),
        format!("/api/collection/mtg/buildable/precons/{ALPHA}"),
        format!("/api/collection/mtg/buildable/precons/{ALPHA}/buy-list"),
    ] {
        let (status, headers, _) = send(&app, get(&uri)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(cache_control(&headers), Some("no-store"));
    }

    // Reads: a read-only key may call them.
    let read_only = create_key(&app, &access, "read").await;
    for uri in [
        "/api/collection/mtg/buildable/precons".to_string(),
        format!("/api/collection/mtg/buildable/precons/{ALPHA}"),
        format!("/api/collection/mtg/buildable/precons/{ALPHA}/buy-list"),
    ] {
        let (status, body) = read(&app, &read_only, &uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body:?}");
    }

    // The per-user Analytics class: a burst of 30 (the three calls above spent three; a
    // refilled cell may let one or two more through), shared across the three routes and
    // with the collection's other analytics, while a General-class read still answers.
    let mut passed = 3;
    loop {
        let (status, _) = read(
            &app,
            &access,
            &format!("/api/collection/mtg/buildable/precons/{ALPHA}"),
        )
        .await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
        assert_eq!(status, StatusCode::OK);
        passed += 1;
        assert!(passed < 40, "the Analytics class never limited the route");
    }
    assert!((30..=32).contains(&passed), "{passed}");
    for uri in [
        "/api/collection/mtg/buildable/precons",
        "/api/collection/mtg/breakdown",
        "/api/decks/mtg/needed/buy-list",
    ] {
        let (status, _) = read(&app, &access, uri).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{uri}");
    }
    let (status, _) = read(&app, &access, "/api/collection/mtg/summary").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn the_public_precon_payload_stays_anonymous_and_carries_no_per_user_field() {
    let app = buildable_app().await;
    let (access, _) = register(&app, "build-public@example.com", PW).await;
    hold_fixture(&app, &access).await;

    // The tile keys the public list has always carried — and nothing the ranking adds.
    let tile_keys = [
        "card_count",
        "color_identity",
        "deck_type",
        "face_card",
        "game",
        "name",
        "price_usd",
        "released_at",
        "set_code",
        "set_name",
        "sideboard_count",
        "slug",
    ];
    for token in [None, Some(access.as_str())] {
        let request = match token {
            Some(token) => get_with_bearer("/api/games/mtg/precons", token),
            None => get("/api/games/mtg/precons"),
        };
        let (status, headers, body) = send(&app, request).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            cache_control(&headers),
            Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE),
            "the public list stays CDN-cacheable, signed in or not"
        );
        for tile in body["data"].as_array().expect("data") {
            let mut keys: Vec<&str> = tile
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            keys.sort_unstable();
            assert_eq!(keys, tile_keys, "{tile:?}");
        }
        let (_, _, detail) = send(
            &app,
            match token {
                Some(token) => get_with_bearer(&format!("/api/games/mtg/precons/{ALPHA}"), token),
                None => get(&format!("/api/games/mtg/precons/{ALPHA}")),
            },
        )
        .await;
        for key in ["owned", "share", "missing_count", "missing_cards", "total"] {
            assert!(detail.get(key).is_none(), "{key} on the public detail");
        }
    }
}
