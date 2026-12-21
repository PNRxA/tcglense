//! Re-arranging a binder's page order (`POST /api/binders/{game}/{binder_id}/arrange`): each
//! op end to end — a block move (cards and reserved gaps travel together, `binder_cards.id`
//! kept), a shift (leftward blocked 409, overflow 422), a removal with and without close-up
//! (never the collection), a compaction — plus ownership (foreign/other-game 404), read-only
//! keys (403 `read_only_credential`), the cover (a cover position 422, cover rows untouched),
//! the body shape (unknown op or field 422), a no-op writing nothing (`updated_at` kept), and a
//! linked binder's `missing_from_collection` flags following their copies.
//!
//! Drives the real router over the seeded dummy catalog (set `dmu`, `0001`–`0013`).

use std::collections::BTreeMap;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::binder_import::{dmu, reserved_card_at, reserved_positions};
use super::binders::{
    PW, adjust, bare, call, create_binder, create_key, get_binder, id_of, owned, place, slot_at,
    slot_positions,
};
use super::harness::*;
use crate::entities::binder_card;
use crate::entities::prelude::BinderCard;

async fn arrange(app: &TestApp, token: &str, binder: i64, body: Value) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("/api/binders/mtg/{binder}/arrange"),
        token,
        body,
    )
    .await
}

async fn reserve(app: &TestApp, token: &str, binder: i64, items: Value) {
    let (status, out) = call(
        app,
        "POST",
        &format!("/api/binders/mtg/{binder}/reservations"),
        token,
        json!({ "items": items }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
}

/// `position → binder_cards.id`, straight from the table.
async fn card_rows(app: &TestApp, binder: i64) -> BTreeMap<i32, i32> {
    BinderCard::find()
        .filter(binder_card::Column::BinderId.eq(i32::try_from(binder).expect("id")))
        .all(&app.state.db)
        .await
        .expect("binder cards")
        .into_iter()
        .map(|row| (row.position, row.id))
        .collect()
}

fn card_at(detail: &Value, position: i64) -> String {
    slot_at(detail, position)["card"]["id"]
        .as_str()
        .expect("card id")
        .to_string()
}

/// A standalone binder with cards `dmu(n)` at each `(position, n)` and gaps at `gaps`.
async fn laid_out(
    app: &TestApp,
    token: &str,
    cards: &[(i64, i32)],
    gaps: &[(i64, i32)],
    body: Value,
) -> i64 {
    let id = id_of(&create_binder(app, token, body).await);
    if !cards.is_empty() {
        let items: Vec<Value> = cards
            .iter()
            .map(|(p, n)| json!({ "card_id": dmu(*n), "position": p }))
            .collect();
        let (status, out) = place(app, token, id, json!(items), false).await;
        assert_eq!(status, StatusCode::OK, "{out:?}");
    }
    if !gaps.is_empty() {
        let items: Vec<Value> = gaps
            .iter()
            .map(|(p, n)| json!({ "card_id": dmu(*n), "position": p }))
            .collect();
        reserve(app, token, id, json!(items)).await;
    }
    id
}

fn standalone() -> Value {
    json!({ "name": "A", "linked": false })
}

#[tokio::test]
async fn a_block_move_carries_cards_and_gaps_and_keeps_each_copys_id() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "arrange-move@example.com", PW).await;
    // Cards 1, 2, 3 at 0..=2, a gap for 4 at 3.
    let id = laid_out(
        &app,
        &access,
        &[(0, 1), (1, 2), (2, 3)],
        &[(3, 4)],
        standalone(),
    )
    .await;
    let before = card_rows(&app, id).await;

    // Take the card at 0 out and insert it at 3: 1, 2 and the gap close up behind it.
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "move", "positions": [0], "to": 3 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["moved"], 4);
    assert_eq!(out["removed"], 0);
    assert_eq!(out["cleared"], 0);
    let binder = &out["binder"];
    assert_eq!(slot_positions(binder), [0, 1, 3]);
    assert_eq!(card_at(binder, 0), dmu(2));
    assert_eq!(card_at(binder, 1), dmu(3));
    assert_eq!(card_at(binder, 3), dmu(1));
    assert_eq!(reserved_positions(binder), [2]);
    assert_eq!(reserved_card_at(binder, 2), dmu(4));
    // Every copy kept its row id (updated in place, never re-inserted).
    let after = card_rows(&app, id).await;
    assert_eq!(after[&3], before[&0]);
    assert_eq!(after[&0], before[&1]);
    assert_eq!(after[&1], before[&2]);

    // Gather two scattered cards next to another (art across several pockets), positions sent
    // in any order: 9 and 6 land on 4 and 5 in ascending order; nothing else moves.
    let id = laid_out(&app, &access, &[(0, 5), (6, 6), (9, 7)], &[], standalone()).await;
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "move", "positions": [9, 6], "to": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["moved"], 2);
    assert_eq!(slot_positions(&out["binder"]), [0, 1, 2]);
    assert_eq!(card_at(&out["binder"], 1), dmu(6));
    assert_eq!(card_at(&out["binder"], 2), dmu(7));
}

