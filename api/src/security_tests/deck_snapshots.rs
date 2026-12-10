//! Deck snapshots and restore (issue #764), driven through the real router over the seeded
//! dummy catalog: owner scoping (a foreign deck, an unknown snapshot and **another deck's**
//! snapshot are the same 404 on every route), the restore round trip card for card, restore
//! as its own undo, the header left alone, the manual/auto budgets, cascade on deck delete, a
//! vanished card skipped and reported, read-only credentials refused on writes, the
//! privacy of snapshots (never copied, never under `/api/u/{handle}`), the `updated_at`
//! contract, section names differing only by whitespace, and a refused restore (a corrupt
//! payload, a deck past the section cap) writing nothing.

use chrono::{DateTime, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set};

use super::decks::create_key;
use super::harness::*;
use crate::entities::prelude::{Card, Deck, DeckSnapshot};
use crate::entities::{card, deck, deck_section, deck_snapshot};

const PW: &str = "correct-horse-battery-staple";

async fn sample_card_ids(app: &Router, n: usize) -> Vec<String> {
    let (status, _, body) = send(app, get("/api/games/mtg/cards?page_size=25")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let data = body["data"].as_array().expect("cards");
    assert!(data.len() >= n, "need {n} seeded cards");
    data.iter()
        .take(n)
        .map(|c| c["id"].as_str().expect("id").to_string())
        .collect()
}

async fn create_deck(app: &TestApp, token: &str, name: &str) -> i64 {
    let (status, _, body) = send(
        app,
        json_with_bearer("POST", "/api/decks/mtg", token, json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["id"].as_i64().expect("deck id")
}

async fn deck(app: &TestApp, token: &str, deck_id: i64) -> Value {
    let (status, _, body) = send(
        app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}"), token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

fn section_id(detail: &Value, name: &str) -> i64 {
    detail["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .find(|s| s["name"] == name)
        .unwrap_or_else(|| panic!("no section {name}"))["id"]
        .as_i64()
        .expect("section id")
}

async fn set_card(
    app: &TestApp,
    token: &str,
    deck_id: i64,
    card: &str,
    section: i64,
    q: i32,
    f: i32,
) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{card}"),
            token,
            json!({ "quantity": q, "foil_quantity": f, "section_id": section }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

async fn take(app: &TestApp, token: &str, deck_id: i64, body: Value) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/snapshots"),
            token,
            body,
        ),
    )
    .await;
    (status, body)
}

async fn restore(app: &TestApp, token: &str, deck_id: i64, snapshot: i64) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/snapshots/{snapshot}/restore"),
            token,
            json!({}),
        ),
    )
    .await;
    (status, body)
}

async fn list(app: &TestApp, token: &str, deck_id: i64) -> Vec<Value> {
    let (status, headers, body) = send(
        app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}/snapshots"), token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    body["data"].as_array().expect("data").clone()
}

/// A timestamp field of a response body.
fn ts(value: &Value) -> DateTime<Utc> {
    value
        .as_str()
        .expect("timestamp")
        .parse()
        .expect("RFC 3339 timestamp")
}

/// Insert a section straight into the table — for shapes the section routes won't make.
async fn insert_section(app: &TestApp, deck_id: i64, name: &str, position: i32) -> i64 {
    let now = Utc::now();
    deck_section::ActiveModel {
        deck_id: Set(deck_id as i32),
        name: Set(name.to_string()),
        position: Set(position),
        is_maybeboard: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&app.state.db)
    .await
    .expect("insert section")
    .id
    .into()
}

async fn snapshot_get(app: &TestApp, token: &str, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(app, get_with_bearer(uri, token)).await;
    (status, body)
}

/// What a deck *is*, comparably: its sections (name + flag) in order, and every card as
/// `(external id, section name, regular, foil)` sorted.
/// `(sections, cards)` — see [`contents`].
type Contents = (Vec<(String, bool)>, Vec<(String, String, i64, i64)>);

