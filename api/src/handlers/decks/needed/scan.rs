//! The reads the deck-vs-collection folds share — the shopping list ([`super::needed_rows`])
//! and the contention read ([`crate::handlers::decks::shared_cards`]): the caller's decks for a
//! game, those decks' **deck proper** rows joined to their catalog rows, the collection's
//! supply, and the gameplay identity both fold by. Stated once, so "which decks", "which rows
//! count" and "what is owned" can never mean two things across the two reads.

use std::collections::HashMap;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::entities::prelude::{Card, CollectionItem, Deck, DeckCard};
use crate::entities::{card, collection_item, deck, deck_card};
use crate::error::AppError;
use crate::state::AppState;

use super::super::maybeboard_section_ids;

/// The caller's decks for `game` — `(id, name)` only. A deck card has no `user_id`, so every
/// demand scan is reached through these owned deck ids, never queried by user directly.
pub(crate) async fn owned_decks(
    state: &AppState,
    user_id: i32,
    game: &str,
) -> Result<Vec<(i32, String)>, AppError> {
    Ok(Deck::find()
        .select_only()
        .column(deck::Column::Id)
        .column(deck::Column::Name)
        .filter(deck::Column::UserId.eq(user_id))
        .filter(deck::Column::Game.eq(game))
        .into_tuple()
        .all(&state.db)
        .await?)
}

/// Every deck-proper row of `deck_ids` with its catalog row: maybeboard sections are excluded
/// (issue #570 — a card a deck is only considering is not one it runs), sideboards are kept.
/// A row whose catalog card is gone after a re-import LEFT-joins to `None`; callers skip it,
/// exactly as the deck detail read does.
pub(crate) async fn deck_proper_rows(
    state: &AppState,
    deck_ids: &[i32],
) -> Result<Vec<(deck_card::Model, Option<card::Model>)>, AppError> {
    if deck_ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(DeckCard::find()
        .find_also_related(Card)
        .filter(deck_card::Column::DeckId.is_in(deck_ids.iter().copied()))
        .filter(
            deck_card::Column::SectionId.not_in_subquery(maybeboard_section_ids(deck_ids.to_vec())),
        )
        .all(&state.db)
        .await?)
}

/// The caller's collection for a game, summed two ways: per printing (internal card id) and
/// per gameplay identity ([`identity_key`]). Copies are regular + foil — ownership ignores the
/// finish.
#[derive(Debug, Default)]
pub(crate) struct Supply {
    pub by_printing: HashMap<i32, i64>,
    pub by_identity: HashMap<String, i64>,
}

/// Read [`Supply`] for `user_id`'s collection of `game`.
pub(crate) async fn collection_supply(
    state: &AppState,
    user_id: i32,
    game: &str,
) -> Result<Supply, AppError> {
    let owned_rows: Vec<(i32, Option<String>, String, i32, i32)> = CollectionItem::find()
        .select_only()
        .column(collection_item::Column::CardId)
        .column(card::Column::OracleId)
        .column(card::Column::Name)
        .column(collection_item::Column::Quantity)
        .column(collection_item::Column::FoilQuantity)
        .inner_join(Card)
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game))
        .into_tuple()
        .all(&state.db)
        .await?;

    let mut supply = Supply::default();
    for (card_id, oracle_id, name, quantity, foil_quantity) in owned_rows {
        let copies = i64::from(quantity) + i64::from(foil_quantity);
        *supply.by_printing.entry(card_id).or_default() += copies;
        *supply
            .by_identity
            .entry(identity_key(oracle_id.as_deref(), &name))
            .or_default() += copies;
    }
    Ok(supply)
}

/// The gameplay identity of a card across printings: its `oracle_id`, or its name when the
/// catalog has none — the same rule the deck printing-swap uses to decide two rows are the
/// same card. Namespaced (`o:` / `n:`) so an oracle id can never collide with a name, and
/// an empty id counts as none (the cheapest lookup skips those the same way), or every
/// such card would fold into one `o:` group.
pub(crate) fn identity_key(oracle_id: Option<&str>, name: &str) -> String {
    match oracle_id.filter(|id| !id.is_empty()) {
        Some(oracle) => format!("o:{oracle}"),
        None => format!("n:{name}"),
    }
}

/// The printing a group of rows is shown as: the one wanted in the most copies, ties to the
/// lowest catalog id — so a card mode answer names a printing the decks actually reference.
pub(crate) fn representative<'a>(
    copies_by_printing: impl Iterator<Item = (&'a i32, i64)>,
) -> Option<i32> {
    copies_by_printing
        .max_by(|(a_id, a), (b_id, b)| a.cmp(b).then_with(|| b_id.cmp(a_id)))
        .map(|(id, _)| *id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_key_namespaces_oracle_and_name() {
        assert_eq!(identity_key(Some("abc"), "Sol Ring"), "o:abc");
        assert_eq!(identity_key(None, "Sol Ring"), "n:Sol Ring");
        // An empty oracle id is no identity, not a shared one.
        assert_eq!(identity_key(Some(""), "Sol Ring"), "n:Sol Ring");
    }

    #[test]
    fn the_representative_is_the_most_wanted_printing_ties_to_the_lowest_id() {
        let ids = [3, 1, 2];
        assert_eq!(
            representative(ids.iter().zip([2, 5, 5])),
            Some(1),
            "a tie on copies goes to the lowest id"
        );
        assert_eq!(representative(ids.iter().zip([9, 5, 5])), Some(3));
        assert_eq!(representative(std::iter::empty()), None);
    }
}