#[tokio::test]
async fn a_shift_moves_everything_after_a_slot_and_refuses_to_overlap_or_overflow() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "arrange-shift@example.com", PW).await;
    let id = laid_out(&app, &access, &[(0, 1), (1, 2)], &[(2, 3)], standalone()).await;

    // Right: 1 and the gap at 2 move by 4; 0 stays.
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "shift", "from": 1, "to": 5 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["moved"], 2);
    assert_eq!(slot_positions(&out["binder"]), [0, 5]);
    assert_eq!(reserved_positions(&out["binder"]), [6]);

    // Left onto a filled slot: 409 naming the first slot in the way, nothing moved.
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "shift", "from": 5, "to": 0 }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{out:?}");
    assert!(
        out["error"].as_str().unwrap_or_default().contains("slot 0"),
        "{out:?}"
    );
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(slot_positions(&detail), [0, 5]);
    assert_eq!(reserved_positions(&detail), [6]);

    // Left into empty slots: back to 1.
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "shift", "from": 5, "to": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_positions(&out["binder"]), [0, 1]);
    assert_eq!(reserved_positions(&out["binder"]), [2]);

    // Past the last page slot: 422, nothing moved.
    let id = laid_out(&app, &access, &[(1000, 4), (1079, 5)], &[], standalone()).await;
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "shift", "from": 1000, "to": 1001 }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "move", "positions": [0, 1], "to": 1079 }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{out:?}");
    assert_eq!(
        slot_positions(&get_binder(&app, &access, id).await),
        [1000, 1079]
    );
}

#[tokio::test]
async fn a_long_shift_moves_every_row_in_place() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "arrange-long@example.com", PW).await;
    let cards: Vec<(i64, i32)> = (0..300)
        .map(|p| (p, i32::try_from(p % 13).unwrap_or(0) + 1))
        .collect();
    let id = id_of(&create_binder(&app, &access, standalone()).await);
    for chunk in cards.chunks(100) {
        let items: Vec<Value> = chunk
            .iter()
            .map(|(p, n)| json!({ "card_id": dmu(*n), "position": p }))
            .collect();
        let (status, out) = place(&app, &access, id, json!(items), false).await;
        assert_eq!(status, StatusCode::OK, "{out:?}");
    }
    let before = card_rows(&app, id).await;
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "shift", "from": 0, "to": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["moved"], 300);
    let after = card_rows(&app, id).await;
    assert_eq!(after.len(), 300);
    for (position, row) in before {
        assert_eq!(after[&(position + 1)], row, "slot {position}");
    }
}

