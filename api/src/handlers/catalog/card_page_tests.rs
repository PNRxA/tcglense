//! The shared card-page seam (`handlers::shared::card_page`) against SeaORM's paginator,
//! over the catalog's own fold ([`super::apply_unique`]): same rows, same order, same total,
//! for every sort, direction, `unique:` mode and page — SQLite here, Postgres in
//! `integration_pg::card_page_seam_matches_paginator_on_pg`.

use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, IntoActiveModel,
    PaginatorTrait, QueryFilter, QuerySelect, QueryTrait, Select,
};

use crate::db::Dialect;
use crate::entities::card;
use crate::handlers::shared::card_page::{
    count_select, fetch_card_page, fetch_card_rows, id_select,
};
use crate::handlers::shared::{SortDir, SortField, apply_card_sort};
use crate::scryfall::search::UniqueMode;

/// Every sort key the listings accept.
const SORTS: [SortField; 15] = [
    SortField::Number,
    SortField::Name,
    SortField::Rarity,
    SortField::Released,
    SortField::Cmc,
    SortField::Price,
    SortField::Set,
    SortField::Color,
    SortField::Wubrg,
    SortField::Power,
    SortField::Toughness,
    SortField::Edhrec,
    SortField::Eur,
    SortField::Tix,
    SortField::Artist,
];

/// A small catalog with every tie the sorts break: shared names across sets, shared
/// collector numbers, `NULL` sort keys, `unique:` groups (shared `oracle_id`, a `NULL`
/// one), and one folded foil-★ row the listing must skip.
pub(crate) async fn seed(db: &DatabaseConnection) {
    let rarities = [
        Some("common"),
        Some("rare"),
        None,
        Some("mythic"),
        Some("uncommon"),
    ];
    for id in 1..=30 {
        let n = id as usize;
        let row = card::Model {
            name: format!("Card {}", ["Alpha", "Beta", "Gamma", "Delta"][n % 4]),
            set_code: ["aaa", "bbb", "ccc"][n % 3].into(),
            collector_number: format!("{}{}", n % 7, if n.is_multiple_of(5) { "a" } else { "" }),
            collector_number_int: (!n.is_multiple_of(6)).then_some((n % 7) as i32),
            oracle_id: (!n.is_multiple_of(9)).then(|| format!("oracle-{}", n % 5)),
            illustration_id: Some(format!("art-{}", n % 4)),
            rarity: rarities[n % 5].map(str::to_string),
            released_at: (!n.is_multiple_of(4)).then(|| format!("2024-0{}-01", 1 + n % 3)),
            cmc: (!n.is_multiple_of(8)).then_some((n % 4) as f64),
            colors: Some(["", "R", "U,B", "W,U,B,R,G"][n % 4].into()),
            power: (!n.is_multiple_of(3)).then(|| (n % 5).to_string()),
            toughness: Some((n % 4).to_string()),
            price_usd: (n % 4 != 1).then(|| format!("{}.{:02}", n % 6, n)),
            price_usd_foil: Some(format!("{}.00", n % 3)),
            price_eur: (n.is_multiple_of(2)).then(|| format!("{}.50", n % 5)),
            price_tix: (n % 3 == 1).then(|| "0.02".to_string()),
            edhrec_rank: (n % 5 != 2).then_some((n % 6) as i32),
            artist: (n % 7 != 3).then(|| ["Ann", "Bob"][n % 2].to_string()),
            folded_onto_id: (id == 30).then_some(1),
            ..crate::test_support::card_model(id)
        };
        row.into_active_model()
            .reset_all()
            .insert(db)
            .await
            .expect("insert card");
    }
}

fn listing(
    sort: SortField,
    dir: SortDir,
    unique: Option<UniqueMode>,
    dialect: Dialect,
) -> Select<card::Entity> {
    let query = card::Entity::find()
        .filter(card::Column::Game.eq("mtg"))
        .filter(crate::scryfall::not_folded_foil_variant());
    let query = super::apply_unique(query, unique, dialect);
    apply_card_sort(query, sort, dir, false, dialect)
}

