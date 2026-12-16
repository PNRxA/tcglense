//! The **reference side** of one game's trends, shared by every window computed in one price
//! epoch: each series' latest complete capture date and that date's slice, the series' total
//! market value on that date, plus the singles catalog metadata (set, rarity, release date)
//! and the products' release dates. Every window compares *against* the same latest slice —
//! only its baseline date differs — so the six windows of a game read the latest slice and the
//! `catalog_cards` metadata once per epoch, not once each: a further window costs one
//! baseline-date seek and one baseline slice.
//!
//! The dates are read when the reference is built ([`Reference::load`]); each slice and the
//! metadata only on first need. Every window reports the series' window-independent total
//! ([`Reference::total`], summed once per epoch from the latest slice — and, for singles, the
//! card metadata), so the first window of an epoch reads both even when it has no baseline;
//! sealed never reads the card metadata, and only a window with a baseline reads the product
//! release dates. Held by [`super::cache::MarketTrendsCache`], one per game, replaced when the
//! epoch moves (or the memo ages out) — so memory is bounded to one reference per game: about
//! 20 bytes per latest-slice row (cards and products) plus 16 per listed printing and 8 per
//! dated product (~4.2 MB for Magic's ~110k printings and ~10k products), next to the
//! transient baseline slice a computation reads.

use sea_orm::DatabaseConnection;
use tokio::sync::OnceCell;

use crate::error::AppError;

use super::load::{History, load_card_meta, load_product_releases, load_slice, reference_date};
use super::rank::{CardMeta, ReleaseDays, SliceRow, Total, total_value};

/// One series' latest complete capture: its date and, once read, its slice.
#[derive(Debug, Default)]
pub(super) struct SeriesReference {
    /// The newest completely captured date (`None` = no history).
    date: Option<String>,
    slice: OnceCell<Vec<SliceRow>>,
    /// The total market value on `date`, summed on first use.
    total: OnceCell<Total>,
}

/// One game's reference side (see the module docs).
#[derive(Debug, Default)]
pub(crate) struct Reference {
    cards: SeriesReference,
    products: SeriesReference,
    meta: OnceCell<CardMeta>,
    product_releases: OnceCell<ReleaseDays>,
}

impl Reference {
    /// Resolve both series' reference dates (the slices load lazily).
    pub(super) async fn load(db: &DatabaseConnection, game: &str) -> Result<Self, AppError> {
        Ok(Self {
            cards: SeriesReference {
                date: reference_date(db, History::Cards, game).await?,
                slice: OnceCell::new(),
                total: OnceCell::new(),
            },
            products: SeriesReference {
                date: reference_date(db, History::Products, game).await?,
                slice: OnceCell::new(),
                total: OnceCell::new(),
            },
            meta: OnceCell::new(),
            product_releases: OnceCell::new(),
        })
    }

    fn series(&self, table: History) -> &SeriesReference {
        match table {
            History::Cards => &self.cards,
            History::Products => &self.products,
        }
    }

    /// The series' latest complete capture date.
    pub(super) fn date(&self, table: History) -> Option<&str> {
        self.series(table).date.as_deref()
    }

    /// The series' latest slice, read on first use (`None` when the series has no history).
    pub(super) async fn slice(
        &self,
        db: &DatabaseConnection,
        table: History,
        game: &str,
    ) -> Result<Option<&[SliceRow]>, AppError> {
        let series = self.series(table);
        let Some(date) = series.date.as_deref() else {
            return Ok(None);
        };
        let slice = series
            .slice
            .get_or_try_init(|| load_slice(db, table, game, date))
            .await?;
        Ok(Some(slice.as_slice()))
    }

    /// The series' total market value on its latest complete date (see
    /// [`super::rank::total_value`]): every item priced that day, one copy each at regular else
    /// foil, singles restricted to the listed printings. The same for every window and floor of
    /// the epoch; zero when the series has no history.
    pub(super) async fn total(
        &self,
        db: &DatabaseConnection,
        table: History,
        game: &str,
    ) -> Result<Total, AppError> {
        let series = self.series(table);
        if series.date.is_none() {
            return Ok(Total::default());
        }
        let total = series
            .total
            .get_or_try_init(|| async {
                let slice = self.slice(db, table, game).await?.unwrap_or_default();
                let listed = match table {
                    History::Cards => Some(self.card_meta(db, game).await?),
                    History::Products => None,
                };
                Ok::<_, AppError>(total_value(slice, listed))
            })
            .await?;
        Ok(*total)
    }

    /// The products' release dates, read on first use.
    pub(super) async fn product_releases(
        &self,
        db: &DatabaseConnection,
        game: &str,
    ) -> Result<&ReleaseDays, AppError> {
        self.product_releases
            .get_or_try_init(|| load_product_releases(db, game))
            .await
    }

    /// The listed printings' set, rarity and release date, read on first use.
    pub(super) async fn card_meta(
        &self,
        db: &DatabaseConnection,
        game: &str,
    ) -> Result<&CardMeta, AppError> {
        self.meta.get_or_try_init(|| load_card_meta(db, game)).await
    }

    /// A reference with fixed dates and no database behind it (cache tests).
    #[cfg(test)]
    pub(super) fn dated(cards: Option<&str>) -> Self {
        Self {
            cards: SeriesReference {
                date: cards.map(str::to_string),
                slice: OnceCell::new(),
                total: OnceCell::new(),
            },
            ..Self::default()
        }
    }
}
