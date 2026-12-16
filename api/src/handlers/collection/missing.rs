//! "What am I missing from this set, and what would it cost?" — the printings of a set the
//! collection does not hold, counted and valued. A core with no REST route yet: the MCP
//! `get_holdings_analysis` tool's `set_missing` kind pages it ([`missing_in_set_page`]), and
//! its `sets` kind dresses each collection set row with the totals ([`missing_totals_by_set`]).
//!
//! One definition for both:
//!
//! - **Collection only.** A wish list is what is wanted; nothing is "missing" from it.
//! - **A set's printings** are its grid rows — [`catalog_cards`] (so a folded foil-★ is not a
//!   printing of its own) narrowed by `set_code`.
//! - **A held printing covers its grid row**: `COALESCE(folded_onto_id, id)` of every held
//!   card in the set, so a held ★ covers the base it folds onto.
//! - **Missing** = the printings whose id is not covered. The count is the enumeration (the
//!   listing's own total, the rows the value sums over), never `card_count − owned_cards`:
//!   the provider's stored set count includes printings the catalog doesn't list, and a held
//!   base *and* its held ★ are two owned rows but one grid row.
//! - **The value** is one copy of each missing printing in its cheapest finish —
//!   [`cheapest_single_cents`], the lower of `usd` and `usd_foil`; etched is a price, not a
//!   holding, and is ignored (an etched-only printing is unpriced). An unpriced printing adds
//!   nothing and is counted in `unpriced`, never valued at zero.
//!
//! Both queries are bounded by the named sets and use bound parameters through SeaORM's
//! query API (no raw SQL, so both backends); the fold, order and page run in Rust — one set
//! is bounded, and sorting by the same cents the total sums keeps the sort key and the
//! figure one number (the catalog's SQL `price` sort is a `COALESCE`, not the minimum).

use std::collections::{HashMap, HashSet};

use sea_orm::{
    ColumnTrait, DatabaseConnection, EntityTrait, FromQueryResult, JoinType, QueryFilter,
    QuerySelect, RelationTrait, Select,
};

use crate::entities::prelude::{Card, CardSet, CollectionItem};
use crate::entities::{card, card_set, collection_item};
use crate::error::AppError;
use crate::handlers::catalog::catalog_cards;
use crate::handlers::shared::valuation::{cheapest_single_cents, format_cents};
use crate::handlers::shared::{CardResponse, Page, build_page, load_set};
use crate::state::AppState;

/// The order a [`missing_in_set_page`] lists the missing printings in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MissingSort {
    /// Cheapest-finish price, dearest first; unpriced last; ties in collector order.
    #[default]
    Price,
    /// Collector-number order.
    Number,
}

/// What a set's missing printings add up to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MissingTotals {
    /// Missing printings, exact.
    pub cards: u64,
    /// One copy of each priced missing printing in its cheapest finish, USD; `None` when none
    /// is priced.
    pub value_usd: Option<String>,
    /// Missing printings with no regular or foil price (they add nothing to `value_usd`).
    pub unpriced: u64,
}

/// One page of a set's missing printings, with the set and its totals.
#[derive(Debug)]
pub(crate) struct MissingSetPage {
    pub set: card_set::Model,
    /// The set's published card count (the sets tile's completion denominator).
    pub set_cards: i32,
    /// Printings of the set held (the sets tile's `owned_cards`).
    pub held_cards: u64,
    pub totals: MissingTotals,
    /// The page of missing printings; `total` is `totals.cards`.
    pub page: Page<CardResponse>,
}

/// The columns of a set printing the fold, order and value read (never the wide row).
#[derive(Debug, Clone, FromQueryResult)]
struct Printing {
    id: i32,
    set_code: String,
    collector_number: String,
    collector_number_int: Option<i32>,
    price_usd: Option<String>,
    price_usd_foil: Option<String>,
}

/// A missing printing, with its cheapest-finish price resolved once.
#[derive(Debug, Clone)]
struct Missing {
    id: i32,
    set_code: String,
    collector_number: String,
    collector_number_int: Option<i32>,
    cents: Option<i128>,
}

