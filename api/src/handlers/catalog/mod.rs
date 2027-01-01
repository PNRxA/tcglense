//! Public, game-agnostic card-catalog endpoints.
//!
//! All routes are unauthenticated reads of card data, namespaced by `game`
//! (`/api/games/{game}/...`) so every supported TCG shares one URL shape and one
//! set of handlers. The image route is a lazy caching proxy (see
//! [`crate::catalog::images`]).
//!
//! The handlers are split across submodules by concern — [`status`] (game list +
//! import status), [`sets`] (sets, set cards, by-drop), [`cards`] (card lists +
//! detail + other printings), [`prices`] (price history), [`releases`] (the release
//! calendar), [`set_stats`] (one set's statistics), [`trends`] (the catalog-wide market trends), and [`image`] (the image proxy) — with the shared query params and card
//! helpers kept here.

use std::collections::HashMap;

use sea_orm::{
    ColumnTrait, Condition, EntityTrait, IdenStatic, Order, QueryFilter, QueryOrder, QuerySelect,
    QueryTrait, Select,
    sea_query::{Expr, Func, NullOrdering, SimpleExpr},
};
use serde::Deserialize;

use crate::catalog::Game;
use crate::catalog::images::ImageError;
use crate::db::Dialect;
use crate::entities::card;
use crate::entities::prelude::Card;
use crate::error::AppError;
use crate::handlers::shared::{
    CardExportFormat, DEFAULT_DROP_PAGE_SIZE, DEFAULT_PAGE_SIZE, MAX_DROP_PAGE_SIZE, MAX_PAGE_SIZE,
    SortDir, SortField, WordSets, every_word_in_name_or_set_with, leading_words_rank, resolve_page,
    search_condition, term_names_a_set, trim_query,
};
use crate::scryfall::search::{cust_vals, escape_like, indexed_text_expr};

/// Visible to the crate root so [`crate::state::AppState`] can hold the almanac memo.
pub(crate) mod almanac;
mod art_tags;
/// Visible to the crate root so [`crate::state::AppState`] can hold the artist-stats memo.
pub(crate) mod artist_stats;
mod boosters;
mod cards;
mod combos;
// `pub(crate)` for `state.rs`'s memo handle, like `trends` below.
pub(crate) mod commander_stats;
mod export;
mod image;
mod keywords;
mod oracle_tags;
mod prices;
/// Visible to the crate root so [`crate::state::AppState`] can hold the memo handle.
pub(crate) mod product_index_cache;
mod products;
mod releases;
/// Visible to the crate root so [`crate::state::AppState`] can hold the reprint-stats memo.
pub(crate) mod reprints;
mod rules;
mod rulings;
mod scan;
mod set_stats;
mod sets;
mod status;
mod tags;
/// Visible to the crate root so [`crate::state::AppState`] can hold the market-trends memo.
pub(crate) mod trends;

#[cfg(test)]
pub(crate) mod card_page_tests;
#[cfg(test)]
pub(crate) mod rewrite_equivalence_tests;
#[cfg(test)]
mod tests;

pub(crate) use art_tags::{ArtTagEntry, search_art_tags};
pub use art_tags::{card_art_tags, list_art_tags};
pub use artist_stats::{__path_artist_stats, artist_stats};
pub use boosters::{open_product, product_ev};
#[cfg(test)]
pub(crate) use cards::MAX_PREVIEW_ROWS;
pub use cards::{card_names, card_prints, get_card, list_cards, preview_cards};
pub(crate) use cards::{filter_cards, other_printings_page, search_cards};
pub use combos::card_combos;
pub use commander_stats::commander_stats;
pub use export::{export_cards, export_set_cards};
pub use image::card_image;
pub(crate) use image::{
    CardFaceImage, card_art_crop, card_art_image, card_face_image, fetch_card_face_image,
};
pub use keywords::list_keywords;
// The oracle-tag cores (issue #760) for in-process callers — the MCP tools' twins of
// `search_art_tags` / `card_art_tag_list`; unused by the REST side itself.
pub(crate) use oracle_tags::{OracleTagEntry, card_oracle_tag_list, search_oracle_tags};
pub use oracle_tags::{card_oracle_tags, list_oracle_tags};
pub use prices::card_prices;
pub(crate) use products::search_products;
// The sealed-product cores the MCP `search_products` / `get_product` tools share with the
// REST handlers, plus the param structs an in-process caller builds.
pub(crate) use products::{
    ProductCardSectionsParams, ProductCardsParams, ProductListParams, product_card_section_list,
    product_cards_page, product_components, product_page,
};
pub use products::{
    card_sealed, get_product, list_products, product_card_sections, product_cards,
    product_containers, product_contents, product_facets, product_image, product_prices,
};
// The card-detail, set and sealed-analysis cores the MCP `get_card`, `list_sets`, `get_set`
// and `get_product_analysis` tools share with the REST handlers.
pub(crate) use art_tags::card_art_tag_list;
pub(crate) use boosters::{
    MAX_CARDS_PER_OPENING, MAX_PACKS_PER_OPENING, OpeningPool, PackCardOdds,
    product_expected_value, product_opening, product_opening_pool,
};
pub(crate) use cards::card_detail;
pub(crate) use combos::card_combo_list;
pub(crate) use prices::card_price_history;
pub(crate) use products::{card_sealed_refs, product_container_list, product_price_history};
// A product's guaranteed contents, for the binder product import.
pub(crate) use products::cached_product_card_index;
pub use releases::list_releases;
pub(crate) use releases::{
    ReleaseCalendarResponse, ReleaseParams, SecretLairDropReleaseResponse, SetReleaseResponse,
    release_calendar,
};
pub use reprints::reprint_stats;
pub use rules::{get_rule, list_rules};
pub(crate) use rulings::card_ruling_list;
pub use rulings::card_rulings;
pub use scan::scan_cards;
pub use set_stats::set_stats;
pub(crate) use sets::search_sets;
pub use sets::{
    SetResponse, get_set, list_set_cards, list_set_drops, list_set_subtypes, list_sets, set_icon,
};
pub(crate) use sets::{dress_sets_in, set_detail, set_drop_page, set_rows, set_subtype_page};
pub use status::{ingest_status, list_games};
pub use trends::market_trends;

