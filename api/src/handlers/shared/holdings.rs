//! The entity-agnostic half of the per-user holdings features (the collection and
//! the wish list): the wire DTOs, query params, and pure validation/aggregation
//! helpers `handlers::collection` and `handlers::wishlist` share. Both features hold
//! the same shape — `(user, game, card) -> { quantity, foil_quantity }`, no row at
//! both-zero — so everything here folds either entity's rows via [`HoldingCounts`];
//! only the SeaORM queries (which name a concrete entity) stay duplicated in the two
//! handler modules.
//!
//! The wire types keep their `Collection*` names on both features so the wish list
//! reuses the exact same ts-rs-generated TS types (the doc comments below are part of
//! that generated output, so they keep their collection wording verbatim).

use std::collections::{HashMap, HashSet};

use sea_orm::sea_query::{Expr, ExprTrait, SelectStatement, SimpleExpr};
use sea_orm::{
    ColumnTrait, Condition, EntityTrait, FromQueryResult, QueryFilter, QuerySelect, QueryTrait,
    Select, SelectModel, SelectTwo, Selector,
};
use serde::{Deserialize, Serialize};

use crate::catalog::{Game, rotation};
use crate::db::Dialect;

use crate::scryfall::subtypes::PrintAttrs;

use crate::entities::collection_item::MAX_CARD_QUANTITY;
use crate::entities::{
    card, card_set, collection_item, deck_card, precon_deck_card, wishlist_item,
};
use crate::error::AppError;
use crate::state::AppState;

use crate::scryfall::drops::DropTable;

use super::card_export::CardExportFormat;
use super::dto::CardResponse;
use super::grouping::{group_into_drops, group_into_subtypes, paginate_buckets};
use super::lookup::load_group_set_codes;
use super::pagination::{
    DEFAULT_DROP_PAGE_SIZE, DEFAULT_PAGE_SIZE, DataBody, MAX_DROP_PAGE_SIZE, MAX_PAGE_SIZE, Page,
    resolve_page, trim_query,
};
use super::search::search_condition;
use super::sort::{SortDir, SortField};
use super::valuation::{Valuation, resolve_bulk_threshold_cents};

/// Cap on how many card ids one batch owned-counts lookup may request. A browse page
/// shows at most a few hundred cards, so this bounds the two `IN (...)` queries well
/// above any real page while staying under SQLite's bound-variable limit and refusing
/// an abusive request.
pub(crate) const MAX_OWNED_IDS: usize = 500;

/// The per-finish copy counts a holdings row carries, implemented by both holdings
/// entities (`collection_items` owns, `wishlist_items` wants) so the aggregation
/// helpers below can fold either entity's rows into the shared wire shapes.
pub(crate) trait HoldingCounts {
    /// Regular (non-foil) copies.
    fn quantity(&self) -> i32;
    /// Foil copies.
    fn foil_quantity(&self) -> i32;
}

impl HoldingCounts for collection_item::Model {
    fn quantity(&self) -> i32 {
        self.quantity
    }

    fn foil_quantity(&self) -> i32 {
        self.foil_quantity
    }
}

impl HoldingCounts for wishlist_item::Model {
    fn quantity(&self) -> i32 {
        self.quantity
    }

    fn foil_quantity(&self) -> i32 {
        self.foil_quantity
    }
}

impl HoldingCounts for deck_card::Model {
    fn quantity(&self) -> i32 {
        self.quantity
    }

    fn foil_quantity(&self) -> i32 {
        self.foil_quantity
    }
}

/// A **precon** card row states one finish per row (that's how a published decklist reads: a
/// foil commander is its own line), so its single `quantity` lands in whichever of the two
/// buckets `foil` selects. That's all the shared valuation fold needs, so the precon detail
/// values a decklist through the exact machinery a collection or a deck is valued with.
impl HoldingCounts for precon_deck_card::Model {
    fn quantity(&self) -> i32 {
        if self.foil { 0 } else { self.quantity }
    }

    fn foil_quantity(&self) -> i32 {
        if self.foil { self.quantity } else { 0 }
    }
}

// ---------- Response / request DTOs ----------

/// One owned card: the full public card payload plus how many copies are owned.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionEntry {
    pub card: CardResponse,
    pub quantity: i32,
    pub foil_quantity: i32,
}

/// One Secret Lair drop with the signed-in user's owned cards in it — the collection
/// mirror of the catalog's `DropGroupResponse`, but each card carries its owned counts.
/// The enclosing [`Page`](crate::handlers::shared::Page) paginates over these (so `total`
/// is a drop count, not cards).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionDropGroup {
    /// Stable slug for anchors/links; `None` for the catch-all "Other" group of owned
    /// cards the snapshot doesn't place in a drop.
    pub slug: Option<String>,
    pub title: String,
    pub card_count: usize,
    pub cards: Vec<CollectionEntry>,
}

/// One set sub-type (card treatment) with the signed-in user's owned cards in it — the
/// collection/wish-list mirror of the catalog's `SubtypeGroupResponse`, each card carrying
/// its owned counts. Same shape as [`CollectionDropGroup`]; the enclosing
/// [`Page`](crate::handlers::shared::Page) paginates over these (`total` is a sub-type count).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionSubtypeGroup {
    /// Stable slug (`normal`/`borderless`/`showcase`/…) for anchors/links.
    pub slug: Option<String>,
    pub title: String,
    pub card_count: usize,
    pub cards: Vec<CollectionEntry>,
}