/// The user's held cards in `codes`: `(card id, set code, folded_onto_id)` per row.
async fn held_rows(
    db: &DatabaseConnection,
    user_id: i32,
    game: &str,
    codes: &[String],
) -> Result<Vec<(i32, String, Option<i32>)>, AppError> {
    Ok(CollectionItem::find()
        .select_only()
        .column(card::Column::Id)
        .column(card::Column::SetCode)
        .column(card::Column::FoldedOntoId)
        .join(JoinType::InnerJoin, collection_item::Relation::Card.def())
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game))
        .filter(card::Column::SetCode.is_in(codes.iter().map(String::as_str)))
        .into_tuple()
        .all(db)
        .await?)
}

/// **A set's printings**, the one definition: its grid rows — [`catalog_cards`] (so a folded
/// foil-★ is not a printing of its own) narrowed by `set_code`. The missing fold below and
/// the binder set import (`handlers::binders::import`) both start here.
pub(crate) fn set_grid_query(game: &str, codes: &[String]) -> Select<card::Entity> {
    catalog_cards(game).filter(card::Column::SetCode.is_in(codes.iter().map(String::as_str)))
}

/// The grid row a held printing covers: `COALESCE(folded_onto_id, id)` — a held foil-★
/// covers the base it folds onto.
pub(crate) fn grid_id(id: i32, folded_onto_id: Option<i32>) -> i32 {
    folded_onto_id.unwrap_or(id)
}

/// The grid printings of `codes` ([`set_grid_query`]).
async fn set_printings(
    db: &DatabaseConnection,
    game: &str,
    codes: &[String],
) -> Result<Vec<Printing>, AppError> {
    Ok(set_grid_query(game, codes)
        .select_only()
        .column(card::Column::Id)
        .column(card::Column::SetCode)
        .column(card::Column::CollectorNumber)
        .column(card::Column::CollectorNumberInt)
        .column(card::Column::PriceUsd)
        .column(card::Column::PriceUsdFoil)
        .into_model::<Printing>()
        .all(db)
        .await?)
}

/// The grid ids the held rows cover: a held foil-★ covers the base it folds onto.
fn covered_ids(held: &[(i32, String, Option<i32>)]) -> HashSet<i32> {
    held.iter()
        .map(|(id, _, folded_onto)| grid_id(*id, *folded_onto))
        .collect()
}

/// The printings no held row covers, each priced at its cheapest finish.
fn missing_of(printings: Vec<Printing>, covered: &HashSet<i32>) -> Vec<Missing> {
    printings
        .into_iter()
        .filter(|p| !covered.contains(&p.id))
        .map(|p| Missing {
            cents: cheapest_single_cents(p.price_usd.as_deref(), p.price_usd_foil.as_deref()),
            id: p.id,
            set_code: p.set_code,
            collector_number: p.collector_number,
            collector_number_int: p.collector_number_int,
        })
        .collect()
}

/// Fold missing printings into their totals.
fn totals<'a>(missing: impl IntoIterator<Item = &'a Missing>) -> MissingTotals {
    let mut cards = 0u64;
    let mut unpriced = 0u64;
    let mut cents: Option<i128> = None;
    for m in missing {
        cards += 1;
        match m.cents {
            Some(c) => cents = Some(cents.unwrap_or(0) + c),
            None => unpriced += 1,
        }
    }
    MissingTotals {
        cards,
        value_usd: cents.map(format_cents),
        unpriced,
    }
}

/// Collector order: the numeric part (unnumbered last), the raw number, then the id.
fn number_order(a: &Missing, b: &Missing) -> std::cmp::Ordering {
    let key = |m: &Missing| (m.collector_number_int.is_none(), m.collector_number_int);
    key(a)
        .cmp(&key(b))
        .then_with(|| a.collector_number.cmp(&b.collector_number))
        .then_with(|| a.id.cmp(&b.id))
}

