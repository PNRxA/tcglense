//! The machine-readable OpenAPI 3.1 description of the public HTTP API (issue #284).
//!
//! [`ApiDoc`] is a [`utoipa::OpenApi`] document assembled at compile time from the
//! `#[utoipa::path]` annotations on the handlers and the `#[derive(utoipa::ToSchema)]`
//! on the wire DTOs. It's served as raw JSON at `GET /api/openapi.json` (a public,
//! CDN-cacheable route — see [`crate::handlers::openapi`]) and rendered as an interactive
//! reference by the SPA at `/docs` (`web/src/views/DocsView.vue`, `@scalar/api-reference`).
//!
//! Coverage is every JSON data endpoint a public or API-key consumer can call: the read
//! catalog (cards + sealed products), the authenticated collection / wish-list / decks
//! surfaces, the handle-addressed public-sharing reads, and API-key management. The routes
//! deliberately left out — binary image proxies, the SPA's session/sign-in flow, sitemaps,
//! the opt-in dataset mirror — are enumerated (with reasons) in the `coverage_drift` test's
//! allow-list below, which fails CI if a new route slips out of both the doc and that list.
//! [`SecurityAddon`] registers two bearer schemes: `api_key` (a long-lived
//! `Authorization: Bearer tcgl_...` key — authenticates the collection/wish-list/decks reads
//! and writes) and `session` (a short-lived sign-in JWT — required to *manage* keys, since a
//! key cannot manage keys). An OAuth access token for the `{origin}/api` resource is
//! accepted wherever an API key is; the `info.description` says so in prose rather than as
//! a third scheme.

use utoipa::{
    Modify, OpenApi,
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
};

/// Registers the two bearer security schemes so the authenticated endpoints can
/// reference them and Scalar renders an "Authorize" box: `api_key` (a personal API
/// key) for the collection/wish-list surface, and `session` (a sign-in JWT) for the
/// key-management endpoints — which reject an API key, so they must advertise the
/// session scheme rather than `api_key`.
pub struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi
            .components
            .get_or_insert_with(utoipa::openapi::Components::default);
        components.add_security_scheme(
            "api_key",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .bearer_format("tcgl_...")
                    .description(Some(
                        "A personal API key, presented as `Authorization: Bearer tcgl_...`. \
                         Mint one from the API & apps page. Authenticates the collection and \
                         wish-list endpoints (but cannot manage keys — see `session`).",
                    ))
                    .build(),
            ),
        );
        components.add_security_scheme(
            "session",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .bearer_format("JWT")
                    .description(Some(
                        "A session access token (a short-lived JWT obtained by signing in), \
                         presented as `Authorization: Bearer <jwt>`. Required to manage API \
                         keys — an API key cannot mint, list, or revoke keys.",
                    ))
                    .build(),
            ),
        );
    }
}

