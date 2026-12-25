//! Authenticated, per-user **decks** (issues #363 and #389).
//!
//! A deck is a first-class, named container of cards for a game
//! (`/api/decks/{game}/...`), organised into user-orderable **sections** (Archidekt-style
//! categories — Commander / Lands / Ramp / Removal / …) and, at the deck level, into
//! **folders**. Unlike the collection / wish list (one implicit list per `(user, game)`),
//! a user has **many** decks, so every deck-scoped route first proves the deck belongs to
//! the caller ([`load_deck`]); a deck that isn't theirs is a `404` (never `403` — no
//! existence oracle, matching the public-sharing surface).
//!
//! A deck card is the same two-count shape as a holding, so `deck_card::Model` implements
//! [`HoldingCounts`](crate::handlers::shared::holdings) and the deck reads reuse the
//! shared card payload, valuation, and summary machinery (`handlers::shared`). What's new
//! versus the twin holdings surfaces: the parent deck + folder + section entities and
//! their CRUD, and a per-deck `is_public` flag for handle-addressed public sharing (the
//! per-collection model of #361, but per deck — see `handlers::sharing::decks`).
//! Whole-deck provider import/export is a sibling pipeline: explicit provider
//! categories/boards become sections, generic Mainboard rows may be auto-filed by type,
//! and the new deck is inserted atomically without collection reconciliation.
//!
//! Every route is in the router's `private` group (authenticated via
//! [`AuthUser`](crate::auth::extractor::AuthUser) / [`WritableUser`](crate::auth::extractor::WritableUser),
//! `Cache-Control: no-store`, per-user rate limited). Card ids in a path are the provider
//! **external** id, resolved to the internal `cards.id` before storage (so a deck card
//! survives a catalog re-import).

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};

use crate::entities::prelude::{Deck, DeckFolder, DeckSection};
use crate::entities::{deck, deck_folder, deck_section};
use crate::error::AppError;
use crate::handlers::shared::{CardResponse, CollectionSummary};
// The name/optional-text validators now live in `handlers::shared::validate` (the
// life-counter tool wants the same two rules); re-exported here so the deck submodules
// keep importing them from `super` as before.
pub(crate) use crate::handlers::shared::{validate_name, validate_optional};
use crate::state::AppState;

use sea_orm::prelude::DateTimeUtc;

mod analysis;
mod cards;
mod containing;
mod copy;
mod diff;
mod export;
mod facets;
mod folders;
mod from_opening;
mod import;
mod needed;
mod read;
mod sections;
mod shared_cards;
// `pub(crate)` so the MCP tools reach its cores at `handlers::decks::snapshots::*` (each takes a
// deck the caller has already proved is theirs through `load_deck`).
pub(crate) mod snapshots;
mod to_collection;
mod write;

pub use analysis::{
    deck_bracket, deck_combos, deck_goldfish, deck_legality, deck_mana, deck_odds, deck_pricing,
    deck_roles, deck_stats, deck_suggestions, deck_tokens, list_deck_formats,
};
// The commander-eligibility predicate and the per-card legality reading, for the catalog's
// commander landscape (`handlers::catalog::commander_stats`) — borrowed, never re-derived.
pub(crate) use analysis::legality::{LegalityStatus, status_of};
pub(crate) use analysis::rules::can_lead_commander_deck;
pub use cards::{change_deck_card_printing, move_deck_card, set_deck_card};
pub use containing::decks_containing_card;
pub(crate) use containing::decks_containing_for;
pub use copy::{copy_deck, copy_public_deck};
// The diff DTOs are collected into the OpenAPI doc from the route's response body, like the
// analysis DTOs. The fold itself (`diff_decks`) is crate-visible for the MCP `compare_decks`,
// which folds a snapshot side (`snapshots::snapshot_deck_detail`) through it — never a second diff.
pub use diff::diff_deck;
pub(crate) use diff::{
    DeckDiff, DeckDiffChange, DeckDiffEntry, DeckDiffSide, DeckDiffSummary, diff_decks,
};
// The whole-deck write seam, shared with the precon copy (`handlers::precons::copy`) — both
// duplicate a source whose card ids are already internal, so both write through it.
// Its section-and-card half (`copy::insert_sections_with_cards`) is shared with the snapshot
// restore (`snapshots::restore`).
pub(crate) use copy::{
    NewDeck, NewDeckCard, NewDeckSection, copy_deck_into_decks, insert_deck_with_cards,
};
pub use export::export_deck;
// The deck list's derived facets (colour identity + command zone). `DeckCommanderResponse`
// is public because it rides `DeckResponse`; the query + the facet bundle stay crate-local.
pub use facets::DeckCommanderResponse;
pub(crate) use facets::{DeckFacets, deck_facets_by_deck};
pub use folders::{create_folder, delete_folder, list_folders, update_folder};
// Save a simulated sealed opening as a deck (issue #763): the REST route, its DTOs, and the
// core the MCP `create_deck` tool's `from_opening` shares.
pub use from_opening::deck_from_opening;
pub(crate) use from_opening::{DeckOpeningSummary, POOL_SECTION, deck_from_opening_for};
pub use import::{MAX_DECK_UPLOAD_BYTES, import_deck};
// The import and export bodies, split out as the cores the MCP `import_deck` / `export_deck`
// tools call (`crate::mcp::tools::transfer`).
pub(crate) use export::{
    DeckExportRows, ExportFormat as DeckExportFormat, deck_export_rows, render_deck_export,
};
pub(crate) use import::{finish_deck_import, plan_deck_import};
pub use needed::{needed_buy_list, needed_cards};
pub(crate) use needed::{needed_buy_list_for, needed_cards_for};
// The needed fold with a precon as the demand, and the shapers its wires share — read by the
// collection's "what can I build" reads (`handlers::collection::buildable`, issue #762).
pub(crate) use needed::{
    Supply, buy_list_from, collection_supply, identity_key, needed_cards_from,
    precon_shortfall_rows, representative,
};
pub use read::{get_deck, list_decks};
pub use sections::{create_section, delete_section, reorder_sections, update_section};
pub use shared_cards::shared_cards;
// The contention read's core + scope, shared with the MCP `get_shared_cards` tool.
pub(crate) use shared_cards::{MAX_SHARED_DECK_IDS, SharedCard, SharedScope, shared_cards_for};
// Deck snapshots and restore (issue #764): the six routes.
pub use snapshots::{
    create_deck_snapshot, delete_snapshot, diff_snapshot, get_snapshot, list_snapshots,
    restore_snapshot,
};
// The add-to-collection write + the seam the precon entry point (`handlers::precons::to_collection`)
// shares: both hand catalog-joined rows to the import engine's `merge`, stated once there.
pub use to_collection::{
    CollectionAddSummary, add_deck_to_collection, add_public_deck_to_collection,
};
pub(crate) use to_collection::{add_rows_to_collection, partition_rows};
pub use write::{create_deck, delete_deck, move_deck_to_folder, set_deck_visibility, update_deck};

