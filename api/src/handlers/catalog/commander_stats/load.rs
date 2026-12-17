//! The commander landscape's database reads. Each is a bounded, single-table shape read once
//! per epoch (`cache.rs`), never per request and never a per-row subplan:
//!
//! - **The commander scan** reads the listed printings (`catalog_cards`' rows, so a folded
//!   foil-★ variant is out by construction) that a **sound prefilter** lets through, keyset-paged
//!   by id ([`PAGE`] rows at a time) as a primary-key walk ([`listed_printings`]: on SQLite
//!   the game equality is kept off its index, else every page re-sorts the game), selecting
//!   only the columns [`CardFacts`] is built from ([`FACTS_COLUMNS`]) plus the few the fold
//!   reads — never the wide row — and cuts each to a compact [`Printing`] as it arrives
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
//! - **The Game Changers** are the flagged listed printings (a few hundred rows), narrowed
//!   the same way.
//! - **The combo shape** is `GROUP BY`s over the Spellbook tables: **one** grouped scan of
//!   `combos (game)` by identity × bracket tag × commander legality, folded in Rust into the
//!   total, the commander-legal count and the per-identity / per-bracket groups; and a
//!   count-only per-card group over `combo_pieces`, an index-only walk of
//!   `idx_combo_pieces_game_oracle_id` (`game, oracle_id, combo_id`). Names (`MIN(name)`, which
//!   would fetch every piece row) are read only for the cards that can still make the top
//!   list's cut — every card at or above the cut-off count, ties included — seeked on the same
//!   index. Only the top cards are then resolved to a printing, through the shared
//!   `representative_printings`.

use std::collections::HashMap;

use sea_orm::sea_query::{Expr, Func};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseConnection, EntityTrait, FromQueryResult,
    QueryFilter, QueryOrder, QuerySelect,
};

use crate::db::Dialect;
use crate::entities::prelude::{CardSet, Combo, ComboPiece};
use crate::entities::{card, card_set, combo, combo_piece};
use crate::error::AppError;
use crate::handlers::catalog::catalog_cards;
use crate::handlers::decks::{
    CardFacts, FACTS_COLUMNS, FactsColumns, can_lead_commander_deck, identity_key, status_of,
};
use crate::handlers::shared::combos::{
    COMBO_CHUNK, combo_data_available, representative_printings,
};
use crate::handlers::shared::dto::split_csv;
use crate::scryfall::search::{cust_vals, indexed_text_expr};

use super::combos::{self, PieceGroup};
use super::fold::Printing;
use super::identity::mask;

/// Catalog rows per keyset page of the commander scan.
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

/// The columns of a scanned printing: what [`CardFacts`] is built from ([`FACTS_COLUMNS`])
/// plus what the fold reads, never the wide row.
#[derive(Debug, FromQueryResult)]
struct ScanRow {
    id: i32,
    external_id: String,
    oracle_id: Option<String>,
    name: String,
    type_line: Option<String>,
    oracle_text: Option<String>,
    power: Option<String>,
    toughness: Option<String>,
    card_faces: Option<String>,
    color_identity: Option<String>,
    cmc: Option<f64>,
    legalities: Option<String>,
    game_changer: Option<bool>,
    token_parts: Option<String>,
    mana_cost: Option<String>,
    produced_mana: Option<String>,
    layout: Option<String>,
    released_at: Option<String>,
    set_code: String,
    edhrec_rank: Option<i32>,
}

impl ScanRow {
    /// The columns the deck rules' facts are built from — the same [`CardFacts::from_columns`]
    /// a full row goes through.
    fn facts(&self) -> FactsColumns<'_> {
        FactsColumns {
            external_id: &self.external_id,
            oracle_id: self.oracle_id.as_deref(),
            name: &self.name,
            type_line: self.type_line.as_deref(),
            oracle_text: self.oracle_text.as_deref(),
            power: self.power.as_deref(),
            toughness: self.toughness.as_deref(),
            card_faces: self.card_faces.as_deref(),
            color_identity: self.color_identity.as_deref(),
            cmc: self.cmc,
            legalities: self.legalities.as_deref(),
            game_changer: self.game_changer,
            token_parts: self.token_parts.as_deref(),
            mana_cost: self.mana_cost.as_deref(),
            produced_mana: self.produced_mana.as_deref(),
        }
    }
}

