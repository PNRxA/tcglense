//! The precon ranking's **catalog side**: every precon of a game folded by gameplay identity
//! ([`super::fold::build_catalog`]), read from the database and memoised per process.
//!
//! Measured (`docs/tradeoffs.md` § the precon ranking): on a ~2,300-precon / ~195k-row
//! fixture against a 40k-holding collection, reading the decklists joined to their cards and
//! pricing their identities is ~80% of an uncached ranking, and none of it depends on the
//! caller. So it is folded once and shared by every caller until the data it was folded from
//! can have changed, which is exactly two events:
//!
//! * **the precon tables were rebuilt** — the sealed sync replaces them wholesale, re-minting
//!   every id (the tables are `AUTOINCREMENT` on SQLite and serial on Postgres), so the
//!   game's `MAX(precon_decks.id)` — [`catalog_version`] — moves with every rebuild; and
//! * **card prices or rows moved** — only background passes write those, and each bumps the
//!   game's analytics **price epoch** ([`crate::analytics_cache::AnalyticsCache::price_epoch`]).
//!
//! The memo is keyed on both, so it never outlives either. A degraded analytics backend (no
//! epoch to key on) bypasses it: the catalog side is folded per request, which is slower,
//! never wrong. Concurrent misses fold once: the per-game slot's async lock is held across
//! the fold, and a cancelled leader just drops it (the next waiter folds instead).
//!
//! Held per-[`AppState`] (like the product card index) because the test suites build many
//! independent states over independent databases in one process.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::entities::precon_deck_card::PreconBoard;
use crate::entities::prelude::{Card, PreconDeck, PreconDeckCard};
use crate::entities::{card, precon_deck, precon_deck_card};
use crate::error::AppError;
use crate::handlers::shared::load_cheapest_by_oracle;
use crate::state::AppState;

use super::fold::{CatalogRow, PreconCatalog, build_catalog};

/// The boards that make a precon's **deck proper** — the command zone and the mainboard, the
/// copies `precon_decks.card_count` and the tile's `price_usd` count. The sideboard (extras a
/// box ships beside the deck) is never part of what "building" a precon means.
pub(super) const DECK_PROPER_BOARDS: [PreconBoard; 2] = [PreconBoard::Commander, PreconBoard::Main];

/// Which rebuild of a game's precon tables is live: the highest precon id (`None` when the
/// game has none). One indexed aggregate.
pub(super) async fn catalog_version(state: &AppState, game: &str) -> Result<Option<i32>, AppError> {
    Ok(PreconDeck::find()
        .select_only()
        .column_as(precon_deck::Column::Id.max(), "version")
        .filter(precon_deck::Column::Game.eq(game))
        .into_tuple::<Option<i32>>()
        .one(&state.db)
        .await?
        .flatten())
}

/// A folded catalog side and what it was folded from.
struct Memo {
    version: Option<i32>,
    epoch: i64,
    catalog: Arc<PreconCatalog>,
}

/// The per-process memo held in [`AppState`]: one slot per game.
#[derive(Default)]
pub struct PreconCatalogCache {
    slots: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<Memo>>>>>,
}

impl PreconCatalogCache {
    /// The folded catalog side of `game` at `version` (from [`catalog_version`]), from the
    /// memo when it was folded at this version and price epoch, else folded now (and kept).
    pub(super) async fn get(
        &self,
        state: &AppState,
        game: &str,
        version: Option<i32>,
    ) -> Result<Arc<PreconCatalog>, AppError> {
        let Some(epoch) = state.analytics_cache.price_epoch(game).await else {
            return Ok(Arc::new(load_catalog(state, game).await?));
        };
        let slot = {
            let mut slots = self.slots.lock().expect("precon catalog slots mutex");
            slots.entry(game.to_string()).or_default().clone()
        };
        let mut memo = slot.lock().await;
        if let Some(hit) = memo
            .as_ref()
            .filter(|memo| memo.version == version && memo.epoch == epoch)
        {
            return Ok(hit.catalog.clone());
        }
        let catalog = Arc::new(load_catalog(state, game).await?);
        *memo = Some(Memo {
            version,
            epoch,
            catalog: catalog.clone(),
        });
        Ok(catalog)
    }
}

/// Fold every precon of `game` from the database: the slugs, the deck-proper rows joined to
/// their catalog cards (a row whose card is gone is skipped, as every precon read skips it),
/// and the cheapest printing of every identity they run (chunked through the shared
/// cheapest-printing seam).
async fn load_catalog(state: &AppState, game: &str) -> Result<PreconCatalog, AppError> {
    let slugs: HashMap<i32, String> = PreconDeck::find()
        .select_only()
        .column(precon_deck::Column::Id)
        .column(precon_deck::Column::Slug)
        .filter(precon_deck::Column::Game.eq(game))
        .into_tuple::<(i32, String)>()
        .all(&state.db)
        .await?
        .into_iter()
        .collect();
    if slugs.is_empty() {
        return Ok(PreconCatalog::default());
    }
    let rows = deck_proper_catalog_rows(state, game).await?;
    let oracle_ids: HashSet<&str> = rows
        .iter()
        .filter_map(|row| row.oracle_id.as_deref().filter(|id| !id.is_empty()))
        .collect();
    let cheapest = load_cheapest_by_oracle(&state.db, game, &oracle_ids).await?;
    Ok(build_catalog(rows, &slugs, &cheapest))
}

/// Every deck-proper row of `game`'s precons joined to the five card columns the fold reads.
/// The game filter rides the join to `precon_decks` (a precon card row carries no game).
async fn deck_proper_catalog_rows(
    state: &AppState,
    game: &str,
) -> Result<Vec<CatalogRow>, AppError> {
    type Row = (
        i32,
        i32,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<Row> = PreconDeckCard::find()
        .select_only()
        .column(precon_deck_card::Column::PreconDeckId)
        .column(precon_deck_card::Column::Quantity)
        .column(card::Column::OracleId)
        .column(card::Column::Name)
        .column(card::Column::TypeLine)
        .column(card::Column::PriceUsd)
        .column(card::Column::PriceUsdFoil)
        .inner_join(Card)
        .inner_join(PreconDeck)
        .filter(precon_deck::Column::Game.eq(game))
        .filter(
            precon_deck_card::Column::Board
                .is_in(DECK_PROPER_BOARDS.iter().map(|board| board.as_str())),
        )
        .into_tuple()
        .all(&state.db)
        .await?;
    Ok(rows
        .into_iter()
        .map(
            |(precon_id, quantity, oracle_id, name, type_line, price_usd, price_usd_foil)| {
                CatalogRow {
                    precon_id,
                    quantity,
                    oracle_id,
                    name,
                    type_line,
                    price_usd,
                    price_usd_foil,
                }
            },
        )
        .collect())
}