// The catalog almanac's three handlers (`almanac`).
pub use almanac::{almanac_color_pie, almanac_function_tags, almanac_records, almanac_timeline};

// The catalog-info cores the MCP `get_catalog_info` tool shares with the REST handlers:
// the card-data import status and the sealed-product type vocabulary.
pub(crate) use products::product_types;
pub(crate) use status::ingest_status_for;

// The `#[utoipa::path]`-generated route metadata structs, re-exported alongside the
// handlers they document so `crate::openapi::ApiDoc`'s `paths(...)` list can name them
// at `crate::handlers::catalog::__path_<fn>` (utoipa rewrites each handler path to its
// sibling `__path_` struct, which lives in the private submodule where the handler is
// defined). See `crate::openapi`.
pub use almanac::{
    __path_almanac_color_pie, __path_almanac_function_tags, __path_almanac_records,
    __path_almanac_timeline,
};
pub use art_tags::{__path_card_art_tags, __path_list_art_tags};
pub use boosters::{__path_open_product, __path_product_ev};
pub use cards::{
    __path_card_names, __path_card_prints, __path_get_card, __path_list_cards, __path_preview_cards,
};
pub use combos::__path_card_combos;
pub use commander_stats::__path_commander_stats;
pub use export::{__path_export_cards, __path_export_set_cards};
pub use keywords::__path_list_keywords;
pub use oracle_tags::{__path_card_oracle_tags, __path_list_oracle_tags};
pub use prices::__path_card_prices;
pub use products::{
    __path_card_sealed, __path_get_product, __path_list_products, __path_product_card_sections,
    __path_product_cards, __path_product_containers, __path_product_contents,
    __path_product_facets, __path_product_prices,
};
pub use releases::__path_list_releases;
pub use reprints::__path_reprint_stats;
pub use rules::{__path_get_rule, __path_list_rules};
pub use rulings::__path_card_rulings;
pub use scan::__path_scan_cards;
pub use set_stats::__path_set_stats;
pub use sets::{
    __path_get_set, __path_list_set_cards, __path_list_set_drops, __path_list_set_subtypes,
    __path_list_sets,
};
pub use status::{__path_ingest_status, __path_list_games};
pub use trends::__path_market_trends;

/// 30 days, `immutable` — a deliberate trade-off, not a claim that card art never changes.
/// The origin store refreshes an image when Scryfall's image version moves, but the public
/// image URL carries no version, so a browser or CDN already holding the old image keeps it
/// for up to 30 days; closing that needs a version on the public URL (a wire change). See
/// `docs/tradeoffs.md` §Images & assets.
const IMAGE_CACHE_CONTROL: &str = "public, max-age=2592000, immutable";