// The `#[utoipa::path]`-generated route metadata structs, re-exported so
// `crate::openapi::ApiDoc` can name them at `crate::handlers::decks::__path_<fn>`.
pub use analysis::{
    __path_deck_bracket, __path_deck_combos, __path_deck_goldfish, __path_deck_legality,
    __path_deck_mana, __path_deck_odds, __path_deck_pricing, __path_deck_roles, __path_deck_stats,
    __path_deck_suggestions, __path_deck_tokens, __path_list_deck_formats,
};
pub use cards::{__path_change_deck_card_printing, __path_move_deck_card, __path_set_deck_card};
pub use containing::__path_decks_containing_card;
pub use copy::{__path_copy_deck, __path_copy_public_deck};
pub use diff::__path_diff_deck;
pub use export::__path_export_deck;
pub use folders::{
    __path_create_folder, __path_delete_folder, __path_list_folders, __path_update_folder,
};
pub use from_opening::__path_deck_from_opening;
pub use import::__path_import_deck;
pub use needed::{__path_needed_buy_list, __path_needed_cards};
pub use read::{__path_get_deck, __path_list_decks};
pub use sections::{
    __path_create_section, __path_delete_section, __path_reorder_sections, __path_update_section,
};
pub use shared_cards::__path_shared_cards;
pub use snapshots::{
    __path_create_deck_snapshot, __path_delete_snapshot, __path_diff_snapshot, __path_get_snapshot,
    __path_list_snapshots, __path_restore_snapshot,
};
pub use to_collection::{__path_add_deck_to_collection, __path_add_public_deck_to_collection};
pub use write::{
    __path_create_deck, __path_delete_deck, __path_move_deck_to_folder, __path_set_deck_visibility,
    __path_update_deck,
};

// The WUBRG letter order every colour-identity fold in the app renders in — the deck list's
// facets, and the precon ingest's stored `color_identity` (`crate::mtgjson::ingest::precons`),
// which must agree with them or the same deck would read Mardu on one page and Rakdos on
// another. Re-exported here so the constant has one home, in the module that owns the rules.
pub(crate) use analysis::rules::COLOUR_ORDER;
pub(crate) use analysis::rules::{is_basic_land_printing, is_basic_land_type_line};
// The cost reader's mana value, for the set stats' first-face fallback (a `reversible_card`
// printing carries a face's `mana_cost` but no top-level `cmc`), as `CardFacts::from` reads it.
pub(crate) use analysis::mana::mana_value_of;
// The deck format vocabulary (`GET /api/games/{game}/formats`'s core), shared with the MCP
// `get_catalog_info` tool.
pub(crate) use analysis::formats::{DeckFormat, deck_formats_for};

// The analysis entry points + loaders, reused by the public-sharing mirrors
// (`crate::handlers::sharing::decks`) so a shared deck's analysis is the identical
// computation its owner sees.
pub(crate) use analysis::{
    AnalysisEntry, CardFacts, DeckAnalysisInput, DeckAnalytics, DeckBracketEstimate, DeckCombos,
    DeckGroupOdds, DeckLegality, DeckManaBase, DeckPricing, DeckRoles, DeckTokens, FACTS_COLUMNS,
    FactsColumns, GoldfishHand, GoldfishParams, OddsParams, OddsRequest, StatsParams,
    analyse_bracket, analyse_combos, analyse_goldfish, analyse_legality, analyse_mana,
    analyse_odds, analyse_pricing, analyse_roles, analyse_stats, analyse_tokens, load_analysis,
    load_analysis_with_cards,
};
// The section-name -> zone rule. Re-exported because the precon analysis mirror synthesises
// its own section names and must be able to prove they land in the zones they claim: the
// command zone and the sideboard are found by NAME, so a rename that still compiles would
// silently report "no commander" for every Commander precon.
pub(crate) use analysis::rules::{DeckZone, deck_zone, is_companion_section_name};
// The legality verdict's parts, named by the MCP `get_deck` tool, which folds the
// `/legality` read into its answer (compactly: no per-printing `card_statuses`).
pub(crate) use analysis::legality::DeckIssueStatus;
#[cfg(test)]
pub(crate) use analysis::test_fixtures;
// What a Standard deck loses at the next rotation: the counts ride every deck header (and the
// MCP verdict), the fold is the legality read's.
pub(crate) use analysis::rotation::{DeckRotationSummary, deck_rotations_by_deck};
pub(crate) use analysis::rules::DeckRuleViolation;

