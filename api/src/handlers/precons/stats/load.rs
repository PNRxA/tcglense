//! The precon catalog stats' database reads — each bounded and indexed, none per row:
//!
//! * the deck population is the browse's own `filtered_query`, unfiltered
//!   (`precons::filtered_precons`) — header rows only, ~3 000 for MTG;
//! * the linked products are one `id IN (…)` page per [`IN_CHUNK`] ids (primary key);
//! * the deck-proper rows are read **a chunk of decks at a time** ([`DECKS_PER_CHUNK`], on
//!   `idx_precon_deck_cards_deck_id`, the mapping columns alone) and folded straight into a
//!   [`CardFold`], so memory holds one chunk's rows plus the fold's per-card tallies — never the
//!   whole ~110k-row catalog at once; the cards those rows name are read **once per distinct
//!   card**, narrow, in one semi-join statement up front (no per-row join, no bind list);
//! * the listed cards are hydrated by id at the end, at most a few dozen.

use std::collections::{BTreeMap, HashMap, HashSet};

use sea_orm::sea_query::{Expr, SimpleExpr};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, QueryTrait,
    Select,
};

use crate::entities::prelude::{Card, PreconDeck, PreconDeckCard, Product};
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
/// skipped, as every precon read skips it), a chunk of decks at a time.
pub(super) async fn fold_cards(
    state: &AppState,
    game: &str,
    decks: &[precon_deck::Model],
) -> Result<CardFold, AppError> {
    let ids: Vec<i32> = decks.iter().map(|deck| deck.id).collect();
    let mut fold = CardFold::default();
    for_each_deck(&state.db, game, &ids, DECKS_PER_CHUNK, |deck_id, rows| {
        fold.add_deck(deck_id, rows)
    })
    .await?;
    Ok(fold)
}

/// The narrow card columns the fold reads, once per distinct card.
struct CardFields {
    oracle_id: Option<String>,
    name: String,
    type_line: Option<String>,
    card_faces: Option<String>,
    price_usd: Option<String>,
    price_usd_foil: Option<String>,
}

/// Hand each deck's deck-proper [`CardRow`]s to `visit`, once per deck: chunks of
/// `decks_per_chunk` decks in `deck_ids` order, a chunk's decks in id order, a deck's rows by
/// `(board, card_id, foil)` — `idx_precon_deck_cards_unique`'s order, a total one, and the order
/// the old per-chunk join read them in on SQLite (it had no `ORDER BY`; on Postgres its order was
/// the hash join's). Row order within a deck matters to exactly one output: an identity's display
/// name is the first one the fold meets (`CardFold::add_deck`), which can differ between
/// printings of one card (`X` / a reversible `X // X`) and breaks ties between staples.
///
/// `cards` is read **once per distinct card**, never once per deck row: one statement up front
/// reads the narrow columns of every card a deck-proper row of the game's precons names (a
/// semi-join, `cards.id IN (SELECT card_id …)` — no bind list), then each chunk reads the mapping
/// rows alone (on `idx_precon_deck_cards_deck_id`) and looks its cards up in memory. The old
/// shape joined `cards` into every chunk's statement, which Postgres planned as a hash join over
/// a seq scan of the whole `cards` table per chunk (12 of them for MTG), and which shipped each
/// card's name, type line and prices once per deck row. A row whose card the up-front read
/// lacked (a card written since, or one that is gone) is read by primary key ([`read_cards`]);
/// a gone card is remembered as gone and its rows skipped, as the inner join skipped them.
/// `card_faces` is selected only where `type_line` is NULL (a `CASE`), so the basic-land test
/// can read a reversible printing's first face without pulling every card's faces JSON.
async fn for_each_deck<C: ConnectionTrait>(
    db: &C,
    game: &str,
    deck_ids: &[i32],
    decks_per_chunk: usize,
    mut visit: impl FnMut(i32, &[CardRow]),
) -> Result<(), AppError> {
    let mut cards = referenced_cards(db, game).await?;
    for chunk in deck_ids.chunks(decks_per_chunk.max(1)) {
        let rows: Vec<(i32, i32, i32, bool)> = PreconDeckCard::find()
            .select_only()
            .column(precon_deck_card::Column::PreconDeckId)
            .column(precon_deck_card::Column::CardId)
            .column(precon_deck_card::Column::Quantity)
            .column(precon_deck_card::Column::Foil)
            .filter(precon_deck_card::Column::PreconDeckId.is_in(chunk.iter().copied()))
            .filter(
                precon_deck_card::Column::Board
                    .is_in(DECK_PROPER_BOARDS.iter().map(|board| board.as_str())),
            )
            .order_by_asc(precon_deck_card::Column::PreconDeckId)
            .order_by_asc(precon_deck_card::Column::Board)
            .order_by_asc(precon_deck_card::Column::CardId)
            .order_by_asc(precon_deck_card::Column::Foil)
            .into_tuple()
            .all(db)
            .await?;

        let unread: Vec<i32> = rows
            .iter()
            .map(|&(_, card_id, _, _)| card_id)
            .filter(|card_id| !cards.contains_key(card_id))
            .collect::<HashSet<i32>>()
            .into_iter()
            .collect();
        read_cards(db, &unread, &mut cards).await?;

        // One deck's rows together (a deck must reach the fold in one call), in id order.
        let mut by_deck: BTreeMap<i32, Vec<CardRow>> = BTreeMap::new();
        for (deck_id, card_id, quantity, foil) in rows {
            let Some(Some(card)) = cards.get(&card_id) else {
                continue;
            };
            by_deck.entry(deck_id).or_default().push(CardRow {
                card_id,
                quantity,
                foil,
                oracle_id: card.oracle_id.clone(),
                name: card.name.clone(),
                type_line: card.type_line.clone(),
                card_faces: card.card_faces.clone(),
                price_usd: card.price_usd.clone(),
                price_usd_foil: card.price_usd_foil.clone(),
            });
        }
        for (deck_id, rows) in by_deck {
            visit(deck_id, &rows);
        }
    }
    Ok(())
}