/// The OpenAPI 3.1 document for the public TCGLense API.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "TCGLense API",
        version = env!("CARGO_PKG_VERSION"),
        description = "Public HTTP JSON API for TCGLense: a game-agnostic card catalog \
(cards + sealed products, MTG first) with singles/sealed price history, plus per-user \
collection and wish-list holdings (the wish list also tracks wanted sealed products). \
Read endpoints are unauthenticated and CDN-cacheable; \
the collection, wish-list, and API-key endpoints authenticate with a personal API key \
(`Authorization: Bearer tcgl_...`). Sign in and create a key from the API & apps page \
(account menu → API & apps → API keys) — the token is shown only once, so copy it when it's \
created.\n\n\
**Errors.** Every error body is `{\"error\": \"<message>\"}`. A valid key or OAuth token that \
a route refuses is a `403` that also carries a stable `code`: `read_only_credential` (a \
read-only key or `read` grant on a write endpoint) or `session_required` (a session-only \
endpoint such as API-key management, which no key or token may call); branch on `code`, \
never on the message.\n\n\
**OAuth.** When the instance enables its OAuth 2.1 authorization server, an OAuth access \
token (`tcgo_...`) issued for the resource `{origin}/api` is accepted wherever an API key \
is, presented the same way (`Authorization: Bearer tcgo_...`): a grant of scope `read` \
acts as a read-only key and `read write` as a read-write key, and like any key it cannot \
manage API keys or other session-only settings. A token issued for a different resource \
is rejected. Discover the authorization server at \
`{origin}/.well-known/oauth-authorization-server`.\n\n\
**MCP.** When the instance enables its remote MCP server, AI assistants can read the \
catalog (cards, sets, releases, keywords, preconstructed decks and sealed products, with \
their prices and analysis), the user's collection, wish list, decks and price alerts, and \
what another player shares publicly under their handle; track games on the life counter; \
and, with the user's confirmation, add or remove collection and wish-list cards and sealed \
products, import cards and decks, create, copy, edit and delete decks, their sections and \
folders, change what the user shares, manage price alerts, and print cards, text-only \
slips and test pages on a paired thermal printer or cancel waiting prints (where the instance enables printers), through the Model Context \
Protocol endpoint `{origin}/api/mcp` (Streamable HTTP, stateless). It is not a REST endpoint and is not described here; it accepts an API key or \
an OAuth access token issued for the resource `{origin}/api/mcp`.",
        license(name = "See repository")
    ),
    paths(
        // --- Cards ---
        crate::handlers::catalog::list_games,
        crate::handlers::catalog::list_sets,
        crate::handlers::catalog::get_set,
        crate::handlers::catalog::set_stats,
        crate::handlers::catalog::list_set_cards,
        crate::handlers::catalog::list_set_drops,
        crate::handlers::catalog::list_cards,
        crate::handlers::catalog::preview_cards,
        crate::handlers::catalog::export_cards,
        crate::handlers::catalog::export_set_cards,
        crate::handlers::catalog::get_card,
        crate::handlers::catalog::card_prices,
        crate::handlers::catalog::card_prints,
        crate::handlers::catalog::card_rulings,
        crate::handlers::catalog::card_combos,
        crate::handlers::catalog::card_art_tags,
        crate::handlers::catalog::card_oracle_tags,
        crate::handlers::catalog::list_releases,
        crate::handlers::catalog::market_trends,
        crate::handlers::catalog::almanac_timeline,
        crate::handlers::catalog::almanac_records,
        crate::handlers::catalog::almanac_color_pie,
        crate::handlers::catalog::almanac_function_tags,
        crate::handlers::catalog::reprint_stats,
        crate::handlers::catalog::artist_stats,
        crate::handlers::catalog::commander_stats,
        // --- Sealed products ---
        crate::handlers::catalog::list_products,
        crate::handlers::catalog::product_facets,
        crate::handlers::catalog::get_product,
        crate::handlers::catalog::product_prices,
        crate::handlers::catalog::product_contents,
        crate::handlers::catalog::product_containers,
        crate::handlers::catalog::product_ev,
        crate::handlers::catalog::open_product,
        // --- Preconstructed decks ---
        crate::handlers::precons::list_precons,
        crate::handlers::precons::list_precon_groups,
        crate::handlers::precons::precon_facets,
        crate::handlers::precons::precon_catalog_stats,
        crate::handlers::precons::get_precon,
        crate::handlers::precons::precon_stats,
        crate::handlers::precons::precon_odds,
        crate::handlers::precons::precon_legality,
        crate::handlers::precons::precon_bracket,
        crate::handlers::precons::precon_tokens,
        crate::handlers::precons::precon_combos,
        crate::handlers::precons::precon_mana,
        crate::handlers::precons::precon_roles,
        crate::handlers::precons::precon_goldfish,
        crate::handlers::precons::copy_precon_deck,
        crate::handlers::precons::add_precon_to_collection,
        // --- Collection ---
        crate::handlers::collection::list_collection,
        crate::handlers::collection::collection_summary,
        crate::handlers::collection::get_collection_entry,
        crate::handlers::collection::set_collection_entry,
        crate::handlers::collection::adjust_collection_entry,
        crate::handlers::collection::list_collection_products,
        crate::handlers::collection::list_collection_product_sets,
        crate::handlers::collection::get_collection_product_entry,
        crate::handlers::collection::set_collection_product_entry,
        crate::handlers::collection::collection_product_summary,
        // --- Wish list ---
        crate::handlers::wishlist::list_wishlist,
        crate::handlers::wishlist::wishlist_summary,
        crate::handlers::wishlist::get_wishlist_entry,
        crate::handlers::wishlist::set_wishlist_entry,
        crate::handlers::wishlist::adjust_wishlist_entry,
        crate::handlers::wishlist::list_wishlist_products,
        crate::handlers::wishlist::list_wishlist_product_sets,
        crate::handlers::wishlist::get_wishlist_product_entry,
        crate::handlers::wishlist::set_wishlist_product_entry,
        crate::handlers::wishlist::wishlist_product_summary,
        // --- API keys ---
        crate::handlers::api_keys::create_api_key,
        crate::handlers::api_keys::list_api_keys,
        crate::handlers::api_keys::revoke_api_key,
        // --- Cards: set sub-types, name/art-/oracle-tag autocomplete, import status, sealed membership, scanner ---
        crate::handlers::catalog::list_set_subtypes,
        crate::handlers::catalog::card_names,
        crate::handlers::catalog::list_art_tags,
        crate::handlers::catalog::list_oracle_tags,
        crate::handlers::catalog::list_keywords,
        crate::handlers::catalog::list_rules,
        crate::handlers::catalog::get_rule,
        // --- Search: one query across cards, sets, sealed products, precons and keywords ---
        crate::handlers::search::universal_search,
        crate::handlers::catalog::ingest_status,
        crate::handlers::catalog::card_sealed,
        crate::handlers::precons::card_precons,
        crate::handlers::catalog::scan_cards,
        // --- Sealed products: contained cards + their display sections ---
        crate::handlers::catalog::product_cards,
        crate::handlers::catalog::product_card_sections,
        // --- Collection: per-set views, valuation, movers, batch counts, import/export, sharing toggle ---
        crate::handlers::collection::collection_sets,
        crate::handlers::collection::collection_set_drops,
        crate::handlers::collection::collection_set_subtypes,
        crate::handlers::collection::collection_value_history,
        crate::handlers::collection::collection_value_change,
        crate::handlers::collection::collection_movers,
        crate::handlers::collection::collection_breakdown,
        crate::handlers::collection::buildable_precons,
        crate::handlers::collection::buildable_precon,
        crate::handlers::collection::buildable_precon_buy_list,
        crate::handlers::collection::owned_counts,
        crate::handlers::collection::collection_product_counts,
        crate::handlers::collection::export_collection,
        crate::handlers::collection::export_collection_cards,
        crate::handlers::collection::import_collection,
        crate::handlers::collection::import_collection_csv,
        crate::handlers::collection::import_collection_text,
        crate::handlers::collection::get_import_job,
        crate::handlers::sharing::get_collection_visibility,
        crate::handlers::sharing::set_collection_visibility,
        // --- Wish list: per-set views + batch wanted-counts (cards + sealed products) ---
        crate::handlers::wishlist::wishlist_sets,
        crate::handlers::wishlist::wishlist_set_drops,
        crate::handlers::wishlist::wishlist_set_subtypes,
        crate::handlers::wishlist::wishlist_counts,
        crate::handlers::wishlist::wishlist_product_counts,
        crate::handlers::wishlist::export_wishlist_cards,
        crate::handlers::wishlist::wishlist_buy_list,
        crate::handlers::wishlist::wishlist_breakdown,
        // Wish-list public-sharing toggle (issue #493).
        crate::handlers::sharing::get_wishlist_visibility,
        crate::handlers::sharing::set_wishlist_visibility,
        // --- Decks (issues #363/#389): decks, import/export, folders, sections, cards ---
        crate::handlers::decks::list_decks,
        crate::handlers::decks::needed_cards,
        crate::handlers::decks::needed_buy_list,
        crate::handlers::decks::shared_cards,
        crate::handlers::decks::decks_containing_card,
        crate::handlers::decks::create_deck,
        crate::handlers::decks::import_deck,
        crate::handlers::decks::deck_from_opening,
        crate::handlers::decks::get_deck,
        crate::handlers::decks::update_deck,
        crate::handlers::decks::delete_deck,
        crate::handlers::decks::move_deck_to_folder,
        crate::handlers::decks::set_deck_visibility,
        crate::handlers::decks::list_folders,
        crate::handlers::decks::create_folder,
        crate::handlers::decks::update_folder,
        crate::handlers::decks::delete_folder,
        crate::handlers::decks::create_section,
        crate::handlers::decks::reorder_sections,
        crate::handlers::decks::update_section,
        crate::handlers::decks::delete_section,
        crate::handlers::decks::set_deck_card,
        crate::handlers::decks::move_deck_card,
        crate::handlers::decks::change_deck_card_printing,
        crate::handlers::decks::export_deck,
        crate::handlers::decks::copy_public_deck,
        crate::handlers::decks::copy_deck,
        crate::handlers::decks::diff_deck,
        // Deck snapshots and restore (issue #764).
        crate::handlers::decks::list_snapshots,
        crate::handlers::decks::create_deck_snapshot,
        crate::handlers::decks::get_snapshot,
        crate::handlers::decks::diff_snapshot,
        crate::handlers::decks::restore_snapshot,
        crate::handlers::decks::delete_snapshot,
        crate::handlers::decks::add_deck_to_collection,
        crate::handlers::decks::add_public_deck_to_collection,
        // Deck analysis (issue #596): composition + draw odds, the legality verdict, a
        // seeded goldfish hand, the tokens the deck makes, and the format vocabulary they
        // are keyed by.
        crate::handlers::decks::list_deck_formats,
        crate::handlers::decks::deck_stats,
        crate::handlers::decks::deck_odds,
        crate::handlers::decks::deck_legality,
        crate::handlers::decks::deck_bracket,
        crate::handlers::decks::deck_tokens,
        crate::handlers::decks::deck_mana,
        crate::handlers::decks::deck_roles,
        crate::handlers::decks::deck_goldfish,
        crate::handlers::decks::deck_pricing,
        crate::handlers::decks::deck_combos,
        crate::handlers::decks::deck_suggestions,
        // --- Binders: slot grids of collection copies (linked) or any cards (standalone) ---
        crate::handlers::binders::list_binders,
        crate::handlers::binders::create_binder,
        crate::handlers::binders::binders_containing_card,
        crate::handlers::binders::get_binder,
        crate::handlers::binders::update_binder,
        crate::handlers::binders::delete_binder,
        crate::handlers::binders::place_binder_cards,
        crate::handlers::binders::move_binder_card,
        crate::handlers::binders::arrange_binder,
        crate::handlers::binders::remove_binder_card,
        crate::handlers::binders::import_binder,
        crate::handlers::binders::preview_binder_import,
        crate::handlers::binders::clear_binder_reservation,
        crate::handlers::binders::clear_binder_reservations,
        crate::handlers::binders::reserve_binder_slots,
        crate::handlers::binders::fill_binder_reservations,
        crate::handlers::binders::binder_gaps_buy_list,
        crate::handlers::binders::add_binder_gaps_to_wishlist,
        // --- Tools: the life counter (tracked games, seats, life history, deck records) ---
        crate::handlers::tools::life::list_sessions,
        crate::handlers::tools::life::create_session,
        crate::handlers::tools::life::deck_records,
        crate::handlers::tools::life::play_stats,
        crate::handlers::tools::life::get_session,
        crate::handlers::tools::life::update_session,
        crate::handlers::tools::life::delete_session,
        crate::handlers::tools::life::finish_session,
        crate::handlers::tools::life::add_player,
        crate::handlers::tools::life::reorder_players,
        crate::handlers::tools::life::update_player,
        crate::handlers::tools::life::remove_player,
        crate::handlers::tools::life::adjust_life,
        crate::handlers::tools::life::undo_life_event,
        // --- Tools: leagues (roster, rounds/pairings, derived standings over life games) ---
        crate::handlers::tools::leagues::list_leagues,
        crate::handlers::tools::leagues::create_league,
        crate::handlers::tools::leagues::get_league,
        crate::handlers::tools::leagues::update_league,
        crate::handlers::tools::leagues::delete_league,
        crate::handlers::tools::leagues::add_league_player,
        crate::handlers::tools::leagues::update_league_player,
        crate::handlers::tools::leagues::remove_league_player,
        crate::handlers::tools::leagues::create_round,
        crate::handlers::tools::leagues::create_match,
        crate::handlers::tools::leagues::attach_match,
        crate::handlers::tools::leagues::delete_match,
        crate::handlers::tools::leagues::start_match,
        // --- Thermal printers (opt-in): list, print a server-rendered card or slip, previews, test print, raw raster, queue ---
        crate::handlers::printers::list_printers,
        crate::handlers::printers::print_card,
        crate::handlers::printers::preview_print,
        crate::handlers::printers::test_print,
        crate::handlers::printers::list_slips,
        crate::handlers::printers::preview_slip,
        crate::handlers::printers::print_slip,
        crate::handlers::printers::list_print_jobs,
        crate::handlers::printers::enqueue_print_job,
        crate::handlers::printers::cancel_print_job,
        // --- Public sharing (issues #361/#362/#363): handle-keyed public collection + decks ---
        crate::handlers::sharing::public_profile,
        crate::handlers::sharing::public_list,
        crate::handlers::sharing::public_summary,
        crate::handlers::sharing::public_sets,
        crate::handlers::sharing::public_set_drops,
        crate::handlers::sharing::public_set_subtypes,
        crate::handlers::sharing::public_products,
        crate::handlers::sharing::public_product_summary,
        crate::handlers::sharing::public_product_sets,
        crate::handlers::sharing::public_owned_counts,
        crate::handlers::sharing::public_decks,
        crate::handlers::sharing::public_deck,
        crate::handlers::sharing::public_deck_stats,
        crate::handlers::sharing::public_deck_odds,
        crate::handlers::sharing::public_deck_legality,
        crate::handlers::sharing::public_deck_bracket,
        crate::handlers::sharing::public_deck_tokens,
        crate::handlers::sharing::public_deck_mana,
        crate::handlers::sharing::public_deck_roles,
        crate::handlers::sharing::public_deck_goldfish,
        crate::handlers::sharing::public_deck_pricing,
        crate::handlers::sharing::public_deck_combos,
        crate::handlers::sharing::public_binders,
        crate::handlers::sharing::public_binder,
        // --- Public wish lists (issue #493): handle-keyed read-only mirror of the above ---
        crate::handlers::sharing::public_wishlist_list,
        crate::handlers::sharing::public_wishlist_summary,
        crate::handlers::sharing::public_wishlist_sets,
        crate::handlers::sharing::public_wishlist_set_drops,
        crate::handlers::sharing::public_wishlist_set_subtypes,
        crate::handlers::sharing::public_wishlist_products,
        crate::handlers::sharing::public_wishlist_product_summary,
        crate::handlers::sharing::public_wishlist_product_sets,
        crate::handlers::sharing::public_wishlist_owned_counts,
    ),
    components(schemas(
        // Leaf DTOs reachable from this module; the generic `Page<T>` / `DataBody<T>`
        // wrappers and the catalog DTOs living in private submodules are collected
        // automatically from the annotated path response bodies.
        crate::catalog::Game,
        crate::handlers::shared::CardResponse,
        crate::handlers::shared::CardDetailResponse,
        crate::handlers::shared::dto::PricesResponse,
        crate::handlers::shared::dto::CardFaceResponse,
        crate::handlers::shared::CollectionEntry,
        crate::handlers::shared::CollectionQuantities,
        crate::handlers::shared::CollectionSummary,
        crate::handlers::shared::BuyList,
        crate::handlers::shared::BuyListCard,
        crate::handlers::shared::BuyListProduct,
        crate::handlers::shared::SetQuantitiesRequest,
        crate::handlers::shared::AdjustQuantitiesRequest,
        crate::handlers::api_keys::CreateApiKeyRequest,
        crate::handlers::api_keys::CreatedApiKey,
        crate::handlers::api_keys::ApiKeyInfo,
        crate::handlers::api_keys::ApiKeyList,
    )),
    modifiers(&SecurityAddon),
    tags(
        (name = "Cards", description = "Card catalog: games, sets, cards, prices."),
        (name = "Search", description = "One query answered across cards, sets, sealed products, preconstructed decks and the rules-keyword glossary at once — the top matches of each kind, prefix matches first."),
        (name = "Sealed products", description = "Sealed products (boxes, bundles, decks) + prices + contents."),
        (name = "Collection", description = "The signed-in user's owned-card holdings (requires an API key)."),
        (name = "Wish list", description = "The signed-in user's wanted cards + sealed products (requires an API key)."),
        (name = "Decks", description = "The signed-in user's decks, folders, and sections (requires an API key)."),
        (name = "Binders", description = "The signed-in user's binders: page grids of card slots, one copy per slot — linked to the collection (each copy must be owned, or is added to it on request) or standalone, like a buy list to share (requires an API key)."),
        (name = "Preconstructed decks", description = "The published decklists that shipped with a set — Commander/Planeswalker/Challenger decks, Jumpstart themes, intro packs — and copying one into your own decks. Secret Lair drops are excluded: a drop is a product's contents, not a deck (see the sealed product endpoints)."),
        (name = "Public sharing", description = "Read-only, handle-addressed views of a user's public collection + decks (no authentication)."),
        (name = "Tools", description = "Play aids backed by the signed-in user's own rows — the life counter (tracked games, seats, life history, per-deck records) and leagues (a roster, rounds of pairings, and standings derived from the life-counter games) (requires an API key)."),
        (name = "Printers", description = "Thermal token printers paired to the account (opt-in: every route is a 404 unless the instance enables printers). List printers and their recent jobs, print a catalog card or a text-only slip (a tabletop helper such as The Monarch, or a custom token) — rendered on the server for the 58 mm strip — preview exactly what it would print, queue a test print or your own 1-bit raster, and cancel a queued job. Pairing, renaming and unpairing a printer are done in the app (session only)."),
        (name = "API keys", description = "Mint, list, and revoke the personal API keys that authenticate the public API."),
    )
)]
pub struct ApiDoc;

