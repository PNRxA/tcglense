//! HTTP router assembly: all routes plus the shared middleware stack and state.
//! Kept out of `main` so integration tests can drive the exact same router (CORS,
//! error mapping, auth, cache headers) in-process via `tower`'s `oneshot`.

use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    handler::Handler,
    http::{HeaderMap, HeaderName, HeaderValue, Method, header},
    middleware::{from_fn, from_fn_with_state, map_response},
    response::{IntoResponse, Response},
    routing::{any, delete, get, patch, post, put},
};
use tower_http::{
    cors::{AllowCredentials, AllowOrigin, CorsLayer},
    services::ServeDir,
    trace::TraceLayer,
};

use crate::handlers::catalog::{
    almanac_color_pie, almanac_function_tags, almanac_records, almanac_timeline,
};

use crate::{
    config::Config,
    error::AppError,
    handlers::{
        account::delete_account,
        alerts::{
            create_alert, delete_alert, get_alert_channels, list_alerts, set_alert_channels,
            test_alert_channels, update_alert,
        },
        api_keys::{create_api_key, list_api_keys, revoke_api_key},
        auth::{
            complete_registration, forgot_password, login, logout, me, refresh, register,
            resend_verification, reset_password, set_accent, set_currency, set_username,
            username_available, verify_email,
        },
        binders::{
            add_binder_gaps_to_wishlist, arrange_binder, binder_gaps_buy_list,
            binders_containing_card, clear_binder_reservation, clear_binder_reservations,
            create_binder, delete_binder, fill_binder_reservations, get_binder, import_binder,
            list_binders, move_binder_card, place_binder_cards, preview_binder_import,
            remove_binder_card, reserve_binder_slots, update_binder,
        },
        cache::{
            conditional_request_layer, no_store_layer, public_cache_layer,
            public_holdings_cache_layer,
        },
        card_displays::{
            MAX_CARD_DISPLAY_REQUEST_BYTES,
            card::{
                clear_card as clear_display_card, preview_card as preview_display_card,
                send_card as send_display_card,
            },
            device::{
                ack_frame as card_display_ack, frame_raster as card_display_raster,
                pair as card_display_pair, state as card_display_state,
                token as card_display_token,
            },
            manage::{list_card_displays, rename_card_display, unpair_card_display},
            pairing::{
                approve_pairing as approve_card_display_pairing,
                preview_pairing as preview_card_display_pairing,
            },
        },
        catalog::{
            artist_stats, card_art_tags, card_combos, card_image, card_names, card_oracle_tags,
            card_prices, card_prints, card_rulings, card_sealed, export_cards, export_set_cards,
            get_card, get_product, get_rule, get_set, ingest_status, list_art_tags, list_cards,
            list_games, list_keywords, list_oracle_tags, list_products, list_releases, list_rules,
            list_set_cards, list_set_drops, list_set_subtypes, list_sets, market_trends,
            open_product, preview_cards, product_card_sections, product_cards, product_containers,
            product_contents, product_ev, product_facets, product_image, product_prices,
            reprint_stats, scan_cards, set_icon, set_stats,
        },
        cli_auth::{cli_authorize, cli_token},
        collection::{
            MAX_CSV_UPLOAD_BYTES, adjust_collection_entry, buildable_precon,
            buildable_precon_buy_list, buildable_precons, collection_breakdown, collection_movers,
            collection_product_counts, collection_product_summary, collection_set_drops,
            collection_set_subtypes, collection_sets, collection_summary, collection_value_change,
            collection_value_history, export_collection, export_collection_cards,
            get_collection_entry, get_collection_product_entry, get_import_job, import_collection,
            import_collection_csv, import_collection_text, list_collection,
            list_collection_product_sets, list_collection_products, owned_counts,
            set_collection_entry, set_collection_product_entry,
        },
        config::public_config,
        currency::currency_rates,
        decks::{
            MAX_DECK_UPLOAD_BYTES, add_deck_to_collection, add_public_deck_to_collection,
            change_deck_card_printing, copy_deck, copy_public_deck, create_deck,
            create_deck_snapshot, create_folder, create_section, deck_bracket, deck_combos,
            deck_from_opening, deck_goldfish, deck_legality, deck_mana, deck_odds, deck_pricing,
            deck_roles, deck_stats, deck_suggestions, deck_tokens, decks_containing_card,
            delete_deck, delete_folder, delete_section, delete_snapshot, diff_deck, diff_snapshot,
            export_deck, get_deck, get_snapshot, import_deck, list_deck_formats, list_decks,
            list_folders, list_snapshots, move_deck_card, move_deck_to_folder, needed_buy_list,
            needed_cards, reorder_sections, restore_snapshot, set_deck_card, set_deck_visibility,
            shared_cards, update_deck, update_folder, update_section,
        },
        health::{health, maintenance, maintenance_ready, ready},
        life_devices::{
            MAX_LIFE_DEVICE_REQUEST_BYTES,
            device::{
                change_life as life_device_change_life, create_game as life_device_create_game,
                list_games as life_device_list_games, pair as life_device_pair,
                read_game as life_device_read_game, token as life_device_token,
            },
            manage::{list_life_devices, rename_life_device, unpair_life_device},
            pairing::{
                approve_pairing as approve_life_device_pairing,
                preview_pairing as preview_life_device_pairing,
            },
            voice::{
                MAX_ASSIST_REQUEST_BYTES, assist as life_device_assist, print as life_device_print,
                transcribe as life_device_transcribe,
            },
        },
        mirror::{
            currency_proxy, fingerprint_index, mtgjson_all_printings, scryfall_bulk_data,
            scryfall_file, scryfall_sets, scryfall_sld_drops, spellbook_combos, tcgcsv_proxy,
        },
        oauth::{
            api_protected_resource_metadata, authorization_server_metadata, authorize,
            authorize_preview, list_oauth_grants, protected_resource_metadata,
            register::MAX_REGISTRATION_BYTES, register_client, revoke as oauth_revoke,
            revoke::MAX_REVOKE_REQUEST_BYTES, revoke_oauth_grant, token as oauth_token,
            token::MAX_TOKEN_REQUEST_BYTES,
        },
        openapi::openapi_json,
        precons::{
            add_precon_to_collection, card_precons, copy_precon_deck, get_precon,
            list_precon_groups, list_precons, precon_bracket, precon_catalog_stats, precon_combos,
            precon_facets, precon_goldfish, precon_legality, precon_mana, precon_odds,
            precon_roles, precon_stats, precon_tokens,
        },
        printers::{
            MAX_PRINT_JOB_REQUEST_BYTES, MAX_PRINTER_REQUEST_BYTES,
            device::{
                ack_job as printer_ack_job, job_raster as printer_job_raster,
                next_job as printer_next_job, pair as printer_pair, token as printer_token,
            },
            jobs::{cancel_print_job, enqueue_print_job, list_print_jobs},
            manage::{list_printers, rename_printer, unpair_printer},
            pairing::{approve_pairing, preview_pairing},
            print::{preview_print, print_card, test_print},
            slips::{list_slips, preview_slip, print_slip},
        },
        search::universal_search,
        sharing::{
            get_collection_visibility, get_wishlist_visibility, public_binder, public_binders,
            public_deck, public_deck_bracket, public_deck_combos, public_deck_goldfish,
            public_deck_legality, public_deck_mana, public_deck_odds, public_deck_pricing,
            public_deck_roles, public_deck_stats, public_deck_tokens, public_decks, public_list,
            public_owned_counts, public_product_sets, public_product_summary, public_products,
            public_profile, public_set_drops, public_set_subtypes, public_sets, public_summary,
            public_wishlist_list, public_wishlist_owned_counts, public_wishlist_product_sets,
            public_wishlist_product_summary, public_wishlist_products, public_wishlist_set_drops,
            public_wishlist_set_subtypes, public_wishlist_sets, public_wishlist_summary,
            set_collection_visibility, set_wishlist_visibility,
        },
        sitemap::{sitemap_child, sitemap_index},
        spa::serve_document,
        tools::leagues::{
            add_league_player, attach_match, create_league, create_match, create_round,
            delete_league, delete_match, get_league, list_leagues, remove_league_player,
            start_match, update_league, update_league_player,
        },
        tools::life::{
            add_player, adjust_life, create_session, deck_records, delete_session, finish_session,
            get_session, list_sessions, play_stats, remove_player, reorder_players,
            undo_life_event, update_player, update_session,
        },
        tools::play::{
            create_room, delete_room, get_room, join_room, leave_seat, list_rooms, load_seat_deck,
            room_socket, set_seat_ready,
        },
        wishlist::{
            adjust_wishlist_entry, export_wishlist_cards, get_wishlist_entry,
            get_wishlist_product_entry, list_wishlist, list_wishlist_product_sets,
            list_wishlist_products, set_wishlist_entry, set_wishlist_product_entry,
            wishlist_breakdown, wishlist_buy_list, wishlist_counts, wishlist_product_counts,
            wishlist_product_summary, wishlist_set_drops, wishlist_set_subtypes, wishlist_sets,
            wishlist_summary,
        },
    },
    print_assistant::voice::MAX_AUDIO_BYTES,
    state::AppState,
};

/// The Vite dev server's origin: the one origin allowed to send the refresh cookie.
const DEV_ORIGIN: HeaderValue = HeaderValue::from_static("http://localhost:5173");

/// How long the packaged app may reuse a preflight answer. Without it a browser forgets one
/// after about 5 seconds, so most of the app's calls would cost a second round trip. 10 minutes
/// is the most Safari's engine honours, and as long as a removed origin can keep a stale answer.
const PREFLIGHT_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(600);

/// CORS layer: the Vite dev origin with credentials, plus any `CORS_ALLOWED_ORIGINS`
/// (the packaged app's webview origins) **without** them.
///
/// `allow_credentials` is required for the dev origin because the browser sends the refresh
/// cookie (`credentials: 'include'`) on cross-origin refresh/logout; it is valid there
/// because the origin is an explicit value, never a wildcard. A configured origin never gets
/// `Access-Control-Allow-Credentials`: it authenticates with a bearer token it holds itself,
/// so the browser refuses it any response to a request that carried the user's cookie.
///
/// With nothing configured the layer is a constant, so every response keeps the exact headers
/// it had before the setting existed. With origins configured, the origin and the credentials
/// are decided per request, and an unlisted origin is told nothing.
fn cors_layer(config: &Config) -> CorsLayer {
    let layer = CorsLayer::new()
        // `X-Play-Seat` is the play table's per-seat credential (`tokens::SEAT_HEADER`): a
        // guest's seat is proved by a header, not a cookie or a bearer, so the direct
        // cross-origin dev mode (`VITE_API_URL` at a different origin — see
        // `docs/operations.md`) cannot join a table or load a deck without it being allowed
        // on the preflight.
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-play-seat"),
        ]);
    let mut methods = vec![
        Method::GET,
        Method::POST,
        Method::PUT,
        Method::DELETE,
        Method::OPTIONS,
    ];

    if config.cors_allowed_origins.is_empty() {
        return layer
            .allow_methods(methods)
            .allow_origin(DEV_ORIGIN)
            .allow_credentials(true);
    }

    // The app calls every route the site does, and binders, leagues and devices use `PATCH`.
    methods.push(Method::PATCH);
    let app_origins = config.cors_allowed_origins.clone();
    layer
        .max_age(PREFLIGHT_MAX_AGE)
        .allow_methods(methods)
        .allow_origin(AllowOrigin::predicate(move |origin, request| {
            origin == DEV_ORIGIN
                || (open_to_app_origins(request.uri.path())
                    && app_origins
                        .iter()
                        .any(|o| o.as_bytes() == origin.as_bytes()))
        }))
        .allow_credentials(AllowCredentials::predicate(|origin, _| {
            origin == DEV_ORIGIN
        }))
}

