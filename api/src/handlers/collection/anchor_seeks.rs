//! How the collection analytics reads run their per-holding anchor seeks: split into ranges of
//! item ids, a few at a time, under one process-wide limit.
//!
//! The anchor queries of [`super::price_movements`], [`super::value_change`] and
//! [`super::value_history`] are driven from a holdings table and run a handful of correlated
//! `LIMIT 1` seeks ([`super::price_movements::SnapshotSeek`]) per held item. As one statement
//! that is strictly serial: on a cold cache each item waits for its own random index-leaf read
//! before the next one starts, so the time grows with the holding count however cheap each
//! seek is. [`AnchorSeeks::fetch`] runs the **same** query once per contiguous, non-overlapping
//! range of held item ids instead (`… AND item_id BETWEEN first AND last`), up to
//! [`STREAMS_PER_READ`] at once, and concatenates the rows in range order.
//!
//! What keeps that safe:
//! - **One shared limit.** Every anchor query of every concurrent analytics read takes a permit
//!   from the one [`AnchorSeeks`] in `AppState`, sized at half the DB pool
//!   ([`crate::db::half_pool`]), so these reads can never take the pool from the rest of the
//!   API. A permit is taken before the connection and covers exactly one query; nothing is held
//!   while waiting for another.
//! - **Staggered starts.** The collection page fires the three reads together over the same
//!   items, so each starts a third of the way round from the last ([`AnchorRead`]): they read
//!   different index pages first and find each other's already cached, rather than queueing on
//!   the same ones.
//! - **No split where it can't help.** A small holding set, or a pool whose half is one
//!   connection (SQLite always), runs the original query with no range filter.

use futures_util::{StreamExt, TryStreamExt, stream};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, FromQueryResult, QueryFilter, Select};
use tokio::sync::Semaphore;

use super::analytics_inputs::HoldingRow;
use crate::error::AppError;

/// Held items per range. Small enough that a typical large collection makes more ranges than
/// streams (~1,300 cards → 9), so one slow range doesn't hold up the read.
const ITEMS_PER_RANGE: usize = 150;

/// The most ranges one query splits into, however large the collection; past this the ranges
/// grow instead.
const MAX_RANGES: usize = 32;

/// How many of its ranges one read runs at once. Measured locally: eight were no faster.
const STREAMS_PER_READ: usize = 4;

/// Which analytics read is asking, which decides where in the ranges it starts.
#[derive(Debug, Clone, Copy)]
pub(super) enum AnchorRead {
    Movers,
    ValueChange,
    ValueHistory,
}

impl AnchorRead {
    /// The index of the first of `ranges` ranges this read starts: 0, 1/3 or 2/3 of the way
    /// round.
    fn first_range(self, ranges: usize) -> usize {
        let thirds = match self {
            Self::Movers => 0,
            Self::ValueChange => 1,
            Self::ValueHistory => 2,
        };
        ranges * thirds / 3
    }
}

/// An inclusive range of held item ids.
type IdRange = (i32, i32);

/// The process-wide runner for per-holding anchor queries (one per [`crate::state::AppState`]).
pub struct AnchorSeeks {
    permits: Semaphore,
    /// Held items per range; `usize::MAX` = never split.
    items_per_range: usize,
}

impl AnchorSeeks {
    /// Sized for a DB pool of `max_connections`: half of it, at least one. With a single
    /// permit ranges could only run one after another, so nothing is split.
    pub(crate) fn new(max_connections: u32) -> Self {
        let permits = crate::db::half_pool(max_connections);
        Self {
            permits: Semaphore::new(permits),
            items_per_range: if permits > 1 {
                ITEMS_PER_RANGE
            } else {
                usize::MAX
            },
        }
    }