/// Just the owned counts for one card — what the card-detail controls read and write.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionQuantities {
    pub quantity: i32,
    pub foil_quantity: i32,
}

/// Batch owned-counts response: external card id -> owned counts, for owned cards
/// only. Cards the user doesn't own are simply absent (never a zero entry), so a page
/// with nothing owned serialises to `{ "data": {} }`.
pub type OwnedCountsResponse = DataBody<HashMap<String, CollectionQuantities>>;

/// Aggregate stats for a user's per-game collection (the collection landing header).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionSummary {
    /// Distinct cards owned (one per collection row).
    pub unique_cards: i64,
    /// Total copies owned (regular + foil) across every card.
    pub total_cards: i64,
    /// Estimated USD value: regular copies at the card's `usd`, foil copies at
    /// `usd_foil`, as a 2-dp decimal string. `null` when nothing owned is priced.
    pub total_value_usd: Option<String>,
    /// The "bulk" portion of the total: the value of just the finishes priced under the
    /// request's bulk threshold each (default $1 — the low-value commons/uncommons), a
    /// 2-dp decimal string. `"0.00"` when something is priced but none of it is bulk;
    /// `null` when nothing owned is priced.
    pub bulk_value_usd: Option<String>,
}

/// One set the user owns cards in, for the collection's per-set landing. Carries the
/// same catalog set metadata a set tile needs (so the SPA can reuse `SetTile`) plus how
/// much of it the user owns.
#[derive(Debug, Serialize, PartialEq, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CollectionSet {
    pub code: String,
    pub name: String,
    pub set_type: Option<String>,
    pub released_at: Option<String>,
    pub card_count: i32,
    pub icon_svg_uri: Option<String>,
    pub parent_set_code: Option<String>,
    pub has_drops: bool,
    /// The catalog set's `drop_noun` (`"drop"` / `"treatment"`; `null` unless `has_drops`),
    /// carried so the tile shape stays a superset of the catalog `Set` (the SPA reuses
    /// `SetTile` and its `CardSet` type across both); the holdings' by-drop labels themselves
    /// read the catalog set list, like every other grouping fact.
    pub drop_noun: Option<String>,
    /// Whether the user's owned cards in this set include any special treatment, so the
    /// tile can offer the by-sub-type view (mirrors the catalog set's `has_subtypes`).
    pub has_subtypes: bool,
    /// Distinct cards owned in this set.
    pub owned_cards: i64,
    /// Total copies owned (regular + foil) in this set.
    pub owned_copies: i64,
    /// Estimated USD value of the owned cards in this set (regular copies at `usd`,
    /// foil at `usd_foil`), a 2-dp decimal string. `null` when nothing owned is priced —
    /// same semantics as the summary's `total_value_usd`, scoped to the one set.
    pub owned_value_usd: Option<String>,
    /// The "bulk" portion of `owned_value_usd`: the value of just the finishes priced
    /// under the request's bulk threshold each (default $1), a 2-dp decimal string.
    /// `"0.00"` when the set's owned cards are priced but none are bulk; `null` when
    /// nothing owned in the set is priced.
    pub owned_bulk_value_usd: Option<String>,
}

/// The sets a user owns cards in, newest set first.
pub type CollectionSetsResponse = DataBody<Vec<CollectionSet>>;

/// Body of `PUT .../cards/{id}`: the desired absolute counts (not a delta). Setting
/// both to zero removes the card from the collection.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SetQuantitiesRequest {
    pub quantity: i32,
    pub foil_quantity: i32,
}

/// Body of `POST .../owned`: the external card ids to look up owned counts for. Sent
/// as a POST body rather than a GET query so a browse page's (potentially few-hundred)
/// id list can't blow the request-line length behind a proxy.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct OwnedCountsRequest {
    pub ids: Vec<String>,
}

// ---------- Query params ----------