#[cfg(test)]
mod tests {
    use super::*;

    /// A malformed `#[openapi(...)]` attribute or an un-`ToSchema`-able DTO surfaces
    /// as a panic when the document is materialized; building it under test catches
    /// that at `cargo test` time rather than only when the route is first hit.
    #[test]
    fn openapi_spec_builds() {
        let doc = ApiDoc::openapi();
        // The security scheme modifier ran and the paths are present.
        let json = serde_json::to_value(&doc).expect("spec serializes to JSON");
        assert_eq!(
            json["openapi"].as_str().unwrap_or_default().get(0..3),
            Some("3.1")
        );
        assert!(
            json["paths"]["/api/games/{game}/cards"].is_object(),
            "list_cards path is documented"
        );
        assert!(
            json["components"]["securitySchemes"]["api_key"].is_object(),
            "api_key security scheme is registered"
        );
        assert!(
            json["components"]["securitySchemes"]["session"].is_object(),
            "session security scheme is registered (for key management)"
        );
        // The formerly-undocumented surfaces now appear (decks + handle-keyed sharing).
        assert!(
            json["paths"]["/api/decks/{game}/{deck_id}"].is_object(),
            "the deck detail path is documented"
        );
        assert!(
            json["paths"]["/api/u/{handle}/decks/{deck_id}"].is_object(),
            "the public deck path is documented"
        );
        // utoipa auto-collects the response/request DTO schemas reachable from those paths;
        // spot-check one leaf per newly-documented surface so a dangling $ref can't slip.
        for schema in [
            "DeckDetail",
            "DeckResponse",
            "ImportJobResponse",
            "CollectionMovers",
            "PublicProfile",
            "StatusResponse",
        ] {
            assert!(
                json["components"]["schemas"][schema].is_object(),
                "schema `{schema}` should be present in components.schemas"
            );
        }
    }

