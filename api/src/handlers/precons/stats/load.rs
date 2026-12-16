//! The precon catalog stats' database reads — each bounded and indexed, none per row:
//!
//! * the deck population is the browse's own `filtered_query`, unfiltered
//!   (`precons::filtered_precons`) — header rows only, ~3 000 for MTG;
//! * the linked products are one `id IN (…)` page per [`IN_CHUNK`] ids (primary key);
//! * the deck-proper rows are read **a chunk of decks at a time** ([`DECKS_PER_CHUNK`], on
//!   `idx_precon_deck_cards_deck_id`, cards joined by primary key) and folded straight into a
//!   [`CardFold`], so memory holds one chunk's rows plus the fold's per-card tallies — never the
//!   whole ~200k-row catalog at once;
//! * the listed cards are hydrated by id at the end, at most a few dozen.

use std::collections::{BTreeMap, HashMap, HashSet};

use sea_orm::sea_query::{Expr, SimpleExpr};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::entities::prelude::{Card, PreconDeckCard, Product};
use crate::entities::{card, precon_deck, precon_deck_card, product};
use crate::error::AppError;
use crate::handlers::precons::{DECK_PROPER_BOARDS, PreconListParams, filtered_precons};
use crate::handlers::shared::CardResponse;
use crate::state::AppState;

use super::fold::{CardFold, CardRow};

/// Ids per `IN (…)` list — well under SQLite's oldest bind limit (999).
const IN_CHUNK: usize = 900;

/// Decks whose rows one statement reads: ~100 rows a deck, so a chunk is ~20k narrow rows.
const DECKS_PER_CHUNK: usize = 200;

/// Every precon of `game` — the browse's population, through the one `filtered_query` every
/// precon listing reads, with no filter set.
pub(super) async fn population(
    state: &AppState,
    game: &str,
) -> Result<Vec<precon_deck::Model>, AppError> {
    filtered_precons(state, game, &PreconListParams::default()).await
}

/// What the stats read of a linked product.
pub(super) struct LinkedProduct {
    pub external_id: String,
    pub name: String,
    pub msrp: Option<String>,
}

/// The products the decks link (`precon_decks.product_id`), keyed by internal id. A link whose
/// product row is gone is simply absent.
pub(super) async fn linked_products(
    state: &AppState,
    game: &str,
    decks: &[precon_deck::Model],
) -> Result<HashMap<i32, LinkedProduct>, AppError> {
    let ids: Vec<i32> = decks
        .iter()
        .filter_map(|deck| deck.product_id)
        .collect::<HashSet<i32>>()
        .into_iter()
        .collect();
    let mut out = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(IN_CHUNK) {
        let rows: Vec<(i32, String, String, Option<String>)> = Product::find()
            .select_only()
            .column(product::Column::Id)
            .column(product::Column::ExternalId)
            .column(product::Column::Name)
            .column(product::Column::Msrp)
            .filter(product::Column::Game.eq(game))
            .filter(product::Column::Id.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(&state.db)
            .await?;
        for (id, external_id, name, msrp) in rows {
            out.insert(
                id,
                LinkedProduct {
                    external_id,
                    name,
                    msrp,
                },
            );
        }
    }
    Ok(out)
}

/// Fold every deck's deck-proper rows (command zone + mainboard; a row whose card is gone is
/// skipped by the inner join, as every precon read skips it), a chunk of decks at a time.
/// `card_faces` is selected only where `type_line` is NULL (a `CASE`), so the basic-land test
/// can read a reversible printing's first face without pulling every row's faces JSON.
pub(super) async fn fold_cards(
    state: &AppState,
    decks: &[precon_deck::Model],
) -> Result<CardFold, AppError> {
    type Row = (
        i32,
        i32,
        i32,
        bool,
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

    let mut fold = CardFold::default();
    let ids: Vec<i32> = decks.iter().map(|deck| deck.id).collect();
    for chunk in ids.chunks(DECKS_PER_CHUNK) {
        let rows: Vec<Row> = PreconDeckCard::find()
            .select_only()
            .column(precon_deck_card::Column::PreconDeckId)
            .column(precon_deck_card::Column::CardId)
            .column(precon_deck_card::Column::Quantity)
            .column(precon_deck_card::Column::Foil)
            .column(card::Column::OracleId)
            .column(card::Column::Name)
            .column(card::Column::TypeLine)
            .column_as(faces_when_untyped.clone(), "card_faces")
            .column(card::Column::PriceUsd)
            .column(card::Column::PriceUsdFoil)
            .inner_join(Card)
            .filter(precon_deck_card::Column::PreconDeckId.is_in(chunk.iter().copied()))
            .filter(
                precon_deck_card::Column::Board
                    .is_in(DECK_PROPER_BOARDS.iter().map(|board| board.as_str())),
            )
            .into_tuple()
            .all(&state.db)
            .await?;
        // One deck's rows together (a deck must reach the fold in one call), in id order.
        let mut by_deck: BTreeMap<i32, Vec<CardRow>> = BTreeMap::new();
        for (
            deck_id,
            card_id,
            quantity,
            foil,
            oracle_id,
            name,
            type_line,
            card_faces,
            price_usd,
            price_usd_foil,
        ) in rows
        {
            by_deck.entry(deck_id).or_default().push(CardRow {
                card_id,
                quantity,
                foil,
                oracle_id,
                name,
                type_line,
                card_faces,
                price_usd,
                price_usd_foil,
            });
        }
        for (deck_id, rows) in by_deck {
            fold.add_deck(deck_id, &rows);
        }
    }
    Ok(fold)
}

/// The listed cards' public payloads, keyed by internal id. A card gone since the fold is
/// absent (its row is skipped when shaped — a slightly short list, never an error).
pub(super) async fn hydrate_cards(
    state: &AppState,
    game: &str,
    ids: HashSet<i32>,
) -> Result<HashMap<i32, CardResponse>, AppError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(Card::find()
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::Id.is_in(ids))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|model| (model.id, CardResponse::from(model)))
        .collect())
}