fn contents(detail: &Value) -> Contents {
    let sections = detail["sections"].as_array().expect("sections");
    let name_of = |id: &Value| {
        sections
            .iter()
            .find(|s| &s["id"] == id)
            .map(|s| s["name"].as_str().expect("name").to_string())
            .expect("card's section listed")
    };
    let mut cards: Vec<_> = detail["cards"]
        .as_array()
        .expect("cards")
        .iter()
        .map(|c| {
            (
                c["card"]["id"].as_str().expect("id").to_string(),
                name_of(&c["section_id"]),
                c["quantity"].as_i64().expect("q"),
                c["foil_quantity"].as_i64().expect("f"),
            )
        })
        .collect();
    cards.sort();
    (
        sections
            .iter()
            .map(|s| {
                (
                    s["name"].as_str().expect("name").to_string(),
                    s["is_maybeboard"].as_bool().expect("flag"),
                )
            })
            .collect(),
        cards,
    )
}

/// A deck with three cards across a regular section, a custom maybeboard and the seeded
/// maybeboard, with a foil split.
async fn built_deck(app: &TestApp, token: &str, cards: &[String]) -> i64 {
    let deck_id = create_deck(app, token, "Snapshotted").await;
    let (status, _, _) = send(
        app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/sections"),
            token,
            json!({ "name": "Considering", "is_maybeboard": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail = deck(app, token, deck_id).await;
    set_card(
        app,
        token,
        deck_id,
        &cards[0],
        section_id(&detail, "Creatures"),
        3,
        1,
    )
    .await;
    set_card(
        app,
        token,
        deck_id,
        &cards[1],
        section_id(&detail, "Considering"),
        0,
        2,
    )
    .await;
    set_card(
        app,
        token,
        deck_id,
        &cards[2],
        section_id(&detail, "Lands"),
        1,
        0,
    )
    .await;
    set_card(
        app,
        token,
        deck_id,
        &cards[0],
        section_id(&detail, "Maybeboard"),
        1,
        0,
    )
    .await;
    deck_id
}

#[tokio::test]
async fn snapshot_routes_require_auth_and_are_scoped_to_the_deck() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "snapalice@example.com", PW).await;
    let (bob, _) = register(&app, "snapbob@example.com", PW).await;
    let a = create_deck(&app, &alice, "A").await;
    let b = create_deck(&app, &alice, "B").await;
    let (status, snap) = take(&app, &alice, a, json!({ "label": "  first  " })).await;
    assert_eq!(status, StatusCode::OK, "{snap:?}");
    assert_eq!(snap["label"], "first");
    assert_eq!(snap["origin"], "manual");
    let snap = snap["id"].as_i64().expect("snapshot id");

    // No credential: 401.
    let (status, _, _) = send(&app, get(&format!("/api/decks/mtg/{a}/snapshots"))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Bob, on Alice's deck: every route is the deck 404.
    let reads = [
        format!("/api/decks/mtg/{a}/snapshots"),
        format!("/api/decks/mtg/{a}/snapshots/{snap}"),
        format!("/api/decks/mtg/{a}/snapshots/{snap}/diff"),
    ];
    for uri in &reads {
        let (status, _, body) = send(&app, get_with_bearer(uri, &bob)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {body:?}");
    }
    let writes = [
        ("POST", format!("/api/decks/mtg/{a}/snapshots")),
        (
            "POST",
            format!("/api/decks/mtg/{a}/snapshots/{snap}/restore"),
        ),
        ("DELETE", format!("/api/decks/mtg/{a}/snapshots/{snap}")),
    ];
    for (method, uri) in &writes {
        let (status, _, body) = send(&app, json_with_bearer(method, uri, &bob, json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}: {body:?}");
    }

    // Alice, addressing deck A's snapshot through her own deck B: the same 404.
    for uri in [
        format!("/api/decks/mtg/{b}/snapshots/{snap}"),
        format!("/api/decks/mtg/{b}/snapshots/{snap}/diff"),
        format!("/api/decks/mtg/{a}/snapshots/999999"),
    ] {
        let (status, _, body) = send(&app, get_with_bearer(&uri, &alice)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {body:?}");
        assert_eq!(body["error"], "snapshot not found");
    }
    let (status, _) = restore(&app, &alice, b, snap).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/{b}/snapshots/{snap}"),
            &alice,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // …and none of that touched it.
    assert_eq!(list(&app, &alice, a).await.len(), 1);
    assert!(list(&app, &alice, b).await.is_empty());

    // Labels: over 100 characters is a 422; blank is none.
    let (status, _) = take(&app, &alice, a, json!({ "label": "x".repeat(101) })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, body) = take(&app, &alice, a, json!({ "label": "   " })).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["label"].is_null());
}

#[tokio::test]
async fn restore_round_trips_card_for_card_keeps_the_header_and_is_undoable() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "snaprestore@example.com", PW).await;
    let cards = sample_card_ids(&app, 4).await;
    let deck_id = built_deck(&app, &alice, &cards).await;
    let before = deck(&app, &alice, deck_id).await;

    let (status, snap) = take(&app, &alice, deck_id, json!({ "label": "v1" })).await;
    assert_eq!(status, StatusCode::OK);
    // Taking a snapshot never bumps the deck's `updated_at`.
    assert_eq!(
        ts(&deck(&app, &alice, deck_id).await["updated_at"]),
        ts(&before["updated_at"])
    );
    // `card_count` is the deck proper: 3 + 1 + 1, the two maybeboards out.
    assert_eq!(snap["card_count"], 5);
    assert_eq!(snap["card_count"], before["summary"]["total_cards"]);
    let snap_id = snap["id"].as_i64().expect("id");

    // The snapshot reads as the deck did.
    let (status, _, read) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}"),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read:?}");
    assert_eq!(contents(&read["deck"]), contents(&before));
    // The read's `updated_at` is the snapshot's `created_at`.
    assert_eq!(ts(&read["deck"]["updated_at"]), ts(&snap["created_at"]));
    assert_eq!(ts(&read["snapshot"]["created_at"]), ts(&snap["created_at"]));
    assert_eq!(read["deck"]["summary"], before["summary"]);
    assert_eq!(
        read["deck"]["maybeboard_summary"],
        before["maybeboard_summary"]
    );
    assert!(read["missing"].as_array().expect("missing").is_empty());
    assert!(
        read["deck"]["sections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["id"].as_i64().unwrap() < 0),
        "snapshot section ids are synthetic"
    );

    // Change the deck: header, cards and sections.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}"),
            &alice,
            json!({ "name": "Renamed", "format": "commander", "description": "new" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail = deck(&app, &alice, deck_id).await;
    set_card(
        &app,
        &alice,
        deck_id,
        &cards[0],
        section_id(&detail, "Creatures"),
        0,
        0,
    )
    .await;
    set_card(
        &app,
        &alice,
        deck_id,
        &cards[3],
        section_id(&detail, "Creatures"),
        2,
        0,
    )
    .await;
    set_card(
        &app,
        &alice,
        deck_id,
        &cards[2],
        section_id(&detail, "Lands"),
        1,
        3,
    )
    .await;
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!(
                "/api/decks/mtg/{deck_id}/sections/{}",
                section_id(&detail, "Mill")
            ),
            &alice,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let changed = deck(&app, &alice, deck_id).await;
    assert_ne!(contents(&changed), contents(&before));

    // What changed since: snapshot = base, deck now = other.
    let (status, _, diff) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}/diff"),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{diff:?}");
    assert_eq!(diff["snapshot"]["id"], snap_id);
    assert_eq!(diff["diff"]["summary"]["added"], 1);
    assert_eq!(diff["diff"]["summary"]["removed"], 1);
    assert_eq!(diff["diff"]["summary"]["changed"], 1);

    // Restore: the contents come back exactly; the header and id stay as they are now. The
    // deck's `updated_at` is pinned in the past first, so "a fresh one" is a strict, tie-free
    // comparison.
    let pinned: DateTime<Utc> = "2020-01-01T00:00:00Z".parse().expect("pinned time");
    Deck::update_many()
        .col_expr(
            deck::Column::UpdatedAt,
            sea_orm::sea_query::Expr::value(pinned),
        )
        .filter(deck::Column::Id.eq(deck_id as i32))
        .exec(&app.state.db)
        .await
        .expect("pin updated_at");
    let (status, restored) = restore(&app, &alice, deck_id, snap_id).await;
    assert_eq!(status, StatusCode::OK, "{restored:?}");
    let fresh = ts(&restored["deck"]["updated_at"]);
    assert!(fresh > pinned, "{fresh} should be after {pinned}");
    assert_eq!(fresh, ts(&deck(&app, &alice, deck_id).await["updated_at"]));
    assert_eq!(restored["deck"]["id"], deck_id);
    assert_eq!(restored["deck"]["name"], "Renamed");
    assert_eq!(restored["deck"]["format"], "commander");
    assert_eq!(restored["deck"]["card_count"], 5);
    assert_eq!(restored["restored"]["id"], snap_id);
    assert_eq!(restored["restored_cards"], 8);
    assert!(restored["skipped"].as_array().unwrap().is_empty());
    assert_eq!(restored["undo_snapshot"]["origin"], "auto");
    assert_eq!(
        restored["undo_snapshot"]["label"],
        "Before restoring \u{201c}v1\u{201d}"
    );
    let after = deck(&app, &alice, deck_id).await;
    assert_eq!(contents(&after), contents(&before));
    assert_eq!(after["summary"], before["summary"]);
    assert_eq!(after["name"], "Renamed");
    assert_eq!(after["description"], "new");

    // The automatic snapshot undoes the restore.
    let undo = restored["undo_snapshot"]["id"].as_i64().expect("undo id");
    let (status, undone) = restore(&app, &alice, deck_id, undo).await;
    assert_eq!(status, StatusCode::OK, "{undone:?}");
    assert_eq!(
        contents(&deck(&app, &alice, deck_id).await),
        contents(&changed)
    );

    // And the diff against the original snapshot is empty once restored again.
    let (status, _) = restore(&app, &alice, deck_id, snap_id).await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, diff) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}/diff"),
            &alice,
        ),
    )
    .await;
    assert!(
        diff["diff"]["cards"].as_array().unwrap().is_empty(),
        "{diff:?}"
    );
    assert!(
        diff["diff"]["sections"].as_array().unwrap().is_empty(),
        "{diff:?}"
    );

    // Deleting a snapshot leaves the deck untouched, `updated_at` included.
    let untouched = ts(&deck(&app, &alice, deck_id).await["updated_at"]);
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/{deck_id}/snapshots/{undo}"),
            &alice,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        ts(&deck(&app, &alice, deck_id).await["updated_at"]),
        untouched
    );
}