/// Whether `CORS_ALLOWED_ORIGINS` applies to `path`: the first-party REST API only. The MCP
/// endpoint and the OAuth endpoints third-party clients call (discovery under `/.well-known`,
/// registration, token, revocation) stay closed to browser pages, as do the page documents.
fn open_to_app_origins(path: &str) -> bool {
    path.starts_with("/api/")
        && !matches!(
            path,
            "/api/mcp" | "/api/oauth/register" | "/api/oauth/token" | "/api/oauth/revoke"
        )
}

/// Minimal router used during planned maintenance. It deliberately does not merge
/// the application routes or static-SPA fallback: only process liveness stays up,
/// readiness drains the instance, and every other request gets a non-cacheable 503.
fn build_maintenance_router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/ready", get(maintenance_ready))
        // The cached SPA's boot-time maintenance check. Keep this one application
        // endpoint live; it carries `maintenance_mode: true` and remains no-store.
        .route("/api/config", get(public_config))
        .fallback(maintenance)
        .layer(map_response(no_store_layer))
        .layer(cors_layer(&state.config))
        .layer(TraceLayer::new_for_http())
        .layer(from_fn(security_headers_middleware))
        .with_state(state)
}

/// Build the application router: all routes plus the shared middleware stack and
/// state. Split out of `main` so integration tests can drive the exact same
/// router (CORS, error mapping, auth) in-process via `tower`'s `oneshot`.
pub fn build_router(state: AppState) -> Router {
    if state.config.maintenance_mode {
        tracing::warn!(
            "MAINTENANCE_MODE enabled; serving liveness only and rejecting application traffic"
        );
        return build_maintenance_router(state);
    }

    // Per-user, live, and side-effecting routes: auth (access tokens + Set-Cookie)
    // and the import-status route the SPA polls for live progress. These must never
    // be stored by the browser or a shared cache, so every response gets
    // `Cache-Control: no-store` (see `handlers::cache`).
    let private = Router::new()
        .route("/api/health", get(health))
        .route("/api/ready", get(ready))
        // Public runtime config for the SPA (the Turnstile site key). no-store: it
        // only changes on redeploy and must not be cached per-user/stale.
        .route("/api/config", get(public_config))
        // Daily reference rates used for display-only conversion. The service caches one
        // upstream snapshot process-wide and serves the last good copy through outages.
        .route("/api/currencies", get(currency_rates))
        .route("/api/auth/register", post(register))
        // Finishes an email-first registration: consumes the emailed completion
        // token, sets the first password, and signs the account in.
        .route(
            "/api/auth/complete-registration",
            post(complete_registration),
        )
        .route("/api/auth/login", post(login))
        .route("/api/auth/refresh", post(refresh))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me))
        // Set/change the username + a live availability check for the "choose a
        // username" dialog (issue #362). Both authed; the setter is `WritableUser`
        // (a read-only API key can't claim a handle).
        .route("/api/auth/username", put(set_username))
        .route("/api/auth/currency", put(set_currency))
        .route("/api/auth/accent", put(set_accent))
        .route("/api/auth/username/available", get(username_available))
        // API-key management for the public API (issue #284). Session-only (a key
        // cannot manage keys — SessionUser rejects an API-key credential), so these
        // sit in the private group for `no-store` + the per-user rate limit.
        .route(
            "/api/auth/api-keys",
            get(list_api_keys).post(create_api_key),
        )
        .route("/api/auth/api-keys/{id}", delete(revoke_api_key))
        // CLI browser (loopback) sign-in (RFC 8252 + PKCE): the SPA mints a
        // one-time code for the signed-in user (`SessionUser`, like key
        // management — an API key can't bootstrap a new session), and the CLI
        // exchanges it (with its PKCE verifier) for a normal session at
        // `/token`. The exchange is unauthenticated (the code + verifier are the
        // credential) and per-IP rate-limited via the `Token` class below.
        .route("/api/auth/cli/authorize", post(cli_authorize))
        .route("/api/auth/cli/token", post(cli_token))
        // Email verification + password reset: single-use emailed tokens. All
        // unauthenticated POSTs; the lookup-by-email ones answer generically.
        .route("/api/auth/verify-email", post(verify_email))
        .route("/api/auth/resend-verification", post(resend_verification))
        .route("/api/auth/forgot-password", post(forgot_password))
        .route("/api/auth/reset-password", post(reset_password))
        // Delete the account and everything it owns. Session-only, the password typed again;
        // the login route's per-IP class plus the per-user Credential class.
        .route("/api/auth/account/delete", post(delete_account))
        .route("/api/games/{game}/status", get(ingest_status))
        // Visual card scanner: identify a photographed card from its client-computed
        // perceptual hash (only the 32-byte fingerprint is uploaded, never the image).
        // Auth-gated + no-store; a per-request POST body, so never CDN-cacheable.
        .route("/api/games/{game}/scan", post(scan_cards))
        // Per-user card collections: reads + upserts of how many copies a signed-in
        // user owns, per game. Authenticated (via AuthUser) and no-store.
        .route("/api/collection/{game}", get(list_collection))
        .route("/api/collection/{game}/summary", get(collection_summary))
        // Per-game public-sharing toggle (issues #361/#362): read the current state and
        // enable/disable. `visibility` is a new static sibling under
        // `/api/collection/{game}` (static wins over `/cards/{id}` in axum). The setter is
        // `WritableUser` (a read-only key is 403); enabling without a username is a 409.
        .route(
            "/api/collection/{game}/visibility",
            get(get_collection_visibility).put(set_collection_visibility),
        )
        // The user's total collection value over time (the current basket re-priced from
        // historic snapshots) — the collection's answer to the per-card price chart.
        .route(
            "/api/collection/{game}/value-history",
            get(collection_value_history),
        )
        // The basket's movement since the previous daily capture — the headline delta beside
        // the landing's total value (cards, sealed and both), two point-seeks per held item.
        .route(
            "/api/collection/{game}/value-change",
            get(collection_value_change),
        )
        // The biggest 1d / 7d / 30d / 1y / 2y / 3y / all-time gain & loss movements across
        // the user's owned cards (per-unit price change × copies held).
        .route("/api/collection/{game}/movers", get(collection_movers))
        // Where the collection's value sits — by rarity / colour / type / finish + the top
        // holdings by held value (issue #680); the third analytics-cached scan.
        .route(
            "/api/collection/{game}/breakdown",
            get(collection_breakdown),
        )
        // "What can I build" (issue #762): the game's precons ranked by how much of each the
        // collection holds, and one precon's missing cards (+ as a buy list). Separate authed
        // reads — the public precon payload never carries a per-user field. Analytics class.
        .route(
            "/api/collection/{game}/buildable/precons",
            get(buildable_precons),
        )
        .route(
            "/api/collection/{game}/buildable/precons/{slug}",
            get(buildable_precon),
        )
        .route(
            "/api/collection/{game}/buildable/precons/{slug}/buy-list",
            get(buildable_precon_buy_list),
        )
        // The sets a user owns cards in — the collection's per-set landing (mirrors the
        // catalog's game -> sets view), each dressed with catalog metadata + owned counts.
        .route("/api/collection/{game}/sets", get(collection_sets))
        // A drop-grouped owned set (e.g. Secret Lair) broken into Secret Lair drops,
        // paginated by drop — the collection mirror of the catalog's set-drops endpoint,
        // scoped to what the user owns.
        .route(
            "/api/collection/{game}/sets/{code}/drops",
            get(collection_set_drops),
        )
        // The same owned set grouped by card sub-type (treatment) — the collection mirror
        // of the catalog's set-subtypes endpoint, scoped to what the user owns.
        .route(
            "/api/collection/{game}/sets/{code}/subtypes",
            get(collection_set_subtypes),
        )
        // Batch owned-counts lookup for the browse-grid badges (external ids in, owned
        // counts out). POST so a big page's id list can't blow the URL length.
        .route("/api/collection/{game}/owned", post(owned_counts))
        // Download the whole collection as a provider-shaped CSV (Archidekt or Moxfield)
        // — the inverse of the CSV upload, and a re-importable round trip.
        .route("/api/collection/{game}/export", get(export_collection))
        // The owned-card search's whole result set as a `.txt` download — the collection
        // browse's mirror of the catalog's card-search export. `export` is a static
        // segment, so it wins over `/cards/{id}` in axum and can never be read as a
        // card id (the same precedence the catalog's `/cards/export` relies on).
        .route(
            "/api/collection/{game}/cards/export",
            get(export_collection_cards),
        )
        // Import a collection from an external provider (Archidekt or Moxfield). Always a
        // one-off: nothing is remembered, so every import states its own source and mode.
        .route("/api/collection/{game}/import", post(import_collection))
        // File upload / pasted text: the raw content is the request body, so these routes
        // override axum's default 2 MB body limit with our own (larger, but still bounded)
        // cap. The limit is layered on just these method-routers so no other route's body
        // ceiling changes. Both accept any supported export shape (ManaBox / Archidekt /
        // Moxfield / Mythic Tools CSV, or a plain-text card list) — they differ only in how
        // the content arrives.
        .route(
            "/api/collection/{game}/import/csv",
            post(import_collection_csv).layer(DefaultBodyLimit::max(MAX_CSV_UPLOAD_BYTES)),
        )
        .route(
            "/api/collection/{game}/import/text",
            post(import_collection_text).layer(DefaultBodyLimit::max(MAX_CSV_UPLOAD_BYTES)),
        )
        .route(
            "/api/collection/{game}/import/jobs/{job_id}",
            get(get_import_job),
        )
        .route(
            "/api/collection/{game}/cards/{id}",
            get(get_collection_entry).put(set_collection_entry),
        )
        // The additive twin of the PUT above: move the counts *by* a signed delta,
        // atomically (`handlers::shared::holdings_adjust`). Same group, same `WritableUser`
        // gate, same General per-user rate class (`UserRoute::from_path` default).
        .route(
            "/api/collection/{game}/cards/{id}/adjust",
            post(adjust_collection_entry),
        )
        // Sealed-product holdings (#435): parallel to the wish-list product routes, but
        // backed by an independent collection table. `/owned` remains a read despite POST.
        .route(
            "/api/collection/{game}/products",
            get(list_collection_products),
        )
        .route(
            "/api/collection/{game}/products/summary",
            get(collection_product_summary),
        )
        // Every set the user owns sealed products in (newest first), each an aggregate tile
        // the SPA drills into via `?set=` on the flat list. A static sibling of
        // `/products/{id}` — static segments win in axum (same guarantee as the catalog's
        // `/products/facets`), so `sets` is never swallowed by a product id.
        .route(
            "/api/collection/{game}/products/sets",
            get(list_collection_product_sets),
        )
        .route(
            "/api/collection/{game}/products/owned",
            post(collection_product_counts),
        )
        .route(
            "/api/collection/{game}/products/{id}",
            get(get_collection_product_entry).put(set_collection_product_entry),
        )
        // Per-user wish lists: the collection's "want" twin (same holding shape and
        // routes, minus import/sync — a wish list has nothing to import). Authenticated
        // (via AuthUser) and no-store. Registered before the rate-limit layers below so
        // the per-user limiter wraps these routes too.
        .route("/api/wishlist/{game}", get(list_wishlist))
        // Per-game wish-list public-sharing toggle (issue #493): read the current state and
        // enable/disable. `visibility` is a static sibling of `/cards/{id}` etc. (static wins
        // in axum), mirroring the collection's `/api/collection/{game}/visibility`.
        .route(
            "/api/wishlist/{game}/visibility",
            get(get_wishlist_visibility).put(set_wishlist_visibility),
        )
        .route("/api/wishlist/{game}/summary", get(wishlist_summary))
        // The collection breakdown's twin (issue #680): what buying the list costs, sliced.
        .route("/api/wishlist/{game}/breakdown", get(wishlist_breakdown))
        .route("/api/wishlist/{game}/sets", get(wishlist_sets))
        .route(
            "/api/wishlist/{game}/sets/{code}/drops",
            get(wishlist_set_drops),
        )
        // The same wanted set grouped by card sub-type (treatment) — the wish-list mirror
        // of the catalog's set-subtypes endpoint, scoped to what the user wants.
        .route(
            "/api/wishlist/{game}/sets/{code}/subtypes",
            get(wishlist_set_subtypes),
        )
        // Batch wanted-counts lookup for the browse-grid badges/ghosts (external ids
        // in, wanted counts out). POST so a big page's id list can't blow the URL
        // length. `/counts`, not `/owned` — a wish list doesn't track ownership.
        .route("/api/wishlist/{game}/counts", post(wishlist_counts))
        // The shopping list behind "Buy all" (issue #292): the wanted cards (+ sealed
        // products, unfiltered) as bulk-buy rows with TCGplayer ids. A read, so any
        // `tcgl_` key may call it.
        .route("/api/wishlist/{game}/buy-list", get(wishlist_buy_list))
        // The wanted-card search's whole result set as a `.txt` download — the wish-list
        // twin of the collection's `/cards/export` (static segment, so it never collides
        // with `/cards/{id}`).
        .route(
            "/api/wishlist/{game}/cards/export",
            get(export_wishlist_cards),
        )
        .route(
            "/api/wishlist/{game}/cards/{id}",
            get(get_wishlist_entry).put(set_wishlist_entry),
        )
        // The wish-list twin of the collection's additive `/adjust` (same shared core).
        .route(
            "/api/wishlist/{game}/cards/{id}/adjust",
            post(adjust_wishlist_entry),
        )
        // Sealed-product wants (issue #364): the wish list holds sealed products in its
        // own table and routes, independently from the collection product table (#435).
        // `products` is a new static segment — no conflict with `/cards/{id}`, `/summary`,
        // `/sets`, or `/counts`.
        .route("/api/wishlist/{game}/products", get(list_wishlist_products))
        // Static siblings of `/products/{id}` — static segments win in axum (same guarantee
        // as the catalog's `/products/facets`), so neither is ever swallowed by a product id:
        // the sealed wish-list summary, and the batch wanted-counts lookup for the
        // product-tile badges (POST like `/counts`; absent ids mean "not wanted").
        .route(
            "/api/wishlist/{game}/products/summary",
            get(wishlist_product_summary),
        )
        // Every set the user wants sealed products in (newest first), each an aggregate tile
        // the SPA drills into via `?set=` on the flat list — another static sibling of
        // `/products/{id}`, never swallowed by a product id.
        .route(
            "/api/wishlist/{game}/products/sets",
            get(list_wishlist_product_sets),
        )
        .route(
            "/api/wishlist/{game}/products/counts",
            post(wishlist_product_counts),
        )
        .route(
            "/api/wishlist/{game}/products/{id}",
            get(get_wishlist_product_entry).put(set_wishlist_product_entry),
        )
        // Per-user decks (issues #363/#389): a user has many named decks per game, organised
        // into folders (deck level) and sections (card level), so the routes nest a
        // `{deck_id}` deeper than the flat collection/wishlist. Authenticated (AuthUser
        // reads, WritableUser writes) and no-store. Static segments (`folders`, `sections`,
        // `reorder`, `folder`, `visibility`, `move`) win over the dynamic ids in axum, so
        // none collide — same guarantee as the catalog's `/products/facets`.
        .route("/api/decks/{game}", get(list_decks).post(create_deck))
        // A deck import is inline (one provider object or one uploaded file), but the
        // JSON body may carry a sizeable CSV/text export, so give only this route the
        // same bounded 16 MiB ceiling as collection CSV upload.
        .route(
            "/api/decks/{game}/import",
            post(import_deck).layer(DefaultBodyLimit::max(MAX_DECK_UPLOAD_BYTES)),
        )
        // Save a simulated sealed opening as a deck (issue #763): re-runs the seeded `/open`
        // engine and writes the pool through the deck clone seam. Up to 1,200 cards in one
        // transaction, so it rides the Import class (`UserRoute::from_path`). Static
        // `from-opening` wins over the sibling `{deck_id}` routes.
        .route("/api/decks/{game}/from-opening", post(deck_from_opening))
        .route(
            "/api/decks/{game}/folders",
            get(list_folders).post(create_folder),
        )
        .route(
            "/api/decks/{game}/folders/{folder_id}",
            put(update_folder).delete(delete_folder),
        )
        // Cards the caller's decks collectively need beyond their collection (issue #499).
        // Static `needed` wins over the dynamic `{deck_id}` below, like `folders`/`import`.
        .route("/api/decks/{game}/needed", get(needed_cards))
        // The same shortfall as bulk-buy rows (issue #292's deck half); a read, so any
        // `tcgl_` key may call it.
        .route("/api/decks/{game}/needed/buy-list", get(needed_buy_list))
        // Held cards the caller's decks contend for (issue #762) — read-only, per-user
        // Analytics class. Static `shared-cards` wins over `{deck_id}`, like `needed`.
        .route("/api/decks/{game}/shared-cards", get(shared_cards))
        // The caller's decks containing a card (any printing) — the card page's "in your
        // decks" panel. Static `containing` wins over `{deck_id}`, like `needed` above.
        .route(
            "/api/decks/{game}/containing/{id}",
            get(decks_containing_card),
        )
        .route(
            "/api/decks/{game}/{deck_id}",
            get(get_deck).put(update_deck).delete(delete_deck),
        )
        .route(
            "/api/decks/{game}/{deck_id}/folder",
            put(move_deck_to_folder),
        )
        .route(
            "/api/decks/{game}/{deck_id}/visibility",
            put(set_deck_visibility),
        )
        .route("/api/decks/{game}/{deck_id}/export", get(export_deck))
        // Duplicate one of the caller's own decks (issue #674): the same clone the public copy
        // below makes, without publishing first. A `WritableUser` write like every deck write.
        .route("/api/decks/{game}/{deck_id}/copy", post(copy_deck))
        // …and diff it against another of the caller's decks: a read of two decks the caller
        // owns, so `AuthUser` (a read-only key may call it). Static `diff` is a deeper path
        // than the analysis reads beside it, so nothing collides.
        .route(
            "/api/decks/{game}/{deck_id}/diff/{other_id}",
            get(diff_deck),
        )
        // Snapshots and restore (issue #764): private to the owner (never mirrored under
        // `/api/u/{handle}`), reads `AuthUser`, writes (take / restore / delete) `WritableUser`;
        // every route `load_deck`s and then scopes the snapshot by that deck.
        .route(
            "/api/decks/{game}/{deck_id}/snapshots",
            get(list_snapshots).post(create_deck_snapshot),
        )
        .route(
            "/api/decks/{game}/{deck_id}/snapshots/{snapshot_id}",
            get(get_snapshot).delete(delete_snapshot),
        )
        .route(
            "/api/decks/{game}/{deck_id}/snapshots/{snapshot_id}/diff",
            get(diff_snapshot),
        )
        .route(
            "/api/decks/{game}/{deck_id}/snapshots/{snapshot_id}/restore",
            post(restore_snapshot),
        )
        // Add the deck's cards to the caller's collection, on top of what they own ("I bought
        // this"). A write on the collection addressed by the deck it reads — filed here with
        // the deck's other actions (`export`, `visibility`, `copy`) rather than under
        // `/api/collection`, which has no deck axis; `WritableUser`, like every deck write.
        .route(
            "/api/decks/{game}/{deck_id}/collection",
            post(add_deck_to_collection),
        )
        // Deck analysis (issue #596): composition + draw odds, the legality verdict, the
        // estimated Commander bracket, the tokens the deck makes, a seeded goldfish
        // hand, and the pricing breakdown (issue #672). All are reads of a deck
        // the caller already owns, so they take `AuthUser` (a read-only key may call them)
        // and are `GET`s — the goldfish carries its whole state in the query string rather
        // than a table, so a hand is reproducible from a URL by a CLI as easily as by the SPA.
        .route("/api/decks/{game}/{deck_id}/stats", get(deck_stats))
        // Group draw odds (issue #763): the stats read's question widened to several
        // conditions on groups of cards, combined with AND — exact, bounded, a `GET` like it.
        .route("/api/decks/{game}/{deck_id}/odds", get(deck_odds))
        .route("/api/decks/{game}/{deck_id}/legality", get(deck_legality))
        .route("/api/decks/{game}/{deck_id}/bracket", get(deck_bracket))
        .route("/api/decks/{game}/{deck_id}/tokens", get(deck_tokens))
        .route("/api/decks/{game}/{deck_id}/mana", get(deck_mana))
        .route("/api/decks/{game}/{deck_id}/roles", get(deck_roles))
        .route("/api/decks/{game}/{deck_id}/goldfish", get(deck_goldfish))
        .route("/api/decks/{game}/{deck_id}/pricing", get(deck_pricing))
        // Combos (issue #683): the Commander Spellbook combos the deck can assemble, and the
        // ones it is a card short of — the same read shape as the eight above.
        .route("/api/decks/{game}/{deck_id}/combos", get(deck_combos))
        // …and the cards the caller already owns that the deck could play (issue #684). The
        // one analysis read with no public mirror: it reads the caller's collection.
        .route(
            "/api/decks/{game}/{deck_id}/suggestions",
            get(deck_suggestions),
        )
        .route("/api/decks/{game}/{deck_id}/sections", post(create_section))
        .route(
            "/api/decks/{game}/{deck_id}/sections/reorder",
            put(reorder_sections),
        )
        .route(
            "/api/decks/{game}/{deck_id}/sections/{section_id}",
            put(update_section).delete(delete_section),
        )
        .route("/api/decks/{game}/{deck_id}/cards/{id}", put(set_deck_card))
        .route(
            "/api/decks/{game}/{deck_id}/cards/{id}/move",
            put(move_deck_card),
        )
        .route(
            "/api/decks/{game}/{deck_id}/cards/{id}/printing",
            put(change_deck_card_printing),
        )
        // Copy someone's public deck into the caller's own decks (issue #502). The source is
        // addressed by the owner's handle + deck id (like the public read), but this is an
        // authenticated write — so it lives in this `private`, no-store group, not the
        // CDN-cached `public_holdings` group where the `GET /api/u/{handle}/decks/{deck_id}`
        // read is. The trailing `/copy` is a deeper path than that read, so they never collide.
        .route(
            "/api/u/{handle}/decks/{deck_id}/copy",
            post(copy_public_deck),
        )
        // …and add that public deck's cards to the caller's own collection ("I bought the
        // singles for this list"): the same handle + id addressing and the same private,
        // no-store home as the copy, writing through the deck's `to_collection` seam.
        .route(
            "/api/u/{handle}/decks/{deck_id}/collection",
            post(add_public_deck_to_collection),
        )
        // Copy a published preconstructed deck into the caller's own decks. The source is a
        // public catalog row (read at `/api/games/{game}/precons/{slug}`), but this is an
        // authenticated write, so it sits in this `private`, no-store group like the public
        // deck copy above. Filed under `/api/decks/...` because what it *creates* is one of
        // the caller's decks; `precons` is a static segment, so it wins over the sibling
        // `/api/decks/{game}/{deck_id}` routes in axum.
        .route(
            "/api/decks/{game}/precons/{slug}/copy",
            post(copy_precon_deck),
        )
        // The precon's other bridge back to the user's surfaces: add every card it ships to
        // the caller's collection (the deck route's twin above, same `to_collection` seam).
        .route(
            "/api/decks/{game}/precons/{slug}/collection",
            post(add_precon_to_collection),
        )
        // Tools (`/api/tools/{game}/...`): the play aids that sit beside the catalog rather
        // than inside it. Grouped under a `tools` namespace so a second tool adds a path
        // segment instead of a new top-level route family — the API mirror of the SPA's
        // `/tools` section.
        //
        // Per-user binders (`/api/binders/{game}/...`): a container surface like decks — many
        // binders per game, a slot has no `user_id`, so every nested route proves the binder is
        // the caller's first (a foreign id is a 404). AuthUser reads, WritableUser writes,
        // no-store, General class (a linked placement's collection add is one adjust's worth of
        // work per copy, bounded by the 100-item batch). The static `containing` segment wins
        // over `{binder_id}`, and `cards/move` over `cards/{position}`, in axum.
        .route("/api/binders/{game}", get(list_binders).post(create_binder))
        .route(
            "/api/binders/{game}/containing/{id}",
            get(binders_containing_card),
        )
        .route(
            "/api/binders/{game}/{binder_id}",
            get(get_binder).patch(update_binder).delete(delete_binder),
        )
        .route(
            "/api/binders/{game}/{binder_id}/cards",
            post(place_binder_cards),
        )
        .route(
            "/api/binders/{game}/{binder_id}/cards/move",
            post(move_binder_card),
        )
        .route(
            "/api/binders/{game}/{binder_id}/cards/{position}",
            delete(remove_binder_card),
        )
        // Re-arranging the page order in one transaction (move a block, shift, remove with
        // close-up, compact): bounded by the slot cap, ranged statements — General. The static
        // `arrange` segment sits beside `cards` / `import` / `reservations` under `{binder_id}`.
        .route(
            "/api/binders/{game}/{binder_id}/arrange",
            post(arrange_binder),
        )
        // A set's / sealed product's contents in one request (the per-user Import class, by
        // path), its dry run (Analytics; the static `import` segment wins over `{binder_id}`),
        // and the reserved gaps — an import's or reserved by hand (reserving and clearing them
        // General; filling them from the collection the Import class, by path — up to the slot
        // cap in one transaction; the static `fill` segment wins over `{position}`, so `DELETE
        // …/reservations/fill` is a 405).
        .route(
            "/api/binders/{game}/import/preview",
            post(preview_binder_import),
        )
        .route(
            "/api/binders/{game}/{binder_id}/import",
            post(import_binder),
        )
        .route(
            "/api/binders/{game}/{binder_id}/reservations",
            post(reserve_binder_slots).delete(clear_binder_reservations),
        )
        .route(
            "/api/binders/{game}/{binder_id}/reservations/fill",
            post(fill_binder_reservations),
        )
        // The gaps the collection can't fill: their shopping list (the shared `BuyList` rows,
        // Analytics class by path) and adding them to the wish list (Import class by path). Both
        // static segments win over `{position}`, like `fill`.
        .route(
            "/api/binders/{game}/{binder_id}/reservations/buy-list",
            get(binder_gaps_buy_list),
        )
        .route(
            "/api/binders/{game}/{binder_id}/reservations/wishlist",
            post(add_binder_gaps_to_wishlist),
        )
        .route(
            "/api/binders/{game}/{binder_id}/reservations/{position}",
            delete(clear_binder_reservation),
        )
        // The life counter is a container surface like decks: many tracked games per user,
        // each with seats (`players`) and a life history (`events`) hanging off it, so its
        // routes nest a `{session_id}` and every seat/event route proves the parent session is
        // the caller's first (a foreign id is a 404). Authenticated (AuthUser reads,
        // WritableUser writes) and no-store. Static segments (`sessions`, `players`,
        // `reorder`, `life`, `events`, `finish`, `decks`) win over the dynamic ids in axum, so
        // none collide — the same guarantee the catalog's `/products/facets` relies on.
        .route(
            "/api/tools/{game}/life/sessions",
            get(list_sessions).post(create_session),
        )
        // The per-deck win/loss record derived from finished games. A static sibling of
        // `sessions`, not nested under it — it spans every session rather than belonging to one.
        .route("/api/tools/{game}/life/decks", get(deck_records))
        // Personal play stats over finished games — a whole-history aggregate (Analytics class).
        .route("/api/tools/{game}/life/stats", get(play_stats))
        .route(
            "/api/tools/{game}/life/sessions/{session_id}",
            get(get_session).put(update_session).delete(delete_session),
        )
        .route(
            "/api/tools/{game}/life/sessions/{session_id}/finish",
            post(finish_session),
        )
        .route(
            "/api/tools/{game}/life/sessions/{session_id}/players",
            post(add_player),
        )
        // Static `reorder` wins over `{player_id}` below, like the decks sections' own.
        .route(
            "/api/tools/{game}/life/sessions/{session_id}/players/reorder",
            put(reorder_players),
        )
        .route(
            "/api/tools/{game}/life/sessions/{session_id}/players/{player_id}",
            put(update_player).delete(remove_player),
        )
        // The hot path: one debounced commit per run of taps on the counter.
        .route(
            "/api/tools/{game}/life/sessions/{session_id}/players/{player_id}/life",
            post(adjust_life),
        )
        .route(
            "/api/tools/{game}/life/sessions/{session_id}/events/{event_id}",
            delete(undo_life_event),
        )
        // Leagues (`/api/tools/{game}/leagues/...`): a roster, rounds of pairings and derived
        // standings on top of the life counter — a match is played as (or attached to) one of
        // the caller's tracked games. The same container shape: a member and a match have no
        // `user_id`, so every nested route proves the league is the caller's first (a foreign
        // id is a 404). AuthUser reads, WritableUser writes, no-store. The static `attach`
        // segment wins over the dynamic `{match_id}` in axum, so it never parses as an id.
        .route(
            "/api/tools/{game}/leagues",
            get(list_leagues).post(create_league),
        )
        .route(
            "/api/tools/{game}/leagues/{league_id}",
            get(get_league).patch(update_league).delete(delete_league),
        )
        .route(
            "/api/tools/{game}/leagues/{league_id}/players",
            post(add_league_player),
        )
        .route(
            "/api/tools/{game}/leagues/{league_id}/players/{player_id}",
            patch(update_league_player).delete(remove_league_player),
        )
        .route(
            "/api/tools/{game}/leagues/{league_id}/rounds",
            post(create_round),
        )
        .route(
            "/api/tools/{game}/leagues/{league_id}/matches",
            post(create_match),
        )
        .route(
            "/api/tools/{game}/leagues/{league_id}/matches/attach",
            post(attach_match),
        )
        .route(
            "/api/tools/{game}/leagues/{league_id}/matches/{match_id}",
            delete(delete_match),
        )
        .route(
            "/api/tools/{game}/leagues/{league_id}/matches/{match_id}/start",
            post(start_match),
        )
        // The **play table** (`/api/tools/{game}/play/...`): an online manual game of Magic.
        // Its routes are split across two groups, which is unusual and deliberate — the tool
        // is half account feature and half guest feature.
        //
        // These two are the host's: opening a table and listing the ones you're at.
        // Session-only (`SessionUser`, like `/api/alerts`) because a live table is an
        // interactive SPA feature an API key has no business driving, so they sit here for the
        // per-user limiter + `no-store`. Everything a *seat* does — join, load a deck, ready
        // up, leave, and the socket itself — is in `public_holdings_owned` below, per-IP
        // limited instead, because a guest has no account to key a per-user limit on.
        //
        // Closing a table (`DELETE .../rooms/{code}`) is the odd one out: it takes the host's
        // session like these do, but it lives in that public group because axum wires one
        // method router per path and its path is the *public* by-code read's. Being per-IP
        // limited rather than per-user costs it nothing — it is a host-session route either
        // way, and a caller who isn't the host gets the by-code read's 404.
        .route(
            "/api/tools/{game}/play/rooms",
            get(list_rooms).post(create_room),
        )
        // Per-user price alerts (issue #525): notify a signed-in user when a card / sealed
        // product crosses a below/above price threshold, over their configured channels
        // (Discord / Telegram / optional email). Session-only (SessionUser) — the channel
        // settings hold delivery credentials, so an API key can neither read nor redirect a
        // user's notifications (the same reasoning that gates API-key management). The static
        // `channels` segment wins over the dynamic `{id}` in axum (like `/products/facets`),
        // so the settings routes never collide with an alert id.
        .route("/api/alerts", get(list_alerts).post(create_alert))
        .route(
            "/api/alerts/channels",
            get(get_alert_channels).put(set_alert_channels),
        )
        .route("/api/alerts/channels/test", post(test_alert_channels))
        .route("/api/alerts/{id}", put(update_alert).delete(delete_alert));

    // The OAuth authorization server's session-only routes (`Config::oauth_enabled` —
    // `OAUTH_ENABLED` or `MCP_ENABLED`; see `handlers::oauth`): the consent page's preview +
    // approve/deny, and the user's list / revoke of the clients they approved.
    // `SessionUser` throughout (neither an API key nor an OAuth token can approve a grant
    // or enumerate them), so they join this group for the per-user limiter and `no-store`.
    // Not registered at all when OAuth is off.
    let private = if state.config.oauth_enabled() {
        private
            .route("/api/oauth/authorize/preview", post(authorize_preview))
            .route("/api/oauth/authorize", post(authorize))
            .route("/api/auth/oauth-grants", get(list_oauth_grants))
            .route("/api/auth/oauth-grants/{id}", delete(revoke_oauth_grant))
    } else {
        private
    };

    // The signed-in user's half of the thermal printers (`PRINTERS_ENABLED`, see
    // `handlers::printers`): pairing preview/approve, rename/unpair (`SessionUser` — a
    // delegated credential never pairs or unpairs a device), the printer and job lists
    // (`AuthUser`), and printing — a server-rendered card, its preview, the test print, a raw
    // raster, a text-only slip (tabletop helper / custom token) — and cancelling
    // (`WritableUser`; the previews and the slip catalog `AuthUser`). They join this group
    // for the per-user limiter (the card and slip prints in the Import class, the card
    // preview in Analytics, the slip preview General) and `no-store`; the pairing pair also has its own per-IP class
    // (`IpRoute::PrinterClaim`) bounding code guessing. The raw-raster enqueue alone takes a
    // raster-sized body; the rest are small. Not registered at all when printers are off.
    let private = if state.config.printers_enabled {
        let small = || DefaultBodyLimit::max(MAX_PRINTER_REQUEST_BYTES);
        private
            .route("/api/printers", get(list_printers))
            .route(
                "/api/printers/pairing/preview",
                post(preview_pairing).layer(small()),
            )
            .route(
                "/api/printers/pairing/approve",
                post(approve_pairing).layer(small()),
            )
            .route(
                "/api/printers/{id}",
                patch(rename_printer).layer(small()).delete(unpair_printer),
            )
            .route(
                "/api/printers/{id}/jobs",
                get(list_print_jobs)
                    .post(enqueue_print_job)
                    .layer(DefaultBodyLimit::max(MAX_PRINT_JOB_REQUEST_BYTES)),
            )
            .route("/api/printers/{id}/jobs/{job_id}", delete(cancel_print_job))
            .route("/api/printers/preview", get(preview_print))
            .route("/api/printers/{id}/print", post(print_card).layer(small()))
            .route("/api/printers/slips", get(list_slips))
            .route(
                "/api/printers/slips/preview",
                post(preview_slip).layer(small()),
            )
            .route("/api/printers/{id}/slips", post(print_slip).layer(small()))
            .route(
                "/api/printers/{id}/test-print",
                post(test_print).layer(small()),
            )
    } else {
        private
    };

    // The signed-in user's half of the life-counter devices (`LIFE_DEVICES_ENABLED`, see
    // `handlers::life_devices`): list, pairing preview/approve, rename/unpair — every one
    // `SessionUser` (a delegated credential never pairs, lists or unpairs a device). They join
    // this group for the per-user General bucket and `no-store`; the pairing pair also has its
    // own per-IP class (`IpRoute::LifeDeviceClaim`). Not registered at all when off. The
    // literal `device` segment of the device routes never reaches `{id}` (they are merged
    // separately below, and axum prefers a literal segment anyway).
    let private = if state.config.life_devices_enabled {
        let small = || DefaultBodyLimit::max(MAX_LIFE_DEVICE_REQUEST_BYTES);
        private
            .route("/api/life-devices", get(list_life_devices))
            .route(
                "/api/life-devices/pairing/preview",
                post(preview_life_device_pairing).layer(small()),
            )
            .route(
                "/api/life-devices/pairing/approve",
                post(approve_life_device_pairing).layer(small()),
            )
            .route(
                "/api/life-devices/{id}",
                patch(rename_life_device)
                    .layer(small())
                    .delete(unpair_life_device),
            )
    } else {
        private
    };

    // The signed-in user's half of the card displays (`CARD_DISPLAYS_ENABLED`, see
    // `handlers::card_displays`): list, pairing preview/approve, rename/unpair, send/clear a
    // card and the raster preview — every one `SessionUser` (v1: no delegated credential
    // reaches a display). They join this group for the per-user limiter (the preview in the
    // Analytics class, the rest General) and `no-store`; the pairing pair also has its own
    // per-IP class (`IpRoute::CardDisplayClaim`). Not registered at all when off.
    let private = if state.config.card_displays_enabled {
        let small = || DefaultBodyLimit::max(MAX_CARD_DISPLAY_REQUEST_BYTES);
        private
            .route("/api/card-displays", get(list_card_displays))
            .route(
                "/api/card-displays/pairing/preview",
                post(preview_card_display_pairing).layer(small()),
            )
            .route(
                "/api/card-displays/pairing/approve",
                post(approve_card_display_pairing).layer(small()),
            )
            .route(
                "/api/card-displays/{id}",
                patch(rename_card_display)
                    .layer(small())
                    .delete(unpair_card_display),
            )
            .route(
                "/api/card-displays/{id}/card",
                put(send_display_card)
                    .layer(small())
                    .delete(clear_display_card),
            )
            .route("/api/card-displays/{id}/preview", get(preview_display_card))
    } else {
        private
    };

    let private = private
        // Rate limiting, two complementary middlewares (each picks a quota by path
        // and no-ops for the rest): per-IP for the unauthenticated auth endpoints,
        // and per-user (keyed by the access-token user id) for the authenticated
        // collection + wishlist surfaces + `me`. Added before `no_store_layer` so a
        // 429 that either one short-circuits still gets `Cache-Control: no-store`
        // from that outer layer (a CDN must never pin a rate-limit response).
        .layer(from_fn_with_state(
            state.clone(),
            crate::ratelimit::rate_limit,
        ))
        .layer(from_fn_with_state(
            state.clone(),
            crate::ratelimit::user_rate_limit,
        ))
        .layer(map_response(no_store_layer));

    // Public, game-agnostic card catalog: the same for every visitor and changing
    // at most daily, so successful reads are browser- + CDN-cacheable
    // (`public, max-age=…, s-maxage=…, stale-while-revalidate=…`). The image/icon
    // routes set their own longer `immutable` header, which the layer preserves;
    // error responses are marked `no-store`. On top of that freshness policy,
    // `conditional_request_layer` adds an `ETag` to cacheable successes and answers a
    // matching `If-None-Match` with `304 Not Modified`, so a stale-cache revalidation
    // transfers headers instead of the whole body. It's layered *outside*
    // `public_cache_layer` so it can read the `Cache-Control` that layer set.
    let public = Router::new()
        .route("/api/games", get(list_games))
        .route("/api/games/{game}/sets", get(list_sets))
        .route("/api/games/{game}/sets/{code}", get(get_set))
        .route("/api/games/{game}/sets/{code}/icon", get(set_icon))
        .route("/api/games/{game}/sets/{code}/cards", get(list_set_cards))
        // The set search's whole result set as a `.txt` download. A static sibling of
        // `.../cards` (there is no `.../cards/{id}` under a set, but keeping the
        // suffix shape matches the all-cards export below).
        .route(
            "/api/games/{game}/sets/{code}/cards/export",
            get(export_set_cards),
        )
        .route("/api/games/{game}/sets/{code}/drops", get(list_set_drops))
        .route(
            "/api/games/{game}/sets/{code}/subtypes",
            get(list_set_subtypes),
        )
        // One set's catalog statistics (`handlers::catalog::set_stats`): its colour, rarity,
        // curve, type, keyword, artist and reprint mix and its cost to complete — the same for
        // every visitor, so CDN + ETag cached with the set's other reads.
        .route("/api/games/{game}/sets/{code}/stats", get(set_stats))
        .route("/api/games/{game}/cards", get(list_cards))
        // The card search's whole result set as a `.txt` download. `export` is a static
        // segment, so it wins over `/cards/{id}` in axum and can never be read as a
        // card id — the same precedence `card-names` relies on below.
        .route("/api/games/{game}/cards/export", get(export_cards))
        // The first rows of a card search without the listing's `COUNT(*)` — the keyword
        // glossary's example panel. `preview` is a static segment like `export`, so it wins
        // over `/cards/{id}` and can never be read as a card id.
        .route("/api/games/{game}/cards/preview", get(preview_cards))
        // Distinct card-name autocomplete for the collection quick-add box. A sibling
        // of `/cards` (not `/cards/{name}`) so it never collides with `/cards/{id}`.
        .route("/api/games/{game}/card-names", get(card_names))
        // Art-tag lookup for the advanced-search panel: `?q=` autocomplete matches, or
        // the full tag list (the tag-browser payload) without `q`.
        .route("/api/games/{game}/art-tags", get(list_art_tags))
        // Its oracle-tag twin (issue #760): the vocabulary behind `otag:` / `function:` —
        // same `?q=` matches / full-list shape, same shared core.
        .route("/api/games/{game}/oracle-tags", get(list_oracle_tags))
        // The rules-keyword glossary powering the SPA's inline card-text tooltips and
        // its `/keywords` pages. A curated static table, so this is the cheapest read
        // in the group — and the most cacheable.
        .route("/api/games/{game}/keywords", get(list_keywords))
        // The Comprehensive Rules (issue #761): the table of contents, or a search with
        // `?q=`, and one rule by number. Vendored text parsed into memory
        // (`catalog::rules`) — static like the keyword glossary, so cached the same way.
        .route("/api/games/{game}/rules", get(list_rules))
        .route("/api/games/{game}/rules/{number}", get(get_rule))
        // The universal search: one `q` answered across cards, sets, sealed products,
        // precons and keywords at once (the homepage search box). The same for every visitor —
        // the SPA adds the caller's own decks client-side — so it sits here with the
        // autocomplete: CDN + ETag cached, per-IP rate-limited. `search` is a static
        // sibling of `cards`/`sets`, so it collides with nothing.
        .route("/api/games/{game}/search", get(universal_search))
        // The game's legality-tracked deck formats (issue #596) — the vocabulary
        // `deck.format` is normalised against, published so a CLI can complete and validate
        // it. Static sibling of `cards`/`sets`, public and CDN-cacheable like them.
        .route("/api/games/{game}/formats", get(list_deck_formats))
        // The release calendar (issue #679): the sets and Secret Lair drops releasing inside
        // a date window, each set with the precons and sealed products it ships — the page
        // behind the release heads-ups, listing exactly what they would notify about
        // (`catalog::releases` is the one definition both read). Public and the same for
        // every visitor, so CDN + ETag cached with the rest; another static sibling of
        // `cards`/`sets`.
        .route("/api/games/{game}/releases", get(list_releases))
        // Catalog-wide market trends: what is moving across every card and sealed product
        // over one window (`handlers::catalog::trends`). Computed once per price epoch from
        // two date slices and memoised in-process; the same for every visitor, so CDN + ETag
        // cached with the rest.
        .route("/api/games/{game}/trends", get(market_trends))
        // Catalog-wide precon stats (`handlers::precons::stats`): the cards the most precons
        // run, decks per year / type / colour identity, value vs MSRP. Folded once per price
        // epoch + precon rebuild and memoised in-process; the same for every visitor, so CDN +
        // ETag cached with the rest. `stats` is a new static sibling of `cards`/`sets`.
        .route("/api/games/{game}/stats/precons", get(precon_catalog_stats))
        // The catalog almanac (`handlers::catalog::almanac`): catalog-shape statistics —
        // the timeline, the records, the colour pie, the function tags — computed once per
        // catalog epoch and memoised in-process; the same for every visitor, so CDN + ETag
        // cached with the rest.
        .route("/api/games/{game}/stats/timeline", get(almanac_timeline))
        .route("/api/games/{game}/stats/records", get(almanac_records))
        .route("/api/games/{game}/stats/color-pie", get(almanac_color_pie))
        .route(
            "/api/games/{game}/stats/function-tags",
            get(almanac_function_tags),
        )
        // Reprint statistics (`handlers::catalog::reprints`): one fold of the listed printings
        // per price epoch, memoised; public and CDN + ETag cached like the trends.
        .route("/api/games/{game}/stats/reprints", get(reprint_stats))
        // Catalog artist & art-tag statistics (`handlers::catalog::artist_stats`): computed
        // once per catalog epoch and memoised in-process; the same for every visitor.
        .route("/api/games/{game}/stats/artists", get(artist_stats))
        // The commander landscape (`handlers::catalog::commander_stats`): commanders per
        // colour identity and by year, combos, Game Changers, popular commanders. Memoised
        // per epoch, the same for every visitor — CDN + ETag cached with the rest.
        .route(
            "/api/games/{game}/stats/commander",
            get(crate::handlers::catalog::commander_stats),
        )
        .route("/api/games/{game}/cards/{id}", get(get_card))
        .route("/api/games/{game}/cards/{id}/image", get(card_image))
        .route("/api/games/{game}/cards/{id}/prices", get(card_prices))
        .route("/api/games/{game}/cards/{id}/prints", get(card_prints))
        // The sealed products this card is found in / can be pulled from (issue: card
        // sealed-product membership). A static-suffix sibling of `/prices` + `/prints`.
        .route("/api/games/{game}/cards/{id}/sealed", get(card_sealed))
        // The preconstructed decks containing any printing of this card — the deck
        // mirror of `/sealed`, paginated like the precon browse.
        .route("/api/games/{game}/cards/{id}/precons", get(card_precons))
        // The card's rulings ("Notes and Rules Information", issue #522), keyed by
        // oracle_id. A static-suffix sibling of `/prices` + `/prints` + `/sealed`.
        .route("/api/games/{game}/cards/{id}/rulings", get(card_rulings))
        // The card's combos (issue #683): which Commander Spellbook combos it is a piece
        // of, keyed by oracle_id like the rulings, so every printing answers the same.
        .route("/api/games/{game}/cards/{id}/combos", get(card_combos))
        // The Tagger art tags on this card's artwork (the card page's "Artwork tags"
        // panel), keyed by illustration_id. Another static-suffix sibling; the
        // vocabulary-wide lookup stays at `/api/games/{game}/art-tags` above.
        .route("/api/games/{game}/cards/{id}/art-tags", get(card_art_tags))
        // The Tagger oracle (function) tags on this card (issue #760), keyed by oracle_id
        // like the rulings, so every printing answers the same. The art-tag route's twin.
        .route(
            "/api/games/{game}/cards/{id}/oracle-tags",
            get(card_oracle_tags),
        )
        // Sealed products (booster boxes, bundles, decks, …) from TCGCSV. `facets`
        // is a static sibling of `/products/{id}` (static segments win in axum), so
        // it never collides with a product id.
        // Preconstructed decks: the decklists that shipped inside those products —
        // Commander decks, Planeswalker / Challenger decks, Jumpstart themes, Secret Lair
        // drops. Catalog data (derived from MTGJSON during the sealed sync), so it belongs
        // in this public, CDN-cached group beside `products` rather than the authed deck
        // group — a precon is the same public game data a card is. `facets` is a static
        // sibling of `/precons/{slug}` (static segments win in axum), so it never collides
        // with a slug; the one *write* (copying one into your own decks) lives in the
        // authed group under `/api/decks/...`.
        .route("/api/games/{game}/precons", get(list_precons))
        .route("/api/games/{game}/precons/facets", get(precon_facets))
        // The same decks bucketed — by the set that published them, or by deck type
        // (`?group=type`) — and paginated by group: the precon mirror of `/sets/{code}/drops`.
        // Another static sibling of `/{slug}`.
        .route("/api/games/{game}/precons/groups", get(list_precon_groups))
        .route("/api/games/{game}/precons/{slug}", get(get_precon))
        // The deck page's four analyses, mirrored for a published decklist (issue #596's core,
        // third caller). Anonymous like every other precon read — a precon has no owner and no
        // visibility flag — and computed by the same `analyse_*` functions a deck uses, so a
        // precon and the deck you copy from it can never disagree. The goldfish sets its own
        // `no-store` when asked without a seed; the other three are CDN-cacheable.
        .route("/api/games/{game}/precons/{slug}/stats", get(precon_stats))
        .route("/api/games/{game}/precons/{slug}/odds", get(precon_odds))
        .route(
            "/api/games/{game}/precons/{slug}/legality",
            get(precon_legality),
        )
        .route(
            "/api/games/{game}/precons/{slug}/bracket",
            get(precon_bracket),
        )
        .route(
            "/api/games/{game}/precons/{slug}/tokens",
            get(precon_tokens),
        )
        .route("/api/games/{game}/precons/{slug}/mana", get(precon_mana))
        .route(
            "/api/games/{game}/precons/{slug}/combos",
            get(precon_combos),
        )
        .route("/api/games/{game}/precons/{slug}/roles", get(precon_roles))
        .route(
            "/api/games/{game}/precons/{slug}/goldfish",
            get(precon_goldfish),
        )
        .route("/api/games/{game}/products", get(list_products))
        .route("/api/games/{game}/products/facets", get(product_facets))
        .route("/api/games/{game}/products/{id}", get(get_product))
        .route("/api/games/{game}/products/{id}/image", get(product_image))
        .route(
            "/api/games/{game}/products/{id}/prices",
            get(product_prices),
        )
        // What a copy of the product is worth on average, and one simulated opening of it
        // (issue #682) — read off the booster sheet/slot tables the sealed sync writes.
        // Static-suffix siblings of `/prices`, and public catalog data like it: an EV moves
        // with the prices it is computed from, and a *seeded* opening is a pure function of
        // its URL. `open` without a `?seed=` sets its own `no-store`, exactly as the
        // goldfish does — a random roll must never be pinned as everyone's box.
        .route("/api/games/{game}/products/{id}/ev", get(product_ev))
        .route("/api/games/{game}/products/{id}/open", get(open_product))
        // The structural composition — "what's in the box" (packs, decks, promos, extras),
        // linking the sub-products it contains. A static-suffix sibling of `/prices`.
        .route(
            "/api/games/{game}/products/{id}/contents",
            get(product_contents),
        )
        // The reverse composition relation: sealed products that directly contain this
        // product (for example, the boxes and bundles containing a booster pack).
        .route(
            "/api/games/{game}/products/{id}/containers",
            get(product_containers),
        )
        // The cards this product is found to contain / can be pulled from (issue #204,
        // the reverse of `/cards/{id}/sealed`). A static-suffix sibling of `/prices`.
        .route("/api/games/{game}/products/{id}/cards", get(product_cards))
        // The non-empty display sections of those cards (+ counts), so the SPA can paginate
        // each section independently (issue #224). A deeper static sibling of `/cards`.
        .route(
            "/api/games/{game}/products/{id}/cards/sections",
            get(product_card_sections),
        )
        // DB-backed sitemaps for crawlers: an index plus its child sitemaps
        // (pages / sets / chunked cards / chunked sealed products). Canonically at
        // the site root (issue #294) so the sitemap-protocol scope rule holds; the
        // `/api/` aliases keep previously submitted URLs working. Explicit routes,
        // so they win over the combined image's SPA fallback; split deploys must
        // proxy the root paths to the API (see deploy/*.Caddyfile + the Vite dev
        // proxy). Shared-cacheable like the rest of the catalog; each success sets
        // its own longer `Cache-Control`, which the layer preserves, and a bad
        // chunk 404s to `no-store`.
        .route("/sitemap.xml", get(sitemap_index))
        .route("/sitemaps/{name}", get(sitemap_child))
        .route("/api/sitemap.xml", get(sitemap_index))
        .route("/api/sitemaps/{name}", get(sitemap_child))
        // Public API documentation (issue #284): the machine-readable OpenAPI 3.1
        // document plus the interactive Scalar "try it out" UI. Both are the same for
        // every visitor and change only on redeploy, so they ride the shared CDN cache
        // like the rest of the catalog (each error still marked `no-store` by the layer).
        .route("/api/openapi.json", get(openapi_json))
        // Per-IP rate limiting for the DB-query catalog reads (issue #413 — the
        // classifier skips the image/icon proxies). Innermost, so a 429 still
        // travels out through `public_cache_layer`, which marks every non-success
        // `no-store` (a CDN must never pin a rate-limit response).
        .layer(from_fn_with_state(
            state.clone(),
            crate::ratelimit::rate_limit,
        ))
        .layer(map_response(public_cache_layer))
        .layer(from_fn(conditional_request_layer));

    // Public, handle-keyed collection sharing (issues #361/#362): a read-only view of a
    // user's owned cards for a game they've made public, addressed by their handle
    // (`/api/u/{username}-{disc}/...`). Unauthenticated and keyed entirely by the URL, so
    // — unlike the per-user authed collection routes (`no-store`) — these are
    // CDN-cacheable, under a shorter-lived `PUBLIC_HOLDINGS_CACHE` (a collection changes
    // more often than the daily catalog). `conditional_request_layer` adds ETags/304s like
    // the catalog group; a private/unknown handle 404s to `no-store` (never CDN-pinned).
    let public_holdings = Router::new()
        .route("/api/u/{handle}", get(public_profile))
        .route("/api/u/{handle}/{game}", get(public_list))
        .route("/api/u/{handle}/{game}/summary", get(public_summary))
        .route("/api/u/{handle}/{game}/sets", get(public_sets))
        .route(
            "/api/u/{handle}/{game}/sets/{code}/drops",
            get(public_set_drops),
        )
        .route(
            "/api/u/{handle}/{game}/sets/{code}/subtypes",
            get(public_set_subtypes),
        )
        // Public sealed products: the read-only mirror of the authed
        // `/api/collection/{game}/products*` reads, resolved by handle. `/products/summary`
        // and `/products/sets` are static siblings of the flat `/products` list (no `{id}`
        // capture here — public reads never address a single product), so no ordering hazard.
        .route("/api/u/{handle}/{game}/products", get(public_products))
        .route(
            "/api/u/{handle}/{game}/products/summary",
            get(public_product_summary),
        )
        .route(
            "/api/u/{handle}/{game}/products/sets",
            get(public_product_sets),
        )
        // Public wish lists (issue #493): the read-only mirror of the public collection reads
        // above, gated on the independent `wishlist_is_public` flag. `wishlist` is a static
        // sibling of `{game}` (static wins in axum, like `decks`), so it never collides with a
        // game slug — the wanted cards, summary, sets, by-drop/sub-type, and sealed products,
        // all under `/api/u/{handle}/wishlist/{game}...`.
        .route("/api/u/{handle}/wishlist/{game}", get(public_wishlist_list))
        .route(
            "/api/u/{handle}/wishlist/{game}/summary",
            get(public_wishlist_summary),
        )
        .route(
            "/api/u/{handle}/wishlist/{game}/sets",
            get(public_wishlist_sets),
        )
        .route(
            "/api/u/{handle}/wishlist/{game}/sets/{code}/drops",
            get(public_wishlist_set_drops),
        )
        .route(
            "/api/u/{handle}/wishlist/{game}/sets/{code}/subtypes",
            get(public_wishlist_set_subtypes),
        )
        .route(
            "/api/u/{handle}/wishlist/{game}/products",
            get(public_wishlist_products),
        )
        .route(
            "/api/u/{handle}/wishlist/{game}/products/summary",
            get(public_wishlist_product_summary),
        )
        .route(
            "/api/u/{handle}/wishlist/{game}/products/sets",
            get(public_wishlist_product_sets),
        )
        // Per-deck public sharing (issue #363): a user's public decks and one public deck's
        // full detail, addressed by handle. `decks` is a static sibling of `{game}` (static
        // wins in axum), so it never collides with a game slug. Deck ids are globally unique,
        // so no game segment is needed. Same CDN-cache + ETag layers as the reads above.
        // Per-binder public sharing: the deck model applied to binders (`binders` is a static
        // sibling of `{game}` too). Never carries collection-derived fields.
        .route("/api/u/{handle}/binders", get(public_binders))
        .route("/api/u/{handle}/binders/{binder_id}", get(public_binder))
        .route("/api/u/{handle}/decks", get(public_decks))
        .route("/api/u/{handle}/decks/{deck_id}", get(public_deck))
        // The same analysis reads as the authed deck surface, for a deck whose owner
        // shared it (issue #596) — same computation, same 404-not-oracle gate.
        .route(
            "/api/u/{handle}/decks/{deck_id}/stats",
            get(public_deck_stats),
        )
        .route(
            "/api/u/{handle}/decks/{deck_id}/odds",
            get(public_deck_odds),
        )
        .route(
            "/api/u/{handle}/decks/{deck_id}/legality",
            get(public_deck_legality),
        )
        .route(
            "/api/u/{handle}/decks/{deck_id}/bracket",
            get(public_deck_bracket),
        )
        .route(
            "/api/u/{handle}/decks/{deck_id}/tokens",
            get(public_deck_tokens),
        )
        .route(
            "/api/u/{handle}/decks/{deck_id}/mana",
            get(public_deck_mana),
        )
        .route(
            "/api/u/{handle}/decks/{deck_id}/combos",
            get(public_deck_combos),
        )
        .route(
            "/api/u/{handle}/decks/{deck_id}/roles",
            get(public_deck_roles),
        )
        .route(
            "/api/u/{handle}/decks/{deck_id}/goldfish",
            get(public_deck_goldfish),
        )
        .route(
            "/api/u/{handle}/decks/{deck_id}/pricing",
            get(public_deck_pricing),
        )
        // Per-IP rate limiting (issue #413): these unauthenticated reads run the
        // same full-collection cores as the authed twins but the per-user limiter
        // never engages (no bearer), so this is their only throttle. Innermost, so
        // a 429 is marked `no-store` by the cache layer outside it.
        .layer(from_fn_with_state(
            state.clone(),
            crate::ratelimit::rate_limit,
        ))
        .layer(map_response(public_holdings_cache_layer))
        .layer(from_fn(conditional_request_layer));

    // The public show-ghosts owned-counts overlay (issue #361/#362 follow-up): which of the
    // posted catalog card ids the owner holds. A POST (the id list can be long), so — unlike
    // the GET public-holdings reads above — it is NOT CDN-cacheable: the response varies by
    // the request body, which a shared cache can't key on. Kept in its own group *outside*
    // the `public_holdings` cache/ETag layers and marked `no-store`, so it's never
    // shared-cached (mirrors why the authed `/api/collection/{game}/owned` twin is no-store).
    let public_holdings_owned = Router::new()
        .route("/api/u/{handle}/{game}/owned", post(public_owned_counts))
        // The public wish-list show-ghosts overlay (issue #493): the wish-list twin of the
        // collection `/owned` above — a body-keyed, uncacheable POST, so it lives in this
        // no-store group rather than the CDN-cached `public_holdings`.
        .route(
            "/api/u/{handle}/wishlist/{game}/owned",
            post(public_wishlist_owned_counts),
        )
        // The guest-facing half of the play table (see the host half in `private` above).
        // Reading a room, taking a seat, loading a deck into it, readying up, leaving, and the
        // room socket are all reachable without an account — a friend who was sent an invite
        // link is a first-class player here — so they're authorized by the per-seat token
        // (`X-Play-Seat`) rather than a session, and per-IP limited like every other
        // unauthenticated DB-touching route. `no-store` throughout: a room's seats change by
        // the second, and the whole point of the lobby is that it is live.
        //
        // The static `join` / `seats` / `ws` segments win over nothing here (the dynamic
        // `{code}` is their parent, not their sibling), so the shapes can't collide.
        // The public read and the host's delete share one path, so they share one method
        // router — and therefore this group's per-IP limiter (see the note in `private`).
        // `delete_room` is still `SessionUser` + host-only, answering 404 to everyone else.
        .route(
            "/api/tools/{game}/play/rooms/{code}",
            get(get_room).delete(delete_room),
        )
        .route("/api/tools/{game}/play/rooms/{code}/join", post(join_room))
        .route(
            "/api/tools/{game}/play/rooms/{code}/seats/{seat_id}",
            delete(leave_seat),
        )
        .route(
            "/api/tools/{game}/play/rooms/{code}/seats/{seat_id}/deck",
            post(load_seat_deck),
        )
        .route(
            "/api/tools/{game}/play/rooms/{code}/seats/{seat_id}/ready",
            post(set_seat_ready),
        )
        // The live table. A WebSocket upgrade, not JSON: the credential rides the first frame
        // (there is no way to set a header on a browser WebSocket), so the upgrade itself is
        // unauthenticated and `ws.rs` does the handshake.
        .route("/api/tools/{game}/play/rooms/{code}/ws", get(room_socket))
        // Per-IP rate limiting (issue #413): as a body-keyed, unauthenticated POST
        // this was the one wholly-unthrottled, uncacheable DB endpoint in the app.
        .layer(from_fn_with_state(
            state.clone(),
            crate::ratelimit::rate_limit,
        ))
        .layer(map_response(no_store_layer));

    let mut app = Router::new()
        .merge(private)
        .merge(public)
        .merge(public_holdings)
        .merge(public_holdings_owned);

    // The OAuth 2.1 authorization server (`Config::oauth_enabled`: `OAUTH_ENABLED` or
    // `MCP_ENABLED`, both off by default — like the mirror, nothing below exists unless an
    // operator opts in).
    if state.config.oauth_enabled() {
        // Discovery: RFC 8414 + RFC 9728 metadata at the origin root. Like the root
        // sitemaps, explicit routes (so they beat the combined image's SPA fallback) that
        // split deploys must proxy to the API (deploy/*.Caddyfile + the Vite dev proxy).
        // Each success sets its own public `Cache-Control`, which the layer preserves; the
        // ETag layer makes a revalidation a 304. The REST API resource's document exists
        // whenever OAuth does; the MCP resource's two only with `MCP_ENABLED`.
        let oauth_discovery = Router::new()
            .route(
                "/.well-known/oauth-authorization-server",
                get(authorization_server_metadata),
            )
            .route(
                "/.well-known/oauth-protected-resource/api",
                get(api_protected_resource_metadata),
            );
        let oauth_discovery = if state.config.mcp_enabled {
            oauth_discovery
                .route(
                    "/.well-known/oauth-protected-resource",
                    get(protected_resource_metadata),
                )
                .route(
                    "/.well-known/oauth-protected-resource/api/mcp",
                    get(protected_resource_metadata),
                )
        } else {
            oauth_discovery
        };
        let oauth_discovery = oauth_discovery
            .layer(map_response(public_cache_layer))
            .layer(from_fn(conditional_request_layer));
        // The three unauthenticated POSTs: dynamic client registration, the token endpoint
        // and RFC 7009 revocation. Per-IP limited (their own loose classes — see
        // `IpRoute::OAuthRegister`; revocation shares the token endpoint's), `no-store`
        // (the token and revocation endpoints add `Pragma: no-cache` themselves), and
        // small-bodied.
        let oauth_endpoints = Router::new()
            .route(
                "/api/oauth/register",
                post(register_client).layer(DefaultBodyLimit::max(MAX_REGISTRATION_BYTES)),
            )
            .route(
                "/api/oauth/token",
                post(oauth_token).layer(DefaultBodyLimit::max(MAX_TOKEN_REQUEST_BYTES)),
            )
            .route(
                "/api/oauth/revoke",
                post(oauth_revoke).layer(DefaultBodyLimit::max(MAX_REVOKE_REQUEST_BYTES)),
            )
            .layer(from_fn_with_state(
                state.clone(),
                crate::ratelimit::rate_limit,
            ))
            .layer(map_response(no_store_layer));
        app = app.merge(oauth_discovery).merge(oauth_endpoints);
    }

    // The thermal printers' device protocol (`PRINTERS_ENABLED`, off by default — see
    // `handlers::printers::device` and `docs/api-contracts.md`): opening a pairing and
    // polling for its token (unauthenticated), then the job long-poll, raster read and ack
    // (`PrinterDevice` — a `tcgp_` bearer and nothing else). Per-IP limited by their own
    // classes (`IpRoute::PrinterPair` / `PrinterToken` / `PrinterDevice`) and deliberately
    // outside the per-user limiter: a printer token has no user bucket, and every other
    // credential is a 401 here anyway. `no-store`; small bodies.
    if state.config.printers_enabled {
        let small = || DefaultBodyLimit::max(MAX_PRINTER_REQUEST_BYTES);
        let printer_device = Router::new()
            .route(
                "/api/printers/device/pair",
                post(printer_pair).layer(small()),
            )
            .route(
                "/api/printers/device/token",
                post(printer_token).layer(small()),
            )
            .route("/api/printers/device/jobs/next", get(printer_next_job))
            .route(
                "/api/printers/device/jobs/{job_id}/raster",
                get(printer_job_raster),
            )
            .route(
                "/api/printers/device/jobs/{job_id}/ack",
                post(printer_ack_job).layer(small()),
            )
            .layer(from_fn_with_state(
                state.clone(),
                crate::ratelimit::rate_limit,
            ))
            .layer(map_response(no_store_layer));
        app = app.merge(printer_device);
    }

    // The life-counter device protocol (`LIFE_DEVICES_ENABLED`, off by default — see
    // `handlers::life_devices::device` and `docs/api-contracts.md`): opening a pairing and
    // polling for its token (unauthenticated), then the four game routes and, where the
    // server can print by voice, three more (`LifeCounterDevice` — a `tcgd_` bearer and nothing
    // else). Per-IP limited by their own classes (`IpRoute::LifeDevicePair` / `LifeDeviceToken` /
    // `LifeDevice` / `LifeDeviceVoice`) and outside the per-user limiter, like the printer's.
    // `no-store`; small bodies.
    if state.config.life_devices_enabled {
        let small = || DefaultBodyLimit::max(MAX_LIFE_DEVICE_REQUEST_BYTES);
        let life_device = Router::new()
            .route(
                "/api/life-devices/device/pair",
                post(life_device_pair).layer(small()),
            )
            .route(
                "/api/life-devices/device/token",
                post(life_device_token).layer(small()),
            )
            .route(
                "/api/life-devices/device/games",
                get(life_device_list_games)
                    .post(life_device_create_game)
                    .layer(small()),
            )
            .route(
                "/api/life-devices/device/games/{game_id}",
                get(life_device_read_game),
            )
            .route(
                "/api/life-devices/device/games/{game_id}/players/{player_id}/life",
                post(life_device_change_life).layer(small()),
            );
        // A spoken print (`handlers::life_devices::voice`), only where there is a voice to hear
        // it and a printer to print on: its own per-IP class, the clip its own body cap.
        let life_device = if state.config.life_voice_print_enabled() {
            life_device
                .route(
                    "/api/life-devices/device/games/{game_id}/voice/transcribe",
                    post(life_device_transcribe).layer(DefaultBodyLimit::max(MAX_AUDIO_BYTES)),
                )
                .route(
                    "/api/life-devices/device/games/{game_id}/voice/assist",
                    post(life_device_assist).layer(DefaultBodyLimit::max(MAX_ASSIST_REQUEST_BYTES)),
                )
                .route(
                    "/api/life-devices/device/voice/proposals/{proposal_id}/print",
                    post(life_device_print).layer(small()),
                )
        } else {
            life_device
        };
        let life_device = life_device
            .layer(from_fn_with_state(
                state.clone(),
                crate::ratelimit::rate_limit,
            ))
            .layer(map_response(no_store_layer));
        app = app.merge(life_device);
    }

    // The card-display device protocol (`CARD_DISPLAYS_ENABLED`, off by default — see
    // `handlers::card_displays::device` and `docs/api-contracts.md`): opening a pairing and
    // polling for its token (unauthenticated), then the state long poll, the raster read and
    // the ack (`CardDisplayDevice` — a `tcge_` bearer and nothing else). Per-IP limited by
    // their own classes (`IpRoute::CardDisplayPair` / `CardDisplayToken` /
    // `CardDisplayDevice`) and outside the per-user limiter, like the other kinds'.
    // `no-store`; small bodies.
    if state.config.card_displays_enabled {
        let small = || DefaultBodyLimit::max(MAX_CARD_DISPLAY_REQUEST_BYTES);
        let card_display = Router::new()
            .route(
                "/api/card-displays/device/pair",
                post(card_display_pair).layer(small()),
            )
            .route(
                "/api/card-displays/device/token",
                post(card_display_token).layer(small()),
            )
            .route("/api/card-displays/device/state", get(card_display_state))
            .route(
                "/api/card-displays/device/frames/{version}/raster",
                get(card_display_raster),
            )
            .route(
                "/api/card-displays/device/frames/{version}/ack",
                post(card_display_ack).layer(small()),
            )
            .layer(from_fn_with_state(
                state.clone(),
                crate::ratelimit::rate_limit,
            ))
            .layer(map_response(no_store_layer));
        app = app.merge(card_display);
    }

    // The remote MCP server (`MCP_ENABLED`, off by default — `crate::mcp`): one route, the
    // `rmcp` Streamable-HTTP service (stateless JSON; it answers GET/DELETE itself with 405).
    // Layered outermost → innermost: `no-store`, then the per-IP limiter (`IpRoute::Mcp`, the
    // unauthenticated-flood backstop — outside the per-user one on purpose, unlike
    // `private`, so a flood of missing or junk bearers is metered per IP *before* it costs
    // the per-user limiter's credential lookup), then the per-user limiter (resolves a
    // delegated bearer and stashes the outcome — a live resolution or a miss marker — for
    // the MCP auth), and innermost the MCP auth middleware, so a missing/bad credential is a
    // real 401 challenge before any JSON-RPC is parsed. (`private` keeps the opposite order:
    // its per-IP classes are the unauthenticated auth endpoints, which no client sends a
    // delegated bearer to, so nothing there is looked up before that limiter runs.) `route_service`, not `.route(`: not a REST endpoint, so not in OpenAPI (see
    // `openapi.rs`'s description). `route_layer`, never `layer`: a `layer` also wraps the
    // group's fallback, which the merge keeps, so the auth middleware would answer every
    // unmatched path in the app with the MCP 401 challenge instead of a 404
    // (`security_tests::mcp::unmatched_paths_stay_404_with_mcp_on`).
    if state.config.mcp_enabled {
        let mcp = Router::new()
            .route_service(crate::mcp::MCP_PATH, crate::mcp::service(&state))
            .route_layer(from_fn_with_state(
                state.clone(),
                crate::mcp::auth::require_mcp_credential,
            ))
            .route_layer(from_fn_with_state(
                state.clone(),
                crate::ratelimit::user_rate_limit,
            ))
            .route_layer(from_fn_with_state(
                state.clone(),
                crate::ratelimit::rate_limit,
            ))
            .route_layer(map_response(no_store_layer));
        app = app.merge(mcp);
    }

    // Optional dataset mirror (see `Config::mirror_enabled` + `handlers::mirror`). When
    // enabled, this instance re-serves the raw provider datasets so other TCGLense
    // instances can pull them from here (offloading Scryfall / MTGJSON / TCGCSV and
    // riding this origin's CDN). Off by default so an ordinary self-host isn't an open
    // proxy to the upstreams. Each handler sets its own CDN-cacheable `Cache-Control`,
    // which `public_cache_layer` preserves (and it marks any error `no-store`). Merged
    // before the `web_root` catch-all below so the mirror routes win over the SPA
    // fallback.
    if state.config.mirror_enabled {
        let mirror = Router::new()
            .route("/api/mirror/scryfall/bulk-data", get(scryfall_bulk_data))
            .route("/api/mirror/scryfall/sets", get(scryfall_sets))
            .route("/api/mirror/scryfall/file/{kind}", get(scryfall_file))
            // The Secret Lair drop snapshot — served from this origin's in-memory drop store (its
            // daily Scryfall gallery scrape), so other instances import the fresh titles daily
            // instead of each scraping Scryfall (those titles aren't in the bulk card API).
            .route("/api/mirror/scryfall/sld-drops", get(scryfall_sld_drops))
            // The combo database's compact re-serve (issue #683): the origin's tables as
            // gzipped JSONL, ETag-gated, so every other instance imports it from here
            // instead of fetching Commander Spellbook's 650 MB export itself.
            .route("/api/mirror/spellbook/combos", get(spellbook_combos))
            .route(
                "/api/mirror/mtgjson/AllPrintings.json.gz",
                get(mtgjson_all_printings),
            )
            .route("/api/mirror/tcgcsv/{*path}", get(tcgcsv_proxy))
            // The visual-scanner fingerprint index — served from this origin's in-memory
            // index (no upstream), so self-hosts import it instead of hashing images.
            .route("/api/mirror/fingerprints/{game}", get(fingerprint_index))
            // The daily currency (FX) reference feed, proxied from the upstream provider so
            // mirror consumers pull rates from this origin instead of the provider directly
            // (their `CurrencyRates` fetches this route — see `currency::CurrencyRates::from_config`).
            .route("/api/mirror/currency", get(currency_proxy))
            .layer(map_response(public_cache_layer));
        app = app.merge(mirror);
    }

    // The answer to an unmatched path (when `WEB_ROOT` doesn't replace it below): axum's
    // empty 404, per-IP limited and `no-store`, whichever optional groups are on. `merge`
    // keeps the fallback of the router merged **last**, so without this the unmatched 404
    // would silently change with the flags — the MCP group (route layers only) would
    // contribute a bare one with no `Cache-Control`, the mirror its public-cache one. This
    // empty group, merged after every other, pins it
    // (`security_tests::mcp::unmatched_paths_stay_404_with_mcp_on`).
    let unmatched = Router::new()
        .layer(from_fn_with_state(
            state.clone(),
            crate::ratelimit::rate_limit,
        ))
        .layer(map_response(no_store_layer));
    app = app.merge(unmatched);

    // Optional SPA serving (see `Config::web_root` / `Config::web_shell_url`). When the API
    // serves the SPA, any request the routes above didn't match is a static file or a
    // document:
    //
    // * `WEB_ROOT` (the single-process "combined" image): a real file (e.g.
    //   `/assets/index-abc.js`) is served from that directory by `ServeDir`; every other path
    //   falls through to the document handler (`handlers::spa`), which serves the SPA shell
    //   per URL — a covered catalog page with its own head tags + summary (`200`), any other
    //   SPA route as built (`200`), and a path the SPA has no route for, or a catalog URL
    //   naming nothing, as a real `404` (shell + `noindex`). A missing file-like path
    //   (`/assets/gone.js`) is a plain `404`. `append_index_html_on_directories(false)` so `/`
    //   (a directory) reaches the handler instead of being served `index.html` raw;
    //   `call_fallback_on_method_not_allowed(true)` so any other method gets the handler's
    //   `405` (with `Allow: GET, HEAD` and the document marker), not `ServeDir`'s bare one.
    // * `WEB_SHELL_URL` (split deploys): no bundle on disk — the handler fetches the shell
    //   from the web server, and Caddy forwards exactly the document requests here (see
    //   `deploy/web.Caddyfile`).
    //
    // Neither set (the default) adds no fallback, so the API keeps returning its normal 404
    // for unmatched routes (the `unmatched` group above — existing API-only deployments are
    // untouched).
    if state.spa.is_some() {
        // A lowest-priority `/api/*` catch-all so an *unknown* API path stays a real
        // JSON 404 instead of being swallowed by the SPA fallback below (matching the
        // split deployment). Registered API routes — and their handler-level 404s
        // (unknown game/set/card) — are more specific and still take precedence.
        let documents = serve_document.with_state(state.clone());
        let serve_spa = match state.config.web_root.clone() {
            Some(web_root) => Router::new().fallback_service(
                ServeDir::new(&web_root)
                    .append_index_html_on_directories(false)
                    // A non-GET/HEAD request (file or not) reaches the document handler too, so
                    // its `405` carries `Allow` and the document marker like every other
                    // answer; GET/HEAD file serving is unchanged.
                    .call_fallback_on_method_not_allowed(true)
                    .fallback(documents),
            ),
            None => Router::new().fallback_service(documents),
        };
        let serve_spa = serve_spa.layer(from_fn(spa_headers_middleware));

        let not_found = || async { AppError::NotFound("resource not found".to_string()) };
        app = app.route("/api/{*rest}", any(not_found));

        // OAuth / OIDC discovery probes must not fall through to the SPA either: a client
        // probing an instance with OAuth (or MCP) off would otherwise read `index.html`
        // with a 200 and fail with a parse error instead of concluding "no OAuth here".
        // Every discovery family, bare and with a sub-path (RFC 8414 / RFC 9728 path
        // insertion, plus the OIDC fallbacks this server never serves), is a real 404
        // unless the flag-gated group above registered it. The sub-path catch-alls are
        // wildcards, so the real static documents (`…/oauth-protected-resource/api`,
        // `…/api/mcp`) still win; a bare path is added only when it is not already
        // served (re-registering one would panic on overlapping methods).
        let oauth_on = state.config.oauth_enabled();
        let mcp_on = state.config.mcp_enabled; // implies `oauth_on`
        app = app
            .route(
                "/.well-known/oauth-authorization-server/{*rest}",
                any(not_found),
            )
            .route(
                "/.well-known/oauth-protected-resource/{*rest}",
                any(not_found),
            )
            .route("/.well-known/openid-configuration", any(not_found))
            .route("/.well-known/openid-configuration/{*rest}", any(not_found));
        if !oauth_on {
            app = app.route("/.well-known/oauth-authorization-server", any(not_found));
        }
        if !mcp_on {
            app = app.route("/.well-known/oauth-protected-resource", any(not_found));
        }

        app = app.fallback_service(serve_spa.with_state(state.clone()));
    }

    // Startup gate (innermost of the shared layers, so it wraps every merged route
    // group but still sits inside CORS/trace/security-headers — a gated 503 keeps
    // those). While `migrations_complete` is false (the boot-migration window
    // `main.rs` opens before it starts serving), the site presents as under
    // maintenance: only liveness and the SPA's config probe pass through, readiness
    // drains, and everything else is the non-cacheable maintenance 503 — so no handler
    // touches a half-migrated schema. A pure pass-through once the gate opens.
    app.layer(from_fn_with_state(state.clone(), startup_gate_middleware))
        .layer(cors_layer(&state.config))
        .layer(TraceLayer::new_for_http())
        // Outside `TraceLayer`, so the slow-request line is never emitted inside its span,
        // which carries the raw URI when `RUST_LOG` enables it.
        .layer(from_fn_with_state(
            crate::slow_requests::threshold(state.config.slow_request_ms),
            crate::slow_requests::log_slow_requests,
        ))
        .layer(from_fn(security_headers_middleware))
        .with_state(state)
}