/// Every sort × direction × fold × page size, paged one past the end: the seam returns
/// exactly the paginator's rows in the paginator's order, and its total. Run on SQLite
/// here and on Postgres by `integration_pg::card_page_seam_matches_paginator_on_pg`.
pub(crate) async fn assert_matches_paginator(db: &DatabaseConnection, dialect: Dialect) {
    for sort in SORTS {
        for dir in [SortDir::Asc, SortDir::Desc] {
            for unique in [None, Some(UniqueMode::Cards), Some(UniqueMode::Art)] {
                for page_size in [1, 4, 7, 60] {
                    let query = listing(sort, dir, unique, dialect);
                    let paginator = query.clone().paginate(db, page_size);
                    let want_total = paginator.num_items().await.unwrap();
                    let pages = want_total.div_ceil(page_size) + 1;
                    for page in 1..=pages {
                        let want: Vec<i32> = paginator
                            .fetch_page(page - 1)
                            .await
                            .unwrap()
                            .into_iter()
                            .map(|row| row.id)
                            .collect();
                        let (rows, total) = fetch_card_page(db, query.clone(), page, page_size)
                            .await
                            .unwrap();
                        let got: Vec<i32> = rows.iter().map(|row| row.id).collect();
                        let at = format!("{sort:?} {dir:?} {unique:?} {page}/{page_size}");
                        assert_eq!(total, want_total, "total at {at}");
                        assert_eq!(got, want, "rows at {at}");
                    }
                    // The over-fetch reader is the same rows from an offset.
                    let want: Vec<i32> = query
                        .clone()
                        .offset(2)
                        .limit(5)
                        .all(db)
                        .await
                        .unwrap()
                        .into_iter()
                        .map(|row| row.id)
                        .collect();
                    let got: Vec<i32> = fetch_card_rows(db, query, 2, 5)
                        .await
                        .unwrap()
                        .into_iter()
                        .map(|row| row.id)
                        .collect();
                    assert_eq!(got, want, "rows from offset at {sort:?} {dir:?} {unique:?}");
                }
            }
        }
    }
}

#[tokio::test]
async fn matches_the_paginator_on_sqlite() {
    let db = crate::test_support::migrated_memory_db().await;
    seed(&db).await;
    assert_matches_paginator(&db, Dialect::Sqlite).await;
}

/// The count is the narrow, sort-free form on both backends — never the listing's ORDER
/// BY or its full column list — and still a `COUNT(*)` over a subquery (SQLite's
/// `unique:` fold is an outer `GROUP BY`, so only the wrapper counts groups).
#[test]
fn the_count_carries_no_order_by_and_no_wide_select() {
    for (dialect, backend) in [
        (Dialect::Sqlite, sea_orm::DatabaseBackend::Sqlite),
        (Dialect::Postgres, sea_orm::DatabaseBackend::Postgres),
    ] {
        for unique in [None, Some(UniqueMode::Cards)] {
            let sql = count_select(listing(SortField::Price, SortDir::Desc, unique, dialect))
                .build(backend)
                .to_string();
            assert!(!sql.contains("ORDER BY"), "{sql}");
            assert!(
                sql.starts_with(r#"SELECT "cards"."id" FROM "cards""#),
                "{sql}"
            );
            assert!(!sql.contains("price_usd_foil\" AS"), "{sql}");
        }
        // The id page keeps the order and selects nothing else.
        let sql = id_select(
            listing(SortField::Name, SortDir::Asc, None, dialect),
            60,
            60,
        )
        .build(backend)
        .to_string();
        assert!(
            sql.starts_with(r#"SELECT "cards"."id" FROM "cards""#),
            "{sql}"
        );
        assert!(sql.contains("ORDER BY"), "{sql}");
        assert!(sql.contains("LIMIT 60 OFFSET 60"), "{sql}");
    }
}

/// A count over SQLite's grouped `unique:` fold counts the groups, not the printings.
#[tokio::test]
async fn the_count_counts_fold_groups_on_sqlite() {
    let db = crate::test_support::migrated_memory_db().await;
    seed(&db).await;
    let plain = listing(SortField::Name, SortDir::Asc, None, Dialect::Sqlite);
    let folded = listing(
        SortField::Name,
        SortDir::Asc,
        Some(UniqueMode::Cards),
        Dialect::Sqlite,
    );
    let (_, all) = fetch_card_page(&db, plain, 1, 60).await.unwrap();
    let (rows, groups) = fetch_card_page(&db, folded, 1, 60).await.unwrap();
    assert_eq!(all, 29, "every listed printing (the folded star skipped)");
    // oracle-0..4 plus the three `NULL`-oracle rows (ids 9, 18, 27), each its own group.
    assert_eq!(groups, 8);
    assert_eq!(rows.len(), 8);
    // Past the end: nothing, with the true total.
    let past = listing(SortField::Name, SortDir::Asc, None, Dialect::Sqlite);
    let (rows, total) = fetch_card_page(&db, past, 3, 15).await.unwrap();
    assert!(rows.is_empty());
    assert_eq!(total, 29);
}