    /// The Scalar `/docs` sidebar labels each operation with its `summary`, which utoipa
    /// takes from the **first line** of the handler's doc comment (everything up to the
    /// first blank `///` line becomes the summary; the rest is the description). A handler
    /// whose doc comment is one long `` `GET /api/... -> …` `` paragraph — with no short
    /// title line — turns that whole paragraph into the sidebar label. Guard against it:
    /// every operation must carry a concise title summary. Fix a failure by prefixing the
    /// handler's doc comment with a short `/// Title` line followed by a blank `///` line.
    #[test]
    fn every_operation_has_a_concise_summary() {
        let json = serde_json::to_value(ApiDoc::openapi()).expect("spec serializes to JSON");
        let mut bad = Vec::new();
        for (path, item) in json["paths"].as_object().expect("spec has a paths object") {
            for (method, op) in item.as_object().expect("path item is an object") {
                let summary = op.get("summary").and_then(|v| v.as_str()).unwrap_or("");
                // A real title is short and is not the `METHOD /path -> …` description form.
                if summary.is_empty() || summary.chars().count() > 80 || summary.starts_with('`') {
                    bad.push(format!("{} {path} -> {summary:?}", method.to_uppercase()));
                }
            }
        }
        assert!(
            bad.is_empty(),
            "these operations lack a concise summary — prefix the handler doc comment with a \
             short `/// Title` line + a blank `///` line so the /docs sidebar reads well:\n{}",
            bad.join("\n")
        );
    }
}