/// `select` narrowed to a [`ScanRow`]'s columns.
fn narrow(select: sea_orm::Select<card::Entity>) -> sea_orm::Select<card::Entity> {
    select.select_only().columns(FACTS_COLUMNS).columns([
        card::Column::Id,
        card::Column::Layout,
        card::Column::ReleasedAt,
        card::Column::SetCode,
        card::Column::EdhrecRank,
    ])
}

/// One scanned row cut to what the fold reads, with the deck rules' verdict on it.
fn printing(row: &ScanRow, set_dates: &HashMap<String, String>) -> Printing {
    let facts = CardFacts::from_columns(row.facts());
    Printing {
        key: identity_key(row.oracle_id.as_deref(), &row.name),
        external_id: row.external_id.clone(),
        name: row.name.clone(),
        reversible: row.layout.as_deref() == Some(REVERSIBLE_LAYOUT),
        released: row
            .released_at
            .clone()
            .or_else(|| set_dates.get(&row.set_code).cloned()),
        eligible: can_lead_commander_deck(&facts),
        legality: status_of(&facts, "commander"),
        identity: mask(
            split_csv(row.color_identity.clone())
                .iter()
                .map(String::as_str),
        ),
        edhrec_rank: row.edhrec_rank,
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

/// One keyset page of the commander scan: the prefiltered listed printings past `after`,
/// narrowed to a [`ScanRow`].
fn scan_page(dialect: Dialect, game: &str, after: i32) -> sea_orm::Select<card::Entity> {
    narrow(listed_printings(dialect, game))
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
        let page: Vec<ScanRow> = scan_page(dialect, game, after).into_model().all(db).await?;
        let full = page.len() as u64 == PAGE;
        if let Some(last) = page.last() {
            after = last.id;
        }
        printings.extend(page.iter().map(|row| printing(row, &set_dates)));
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
    let rows: Vec<ScanRow> = narrow(catalog_cards(game))
        .filter(card::Column::GameChanger.eq(true))
        .into_model()
        .all(db)
        .await?;
    Ok(Some(
        rows.iter().map(|row| printing(row, &set_dates)).collect(),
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

/// One `combos` group: `(color_identity, bracket_tag, commander_legal, combos)`.
type ComboGroup = (String, String, bool, i64);

/// The `combos` side of the shape from **one** grouped scan (by identity × bracket tag ×
/// commander legality — a few hundred groups), folded into the totals, the commander-legal
/// count and the per-identity / per-bracket groups (`by_card` left empty — it is the pieces'
/// read). Both columns are `NOT NULL`, so each stored spelling (`""` included) stays its own
/// group, exactly as grouping by it alone.
fn fold_combo_groups(groups: &[ComboGroup]) -> ComboGroups {
    let mut total = 0u64;
    let mut commander_legal = 0u64;
    let mut by_identity: HashMap<&str, i64> = HashMap::new();
    let mut by_bracket: HashMap<&str, i64> = HashMap::new();
    for (identity, bracket, legal, count) in groups {
        let n = u64::try_from(*count).unwrap_or(0);
        total = total.saturating_add(n);
        if *legal {
            commander_legal = commander_legal.saturating_add(n);
        }
        let identity = by_identity.entry(identity).or_default();
        *identity = identity.saturating_add(*count);
        let bracket = by_bracket.entry(bracket).or_default();
        *bracket = bracket.saturating_add(*count);
    }
    let owned = |map: HashMap<&str, i64>| {
        let mut rows: Vec<(String, i64)> = map
            .into_iter()
            .map(|(key, n)| (key.to_string(), n))
            .collect();
        rows.sort();
        rows
    };
    ComboGroups {
        total,
        commander_legal,
        by_identity: owned(by_identity),
        by_bracket: owned(by_bracket),
        by_card: Vec::new(),
    }
}

/// Combos per card (`oracle_id`) as `(oracle_id, combos)`: a count-only group, so it is an
/// index-only walk of `idx_combo_pieces_game_oracle_id` (`game, oracle_id, combo_id`) on
/// both backends — no name here (a `MIN(name)` would fetch every piece row).
async fn piece_counts(db: &DatabaseConnection, game: &str) -> Result<Vec<(String, i64)>, AppError> {
    Ok(piece_counts_query(game).into_tuple().all(db).await?)
}

fn piece_counts_query(game: &str) -> sea_orm::Select<combo_piece::Entity> {
    ComboPiece::find()
        .select_only()
        .column(combo_piece::Column::OracleId)
        .expr_as(
            Func::count_distinct(Expr::col(combo_piece::Column::ComboId)),
            "n",
        )
        .filter(combo_piece::Column::Game.eq(game))
        .group_by(combo_piece::Column::OracleId)
}

/// The cards that can still make [`combos::top_cards`]' cut, named. A card whose count is
/// below the [`TOP_CARDS`](combos::TOP_CARDS)-th highest count can never rank — at least that
/// many cards outrank it on the count alone, whatever the names — so only the cards at or
/// above that count need a name; every tie at the cut-off is kept, so the unchanged
/// `top_cards` ordering (count, then name, then oracle id) resolves it exactly as over every
/// group. Names are `MIN(name)` over each card's pieces, seeked on the same index in
/// [`COMBO_CHUNK`]-sized `oracle_id IN` batches.
async fn piece_groups(
    db: &DatabaseConnection,
    game: &str,
    counts: Vec<(String, i64)>,
) -> Result<Vec<PieceGroup>, AppError> {
    let candidates = top_card_candidates(counts);
    let mut names: HashMap<String, String> = HashMap::with_capacity(candidates.len());
    let ids: Vec<&String> = candidates.iter().map(|(oracle, _)| oracle).collect();
    for chunk in ids.chunks(COMBO_CHUNK) {
        let rows: Vec<(String, String)> = ComboPiece::find()
            .select_only()
            .column(combo_piece::Column::OracleId)
            .column_as(combo_piece::Column::Name.min(), "name")
            .filter(combo_piece::Column::Game.eq(game))
            .filter(combo_piece::Column::OracleId.is_in(chunk.iter().map(|id| id.as_str())))
            .group_by(combo_piece::Column::OracleId)
            .into_tuple()
            .all(db)
            .await?;
        names.extend(rows);
    }
    // The counts and the names are two statements. A combo swap committing between them
    // (the ingest replaces the whole table in one transaction) can leave a candidate with no
    // piece row to name; the list would then come out short for the whole epoch. Answer from
    // one statement instead — the original, consistent shape — on that rare tick.
    if candidates
        .iter()
        .any(|(oracle, _)| !names.contains_key(oracle))
    {
        return piece_groups_in_one_statement(db, game).await;
    }
    Ok(candidates
        .into_iter()
        .filter_map(|(oracle, n)| {
            let name = names.remove(&oracle)?;
            Some((oracle, name, n))
        })
        .collect())
}

/// Every card's `(oracle_id, MIN(name), combos)` in a single statement: one snapshot, at the
/// price of a heap fetch per piece. Only [`piece_groups`]' fallback when a swap raced it.
async fn piece_groups_in_one_statement(
    db: &DatabaseConnection,
    game: &str,
) -> Result<Vec<PieceGroup>, AppError> {
    Ok(ComboPiece::find()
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
        .await?)
}

/// The `(oracle_id, combos)` groups whose count reaches the [`combos::TOP_CARDS`]-th highest
/// positive count (every group when fewer are positive); a non-positive count never lists.
fn top_card_candidates(mut counts: Vec<(String, i64)>) -> Vec<(String, i64)> {
    counts.retain(|(_, n)| *n > 0);
    if counts.len() > combos::TOP_CARDS {
        let mut sorted: Vec<i64> = counts.iter().map(|(_, n)| *n).collect();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        let cut = sorted[combos::TOP_CARDS - 1];
        counts.retain(|(_, n)| *n >= cut);
    }
    counts
}

/// The grouped combo shape, or `None` when no combo data is loaded.
pub(super) async fn combo_groups(
    db: &DatabaseConnection,
    game: &str,
) -> Result<Option<ComboGroups>, AppError> {
    if !combo_data_available(db, game).await? {
        return Ok(None);
    }
    let groups: Vec<ComboGroup> = combo_groups_query(game).into_tuple().all(db).await?;
    let counts = piece_counts(db, game).await?;
    Ok(Some(ComboGroups {
        by_card: piece_groups(db, game, counts).await?,
        ..fold_combo_groups(&groups)
    }))
}

fn combo_groups_query(game: &str) -> sea_orm::Select<combo::Entity> {
    Combo::find()
        .select_only()
        .column(combo::Column::ColorIdentity)
        .column(combo::Column::BracketTag)
        .column(combo::Column::CommanderLegal)
        .column_as(combo::Column::Id.count(), "n")
        .filter(combo::Column::Game.eq(game))
        .group_by(combo::Column::ColorIdentity)
        .group_by(combo::Column::BracketTag)
        .group_by(combo::Column::CommanderLegal)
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

#[cfg(test)]
#[path = "load_equivalence_tests.rs"]
mod equivalence_tests;