/// Order the missing printings for `sort`.
fn order(missing: &mut [Missing], sort: MissingSort) {
    match sort {
        MissingSort::Number => missing.sort_by(number_order),
        MissingSort::Price => missing.sort_by(|a, b| {
            // Priced before unpriced; dearer first; ties in collector order.
            (b.cents.is_some(), b.cents)
                .cmp(&(a.cents.is_some(), a.cents))
                .then_with(|| number_order(a, b))
        }),
    }
}

/// The ids on 1-based `page` of `page_size` (an out-of-range page is empty).
fn page_ids(missing: &[Missing], page: u64, page_size: u64) -> Vec<i32> {
    let skip =
        usize::try_from(page.saturating_sub(1).saturating_mul(page_size)).unwrap_or(usize::MAX);
    let take = usize::try_from(page_size).unwrap_or(usize::MAX);
    missing.iter().skip(skip).take(take).map(|m| m.id).collect()
}

/// One page of the printings of set `code` that `user_id`'s collection does not hold, in
/// `sort` order, with the set's totals. An unknown set is [`load_set`]'s 404.
pub(crate) async fn missing_in_set_page(
    state: &AppState,
    user_id: i32,
    game: &str,
    code: &str,
    sort: MissingSort,
    page: u64,
    page_size: u64,
) -> Result<MissingSetPage, AppError> {
    let db = &state.db;
    // Canonicalise the set (and 404 an unknown one) exactly as the catalog does.
    let set = load_set(state, game, code).await?;
    // The published count, through the same folded-row seam as the sets tile.
    let folded = crate::scryfall::folded_counts_in_set(db, game, &set.code).await?;
    let set_cards = folded.adjust(&set.code, set.card_count);

    let codes = [set.code.clone()];
    let held = held_rows(db, user_id, game, &codes).await?;
    let printings = set_printings(db, game, &codes).await?;
    let mut missing = missing_of(printings, &covered_ids(&held));
    let totals = totals(&missing);
    order(&mut missing, sort);

    // The page's full rows by primary key, put back in the page's order.
    let ids = page_ids(&missing, page, page_size);
    let mut rows: HashMap<i32, card::Model> = if ids.is_empty() {
        HashMap::new()
    } else {
        Card::find()
            .filter(card::Column::Id.is_in(ids.iter().copied()))
            .all(db)
            .await?
            .into_iter()
            .map(|c| (c.id, c))
            .collect()
    };
    let data = ids
        .iter()
        .filter_map(|id| rows.remove(id))
        .map(CardResponse::from)
        .collect();

    Ok(MissingSetPage {
        set,
        set_cards,
        held_cards: held.len() as u64,
        page: build_page(data, page, page_size, totals.cards),
        totals,
    })
}

/// The missing totals of each of `codes` for `user_id`'s collection — one entry per code that
/// has a `card_sets` row (a set with nothing missing is all zeros). A code with **no**
/// `card_sets` row is left out, never zeroed: [`missing_in_set_page`] answers `404` for such
/// a set (`load_set`), so its tile must not claim figures the listing then refuses. Three
/// queries for every code together, never one per set.
pub(crate) async fn missing_totals_by_set(
    db: &DatabaseConnection,
    user_id: i32,
    game: &str,
    codes: &[String],
) -> Result<HashMap<String, MissingTotals>, AppError> {
    if codes.is_empty() {
        return Ok(HashMap::new());
    }
    let known: HashSet<String> = CardSet::find()
        .select_only()
        .column(card_set::Column::Code)
        .filter(card_set::Column::Game.eq(game))
        .filter(card_set::Column::Code.is_in(codes.iter().cloned()))
        .into_tuple::<String>()
        .all(db)
        .await?
        .into_iter()
        .collect();
    let codes: Vec<String> = codes
        .iter()
        .filter(|code| known.contains(*code))
        .cloned()
        .collect();
    if codes.is_empty() {
        return Ok(HashMap::new());
    }
    let held = held_rows(db, user_id, game, &codes).await?;
    let printings = set_printings(db, game, &codes).await?;
    Ok(totals_by_set(
        &codes,
        missing_of(printings, &covered_ids(&held)),
    ))
}