/// The narrow card read both card lookups share.
fn narrow_cards() -> Select<card::Entity> {
    let faces_when_untyped: SimpleExpr = Expr::case(
        Expr::col((card::Entity, card::Column::TypeLine)).is_null(),
        Expr::col((card::Entity, card::Column::CardFaces)),
    )
    .finally(Expr::value(Option::<String>::None))
    .into();
    Card::find()
        .select_only()
        .column(card::Column::Id)
        .column(card::Column::OracleId)
        .column(card::Column::Name)
        .column(card::Column::TypeLine)
        .column_as(faces_when_untyped, "card_faces")
        .column(card::Column::PriceUsd)
        .column(card::Column::PriceUsdFoil)
}

type NarrowRow = (
    i32,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn remember(cards: &mut HashMap<i32, Option<CardFields>>, rows: Vec<NarrowRow>) {
    for (id, oracle_id, name, type_line, card_faces, price_usd, price_usd_foil) in rows {
        cards.insert(
            id,
            Some(CardFields {
                oracle_id,
                name,
                type_line,
                card_faces,
                price_usd,
                price_usd_foil,
            }),
        );
    }
}

/// Every card a deck-proper row of `game`'s precons names, in one statement: a semi-join on the
/// mapping table (by `precon_decks.game`), so a card many decks run is read once. A superset of
/// what the population's decks need is harmless — the fold only looks up its own rows' cards.
/// No game filter on `cards` itself, like the join it replaces.
async fn referenced_cards<C: ConnectionTrait>(
    db: &C,
    game: &str,
) -> Result<HashMap<i32, Option<CardFields>>, AppError> {
    let referenced = PreconDeckCard::find()
        .select_only()
        .column(precon_deck_card::Column::CardId)
        .inner_join(PreconDeck)
        .filter(precon_deck::Column::Game.eq(game))
        .filter(
            precon_deck_card::Column::Board
                .is_in(DECK_PROPER_BOARDS.iter().map(|board| board.as_str())),
        )
        .into_query();
    let rows: Vec<NarrowRow> = narrow_cards()
        .filter(card::Column::Id.in_subquery(referenced))
        .into_tuple()
        .all(db)
        .await?;
    let mut cards = HashMap::with_capacity(rows.len());
    remember(&mut cards, rows);
    Ok(cards)
}

/// Read `ids`' narrow columns by primary key into `cards`, one `IN` page per [`IN_CHUNK`] — the
/// fallback for a row [`referenced_cards`] didn't cover; an id with no row is stored as `None`
/// (gone), so it is never asked for again.
async fn read_cards<C: ConnectionTrait>(
    db: &C,
    ids: &[i32],
    cards: &mut HashMap<i32, Option<CardFields>>,
) -> Result<(), AppError> {
    for page in ids.chunks(IN_CHUNK) {
        let rows: Vec<NarrowRow> = narrow_cards()
            .filter(card::Column::Id.is_in(page.iter().copied()))
            .into_tuple()
            .all(db)
            .await?;
        for &id in page {
            cards.insert(id, None);
        }
        remember(cards, rows);
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use sea_orm::{ActiveModelTrait, ActiveValue::Set, DatabaseConnection, IntoActiveModel};

    use super::*;
    use crate::entities::precon_deck_card::PreconBoard;
    use crate::handlers::precons::stats::fold::{Staple, Valuable};

    /// The loader as it was — one `precon_deck_cards ⋈ cards` statement per chunk of decks —
    /// kept as the reference the new two-read shape must reproduce row for row. `ordered: false`
    /// is the old statement verbatim (no `ORDER BY`: its row order was the plan's — on SQLite
    /// `idx_precon_deck_cards_unique`'s); `ordered: true` pins that order explicitly without
    /// relying on the planner.
    async fn reference(
        db: &DatabaseConnection,
        deck_ids: &[i32],
        decks_per_chunk: usize,
        ordered: bool,
    ) -> Vec<(i32, Vec<CardRow>)> {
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
        let mut out = Vec::new();
        for chunk in deck_ids.chunks(decks_per_chunk) {
            let mut query = PreconDeckCard::find()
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
                );
            if ordered {
                query = query
                    .order_by_asc(precon_deck_card::Column::PreconDeckId)
                    .order_by_asc(precon_deck_card::Column::Board)
                    .order_by_asc(precon_deck_card::Column::CardId)
                    .order_by_asc(precon_deck_card::Column::Foil);
            }
            let rows: Vec<Row> = query.into_tuple().all(db).await.expect("reference read");
            let mut by_deck: BTreeMap<i32, Vec<CardRow>> = BTreeMap::new();
            for (deck, card_id, quantity, foil, oracle_id, name, type_line, faces, usd, foil_usd) in
                rows
            {
                by_deck.entry(deck).or_default().push(CardRow {
                    card_id,
                    quantity,
                    foil,
                    oracle_id,
                    name,
                    type_line,
                    card_faces: faces,
                    price_usd: usd,
                    price_usd_foil: foil_usd,
                });
            }
            out.extend(by_deck);
        }
        out
    }

    async fn collect(
        db: &DatabaseConnection,
        deck_ids: &[i32],
        decks_per_chunk: usize,
    ) -> Vec<(i32, Vec<CardRow>)> {
        collect_as(db, "mtg", deck_ids, decks_per_chunk).await
    }

    /// `game` only steers the up-front card read: another game's prefetches nothing, so every
    /// card goes through the by-id fallback.
    async fn collect_as(
        db: &DatabaseConnection,
        game: &str,
        deck_ids: &[i32],
        decks_per_chunk: usize,
    ) -> Vec<(i32, Vec<CardRow>)> {
        let mut out = Vec::new();
        for_each_deck(db, game, deck_ids, decks_per_chunk, |deck, rows| {
            out.push((deck, rows.to_vec()))
        })
        .await
        .expect("new read");
        out
    }

    fn folded(feed: &[(i32, Vec<CardRow>)]) -> (u32, Vec<Staple>, Vec<Valuable>) {
        let mut fold = CardFold::default();
        for (deck, rows) in feed {
            fold.add_deck(*deck, rows);
        }
        (
            fold.decks_with_cards(),
            fold.top_staples(usize::MAX),
            fold.top_valuable(usize::MAX),
        )
    }

    async fn seed(db: &DatabaseConnection) -> Vec<i32> {
        // 1..=12: plain priced artifacts, shared across decks; 13: a reversible basic (NULL
        // type line, faces JSON); 14: a forest; 15: a foil-priced mythic; 16: an unpriced
        // name-keyed card; 17/18: two printings of one oracle id under different names (the
        // fold keeps the first name it sees, so order matters).
        for id in 1..=18 {
            let n = id as usize;
            let model = card::Model {
                oracle_id: match id {
                    16 => None,
                    17 | 18 => Some("shared-oracle".into()),
                    _ => Some(format!("oracle-{id}")),
                },
                name: match id {
                    13 => "Plains // Plains".into(),
                    14 => "Forest".into(),
                    17 => "Twin".into(),
                    18 => "Twin // Twin".into(),
                    _ => format!("Card {id}"),
                },
                type_line: match id {
                    13 => None,
                    14 => Some("Basic Land — Forest".into()),
                    _ => Some("Artifact".into()),
                },
                card_faces: Some(if id == 13 {
                    r#"[{"name":"Plains","type_line":"Basic Land — Plains"}]"#.into()
                } else {
                    r#"[{"name":"unused"}]"#.into()
                }),
                price_usd: (id != 16).then(|| format!("{}.{:02}", n % 7, n)),
                price_usd_foil: (n.is_multiple_of(3) || id == 15).then(|| format!("{}.00", n * 4)),
                ..crate::test_support::card_model(id)
            };
            model
                .into_active_model()
                .reset_all()
                .insert(db)
                .await
                .expect("insert card");
        }

        let now = Utc::now();
        let mut decks = Vec::new();
        for d in 0..7 {
            let deck = precon_deck::ActiveModel {
                game: Set("mtg".into()),
                slug: Set(format!("deck-{d}")),
                name: Set(format!("Deck {d}")),
                set_code: Set("tst".into()),
                deck_type: Set("Commander Deck".into()),
                released_at: Set(None),
                color_identity: Set(None),
                card_count: Set(0),
                sideboard_count: Set(0),
                face_card_id: Set(None),
                product_id: Set(None),
                price_cents: Set(None),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(db)
            .await
            .expect("insert deck")
            .id;
            decks.push(deck);
        }
        // Rows are inserted out of card order, deck by deck interleaved, so the row-id order
        // is neither card order nor insertion-by-deck order.
        let mut rows: Vec<(i32, i32, PreconBoard, i32, bool)> = Vec::new();
        for (index, &deck) in decks.iter().enumerate() {
            let i = index as i32;
            if index == 6 {
                // Only a sideboard (and a gone card): no deck proper at all.
                rows.push((deck, 3, PreconBoard::Side, 1, false));
                rows.push((deck, 999, PreconBoard::Main, 1, false));
                continue;
            }
            rows.push((
                deck,
                1 + (i * 5) % 12,
                PreconBoard::Commander,
                1,
                i % 2 == 0,
            ));
            rows.push((deck, 13, PreconBoard::Main, 10, false));
            rows.push((deck, 14, PreconBoard::Main, 20, false));
            rows.push((deck, 1 + (i * 7 + 3) % 12, PreconBoard::Main, 2, false));
            rows.push((deck, 1 + (i * 7 + 3) % 12, PreconBoard::Main, 1, true));
            rows.push((deck, 15, PreconBoard::Main, 1, i < 3));
            rows.push((deck, 16, PreconBoard::Main, 1, false));
            rows.push((
                deck,
                if i % 2 == 0 { 18 } else { 17 },
                PreconBoard::Main,
                1,
                false,
            ));
            rows.push((
                deck,
                if i % 2 == 0 { 17 } else { 18 },
                PreconBoard::Main,
                1,
                false,
            ));
            rows.push((deck, 1 + (i * 3) % 12, PreconBoard::Side, 4, false));
            // A card whose row is gone: skipped, as the join skipped it.
            rows.push((deck, 900 + i, PreconBoard::Main, 1, false));
        }
        rows.sort_by_key(|&(deck, card, board, _, foil)| {
            (card * 7 + deck) % 11 + i32::from(foil) + board.as_str().len() as i32
        });
        for (deck, card_id, board, quantity, foil) in rows {
            precon_deck_card::ActiveModel {
                precon_deck_id: Set(deck),
                card_id: Set(card_id),
                board: Set(board.as_str().to_string()),
                quantity: Set(quantity),
                foil: Set(foil),
                position: Set(0),
                ..Default::default()
            }
            .insert(db)
            .await
            .expect("insert precon row");
        }
        // The population's order is not id order: reverse it, then swap a pair.
        decks.reverse();
        decks.swap(1, 4);
        decks
    }

    /// The two-read loader hands the fold exactly what the per-chunk join did — the same decks
    /// in the same order, each with the same rows in the same order — at every chunk size
    /// (several chunks, one deck per chunk, everything in one chunk), whether its cards came from
    /// the up-front read or the by-id fallback, and so folds to the same staples, valuable
    /// printings and share basis.
    #[tokio::test]
    async fn the_two_read_loader_feeds_the_fold_what_the_join_did() {
        let db = crate::test_support::migrated_memory_db().await;
        let decks = seed(&db).await;
        for per_chunk in [1, 2, 3, DECKS_PER_CHUNK] {
            let old = reference(&db, &decks, per_chunk, true).await;
            let new = collect(&db, &decks, per_chunk).await;
            assert_eq!(new, old, "chunk size {per_chunk}");
            assert_eq!(
                reference(&db, &decks, per_chunk, false).await,
                new,
                "chunk size {per_chunk}: the old statement verbatim read in the same order"
            );
            assert_eq!(folded(&new), folded(&old), "chunk size {per_chunk}");
            assert_eq!(
                collect_as(&db, "other", &decks, per_chunk).await,
                new,
                "chunk size {per_chunk}: the by-id fallback reads the same cards"
            );
        }
        let full = collect(&db, &decks, 3).await;
        assert_eq!(
            full.len(),
            6,
            "the sideboard-only deck never reaches the fold"
        );
        assert!(
            full.iter()
                .flat_map(|(_, rows)| rows)
                .all(|row| row.card_id < 900),
            "a gone card's rows are skipped"
        );
        let (basis, staples, valuable) = folded(&full);
        assert_eq!(basis, 6);
        assert!(!staples.is_empty() && !valuable.is_empty());
    }
}
