//! The binder tools: `list_binders`, `get_binder` and `find_binders_with_card` (reads, the
//! General class as on REST), and the two gap writes, `fill_binder_gaps` and
//! `add_binder_gaps_to_wish_list` (previewable, the Import class charged in-tool) — each over
//! the REST route's own core in `handlers::binders` (`user_binders`, `load_binder` +
//! `binder_detail` with the owner's viewer, `binders_containing_for` with
//! `BinderCardMatch::AnyPrinting`, `fill_reservations_on`, `gaps::wishlist`'s
//! `add_gaps_to_wishlist{,_in}`); the gaps' shopping list is `get_buy_list`'s `binder` source
//! (`gaps::buy_list::binder_gaps_buy_list_for`). A binder that isn't the caller's is the
//! cores' one "binder not found". Every count here is the cores' own — `fillable_count`, the
//! gaps to buy — never a second definition.
//!
//! Also home to what they share: the `binder_id` argument, a slot's human locator ([`at`]),
//! the binder reference the writes answer with and their confirmation sentences.

pub mod containing;
pub mod read;
pub mod write;

use serde::Serialize;

use crate::entities::binder;

use super::super::dto::Links;
use super::ToolFailure;

/// The sentence `fill_binder_gaps`' description ends with: preview first, show where each card
/// goes, then the real call on the user's explicit confirmation.
pub const FILL_CONFIRMATION: &str = "First call this with preview: true, then show the user \
     which binder and which cards go into which pockets (the preview's `placed`), and only call \
     it without preview after getting their explicit confirmation.";

/// The sentence `add_binder_gaps_to_wish_list`'s description ends with.
pub const WISHLIST_CONFIRMATION: &str = "First call this with preview: true, then show the \
     user which binder and the preview's counts (copies and cards the wish list gains), and \
     only call it without preview after getting their explicit confirmation.";

/// A `binder_id` argument as the internal id (`1..=i32::MAX`).
pub fn resolve_binder_id(binder_id: i64) -> Result<i32, ToolFailure> {
    i32::try_from(binder_id)
        .ok()
        .filter(|id| *id >= 1)
        .ok_or_else(|| ToolFailure::new("binder_id must be a positive integer"))
}

/// Where a slot sits, as a person finds it: `"page 3, pocket 5"` (both 1-based; a page is
/// `rows * cols` pockets, the page derived from the position as the binder page derives it) or
/// `"cover, pocket 2"` for a cover pocket (position `-2`).
pub fn at(position: i32, rows: i32, cols: i32) -> String {
    if position < 0 {
        return format!("cover, pocket {}", position.saturating_neg());
    }
    let per_page = rows.saturating_mul(cols).max(1);
    format!(
        "page {}, pocket {}",
        position / per_page + 1,
        position % per_page + 1
    )
}

/// The binder a write tool names in its answer.
#[derive(Debug, Serialize)]
pub struct BinderRef {
    pub binder_id: i32,
    pub name: String,
    /// An absolute link to the binder's page on the site.
    pub url: String,
}

impl BinderRef {
    pub fn of(links: &Links, binder: &binder::Model) -> Self {
        Self {
            binder_id: binder.id,
            name: binder.name.clone(),
            url: links.binder_page(&binder.game, binder.id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_binder_id_must_fit_the_internal_id() {
        assert_eq!(resolve_binder_id(1).ok(), Some(1));
        assert_eq!(resolve_binder_id(i64::from(i32::MAX)).ok(), Some(i32::MAX));
        for bad in [0, -1, i64::from(i32::MAX) + 1] {
            assert!(resolve_binder_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_slot_is_located_by_page_and_pocket_or_on_the_cover() {
        // A 3 × 3 binder: nine pockets a page.
        assert_eq!(at(0, 3, 3), "page 1, pocket 1");
        assert_eq!(at(8, 3, 3), "page 1, pocket 9");
        assert_eq!(at(9, 3, 3), "page 2, pocket 1");
        assert_eq!(at(22, 3, 3), "page 3, pocket 5");
        assert_eq!(at(-1, 3, 3), "cover, pocket 1");
        assert_eq!(at(-12, 3, 3), "cover, pocket 12");
        // A 1 × 1 binder: a page a pocket.
        assert_eq!(at(4, 1, 1), "page 5, pocket 1");
        // A shape that can't exist never divides by zero.
        assert_eq!(at(4, 0, 3), "page 5, pocket 1");
    }
}
