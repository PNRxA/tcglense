//! What a binder's gaps are worth (`BinderSummary.reserved_value_usd` /
//! `reserved_unpriced_count`): one copy of each listed reserved slot at its card's cheapest
//! non-etched finish (a foil cheaper than the regular, a foil-only card, etched ignored),
//! summed whether or not the collection could fill it, the unpriced gaps counted and never
//! valued at $0, `null` until a gap is priced — linked and standalone alike, agreeing with
//! `reserved_count` (an orphaned reservation is in neither), never part of the binder's own
//! `value_usd`, and `null` on the public read.
//!
//! Drives the real router over the seeded dummy catalog (set `dmu`, `0001`–`0013`).

use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use super::binder_import::dmu;
use super::binders::{PW, adjust, call, create_binder, get_binder, id_of, place, set_username};
use super::harness::*;
use crate::entities::prelude::{BinderReservation, Card};
use crate::entities::{binder_reservation, card};

/// Set a card's three USD prices directly (the seeded catalog's are arbitrary).
async fn set_prices(
    app: &TestApp,
    external_id: &str,
    usd: Option<&str>,
    usd_foil: Option<&str>,
    usd_etched: Option<&str>,
) {
    Card::update_many()
        .col_expr(card::Column::PriceUsd, Expr::value(usd.map(str::to_owned)))
        .col_expr(
            card::Column::PriceUsdFoil,
            Expr::value(usd_foil.map(str::to_owned)),
        )
        .col_expr(
            card::Column::PriceUsdEtched,
            Expr::value(usd_etched.map(str::to_owned)),
        )
        .filter(card::Column::ExternalId.eq(external_id))
        .exec(&app.state.db)
        .await
        .expect("set prices");
}

/// Price `dmu` 1–4: the foil cheaper than the regular (2.00), foil-only (3.50), a regular
/// with only an etched beside it (1.25; the cheaper etched is ignored), and etched-only
/// (unpriced).
async fn price_the_gaps(app: &TestApp) {
    set_prices(app, &dmu(1), Some("5.00"), Some("2.00"), None).await;
    set_prices(app, &dmu(2), None, Some("3.50"), None).await;
    set_prices(app, &dmu(3), Some("1.25"), None, Some("0.10")).await;
    set_prices(app, &dmu(4), None, None, Some("9.00")).await;
}