/// Map an image-cache error to the right HTTP response for the two image proxies
/// (card art and sealed-product images), logging at a level that matches the cause.
///
/// - [`ImageError::Unavailable`] — the provider says this asset has no image (a
///   definitive `4xx`, e.g. the TCGplayer CDN `403`ing a product with no art). A **404**,
///   logged here only at debug: the frontend already falls back to a placeholder, and the
///   miss is negatively cached (see [`crate::catalog::images`]) so it isn't re-fetched or
///   re-logged on the next view — the fix for the 500-per-view log spam of issue #214. The
///   diagnostic line (URL, status, `server` / edge headers, a body snippet) is emitted once
///   per actual provider request by the image cache itself: **warn** for a Scryfall host or
///   an unusual status, debug for TCGplayer's routine `403`/`404`.
/// - [`ImageError::Http`] — a transient upstream fetch failure (`5xx` / rate-limit /
///   network). A **502** at warn, with the full cause chain, the upstream host and status,
///   and reqwest's timeout/connect/body/decode/request classification; not cached, so it's
///   retried next request.
/// - [`ImageError::Io`] — our own cache disk write failed. A **500** at error.
///
/// `subject` (`"product"` / `"card"`) and `id` name the asset in the log line.
pub(super) fn image_error_response(err: ImageError, subject: &str, id: &str) -> AppError {
    match err {
        ImageError::Unavailable(status) => {
            tracing::debug!(subject = %subject, id = %id, status = %status, "image unavailable upstream");
            AppError::NotFound("no image available".to_string())
        }
        ImageError::Http(source) => {
            tracing::warn!(
                subject = %subject,
                id = %id,
                host = source.url().and_then(|u| u.host_str()).unwrap_or("-"),
                status = source.status().map(|s| s.as_u16()),
                timeout = source.is_timeout(),
                connect = source.is_connect(),
                body = source.is_body(),
                decode = source.is_decode(),
                request = source.is_request(),
                error = %crate::error::error_chain(&source),
                "image upstream fetch failed"
            );
            AppError::BadGateway("image temporarily unavailable".to_string())
        }
        ImageError::Io(source) => {
            tracing::error!(subject = %subject, id = %id, error = %source, "image cache io error");
            AppError::Internal(format!("image cache error: {source}"))
        }
    }
}

// ---------- Query params ----------

#[derive(Debug, Default, Deserialize)]
pub struct ListParams {
    pub page: Option<u64>,
    pub page_size: Option<u64>,
    #[serde(default)]
    pub q: Option<String>,
    /// Set-cards only: when `true`, span the set's whole group (its top-level
    /// root plus every related sub-set) instead of just the one set. Ignored by
    /// the all-cards endpoint.
    #[serde(default)]
    pub include_related: Option<bool>,
    /// Sort key (`number`/`name`/`rarity`/`released`/`cmc`/`price`). Absent =
    /// the endpoint's natural default. Unknown values are a 422.
    #[serde(default)]
    pub sort: Option<String>,
    /// Sort direction (`asc`/`desc`). Absent = the sort field's natural
    /// direction. Unknown values are a 422.
    #[serde(default)]
    pub dir: Option<String>,
    /// All-cards endpoint only: filter to the printings whose name matches this
    /// **exactly** (bound as a parameter, so any punctuation/quotes are literal).
    /// Powers the collection quick-add's "pick a printing of this name" step; a
    /// blank/absent value is ignored. Not honoured by the set-cards endpoint.
    #[serde(default)]
    pub name: Option<String>,
    /// By-drop endpoint only: narrow the *drops* to those whose curated Secret Lair
    /// title contains this text (case-insensitive), applied after grouping and before
    /// drop pagination. Powers the by-drop view's "filter drops by name" box; a
    /// blank/absent value is ignored. Orthogonal to `q`, which narrows the cards
    /// within each drop — the two filters compose.
    #[serde(default)]
    pub drop: Option<String>,
    /// Export endpoints only: which plain-text shape to produce (`text`, the
    /// default, or `names`). Ignored by every listing endpoint — they answer JSON.
    #[serde(default)]
    pub format: Option<String>,
    /// Preview endpoint only (`/cards/preview`): how many rows to return, clamped by
    /// the handler. Ignored by the paginated listings, which take `page`/`page_size`.
    #[serde(default)]
    pub limit: Option<u64>,
}

impl ListParams {
    fn page_and_size(&self) -> (u64, u64) {
        resolve_page(self.page, self.page_size, DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE)
    }

    /// Page + page size for the by-drop listing, which paginates over drops
    /// (not cards) and so has its own smaller bounds.
    fn drop_page_and_size(&self) -> (u64, u64) {
        resolve_page(
            self.page,
            self.page_size,
            DEFAULT_DROP_PAGE_SIZE,
            MAX_DROP_PAGE_SIZE,
        )
    }

    fn search(&self) -> Option<&str> {
        trim_query(self.q.as_deref())
    }

    /// The trimmed exact-name filter, or `None` when absent/blank.
    fn exact_name(&self) -> Option<&str> {
        trim_query(self.name.as_deref())
    }

    /// The trimmed drop-title filter for the by-drop view, or `None` when absent/blank.
    fn drop_title_filter(&self) -> Option<&str> {
        trim_query(self.drop.as_deref())
    }

