//! The market trends' database reads: the reference dates, the two **date slices** a window
//! compares, and the singles catalog side. Every read is a bounded, indexed shape — no
//! correlated per-row subplan, no full-history aggregate:
//!
//! - **Dates** are `MAX(as_of_date)` over `game = ? AND as_of_date <= bound`, a backward seek
//!   on `m…050`'s `(game, as_of_date, {card,product}_id)` index that stops at the first entry —
//!   the same tiny-point-seek shape the collection movers' reference date rides. The
//!   **reference** (latest) date is bounded by the completed-capture stamp
//!   ([`crate::catalog::capture_state`]), never the raw newest date: the daily capture writes a
//!   day in autocommitted batches, so until it finishes the newest date is a partial slice.
//!   With no stamp yet (a fresh or seeded database, or a deployment that hasn't captured since
//!   the stamp shipped) it is the unbounded `MAX`.
//! - **A slice** is every row of one `(game, as_of_date)` — one contiguous range of that same
//!   index, walked in id order — read in keyset pages of [`PAGE`] rows (`… AND id > last ORDER
//!   BY id LIMIT n`), so no statement materialises a whole day and no connection is held across
//!   an await of anything but the next page. Each row is cut to a compact [`SliceRow`] (id +
//!   two cent values) as it arrives; the decimal strings never accumulate.
//! - **The catalog side** is the listed printings' `(id, set_code, rarity, released_at)`
//!   through [`crate::handlers::catalog::catalog_cards`] — the one base query every grid starts
//!   from, so a folded foil-★ variant is absent by construction — keyset-paged by id the same
//!   way, and the products' `(id, released_at)` likewise. A missing release date falls back to
//!   its set's (`card_sets`, one small read of the game's sets per load). Both are read once
//!   per epoch into the shared reference (`reference.rs`), never per window or per row.

use sea_orm::prelude::DateTimeUtc;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

use crate::catalog::capture_state;
use std::collections::HashMap;

use crate::entities::prelude::{Card, CardPriceHistory, CardSet, Product, ProductPriceHistory};
use crate::entities::{card, card_price_history, card_set, product, product_price_history};
use crate::error::AppError;
use crate::handlers::catalog::catalog_cards;
use crate::handlers::shared::valuation::price_cents;

use super::rank::{CardMeta, CardMetaBuilder, Day, ReleaseDays, SliceCents, SliceRow, parse_day};

/// Rows per keyset page.
const PAGE: u64 = 20_000;

/// Which price-history twin a read targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum History {
    Cards,
    Products,
}

/// A stored decimal price as integer cents (`None` when unpriced, unparseable or absurd).
fn cents(price: Option<&str>) -> Option<SliceCents> {
    price_cents(price).and_then(|c| SliceCents::try_from(c).ok())
}

/// The latest **completely captured** snapshot date of `game` in `table`: the newest date at or
/// before the capture stamp, or the newest date at all when nothing is stamped yet.
pub(crate) async fn reference_date(
    db: &DatabaseConnection,
    table: History,
    game: &str,
) -> Result<Option<String>, AppError> {
    let dataset = match table {
        History::Cards => capture_state::CARD_CAPTURE,
        History::Products => capture_state::PRODUCT_CAPTURE,
    };
    let stamp = capture_state::completed_date(db, game, dataset).await?;
    snapshot_date(db, table, game, stamp.as_deref()).await
}

/// The card-price reference date ([`reference_date`]) together with the capture stamp's
/// `finished_at` (`None` with no stamp) — what changes when the stamped day's rows are
/// rewritten by a same-day re-capture, which the date alone can't show
/// ([`capture_state::completed_stamp`]). One stamp read, so the pair is consistent.
pub(crate) async fn reference_capture(
    db: &DatabaseConnection,
    game: &str,
) -> Result<Option<(String, Option<DateTimeUtc>)>, AppError> {
    let stamp = capture_state::completed_stamp(db, game, capture_state::CARD_CAPTURE).await?;
    let (bound, finished_at) = match stamp {
        Some((date, finished_at)) => (Some(date), finished_at),
        None => (None, None),
    };
    Ok(snapshot_date(db, History::Cards, game, bound.as_deref())
        .await?
        .map(|date| (date, finished_at)))
}

