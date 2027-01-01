//! Authenticated, per-user card-collection endpoints.
//!
//! A collection records how many copies of each card and sealed product a signed-in user owns, per
//! game (`/api/collection/{game}/...`). Every route requires a valid access token
//! (via [`AuthUser`](crate::auth::extractor::AuthUser)) and is wired into the
//! router's `private` group, so responses are `Cache-Control: no-store` — per-user
//! data must never be shared-cached.
//!
//! Card ids in the path are the provider's **external** id (the same id the public
//! catalog exposes); each is resolved to the internal `cards.id` before storage,
//! so a holding survives a catalog re-import and the stored `card_id` matches
//! `card_price_history`. Ownership is always scoped by `user.id` from the token, so
//! one user can never read or mutate another's collection.
//!
//! The handlers are split across submodules by concern — [`read`] (list / summary /
//! owned-count reads), [`sets`] (per-set landing + by-drop), [`write`] (the owned-count
//! upsert and its additive `adjust` twin), [`import`] (one-off external import), [`missing`]
//! (what a set lacks, for MCP — no REST route yet), and the analytics quartet
//! [`value_history`] / [`value_change`] / [`price_movements`] / [`breakdown`], and
//! [`buildable`] (precons ranked by how much of each the collection holds, issue #762) — with the
//! import-specific DTOs kept here. The entity-agnostic wire DTOs, params, and helpers
//! live in [`crate::handlers::shared::holdings`], shared with the wish list (its
//! same-shaped "want" twin), and are re-exported below so the submodules and their
//! tests keep addressing them through this module.

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};

use crate::collection_import::jobs::{JobStatus, JobView};
use crate::collection_import::{ImportSummary, ProgressSnapshot, ReconcileMode};
use crate::entities::collection_item;
use crate::entities::prelude::CollectionItem;
use crate::error::AppError;
use crate::state::AppState;

mod analytics_inputs;
pub(crate) mod anchor_seeks;
mod breakdown;
mod buildable;
mod export;
mod import;
mod missing;
mod price_movements;
mod products;
mod read;
mod sets;
mod value_change;
mod value_history;
mod write;

#[cfg(test)]
mod tests;

// The process-wide limit and range split for per-holding anchor queries, held in `AppState`.
pub use anchor_seeks::AnchorSeeks;
pub use breakdown::collection_breakdown;
pub use buildable::{buildable_precon, buildable_precon_buy_list, buildable_precons};
pub use export::{export_collection, export_collection_cards};
pub use import::{
    get_import_job, import_collection, import_collection_csv, import_collection_text,
};
pub use price_movements::collection_movers;
pub use products::{
    collection_product_counts, collection_product_summary, get_collection_product_entry,
    list_collection_product_sets, list_collection_products, set_collection_product_entry,
};
pub use read::{collection_summary, get_collection_entry, list_collection, owned_counts};
pub use sets::{collection_set_drops, collection_set_subtypes, collection_sets};
pub use value_change::collection_value_change;
pub use value_history::collection_value_history;
pub use write::{adjust_collection_entry, set_collection_entry};

// The `user_id`-parameterised read cores, reused by the public sharing handlers
// (`crate::handlers::sharing::public`) so a public collection read shares the exact
// query/shaping logic — only how `user_id` is resolved differs.
pub(crate) use products::{
    owned_product_counts, owned_product_sets, owned_product_summary, owned_products_page,
};
pub(crate) use read::{owned_counts_map, owned_list_page, summary};
pub(crate) use sets::{owned_drop_page, owned_sets, owned_subtype_page};
// "What is missing from a set, and what would it cost" — a core with no REST route yet,
// read by the MCP `get_holdings_analysis` tool (`set_missing`, and the `sets` rows' totals).
pub(crate) use missing::{
    MissingSetPage, MissingSort, MissingTotals, missing_in_set_page, missing_totals_by_set,
};
// The one definition of a set's printings and of the grid row a held printing covers, which
// the binder set import (`handlers::binders::import`) lays out.
pub(crate) use missing::{grid_id, set_grid_query};
// The import and export bodies, split out as cores the MCP import / export tools call
// (`crate::mcp::tools::transfer`) so a rule added to a REST route is in the tool too.
pub(crate) use export::{
    ExportFormat as CollectionCsvFormat, build_csv as build_collection_csv,
    collection_cards_export_statement, collection_csv_rows,
};
pub(crate) use import::{
    file_import_for, file_import_preview_for, import_job_for, start_import_for,
};

// The analytics reads' extractor-free cores (each answers the cached JSON body the route
// serves), reused by the MCP `get_holdings_analysis` tool so it rides the same analytics
// cache rather than recomputing.
pub(crate) use breakdown::breakdown_body;
pub(crate) use price_movements::{MoversParams, movers_body};
pub(crate) use value_change::{ValueChangeParams, value_change_body};
pub(crate) use value_history::value_history_body;
// "What can I build" (issue #762): the precon ranking's cached body and the one-precon
// missing-card cores, read by the MCP `get_buildable_precons` tool and the `precon` argument
// of `get_needed_cards` / `get_buy_list`; the catalog-side memo is held in `AppState`.
pub use buildable::PreconCatalogCache;
pub(crate) use buildable::{
    BuildablePrecon, BuildablePreconsParams, BuildableSort, buildable_precon_buy_list_for,
    buildable_precon_detail_for, buildable_precons_body,
};