    /// The export shape from `?format=`, or a 422 when it names one we don't emit.
    /// Only the export endpoints call this; a stray `?format=` elsewhere is inert.
    fn export_format(&self) -> Result<CardExportFormat, AppError> {
        CardExportFormat::parse(self.format.as_deref())
    }

    /// Resolve the `(field, direction)` sort from the URL `sort`/`dir` params, an
    /// in-query `order:`/`direction:` directive, and the endpoint default, in that
    /// precedence order (URL param > in-query directive > default). An unrecognised
    /// value is a 422, consistent with a malformed `q` rather than silently ignored.
    fn sort_spec_with(
        &self,
        default: SortField,
        q_order: Option<SortField>,
        q_dir: Option<SortDir>,
    ) -> Result<(SortField, SortDir), AppError> {
        let field = match self
            .sort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(value) => SortField::parse(value)?,
            None => q_order.unwrap_or(default),
        };
        let dir = match self.dir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(value) => SortDir::parse(value)?,
            None => q_dir.unwrap_or(field.default_dir()),
        };
        Ok((field, dir))
    }
}

#[derive(Debug, Deserialize)]
pub struct ImageParams {
    pub size: Option<String>,
    pub face: Option<usize>,
}

/// Query params for the suggestion-style reads — the card-name autocomplete and the
/// universal search (`handlers::search`): a text to match and a cap on the answer.
#[derive(Debug, Deserialize)]
pub struct NameSuggestParams {
    /// The text to match names against (case-insensitively). Absent/blank yields an empty
    /// result — there's nothing to suggest yet.
    #[serde(default)]
    pub q: Option<String>,
    /// How many suggestions to return, clamped to each endpoint's own `[1, max]`. Absent =
    /// that endpoint's default.
    #[serde(default)]
    pub limit: Option<u64>,
}

// ---------- Shared card helpers ----------

/// The base query **every public card listing** starts from: the game's cards, minus the
/// foil-★ variants folded onto their nonfoil base.
///
/// Some printings are two Scryfall objects — a nonfoil `1587` and a foil `1587★` sharing one
/// gameplay identity — and [`crate::scryfall::enrich_foil_variant_prices`] already copies the
/// star's foil price onto the base, so listing both puts two near-identical tiles in the grid
/// where one card exists (the "Hatsune Miku: Sakura Superstar" drop showed six such pairs).
/// The fold is the catalog-side twin of the one the collection has always done
/// (`collection_import::consolidate`), and it is deliberately a **presentation** fold: the star
/// row stays in `cards`, so its Scryfall id keeps resolving on the card detail route, in
/// holdings/deck/alert links, and in provider imports.
///
/// Which stars qualify is decided once per sync tick by
/// [`crate::scryfall::refresh_foil_variant_folds`] and persisted on `cards.folded_onto_id`, so
/// this is one indexed `IS NULL` test rather than a per-row re-derivation of the pairing rule.
/// It is **narrower than the pairing rule the price enrichment uses**: a star that differs from
/// its base in anything a visitor can see or search on — border colour, watermark, art, frame,
/// flavour text, a non-foil promo type — keeps its own tile, as do an orphan `…★` promo, an
/// etched star, and a star whose base is itself foilable.
///
/// Every card grid must build from here rather than a bare `Card::find()`, or that surface
/// starts showing the duplicate again: the all-cards search, a set's cards, the by-drop and
/// by-sub-type groupings, the `.txt` exports built from those same builders, and a card's
/// other printings. Deliberately **not** applied to:
///
/// - **Anything that resolves a card by id**, which is what keeps this a presentation fold —
///   [`crate::handlers::shared::load_card`] (card detail, prices, image, rulings, art and
///   oracle tags, holdings GET/PUT, deck-card writes, alert creation), the holdings listings'
///   joins, and the life counter's commander lookups. A star's Scryfall id is live in URLs,
///   bookmarks, API-key clients and existing rows, and must keep resolving.
/// - **Sealed-product contents** — a product's membership rows name the foil printing in its
///   own right, with its own `foil` flag, so folding there would lose real information.
/// - **The name autocomplete** — it returns distinct *names*, which a star never adds to.
/// - **The scanner's fingerprint index** — a photographed foil legitimately matches the star.
/// - **The sitemap** — the star's detail page still exists and is still worth indexing (and
///   its chunking is a keyset walk over `cards.id`, so filtering would renumber every chunk).
///
/// Two more halves live elsewhere: a drop whose snapshot entry names only the star still claims
/// its base ([`crate::scryfall::drops::DropTable::drop_for`]), and every published set
/// `card_count` is reduced by what the fold hid — the set list ([`sets::list_sets`]), one set's
/// own read ([`sets::get_set`]) and the collection/wish-list tiles
/// ([`crate::handlers::shared::build_collection_sets`]), all through
/// [`crate::scryfall::FoldedSetCounts`] — so neither the grouping nor any header disagrees with
/// the grid.
pub(crate) fn catalog_cards(game: &str) -> Select<card::Entity> {
    Card::find()
        .filter(card::Column::Game.eq(game))
        .filter(crate::scryfall::not_folded_foil_variant())
}