#[derive(Debug, Default, Deserialize)]
pub struct ListParams {
    pub page: Option<u64>,
    pub page_size: Option<u64>,
    /// Optional search query — the same Scryfall-style syntax the public catalog
    /// card lists accept (parsed by [`crate::scryfall::search`]); a malformed query
    /// is a 422. Absent/blank means no filter.
    #[serde(default)]
    pub q: Option<String>,
    /// Sort key. `updated` (the default) orders by most-recently-changed; `quantity`
    /// orders by total copies held (regular + foil); every other key
    /// (`name`/`rarity`/`released`/`cmc`/`price`) reuses the catalog card sorts. An
    /// unknown value is a 422.
    #[serde(default)]
    pub sort: Option<String>,
    /// Sort direction (`asc`/`desc`); absent = the sort key's natural direction. An
    /// unknown value is a 422.
    #[serde(default)]
    pub dir: Option<String>,
    /// Optional set-code scope: when present, only cards from that set are returned,
    /// ANDed with any `q`. Powers the per-set collection view. Absent/blank = every set.
    #[serde(default)]
    pub set: Option<String>,
    /// When `true` *and* a `set` scope is present, span the set's whole **group** (its
    /// top-level root plus every related sub-set) instead of just the one set — the
    /// collection mirror of the catalog's `include_related`. Ignored without a `set`.
    #[serde(default)]
    pub include_related: Option<bool>,
    /// Export shape (`text`/`names`) — only the card-export endpoints read it; a stray
    /// `?format=` on the list endpoints is inert, mirroring the catalog's `ListParams`.
    #[serde(default)]
    pub format: Option<String>,
    /// Copy-count floor (issue #677): keep only holdings with at least this many copies,
    /// read off the counter `finish` selects (the regular + foil total by default). A
    /// negative value is a 422. Absent = no floor.
    #[serde(default)]
    pub min_copies: Option<i32>,
    /// Copy-count ceiling: keep only holdings with at most this many copies, on the same
    /// counter as `min_copies`. Negative, or below `min_copies`, is a 422. Absent = no cap.
    #[serde(default)]
    pub max_copies: Option<i32>,
    /// Which counter the copy bounds read (`any`/`regular`/`foil`; absent = `any`, the
    /// regular + foil total). `regular`/`foil` also require at least one copy of that
    /// finish, so `finish=foil` alone is "every card I hold a foil of" — expressed here,
    /// not as an `is:foil` search leaf, because that grammar matches the *catalog's*
    /// finishes, not what the user holds. An unknown value is a 422.
    #[serde(default)]
    pub finish: Option<String>,
    /// When `true`, keep only cards that leave Standard at the next announced rotation
    /// ([`crate::catalog::rotation`]) — nothing at all when none is upcoming. Absent/`false` =
    /// no filter.
    #[serde(default)]
    pub leaving_standard: Option<bool>,
}

/// Query params for the (optionally set-scoped) collection summary.
#[derive(Debug, Deserialize)]
pub struct SummaryParams {
    /// Optional set-code scope — the summary is computed over just that set's owned
    /// cards. Absent/blank = the whole collection.
    #[serde(default)]
    pub set: Option<String>,
    /// When `true` *and* a `set` scope is present, span the set's whole **group** (root +
    /// related sub-sets) instead of just the one set — the collection mirror of the
    /// catalog's `include_related`, matching the list / ghost views. Ignored without a `set`.
    #[serde(default)]
    pub include_related: Option<bool>,
    /// Optional per-unit "bulk" price cutoff, in USD cents (a user display preference the
    /// SPA persists and sends, issue #289). Absent = the default $1; clamped server-side
    /// (see [`resolve_bulk_threshold_cents`]).
    #[serde(default)]
    pub bulk_max_cents: Option<i64>,
}

impl SummaryParams {
    /// The resolved bulk cutoff (in cents) to split the summary's bulk subtotal at.
    pub(crate) fn bulk_threshold_cents(&self) -> i128 {
        resolve_bulk_threshold_cents(self.bulk_max_cents)
    }
}

/// Query params for the per-set holdings landing (collection + wish list). Only the bulk
/// threshold: the per-set tiles carry the same bulk split as the summary header, so the
/// cutoff has to track the same user preference.
#[derive(Debug, Deserialize)]
pub struct SetsParams {
    /// Per-unit "bulk" price cutoff, in USD cents — the same preference as
    /// [`SummaryParams::bulk_max_cents`]. Absent = the default $1; clamped server-side.
    #[serde(default)]
    pub bulk_max_cents: Option<i64>,
}

impl SetsParams {
    /// The resolved bulk cutoff (in cents) to split each set tile's bulk subtotal at.
    pub(crate) fn bulk_threshold_cents(&self) -> i128 {
        resolve_bulk_threshold_cents(self.bulk_max_cents)
    }
}

/// How the collection list is ordered: either the collection-specific recency order
/// (the default) or one of the shared catalog card sorts, reused verbatim so the
/// collection grid can sort identically to the browse grids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CollectionSort {
    /// Most-recently added/updated first (by the holdings row's `updated_at`).
    Recent,
    /// Total copies held (regular + foil) first — a holdings-only sort with no catalog
    /// card equivalent (issue #228).
    Quantity,
    /// A card-column sort shared with the catalog card lists.
    Card(SortField),
}

/// SQL ordering expression for a holding's **total copies** (regular + foil) — the key
/// the `quantity` sort orders on. Both holdings tables (`collection_items`,
/// `wishlist_items`) name these columns identically and neither is a `cards` column, so
/// the bare names stay unambiguous under the list queries' card join (matching the other
/// `Expr::cust` sort expressions in [`super::sort`]). Both counts are `NOT NULL`, so the
/// sum is never NULL and needs no null handling.
pub(crate) fn copies_expr() -> SimpleExpr {
    Expr::cust("quantity + foil_quantity")
}

/// Which of a holding's two counters a copy-count filter reads (issue #677).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Finish {
    /// The regular + foil total — the same key the `quantity` sort orders on.
    #[default]
    Any,
    /// Regular (non-foil) copies only.
    Regular,
    /// Foil copies only.
    Foil,
}