#[tokio::test]
async fn a_removal_empties_pockets_or_closes_them_up_never_touching_the_collection() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "arrange-remove@example.com", PW).await;
    let id = laid_out(
        &app,
        &access,
        &[(0, 1), (1, 2), (2, 3), (3, 4)],
        &[(4, 5), (6, 6)],
        standalone(),
    )
    .await;

    // Without close-up: the card at 1 deleted, the gap at 6 cleared, the empty 5 ignored.
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "remove", "positions": [6, 1, 5] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(
        (&out["moved"], &out["removed"], &out["cleared"]),
        (&json!(0), &json!(1), &json!(1))
    );
    assert_eq!(slot_positions(&out["binder"]), [0, 2, 3]);
    assert_eq!(reserved_positions(&out["binder"]), [4]);

    // With close-up: the card at 2 and the now-empty pocket 1 go; 3 and the gap at 4 move
    // back by two.
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "remove", "positions": [1, 2], "close_up": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(
        (&out["moved"], &out["removed"], &out["cleared"]),
        (&json!(2), &json!(1), &json!(0))
    );
    let binder = &out["binder"];
    assert_eq!(slot_positions(binder), [0, 1]);
    assert_eq!(card_at(binder, 1), dmu(4));
    assert_eq!(reserved_positions(binder), [2]);
    assert_eq!(reserved_card_at(binder, 2), dmu(5));

    // A linked binder's removal leaves the collection alone.
    let linked = id_of(&create_binder(&app, &access, json!({ "name": "L", "linked": true })).await);
    adjust(&app, &access, &dmu(7), 2).await;
    let (status, out) = place(
        &app,
        &access,
        linked,
        json!([{ "card_id": dmu(7) }, { "card_id": dmu(7) }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    let (status, out) = arrange(
        &app,
        &access,
        linked,
        json!({ "op": "remove", "positions": [0, 1], "close_up": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["removed"], 2);
    assert_eq!(owned(&app, &access, &dmu(7)).await, (2, 0));
}

#[tokio::test]
async fn a_compaction_packs_cards_and_gaps_after_a_slot() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "arrange-compact@example.com", PW).await;
    let id = laid_out(
        &app,
        &access,
        &[(0, 1), (3, 2), (9, 3)],
        &[(5, 4)],
        standalone(),
    )
    .await;
    let (status, out) = arrange(&app, &access, id, json!({ "op": "compact", "from": 1 })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(out["moved"], 3);
    let binder = &out["binder"];
    assert_eq!(slot_positions(binder), [0, 1, 3]);
    assert_eq!(card_at(binder, 1), dmu(2));
    assert_eq!(card_at(binder, 3), dmu(3));
    assert_eq!(reserved_positions(binder), [2]);
    assert_eq!(reserved_card_at(binder, 2), dmu(4));
}

#[tokio::test]
async fn a_no_op_answers_zeros_and_writes_nothing() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "arrange-noop@example.com", PW).await;
    let id = laid_out(&app, &access, &[(0, 1), (1, 2)], &[(2, 3)], standalone()).await;
    let stamp = get_binder(&app, &access, id).await["updated_at"].clone();
    for body in [
        json!({ "op": "compact" }),
        json!({ "op": "shift", "from": 10, "to": 0 }),
        json!({ "op": "remove", "positions": [7] }),
        json!({ "op": "move", "positions": [1], "to": 1 }),
    ] {
        let (status, out) = arrange(&app, &access, id, body.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body} {out:?}");
        assert_eq!(
            (&out["moved"], &out["removed"], &out["cleared"]),
            (&json!(0), &json!(0), &json!(0)),
            "{body}"
        );
    }
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(detail["updated_at"], stamp, "a no-op bumped updated_at");
    assert_eq!(slot_positions(&detail), [0, 1]);
}

#[tokio::test]
async fn the_cover_is_never_part_of_the_page_order() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "arrange-cover@example.com", PW).await;
    let id = laid_out(
        &app,
        &access,
        &[(-1, 1), (2, 2)],
        &[(-2, 3), (4, 4)],
        json!({ "name": "C", "linked": false, "cover_slots": 2 }),
    )
    .await;
    for body in [
        json!({ "op": "move", "positions": [-1], "to": 0 }),
        json!({ "op": "move", "positions": [2], "to": -1 }),
        json!({ "op": "shift", "from": -1, "to": 0 }),
        json!({ "op": "remove", "positions": [-2] }),
        json!({ "op": "compact", "from": -2 }),
    ] {
        let (status, out) = arrange(&app, &access, id, body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body} {out:?}");
        assert!(
            out["error"]
                .as_str()
                .unwrap_or_default()
                .contains("cards/move"),
            "{out:?}"
        );
    }
    // Shift and compact over the whole page order leave the cover's card and gap alone.
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "shift", "from": 0, "to": 3 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_positions(&out["binder"]), [-1, 5]);
    assert_eq!(reserved_positions(&out["binder"]), [-2, 7]);
    let (status, out) = arrange(&app, &access, id, json!({ "op": "compact" })).await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(slot_positions(&out["binder"]), [-1, 0]);
    assert_eq!(reserved_positions(&out["binder"]), [-2, 1]);
    assert_eq!(card_at(&out["binder"], -1), dmu(1));
}