/// Present the site as under maintenance until the boot-time migrations have finished.
///
/// `main.rs` binds the listener before running migrations so `/api/health` answers
/// within the platform's health-check window even when a large migration takes
/// minutes (App Platform marks a deploy failed if `/api/health` stays unreachable).
/// This gate is what keeps that safe: while [`AppState::migrations_complete`] is
/// `false` it keeps liveness up and the SPA's boot-time `/api/config` probe reachable
/// (that probe reports `maintenance_mode: true` meanwhile), drains `/api/ready`, and
/// answers every other request with the **same** non-cacheable maintenance `503` the
/// planned-maintenance router serves. Reusing the maintenance code + message means the
/// SPA's existing maintenance path lights up — a freshly-loaded shell via the config
/// flag, an already-open tab via the `code: "maintenance"` response — with no separate
/// "starting" state, and no handler runs a query against a half-migrated schema. Once
/// the flag flips it is a pure pass-through.
async fn startup_gate_middleware(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    use std::sync::atomic::Ordering;

    if state.migrations_complete.load(Ordering::Acquire) {
        return next.run(request).await;
    }

    let path = request.uri().path();
    // Liveness and the cached SPA's boot-time config check stay reachable so the
    // platform health check passes and the SPA can render the maintenance screen.
    if path == "/api/health" || path == "/api/config" {
        return next.run(request).await;
    }

    // Identical to planned maintenance: readiness drains, everything else is the
    // maintenance-coded 503. `no-store` so a CDN never pins it.
    let mut response = if path == "/api/ready" {
        maintenance_ready().await.into_response()
    } else {
        maintenance().await.into_response()
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Browser hardening shared by API-only and combined-image deployments. The edge
/// proxy repeats these defensively, but applying them here also covers App Platform
/// and anyone exposing the API image directly. Existing route-specific headers are
/// preserved.
async fn security_headers_middleware(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        ("strict-transport-security", "max-age=31536000"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        (
            "content-security-policy",
            "base-uri 'self'; object-src 'none'; frame-ancestors 'none'",
        ),
        (
            "permissions-policy",
            "geolocation=(), microphone=(), camera=(self)",
        ),
    ] {
        insert_header_if_missing(headers, name, value);
    }
    response
}

fn insert_header_if_missing(headers: &mut HeaderMap, name: &'static str, value: &'static str) {
    if !headers.contains_key(name) {
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    }
}

/// Middleware to explicitly set Cache-Control headers for the static SPA assets
/// and HTML page fallbacks. This overrides any default/implicit 'private' caching
/// headers injected by host environments (like DigitalOcean App Platform).
async fn spa_headers_middleware(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let path = request.uri().path().to_owned();
    let mut response = next.run(request).await;

    let status = response.status();
    if status.is_success() || status == axum::http::StatusCode::NOT_MODIFIED {
        let headers = response.headers_mut();
        if path.starts_with("/assets/") {
            headers.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=31536000, immutable"),
            );
        } else {
            headers.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, no-cache"),
            );
        }
    }
    response
}