// The `deck_id`-parameterised detail core, reused by the public sharing handler
// (`crate::handlers::sharing::decks`) so a public deck read shares the exact query/shaping.
pub(crate) use read::{deck_detail, deck_detail_on};

// The in-process cores the MCP deck tools (`crate::mcp::tools`) share with the REST
// handlers above: each handler is a thin wrapper over one of these, so a deck an assistant
// lists, creates, edits, files, analyses or deletes goes through the exact validation, caps
// and side effects the deck page's own requests do. `adjust_deck_cards` is the one with no
// REST twin yet — quantities over MCP are always signed deltas.
pub(crate) use {
    // The analysis responses' parts `get_deck_analysis`'s compact projections name (the
    // per-card entries ride as is), and the stats read's `cards_seen` cap its schema mirrors.
    analysis::{
        bracket::{DeckBracketCard, DeckBracketCategory, DeckBracketSignal},
        combos::{DeckCombo, DeckComboMissing, DeckComboPiece},
        mana::{DeckManaColor, DeckManaDemandCard, DeckManaSource, DeckManaStatus},
        odds::{
            DeckOddsCondition, DeckOddsGroup, MAX_CONDITION_COUNT, MAX_GROUP_NAMES,
            MAX_ODDS_CONDITIONS, MAX_ODDS_NAME_CHARS, validate_conditions,
        },
        pricing::DeckPricingLine,
        roles::{DeckRole, DeckRoleCard, DeckRoleGroup},
        stats::{DeckComposition, DeckStatItem, MAX_CARDS_SEEN},
        tokens::{DeckToken, DeckTokenSource},
    },
    // The owner's-deck analysis reads (`load_deck` + load + analyse) it runs.
    analysis::{
        owned_deck_bracket, owned_deck_combos, owned_deck_goldfish, owned_deck_legality,
        owned_deck_mana, owned_deck_odds, owned_deck_pricing, owned_deck_roles, owned_deck_stats,
        owned_deck_suggestions_body, owned_deck_tokens,
    },
    // A deck's cards (deltas, moves, printing swaps), its folder, its sections, the deck
    // itself and its cards into the collection.
    cards::{
        DeckCardDelta, adjust_deck_cards, change_deck_card_printing_on, move_deck_card_between_on,
    },
    folders::{create_folder_for, delete_folder_for, list_folders_for, rename_folder_for},
    read::user_decks,
    sections::{
        create_section_in, create_section_on, delete_section_on, last_section_error,
        reorder_sections_in, section_cap_error, update_section_in,
    },
    to_collection::add_deck_cards_to_collection_with,
    write::{create_deck_for, delete_deck_row, set_deck_folder, update_deck_meta},
};
// The deck's sharing flag (the MCP `set_sharing` tool).
pub(crate) use write::set_deck_visibility_for;

// ---------- Limits + defaults ----------

/// The default sections seeded into a new deck (Archidekt-flavoured): the common
/// type buckets first (so a client can auto-file a new card by its type), then the
/// functional categories a user sorts cards into by hand, then `Maybeboard` — the one
/// default seeded with `is_maybeboard` set (issue #570), so a fresh deck's card count
/// and analytics ignore it out of the box.
pub(crate) const DEFAULT_SECTIONS: &[(&str, bool)] = &[
    ("Commander", false),
    ("Creatures", false),
    ("Artifacts", false),
    ("Enchantments", false),
    ("Instants", false),
    ("Sorceries", false),
    ("Planeswalkers", false),
    ("Lands", false),
    ("Ramp", false),
    ("Card Draw", false),
    ("Removal", false),
    ("Counters", false),
    ("Protection", false),
    ("Recursion", false),
    ("Tutor", false),
    ("Sac Outlet", false),
    ("Discard", false),
    ("Mill", false),
    (MAYBEBOARD_SECTION, true),
];

/// The name the seeded maybeboard section carries — and the one the deck importer maps
/// provider maybeboard / "considering" boards onto ([`crate::deck_import::parser`]), so
/// the two agree on which imported section gets the flag.
pub(crate) const MAYBEBOARD_SECTION: &str = "Maybeboard";

/// Whether a section *name* means "outside the deck proper" — the spellings an import or a
/// hand-typed section header can arrive as. This is a seeding rule only: it decides
/// `is_maybeboard` when a section is first created from an untyped name (deck import, and
/// migration 62's backfill of pre-flag decks). Afterwards the **column** is the source of
/// truth, so renaming a maybeboard doesn't quietly fold it back into the deck and naming a
/// normal section "Considering" doesn't quietly remove it.
pub(crate) fn is_maybeboard_section_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "maybeboard" | "maybe board" | "considering"
    )
}

/// Generous per-`(user, game)` deck cap — far above any real user, but bounded so the
/// list stays cheap and a single account can't create unbounded rows.
const MAX_DECKS_PER_GAME: u64 = 1_000;
/// Cap on sections in one deck (defaults seed ~19; users add custom ones).
pub(crate) const MAX_SECTIONS_PER_DECK: u64 = 200;
/// Cap on deck folders per `(user, game)`.
const MAX_FOLDERS_PER_GAME: u64 = 500;

// The deck text caps (and the section cap) are crate-visible because the MCP deck tools
// mirror them in their input schemas (and the precon copy validates a caller-chosen name
// against the deck rule).
pub(crate) const MAX_DECK_NAME: usize = 200;
pub(crate) const MAX_DECK_DESCRIPTION: usize = 4_000;
pub(crate) const MAX_FORMAT: usize = 50;
pub(crate) const MAX_SECTION_NAME: usize = 100;
pub(crate) const MAX_FOLDER_NAME: usize = 100;