/// Query a card's **other** printings: same game and `oracle_id`, excluding the
/// card itself (`exclude_id`). Ordered newest printing first (released date desc,
/// nulls last), then set code and collector number, with a stable `id` tiebreaker
/// so the order is deterministic. `oracle_id` is the gameplay-identity key shared
/// across all printings of a card.
///
/// Capped at `MAX_PAGE_SIZE` results: a handful of cards (e.g. basic lands) share
/// one `oracle_id` across hundreds-to-thousands of printings, and this is a "see
/// also" aid rather than an exhaustive listing, so it returns at most the newest
/// `MAX_PAGE_SIZE` rather than an unbounded response. Built on [`catalog_cards`], so a
/// folded foil-★ variant isn't offered as a separate printing of its own base.
fn prints_query(game: &str, oracle_id: &str, exclude_id: i32) -> Select<card::Entity> {
    all_prints_query(game, oracle_id, exclude_id).limit(MAX_PAGE_SIZE)
}

/// [`prints_query`] without its cap: every other printing, in the same order. The MCP
/// `list_printings` tool pages it ([`cards::other_printings_page`]) so a card with more
/// printings than one `/prints` answer holds is still listable in full, a page at a time.
fn all_prints_query(game: &str, oracle_id: &str, exclude_id: i32) -> Select<card::Entity> {
    catalog_cards(game)
        .filter(card::Column::OracleId.eq(oracle_id))
        .filter(card::Column::Id.ne(exclude_id))
        .order_by_with_nulls(card::Column::ReleasedAt, Order::Desc, NullOrdering::Last)
        .order_by_asc(card::Column::SetCode)
        .order_by_with_nulls(
            card::Column::CollectorNumberInt,
            Order::Asc,
            NullOrdering::Last,
        )
        .order_by_asc(card::Column::CollectorNumber)
        .order_by_asc(card::Column::Id)
}

/// Query the game's **distinct** card names whose name contains `term`
/// (case-insensitively), capped at `limit`. Names that *start* with `term` are
/// ordered first, then alphabetically. `term`'s LIKE metacharacters are escaped so
/// they match literally. Selects the `name` column only, so callers finish with
/// `.into_tuple::<String>()`. Powers the collection quick-add autocomplete.
///
/// Portable across SQLite and Postgres: distinct names come from `GROUP BY name`
/// (Postgres rejects `ORDER BY <expr>` alongside `SELECT DISTINCT` when the expr
/// isn't in the select list); case-folding is LOWER-both (`to_ascii_lowercase`
/// matches SQLite's ASCII `LOWER()` → byte-identical results); and the
/// starts-with-first rank is `MAX(CASE … THEN 1 ELSE 0 END)` (an integer, so it
/// works on Postgres, which has no `max(boolean)`). All name-group rows share the
/// rank, so `MAX` equals the rank and the ordering matches the old DISTINCT form.
///
/// The LIKE sides compile to `LOWER(COALESCE(name, ''))` — the **exact** expression
/// `m..027`'s `idx_cards_name_trgm` trigram index is built on (with the `''` inline,
/// not bound, so the Postgres planner can match the expression index) — turning the
/// per-keystroke full scan of the wide `cards` table into a trgm bitmap scan for
/// terms of ≥ 3 chars (shorter needles deliberately keep the seq scan; see `m..027`).
/// `name` is `NOT NULL`, so the `COALESCE` is an identity and the SQLite result set
/// is byte-identical to the previous bare-`LOWER(name)` form.
fn name_suggestions_query(
    game: &str,
    term: &str,
    limit: u64,
    dialect: Dialect,
) -> Select<card::Entity> {
    let escaped = escape_like(term).to_ascii_lowercase();
    let name_like = |pattern: String| indexed_name_like(dialect, pattern);

    let contains = name_like(format!("%{escaped}%"));
    // 0/1 rank so MAX() is valid on Postgres (no max(boolean)).
    let starts_with_rank = Expr::case(name_like(format!("{escaped}%")), 1).finally(0);
    let starts_with_rank = SimpleExpr::from(Func::max(starts_with_rank));

    Card::find()
        .filter(card::Column::Game.eq(game))
        .filter(contains)
        .select_only()
        .column(card::Column::Name)
        .group_by(card::Column::Name)
        .order_by(starts_with_rank, Order::Desc)
        .order_by_asc(card::Column::Name)
        .limit(limit)
}