/// Group missing printings into per-set totals, every code present.
fn totals_by_set(codes: &[String], missing: Vec<Missing>) -> HashMap<String, MissingTotals> {
    let mut by_set: HashMap<String, Vec<Missing>> = HashMap::new();
    for m in missing {
        by_set.entry(m.set_code.clone()).or_default().push(m);
    }
    codes
        .iter()
        .map(|code| {
            let t = by_set.get(code).map(totals).unwrap_or_default();
            (code.clone(), t)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{card_model, insert_user, migrated_memory_db};
    use chrono::Utc;
    use sea_orm::{ActiveModelTrait, IntoActiveModel, Set};

    fn printing(id: i32, number: &str, usd: Option<&str>, foil: Option<&str>) -> Printing {
        Printing {
            id,
            set_code: "tst".into(),
            collector_number: number.into(),
            collector_number_int: number.trim_end_matches('★').parse().ok(),
            price_usd: usd.map(str::to_string),
            price_usd_foil: foil.map(str::to_string),
        }
    }

    #[test]
    fn a_held_star_covers_its_base_and_the_value_is_the_cheapest_finish() {
        let printings = vec![
            printing(1, "1", Some("2.00"), Some("10.00")), // regular cheaper
            printing(2, "2", Some("9.00"), Some("3.00")),  // foil cheaper: min wins
            printing(3, "3", None, Some("1.50")),          // foil-only
            printing(4, "4", None, None),                  // unpriced (or etched-only)
            printing(5, "5", Some("0.25"), None),          // base of a held star
        ];
        // The ★ (id 50) folds onto 5; id 1 is held directly.
        let held = vec![
            (50, "tst".to_string(), Some(5)),
            (1, "tst".to_string(), None),
        ];
        let missing = missing_of(printings, &covered_ids(&held));
        let ids: Vec<i32> = missing.iter().map(|m| m.id).collect();
        assert_eq!(ids, [2, 3, 4]);
        let t = totals(&missing);
        assert_eq!(
            t,
            MissingTotals {
                cards: 3,
                value_usd: Some("4.50".into()),
                unpriced: 1,
            }
        );
        // Nothing priced is `None`, never zero.
        let none = totals(&missing_of(
            vec![printing(9, "9", None, None)],
            &HashSet::new(),
        ));
        assert_eq!((none.cards, none.value_usd, none.unpriced), (1, None, 1));
        assert_eq!(totals(&[]), MissingTotals::default());
    }

    #[test]
    fn both_sorts_order_and_page() {
        let printings = vec![
            printing(1, "10", Some("1.00"), None),
            printing(2, "2", None, None),
            printing(3, "3", Some("5.00"), None),
            printing(4, "1", Some("1.00"), None),
            Printing {
                collector_number_int: None,
                ..printing(5, "X", Some("7.00"), None)
            },
        ];
        let mut missing = missing_of(printings, &HashSet::new());
        order(&mut missing, MissingSort::Number);
        assert_eq!(page_ids(&missing, 1, 10), [4, 2, 3, 1, 5]);
        order(&mut missing, MissingSort::Price);
        // Dearest first, the 1.00 tie in collector order, unpriced last.
        assert_eq!(page_ids(&missing, 1, 10), [5, 3, 4, 1, 2]);
        assert_eq!(page_ids(&missing, 1, 2), [5, 3]);
        assert_eq!(page_ids(&missing, 3, 2), [2]);
        assert!(page_ids(&missing, 4, 2).is_empty());
        assert!(page_ids(&missing, u64::MAX, u64::MAX).is_empty());
    }

    async fn insert(db: &DatabaseConnection, card: card::Model) -> i32 {
        card.into_active_model()
            .insert(db)
            .await
            .expect("insert card")
            .id
    }

    async fn hold(db: &DatabaseConnection, user_id: i32, card_id: i32) {
        let now = Utc::now();
        collection_item::ActiveModel {
            user_id: Set(user_id),
            game: Set("mtg".into()),
            card_id: Set(card_id),
            quantity: Set(1),
            foil_quantity: Set(0),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("insert holding");
    }

    #[tokio::test]
    async fn totals_by_set_read_the_users_own_holdings_and_the_folded_grid() {
        let db = migrated_memory_db().await;
        let me = insert_user(&db, "me@example.com").await;
        let other = insert_user(&db, "other@example.com").await;
        let priced = |id: i32, set: &str, usd: Option<&str>, foil: Option<&str>| card::Model {
            set_code: set.into(),
            price_usd: usd.map(str::to_string),
            price_usd_foil: foil.map(str::to_string),
            ..card_model(id)
        };
        // Set "aaa": a base (1) with its folded ★ (2), a dear foil-only card (3), an
        // etched-only card (4).
        insert(&db, priced(1, "aaa", Some("1.00"), None)).await;
        insert(
            &db,
            card::Model {
                collector_number: "1★".into(),
                folded_onto_id: Some(1),
                ..priced(2, "aaa", None, Some("8.00"))
            },
        )
        .await;
        insert(&db, priced(3, "aaa", None, Some("4.00"))).await;
        insert(
            &db,
            card::Model {
                price_usd_etched: Some("6.00".into()),
                ..priced(4, "aaa", None, None)
            },
        )
        .await;
        // Set "bbb": two cards, regular dearer than foil on one.
        insert(&db, priced(5, "bbb", Some("3.00"), Some("2.00"))).await;
        insert(&db, priced(6, "bbb", Some("0.50"), None)).await;

        // Both sets have metadata rows; "zzz" (and "nometa", below) has none.
        crate::test_support::insert_card_set(&db, "aaa", "Set A", None).await;
        crate::test_support::insert_card_set(&db, "bbb", "Set B", None).await;

        // I hold only the ★ of "aaa" and card 6; the other user holds everything else.
        hold(&db, me, 2).await;
        hold(&db, me, 6).await;
        for id in [1, 3, 4, 5] {
            hold(&db, other, id).await;
        }

        let codes = vec!["aaa".to_string(), "bbb".to_string(), "zzz".to_string()];
        let by_set = missing_totals_by_set(&db, me, "mtg", &codes)
            .await
            .expect("totals");
        // The held ★ covers its base: "aaa" lacks 3 (4.00) and the unpriced etched-only 4.
        assert_eq!(
            by_set["aaa"],
            MissingTotals {
                cards: 2,
                value_usd: Some("4.00".into()),
                unpriced: 1,
            }
        );
        // "bbb" lacks 5, at its cheaper foil price.
        assert_eq!(
            by_set["bbb"],
            MissingTotals {
                cards: 1,
                value_usd: Some("2.00".into()),
                unpriced: 0,
            }
        );
        // A code with no `card_sets` row is left out (its `set_missing` is a 404).
        assert!(!by_set.contains_key("zzz"), "{by_set:?}");
        // …even one whose cards are held and listed: no totals the listing would refuse.
        insert(&db, priced(7, "nometa", Some("1.00"), None)).await;
        insert(&db, priced(8, "nometa", Some("2.00"), None)).await;
        hold(&db, me, 7).await;
        let nometa = missing_totals_by_set(&db, me, "mtg", &["nometa".to_string()])
            .await
            .expect("totals");
        assert!(nometa.is_empty(), "{nometa:?}");
        assert!(
            missing_totals_by_set(&db, me, "mtg", &[])
                .await
                .expect("empty")
                .is_empty()
        );

        // Holding the base and its ★ both covers one grid row once.
        hold(&db, me, 1).await;
        let aaa = missing_totals_by_set(&db, me, "mtg", &codes[..1])
            .await
            .expect("totals");
        assert_eq!(aaa["aaa"].cards, 2);
    }
}