// ---------- Response DTOs ----------

/// A deck header, for the deck list. `card_count` is the total copies (regular + foil)
/// across every section — computed with one grouped aggregate, so the list stays cheap;
/// `color_identity` and `commanders` are the derived facets from [`facets`], folded for the
/// whole list in three more bounded queries; `value_usd` is one more bounded fold
/// ([`deck_values_by_deck`]) through the shared valuation.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "Deck"))]
pub struct DeckResponse {
    pub id: i32,
    /// Game slug — carried so the (cross-game) public deck list can build per-deck links;
    /// redundant but harmless on the per-game authed list.
    pub game: String,
    pub name: String,
    pub description: Option<String>,
    pub format: Option<String>,
    /// The folder this deck is filed under, or null when loose.
    pub folder_id: Option<i32>,
    pub is_public: bool,
    /// Total copies (regular + foil) across all sections.
    pub card_count: i64,
    /// The deck's colour identity as WUBRG-ordered letters (`["W","U"]`) — its command
    /// zone's when it has one, the union over its deck proper otherwise (see
    /// [`facets::deck_facets_by_deck`]). `[]` means colourless; **`null` means there was
    /// nothing to read a colour off** (an empty deck, or one whose only cards sit in a
    /// sideboard or maybeboard, neither of which colours a deck) — a distinction
    /// `card_count` can't be used to make, since it counts cards this doesn't.
    pub color_identity: Option<Vec<String>>,
    /// The card(s) in the deck's command zone — one for most Commander decks, two for
    /// partners or an Oathbreaker pair. Empty for every deck that doesn't have one.
    pub commanders: Vec<DeckCommanderResponse>,
    /// Estimated USD value of the deck (regular copies at the card's `usd`, foil copies at
    /// `usd_foil`), a 2-dp decimal string — the same grain as `card_count`: everything
    /// outside a maybeboard, sideboard included. Folded through the shared valuation the
    /// deck page's `summary.total_value_usd` uses (see [`deck_values_by_deck`]), so the
    /// list and the page it opens agree. **`null` means nothing in the deck is priced** —
    /// never `"0.00"`, which would claim the cards are worthless rather than unpriced.
    pub value_usd: Option<String>,
    /// How much of a **Standard** deck leaves at the next announced rotation — the counts of
    /// the legality read's `rotation`; `null` exactly when that is.
    pub rotation: Option<DeckRotationSummary>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: DateTimeUtc,
}

impl DeckResponse {
    pub(crate) fn from_model(
        d: &deck::Model,
        card_count: i64,
        facets: DeckFacets,
        value_usd: Option<String>,
        rotation: Option<DeckRotationSummary>,
    ) -> Self {
        Self {
            id: d.id,
            game: d.game.clone(),
            name: d.name.clone(),
            description: d.description.clone(),
            format: d.format.clone(),
            folder_id: d.folder_id,
            is_public: d.is_public,
            card_count,
            color_identity: facets.color_identity,
            commanders: facets.commanders,
            value_usd,
            rotation,
            created_at: d.created_at,
            updated_at: d.updated_at,
        }
    }
}

/// Shape a page of deck rows into their wire headers: the grouped card counts and the
/// derived facets, folded once for the whole list.
///
/// Every surface that returns a `DeckResponse` goes through here — the authed list, the
/// public list, an import, a rename, a folder move — so a deck header means the same thing
/// wherever it's read. Adding a third derived field should touch only this function; five
/// call sites each assembling their own is exactly how the import's card count came to be
/// computed a second way (from the parsed rows) and had to be kept in step by comment.
pub(crate) async fn deck_headers(
    db: &sea_orm::DatabaseConnection,
    decks: &[deck::Model],
) -> Result<Vec<DeckResponse>, AppError> {
    let ids: Vec<i32> = decks.iter().map(|d| d.id).collect();
    let counts = card_counts_by_deck(db, &ids).await?;
    let mut facets = deck_facets_by_deck(db, decks).await?;
    let mut values = deck_values_by_deck(db, &ids).await?;
    let mut rotations = deck_rotations_by_deck(db, decks).await?;
    Ok(decks
        .iter()
        .map(|d| {
            DeckResponse::from_model(
                d,
                counts.get(&d.id).copied().unwrap_or(0),
                facets.remove(&d.id).unwrap_or_default(),
                values.remove(&d.id),
                rotations.remove(&d.id),
            )
        })
        .collect())
}

/// [`deck_headers`] for a single deck — what the write endpoints return after they've
/// changed one. Spelled out rather than `deck_headers(…).pop()` so there's no
/// "can't happen" unwrap on a request path.
pub(crate) async fn deck_header<C: sea_orm::ConnectionTrait>(
    db: &C,
    deck: &deck::Model,
) -> Result<DeckResponse, AppError> {
    let count = card_counts_by_deck(db, &[deck.id])
        .await?
        .get(&deck.id)
        .copied()
        .unwrap_or(0);
    let facets = deck_facets_by_deck(db, std::slice::from_ref(deck))
        .await?
        .remove(&deck.id)
        .unwrap_or_default();
    let value = deck_values_by_deck(db, &[deck.id]).await?.remove(&deck.id);
    let rotation = deck_rotations_by_deck(db, std::slice::from_ref(deck))
        .await?
        .remove(&deck.id);
    Ok(DeckResponse::from_model(
        deck, count, facets, value, rotation,
    ))
}

