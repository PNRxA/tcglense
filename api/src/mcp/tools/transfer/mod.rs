//! Importing and exporting: the user's collection in (`import_collection`, polled through
//! `get_import_job` when it is a link), the collection or wish list out (`export_holdings`),
//! and a deck in (`import_deck`, always a **new** deck) and out (`export_deck`).
//!
//! Every tool is a thin wrapper over the REST handlers' own bodies, split out as
//! `pub(crate)` cores (pure moves): `collection::start_import_for` (`POST …/import`),
//! `collection::file_import_for` (`POST …/import/csv` and `…/import/text`),
//! `collection::import_job_for` (`GET …/import/jobs/{job_id}`), `collection_csv_rows` +
//! `build_collection_csv` (`GET /api/collection/{game}/export`),
//! `collection_cards_export_statement` / `wishlist_cards_export_statement` +
//! `card_export::holdings_export_page` (the `…/cards/export` drains, one bounded page at a
//! time), `decks::plan_deck_import` + `finish_deck_import` (`POST /api/decks/{game}/import`) and
//! `decks::deck_export_rows` + `render_deck_export` (`GET …/{deck_id}/export`). So the import
//! pipelines' rules — every collection import is one-off, a replace matching nothing is
//! refused, Moxfield link import is off, the sniff order and the `text_list` grammar, the
//! deck importer's 2000-row cap — hold here unchanged.
//!
//! An MCP answer is one JSON body, so the exports are **paged** ([`Paging`]): each page is a
//! file of its own that the importers read back (the CSV pages repeat the header; a deck text
//! page restates the section it starts in), with the exact total beside it.
//!
//! The two imports are writes (refused by `server.rs`'s dispatch for a read-only
//! credential); `import_collection` is destructive (its `replace` mode deletes what the import
//! does not hold). The rate classes the REST routes ride are charged in the tool
//! (`tools/rate.rs`): `Import` for both imports, `Analytics` for `export_holdings`; job
//! polling and the one-deck export ride General, as on REST.

pub mod collection_import;
pub mod deck_export;
pub mod deck_import;
pub mod holdings_export;

use serde::Serialize;

use super::{ToolFailure, check_range};

/// The sentence `import_collection`'s description ends with: for pasted content the assistant
/// previews the import first (`preview: true`) and shows its counts; for a link (which cannot
/// be previewed) it shows the source and mode. Either way the user sees where the cards come
/// from, how they are applied, and — for `replace` — that everything else is removed.
pub const COLLECTION_IMPORT_CONFIRMATION: &str = "For pasted content, first call this with \
     preview: true (nothing is imported) and show the user the counts it returns; for a link, \
     which cannot be previewed, show the link. Either way show the user the source (the link, \
     or the pasted list and how many lines it has), the mode and what it does — and for \
     replace, that every card in their collection that is not in the import will be removed \
     from the collection (the preview's removed_cards) — and only call it without preview \
     after getting their explicit confirmation.";

/// The sentence `import_deck`'s description ends with: for pasted content, preview first;
/// the user sees the source and the deck that will be created (a link cannot be previewed, so
/// for one the source alone).
pub const DECK_IMPORT_CONFIRMATION: &str = "For pasted content, call it first with `preview: \
     true` (nothing is created) and show the user the source (the pasted list) and the deck \
     the preview returned — its name, card count and the cards left out; for a link, which \
     cannot be previewed, show the source (the link) and that the new deck keeps the \
     provider's deck name. Say that calling it again creates a second deck, and make the real \
     call only after getting their explicit confirmation.";

/// Rows an export page holds when the call names no `limit`.
pub const DEFAULT_EXPORT_LIMIT: u16 = 200;
/// Most rows one export page holds.
pub const MAX_EXPORT_LIMIT: u16 = 500;
/// Highest export `page` accepted.
pub const MAX_EXPORT_PAGE: u32 = 10_000;

/// A checked `page` / `limit` pair (1-based page).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paging {
    pub page: u32,
    pub limit: usize,
}

impl Paging {
    /// The `page` / `limit` arguments, defaulted and range-checked (the schema's bounds are
    /// documentation, not enforcement).
    pub fn new(page: Option<u32>, limit: Option<u16>) -> Result<Self, ToolFailure> {
        let page = check_range("page", page.unwrap_or(1), MAX_EXPORT_PAGE)?;
        let limit = check_range(
            "limit",
            limit.unwrap_or(DEFAULT_EXPORT_LIMIT),
            MAX_EXPORT_LIMIT,
        )?;
        Ok(Self {
            page,
            limit: usize::from(limit),
        })
    }