#[tokio::test]
async fn section_names_differing_only_by_whitespace_round_trip() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "snapspace@example.com", PW).await;
    let cards = sample_card_ids(&app, 2).await;
    let deck_id = create_deck(&app, &alice, "Spaced").await;
    // The unique index compares names as stored, so a deck can hold "Creatures" and
    // "Creatures " (an older import cut a long name at a space) — the section routes trim,
    // so the twin goes straight into the table.
    let twin = insert_section(&app, deck_id, "Creatures ", 1000).await;
    let detail = deck(&app, &alice, deck_id).await;
    set_card(
        &app,
        &alice,
        deck_id,
        &cards[0],
        section_id(&detail, "Creatures"),
        2,
        0,
    )
    .await;
    set_card(&app, &alice, deck_id, &cards[1], twin, 1, 1).await;
    let before = deck(&app, &alice, deck_id).await;

    let (status, snap) = take(&app, &alice, deck_id, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{snap:?}");
    let snap_id = snap["id"].as_i64().expect("id");
    let (status, read) = snapshot_get(
        &app,
        &alice,
        &format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read:?}");
    assert_eq!(contents(&read["deck"]), contents(&before));
    let (status, diff) = snapshot_get(
        &app,
        &alice,
        &format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}/diff"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{diff:?}");
    assert!(
        diff["diff"]["cards"].as_array().unwrap().is_empty(),
        "{diff:?}"
    );

    // Empty the twin, then restore: both sections and their cards come back as they were.
    set_card(&app, &alice, deck_id, &cards[1], twin, 0, 0).await;
    let (status, restored) = restore(&app, &alice, deck_id, snap_id).await;
    assert_eq!(status, StatusCode::OK, "{restored:?}");
    assert_eq!(
        contents(&deck(&app, &alice, deck_id).await),
        contents(&before)
    );
    // …and the restore's own undo snapshot (which held the same two names) reads too.
    let undo = restored["undo_snapshot"]["id"].as_i64().expect("undo id");
    let (status, read) = snapshot_get(
        &app,
        &alice,
        &format!("/api/decks/mtg/{deck_id}/snapshots/{undo}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read:?}");
}