async fn reserve(app: &TestApp, token: &str, binder: i64, items: Value) -> Value {
    let (status, out) = call(
        app,
        "POST",
        &format!("/api/binders/mtg/{binder}/reservations"),
        token,
        json!({ "items": items }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    out
}

#[tokio::test]
async fn gaps_are_valued_at_the_cheapest_non_etched_finish_linked_or_standalone() {
    let app = test_app_with_catalog().await;
    price_the_gaps(&app).await;
    let (access, _) = register(&app, "gapvalue@example.com", PW).await;
    // One free copy of dmu(1): its gap is fillable, and still valued like any other.
    adjust(&app, &access, &dmu(1), 1).await;

    for linked in [true, false] {
        let id =
            id_of(&create_binder(&app, &access, json!({ "name": "G", "linked": linked })).await);
        // A filled, priced copy: the binder's own value, never the gaps'.
        set_prices(&app, &dmu(9), Some("10.00"), None, None).await;
        let (status, out) = place(
            &app,
            &access,
            id,
            json!([{ "card_id": dmu(9), "position": 10 }]),
            linked,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{out:?}");

        let out = reserve(
            &app,
            &access,
            id,
            json!([
                { "card_id": dmu(1), "position": 0 },
                { "card_id": dmu(2), "position": 1 },
                { "card_id": dmu(3), "position": 2 },
                { "card_id": dmu(4), "position": 3 },
                // The same card twice is two gaps, valued twice.
                { "card_id": dmu(2), "position": 4 },
            ]),
        )
        .await;
        let summary = &out["binder"]["summary"];
        assert_eq!(summary["reserved_count"], 5, "{summary:?}");
        // 2.00 + 3.50 + 1.25 + 3.50; dmu(4) is etched-only, so unpriced.
        assert_eq!(summary["reserved_value_usd"], "10.25", "{summary:?}");
        assert_eq!(summary["reserved_unpriced_count"], 1, "{summary:?}");
        assert_eq!(summary["value_usd"], "10.00", "{summary:?}");
        assert_eq!(summary["card_count"], 1, "{summary:?}");
        if linked {
            assert_eq!(summary["fillable_count"], 1, "{summary:?}");
        } else {
            assert_eq!(summary["fillable_count"], 0, "{summary:?}");
        }

        // The plain detail read agrees with the write's.
        let detail = get_binder(&app, &access, id).await;
        assert_eq!(detail["summary"], *summary);
    }
}

#[tokio::test]
async fn no_priced_gap_is_null_never_zero_and_an_orphan_counts_nowhere() {
    use sea_orm::ActiveModelTrait;
    use sea_orm::ActiveValue::Set;

    let app = test_app_with_catalog().await;
    price_the_gaps(&app).await;
    let (access, _) = register(&app, "nogapvalue@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "N", "linked": true })).await);

    // No gaps at all: nothing to value, nothing unpriced.
    let detail = get_binder(&app, &access, id).await;
    assert!(
        detail["summary"]["reserved_value_usd"].is_null(),
        "{detail:?}"
    );
    assert_eq!(detail["summary"]["reserved_unpriced_count"], 0);
    assert_eq!(detail["summary"]["reserved_count"], 0);

    // Only unpriced gaps: still null, never "0.00".
    let out = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(4), "position": 0 }, { "card_id": dmu(4), "position": 1 }]),
    )
    .await;
    let summary = &out["binder"]["summary"];
    assert!(summary["reserved_value_usd"].is_null(), "{summary:?}");
    assert_eq!(summary["reserved_unpriced_count"], 2);
    assert_eq!(summary["reserved_count"], 2);

    // An orphaned reservation (its catalog card gone) is out of `reserved`, so out of the
    // count, the value and the unpriced count alike.
    binder_reservation::ActiveModel {
        binder_id: Set(i32::try_from(id).expect("id")),
        position: Set(5),
        card_id: Set(i32::MAX),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    }
    .insert(&app.state.db)
    .await
    .expect("orphan reservation");
    let rows = BinderReservation::find()
        .filter(binder_reservation::Column::BinderId.eq(i32::try_from(id).expect("id")))
        .all(&app.state.db)
        .await
        .expect("reservations");
    assert_eq!(rows.len(), 3);
    let detail = get_binder(&app, &access, id).await;
    assert_eq!(detail["summary"]["reserved_count"], 2);
    assert_eq!(detail["summary"]["reserved_unpriced_count"], 2);
    assert!(detail["summary"]["reserved_value_usd"].is_null());

    // A priced gap turns it into a value; filling it takes it back out.
    let out = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(3), "position": 2 }]),
    )
    .await;
    assert_eq!(out["binder"]["summary"]["reserved_value_usd"], "1.25");
    let (status, out) = place(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(3), "position": 2 }]),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out:?}");
    assert!(out["binder"]["summary"]["reserved_value_usd"].is_null());
    assert_eq!(out["binder"]["summary"]["value_usd"], "1.25");
}

#[tokio::test]
async fn the_public_read_never_values_the_gaps() {
    let app = test_app_with_catalog().await;
    price_the_gaps(&app).await;
    let (access, _) = register(&app, "publicgaps@example.com", PW).await;
    let id = id_of(&create_binder(&app, &access, json!({ "name": "P", "linked": false })).await);
    let out = reserve(
        &app,
        &access,
        id,
        json!([{ "card_id": dmu(1), "position": 0 }, { "card_id": dmu(4), "position": 1 }]),
    )
    .await;
    assert_eq!(out["binder"]["summary"]["reserved_value_usd"], "2.00");
    assert_eq!(out["binder"]["summary"]["reserved_unpriced_count"], 1);

    let handle = set_username(&app, &access, "gapper").await;
    let (status, _) = call(
        &app,
        "PATCH",
        &format!("/api/binders/mtg/{id}"),
        &access,
        json!({ "is_public": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, public) = send(&app, get(&format!("/api/u/{handle}/binders/{id}"))).await;
    assert_eq!(status, StatusCode::OK, "{public:?}");
    let summary = &public["summary"];
    assert!(summary["reserved_value_usd"].is_null(), "{summary:?}");
    assert!(summary["reserved_unpriced_count"].is_null(), "{summary:?}");
    assert!(summary["reserved_count"].is_null(), "{summary:?}");
    assert_eq!(public["reserved"], json!([]));

    // The list headers (owner's and public) carry no gap figure at all.
    let (_, _, list) = send(&app, get_with_bearer("/api/binders/mtg", &access)).await;
    assert!(
        list["data"][0].get("reserved_value_usd").is_none(),
        "{list:?}"
    );
    let (_, _, list) = send(&app, get(&format!("/api/u/{handle}/binders"))).await;
    assert!(
        list["data"][0].get("reserved_value_usd").is_none(),
        "{list:?}"
    );
}