impl Finish {
    /// Parse the `finish` query value case-insensitively; absent/blank is `Any`. Anything
    /// else is a 422, consistent with an unknown `sort`.
    pub(crate) fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            None | Some("") | Some("any") => Ok(Self::Any),
            Some("regular" | "nonfoil") => Ok(Self::Regular),
            Some("foil") => Ok(Self::Foil),
            Some(other) => Err(AppError::Validation(format!(
                "unknown finish '{other}' (expected 'any', 'regular' or 'foil')"
            ))),
        }
    }

    /// The SQL expression for the counter this finish reads. Like [`copies_expr`], the bare
    /// column names are holdings-only (no `cards` column is called `quantity`), so they
    /// stay unambiguous under the list queries' card join on either twin.
    fn counter_expr(self) -> SimpleExpr {
        match self {
            Self::Any => copies_expr(),
            Self::Regular => Expr::cust("quantity"),
            Self::Foil => Expr::cust("foil_quantity"),
        }
    }
}

/// A resolved copy-count filter for a holdings list (issue #677): the counter to read
/// and the inclusive bounds on it. Shared by the collection and wish-list twins — the
/// filter lands in [`HoldingsListQuery`] so the list pages, the grouped views and the
/// `.txt` exports of both twins narrow identically, and it is deliberately **not** a
/// search-grammar leaf: that compiler is shared with the public, CDN-cached catalog
/// search and must never learn per-user state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CopyFilter {
    pub finish: Finish,
    pub min: Option<i32>,
    pub max: Option<i32>,
}

impl CopyFilter {
    /// The effective floor: the requested `min`, raised to 1 when a single finish is
    /// selected (a card the user holds no foil of isn't "a foil they hold", whatever the
    /// bounds say). `0` means no floor at all.
    fn floor(&self) -> i32 {
        let requested = self.min.unwrap_or(0);
        match self.finish {
            Finish::Any => requested,
            Finish::Regular | Finish::Foil => requested.max(1),
        }
    }

    /// Whether the filter narrows anything at all — `None` on the wire for the default
    /// request, so an unfiltered list keeps its exact pre-#677 SQL.
    pub(crate) fn is_active(&self) -> bool {
        self.floor() > 0 || self.max.is_some()
    }

    /// The SQL condition, or `None` when the filter is inert.
    pub(crate) fn condition(&self) -> Option<Condition> {
        if !self.is_active() {
            return None;
        }
        let counter = self.finish.counter_expr();
        let mut condition = Condition::all();
        let floor = self.floor();
        if floor > 0 {
            condition = condition.add(counter.clone().gte(floor));
        }
        if let Some(max) = self.max {
            condition = condition.add(counter.lte(max));
        }
        Some(condition)
    }

    /// Narrow a twin's list query by this filter — the one place the copy-count condition
    /// is applied, shared by `collection_query` and `wishlist_query` (and so by every
    /// reader built on them: the pages, the grouped views, the exports).
    pub(crate) fn apply<Q: QueryFilter>(&self, query: Q) -> Q {
        match self.condition() {
            Some(condition) => query.filter(condition),
            None => query,
        }
    }
}

impl ListParams {
    /// Resolve the requested 1-based page and clamp the page size to `[1, MAX]`.
    pub(crate) fn page_and_size(&self) -> (u64, u64) {
        resolve_page(self.page, self.page_size, DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE)
    }

    /// The trimmed search query, or `None` when it's absent or blank.
    pub(crate) fn search(&self) -> Option<&str> {
        trim_query(self.q.as_deref())
    }

    /// The trimmed set-code scope, or `None` when it's absent or blank.
    pub(crate) fn set(&self) -> Option<&str> {
        trim_query(self.set.as_deref())
    }

    /// Whether to span the scoped set's whole group (the include-related view). Only
    /// meaningful alongside a `set` scope; the handler ignores it otherwise.
    pub(crate) fn include_related(&self) -> bool {
        self.include_related.unwrap_or(false)
    }

    /// Whether to keep only the cards leaving Standard.
    pub(crate) fn leaving_standard(&self) -> bool {
        self.leaving_standard.unwrap_or(false)
    }

    /// Every filter on *which cards* a holdings view shows, as one condition over the joined
    /// card: the search query (a malformed one is a 422) and `leaving_standard`. `None` when
    /// neither narrows. Read by the flat list / export resolver and by the grouped set views.
    pub(crate) fn card_condition(
        &self,
        game_meta: &Game,
        dialect: Dialect,
    ) -> Result<Option<Condition>, AppError> {
        let search = self
            .search()
            .map(|s| search_condition(game_meta, s, dialect))
            .transpose()?;
        let leaving = self
            .leaving_standard()
            .then(|| rotation::leaving_now_condition(dialect));
        Ok(match (search, leaving) {
            (Some(search), Some(leaving)) => Some(Condition::all().add(search).add(leaving)),
            (search, leaving) => search.or(leaving),
        })
    }

    /// The export shape from `?format=`, or a 422 when it names one we don't emit.
    /// Only the card-export endpoints call this; a stray `?format=` elsewhere is inert.
    pub(crate) fn export_format(&self) -> Result<CardExportFormat, AppError> {
        CardExportFormat::parse(self.format.as_deref())
    }

    /// Resolve the requested 1-based page and clamp the page size for the by-drop
    /// view, which paginates over drops (not cards) and so has its own smaller bounds.
    pub(crate) fn drop_page_and_size(&self) -> (u64, u64) {
        resolve_page(
            self.page,
            self.page_size,
            DEFAULT_DROP_PAGE_SIZE,
            MAX_DROP_PAGE_SIZE,
        )
    }