/// A deck folder (organises decks), with how many decks are filed under it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "DeckFolder"))]
pub struct DeckFolderResponse {
    pub id: i32,
    pub name: String,
    pub deck_count: i64,
}

/// One section (category) of a deck, in display order.
#[derive(Clone, Debug, Serialize, PartialEq, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "DeckSection"))]
pub struct DeckSectionResponse {
    pub id: i32,
    pub name: String,
    pub position: i32,
    /// Whether this section sits outside the deck proper — its cards are excluded from
    /// `summary`, legality, analytics, and the needed list (issue #570).
    pub is_maybeboard: bool,
}

impl From<deck_section::Model> for DeckSectionResponse {
    fn from(s: deck_section::Model) -> Self {
        Self {
            id: s.id,
            name: s.name,
            position: s.position,
            is_maybeboard: s.is_maybeboard,
        }
    }
}

/// One card in a deck: the full public card payload plus which section it sits in and
/// how many copies. Deck-specific (it carries `section_id`), so a distinct DTO rather
/// than the shared `CollectionEntry`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckCardEntry {
    pub card: CardResponse,
    pub section_id: i32,
    pub quantity: i32,
    pub foil_quantity: i32,
}

/// The full single-deck view: metadata, the owner handle (for the share URL / author
/// link — null until a username is set), the aggregate value summary, every section in
/// order, and every card. A deck is bounded, so this is returned whole (no pagination);
/// the SPA groups `cards` by `section_id`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckDetail {
    pub id: i32,
    /// Game slug — carried so the (game-agnostic) public deck URL can render its cards.
    pub game: String,
    pub name: String,
    pub description: Option<String>,
    pub format: Option<String>,
    pub folder_id: Option<i32>,
    pub is_public: bool,
    /// The owner's public handle (`alice-0001`), or null until they set a username.
    pub handle: Option<String>,
    /// Value / copy aggregates over the deck **proper** — every card outside a
    /// maybeboard section (issue #570). Reuses the shared summary shape; the
    /// `bulk_value_usd` field is unused by the deck UI.
    pub summary: CollectionSummary,
    /// The same aggregates over the maybeboard sections alone, so the UI can show what's
    /// being considered without it inflating the deck's own totals. All-zero when the
    /// deck has no maybeboard cards.
    pub maybeboard_summary: CollectionSummary,
    pub sections: Vec<DeckSectionResponse>,
    /// Every card in the deck, maybeboard included — each entry's `section_id` says
    /// which side of the line it falls on.
    pub cards: Vec<DeckCardEntry>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: DateTimeUtc,
}

/// The current sharing state of a deck: whether it's public plus the owner's handle
/// (null until a username is set), for the share-URL control.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckVisibility {
    pub public: bool,
    pub handle: Option<String>,
}

// ---------- Request DTOs ----------

/// Body of `POST /api/decks/{game}`: create a deck. `folder_id`, when present, must be
/// one of the caller's folders for the game.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CreateDeckRequest {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub folder_id: Option<i32>,
}

/// Body of `PUT /api/decks/{game}/{deck_id}`: replace the deck's editable metadata
/// (name is required; description/format are optional, blank = cleared). Folder and
/// sharing are their own endpoints.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct UpdateDeckRequest {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
}

/// Body of `PUT /api/decks/{game}/{deck_id}/folder`: move the deck to a folder, or
/// `null` to loosen it. A non-null id must be one of the caller's folders.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct MoveDeckFolderRequest {
    pub folder_id: Option<i32>,
}

/// Body of `PUT /api/decks/{game}/{deck_id}/visibility`: enable/disable public sharing.
/// Enabling requires a username first (a public deck is addressed by handle) — else `409`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SetDeckVisibilityRequest {
    pub public: bool,
}

/// Body of `POST/PUT` on a folder: its name.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FolderNameRequest {
    pub name: String,
}

/// Body of `POST /api/decks/{game}/{deck_id}/sections`: create a custom section,
/// optionally as a maybeboard (defaults to part of the deck).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CreateSectionRequest {
    pub name: String,
    #[serde(default)]
    pub is_maybeboard: bool,
}

/// Body of `PUT /api/decks/{game}/{deck_id}/sections/{section_id}`: rename, reposition,
/// and/or flip the maybeboard flag (each field optional — absent leaves it unchanged).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct UpdateSectionRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub position: Option<i32>,
    #[serde(default)]
    pub is_maybeboard: Option<bool>,
}

/// Body of `PUT /api/decks/{game}/{deck_id}/sections/reorder`: the section ids in the
/// desired display order (must be exactly the deck's sections).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ReorderSectionsRequest {
    pub section_ids: Vec<i32>,
}

/// Body of `PUT /api/decks/{game}/{deck_id}/cards/{id}`: set the absolute counts for a
/// card in one section (both zero removes it from that section). `section_id` must be
/// one of the deck's sections.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SetDeckCardRequest {
    pub quantity: i32,
    pub foil_quantity: i32,
    pub section_id: i32,
}

/// Body of `PUT /api/decks/{game}/{deck_id}/cards/{id}/move`: move a card from one of the
/// deck's sections to another (merging counts if the target already holds the card).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct MoveDeckCardRequest {
    pub from_section_id: i32,
    pub to_section_id: i32,
}

/// Body of `PUT /api/decks/{game}/{deck_id}/cards/{id}/printing`: replace one card
/// printing in a section with another printing of the same gameplay card. Counts and
/// finish buckets are preserved (or merged if the target printing is already present).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ChangeDeckCardPrintingRequest {
    pub new_card_id: String,
    pub section_id: i32,
}

