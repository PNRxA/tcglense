//! HTTP-level security tests.
//!
//! These drive the *real* application router (built by [`crate::build_router`],
//! including CORS, the JSON-body extractor, error mapping, and the auth stack)
//! in-process via `tower`'s `oneshot` — no TCP bind, no network. They assert the
//! security-relevant behaviour a unit test of any single module can't see on its
//! own: end-to-end refresh-token rotation + reuse detection, generic login
//! failures (no user enumeration), the hardened refresh cookie on the wire,
//! correct status codes for malformed bodies, the CORS contract, and that secret
//! material (password hashes) never leaks into a response.
//!
//! The shared HTTP harness lives in [`harness`]; each concern below is its own
//! module driving that harness.

mod harness;

mod account_deletion;
mod alerts;
mod almanac;
mod api_keys;
mod app_sign_in;
mod art_tags;
mod artist_stats;
mod binder_arrange;
mod binder_cover;
mod binder_cover_reserve;
mod binder_fill;
mod binder_gaps;
mod binder_import;
mod binder_reserve;
mod binder_reserved_value;
mod binders;
mod boosters;
mod buildable_precons;
mod caching;
mod captcha;
mod card_detail;
mod card_display_frames;
mod card_displays;
mod card_export;
mod card_preview;
mod cli_auth;
mod collection;
mod collection_import;
mod collection_products;
mod combos;
mod commander_stats;
mod cors;
mod deck_analysis;
mod deck_from_opening;
mod deck_odds;
mod deck_shared_cards;
mod deck_snapshots;
mod decks;
mod email_verification;
mod headers;
mod holdings_adjust;
mod holdings_card_export;
mod keywords;
mod leagues;
mod life_counter;
mod life_device_games;
mod life_device_voice;
mod life_devices;
mod life_play_stats;
mod login;
mod market_trends;
mod mcp;
mod mcp_alerts;
mod mcp_binders;
mod mcp_buildable_precons;
mod mcp_card_printings;
mod mcp_catalog;
mod mcp_catalog_detail;
mod mcp_catalog_paging;
mod mcp_deck_analysis;
mod mcp_deck_autosnapshot;
mod mcp_deck_cards;
mod mcp_deck_folders;
mod mcp_deck_printings;
mod mcp_deck_sections;
mod mcp_deck_snapshots;
mod mcp_deck_to_collection;
mod mcp_deck_tools;
mod mcp_decks;
mod mcp_holdings;
mod mcp_info;
mod mcp_leagues;
mod mcp_life;
mod mcp_life_manage;
mod mcp_oracle_tags;
mod mcp_play;
mod mcp_play_seal;
mod mcp_play_sideboard;
mod mcp_preview_decks;
mod mcp_preview_holdings;
mod mcp_preview_refusals;
mod mcp_printers;
mod mcp_products;
mod mcp_prompts_resources;
mod mcp_rules;
mod mcp_shared_cards;
mod mcp_sharing;
mod mcp_transfer;
mod mirror;
mod oauth;
mod oauth_api;
mod oauth_revoke;
mod openapi;
mod oracle_tags;
mod pagination;
mod password_reset;
mod play;
mod play_join_races;
mod play_sideboard;
mod play_ws;
mod precon_stats;
mod precons;
mod print_assistant;
mod print_assistant_voice;
mod printer_jobs;
mod printer_print;
mod printer_slips;
mod printers;
mod products;
mod public_collection;
mod public_config;
mod public_wishlist;
mod rate_limit;
mod readiness;
mod refresh;
mod registration;
mod releases;
mod reprint_stats;
mod request_body;
mod request_params;
mod rules;
mod rulings;
mod scan;
mod search;
mod set_stats;
mod sharing;
mod signup_toggle;
mod sitemap;
mod slow_requests;
mod spa_html;
mod subtypes;
mod tag_browse;
mod universal_search;
mod voice_table;
mod web_root;
mod wishlist;
mod wishlist_products;