#[tokio::test]
async fn a_corrupt_snapshot_is_refused_and_its_restore_writes_nothing() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "snapcorrupt@example.com", PW).await;
    let cards = sample_card_ids(&app, 3).await;
    let deck_id = built_deck(&app, &alice, &cards).await;
    let (status, snap) = take(&app, &alice, deck_id, json!({ "label": "bad" })).await;
    assert_eq!(status, StatusCode::OK);
    let snap_id = snap["id"].as_i64().expect("id");
    // Change the deck so a restore that went through would show.
    let detail = deck(&app, &alice, deck_id).await;
    set_card(
        &app,
        &alice,
        deck_id,
        &cards[0],
        section_id(&detail, "Creatures"),
        0,
        0,
    )
    .await;
    let before = deck(&app, &alice, deck_id).await;
    let listed = list(&app, &alice, deck_id).await.len();

    let row = DeckSnapshot::find_by_id(snap_id as i32)
        .one(&app.state.db)
        .await
        .expect("query")
        .expect("snapshot row");
    let valid: Value = serde_json::from_str(&row.payload).expect("stored payload");
    let mut unknown_version = valid.clone();
    unknown_version["v"] = json!(99);
    let mut dangling = valid.clone();
    dangling["cards"][0]["section"] = json!(999);
    for corrupt in [
        "not json".to_string(),
        unknown_version.to_string(),
        dangling.to_string(),
    ] {
        let mut active: deck_snapshot::ActiveModel = row.clone().into();
        active.payload = Set(corrupt.clone());
        active.update(&app.state.db).await.expect("corrupt payload");

        // An unreadable stored row is an internal error on every route that reads it…
        for uri in [
            format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}"),
            format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}/diff"),
        ] {
            let (status, body) = snapshot_get(&app, &alice, &uri).await;
            assert_eq!(
                status,
                StatusCode::INTERNAL_SERVER_ERROR,
                "{corrupt}: {body:?}"
            );
        }
        let (status, body) = restore(&app, &alice, deck_id, snap_id).await;
        assert_eq!(
            status,
            StatusCode::INTERNAL_SERVER_ERROR,
            "{corrupt}: {body:?}"
        );
        // …and the refused restore wrote nothing: same contents, same `updated_at`, no
        // automatic undo snapshot.
        let after = deck(&app, &alice, deck_id).await;
        assert_eq!(contents(&after), contents(&before), "{corrupt}");
        assert_eq!(
            ts(&after["updated_at"]),
            ts(&before["updated_at"]),
            "{corrupt}"
        );
        assert_eq!(list(&app, &alice, deck_id).await.len(), listed, "{corrupt}");
    }
}