    /// Run `query` — one row per held item, already scoped to the user and game — over
    /// `holdings`, split on `item_col` (the holdings table's item id) as the module docs
    /// describe. Rows come back in range order whatever order the ranges finished in; within a
    /// range the order is the database's, as it is for the whole unsplit query. The first
    /// error ends the read.
    pub(super) async fn fetch<E, C, M>(
        &self,
        db: &DatabaseConnection,
        read: AnchorRead,
        query: Select<E>,
        item_col: C,
        holdings: &[HoldingRow],
    ) -> Result<Vec<M>, AppError>
    where
        E: EntityTrait,
        C: ColumnTrait,
        M: FromQueryResult + Send,
    {
        let ranges = split_ranges(
            holdings.iter().map(|h| h.item_id).collect(),
            self.items_per_range,
        );
        if ranges.len() <= 1 {
            return self.limited(query.into_model::<M>().all(db)).await;
        }
        self.run(read, &ranges, |(first, last)| {
            query
                .clone()
                .filter(item_col.between(first, last))
                .into_model::<M>()
                .all(db)
        })
        .await
    }

    /// Run `fetch` for every range, up to [`STREAMS_PER_READ`] at once, starting at `read`'s
    /// own range, and concatenate the results in range order.
    async fn run<T, Fut, Err>(
        &self,
        read: AnchorRead,
        ranges: &[IdRange],
        fetch: impl Fn(IdRange) -> Fut,
    ) -> Result<Vec<T>, AppError>
    where
        Fut: Future<Output = Result<Vec<T>, Err>>,
        AppError: From<Err>,
    {
        // Built up front (a future does nothing until polled), so the stream below owns plain
        // futures rather than a borrowing closure.
        let pending: Vec<_> = rotated(ranges.len(), read.first_range(ranges.len()))
            .map(|index| {
                let rows = self.limited(fetch(ranges[index]));
                async move { Ok::<_, AppError>((index, rows.await?)) }
            })
            .collect();
        let mut done: Vec<(usize, Vec<T>)> = stream::iter(pending)
            .buffer_unordered(STREAMS_PER_READ)
            .try_collect()
            .await?;
        done.sort_unstable_by_key(|(index, _)| *index);
        Ok(done.into_iter().flat_map(|(_, rows)| rows).collect())
    }

    /// Run one query under a permit: taken before the query asks for a connection, released as
    /// soon as it finishes, fails or is dropped.
    async fn limited<T, Err>(
        &self,
        query: impl Future<Output = Result<T, Err>>,
    ) -> Result<T, AppError>
    where
        AppError: From<Err>,
    {
        let _permit = self
            .permits
            .acquire()
            .await
            .map_err(|_| AppError::Internal("the anchor-seek limiter is closed".to_string()))?;
        Ok(query.await?)
    }

    /// A runner with its own limits, so a test can force the split on any backend
    /// (`items_per_range` small) or off (`usize::MAX`).
    #[cfg(test)]
    fn with_limits(permits: usize, items_per_range: usize) -> Self {
        Self {
            permits: Semaphore::new(permits),
            items_per_range,
        }
    }
}

/// Split held item ids into contiguous, non-overlapping inclusive ranges, ascending, of about
/// `items_per_range` ids each (never more than [`MAX_RANGES`]), sized within one id of each
/// other. Every id falls in exactly one range.
fn split_ranges(mut ids: Vec<i32>, items_per_range: usize) -> Vec<IdRange> {
    ids.sort_unstable();
    ids.dedup();
    let count = ids.len().div_ceil(items_per_range.max(1)).min(MAX_RANGES);
    (0..count)
        .map(|i| {
            let (start, end) = (i * ids.len() / count, (i + 1) * ids.len() / count);
            (ids[start], ids[end - 1])
        })
        .collect()
}