/// Guards that the hand-maintained [`ApiDoc`] stays in sync with the router: every
/// `.route(...)` in `router.rs` must be either documented in [`ApiDoc`] or explicitly, and
/// with a stated reason, allow-listed. This is the safety net that would have caught the
/// decks/public-sharing/collection gaps this module was overhauled to close.
#[cfg(test)]
mod coverage_drift {
    use super::*;
    use std::collections::BTreeSet;

    /// `api/src/router.rs`, embedded at compile time. `include_str!` resolves relative to
    /// THIS file (`api/src/openapi.rs`), so the check runs from any working directory and
    /// recompiles whenever the router changes.
    const ROUTER_SRC: &str = include_str!("router.rs");

    /// Routes deliberately absent from the OpenAPI document, each with the reason it stays
    /// undocumented. Adding a `.route(...)` to `router.rs` without either a `#[utoipa::path]`
    /// wired into [`ApiDoc`] *or* an entry here fails
    /// `every_route_is_documented_or_allow_listed`. The `allow_list_*` guards keep this list
    /// from rotting. Everything a public/API-key consumer calls as JSON is documented; only
    /// these infrastructure / binary / SPA-session routes are intentionally excluded.
    const INTENTIONALLY_UNDOCUMENTED: &[(&str, &str)] = &[
        // --- Health probes / SPA runtime config: infra, not part of the public data API. ---
        ("/api/health", "liveness probe; not a data endpoint"),
        (
            "/api/ready",
            "database readiness probe; not a data endpoint",
        ),
        (
            "/api/config",
            "SPA bootstrap config (Turnstile site key); internal to the web app",
        ),
        (
            "/api/currencies",
            "SPA display exchange rates; internal to the web app",
        ),
        // --- Auth & account: the SPA's session/cookie flow. API-key *management*
        //     (`/api/auth/api-keys`) IS documented; everything else is sign-in plumbing. ---
        (
            "/api/auth/register",
            "email-first registration; SPA session flow",
        ),
        (
            "/api/auth/complete-registration",
            "email-first registration; SPA session flow",
        ),
        (
            "/api/auth/login",
            "sign-in; issues session JWT + refresh cookie, SPA session flow",
        ),
        (
            "/api/auth/refresh",
            "refresh-cookie rotation; SPA session flow",
        ),
        ("/api/auth/logout", "session teardown; SPA session flow"),
        ("/api/auth/me", "current-session identity; SPA session flow"),
        (
            "/api/auth/currency",
            "account display preference; SPA session flow",
        ),
        (
            "/api/auth/accent",
            "account display preference; SPA session flow",
        ),
        ("/api/auth/username", "handle claim; SPA session flow"),
        (
            "/api/auth/username/available",
            "handle availability check; SPA session flow",
        ),
        (
            "/api/auth/verify-email",
            "single-use email token; SPA session flow",
        ),
        (
            "/api/auth/resend-verification",
            "single-use email token; SPA session flow",
        ),
        (
            "/api/auth/forgot-password",
            "single-use email token; SPA session flow",
        ),
        (
            "/api/auth/reset-password",
            "single-use email token; SPA session flow",
        ),
        (
            "/api/auth/cli/authorize",
            "CLI browser sign-in: mints a one-time code for the SPA to relay; SPA/CLI session flow",
        ),
        (
            "/api/auth/cli/token",
            "CLI browser sign-in: exchanges the one-time code for a session; SPA/CLI session flow",
        ),
        // --- Price alerts (issue #525): a session-only SPA account/notifications feature.
        //     Session-only (never an API key), so — like the account preference endpoints
        //     above — they're part of the SPA flow, not the public API-key surface. ---
        (
            "/api/alerts",
            "price alerts: session-only SPA account/notifications feature",
        ),
        (
            "/api/alerts/channels",
            "alert notification settings: session-only SPA account feature",
        ),
        (
            "/api/alerts/channels/test",
            "send a test alert: session-only SPA account feature",
        ),
        (
            "/api/alerts/{id}",
            "price alert edit/delete: session-only SPA account feature",
        ),
        // --- The play table (the online manual game): session-only for the host's routes and
        //     token-authorized (never an API key) for the guest's, so — like the price alerts
        //     above — it is SPA surface rather than public API. The socket isn't JSON at all. ---
        (
            "/api/tools/{game}/play/rooms",
            "play table: session-only SPA feature",
        ),
        (
            "/api/tools/{game}/play/rooms/{code}",
            "play table: session-only SPA feature",
        ),
        (
            "/api/tools/{game}/play/rooms/{code}/join",
            "play table: seat-token authorized, session-only SPA feature",
        ),
        (
            "/api/tools/{game}/play/rooms/{code}/seats/{seat_id}",
            "play table: seat-token authorized, session-only SPA feature",
        ),
        (
            "/api/tools/{game}/play/rooms/{code}/seats/{seat_id}/deck",
            "play table: seat-token authorized, session-only SPA feature",
        ),
        (
            "/api/tools/{game}/play/rooms/{code}/seats/{seat_id}/ready",
            "play table: seat-token authorized, session-only SPA feature",
        ),
        (
            "/api/tools/{game}/play/rooms/{code}/ws",
            "WebSocket upgrade, not JSON",
        ),
        // --- Binary image proxies: return image/SVG bytes, not JSON. ---
        (
            "/api/games/{game}/sets/{code}/icon",
            "binary set-icon image, not JSON",
        ),
        (
            "/api/games/{game}/cards/{id}/image",
            "binary card image, not JSON",
        ),
        (
            "/api/games/{game}/products/{id}/image",
            "binary product image, not JSON",
        ),
        // --- The spec document itself. ---
        ("/api/openapi.json", "the OpenAPI document itself"),
        // --- Sitemaps: XML for crawlers — root canonical form plus the `/api/` aliases. ---
        ("/sitemap.xml", "XML sitemap index for crawlers, not JSON"),
        (
            "/sitemaps/{name}",
            "XML child sitemap for crawlers, not JSON",
        ),
        ("/api/sitemap.xml", "`/api/` alias of the XML sitemap index"),
        (
            "/api/sitemaps/{name}",
            "`/api/` alias of the XML child sitemap",
        ),
        // --- Optional dataset mirror (off by default): re-serves raw upstream datasets. ---
        (
            "/api/mirror/scryfall/bulk-data",
            "opt-in dataset mirror; not the public data API",
        ),
        ("/api/mirror/scryfall/sets", "opt-in dataset mirror"),
        ("/api/mirror/scryfall/file/{kind}", "opt-in dataset mirror"),
        (
            "/api/mirror/scryfall/sld-drops",
            "opt-in dataset mirror (Secret Lair drop snapshot)",
        ),
        (
            "/api/mirror/spellbook/combos",
            "opt-in dataset mirror (combo database snapshot)",
        ),
        (
            "/api/mirror/mtgjson/AllPrintings.json.gz",
            "opt-in dataset mirror (binary blob)",
        ),
        (
            "/api/mirror/tcgcsv/{*path}",
            "opt-in dataset mirror (proxy passthrough)",
        ),
        (
            "/api/mirror/fingerprints/{game}",
            "opt-in scanner fingerprint index",
        ),
        (
            "/api/mirror/currency",
            "opt-in dataset mirror (currency rate feed passthrough)",
        ),
        // --- The OAuth 2.1 authorization server (`OAUTH_ENABLED` or `MCP_ENABLED`, off by
        //     default). OAuth protocol plumbing with its own RFC-defined shapes and its own
        //     discovery documents, not the public JSON API (the description above says an
        //     API-resource access token is accepted wherever an API key is). ---
        (
            "/.well-known/oauth-authorization-server",
            "OAuth (RFC 8414) discovery document; opt-in",
        ),
        (
            "/.well-known/oauth-protected-resource",
            "OAuth (RFC 9728) protected-resource metadata for the MCP resource; opt-in",
        ),
        (
            "/.well-known/oauth-protected-resource/api/mcp",
            "OAuth (RFC 9728) MCP resource metadata, path-suffixed form; opt-in",
        ),
        (
            "/.well-known/oauth-protected-resource/api",
            "OAuth (RFC 9728) protected-resource metadata for the REST API resource; opt-in",
        ),
        (
            "/api/oauth/register",
            "OAuth (RFC 7591) dynamic client registration; opt-in",
        ),
        (
            "/api/oauth/token",
            "OAuth token endpoint (form-encoded, RFC 6749 errors); opt-in",
        ),
        (
            "/api/oauth/revoke",
            "OAuth (RFC 7009) token revocation (form-encoded, RFC 6749 errors); opt-in",
        ),
        (
            "/api/oauth/authorize/preview",
            "the SPA consent page's validation call; SPA session flow",
        ),
        (
            "/api/oauth/authorize",
            "the SPA consent page's approve/deny call; SPA session flow",
        ),
        (
            "/api/auth/oauth-grants",
            "the SPA's list of approved OAuth clients; SPA session flow",
        ),
        (
            "/api/auth/oauth-grants/{id}",
            "revoke one approved OAuth client; SPA session flow",
        ),
        // --- Thermal token printers (`PRINTERS_ENABLED`, opt-in). Pairing, rename and unpair
        //     are `SessionUser` (SPA session flow — a delegated credential never pairs or
        //     unpairs a device; listing and printing are documented); the device routes are the printer firmware's
        //     own protocol (`tcgp_` tokens only), specified in docs/api-contracts.md. ---
        (
            "/api/printers/pairing/preview",
            "the SPA's printer-pairing code preview; SPA session flow, opt-in",
        ),
        (
            "/api/printers/pairing/approve",
            "the SPA's printer-pairing approval; SPA session flow, opt-in",
        ),
        (
            "/api/printers/{id}",
            "rename / unpair a printer; SPA session flow, opt-in",
        ),
        (
            "/api/printers/assist",
            "the SPA's print assistant (a paid model call per request); session-only, opt-in",
        ),
        (
            "/api/printers/assist/transcribe",
            "the SPA's spoken print request (a paid transcription per clip); session-only, opt-in",
        ),
        (
            "/api/printers/device/pair",
            "printer firmware protocol: open a pairing; device-only, opt-in",
        ),
        (
            "/api/printers/device/token",
            "printer firmware protocol: collect the printer token; device-only, opt-in",
        ),
        (
            "/api/printers/device/jobs/next",
            "printer firmware protocol: long-poll for a job; device-only, opt-in",
        ),
        (
            "/api/printers/device/jobs/{job_id}/raster",
            "printer firmware protocol: a job's raw raster bytes; device-only, opt-in",
        ),
        (
            "/api/printers/device/jobs/{job_id}/ack",
            "printer firmware protocol: acknowledge a job; device-only, opt-in",
        ),
        // --- Life-counter devices (`LIFE_DEVICES_ENABLED`, opt-in). Listing, pairing, rename
        //     and unpair are `SessionUser` (SPA session flow — a delegated credential never
        //     sees or manages a device); the device routes are the life-counter firmware's own
        //     protocol (`tcgd_` tokens only), specified in docs/api-contracts.md. ---
        (
            "/api/life-devices",
            "the SPA's life-counter device list; SPA session flow, opt-in",
        ),
        (
            "/api/life-devices/pairing/preview",
            "the SPA's life-counter pairing code preview; SPA session flow, opt-in",
        ),
        (
            "/api/life-devices/pairing/approve",
            "the SPA's life-counter pairing approval; SPA session flow, opt-in",
        ),
        (
            "/api/life-devices/{id}",
            "rename / unpair a life counter; SPA session flow, opt-in",
        ),
        (
            "/api/life-devices/device/pair",
            "life-counter firmware protocol: open a pairing; device-only, opt-in",
        ),
        (
            "/api/life-devices/device/token",
            "life-counter firmware protocol: collect the device token; device-only, opt-in",
        ),
        (
            "/api/life-devices/device/games",
            "life-counter firmware protocol: list / start games; device-only, opt-in",
        ),
        (
            "/api/life-devices/device/games/{game_id}",
            "life-counter firmware protocol: read / long-poll a game; device-only, opt-in",
        ),
        (
            "/api/life-devices/device/games/{game_id}/players/{player_id}/life",
            "life-counter firmware protocol: change a seat's life; device-only, opt-in",
        ),
        (
            "/api/life-devices/device/games/{game_id}/voice/transcribe",
            "life-counter firmware protocol: a spoken print request into words (paid); device-only, opt-in",
        ),
        (
            "/api/life-devices/device/games/{game_id}/voice/assist",
            "life-counter firmware protocol: a print request into prints to confirm (paid); device-only, opt-in",
        ),
        (
            "/api/life-devices/device/voice/proposals/{proposal_id}/print",
            "life-counter firmware protocol: print one of its own proposals; device-only, opt-in",
        ),
        // --- Card displays (`CARD_DISPLAYS_ENABLED`, opt-in). Everything of the user's —
        //     sending a card included — is `SessionUser` (v1: no delegated credential reaches a
        //     display); the device routes are the card-display firmware's own protocol (`tcge_`
        //     tokens only), specified in docs/api-contracts.md. ---
        (
            "/api/card-displays",
            "the SPA's card-display list; SPA session flow, opt-in",
        ),
        (
            "/api/card-displays/pairing/preview",
            "the SPA's card-display pairing code preview; SPA session flow, opt-in",
        ),
        (
            "/api/card-displays/pairing/approve",
            "the SPA's card-display pairing approval; SPA session flow, opt-in",
        ),
        (
            "/api/card-displays/{id}",
            "rename / unpair a card display; SPA session flow, opt-in",
        ),
        (
            "/api/card-displays/{id}/card",
            "send a card to a display / clear it; SPA session flow, opt-in",
        ),
        (
            "/api/card-displays/{id}/preview",
            "the raster a display would show; SPA session flow, opt-in",
        ),
        (
            "/api/card-displays/device/pair",
            "card-display firmware protocol: open a pairing; device-only, opt-in",
        ),
        (
            "/api/card-displays/device/token",
            "card-display firmware protocol: collect the device token; device-only, opt-in",
        ),
        (
            "/api/card-displays/device/state",
            "card-display firmware protocol: read / long-poll what to show; device-only, opt-in",
        ),
        (
            "/api/card-displays/device/frames/{version}/raster",
            "card-display firmware protocol: the current frame's raw bytes; device-only, opt-in",
        ),
        (
            "/api/card-displays/device/frames/{version}/ack",
            "card-display firmware protocol: acknowledge a frame; device-only, opt-in",
        ),
        // --- The WEB_ROOT catch-all turning an unmatched `/api/*` into a JSON 404. ---
        (
            "/api/{*rest}",
            "combined-image 404 catch-all, not a real endpoint",
        ),
        // --- The WEB_ROOT catch-alls keeping unserved OAuth/OIDC discovery probes a 404
        // instead of the SPA's index.html (the real documents are listed above). ---
        (
            "/.well-known/oauth-authorization-server/{*rest}",
            "combined-image 404 catch-all for discovery probes, not a real endpoint",
        ),
        (
            "/.well-known/oauth-protected-resource/{*rest}",
            "combined-image 404 catch-all for discovery probes, not a real endpoint",
        ),
        (
            "/.well-known/openid-configuration",
            "combined-image 404 for OIDC discovery probes (never served), not a real endpoint",
        ),
        (
            "/.well-known/openid-configuration/{*rest}",
            "combined-image 404 for OIDC discovery probes (never served), not a real endpoint",
        ),
    ];