#[tokio::test]
async fn a_deck_past_the_section_cap_is_refused_at_take_and_restore_writes_nothing() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "snapcap@example.com", PW).await;
    let cards = sample_card_ids(&app, 3).await;
    let deck_id = built_deck(&app, &alice, &cards).await;
    let (status, snap) = take(&app, &alice, deck_id, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let snap_id = snap["id"].as_i64().expect("id");

    // Past the cap — only reachable by racing concurrent section creates; inserted directly.
    let have = deck(&app, &alice, deck_id).await["sections"]
        .as_array()
        .expect("sections")
        .len();
    for i in have..=crate::handlers::decks::MAX_SECTIONS_PER_DECK as usize {
        insert_section(&app, deck_id, &format!("Extra {i}"), 1000 + i as i32).await;
    }
    let before = deck(&app, &alice, deck_id).await;
    let listed = list(&app, &alice, deck_id).await.len();

    // The take is a 422 rather than a stored row decode would refuse…
    let (status, body) = take(&app, &alice, deck_id, json!({})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    // …and so is a restore, whose undo snapshot is refused before anything is replaced.
    let (status, body) = restore(&app, &alice, deck_id, snap_id).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    let after = deck(&app, &alice, deck_id).await;
    assert_eq!(contents(&after), contents(&before));
    assert_eq!(ts(&after["updated_at"]), ts(&before["updated_at"]));
    assert_eq!(list(&app, &alice, deck_id).await.len(), listed);
}

#[tokio::test]
async fn manual_snapshots_are_capped_and_autos_prune_oldest_first() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "snapcaps@example.com", PW).await;
    let deck_id = create_deck(&app, &alice, "Capped").await;

    let mut first = None;
    for i in 0..25 {
        let (status, body) = take(&app, &alice, deck_id, json!({ "label": format!("s{i}") })).await;
        assert_eq!(status, StatusCode::OK, "{i}: {body:?}");
        first.get_or_insert(body["id"].as_i64().expect("id"));
    }
    let (status, body) = take(&app, &alice, deck_id, json!({})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    let first = first.expect("first snapshot");

    // Restores still take their automatic snapshot at the manual cap, and the autos keep at
    // most five, dropping the oldest.
    let mut undos = Vec::new();
    for _ in 0..7 {
        let (status, body) = restore(&app, &alice, deck_id, first).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        undos.push(body["undo_snapshot"]["id"].as_i64().expect("undo id"));
    }
    let snapshots = list(&app, &alice, deck_id).await;
    let autos: Vec<i64> = snapshots
        .iter()
        .filter(|s| s["origin"] == "auto")
        .map(|s| s["id"].as_i64().unwrap())
        .collect();
    assert_eq!(snapshots.len(), 30);
    // Newest first: the five most recent undo snapshots.
    let mut expected: Vec<i64> = undos[2..].to_vec();
    expected.reverse();
    assert_eq!(autos, expected);

    // Restoring the oldest automatic snapshot doesn't prune it out from under itself.
    let oldest_auto = *autos.last().unwrap();
    let (status, body) = restore(&app, &alice, deck_id, oldest_auto).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let autos_now: Vec<i64> = list(&app, &alice, deck_id)
        .await
        .iter()
        .filter(|s| s["origin"] == "auto")
        .map(|s| s["id"].as_i64().unwrap())
        .collect();
    assert_eq!(autos_now.len(), 5);
    assert!(autos_now.contains(&oldest_auto));

    // Deleting a manual one frees a slot.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/{deck_id}/snapshots/{first}"),
            &alice,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/snapshots/{first}"),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = take(&app, &alice, deck_id, json!({})).await;
    assert_eq!(status, StatusCode::OK);

    // Deleting the deck removes every snapshot with it.
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "DELETE",
            &format!("/api/decks/mtg/{deck_id}"),
            &alice,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let left = DeckSnapshot::find()
        .filter(deck_snapshot::Column::DeckId.eq(deck_id as i32))
        .count(&app.state.db)
        .await
        .expect("count");
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_vanished_card_is_reported_and_skipped_on_restore() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "snapgone@example.com", PW).await;
    let cards = sample_card_ids(&app, 2).await;
    let deck_id = create_deck(&app, &alice, "Gone").await;
    let detail = deck(&app, &alice, deck_id).await;
    let creatures = section_id(&detail, "Creatures");
    set_card(&app, &alice, deck_id, &cards[0], creatures, 2, 1).await;
    set_card(&app, &alice, deck_id, &cards[1], creatures, 1, 0).await;
    let (_, snap) = take(&app, &alice, deck_id, json!({})).await;
    let snap_id = snap["id"].as_i64().expect("id");

    // The catalog loses one of the cards.
    let gone = Card::find()
        .filter(card::Column::ExternalId.eq(cards[1].clone()))
        .one(&app.state.db)
        .await
        .expect("query")
        .expect("seeded card");
    Card::delete_by_id(gone.id)
        .exec(&app.state.db)
        .await
        .expect("delete card");

    let (status, _, read) = send(
        &app,
        get_with_bearer(
            &format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}"),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{read:?}");
    assert_eq!(read["deck"]["cards"].as_array().unwrap().len(), 1);
    assert_eq!(read["missing"][0]["name"], gone.name);
    assert_eq!(read["missing"][0]["section"], "Creatures");

    let (status, restored) = restore(&app, &alice, deck_id, snap_id).await;
    assert_eq!(status, StatusCode::OK, "{restored:?}");
    let skipped = restored["skipped"].as_array().expect("skipped");
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0]["name"], gone.name);
    assert_eq!(skipped[0]["quantity"], 1);
    assert_eq!(skipped[0]["foil_quantity"], 0);
    assert_eq!(restored["restored_cards"], 3);
    let after = deck(&app, &alice, deck_id).await;
    let held = after["cards"].as_array().unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["card"]["id"], cards[0]);
}

