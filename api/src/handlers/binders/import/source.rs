//! Resolving what an import lays out: a set's printings or a sealed product's guaranteed
//! cards, each as an [`Entry`] — through the seams that already define them, never a second
//! reading: [`set_grid_query`] (a set's grid rows, `collection/missing.rs`) and
//! `ProductCardIndex::guaranteed_cards` (the product page's `contains` section).
//! Catalog reads only, made before any binder lock.

use std::collections::HashMap;

use sea_orm::{ColumnTrait, EntityTrait, FromQueryResult, QueryFilter, QuerySelect, Select};

use crate::entities::card;
use crate::entities::prelude::Card;
use crate::error::AppError;
use crate::handlers::catalog::cached_product_card_index;
use crate::handlers::collection::set_grid_query;
use crate::handlers::shared::{load_product, load_set};
use crate::scryfall::grid_id;
use crate::state::AppState;

use super::BinderImportSource;
use super::dto::{BinderImportProductSource, BinderImportSetSource};
use super::plan::Entry;

/// Card ids per `IN (…)` read, well under SQLite's bind limit.
const IDS_PER_READ: usize = 500;

/// The resolved source: its display name and its entries (unordered).
#[derive(Debug, Clone)]
pub(crate) struct Source {
    pub name: String,
    pub entries: Vec<Entry>,
}

/// The columns an entry needs (never the wide card row).
#[derive(Debug, FromQueryResult)]
struct EntryRow {
    id: i32,
    folded_onto_id: Option<i32>,
    name: String,
    type_line: Option<String>,
    set_code: String,
    collector_number: String,
    collector_number_int: Option<i32>,
    finishes: Option<String>,
}

fn entry_columns(query: Select<card::Entity>) -> Select<card::Entity> {
    query
        .select_only()
        .column(card::Column::Id)
        .column(card::Column::FoldedOntoId)
        .column(card::Column::Name)
        .column(card::Column::TypeLine)
        .column(card::Column::SetCode)
        .column(card::Column::CollectorNumber)
        .column(card::Column::CollectorNumberInt)
        .column(card::Column::Finishes)
}

/// Whether a printing only comes foil: its finishes (comma-separated, as stored) name no
/// `nonfoil` but a `foil` or `etched` (etched is held as foil). Unknown finishes = regular.
pub(crate) fn foil_only(finishes: Option<&str>) -> bool {
    let Some(finishes) = finishes else {
        return false;
    };
    let mut any_foil = false;
    for finish in finishes.split(',').map(str::trim) {
        match finish {
            "nonfoil" => return false,
            "foil" | "etched" => any_foil = true,
            _ => {}
        }
    }
    any_foil
}

impl EntryRow {
    fn into_entry(self, stated_foil: bool) -> Entry {
        let foil = stated_foil || foil_only(self.finishes.as_deref());
        Entry {
            card_id: self.id,
            grid_id: grid_id(self.id, self.folded_onto_id),
            foil,
            name: self.name,
            type_line: self.type_line,
            set_code: self.set_code,
            collector_number: self.collector_number,
            collector_number_int: self.collector_number_int,
        }
    }
}

/// Resolve `source` for `game`: `404` for an unknown set or product, `422` for a product
/// with no fixed card list or a source with nothing in it.
pub(crate) async fn resolve_source(
    state: &AppState,
    game: &str,
    source: &BinderImportSource,
) -> Result<Source, AppError> {
    match source {
        BinderImportSource::Set(BinderImportSetSource { code }) => {
            let set = load_set(state, game, code).await?;
            let rows: Vec<EntryRow> =
                entry_columns(set_grid_query(game, std::slice::from_ref(&set.code)))
                    .into_model()
                    .all(&state.db)
                    .await?;
            if rows.is_empty() {
                return Err(AppError::Validation(format!(
                    "set '{}' has no cards to import",
                    set.code
                )));
            }
            Ok(Source {
                name: set.name,
                entries: rows.into_iter().map(|r| r.into_entry(false)).collect(),
            })
        }
        BinderImportSource::Product(BinderImportProductSource { id }) => {
            let product = load_product(state, game, id).await?;
            let index = cached_product_card_index(state, game, &product).await?;
            let guaranteed = index.guaranteed_cards();
            if guaranteed.is_empty() {
                return Err(AppError::Validation(format!(
                    "'{}' has no fixed card list to import — only a product that always \
                     contains the same cards (a deck, a Secret Lair drop) can be imported",
                    product.name
                )));
            }
            let stated: HashMap<i32, bool> = guaranteed.iter().copied().collect();
            let ids: Vec<i32> = guaranteed.iter().map(|(id, _)| *id).collect();
            let mut entries = Vec::with_capacity(ids.len());
            for chunk in ids.chunks(IDS_PER_READ) {
                let rows: Vec<EntryRow> = entry_columns(
                    Card::find()
                        .filter(card::Column::Game.eq(game))
                        .filter(card::Column::Id.is_in(chunk.iter().copied())),
                )
                .into_model()
                .all(&state.db)
                .await?;
                entries.extend(rows.into_iter().map(|r| {
                    let foil = stated.get(&r.id).copied().unwrap_or(false);
                    r.into_entry(foil)
                }));
            }
            if entries.is_empty() {
                return Err(AppError::Validation(format!(
                    "'{}' has no cards left in the catalog to import",
                    product.name
                )));
            }
            Ok(Source {
                name: product.name,
                entries,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_printing_without_nonfoil_but_with_foil_or_etched_is_foil_only() {
        assert!(!foil_only(None));
        assert!(!foil_only(Some("")));
        assert!(!foil_only(Some("nonfoil")));
        assert!(!foil_only(Some("nonfoil,foil")));
        assert!(!foil_only(Some("foil,nonfoil,etched")));
        assert!(foil_only(Some("foil")));
        assert!(foil_only(Some("etched")));
        assert!(foil_only(Some("foil,etched")));
    }
}
