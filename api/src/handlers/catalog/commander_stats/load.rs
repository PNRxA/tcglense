//! The commander landscape's database reads. Each is a bounded, single-table shape read once
//! per epoch (`cache.rs`), never per request and never a per-row subplan:
//!
//! - **The commander scan** reads the listed printings (`catalog_cards`' rows, so a folded
//!   foil-★ variant is out by construction) that a **sound prefilter** lets through, keyset-paged
//!   by id ([`PAGE`] wide rows at a time) as a primary-key walk ([`listed_printings`]: on SQLite
//!   the game equality is kept off its index, else every page re-sorts the game), and cuts each to a compact [`Printing`] as it arrives
//!   — the eligibility predicate is the deck rules' own Rust function
//!   ([`can_lead_commander_deck`]), so it has to run here rather than in SQL. The prefilter
//!   only narrows what reaches Rust and must never drop a row the predicate would accept: every
//!   arm of `can_lead` for the Commander zone needs `legendary` or `background` on the front
//!   type line, or "can be your commander" in the rules text, so a row passes when its stored
//!   type line holds either word, its rules text — or, when the top level has none, its faces'
//!   — holds the phrase, or it has no top-level type line at all (a reversible printing, whose
//!   facts read the first face). The text arms render through the trigram-indexed
//!   `LOWER(COALESCE(col, ''))` spelling ([`indexed_text_expr`]), so Postgres can bitmap them;
//!   the `NULL` arms are the small multi-faced remainder. Case-folded the way the predicate
//!   folds (ASCII), so nothing it lowercases into a match is missed.
//! - **Probes** (`… IS NOT NULL LIMIT 1`) decide whether EDHREC ranks and the Game Changers
//!   flag are loaded at all, and the shared `combo_data_available` whether combos are.
//! - **The Game Changers** are the flagged listed printings (a few hundred rows).
//! - **The combo shape** is `GROUP BY`s over the Spellbook tables: per identity and per
//!   bracket tag over `combos (game)`, and per card over `combo_pieces` on
//!   `idx_combo_pieces_game_oracle_id` (`game, oracle_id, combo_id`), so the per-card group is an
//!   ordered walk of that index. Only the top cards are then resolved to a printing, through
//!   the shared `representative_printings`.

use std::collections::HashMap;

use sea_orm::sea_query::{Expr, Func};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect,
};

use crate::db::Dialect;
use crate::entities::prelude::{CardSet, Combo, ComboPiece};
use crate::entities::{card, card_set, combo, combo_piece};
use crate::error::AppError;
use crate::handlers::catalog::catalog_cards;
use crate::handlers::decks::{CardFacts, can_lead_commander_deck, identity_key, status_of};
use crate::handlers::shared::combos::{combo_data_available, representative_printings};
use crate::handlers::shared::dto::split_csv;
use crate::scryfall::search::{cust_vals, indexed_text_expr};

use super::combos::PieceGroup;
use super::fold::Printing;
use super::identity::mask;

/// Wide catalog rows per keyset page of the commander scan.
const PAGE: u64 = 2_000;

/// The Scryfall layout of a printing that puts one card on both sides.
const REVERSIBLE_LAYOUT: &str = "reversible_card";

/// Each of `game`'s sets' release date, by code — the fallback for a printing with none.
async fn set_release_dates(
    db: &DatabaseConnection,
    game: &str,
) -> Result<HashMap<String, String>, AppError> {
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
        .filter_map(|(code, released)| Some((code, released?)))
        .collect())
}

/// `LOWER(COALESCE(col, '')) LIKE '%word%'`, in the trigram-indexed spelling.
fn text_contains(dialect: Dialect, col: &str, word: &str) -> sea_orm::sea_query::SimpleExpr {
    cust_vals(
        dialect,
        format!("{} LIKE ?", indexed_text_expr(col)),
        [format!("%{word}%")],
    )
}

/// The sound prefilter (see the module docs). Every word is plain lowercase ASCII with no
/// `LIKE` metacharacter, so it needs no escaping.
fn could_lead(dialect: Dialect) -> Condition {
    const PHRASE: &str = "can be your commander";
    Condition::any()
        .add(card::Column::TypeLine.is_null())
        .add(text_contains(dialect, "type_line", "legendary"))
        .add(text_contains(dialect, "type_line", "background"))
        .add(text_contains(dialect, "oracle_text", PHRASE))
        .add(
            Condition::all()
                .add(card::Column::OracleText.is_null())
                .add(text_contains(dialect, "card_faces", PHRASE)),
        )
}