    /// Resolve the `min_copies`/`max_copies`/`finish` params into a validated
    /// [`CopyFilter`]. A negative bound, a ceiling below the floor, or an unknown finish
    /// is a 422 — consistent with a malformed `q` — rather than being silently ignored.
    pub(crate) fn copy_filter(&self) -> Result<CopyFilter, AppError> {
        let finish = Finish::parse(self.finish.as_deref())?;
        for (value, field) in [
            (self.min_copies, "min_copies"),
            (self.max_copies, "max_copies"),
        ] {
            if value.is_some_and(|n| n < 0) {
                return Err(AppError::Validation(format!(
                    "{field} must not be negative"
                )));
            }
        }
        if let (Some(min), Some(max)) = (self.min_copies, self.max_copies)
            && max < min
        {
            return Err(AppError::Validation(
                "max_copies must be at least min_copies".to_string(),
            ));
        }
        Ok(CopyFilter {
            finish,
            min: self.min_copies,
            max: self.max_copies,
        })
    }

    /// Resolve the `sort`/`dir` params into a validated `(sort, direction)`,
    /// defaulting to most-recently-updated. An unrecognised key/direction is a 422 —
    /// consistent with a malformed `q` — rather than being silently ignored.
    pub(crate) fn sort_spec(&self) -> Result<(CollectionSort, SortDir), AppError> {
        let (sort, default_dir) = match self
            .sort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            // The holdings lists' natural default (and its explicit key) is recency.
            None | Some("updated" | "recent") => (CollectionSort::Recent, SortDir::Desc),
            // Total copies held (regular + foil), most first — a holdings-only sort, so
            // it's intercepted here before the catalog card-field fallback (which would
            // reject it, `quantity` being no card column).
            Some("quantity" | "copies") => (CollectionSort::Quantity, SortDir::Desc),
            Some(value) => {
                let field = SortField::parse(value)?;
                (CollectionSort::Card(field), field.default_dir())
            }
        };
        let dir = match self.dir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => default_dir,
            Some(value) => SortDir::parse(value)?,
        };
        Ok((sort, dir))
    }
}

// ---------- Pure helpers ----------

/// Resolve the set-code scope for a holdings list: `None` (no scope, the whole
/// collection/wish list), a single-code slice (the per-set view), or — with
/// `include_related` — the scoped set's whole group (root + related sub-sets), resolved
/// through the shared [`load_group_set_codes`] seam the catalog set view also uses, so
/// both span identical sets. Only fetches the set list when a group actually needs
/// resolving.
pub(crate) async fn resolve_set_scope(
    state: &AppState,
    game: &str,
    set: Option<&str>,
    include_related: bool,
) -> Result<Option<Vec<String>>, AppError> {
    let Some(code) = set else { return Ok(None) };
    if !include_related {
        return Ok(Some(vec![code.to_string()]));
    }
    Ok(Some(load_group_set_codes(state, game, code).await?))
}

/// The resolved, entity-agnostic pieces of a holdings list request: the parsed search
/// condition, the resolved set scope, the copy-count filter, and the validated sort. Produced by
/// [`resolve_holdings_list`] so the list pages **and** the card exports of both twins
/// resolve a request identically — the export must stay the very query the grid ran,
/// and sharing the resolution makes that structural rather than a convention.
pub(crate) struct HoldingsListQuery {
    /// [`ListParams::card_condition`]: the search query and the rotation filter.
    pub search: Option<Condition>,
    pub set_codes: Option<Vec<String>>,
    /// The copy-count / finish filter (issue #677); inert (`CopyFilter::default()`) when
    /// the request names none.
    pub copies: CopyFilter,
    pub sort: CollectionSort,
    pub dir: SortDir,
}

/// Resolve a holdings list/export request's shared pieces: validate the sort and the
/// copy-count filter, parse the optional Scryfall-syntax query up front (so a malformed
/// one 422s before we touch the DB, mirroring the catalog card lists), and resolve the
/// optional set scope — a single
/// set, or with `include_related` the set's whole group (root + related sub-sets),
/// spanning exactly the sets the catalog does.
pub(crate) async fn resolve_holdings_list(
    state: &AppState,
    game_meta: &'static Game,
    game: &str,
    params: &ListParams,
) -> Result<HoldingsListQuery, AppError> {
    let (sort, dir) = params.sort_spec()?;
    let copies = params.copy_filter()?;
    let search = params.card_condition(game_meta, state.dialect())?;
    let set_codes = resolve_set_scope(state, game, params.set(), params.include_related()).await?;
    Ok(HoldingsListQuery {
        search,
        set_codes,
        copies,
        sort,
        dir,
    })
}

/// Narrow a holdings list query (the twins' own `collection_query`/`wishlist_query`
/// output, filters and sort untouched) to the three columns the card export drains —
/// `(card_id, quantity, foil_quantity)`, in that order, matching what
/// [`super::card_export::render_holdings_export`] decodes. Shared by the twins (which
/// pass their own columns) so the projection can't drift between them; the listing
/// query itself stays with each entity, per the module contract above.
pub(crate) fn narrow_export_statement<E, C>(
    query: SelectTwo<E, card::Entity>,
    card_id: C,
    quantity: C,
    foil_quantity: C,
) -> SelectStatement
where
    E: EntityTrait,
    C: ColumnTrait,
{
    query
        .select_only()
        .column(card_id)
        .column(quantity)
        .column(foil_quantity)
        .into_query()
}

