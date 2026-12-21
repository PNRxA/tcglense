//! **The gaps to buy** — the one definition both of its readers share: the gaps' shopping list
//! ([`buy_list`], `GET …/reservations/buy-list`) and adding them to the wish list
//! ([`wishlist`], `POST …/reservations/wishlist`).
//!
//! A gap to buy is a reservation (`binder_reservations`, an import's or one reserved by hand)
//! whose card still resolves (an orphan is skipped, as the fill skips it) **minus**, in a
//! linked binder, every gap the collection can fill right now — exactly the gaps the owner's
//! detail gives a `fill_copy`, read through the fill's own planner ([`fillable_slots`] over
//! [`gaps_of`], unlocked), never a second definition: you don't buy what you already own. A
//! standalone binder never reads the collection, so every resolvable gap is one to buy.
//!
//! The gaps fold per reserved printing — the reservation's own card, i.e. its grid row (a
//! foil-★ reserves its base) — into a copy count, in display order of each printing's first
//! gap (the cover's pockets first, in cover order, then the page slots ascending). A gap has
//! no finish, so its readers ask for regular copies (the finish the fill asks for first).

pub(crate) mod buy_list;
pub(crate) mod wishlist;

use std::collections::{HashMap, HashSet};

use sea_orm::ConnectionTrait;

use crate::entities::{binder, binder_reservation, card};
use crate::error::AppError;

use super::cards::display_order;
use super::fill::{fillable_slots, gaps_of};
use super::reservations::reserved_with_cards;

pub use buy_list::{__path_binder_gaps_buy_list, binder_gaps_buy_list};
pub use wishlist::{__path_add_binder_gaps_to_wishlist, add_binder_gaps_to_wishlist};

/// One reserved printing with gaps to buy: its catalog row and how many of its gaps are to buy.
#[derive(Debug, Clone)]
pub(crate) struct GapCard {
    pub card: card::Model,
    pub copies: i64,
}

/// A binder's gaps to buy (module docs): one [`GapCard`] per printing in display order of its
/// first gap, and how many resolvable gaps were left out because the collection can fill
/// them (always `0` in a standalone binder).
#[derive(Debug, Default)]
pub(crate) struct GapsToBuy {
    pub cards: Vec<GapCard>,
    pub skipped_fillable: i64,
}

/// `binder`'s gaps to buy, read now (unlocked — neither reader writes the binder or the
/// collection). The caller has already proved the binder is the caller's (`load_binder`).
/// Every read goes through `conn`, so an MCP preview's transaction sees its own writes.
pub(crate) async fn gaps_to_buy<C: ConnectionTrait>(
    conn: &C,
    binder: &binder::Model,
) -> Result<GapsToBuy, AppError> {
    let rows = reserved_with_cards(conn, binder.id).await?;
    if rows.is_empty() {
        return Ok(GapsToBuy::default());
    }
    // A standalone binder's planner answers nothing without a query.
    let fillable: HashSet<i32> = fillable_slots(conn, binder, &gaps_of(&rows), false)
        .await?
        .into_iter()
        .map(|(position, _)| position)
        .collect();
    Ok(fold_gaps(&rows, &fillable))
}

/// Fold `rows` (reservations with their cards, any order) into the gaps to buy, leaving out
/// the orphans and the `fillable` positions. Pure.
pub(crate) fn fold_gaps(
    rows: &[(binder_reservation::Model, Option<card::Model>)],
    fillable: &HashSet<i32>,
) -> GapsToBuy {
    let mut ordered: Vec<(&binder_reservation::Model, &card::Model)> = rows
        .iter()
        .filter_map(|(slot, card)| card.as_ref().map(|card| (slot, card)))
        .collect();
    ordered.sort_by_key(|(slot, _)| display_order(slot.position));

    let mut out = GapsToBuy::default();
    let mut index: HashMap<i32, usize> = HashMap::new();
    for (slot, card) in ordered {
        if fillable.contains(&slot.position) {
            out.skipped_fillable += 1;
            continue;
        }
        match index.get(&card.id) {
            Some(&at) => out.cards[at].copies += 1,
            None => {
                index.insert(card.id, out.cards.len());
                out.cards.push(GapCard {
                    card: card.clone(),
                    copies: 1,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::card_model;

    fn reservation(position: i32, card_id: i32) -> binder_reservation::Model {
        binder_reservation::Model {
            id: position + 100,
            binder_id: 1,
            position,
            card_id,
            created_at: chrono::DateTime::UNIX_EPOCH,
        }
    }

    fn row(position: i32, card_id: i32) -> (binder_reservation::Model, Option<card::Model>) {
        (reservation(position, card_id), Some(card_model(card_id)))
    }

    fn summary(gaps: &GapsToBuy) -> Vec<(i32, i64)> {
        gaps.cards.iter().map(|g| (g.card.id, g.copies)).collect()
    }

    #[test]
    fn gaps_fold_per_printing_in_display_order_of_the_first_gap() {
        // Rows by ascending position; card 9 first appears on cover pocket -1, card 7 on -2,
        // card 8 on page slot 0.
        let rows = [
            row(-2, 7),
            row(-1, 9),
            row(0, 8),
            row(3, 7),
            row(4, 9),
            row(5, 7),
        ];
        let gaps = fold_gaps(&rows, &HashSet::new());
        assert_eq!(summary(&gaps), [(9, 2), (7, 3), (8, 1)]);
        assert_eq!(gaps.skipped_fillable, 0);
    }

    #[test]
    fn fillable_gaps_and_orphans_are_not_to_buy() {
        // Slot 2 is an orphan (its card is gone); slots 0 and 4 the collection can fill.
        let rows = [row(0, 7), (reservation(2, 99), None), row(3, 7), row(4, 8)];
        let gaps = fold_gaps(&rows, &HashSet::from([0, 4]));
        assert_eq!(summary(&gaps), [(7, 1)]);
        assert_eq!(gaps.skipped_fillable, 2);
    }

    #[test]
    fn no_gaps_is_an_empty_list() {
        let gaps = fold_gaps(&[], &HashSet::new());
        assert!(gaps.cards.is_empty());
        assert_eq!(gaps.skipped_fillable, 0);
    }
}
