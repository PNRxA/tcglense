//! The reprint watch's database reads: the game's sets (one small read) and one keyset-paged
//! pass over the listed printings — `catalog_cards`, so a folded foil-★ variant never arrives —
//! fed row by row into the pure [`Folder`]. Each page is `game = ? AND folded_onto_id IS NULL
//! AND id > last ORDER BY id LIMIT n`: a primary-key walk, the same shape the market trends'
//! card metadata read rides (`trends/load.rs`). No `GROUP BY`, no correlated subquery: the
//! grouping by `oracle_id` happens in Rust, once per price epoch, and only the compact
//! per-card groups are held while the pass runs (each page's strings are dropped as it is
//! folded).

use std::collections::HashMap;

use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

use crate::entities::prelude::CardSet;
use crate::entities::{card, card_set};
use crate::error::AppError;
use crate::handlers::catalog::catalog_cards;

use super::fold::{Folded, Folder, Row, SetInfo, parse_day};

/// Rows per keyset page.
const PAGE: u64 = 10_000;

/// `game`'s sets by code: their type and release day.
async fn load_sets(
    db: &DatabaseConnection,
    game: &str,
) -> Result<HashMap<String, SetInfo>, AppError> {
    let rows: Vec<(String, Option<String>, Option<String>)> = CardSet::find()
        .select_only()
        .column(card_set::Column::Code)
        .column(card_set::Column::SetType)
        .column(card_set::Column::ReleasedAt)
        .filter(card_set::Column::Game.eq(game))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(code, set_type, released)| {
            let info = SetInfo {
                set_type: set_type.map(|t| t.to_lowercase()),
                released: parse_day(released.as_deref()),
            };
            (code, info)
        })
        .collect())
}

/// Fold every listed printing of `game` into the ranking.
pub(super) async fn fold_catalog(db: &DatabaseConnection, game: &str) -> Result<Folded, AppError> {
    type Raw = (
        i32,
        Option<String>,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<bool>,
        bool,
        Option<bool>,
        Option<String>,
        Option<String>,
    );
    let sets = load_sets(db, game).await?;
    let mut folder = Folder::default();
    let mut after = i32::MIN;
    loop {
        let page: Vec<Raw> = catalog_cards(game)
            .select_only()
            .column(card::Column::Id)
            .column(card::Column::OracleId)
            .column(card::Column::Name)
            .column(card::Column::SetCode)
            .column(card::Column::ReleasedAt)
            .column(card::Column::TypeLine)
            .column(card::Column::Layout)
            .column(card::Column::Oversized)
            .column(card::Column::Digital)
            .column(card::Column::Reserved)
            .column(card::Column::PriceUsd)
            .column(card::Column::PriceUsdFoil)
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
        for raw in page {
            let row = Row {
                id: raw.0,
                oracle_id: raw.1,
                name: raw.2,
                set_code: raw.3,
                released_at: raw.4,
                type_line: raw.5,
                layout: raw.6,
                oversized: raw.7,
                digital: raw.8,
                reserved: raw.9,
                price_usd: raw.10,
                price_usd_foil: raw.11,
            };
            let set = sets.get(&row.set_code);
            folder.push(row, set);
        }
        if !full {
            break;
        }
    }
    Ok(folder.finish())
}