#[tokio::test]
async fn the_body_is_one_known_op_with_only_its_own_fields() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "arrange-shape@example.com", PW).await;
    let id = laid_out(&app, &access, &[(0, 1)], &[], standalone()).await;
    for body in [
        json!({ "op": "swap", "from": 0, "to": 1 }),
        json!({ "positions": [0], "to": 1 }),
        json!({ "op": "move", "positions": [0], "to": 1, "close_up": true }),
        json!({ "op": "compact", "to": 3 }),
        json!({ "op": "shift", "from": 0, "to": 0 }),
        json!({ "op": "move", "positions": [], "to": 1 }),
        json!({ "op": "remove", "positions": [3, 3] }),
        json!({ "op": "remove", "positions": [1080] }),
    ] {
        let (status, out) = arrange(&app, &access, id, body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body} {out:?}");
    }
    assert_eq!(slot_positions(&get_binder(&app, &access, id).await), [0]);
}

#[tokio::test]
async fn arrange_is_the_owners_alone_and_a_write() {
    let app = test_app_with_catalog().await;
    let (alice, _) = register(&app, "arrange-alice@example.com", PW).await;
    let (bob, _) = register(&app, "arrange-bob@example.com", PW).await;
    let id = laid_out(&app, &alice, &[(0, 1)], &[], standalone()).await;
    let body = json!({ "op": "shift", "from": 0, "to": 1 });

    let (status, _) = arrange(&app, &bob, id, body.clone()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/binders/nope/{id}/arrange"),
        &alice,
        body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = arrange(&app, &alice, 999_999, body.clone()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let read_only = create_key(&app, &alice, "read").await;
    let (status, out) = arrange(&app, &read_only, id, body.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(out["code"], "read_only_credential");
    // Unauthenticated: 401.
    let (status, _) = bare(
        &app,
        "POST",
        &format!("/api/binders/mtg/{id}/arrange"),
        "nope",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    assert_eq!(slot_positions(&get_binder(&app, &alice, id).await), [0]);
}

#[tokio::test]
async fn a_linked_binders_missing_flags_follow_their_copies() {
    let app = test_app_with_catalog().await;
    let (access, _) = register(&app, "arrange-linked@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "L", "linked": true })).await);
    let card = dmu(1);
    adjust(&app, &access, &card, 3).await;
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": card }, { "card_id": card }, { "card_id": card }]),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    // Shrink to one: the newest copy (slot 2) is the covered one.
    adjust(&app, &access, &card, -2).await;
    let flags = |d: &Value| -> Vec<bool> {
        (0..3)
            .map(|p| {
                slot_at(d, p)["missing_from_collection"]
                    .as_bool()
                    .expect("flag")
            })
            .collect()
    };
    assert_eq!(
        flags(&get_binder(&app, &access, id).await),
        [true, true, false]
    );

    // Move the covered copy to the front: its flag travels with it (ids kept).
    let (status, out) = arrange(
        &app,
        &access,
        id,
        json!({ "op": "move", "positions": [2], "to": 0 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert_eq!(flags(&out["binder"]), [false, true, true]);
    assert_eq!(out["binder"]["summary"]["missing_count"], 2);
    // Nothing about the collection moved.
    assert_eq!(owned(&app, &access, &card).await, (1, 0));
}