/// Body of `POST /api/decks/{game}/import`. Exactly one of `source` (a provider deck
/// URL/id) or `contents` (an uploaded file read as text) must be present. Uploaded files
/// also carry their `format` and an optional deck `name`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckImportRequest {
    pub provider: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub contents: Option<String>,
    #[serde(default)]
    pub format: Option<crate::deck_import::DeckImportFileFormat>,
    #[serde(default)]
    pub name: Option<String>,
    /// When true (the default), cards in a generic `Mainboard` section are filed into
    /// the matching preset type section. Explicit provider categories are preserved.
    #[serde(default = "default_auto_categorize")]
    pub auto_categorize: bool,
}

const fn default_auto_categorize() -> bool {
    true
}

/// How [`needed_cards`] matches a wanted card against the collection (issue #499).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum NeedMode {
    /// Aggregate by gameplay identity: any printing you own satisfies any printing a deck
    /// wants (the "one Command Tower covers a Command Tower" default).
    #[default]
    Card,
    /// Match a deck's exact printing against that same printing in the collection, so the
    /// list names the precise printing you're short of.
    Printing,
}

/// How [`needed_cards`] folds several decks' demand for one card (issue #762) — a parameter
/// on the one shopping-list fold beside [`NeedMode`], never a second fold. A deck's own
/// demand is always the sum of its rows (several sections or printings in one deck add up).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum NeedDemand {
    /// Add every deck's demand together: four decks wanting one Sol Ring want four (the
    /// default — "build every deck at once").
    #[default]
    Sum,
    /// Take the hungriest deck's demand: copies move between decks, so four decks wanting
    /// one Sol Ring want one. Scoped to a deck, that deck is judged on its own.
    Max,
}

/// Query for `GET /api/decks/{game}/needed`: the matching mode (defaults to
/// [`NeedMode::Card`]), the demand mode (defaults to [`NeedDemand::Sum`]) and, optionally,
/// **one deck to scope the list to** (issue #675) — the shopping list for *this* deck rather
/// than for every deck at once.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct NeededParams {
    #[serde(default)]
    pub mode: NeedMode,
    #[serde(default)]
    pub demand: NeedDemand,
    /// Scope the list to one of the caller's decks. Must be the caller's, for this game —
    /// anything else is a `404`, exactly as the deck-scoped routes answer.
    #[serde(default)]
    pub deck_id: Option<i32>,
}

/// Result of a deck import: a lightweight header for the newly created deck plus match
/// feedback for rows skipped because their printing/name was absent from the catalog.
/// Full sections/cards are loaded separately from the normal deck-detail endpoint.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckImportResponse {
    pub deck: DeckResponse,
    pub provider: String,
    pub total_rows: usize,
    pub matched_cards: usize,
    pub unmatched_cards: usize,
    pub unmatched_sample: Vec<String>,
}

/// One of the caller's decks that wants a [`NeededCard`], for the "which decks does this
/// affect" breakdown (issue #499).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct NeededCardDeck {
    pub id: i32,
    pub name: String,
}

/// A card the caller's decks collectively want more copies of than their collection holds
/// — the deck "shopping list" (issue #499). `needed` is the shortfall, always positive
/// (fully-covered cards are omitted). In [`NeedMode::Card`] the counts aggregate every
/// printing of the gameplay card and `card` is a representative printing the decks use; in
/// [`NeedMode::Printing`] they're for one exact printing and `card` is that printing.
///
/// Scoped to one deck (`?deck_id=`, issue #675), `required` is what *that* deck wants and
/// `needed` is its share of the shortfall across **all** the caller's decks —
/// `min(required, every deck's demand − owned)` — so two decks that share one owned Sol
/// Ring are both told they still need one, rather than both claiming it. `owned` and
/// `decks` keep their game-wide meaning: the collection's count, and every deck wanting
/// the card (the scoped deck among them).
///
/// Under `demand=max` (issue #762, [`NeedDemand::Max`]) the decks are folded by the
/// hungriest instead: unscoped, `required` is the largest one deck's demand and `needed` is
/// `required − owned`; scoped, `required` is the deck's own demand and `needed` is
/// `required − owned` — each deck judged on its own, since the copies move between decks.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct NeededCard {
    pub card: CardResponse,
    /// Copies still to acquire, always &gt; 0: `required - owned` game-wide, and scoped to a
    /// deck `min(required, every deck's demand - owned)` — that deck's share of the
    /// cross-deck shortfall. Under `demand=max`, `required - owned` both ways.
    pub needed: i64,
    /// Total copies (regular + foil) wanted, summed across sections — by every deck of the
    /// caller's game-wide, by the scoped deck alone under `deck_id`. Under `demand=max`
    /// unscoped, the hungriest single deck's demand.
    pub required: i64,
    /// Copies owned in the caller's collection — any printing of the card in `card` mode,
    /// this exact printing in `printing` mode.
    pub owned: i64,
    /// The caller's decks that want this card, by name.
    pub decks: Vec<NeededCardDeck>,
    /// What the `needed` copies cost **at the printings and finishes the decks hold**, 2-dp
    /// USD: the decks' own demand for this card is priced as they hold it (regular copies at
    /// `usd`, foil at `usd_foil`, over every contributing printing), and the shortfall is
    /// charged at that per-copy price — the same per-copy price under either `demand` mode.
    /// `null` when no held finish of it is priced — never `"0.00"`.
    pub held_usd: Option<String>,
    /// What the `needed` copies cost at the card's **cheapest printing** anywhere in the
    /// catalog — the lower of that printing's regular and foil price (folded foil-★ variants
    /// never considered), times `needed`. The identity's floor in either mode: in
    /// `printing` mode it is what accepting another printing would cost, beside `held_usd`
    /// for the exact one. `null` when no printing of the card is priced.
    pub cheapest_usd: Option<String>,
}