    /// Every `.route("<path>", …)` literal in `router.rs`, deduped. The regex captures only
    /// the FIRST string literal after `.route(`, so `get(h).post(h2)` chaining and any
    /// trailing `.layer(...)` are ignored; `\s*` spans the multi-line `.route(\n  "…",` calls.
    fn router_paths() -> BTreeSet<String> {
        let re = regex::Regex::new(r#"\.route\(\s*"(/[^"]*)""#).expect("valid route regex");
        re.captures_iter(ROUTER_SRC)
            .map(|c| c[1].to_string())
            .collect()
    }

    /// Every path documented in the built OpenAPI doc. utoipa emits `{param}` braces,
    /// byte-identical to axum 0.8, so the keys line up with the router literals directly.
    fn documented_paths() -> BTreeSet<String> {
        let spec = serde_json::to_value(ApiDoc::openapi()).expect("spec serializes to JSON");
        spec["paths"]
            .as_object()
            .expect("spec has a paths object")
            .keys()
            .cloned()
            .collect()
    }

    fn allow_list() -> BTreeSet<String> {
        INTENTIONALLY_UNDOCUMENTED
            .iter()
            .map(|(p, _)| (*p).to_string())
            .collect()
    }

    /// Guard the extractor itself: it must find a known route and a realistic count, so a
    /// broken regex that silently matches nothing can't make the drift check vacuously pass.
    #[test]
    fn router_paths_are_extracted() {
        let paths = router_paths();
        assert!(
            paths.contains("/api/games/{game}/cards"),
            "extractor should find a known route; got {paths:#?}"
        );
        assert!(
            paths.len() > 50,
            "expected the full route table (>50 routes), extracted {} — regex likely broke",
            paths.len()
        );
    }

    /// THE DRIFT GUARD. A new `.route(...)` must be documented in [`ApiDoc`] or listed in
    /// `INTENTIONALLY_UNDOCUMENTED`. Fails with the exact offending paths until one holds.
    #[test]
    fn every_route_is_documented_or_allow_listed() {
        let documented = documented_paths();
        let allowed = allow_list();
        let undocumented: Vec<String> = router_paths()
            .into_iter()
            .filter(|p| !documented.contains(p) && !allowed.contains(p))
            .collect();

        assert!(
            undocumented.is_empty(),
            "these routes in router.rs are neither documented in openapi.rs (add a \
             `#[utoipa::path]` on the handler and list it in `ApiDoc`'s `paths(...)`) nor in \
             the `INTENTIONALLY_UNDOCUMENTED` allow-list (add them there with a reason):\n{}",
            undocumented.join("\n")
        );
    }

    /// Keep the allow-list honest: no entry may name a route that no longer exists in
    /// router.rs (deleted/renamed — drop the entry) or that is now actually documented.
    #[test]
    fn allow_list_has_no_stale_entries() {
        let routes = router_paths();
        let documented = documented_paths();

        let missing: Vec<&str> = INTENTIONALLY_UNDOCUMENTED
            .iter()
            .map(|(p, _)| *p)
            .filter(|p| !routes.contains(*p))
            .collect();
        assert!(
            missing.is_empty(),
            "allow-list names routes that no longer exist in router.rs — remove them:\n{}",
            missing.join("\n")
        );

        let now_documented: Vec<&str> = INTENTIONALLY_UNDOCUMENTED
            .iter()
            .map(|(p, _)| *p)
            .filter(|p| documented.contains(*p))
            .collect();
        assert!(
            now_documented.is_empty(),
            "these allow-listed routes are now documented in openapi.rs — drop them from \
             `INTENTIONALLY_UNDOCUMENTED`:\n{}",
            now_documented.join("\n")
        );
    }

    /// Reverse direction: every documented path must map to a real route, so a typo'd
    /// `#[utoipa::path(path = "...")]` (documenting a route that doesn't exist) can't slip.
    #[test]
    fn documented_paths_all_exist_in_router() {
        let routes = router_paths();
        let phantom: Vec<String> = documented_paths()
            .into_iter()
            .filter(|p| !routes.contains(p))
            .collect();
        assert!(
            phantom.is_empty(),
            "openapi.rs documents paths with no matching `.route(...)` in router.rs \
             (mismatched `#[utoipa::path]` path string?):\n{}",
            phantom.join("\n")
        );
    }
}