/// Trim, drop blanks, and de-duplicate a batch of requested external card ids,
/// preserving first-seen order (so the `IN (...)` bind list has no repeats and a
/// sloppy client list is tolerated).
pub(crate) fn dedupe_ids(ids: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .filter(|s| seen.insert(s.clone()))
        .collect()
}

/// Validate one requested copy count: non-negative and at most
/// [`MAX_CARD_QUANTITY`], `422` otherwise. Shared by the collection and wish-list
/// `PUT` endpoints so both bound counts identically (and agree with the import
/// reconcile clamp, which uses the same constant).
pub(crate) fn validate_quantity(value: i32, field: &str) -> Result<i32, AppError> {
    if value < 0 {
        return Err(AppError::Validation(format!(
            "{field} must not be negative"
        )));
    }
    if value > MAX_CARD_QUANTITY {
        return Err(AppError::Validation(format!(
            "{field} must be at most {MAX_CARD_QUANTITY}"
        )));
    }
    Ok(value)
}

// ---------- Aggregation cores ----------

/// The card-side facts the summary/sets folds read, borrowed from whichever row
/// representation the caller fetched (a wide join tuple or a narrow projection).
pub(crate) struct CardSummaryFacts<'a> {
    pub set_code: &'a str,
    pub set_name: &'a str,
    pub price_usd: Option<&'a str>,
    pub price_usd_foil: Option<&'a str>,
    pub print: PrintAttrs<'a>,
}

/// A row the summary/sets folds can aggregate: the holding's counts plus the joined
/// card's fold-relevant facts (`None` = the card row vanished in a catalog re-import
/// — skipped for all stats, matching the list reads). Implemented for the wide
/// `(H, Option<card::Model>)` join tuples (decks, drop/subtype pages, tests) **and**
/// the narrow [`HoldingSummaryRow`] projection the summary/sets endpoints fetch
/// (issue #413), so the fold logic itself stays single-copy.
pub(crate) trait SummaryRow {
    fn quantity(&self) -> i32;
    fn foil_quantity(&self) -> i32;
    fn card_facts(&self) -> Option<CardSummaryFacts<'_>>;
}

/// A reference to a row is a row, so a caller that needs to summarise *part* of a fetched
/// set can partition it into `Vec<&Row>` and fold each side without cloning the rows —
/// what the deck detail does to split its cards on the maybeboard line (issue #570).
impl<R: SummaryRow + ?Sized> SummaryRow for &R {
    fn quantity(&self) -> i32 {
        (**self).quantity()
    }

    fn foil_quantity(&self) -> i32 {
        (**self).foil_quantity()
    }

    fn card_facts(&self) -> Option<CardSummaryFacts<'_>> {
        (**self).card_facts()
    }
}

impl<H: HoldingCounts> SummaryRow for (H, Option<card::Model>) {
    fn quantity(&self) -> i32 {
        self.0.quantity()
    }

    fn foil_quantity(&self) -> i32 {
        self.0.foil_quantity()
    }

    fn card_facts(&self) -> Option<CardSummaryFacts<'_>> {
        self.1.as_ref().map(|card| CardSummaryFacts {
            set_code: &card.set_code,
            set_name: &card.set_name,
            price_usd: card.price_usd.as_deref(),
            price_usd_foil: card.price_usd_foil.as_deref(),
            print: PrintAttrs::from(card),
        })
    }
}

/// One narrowly-projected holdings ⋈ cards row for the summary/sets folds: the
/// holding's counts plus **only** the card columns the folds read, instead of the
/// wide 60+-column card row. The landing endpoints re-fetch the user's whole
/// collection on every mount / edit / refocus, so on a large collection the
/// projection is the bulk of the transfer saved (issue #413).
///
/// Every card column is `Option` because the LEFT JOIN yields NULLs when the card
/// row is gone (a catalog re-import); `set_code` (NOT NULL on `cards`) is the
/// row-present sentinel the fold's skip rule keys on.
#[derive(FromQueryResult)]
pub(crate) struct HoldingSummaryRow {
    quantity: i32,
    foil_quantity: i32,
    set_code: Option<String>,
    set_name: Option<String>,
    price_usd: Option<String>,
    price_usd_foil: Option<String>,
    collector_number: Option<String>,
    frame_effects: Option<String>,
    border_color: Option<String>,
    full_art: Option<bool>,
}

impl SummaryRow for HoldingSummaryRow {
    fn quantity(&self) -> i32 {
        self.quantity
    }

    fn foil_quantity(&self) -> i32 {
        self.foil_quantity
    }

    fn card_facts(&self) -> Option<CardSummaryFacts<'_>> {
        let set_code = self.set_code.as_deref()?;
        Some(CardSummaryFacts {
            set_code,
            set_name: self.set_name.as_deref().unwrap_or(""),
            price_usd: self.price_usd.as_deref(),
            price_usd_foil: self.price_usd_foil.as_deref(),
            print: PrintAttrs {
                set_code,
                collector_number: self.collector_number.as_deref().unwrap_or(""),
                frame_effects: self.frame_effects.as_deref(),
                border_color: self.border_color.as_deref(),
                full_art: self.full_art,
            },
        })
    }
}