/// The newest snapshot date of `game` in `table`, at or before `on_or_before` when given.
pub(crate) async fn snapshot_date(
    db: &DatabaseConnection,
    table: History,
    game: &str,
    on_or_before: Option<&str>,
) -> Result<Option<String>, AppError> {
    let date = match table {
        History::Cards => {
            let mut query = CardPriceHistory::find()
                .select_only()
                .column_as(card_price_history::Column::AsOfDate.max(), "as_of_date")
                .filter(card_price_history::Column::Game.eq(game));
            if let Some(bound) = on_or_before {
                query = query.filter(card_price_history::Column::AsOfDate.lte(bound));
            }
            query.into_tuple::<Option<String>>().one(db).await?
        }
        History::Products => {
            let mut query = ProductPriceHistory::find()
                .select_only()
                .column_as(product_price_history::Column::AsOfDate.max(), "as_of_date")
                .filter(product_price_history::Column::Game.eq(game));
            if let Some(bound) = on_or_before {
                query = query.filter(product_price_history::Column::AsOfDate.lte(bound));
            }
            query.into_tuple::<Option<String>>().one(db).await?
        }
    };
    Ok(date.flatten())
}

/// Every row of `game`'s snapshot on `date`, as compact cent rows sorted by id.
pub(crate) async fn load_slice(
    db: &DatabaseConnection,
    table: History,
    game: &str,
    date: &str,
) -> Result<Vec<SliceRow>, AppError> {
    type Raw = (i32, Option<String>, Option<String>);
    let mut slice: Vec<SliceRow> = Vec::new();
    let mut after = i32::MIN;
    loop {
        let page: Vec<Raw> = match table {
            History::Cards => {
                CardPriceHistory::find()
                    .select_only()
                    .column(card_price_history::Column::CardId)
                    .column(card_price_history::Column::PriceUsd)
                    .column(card_price_history::Column::PriceUsdFoil)
                    .filter(card_price_history::Column::Game.eq(game))
                    .filter(card_price_history::Column::AsOfDate.eq(date))
                    .filter(card_price_history::Column::CardId.gt(after))
                    .order_by_asc(card_price_history::Column::CardId)
                    .limit(PAGE)
                    .into_tuple()
                    .all(db)
                    .await?
            }
            History::Products => {
                ProductPriceHistory::find()
                    .select_only()
                    .column(product_price_history::Column::ProductId)
                    .column(product_price_history::Column::PriceUsd)
                    .column(product_price_history::Column::PriceUsdFoil)
                    .filter(product_price_history::Column::Game.eq(game))
                    .filter(product_price_history::Column::AsOfDate.eq(date))
                    .filter(product_price_history::Column::ProductId.gt(after))
                    .order_by_asc(product_price_history::Column::ProductId)
                    .limit(PAGE)
                    .into_tuple()
                    .all(db)
                    .await?
            }
        };
        let full = page.len() as u64 == PAGE;
        if let Some(last) = page.last() {
            after = last.0;
        }
        slice.extend(page.into_iter().map(|(id, usd, foil)| SliceRow {
            id,
            usd: cents(usd.as_deref()),
            foil: cents(foil.as_deref()),
        }));
        if !full {
            break;
        }
    }
    // Keyset order is id order already; sorting is a cheap guarantee for the merge-join.
    slice.sort_unstable_by_key(|row| row.id);
    slice.dedup_by_key(|row| row.id);
    // The latest slice is held for a whole epoch (`reference.rs`): don't keep growth slack.
    slice.shrink_to_fit();
    Ok(slice)
}

/// Each of `game`'s sets' release day, by set code — the fallback for a printing or product
/// with no release date of its own. One read of the game's few hundred set rows.
async fn set_release_days(
    db: &DatabaseConnection,
    game: &str,
) -> Result<HashMap<String, Day>, AppError> {
    let rows: Vec<(String, Option<String>)> = CardSet::find()
        .select_only()
        .column(card_set::Column::Code)
        .column(card_set::Column::ReleasedAt)
        .filter(card_set::Column::Game.eq(game))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(code, released)| Some((code, parse_day(released.as_deref())?)))
        .collect())
}