/// `0..len`, starting at `first` and wrapping round.
fn rotated(len: usize, first: usize) -> impl Iterator<Item = usize> {
    (first..len).chain(0..first.min(len))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use chrono::{NaiveDate, Utc};
    use sea_orm::{ActiveModelTrait, Set};

    use super::*;
    use crate::entities::prelude::{CardPriceHistory, ProductPriceHistory};
    use crate::entities::{
        card_price_history, collection_product_item, product_price_history, user,
    };
    use crate::handlers::collection::{
        MoversParams, ValueChangeParams, movers_body, value_change_body, value_history_body,
    };
    use crate::handlers::shared::PriceParams;
    use crate::scryfall::{GAME, format_date};
    use crate::state::AppState;
    use crate::test_support::{
        insert_card, insert_holding, insert_product, insert_user, migrated_memory_db, test_config,
    };

    const READS: [AnchorRead; 3] = [
        AnchorRead::Movers,
        AnchorRead::ValueChange,
        AnchorRead::ValueHistory,
    ];

    /// Sparse, unsorted ids, as a real collection's are.
    fn sparse_ids(count: i32) -> Vec<i32> {
        (0..count).rev().map(|i| i * 7 + i % 5).collect()
    }

    #[test]
    fn split_keeps_small_holdings_in_one_range() {
        assert!(split_ranges(Vec::new(), ITEMS_PER_RANGE).is_empty());
        assert_eq!(split_ranges(vec![42], ITEMS_PER_RANGE), [(42, 42)]);
        assert_eq!(split_ranges(vec![9, 3, 5], ITEMS_PER_RANGE), [(3, 9)]);
        assert_eq!(split_ranges(sparse_ids(150), ITEMS_PER_RANGE).len(), 1);
        assert_eq!(split_ranges(sparse_ids(151), ITEMS_PER_RANGE).len(), 2);
        assert_eq!(split_ranges(sparse_ids(5_000), usize::MAX).len(), 1);
    }

    #[test]
    fn split_covers_every_id_exactly_once() {
        for (count, expected) in [(151, 2), (1_305, 9), (4_800, 32), (50_000, MAX_RANGES)] {
            let ids = sparse_ids(count);
            let ranges = split_ranges(ids.clone(), ITEMS_PER_RANGE);
            assert_eq!(ranges.len(), expected, "{count} ids");
            assert!(ranges.iter().all(|(first, last)| first <= last));
            assert!(
                ranges.windows(2).all(|pair| pair[0].1 < pair[1].0),
                "ascending, no overlap"
            );
            let sizes: Vec<usize> = ranges
                .iter()
                .map(|(first, last)| ids.iter().filter(|id| (first..=last).contains(id)).count())
                .collect();
            // No overlap, so a full sum means each id is in exactly one range.
            assert_eq!(sizes.iter().sum::<usize>(), ids.len());
            assert!(sizes.iter().max().unwrap() - sizes.iter().min().unwrap() <= 1);
        }
    }

    #[test]
    fn split_ignores_duplicate_ids() {
        assert_eq!(split_ranges(vec![1, 1, 2, 2, 3, 3], 2), [(1, 1), (2, 3)]);
    }

    #[test]
    fn rotation_visits_every_range_once_from_its_start() {
        assert_eq!(rotated(5, 0).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        assert_eq!(rotated(5, 3).collect::<Vec<_>>(), [3, 4, 0, 1, 2]);
        assert_eq!(rotated(0, 0).count(), 0);
        assert_eq!(READS.map(|read| read.first_range(9)), [0, 3, 6]);
        for len in 1..=MAX_RANGES {
            for read in READS {
                let mut order: Vec<usize> = rotated(len, read.first_range(len)).collect();
                order.sort_unstable();
                assert_eq!(order, (0..len).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn a_pool_too_small_to_share_never_splits() {
        for connections in [0, 1, 2, 3] {
            let seeks = AnchorSeeks::new(connections);
            assert_eq!(seeks.permits.available_permits(), 1);
            assert_eq!(seeks.items_per_range, usize::MAX);
        }
        let seeks = AnchorSeeks::new(10);
        assert_eq!(seeks.permits.available_permits(), 5);
        assert_eq!(seeks.items_per_range, ITEMS_PER_RANGE);
    }

    /// The most fetches running at once while each of `reads` runs over ten ranges; also
    /// checks that every read's rows come back in range order.
    async fn peak_concurrency(seeks: &AnchorSeeks, reads: &[AnchorRead]) -> usize {
        let ranges: Vec<IdRange> = (0..10).map(|i| (i * 10, i * 10 + 9)).collect();
        let (running, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let (running, peak) = (&running, &peak);
        let results = futures_util::future::join_all(reads.iter().map(|&read| {
            seeks.run(read, &ranges, |(first, last)| async move {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                // Later ranges finish first, so completion order is never range order.
                tokio::time::sleep(Duration::from_millis(200 - first as u64)).await;
                running.fetch_sub(1, Ordering::SeqCst);
                Ok::<_, AppError>(vec![first, last])
            })
        }))
        .await;
        let in_order: Vec<i32> = ranges.iter().flat_map(|&(a, b)| [a, b]).collect();
        for rows in results {
            assert_eq!(rows.expect("read"), in_order);
        }
        peak.load(Ordering::SeqCst)
    }

    #[tokio::test(start_paused = true)]
    async fn concurrency_stays_within_the_shared_limit() {
        let seeks = AnchorSeeks::with_limits(5, 1);
        assert_eq!(peak_concurrency(&seeks, &READS).await, 5);
        // One read alone is held to its own stream cap, however many permits are free.
        let roomy = AnchorSeeks::with_limits(16, 1);
        assert_eq!(
            peak_concurrency(&roomy, &READS[..1]).await,
            STREAMS_PER_READ
        );
        assert_eq!(seeks.permits.available_permits(), 5);
        assert_eq!(roomy.permits.available_permits(), 16);
    }

    #[tokio::test(start_paused = true)]
    async fn an_error_in_one_range_surfaces_and_releases_every_permit() {
        let seeks = AnchorSeeks::with_limits(3, 1);
        let ranges: Vec<IdRange> = (0..8).map(|i| (i, i)).collect();
        let result = seeks
            .run(AnchorRead::ValueChange, &ranges, |(first, _)| async move {
                tokio::time::sleep(Duration::from_millis(10)).await;
                if first == 4 {
                    return Err(AppError::Internal("range 4 failed".to_string()));
                }
                // The others outlast the failure, so they are dropped while holding permits.
                tokio::time::sleep(Duration::from_secs(60)).await;
                Ok(vec![first])
            })
            .await;
        assert!(
            matches!(&result, Err(AppError::Internal(message)) if message == "range 4 failed"),
            "{result:?}"
        );
        assert_eq!(seeks.permits.available_permits(), 3);
    }

    /// Days back from today on which prices were captured. The hole between today and three
    /// days ago, with both priced alike, is what sends the movers' 1D retry through its
    /// separate baseline query.
    const CAPTURES: [i64; 11] = [0, 3, 5, 9, 20, 33, 45, 300, 400, 800, 1_200];

    /// The `(date, regular, foil)` rows captured for the `i`-th item. Every seventh item has no
    /// history at all, every fifth none before this month, each misses a capture of its own,
    /// and some are never priced in one finish.
    fn captured(i: i64, today: NaiveDate) -> Vec<(String, Option<String>, Option<String>)> {
        if i % 7 == 3 {
            return Vec::new();
        }
        CAPTURES
            .into_iter()
            .enumerate()
            .filter(|&(nth, back)| {
                // The three newest stay, so the fallback always has its dates.
                nth < 3 || (nth as i64 != 3 + i % 8 && !(i % 5 == 0 && back > 30))
            })
            .map(|(_, back)| {
                let age = back.max(3);
                // Some items rise, some fall, some hold.
                let cents = 100 + (i * 37 + age * (i % 11 - 5)).rem_euclid(900);
                let price = |cents: i64| format!("{}.{:02}", cents / 100, cents % 100);
                (
                    format_date(today - chrono::Duration::days(back)),
                    (i % 6 != 1).then(|| price(cents)),
                    (i % 4 != 2).then(|| price(cents * 2 + age)),
                )
            })
            .collect()
    }

    /// Two users' interleaved card and sealed holdings (so each one's ids have gaps) over
    /// patchy price history. Returns the first user.
    async fn seed(db: &DatabaseConnection) -> user::Model {
        let uid = insert_user(db, "anchors@x.test").await;
        let other = insert_user(db, "anchors-other@x.test").await;
        let today = Utc::now().date_naive();
        let now = Utc::now();
        let (mut cards, mut products) = (Vec::new(), Vec::new());
        for i in 0..60_i32 {
            let owner = if i % 3 == 2 { other } else { uid };
            let card_id = insert_card(db, &format!("anchor-card-{i}")).await;
            insert_holding(db, owner, card_id, i % 3, i % 4).await;
            let external = format!("9{i:04}");
            let product_id =
                insert_product(db, &external, &external, "tst", "Booster Box", None).await;
            collection_product_item::ActiveModel {
                user_id: Set(owner),
                game: Set(GAME.to_string()),
                product_id: Set(product_id),
                quantity: Set(1 + i % 2),
                foil_quantity: Set(i % 2),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(db)
            .await
            .expect("insert product holding");
            for (date, usd, foil) in captured(i64::from(i), today) {
                cards.push(card_price_history::ActiveModel {
                    game: Set(GAME.to_string()),
                    card_id: Set(card_id),
                    as_of_date: Set(date.clone()),
                    price_usd: Set(usd.clone()),
                    price_usd_foil: Set(foil.clone()),
                    created_at: Set(now),
                    ..Default::default()
                });
                products.push(product_price_history::ActiveModel {
                    game: Set(GAME.to_string()),
                    product_id: Set(product_id),
                    as_of_date: Set(date),
                    price_usd: Set(usd),
                    price_usd_foil: Set(foil),
                    created_at: Set(now),
                    ..Default::default()
                });
            }
        }
        CardPriceHistory::insert_many(cards)
            .exec(db)
            .await
            .expect("insert card history");
        ProductPriceHistory::insert_many(products)
            .exec(db)
            .await
            .expect("insert product history");
        user::Entity::find_by_id(uid)
            .one(db)
            .await
            .expect("load user")
            .expect("user exists")
    }

    fn state_with(db: &DatabaseConnection, seeks: AnchorSeeks) -> AppState {
        let http = reqwest::Client::builder().build().expect("http");
        let mut state =
            AppState::new(test_config(), db.clone(), http.clone(), http, None).expect("state");
        state.anchor_seeks = Arc::new(seeks);
        state
    }

    /// Every body the three reads can answer, each read's windows in turn and the three reads
    /// at once, as the collection page fires them.
    async fn every_body(state: &AppState, user: &user::Model) -> Vec<(String, String)> {
        let windows = [
            None,
            Some("day"),
            Some("week"),
            Some("month"),
            Some("year"),
            Some("two_year"),
            Some("three_year"),
            Some("all_time"),
        ];
        let ranges = [
            None,
            Some("7d"),
            Some("30d"),
            Some("1y"),
            Some("2y"),
            Some("3y"),
            Some("all"),
        ];
        let text = |body: Result<Vec<u8>, AppError>| {
            String::from_utf8(body.expect("body")).expect("utf-8 JSON")
        };
        let movers = async {
            let mut out = Vec::new();
            for window in windows {
                let params = MoversParams {
                    window: window.map(str::to_string),
                    min_price: None,
                };
                let body = movers_body(state, user, GAME, &params).await;
                out.push((format!("movers {window:?}"), text(body)));
            }
            out
        };
        let change = async {
            let mut out = Vec::new();
            for window in windows {
                let params = ValueChangeParams {
                    window: window.map(str::to_string),
                };
                let body = value_change_body(state, user, GAME, &params).await;
                out.push((format!("value change {window:?}"), text(body)));
            }
            out
        };
        let history = async {
            let mut out = Vec::new();
            for range in ranges {
                let params = PriceParams {
                    range: range.map(str::to_string),
                };
                let body = value_history_body(state, user, GAME, &params).await;
                out.push((format!("value history {range:?}"), text(body)));
            }
            out
        };
        let (movers, change, history) = tokio::join!(movers, change, history);
        [movers, change, history].concat()
    }

    /// Seed `db` and check that the split reads answer byte for byte what the single queries
    /// do. Shared with the live-Postgres suite (`crate::integration_pg`).
    pub(crate) async fn assert_split_matches_single(db: &DatabaseConnection) {
        let user = seed(db).await;
        // 40 held items of each kind: ten ranges of four.
        let split = state_with(db, AnchorSeeks::with_limits(4, 4));
        let single = state_with(db, AnchorSeeks::with_limits(4, usize::MAX));

        let expected = every_body(&single, &user).await;
        let actual = every_body(&split, &user).await;
        assert_eq!(expected.len(), 23);
        for ((name, want), (_, got)) in expected.iter().zip(&actual) {
            assert_eq!(got, want, "{name}");
        }

        // The fixture really exercises what it claims to: figures, and the 1D retry's own
        // baseline query for both kinds.
        let movers: serde_json::Value = serde_json::from_str(&expected[0].1).expect("JSON");
        let fallback = format_date(Utc::now().date_naive() - chrono::Duration::days(3));
        for series in [&movers, &movers["sealed"]] {
            assert_eq!(series["day_as_of"], fallback.as_str());
            for list in ["gainers", "losers"] {
                assert_eq!(series["week"][list].as_array().map(Vec::len), Some(5));
            }
        }
        let change: serde_json::Value = serde_json::from_str(&expected[8].1).expect("JSON");
        assert!(change["cards"]["change_usd"].is_string());
        assert!(change["sealed"]["change_usd"].is_string());
        for state in [&split, &single] {
            assert_eq!(state.anchor_seeks.permits.available_permits(), 4);
        }
    }

    #[tokio::test]
    async fn split_reads_answer_what_the_single_queries_do() {
        assert_split_matches_single(&migrated_memory_db().await).await;
    }

    /// The split really reaches the query: with holdings loaded for only the outer items, the
    /// ranges skip the two between them, which the whole query (one range) still returns.
    #[tokio::test]
    async fn fetch_filters_each_range_and_leaves_one_range_alone() {
        use crate::entities::collection_item;
        use crate::entities::prelude::CollectionItem;
        use sea_orm::QuerySelect;

        #[derive(FromQueryResult)]
        struct Row {
            item_id: i32,
        }
        let db = migrated_memory_db().await;
        let uid = insert_user(&db, "ranges@x.test").await;
        for card_id in 1..=6 {
            insert_holding(&db, uid, card_id, 1, 0).await;
        }
        let holdings = [6, 1, 5, 2].map(|id| HoldingRow::from((id, 1, 0)));
        for (items_per_range, expected) in
            [(2, vec![1, 2, 5, 6]), (usize::MAX, vec![1, 2, 3, 4, 5, 6])]
        {
            let query = CollectionItem::find()
                .select_only()
                .column_as(collection_item::Column::CardId, "item_id")
                .filter(collection_item::Column::UserId.eq(uid));
            let rows: Vec<Row> = AnchorSeeks::with_limits(2, items_per_range)
                .fetch(
                    &db,
                    AnchorRead::ValueHistory,
                    query,
                    collection_item::Column::CardId,
                    &holdings,
                )
                .await
                .expect("fetch");
            let ids: Vec<i32> = rows.into_iter().map(|row| row.item_id).collect();
            assert_eq!(ids, expected, "{items_per_range} per range");
        }
    }
}