/// Apply the summary/sets narrow projection to a holdings ⋈ cards join, selecting
/// only [`HoldingSummaryRow`]'s columns. Shared by the collection/wishlist twins
/// (which pass their own count columns) so the projection can't drift between them;
/// the join + per-user filters stay with each entity's query, per the module
/// contract above.
pub(crate) fn narrow_summary_rows<E: EntityTrait, C: ColumnTrait>(
    query: Select<E>,
    quantity: C,
    foil_quantity: C,
) -> Selector<SelectModel<HoldingSummaryRow>> {
    select_summary_columns(query, quantity, foil_quantity).into_model::<HoldingSummaryRow>()
}

/// The column list behind [`narrow_summary_rows`], as a still-open `Select` so a wider
/// projection can stack its own columns on top: the breakdown's
/// [`super::breakdown::narrow_breakdown_rows`] nests a [`HoldingSummaryRow`] and adds
/// the facet columns, and this is what keeps the two projections from drifting.
pub(crate) fn select_summary_columns<E: EntityTrait, C: ColumnTrait>(
    query: Select<E>,
    quantity: C,
    foil_quantity: C,
) -> Select<E> {
    query
        .select_only()
        .column_as(quantity, "quantity")
        .column_as(foil_quantity, "foil_quantity")
        .column_as(card::Column::SetCode, "set_code")
        .column_as(card::Column::SetName, "set_name")
        .column_as(card::Column::PriceUsd, "price_usd")
        .column_as(card::Column::PriceUsdFoil, "price_usd_foil")
        .column_as(card::Column::CollectorNumber, "collector_number")
        .column_as(card::Column::FrameEffects, "frame_effects")
        .column_as(card::Column::BorderColor, "border_color")
        .column_as(card::Column::FullArt, "full_art")
}

/// Fold already-fetched holdings rows (each left-joined to its card) into the
/// aggregate summary stats: distinct cards, total copies, and the estimated USD
/// value/bulk split. A row whose card is gone (the card row vanished in a catalog
/// re-import) is skipped for **all** stats — matching the list reads. Prices are
/// aggregated in Rust, never trusting the stored decimal strings to SQL arithmetic.
/// Pure (the entity-specific query stays with each caller) so both features and their
/// tests share the one aggregation.
pub(crate) fn summarize_holdings<R: SummaryRow>(
    rows: &[R],
    bulk_threshold_cents: i128,
) -> CollectionSummary {
    let mut unique_cards: i64 = 0;
    let mut total_cards: i64 = 0;
    let mut valuation = Valuation::new(bulk_threshold_cents);
    for row in rows {
        let Some(card) = row.card_facts() else {
            continue;
        };
        unique_cards += 1;
        total_cards += i64::from(row.quantity()) + i64::from(row.foil_quantity());
        valuation.add(
            card.price_usd,
            row.quantity(),
            card.price_usd_foil,
            row.foil_quantity(),
        );
    }

    CollectionSummary {
        unique_cards,
        total_cards,
        total_value_usd: valuation.total_usd(),
        bulk_value_usd: valuation.bulk_usd(),
    }
}

/// Per-set running totals while aggregating a user's holdings into set tiles.
#[derive(Default)]
struct SetAgg {
    /// The card's own `set_name`, used only if `card_sets` has no row for the set.
    fallback_name: String,
    /// Distinct owned cards (one per holding row).
    owned_cards: i64,
    /// Total owned copies (regular + foil).
    owned_copies: i64,
    /// Estimated USD value of the set's owned cards (regular at `usd`, foil at
    /// `usd_foil`); its `any_priced` flag reports `null` for an all-unpriced set
    /// rather than `$0.00`, matching the summary.
    valuation: Valuation,
    /// Whether any owned card in the set has a special treatment — so the tile can offer
    /// the by-sub-type view. Derived from the owned cards already in hand (no query).
    has_subtypes: bool,
}