/// One wide row cut to what the fold reads, with the deck rules' verdict on it.
fn printing(model: &card::Model, set_dates: &HashMap<String, String>) -> Printing {
    let facts = CardFacts::from(model);
    Printing {
        key: identity_key(model.oracle_id.as_deref(), &model.name),
        external_id: model.external_id.clone(),
        name: model.name.clone(),
        reversible: model.layout.as_deref() == Some(REVERSIBLE_LAYOUT),
        released: model
            .released_at
            .clone()
            .or_else(|| set_dates.get(&model.set_code).cloned()),
        eligible: can_lead_commander_deck(&facts),
        legality: status_of(&facts, "commander"),
        identity: mask(
            split_csv(model.color_identity.clone())
                .iter()
                .map(String::as_str),
        ),
        edhrec_rank: model.edhrec_rank,
    }
}

/// The listed printings of `game` — exactly [`catalog_cards`]'s rows (the game, no folded
/// foil-★ variant) — spelled for a **primary-key walk**: the game equality goes through
/// [`Dialect::rowid_scan_game_eq`], so SQLite pages by `id` (`SEARCH cards USING INTEGER
/// PRIMARY KEY (rowid>?)`) instead of picking the `(game, …)` index and re-sorting the whole
/// game in a temp B-tree on every page. Pinned by `scan_plan_tests`; the row set is pinned
/// equal to `catalog_cards`' by the same tests.
fn listed_printings(dialect: Dialect, game: &str) -> sea_orm::Select<card::Entity> {
    card::Entity::find()
        .filter(cust_vals(
            dialect,
            dialect.rowid_scan_game_eq(),
            [game.to_string()],
        ))
        .filter(crate::scryfall::not_folded_foil_variant())
}

/// One keyset page of the commander scan: the prefiltered listed printings past `after`.
fn scan_page(dialect: Dialect, game: &str, after: i32) -> sea_orm::Select<card::Entity> {
    listed_printings(dialect, game)
        .filter(could_lead(dialect))
        .filter(card::Column::Id.gt(after))
        .order_by_asc(card::Column::Id)
        .limit(PAGE)
}

/// Every listed printing the prefilter lets through, judged and cut to a [`Printing`].
pub(super) async fn scan_printings(
    db: &DatabaseConnection,
    game: &str,
) -> Result<Vec<Printing>, AppError> {
    let dialect = Dialect::from_backend(db.get_database_backend());
    let set_dates = set_release_dates(db, game).await?;
    let mut printings = Vec::new();
    let mut after = i32::MIN;
    loop {
        let page: Vec<card::Model> = scan_page(dialect, game, after).all(db).await?;
        let full = page.len() as u64 == PAGE;
        if let Some(last) = page.last() {
            after = last.id;
        }
        printings.extend(page.iter().map(|model| printing(model, &set_dates)));
        if !full {
            break;
        }
    }
    Ok(printings)
}

/// Whether any listed printing of `game` carries a value in `column`.
async fn any_listed(
    db: &DatabaseConnection,
    game: &str,
    column: card::Column,
) -> Result<bool, AppError> {
    Ok(catalog_cards(game)
        .select_only()
        .column(card::Column::Id)
        .filter(column.is_not_null())
        .limit(1)
        .into_tuple::<i32>()
        .one(db)
        .await?
        .is_some())
}

/// Whether EDHREC ranks are loaded for `game`.
pub(super) async fn ranks_loaded(db: &DatabaseConnection, game: &str) -> Result<bool, AppError> {
    any_listed(db, game, card::Column::EdhrecRank).await
}

/// The Game Changers: `None` when the flag isn't loaded at all, else every flagged listed
/// printing, judged and cut like the scan's.
pub(super) async fn game_changers(
    db: &DatabaseConnection,
    game: &str,
) -> Result<Option<Vec<Printing>>, AppError> {
    if !any_listed(db, game, card::Column::GameChanger).await? {
        return Ok(None);
    }
    let set_dates = set_release_dates(db, game).await?;
    let rows = catalog_cards(game)
        .filter(card::Column::GameChanger.eq(true))
        .all(db)
        .await?;
    Ok(Some(
        rows.iter()
            .map(|model| printing(model, &set_dates))
            .collect(),
    ))
}

/// The combo tables' grouped shape.
pub(super) struct ComboGroups {
    pub total: u64,
    pub commander_legal: u64,
    pub by_identity: Vec<(String, i64)>,
    pub by_bracket: Vec<(String, i64)>,
    pub by_card: Vec<PieceGroup>,
}

