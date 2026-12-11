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
//! The memo is keyed on both, so it never outlives either — and it is also aged out after the
//! analytics cache's own body TTL ([`crate::analytics_cache::BODY_TTL`]): the epoch is only as
//! reliable as that cache, which tolerates a failed bump or a reset counter because every body
//! expires within the TTL, so the memo takes the same backstop rather than serving a pre-tick
//! fold until the next bump. A degraded analytics backend (no epoch to key on) bypasses it: the
//! catalog side is folded per request, which is slower, never wrong. Concurrent misses fold
//! once: the per-game slot's async lock is held across the fold, and a cancelled leader just
//! drops it (the next waiter folds instead).
//!
//! **One snapshot per fold.** The decklists (slugs included) are one statement — the slug rides
//! the row query's own join to `precon_decks` — so a fold racing the sealed sync's wholesale
//! rebuild reads either the old precons or the new, never old slugs over new rows. The cheapest
//! lookup is a later statement, but it only prices identities, so a race there is a briefly
//! stale price, never a lost precon. And a fold whose [`catalog_version`] moved while it ran is
//! returned to the request that folded it (it is a consistent read either way) but **not**
//! memoised: it may be a read of a rebuild the caller's version does not name, and keeping it
//! under that version would serve it to every request still queued on it. The next request
//! reads the new version and folds anew.
//!
//! Held per-[`AppState`] (like the product card index) because the test suites build many
//! independent states over independent databases in one process.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use sea_orm::sea_query::{Expr, SimpleExpr};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::analytics_cache::BODY_TTL;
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
    /// When it was folded: a memo older than [`BODY_TTL`] is a miss whatever its keys say.
    folded_at: Instant,
    catalog: Arc<PreconCatalog>,
}

impl Memo {
    /// Whether this memo answers a read at `version` and `epoch` made at `now`.
    fn answers(&self, version: Option<i32>, epoch: i64, now: Instant) -> bool {
        self.version == version
            && self.epoch == epoch
            && now.saturating_duration_since(self.folded_at) < BODY_TTL
    }
}

/// The per-process memo held in [`AppState`]: one slot per game.
#[derive(Default)]
pub struct PreconCatalogCache {
    slots: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<Memo>>>>>,
}

impl PreconCatalogCache {
    /// The folded catalog side of `game` at `version` (from [`catalog_version`]), from the
    /// memo when it was folded at this version and price epoch within [`BODY_TTL`], else
    /// folded now (and kept, unless the version moved while it was folded).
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
            .filter(|memo| memo.answers(version, epoch, Instant::now()))
        {
            return Ok(hit.catalog.clone());
        }
        let folded_at = Instant::now();
        let catalog = Arc::new(load_catalog(state, game).await?);
        // A rebuild committed while this folded: serve the fold, keep nothing (module docs).
        if catalog_version(state, game).await? == version {
            *memo = Some(Memo {
                version,
                epoch,
                folded_at,
                catalog: catalog.clone(),
            });
        }
        Ok(catalog)
    }
}

/// Fold every precon of `game` from the database: the deck-proper rows joined to their
/// precon's slug and their catalog cards in one statement (a row whose card is gone is
/// skipped, as every precon read skips it), then the cheapest printing of every identity they
/// run (chunked through the shared cheapest-printing seam).
async fn load_catalog(state: &AppState, game: &str) -> Result<PreconCatalog, AppError> {
    let (rows, slugs) = deck_proper_catalog_rows(state, game).await?;
    if rows.is_empty() {
        return Ok(PreconCatalog::default());
    }
    let oracle_ids: HashSet<&str> = rows
        .iter()
        .filter_map(|row| row.oracle_id.as_deref().filter(|id| !id.is_empty()))
        .collect();
    let cheapest = load_cheapest_by_oracle(&state.db, game, &oracle_ids).await?;
    Ok(build_catalog(rows, &slugs, &cheapest))
}

/// Every deck-proper row of `game`'s precons joined to the card columns the fold reads, and
/// the slug of every precon those rows belong to — one statement, so the two can never come
/// from two sides of a rebuild. The game filter rides the join to `precon_decks` (a precon
/// card row carries no game). `card_faces` is selected only where `type_line` is NULL (a
/// `CASE`, `ELSE NULL`), so the basic-land test can read a reversible printing's first face
/// without pulling every row's faces JSON into the fold.
async fn deck_proper_catalog_rows(
    state: &AppState,
    game: &str,
) -> Result<(Vec<CatalogRow>, HashMap<i32, String>), AppError> {
    type Row = (
        i32,
        String,
        i32,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let faces_when_untyped: SimpleExpr = Expr::case(
        Expr::col((card::Entity, card::Column::TypeLine)).is_null(),
        Expr::col((card::Entity, card::Column::CardFaces)),
    )
    .finally(Expr::value(Option::<String>::None))
    .into();
    let rows: Vec<Row> = PreconDeckCard::find()
        .select_only()
        .column(precon_deck_card::Column::PreconDeckId)
        .column(precon_deck::Column::Slug)
        .column(precon_deck_card::Column::Quantity)
        .column(card::Column::OracleId)
        .column(card::Column::Name)
        .column(card::Column::TypeLine)
        .column_as(faces_when_untyped, "card_faces")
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
    let mut slugs = HashMap::new();
    let rows = rows
        .into_iter()
        .map(
            |(
                precon_id,
                slug,
                quantity,
                oracle_id,
                name,
                type_line,
                card_faces,
                price_usd,
                price_usd_foil,
            )| {
                slugs.entry(precon_id).or_insert(slug);
                CatalogRow {
                    precon_id,
                    quantity,
                    oracle_id,
                    name,
                    type_line,
                    card_faces,
                    price_usd,
                    price_usd_foil,
                }
            },
        )
        .collect();
    Ok((rows, slugs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memo(version: Option<i32>, epoch: i64, folded_at: Instant) -> Memo {
        Memo {
            version,
            epoch,
            folded_at,
            catalog: Arc::new(PreconCatalog::default()),
        }
    }

    #[test]
    fn a_memo_answers_its_own_keys_only_within_the_body_ttl() {
        let folded_at = Instant::now();
        let memo = memo(Some(7), 3, folded_at);
        assert!(memo.answers(Some(7), 3, folded_at));
        assert!(memo.answers(Some(7), 3, folded_at + BODY_TTL / 2));
        // A rebuild or a price bump keys past it.
        assert!(!memo.answers(Some(8), 3, folded_at));
        assert!(!memo.answers(None, 3, folded_at));
        assert!(!memo.answers(Some(7), 4, folded_at));
        // A bump that never landed (or a reset epoch climbing back) is bounded by the TTL.
        assert!(!memo.answers(Some(7), 3, folded_at + BODY_TTL));
        assert!(!memo.answers(Some(7), 3, folded_at + BODY_TTL * 2));
    }
}