/// The money and the size of a shopping list, folded once so a client can show
/// "12 cards, ~$41" without re-summing the lines (issue #675).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct NeededTotals {
    /// Distinct entries in `data`.
    pub cards: i64,
    /// Copies to acquire: the sum of every entry's `needed`.
    pub copies: i64,
    /// The sum of every entry's `held_usd` — the shopping list priced at the printings the
    /// decks run. `null` when no entry is priced that way. While `held_unpriced_cards` is
    /// non-zero this is a floor.
    pub held_usd: Option<String>,
    /// Entries whose `held_usd` is `null`.
    pub held_unpriced_cards: i64,
    /// The sum of every entry's `cheapest_usd` — the same list at each card's cheapest
    /// printing. `null` when no entry has a priced printing at all. While
    /// `cheapest_unpriced_cards` is non-zero this is a floor.
    pub cheapest_usd: Option<String>,
    /// Entries whose `cheapest_usd` is `null`.
    pub cheapest_unpriced_cards: i64,
}

/// The shopping list: the shortfalls, the deck it was scoped to (if any), and the totals.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct NeededCards {
    /// The shortfalls, by card name.
    pub data: Vec<NeededCard>,
    /// The deck the list is scoped to (`?deck_id=`), or `null` for the game-wide list.
    pub deck: Option<NeededCardDeck>,
    pub totals: NeededTotals,
}

/// One exact printing a deck holds of the card asked about: just enough to say *which*
/// printing (set + collector number, plus the external id so a client can compare it to
/// the printing on screen), with its copy count. Bounded — a deck holds a handful of
/// printings of one gameplay card at most.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CardDeckPrintingRef {
    /// The provider **external** card id (a Scryfall UUID for MTG) — comparable to the
    /// card id the page is showing, and enough to build its URL.
    pub id: String,
    pub set_code: String,
    pub collector_number: String,
    /// Copies of this exact printing in the deck (regular + foil, maybeboard included).
    pub quantity: i64,
}

/// One of the caller's decks that contains a card, for the card page's "in your decks"
/// panel: the deck's full list header plus how many copies it runs.
///
/// Containment is at **gameplay identity** (any printing counts, the stance `/prints` and
/// the needed-cards list take). The copies are split rather than summed: a deck that only
/// *considers* the card (`quantity == 0`, `maybeboard_quantity > 0`) is still named, but a
/// client can say so instead of claiming the deck runs it. `printings` breaks the same
/// copies down by exact printing, so the page can also say when the deck runs a
/// *different* printing than the one on screen.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CardDeckRef {
    pub deck: DeckResponse,
    /// Copies (regular + foil, any printing) in the deck proper — maybeboards excluded.
    pub quantity: i64,
    /// Copies in the deck's maybeboard sections, counted apart from `quantity`.
    pub maybeboard_quantity: i64,
    /// The exact printings behind those copies, most copies first. A printing whose
    /// catalog row vanished mid-reimport is simply absent, so the parts may sum short of
    /// the whole — the totals above stay authoritative.
    pub printings: Vec<CardDeckPrintingRef>,
}

// ---------- Shared helpers ----------

/// Load a deck by id, proving it belongs to `user_id` for `game`. A deck that doesn't
/// exist, belongs to another user, or is for another game is a **404** (never 403), so
/// the surface is not an existence oracle over deck ids.
pub(crate) async fn load_deck(
    state: &AppState,
    user_id: i32,
    game: &str,
    deck_id: i32,
) -> Result<deck::Model, AppError> {
    Deck::find_by_id(deck_id)
        .filter(deck::Column::UserId.eq(user_id))
        .filter(deck::Column::Game.eq(game))
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("deck not found".to_string()))
}

/// Load a section by id, proving it belongs to `deck_id`. A section that doesn't exist or
/// belongs to another deck is a **404**.
pub(crate) async fn load_section(
    state: &AppState,
    deck_id: i32,
    section_id: i32,
) -> Result<deck_section::Model, AppError> {
    load_section_on(&state.db, deck_id, section_id).await
}

/// [`load_section`] on any connection — a transaction's included, so a core running inside
/// one (an MCP preview, `mcp::tools::preview`) reads the section through it.
pub(crate) async fn load_section_on<C: sea_orm::ConnectionTrait>(
    db: &C,
    deck_id: i32,
    section_id: i32,
) -> Result<deck_section::Model, AppError> {
    DeckSection::find_by_id(section_id)
        .filter(deck_section::Column::DeckId.eq(deck_id))
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("section not found".to_string()))
}

/// Resolve a folder reference on a deck body: `None` stays `None`; a `Some(id)` must be
/// one of the caller's folders for the game (else 404). Returns the validated id.
pub(crate) async fn resolve_folder_ref(
    state: &AppState,
    user_id: i32,
    game: &str,
    folder_id: Option<i32>,
) -> Result<Option<i32>, AppError> {
    let Some(id) = folder_id else {
        return Ok(None);
    };
    let exists = DeckFolder::find_by_id(id)
        .filter(deck_folder::Column::UserId.eq(user_id))
        .filter(deck_folder::Column::Game.eq(game))
        .one(&state.db)
        .await?
        .is_some();
    if !exists {
        return Err(AppError::NotFound("folder not found".to_string()));
    }
    Ok(Some(id))
}