/// The grouped combo shape, or `None` when no combo data is loaded.
pub(super) async fn combo_groups(
    db: &DatabaseConnection,
    game: &str,
) -> Result<Option<ComboGroups>, AppError> {
    if !combo_data_available(db, game).await? {
        return Ok(None);
    }
    let combos = || Combo::find().filter(combo::Column::Game.eq(game));
    let total = combos().count(db).await?;
    let commander_legal = combos()
        .filter(combo::Column::CommanderLegal.eq(true))
        .count(db)
        .await?;
    let by_identity: Vec<(String, i64)> = combos()
        .select_only()
        .column(combo::Column::ColorIdentity)
        .column_as(combo::Column::Id.count(), "n")
        .group_by(combo::Column::ColorIdentity)
        .into_tuple()
        .all(db)
        .await?;
    let by_bracket: Vec<(String, i64)> = combos()
        .select_only()
        .column(combo::Column::BracketTag)
        .column_as(combo::Column::Id.count(), "n")
        .group_by(combo::Column::BracketTag)
        .into_tuple()
        .all(db)
        .await?;
    let by_card: Vec<PieceGroup> = ComboPiece::find()
        .select_only()
        .column(combo_piece::Column::OracleId)
        .column_as(combo_piece::Column::Name.min(), "name")
        .expr_as(
            Func::count_distinct(Expr::col(combo_piece::Column::ComboId)),
            "n",
        )
        .filter(combo_piece::Column::Game.eq(game))
        .group_by(combo_piece::Column::OracleId)
        .into_tuple()
        .all(db)
        .await?;
    Ok(Some(ComboGroups {
        total,
        commander_legal,
        by_identity,
        by_bracket,
        by_card,
    }))
}

/// A printing to link each oracle id to (the shared combo seam's choice), by oracle id.
pub(super) async fn link_printings(
    db: &DatabaseConnection,
    game: &str,
    oracle_ids: &[String],
) -> Result<HashMap<String, String>, AppError> {
    Ok(representative_printings(db, game, oracle_ids).await?)
}

#[cfg(test)]
mod scan_plan_tests {
    use sea_orm::{ConnectionTrait, QueryTrait, Statement};

    use super::*;
    use crate::test_support::{insert_card, migrated_memory_db};

    /// SQLite's `EXPLAIN QUERY PLAN` detail lines for `select`.
    async fn plan(db: &DatabaseConnection, select: sea_orm::Select<card::Entity>) -> Vec<String> {
        let built = select.build(db.get_database_backend());
        let explain = Statement::from_sql_and_values(
            db.get_database_backend(),
            format!("EXPLAIN QUERY PLAN {}", built.sql),
            built.values.map(|v| v.0).unwrap_or_default(),
        );
        db.query_all(explain)
            .await
            .expect("explain")
            .iter()
            .map(|row| row.try_get::<String>("", "detail").expect("detail"))
            .collect()
    }

    #[tokio::test]
    async fn the_scan_walks_the_primary_key_without_a_temp_sort() {
        let db = migrated_memory_db().await;
        let lines = plan(&db, scan_page(Dialect::Sqlite, "mtg", 0)).await;
        assert!(
            lines
                .iter()
                .any(|l| l.contains("USING INTEGER PRIMARY KEY")),
            "the page must seek by id: {lines:?}"
        );
        assert!(
            !lines.iter().any(|l| l.contains("TEMP B-TREE")),
            "no per-page re-sort of the game: {lines:?}"
        );
    }

    #[tokio::test]
    async fn the_scan_reads_exactly_the_listed_printings() {
        let db = migrated_memory_db().await;
        let base = insert_card(&db, "base").await;
        let star = insert_card(&db, "star").await;
        insert_card(&db, "other").await;
        let mut folded: card::ActiveModel = card::Entity::find_by_id(star)
            .one(&db)
            .await
            .unwrap()
            .unwrap()
            .into();
        sea_orm::ActiveModelTrait::update(
            {
                folded.folded_onto_id = sea_orm::Set(Some(base));
                folded
            },
            &db,
        )
        .await
        .unwrap();
        let ids = |q: sea_orm::Select<card::Entity>| {
            let db = &db;
            async move {
                let mut ids: Vec<i32> = q.all(db).await.unwrap().iter().map(|m| m.id).collect();
                ids.sort_unstable();
                ids
            }
        };
        let game = crate::scryfall::GAME;
        let listed = ids(listed_printings(Dialect::Sqlite, game)).await;
        assert_eq!(listed, ids(catalog_cards(game)).await);
        assert_eq!(listed.len(), 2, "the folded ★ is out");
        assert!(
            ids(listed_printings(Dialect::Sqlite, "nope"))
                .await
                .is_empty()
        );
    }
}