#[tokio::test]
async fn a_read_only_key_reads_snapshots_but_cannot_write_them() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "snapkey@example.com", PW).await;
    let deck_id = create_deck(&app, &alice, "Keyed").await;
    let (_, snap) = take(&app, &alice, deck_id, json!({})).await;
    let snap_id = snap["id"].as_i64().expect("id");
    let ro = create_key(&app, &alice, "read").await;

    for uri in [
        format!("/api/decks/mtg/{deck_id}/snapshots"),
        format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}"),
        format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}/diff"),
    ] {
        let (status, _, body) = send(&app, get_with_bearer(&uri, &ro)).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body:?}");
    }
    for (method, uri) in [
        ("POST", format!("/api/decks/mtg/{deck_id}/snapshots")),
        (
            "POST",
            format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}/restore"),
        ),
        (
            "DELETE",
            format!("/api/decks/mtg/{deck_id}/snapshots/{snap_id}"),
        ),
    ] {
        let (status, _, body) = send(&app, json_with_bearer(method, &uri, &ro, json!({}))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}: {body:?}");
        assert_eq!(body["code"], "read_only_credential");
    }
    assert_eq!(list(&app, &alice, deck_id).await.len(), 1);
}

#[tokio::test]
async fn snapshots_are_private_and_never_copied() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "snapprivate@example.com", PW).await;
    let (bob, _) = register(&app, "snapcopier@example.com", PW).await;
    let cards = sample_card_ids(&app, 3).await;
    let deck_id = built_deck(&app, &alice, &cards).await;
    let (status, _) = take(&app, &alice, deck_id, json!({ "label": "keep" })).await;
    assert_eq!(status, StatusCode::OK);

    // The owner's own duplicate starts with no snapshots.
    let (status, _, copy) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/decks/mtg/{deck_id}/copy"),
            &alice,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{copy:?}");
    let copy_id = copy["id"].as_i64().expect("copy id");
    assert!(list(&app, &alice, copy_id).await.is_empty());

    // Published: the public surface has no snapshot routes, and a public copy carries none.
    let (status, _, user) = send(
        &app,
        json_with_bearer(
            "PUT",
            "/api/auth/username",
            &alice,
            json!({ "username": "snapper" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let handle = user["handle"].as_str().expect("handle").to_string();
    let (status, _, _) = send(
        &app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/visibility"),
            &alice,
            json!({ "public": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for uri in [
        format!("/api/u/{handle}/decks/{deck_id}/snapshots"),
        format!("/api/u/{handle}/decks/{deck_id}/snapshots/1"),
    ] {
        let (status, _, _) = send(&app, get(&uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        let (status, _, _) = send(&app, get_with_bearer(&uri, &bob)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
    let (status, _, copy) = send(
        &app,
        json_with_bearer(
            "POST",
            &format!("/api/u/{handle}/decks/{deck_id}/copy"),
            &bob,
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{copy:?}");
    let bobs = copy["id"].as_i64().expect("copy id");
    assert!(list(&app, &bob, bobs).await.is_empty());
    // And Bob still can't reach Alice's through his copy or hers.
    let (status, _, _) = send(
        &app,
        get_with_bearer(&format!("/api/decks/mtg/{deck_id}/snapshots"), &bob),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