/// The listed printings of `game` (folded foil-★ variants excluded) with their set, rarity and
/// release date (the printing's own, else its set's).
pub(super) async fn load_card_meta(
    db: &DatabaseConnection,
    game: &str,
) -> Result<CardMeta, AppError> {
    type Raw = (i32, String, Option<String>, Option<String>);
    let set_days = set_release_days(db, game).await?;
    let mut meta = CardMetaBuilder::default();
    let mut after = i32::MIN;
    loop {
        let page: Vec<Raw> = catalog_cards(game)
            .select_only()
            .column(card::Column::Id)
            .column(card::Column::SetCode)
            .column(card::Column::Rarity)
            .column(card::Column::ReleasedAt)
            .filter(card::Column::Id.gt(after))
            .order_by_asc(card::Column::Id)
            .limit(PAGE)
            .into_tuple()
            .all(db)
            .await?;
        let full = page.len() as u64 == PAGE;
        if let Some(last) = page.last() {
            after = last.0;
        }
        for (id, set_code, rarity, released) in page {
            let released =
                parse_day(released.as_deref()).or_else(|| set_days.get(&set_code).copied());
            meta.push(id, set_code, rarity, released);
        }
        if !full {
            break;
        }
    }
    Ok(meta.finish())
}

/// `game`'s products' release dates (the product's own, else its set's); a product with
/// neither is left out (compared as if released long ago).
pub(super) async fn load_product_releases(
    db: &DatabaseConnection,
    game: &str,
) -> Result<ReleaseDays, AppError> {
    release_days(db, game, |after| async move {
        Product::find()
            .select_only()
            .column(product::Column::Id)
            .column(product::Column::ReleasedAt)
            .column(product::Column::SetCode)
            .filter(product::Column::Game.eq(game))
            .filter(product::Column::Id.gt(after))
            .order_by_asc(product::Column::Id)
            .limit(PAGE)
            .into_tuple()
            .all(db)
            .await
    })
    .await
}

/// **Every** printing's release date in `game` (its own, else its set's) — folded foil-★
/// variants included, unlike [`load_card_meta`]'s listed printings: the big-move alerts
/// ([`crate::move_alerts`]) value what a user holds, and a held ★ is its own card id with its
/// own price history, so its release guard must resolve too. A printing with no date is left
/// out (compared as if released long ago).
pub(crate) async fn load_card_releases(
    db: &DatabaseConnection,
    game: &str,
) -> Result<ReleaseDays, AppError> {
    release_days(db, game, |after| async move {
        Card::find()
            .select_only()
            .column(card::Column::Id)
            .column(card::Column::ReleasedAt)
            .column(card::Column::SetCode)
            .filter(card::Column::Game.eq(game))
            .filter(card::Column::Id.gt(after))
            .order_by_asc(card::Column::Id)
            .limit(PAGE)
            .into_tuple()
            .all(db)
            .await
    })
    .await
}

/// The keyset walk both release-date loaders share: `page(after)` reads the next
/// `(id, released_at, set_code)` page in id order ([`PAGE`] rows); a missing date falls back to
/// the set's.
async fn release_days<F, Fut>(
    db: &DatabaseConnection,
    game: &str,
    page: F,
) -> Result<ReleaseDays, AppError>
where
    F: Fn(i32) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<(i32, Option<String>, String)>, sea_orm::DbErr>>,
{
    let set_days = set_release_days(db, game).await?;
    let mut rows: Vec<(i32, Day)> = Vec::new();
    let mut after = i32::MIN;
    loop {
        let page = page(after).await?;
        let full = page.len() as u64 == PAGE;
        if let Some(last) = page.last() {
            after = last.0;
        }
        rows.extend(page.into_iter().filter_map(|(id, released, set_code)| {
            let day = parse_day(released.as_deref()).or_else(|| set_days.get(&set_code).copied());
            Some((id, day?))
        }));
        if !full {
            break;
        }
    }
    Ok(ReleaseDays::from_rows(rows))
}
