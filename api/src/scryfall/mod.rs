//! Scryfall integration: the MTG card-data provider.
//!
//! This is the first (and currently only) game provider. Each future TCG gets
//! its own provider module; the generic catalog layer (`crate::catalog`) decides
//! which provider to invoke per game.

pub mod client;
pub mod drops;
mod dummy;
mod foil_variants;
pub mod ingest;
mod map;
pub mod model;
mod price_history;
mod progress;
/// Card rulings ("Notes and Rules Information", issue #522): Scryfall's `rulings` bulk
/// import into `card_rulings`, keyed by `oracle_id`.
pub mod rulings;
pub mod search;
/// DB persistence for the Secret Lair drop snapshot (reseed the store on boot from the last-good
/// scrape/import instead of the committed seed).
pub mod sld_persist;
/// Secret Lair drop gallery scrape (the mirror origin's daily "fetch from source").
pub mod sld_scrape;
/// Secret Lair drop snapshot import from the mirror (a consumer's daily pull).
pub mod sld_sync;
/// Background tasks refreshing the Secret Lair drop snapshot (scrape on the origin, import on
/// every other instance).
pub mod sld_tasks;
pub mod subtypes;
/// Tagger tags: Scryfall's `art_tags` (issue #140, keyed by `illustration_id`, behind
/// `art:`) and `oracle_tags` (issue #760, keyed by `oracle_id`, behind `otag:`) bulk
/// imports, one engine parameterised by [`tags::TagKind`].
pub mod tags;

pub use dummy::seed;
/// The Scryfall foil-variant collector-number suffix, so the listing fold and the holdings
/// fold can't drift on what a foil-★ variant is.
pub(crate) use foil_variants::FOIL_STAR;
/// Copy each foil-★ variant's foil price onto its nonfoil base card (issue #209), so a
/// consolidated foil holding values correctly; run every sync tick before the snapshot.
pub(crate) use foil_variants::enrich_foil_variant_prices;
/// Recompute which foil-★ variants are folded onto their nonfoil base for display
/// (`cards.folded_onto_id`); run beside the price enrichment on every sync tick.
pub(crate) use foil_variants::refresh_foil_variant_folds;
/// The fold as a *count*: how many rows it hides per set, and the one adjustment every surface
/// publishing a set's `card_count` (catalog set list + set metadata, collection/wish-list tiles)
/// applies, so none of them can overstate the grid it links to.
pub(crate) use foil_variants::{
    FoldedSetCounts, folded_counts_by_set, folded_counts_in_set, folded_counts_in_sets, grid_id,
};
/// The catalog-listing fold as row predicates: hide a folded foil-★ variant, and recognise
/// the base that lost one as foil- (and foil-treatment-) available. See [`foil_variants`].
pub(crate) use foil_variants::{has_folded_foil_variant, not_folded_foil_variant};
pub use ingest::refresh;
/// Daily price-history capture, re-exported at the provider level so callers use
/// `scryfall::snapshot_prices` / `scryfall::format_date` without reaching into the
/// `price_history` submodule.
pub(crate) use price_history::{format_date, snapshot_prices};
/// Name of the import progress span; `main.rs` scopes the `IndicatifLayer` to it.
pub(crate) use progress::SPAN_NAME as PROGRESS_SPAN_NAME;

/// Game id this provider populates.
pub const GAME: &str = "mtg";
/// Human-readable game name, shown in the import progress bar.
pub(crate) const GAME_NAME: &str = "Magic: The Gathering";
/// Bulk dataset we ingest: one card object per English (or sole-language) print.
pub const DATASET: &str = "default_cards";
/// Bulk dataset of card rulings ("Notes and Rules Information", issue #522), keyed by
/// `oracle_id`. Tracked in its own `ingest_state` `(mtg, rulings)` row, so it version-gates
/// independently of the card import.
pub const DATASET_RULINGS: &str = "rulings";
/// Bulk dataset of Tagger art tags (issue #140), keyed by `illustration_id`. Tracked in
/// its own `ingest_state` `(mtg, art_tags)` row, so it version-gates independently of
/// the card import.
pub const DATASET_ART_TAGS: &str = "art_tags";
/// Bulk dataset of Tagger oracle (function) tags (issue #760), keyed by `oracle_id`.
/// Tracked in its own `ingest_state` `(mtg, oracle_tags)` row, so it version-gates
/// independently of the card import and of the art tags.
pub const DATASET_ORACLE_TAGS: &str = "oracle_tags";

/// Upstream bulk-data catalog. `pub` so the dataset-source seam ([`crate::datasets`])
/// and the mirror handler ([`crate::handlers::mirror`]) can resolve/re-serve it.
pub const BULK_DATA_URL: &str = "https://api.scryfall.com/bulk-data";
/// Upstream set list. `pub` for the same reason as [`BULK_DATA_URL`].
pub const SETS_URL: &str = "https://api.scryfall.com/sets";