/// `LOWER(COALESCE(name, '')) LIKE pattern ESCAPE '\'` — the **one** spelling of a card-name
/// `LIKE` that Postgres's `idx_cards_name_trgm` expression index (`m..027`) matches, so the
/// per-keystroke name reads ([`name_suggestions_query`] and the universal search's
/// [`card_name_search_query`]) become a trigram bitmap scan rather than a scan of the wide
/// `cards` table. The `''` is inline, not bound, for the same reason (the planner matches the
/// index expression textually); `name` is `NOT NULL`, so the `COALESCE` is an identity and
/// the SQLite result set is byte-identical to a bare `LOWER(name)`. `pattern` arrives
/// ready-made: `LIKE`-escaped, ASCII lower-cased, with its `%` wildcards in place. Rendered
/// through the search compiler's [`indexed_text_expr`] seam, which `m..027` builds the index on.
fn indexed_name_like(dialect: Dialect, pattern: String) -> SimpleExpr {
    cust_vals(
        dialect,
        format!("{} LIKE ? ESCAPE '\\'", indexed_text_expr("name")),
        [pattern],
    )
}

/// The universal search's card leg (`handlers::search`): the game's cards whose name —
/// or, for a word the name lacks, whose **set**, or whose collector number within a set
/// another word names — carries every whitespace-separated word of `term`, **one row per
/// distinct name**, prefix matches first and then by name, capped at `limit`.
///
/// Three seams, deliberately none of them new: the match is
/// [`every_word_in_name_or_set_with`] — the sealed-product and precon listings' all-words
/// rule, widened (issue #709) so `sol ring cmr` and `cmr 129` name a printing: a word may
/// instead be a set code or part of a set name, resolved through [`WordSets::of`] over the
/// set map the handler already holds, or a digit-bearing collector number in such a set (a
/// code word confining the number to its own set — `tla 129` never reaches an Ou*tla*ws
/// #129) — gated by [`term_names_a_set`], so a term that *is* a set name (`bloomburrow`,
/// `oath of the gatewatch`) gets the plain name rule and answers no arbitrary cards —
/// spelled through [`indexed_name_like`] so the name half rides the trigram index; the
/// one-per-name fold is [`fold_by_name_ranked`] (on SQLite [`fold_unique_by`], the engine
/// behind the listing's `unique:cards`; on Postgres its `MIN(id)` with the ranking pushed in),
/// because a suggestion list filled with eight printings of the one card the visitor typed
/// hides every other card; and the ranking is [`leading_words_rank`], the autocomplete's
/// prefix-first rank split by leading words, so a set word at the end of the term can't
/// cost "Sol Ring" its lead over "Parasol Ring". Built on [`catalog_cards`] like every card
/// grid, so a folded foil-★ variant can't be the printing that represents its name. The
/// leading sort key is `NameOrSetMatch::by_name_alone_rank`, so the widened rule only ever
/// appends to what the plain name rule answers.
///
/// Folds by **name** rather than the listing's `oracle_id`: a name is what the visitor typed
/// and what a row shows, and — unlike an `oracle_id`, which a row can lack — it is never
/// NULL, so one card is always one row. (A reversible printing's "Sol Ring // Sol Ring" is
/// therefore its own row here, beside "Sol Ring", though both share an `oracle_id`.) Which
/// printing represents the name is the fold's pick (`MIN(id)` on Postgres, SQLite's group
/// representative) **among the rows the filter kept** — which is what makes a set word
/// pick that set's printing; the row's own page lists the rest. `limit` is applied as
/// given — a caller that wants a `has_more` asks for one extra row.
pub(crate) fn card_name_search_query(
    game: &str,
    term: &str,
    limit: u64,
    dialect: Dialect,
    set_names: &HashMap<String, String>,
) -> Result<Select<card::Entity>, AppError> {
    let (query, order) = card_name_search_parts(game, term, dialect, set_names)?;
    Ok(fold_by_name_ranked(query, order, limit, dialect))
}

/// [`card_name_search_query`] before its fold: the filtered (unordered, unfolded) query and
/// the ranking keys, each a pure function of `cards.name`, ending in `cards.name`.
fn card_name_search_parts(
    game: &str,
    term: &str,
    dialect: Dialect,
    set_names: &HashMap<String, String>,
) -> Result<(Select<card::Entity>, Vec<SimpleExpr>), AppError> {
    let matches = every_word_in_name_or_set_with(
        term,
        |pattern| indexed_name_like(dialect, pattern),
        card::Column::SetCode,
        card::Column::CollectorNumber,
        |word| WordSets::of(word, set_names),
        term_names_a_set(term, set_names),
    )?;
    // Name matches first — the widened rule may only append rows, never reorder the ones
    // the plain name rule answers (`sol ring` must not let a Lord of the *Rings* "Sol…"
    // card above "Parasol Ring") — then the leading-words prefix rank, then the name.
    let mut order: Vec<SimpleExpr> = matches.by_name_alone_rank().into_iter().collect();
    order.push(leading_words_rank((card::Entity, card::Column::Name), term));
    order.push(Expr::col((card::Entity, card::Column::Name)).into());
    Ok((catalog_cards(game).filter(matches.filter), order))
}