/// Bump a deck's `updated_at` so an edit to its cards or sections bubbles it to the top of
/// the recency-sorted deck list. One cheap indexed UPDATE (the caller has already proved
/// ownership via [`load_deck`]).
pub(crate) async fn touch_deck<C: sea_orm::ConnectionTrait>(
    db: &C,
    deck_id: i32,
    now: DateTimeUtc,
) -> Result<(), AppError> {
    use sea_orm::sea_query::Expr;
    Deck::update_many()
        .col_expr(deck::Column::UpdatedAt, Expr::value(now))
        .filter(deck::Column::Id.eq(deck_id))
        .exec(db)
        .await?;
    Ok(())
}

/// Total copies (regular + foil) held across a set of decks, keyed by deck id — one
/// grouped aggregate so the deck list doesn't fetch every card. Decks with no cards are
/// simply absent (the caller defaults them to `0`).
///
/// **Inner-joins `cards`** so a holding whose catalog row is gone (a re-import) is skipped —
/// matching `deck_detail`'s LEFT-join-then-skip fold, so the list `card_count` and the
/// detail `summary.total_cards` agree for the same deck. For the same reason it also
/// **excludes maybeboard sections** (issue #570): the detail summary counts the deck
/// proper, and a list card count that disagreed with the deck page's own header would
/// read as a bug.
pub(crate) async fn card_counts_by_deck<C: sea_orm::ConnectionTrait>(
    db: &C,
    deck_ids: &[i32],
) -> Result<std::collections::HashMap<i32, i64>, AppError> {
    use crate::entities::deck_card;
    use crate::entities::prelude::{Card, DeckCard};
    use sea_orm::sea_query::Expr;
    use sea_orm::{QueryOrder, QuerySelect};

    if deck_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows: Vec<(i32, i64)> = DeckCard::find()
        .select_only()
        .column(deck_card::Column::DeckId)
        .column_as(
            Expr::cust("SUM(deck_cards.quantity + deck_cards.foil_quantity)"),
            "copies",
        )
        .inner_join(Card)
        .filter(deck_card::Column::DeckId.is_in(deck_ids.iter().copied()))
        .filter(
            deck_card::Column::SectionId.not_in_subquery(maybeboard_section_ids(deck_ids.to_vec())),
        )
        .group_by(deck_card::Column::DeckId)
        .order_by_asc(deck_card::Column::DeckId)
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

/// Estimated USD value per deck, keyed by deck id — the deck list's third derived facet
/// beside `card_count` and the colour/commander pair. A deck with nothing priced is simply
/// **absent** (the caller reads that as `null`): "unpriced" and "worth $0.00" are different
/// claims, the same distinction `CollectionSummary::total_value_usd` keeps.
///
/// Folds in Rust through the shared [`Valuation`](crate::handlers::shared::valuation) —
/// the exact machinery `deck_detail`'s `summarize_holdings` totals with — rather than a SQL
/// `SUM` over dialect-guarded string casts, so the list can never disagree with the deck
/// page's own `summary.total_value_usd` on rounding or on the null-vs-zero line. Same scope
/// too: **inner-joins `cards`** (an orphaned holding values nothing, as the detail skips
/// it) and **excludes maybeboard sections** while keeping the sideboard — `card_count`'s
/// grain, issue #570's line. One query selecting five narrow columns; the row count is the
/// listed decks' cards, the same scale the facet fold's union fallback already scans.
pub(crate) async fn deck_values_by_deck<C: sea_orm::ConnectionTrait>(
    db: &C,
    deck_ids: &[i32],
) -> Result<std::collections::HashMap<i32, String>, AppError> {
    use crate::entities::prelude::{Card, DeckCard};
    use crate::entities::{card, deck_card};
    use crate::handlers::shared::valuation::Valuation;
    use sea_orm::QuerySelect;

    if deck_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    // `(deck_id, quantity, foil_quantity, price_usd, price_usd_foil)`.
    type ValueRow = (i32, i32, i32, Option<String>, Option<String>);
    let rows: Vec<ValueRow> = DeckCard::find()
        .select_only()
        .column(deck_card::Column::DeckId)
        .column(deck_card::Column::Quantity)
        .column(deck_card::Column::FoilQuantity)
        .column(card::Column::PriceUsd)
        .column(card::Column::PriceUsdFoil)
        .inner_join(Card)
        .filter(deck_card::Column::DeckId.is_in(deck_ids.iter().copied()))
        .filter(
            deck_card::Column::SectionId.not_in_subquery(maybeboard_section_ids(deck_ids.to_vec())),
        )
        .into_tuple()
        .all(db)
        .await?;

    let mut folds: std::collections::HashMap<i32, Valuation> = std::collections::HashMap::new();
    for (deck_id, quantity, foil_quantity, usd, usd_foil) in rows {
        folds.entry(deck_id).or_default().add(
            usd.as_deref(),
            quantity,
            usd_foil.as_deref(),
            foil_quantity,
        );
    }
    Ok(folds
        .into_iter()
        .filter_map(|(deck_id, valuation)| valuation.total_usd().map(|total| (deck_id, total)))
        .collect())
}

/// Sub-select of the maybeboard `deck_sections.id` belonging to `deck_ids` — the seam the
/// deck-proper scans (`card_counts_by_deck`, the needed list) filter against, so "outside
/// the deck" is expressed once in SQL rather than re-derived per caller. Built through the
/// SeaORM query API (parameterised, dialect-neutral) like every other query here.
pub(crate) fn maybeboard_section_ids(deck_ids: Vec<i32>) -> sea_orm::sea_query::SelectStatement {
    use sea_orm::{QuerySelect, QueryTrait};
    DeckSection::find()
        .select_only()
        .column(deck_section::Column::Id)
        .filter(deck_section::Column::DeckId.is_in(deck_ids))
        .filter(deck_section::Column::IsMaybeboard.eq(true))
        .into_query()
}