// The `#[utoipa::path]`-generated route metadata structs, re-exported so
// `crate::openapi::ApiDoc` can name them at `crate::handlers::collection::__path_<fn>`
// (see the note in `crate::handlers::catalog`).
pub use breakdown::__path_collection_breakdown;
pub use buildable::{
    __path_buildable_precon, __path_buildable_precon_buy_list, __path_buildable_precons,
};
pub use export::{__path_export_collection, __path_export_collection_cards};
pub use import::{
    __path_get_import_job, __path_import_collection, __path_import_collection_csv,
    __path_import_collection_text,
};
pub use price_movements::__path_collection_movers;
pub use products::{
    __path_collection_product_counts, __path_collection_product_summary,
    __path_get_collection_product_entry, __path_list_collection_product_sets,
    __path_list_collection_products, __path_set_collection_product_entry,
};
pub use read::{
    __path_collection_summary, __path_get_collection_entry, __path_list_collection,
    __path_owned_counts,
};
pub use sets::{
    __path_collection_set_drops, __path_collection_set_subtypes, __path_collection_sets,
};
pub use value_change::__path_collection_value_change;
pub use value_history::__path_collection_value_history;
pub use write::{__path_adjust_collection_entry, __path_set_collection_entry};

// The entity-agnostic DTOs, params, and constants (shared with `handlers::wishlist`).
pub(crate) use crate::handlers::shared::{
    CollectionDropGroup, CollectionEntry, CollectionQuantities, CollectionSetsResponse,
    CollectionSort, CollectionSubtypeGroup, CollectionSummary, ListParams, MAX_OWNED_IDS,
    OwnedCountsRequest, OwnedCountsResponse, SetQuantitiesRequest, SummaryParams,
};

/// Hard ceiling on an uploaded collection CSV, enforced as a route body limit (see the
/// router). Sized generously above any real collection *when exported with only the three
/// columns we ask for* (Scryfall ID, Finish, Quantity ≈ 60 bytes/row, so ~16 MB spans far
/// more than [`collection_import`](crate::collection_import)'s row cap) while bounding the
/// memory a single upload can force us to buffer + parse. A larger, all-columns export can
/// exceed this — the UI tells the user to export only the three needed columns.
pub const MAX_CSV_UPLOAD_BYTES: usize = 16 * 1024 * 1024;

// ---------- Import request + response DTOs ----------

/// Body of `POST .../import`: which provider, the source URL/id, and how to reconcile.
/// `provider` is any string on the wire (validated against the known providers by the
/// handler), so the generated TS type is wider than the client's own body type.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ImportRequest {
    pub provider: String,
    pub source: String,
    pub mode: ReconcileMode,
}

/// Live fetch progress for a running import: how many provider rows we've fetched so far,
/// and the collection's total when the provider reported one up front. A determinate
/// progress bar can be drawn once `total` is present; until the first page lands only the
/// running `fetched` count is meaningful.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ImportProgress {
    /// Provider rows fetched so far.
    pub fetched: u32,
    /// Total rows to fetch, when the provider has reported one; `null` until then.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub total: Option<u32>,
}

impl From<ProgressSnapshot> for ImportProgress {
    fn from(s: ProgressSnapshot) -> Self {
        Self {
            fetched: s.fetched_rows,
            total: s.total_rows,
        }
    }
}

/// The status of a background import job — returned when one is enqueued and each time
/// the client polls. Imports run asynchronously (throttled by the provider rate limit),
/// so the client kicks one off and polls this until `complete`/`error`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "ImportJob"))]
pub struct ImportJobResponse {
    pub job_id: u64,
    /// `queued` | `running` | `complete` | `error`.
    // The `ts(type)` override preserves the literal union (the strings come from
    // `from_status` below, which the TS derive can't see through).
    #[cfg_attr(test, ts(type = "\"queued\" | \"running\" | \"complete\" | \"error\""))]
    pub status: &'static str,
    /// Live fetch progress, present only while `status == "running"` (the fetch is
    /// underway); absent once queued/complete/error.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub progress: Option<ImportProgress>,
    /// The import summary, present only when `status == "complete"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub summary: Option<ImportSummary>,
    /// A user-facing message, present only when `status == "error"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub error: Option<String>,
}

impl ImportJobResponse {
    /// Shape a lifecycle status alone (no progress) — used for the immediate `202` when a
    /// job is enqueued (always `Queued`, nothing fetched yet).
    fn from_status(job_id: u64, status: JobStatus) -> Self {
        let (status, summary, error) = match status {
            JobStatus::Queued => ("queued", None, None),
            JobStatus::Running => ("running", None, None),
            JobStatus::Complete(summary) => ("complete", Some(summary), None),
            JobStatus::Failed(message) => ("error", None, Some(message)),
        };
        Self {
            job_id,
            status,
            progress: None,
            summary,
            error,
        }
    }

    /// Shape a polled job view: the lifecycle status plus, while the fetch is running, its
    /// live progress (so the client can render a progress bar).
    fn from_view(job_id: u64, view: JobView) -> Self {
        let running = matches!(view.status, JobStatus::Running);
        let mut resp = Self::from_status(job_id, view.status);
        if running {
            resp.progress = Some(ImportProgress::from(view.progress));
        }
        resp
    }
}

/// Query params for a CSV upload. The reconcile `mode` rides in the query string so the
/// request body can be the raw CSV file. Parsed as an optional string (not a typed
/// `ReconcileMode`) so a missing/invalid mode is our JSON `422`, not axum's default
/// text/plain query-rejection.
#[derive(Debug, Deserialize)]
pub struct CsvImportParams {
    pub mode: Option<String>,
}

// ---------- Shared helpers ----------

/// The user's collection row for a card, if any. Shared by the get/set entry handlers.
async fn find_row(
    state: &AppState,
    user_id: i32,
    game: &str,
    card_id: i32,
) -> Result<Option<collection_item::Model>, AppError> {
    Ok(CollectionItem::find()
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game))
        .filter(collection_item::Column::CardId.eq(card_id))
        .one(&state.db)
        .await?)
}
