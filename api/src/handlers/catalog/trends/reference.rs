//! The **reference side** of one game's trends, shared by every window computed in one price
//! epoch: each series' latest complete capture date and that date's slice, plus the singles
//! catalog metadata. Every window compares *against* the same latest slice — only its baseline
//! date differs — so the six windows of a game read the latest slice and the `catalog_cards`
//! metadata once per epoch, not once each: a further window costs one baseline-date seek and
//! one baseline slice.
//!
//! The dates are read when the reference is built ([`Reference::load`]); each slice and the
//! metadata only on first need (a window with no baseline never reads them, and sealed never
//! reads the metadata). Held by [`super::cache::MarketTrendsCache`], one per game, replaced
//! when the epoch moves (or the memo ages out) — so memory is bounded to one reference per
//! game: about 20 bytes per latest-slice row (cards and products) plus 12 per listed printing
//! (~3.7 MB for Magic's ~110k printings and ~10k products), next to the transient baseline
//! slice a computation reads.

use sea_orm::DatabaseConnection;
use tokio::sync::OnceCell;

use crate::error::AppError;

use super::load::{History, load_card_meta, load_slice, reference_date};
use super::rank::{CardMeta, SliceRow};

/// One series' latest complete capture: its date and, once read, its slice.
#[derive(Debug, Default)]
pub(super) struct SeriesReference {
    /// The newest completely captured date (`None` = no history).
    date: Option<String>,
    slice: OnceCell<Vec<SliceRow>>,
}

/// One game's reference side (see the module docs).
#[derive(Debug, Default)]
pub(crate) struct Reference {
    cards: SeriesReference,
    products: SeriesReference,
    meta: OnceCell<CardMeta>,
}

impl Reference {
    /// Resolve both series' reference dates (the slices load lazily).
    pub(super) async fn load(db: &DatabaseConnection, game: &str) -> Result<Self, AppError> {
        Ok(Self {
            cards: SeriesReference {
                date: reference_date(db, History::Cards, game).await?,
                slice: OnceCell::new(),
            },
            products: SeriesReference {
                date: reference_date(db, History::Products, game).await?,
                slice: OnceCell::new(),
            },
            meta: OnceCell::new(),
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

    /// The listed printings' set and rarity, read on first use.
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
            },
            ..Self::default()
        }
    }
}