    /// The first row of this page.
    pub fn offset(self) -> usize {
        (self.page as usize - 1) * self.limit
    }

    /// The `start..end` row range of this page within `total` rows (empty past the end).
    pub fn range(self, total: usize) -> std::ops::Range<usize> {
        let start = self.offset().min(total);
        start..self.offset().saturating_add(self.limit).min(total)
    }

    /// Where this page sits in an export of `total_rows`, having written `rows`.
    pub fn info(self, rows: usize, total_rows: usize) -> PageInfo {
        let truncated = self.offset().saturating_add(rows) < total_rows;
        PageInfo {
            rows,
            total_rows,
            page: self.page,
            limit: self.limit,
            truncated,
            next_page: truncated.then_some(self.page + 1),
        }
    }

    /// The download filename for this page: the REST export's own when the whole export
    /// fits one page, else with `-part-{page}` before the extension so saved pages never
    /// overwrite each other.
    pub fn filename(self, filename: &str, total_rows: usize) -> String {
        if total_rows <= self.limit && self.page == 1 {
            return filename.to_string();
        }
        match filename.rsplit_once('.') {
            Some((stem, extension)) => format!("{stem}-part-{}.{extension}", self.page),
            None => format!("{filename}-part-{}", self.page),
        }
    }
}

/// An export page's position, flattened into every export answer.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PageInfo {
    /// Rows on this page (see the answer's `note` for what a row is).
    pub rows: usize,
    /// Rows in the whole export, exact.
    pub total_rows: usize,
    pub page: u32,
    pub limit: usize,
    /// Whether later pages hold more rows.
    pub truncated: bool,
    /// The `page` to ask for next, when `truncated`.
    pub next_page: Option<u32>,
}

/// An import's unmatched sample with whether it is the whole list: the pipelines cap the
/// sample (`collection_import::UNMATCHED_SAMPLE_CAP`) and always report the exact count.
pub fn sample_truncated(unmatched: usize, sample: &[String]) -> bool {
    unmatched > sample.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging_is_defaulted_bounded_and_reports_the_rest() {
        let first = Paging::new(None, None).expect("defaults");
        assert_eq!(
            first,
            Paging {
                page: 1,
                limit: 200
            }
        );
        assert_eq!(first.range(50), 0..50);
        for (page, limit) in [
            (Some(0), None),
            (Some(10_001), None),
            (None, Some(0)),
            (None, Some(501)),
        ] {
            assert!(Paging::new(page, limit).is_err(), "{page:?} {limit:?}");
        }
        let second = Paging::new(Some(2), Some(10)).expect("valid");
        assert_eq!(second.range(25), 10..20);
        assert_eq!(second.range(5), 5..5);
        let info = second.info(10, 25);
        assert!(info.truncated);
        assert_eq!(info.next_page, Some(3));
        let last = Paging::new(Some(3), Some(10)).expect("valid").info(5, 25);
        assert!(!last.truncated);
        assert_eq!(last.next_page, None);
        // The highest page cannot overflow the offset.
        let far = Paging::new(Some(MAX_EXPORT_PAGE), Some(MAX_EXPORT_LIMIT)).expect("valid");
        assert_eq!(far.range(3), 3..3);
    }

    #[test]
    fn a_page_of_a_longer_export_gets_its_own_filename() {
        let whole = Paging::new(None, None).expect("defaults");
        assert_eq!(whole.filename("deck.csv", 10), "deck.csv");
        assert_eq!(whole.filename("deck.csv", 201), "deck-part-1.csv");
        let second = Paging::new(Some(2), Some(10)).expect("valid");
        assert_eq!(second.filename("cards.txt", 15), "cards-part-2.txt");
    }

    #[test]
    fn the_confirmations_show_the_source_and_what_changes() {
        for sentence in [COLLECTION_IMPORT_CONFIRMATION, DECK_IMPORT_CONFIRMATION] {
            assert!(sentence.contains("explicit confirmation"), "{sentence}");
            assert!(sentence.contains("the source"), "{sentence}");
        }
        assert!(COLLECTION_IMPORT_CONFIRMATION.contains("the mode"));
        assert!(COLLECTION_IMPORT_CONFIRMATION.contains("will be removed from the collection"));
        assert!(DECK_IMPORT_CONFIRMATION.contains("creates a second deck"));
    }
}