/// Aggregate owned holdings into per-set tiles: count distinct owned cards + total
/// copies + estimated value per `set_code`, dress each with the game's set metadata
/// (falling back to the card's own `set_name` when the set row is missing), and order
/// newest set first (undated last), tie-broken by code for deterministic output. Pure so
/// it can be unit-tested without a DB. Holdings whose card row is gone are skipped.
///
/// `folded` is the catalog-listing fold's per-set row count
/// ([`crate::scryfall::FoldedSetCounts`]): the tile's `card_count` is the *completion
/// denominator*, so it must be the number of cards the set's grid actually shows, adjusted
/// through the same seam the catalog's own set reads use.
pub(crate) fn build_collection_sets<R: SummaryRow>(
    game: &str,
    rows: Vec<R>,
    sets: Vec<card_set::Model>,
    folded: &crate::scryfall::FoldedSetCounts,
    bulk_threshold_cents: i128,
) -> Vec<CollectionSet> {
    let mut agg: HashMap<String, SetAgg> = HashMap::new();
    for row in rows {
        let Some(card) = row.card_facts() else {
            continue;
        };
        let is_special = crate::scryfall::subtypes::is_special_attrs(game, card.print);
        // Each set's running valuation splits its bulk subtotal at the request's chosen
        // cutoff (default $1), matching the summary header's figure.
        let entry = agg
            .entry(card.set_code.to_owned())
            .or_insert_with(|| SetAgg {
                fallback_name: card.set_name.to_owned(),
                valuation: Valuation::new(bulk_threshold_cents),
                ..SetAgg::default()
            });
        entry.has_subtypes |= is_special;
        entry.owned_cards += 1;
        entry.owned_copies += i64::from(row.quantity()) + i64::from(row.foil_quantity());
        entry.valuation.add(
            card.price_usd,
            row.quantity(),
            card.price_usd_foil,
            row.foil_quantity(),
        );
    }

    let meta: HashMap<String, card_set::Model> =
        sets.into_iter().map(|s| (s.code.clone(), s)).collect();

    let mut out: Vec<CollectionSet> = agg
        .into_iter()
        .map(|(code, agg)| {
            let SetAgg {
                fallback_name,
                owned_cards,
                owned_copies,
                valuation,
                has_subtypes,
            } = agg;
            // Dress the tile with the game's set metadata; a set present in a holding but
            // absent from card_sets (e.g. metadata not yet synced) degrades to a bare tile
            // using the card's own set name. The owned stats are identical either way, so
            // both cases build one `CollectionSet` (no duplicated arm).
            let m = meta.get(&code);
            CollectionSet {
                name: m.map_or(fallback_name, |m| m.name.clone()),
                set_type: m.and_then(|m| m.set_type.clone()),
                released_at: m.and_then(|m| m.released_at.clone()),
                card_count: m.map_or(0, |m| folded.adjust(&code, m.card_count)),
                icon_svg_uri: m.and_then(|m| m.icon_svg_uri.clone()),
                parent_set_code: m.and_then(|m| m.parent_set_code.clone()),
                has_drops: crate::scryfall::drops::has_drops(game, &code),
                drop_noun: crate::scryfall::drops::section_noun(game, &code).map(str::to_string),
                has_subtypes,
                owned_cards,
                owned_copies,
                owned_value_usd: valuation.total_usd(),
                owned_bulk_value_usd: valuation.bulk_usd(),
                code,
            }
        })
        .collect();

    // Newest release first; `None` (undated) sorts last since `None < Some`. Ties by
    // code for a stable, deterministic order.
    out.sort_by(|a, b| {
        b.released_at
            .cmp(&a.released_at)
            .then_with(|| a.code.cmp(&b.code))
    });
    out
}

/// Shape already-fetched holdings rows (each left-joined to its card) into a by-drop
/// page: group the owned/wanted cards into Secret Lair drops, then paginate over drops.
/// A holding whose card row is gone (a catalog re-import) left-joins to `None` — skip it,
/// exactly as the list/summary reads do. Entity-agnostic over [`HoldingCounts`] so the
/// collection and wish list share the identical post-fetch shaping; only the SeaORM query
/// stays with each caller.
pub(crate) fn holding_drop_page<H: HoldingCounts>(
    table: &DropTable,
    rows: Vec<(H, Option<card::Model>)>,
    page: u64,
    page_size: u64,
) -> Page<CollectionDropGroup> {
    let pairs: Vec<(H, card::Model)> = rows
        .into_iter()
        .filter_map(|(item, card)| card.map(|c| (item, c)))
        .collect();

    let buckets = group_into_drops(table, pairs, |(_, card)| card.collector_number.as_str());

    paginate_buckets(buckets, page, page_size, |bucket| CollectionDropGroup {
        slug: bucket.slug,
        title: bucket.title,
        card_count: bucket.cards.len(),
        cards: bucket
            .cards
            .into_iter()
            .map(|(item, card)| CollectionEntry {
                card: CardResponse::from(card),
                quantity: item.quantity(),
                foil_quantity: item.foil_quantity(),
            })
            .collect(),
    })
}

/// Shape already-fetched holdings rows (each left-joined to its card) into a by-sub-type
/// page: group the owned/wanted cards by card treatment, then paginate over sub-types.
/// A holding whose card row is gone (a catalog re-import) left-joins to `None` — skip it,
/// exactly as the list/summary reads do. Entity-agnostic over [`HoldingCounts`] so the
/// collection and wish list share the identical post-fetch shaping; only the SeaORM query
/// stays with each caller.
pub(crate) fn holding_subtype_page<H: HoldingCounts>(
    rows: Vec<(H, Option<card::Model>)>,
    page: u64,
    page_size: u64,
) -> Page<CollectionSubtypeGroup> {
    let pairs: Vec<(H, card::Model)> = rows
        .into_iter()
        .filter_map(|(item, card)| card.map(|c| (item, c)))
        .collect();

    let buckets = group_into_subtypes(pairs, |(_, card)| card);

    paginate_buckets(buckets, page, page_size, |bucket| CollectionSubtypeGroup {
        slug: bucket.slug,
        title: bucket.title,
        card_count: bucket.cards.len(),
        cards: bucket
            .cards
            .into_iter()
            .map(|(item, card)| CollectionEntry {
                card: CardResponse::from(card),
                quantity: item.quantity(),
                foil_quantity: item.foil_quantity(),
            })
            .collect(),
    })
}