/// The card leg's one-row-per-name fold, ordered by `order` (then `cards.id`) and capped at
/// `limit`. Every `order` key must be a pure function of `cards.name` ending in `cards.name`
/// itself — true of the card leg's three (`by_name_alone_rank` and `leading_words_rank` are
/// `CASE`s over `name` `LIKE`s) — which is what makes the Postgres arm exact.
///
/// SQLite: [`fold_unique_by`] by name, then the order and limit — its historical shape,
/// byte-for-byte. Postgres: the fold's `MIN(id)` per name, with the **order and limit pushed
/// into the grouped subquery** — `cards.id IN (SELECT MIN(cards.id) … <filter> GROUP BY
/// cards.name ORDER BY <order> LIMIT <limit>)`, the outer query repeating the filter, order
/// and limit. `name` is `NOT NULL`, so `GROUP BY cards.name` is the same partition as the
/// fold's `COALESCE(name, '#'||id)`; one row per name makes `<order>` (which ends in `name`) a
/// total order over the groups, so the inner `LIMIT` keeps exactly the groups the outer one
/// would have — same rows, same order (pinned against the unpushed shape on Postgres by
/// `integration_pg`, every arm of the match). Without the push the fold grouped **every**
/// matching name (29k for `a`, 7k for `ar`) and probed the primary key once per group to keep
/// six: 111k / 45k buffers per keystroke on the real catalog, 23.7k (one filter pass) with it.
fn fold_by_name_ranked(
    query: Select<card::Entity>,
    order: Vec<SimpleExpr>,
    limit: u64,
    dialect: Dialect,
) -> Select<card::Entity> {
    let id = || Expr::col((card::Entity, card::Column::Id));
    let query = match dialect {
        Dialect::Sqlite => fold_unique_by(query, card::Column::Name, dialect),
        Dialect::Postgres => {
            let mut top_names = query
                .clone()
                .select_only()
                .expr(Func::min(id()))
                .group_by(card::Column::Name);
            for key in &order {
                top_names = top_names.order_by_asc(key.clone());
            }
            query.filter(id().in_subquery(top_names.limit(limit).into_query()))
        }
    };
    order
        .into_iter()
        .fold(query, |query, key| query.order_by_asc(key))
        .order_by_asc(card::Column::Id)
        .limit(limit)
}

/// The result-shaping directives a `q` may carry (`order:`/`direction:`/`unique:`),
/// resolved into the catalog's own sort/unique types.
#[derive(Clone, Default)]
struct SearchShape {
    order: Option<SortField>,
    direction: Option<SortDir>,
    unique: Option<crate::scryfall::search::UniqueMode>,
}

/// Apply the optional `q` search filter and return the filtered query plus any
/// result-shaping directives the query carried. A blank/absent `q` leaves the query
/// unchanged; a malformed query surfaces as a 422.
fn apply_search(
    query: Select<card::Entity>,
    game: &Game,
    params: &ListParams,
    dialect: Dialect,
) -> Result<(Select<card::Entity>, SearchShape), AppError> {
    match params.search() {
        Some(search) => {
            let (condition, shape) = parse_search(game, search, dialect)?;
            Ok((query.filter(condition), shape))
        }
        None => Ok((query, SearchShape::default())),
    }
}

/// Parse an MTG `q` into its row condition plus result-shaping directives; other
/// games fall back to a plain name substring with no directives.
fn parse_search(
    game: &Game,
    search: &str,
    dialect: Dialect,
) -> Result<(Condition, SearchShape), AppError> {
    match game.id {
        crate::scryfall::GAME => {
            let q = crate::scryfall::search::parse_query(search, dialect)?;
            Ok((
                q.condition,
                SearchShape {
                    order: q.order.map(SortField::from),
                    direction: q.direction.map(SortDir::from),
                    unique: q.unique,
                },
            ))
        }
        _ => Ok((
            search_condition(game, search, dialect)?,
            SearchShape::default(),
        )),
    }
}

/// A card search filter in the listing's own `q` grammar, compiled once — its row
/// condition plus any `order:` / `direction:` / `unique:` directives — by the same
/// [`parse_search`] the listings run. For a caller that compiles up front and runs the
/// filter more than once (the MCP `search_cards` tool's filter mode, through
/// [`filter_cards`]): a malformed filter is the listing's own `AppError::Validation` (its
/// `422`), raised before any query.
#[derive(Clone)]
pub(crate) struct CardFilter {
    condition: Condition,
    shape: SearchShape,
}

impl CardFilter {
    pub(crate) fn parse(game: &str, filter: &str, dialect: Dialect) -> Result<Self, AppError> {
        let game = crate::handlers::shared::require_game(game)?;
        let (condition, shape) = parse_search(game, filter, dialect)?;
        Ok(Self { condition, shape })
    }

    /// Every printing of `game`'s catalog grid the filter matches, unordered: its row
    /// condition alone, without the `order:` / `unique:` directives.
    pub(crate) fn printings(&self, game: &str) -> Select<card::Entity> {
        catalog_cards(game).filter(self.condition.clone())
    }
}

/// Apply a `unique:` de-duplication mode by collapsing to one row per de-dup key (a
/// NULL-key row is its own group, so NULL keys don't collapse together). `prints`/absent
/// leaves the per-printing rows untouched.
///
/// Per-backend: SQLite keeps its exact `GROUP BY COALESCE(key, '#' || id)` (an arbitrary
/// representative row per group — its historical, unpinned behaviour, preserved
/// byte-for-byte). Postgres — which rejects a bare `GROUP BY` over `SELECT *` — instead
/// keeps each group's `MIN(id)` member, through a subquery built by cloning the
/// fully-filtered query (it already carries every WHERE filter: game, search, exact-name,
/// set-scope, include-related), so the representative is picked **among the rows the
/// filter kept** and no group whose min-id row fails a filter can wrongly vanish.
/// `apply_unique` runs *before* sort/pagination, so the clone captures only the row
/// filters. Pagination `COUNT(*)` wraps the outer query on both arms, yielding the group
/// count.
fn apply_unique(
    query: Select<card::Entity>,
    unique: Option<crate::scryfall::search::UniqueMode>,
    dialect: Dialect,
) -> Select<card::Entity> {
    use crate::scryfall::search::UniqueMode;
    let key = match unique {
        Some(UniqueMode::Cards) => card::Column::OracleId,
        Some(UniqueMode::Art) => card::Column::IllustrationId,
        // prints / absent: no de-duplication.
        _ => return query,
    };
    fold_unique_by(query, key, dialect)
}

/// The engine behind [`apply_unique`]: collapse `query` to one row per distinct value of
/// the `cards` column `key`, with the per-backend strategy the doc above describes. Shared
/// with the universal search's card leg on SQLite ([`fold_by_name_ranked`], by `name`).
///
/// The Postgres arm is
/// `(cards.id IN (SELECT MIN(cards.id) FROM cards WHERE <filter> AND cards.<key> IS NOT NULL
/// GROUP BY cards.<key>) OR cards.<key> IS NULL)`: a NULL-key row is its own group, hence its
/// own `MIN`, and survives iff it passes the filter, which the outer query repeats — the same
/// rows as the `GROUP BY COALESCE(key, '#'||id)` form it replaced. The shape is load-bearing:
/// a semi-join's `MIN(id)` output has no statistics (Postgres guesses 200 rows), so the old
/// form always became a nested loop of primary-key probes — one per surviving group, 38.6k
/// for `unique:cards`, 53.2k for `unique:art` (139k / 183k buffers on the real catalog). Inside
/// an `OR` the sublink is never pulled up into a join: it is a **hashed SubPlan** — the
/// subquery runs once, then one hash probe per outer row (47k buffers pre-`m..089`, 8.7k
/// over `idx_cards_listing` for `unique:cards`), and the plain-column `GROUP BY` gets real
/// ndistinct estimates. **A trade-off, not a free win:** the cost is now bounded at two passes
/// of the filter, where the old one was one pass plus ~3 buffers per surviving group, so a
/// *selective, unindexed* filter (few groups survive — `unique:cards r:special`) can cost up
/// to ~2× what it did; any broad or bare `unique:` is 3–20× cheaper (`docs/tradeoffs.md`).
fn fold_unique_by(
    query: Select<card::Entity>,
    key: card::Column,
    dialect: Dialect,
) -> Select<card::Entity> {
    match dialect {
        // Unchanged from the pre-Postgres compiler — SQLite picks an arbitrary row
        // per group.
        Dialect::Sqlite => query.group_by(Expr::cust(format!(
            "COALESCE(cards.{}, '#' || cards.id)",
            key.as_str()
        ))),
        Dialect::Postgres => {
            let id = || Expr::col((card::Entity, card::Column::Id));
            let min_ids = query
                .clone()
                .select_only()
                .expr(Func::min(id()))
                .filter(key.is_not_null())
                .group_by(key)
                .into_query();
            query.filter(
                Condition::any()
                    .add(id().in_subquery(min_ids))
                    .add(key.is_null()),
            )
        }
    }
}
