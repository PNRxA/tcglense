use sea_orm_migration::prelude::*;

mod m20240101_000001_create_users_table;
mod m20240101_000002_create_refresh_tokens_table;
mod m20240101_000003_add_replaced_by_to_refresh_tokens;
mod m20240101_000004_create_card_sets_table;
mod m20240101_000005_create_cards_table;
mod m20240101_000006_create_ingest_state_table;
mod m20240101_000007_add_text_stats_to_cards;
mod m20240101_000008_create_card_price_history_table;
mod m20240101_000009_add_cards_oracle_id_index;
mod m20240101_000010_create_collection_items_table;
mod m20240101_000011_create_collection_sources_table;
mod m20240101_000012_add_collection_source_smart;
mod m20240101_000013_add_scryfall_fields_to_cards;
mod m20240101_000014_add_user_email_verified_at;
mod m20240101_000015_create_email_tokens_table;
mod m20240101_000016_create_wishlist_items_table;
mod m20240101_000017_make_user_password_hash_nullable;
mod m20240101_000018_add_tcgplayer_ids_to_cards;
mod m20240101_000019_create_products_table;
mod m20240101_000020_create_product_price_history_table;
mod m20240101_000021_create_sealed_contents_table;
mod m20240101_000022_add_recency_and_prune_indexes;
mod m20240101_000023_consolidate_foil_star_holdings;
mod m20240101_000024_add_cards_set_code_collector_number_index;
mod m20240101_000025_add_browse_sort_and_email_prune_indexes;
mod m20240101_000026_add_cards_game_finishes_index;
mod m20240101_000027_add_cards_trgm_search_indexes;
mod m20240101_000028_create_sealed_components_table;
mod m20240101_000029_add_msrp_to_products;
mod m20240101_000030_create_api_keys_table;
mod m20240101_000031_add_card_price_history_covering_index;
mod m20240101_000032_create_card_fingerprints_table;
mod m20240101_000033_add_cards_subtype_facet_index;
mod m20240101_000034_add_cards_subtype_partial_index;
mod m20240101_000035_create_wishlist_product_items_table;
mod m20240101_000036_add_username_and_discriminator_to_users;
mod m20240101_000037_create_collection_visibility_table;
mod m20240101_000038_drop_user_display_name;
mod m20240101_000039_add_collection_display_prefs;
mod m20240101_000040_create_deck_folders_table;
mod m20240101_000041_create_decks_table;
mod m20240101_000042_create_deck_sections_table;
mod m20240101_000043_create_deck_cards_table;
mod m20240101_000044_add_cards_foil_variant_star_index;
mod m20240101_000045_add_sealed_components_child_product_index;
mod m20240101_000046_add_refresh_token_family;
mod m20240101_000047_add_user_currency;
mod m20240101_000048_add_auth_session_version;
mod m20240101_000049_create_collection_product_items_table;
mod m20240101_000050_add_price_history_latest_date_indexes;
mod m20240101_000051_add_wishlist_visibility;
mod m20240101_000052_create_cli_auth_codes_table;
mod m20240101_000053_tune_price_history_autovacuum;
mod m20240101_000054_create_sld_drop_snapshot_table;
mod m20240101_000055_create_card_rulings_table;
mod m20240101_000056_create_price_alerts_table;
mod m20240101_000057_create_alert_channels_table;
mod m20240101_000058_add_alert_channel_enabled_flags;
mod m20240101_000059_add_price_alert_scan_indexes;
mod m20240101_000060_add_alert_channel_release_flags;
mod m20240101_000061_create_release_notifications_table;
mod m20240101_000062_add_deck_section_is_maybeboard;
mod m20240101_000063_create_art_tags_tables;
mod m20240101_000064_create_life_counter_tables;
mod m20240101_000065_add_life_seat_commander;
mod m20240101_000066_add_card_art_tags_illustration_index;
mod m20240101_000067_add_life_event_counters;
mod m20240101_000068_add_cards_illustration_index;
mod m20240101_000069_add_deck_cards_section_index;
mod m20240101_000070_add_user_accent;
mod m20240101_000071_create_precon_decks_tables;
mod m20240101_000072_drop_collection_sources_table;
mod m20240101_000073_add_cards_token_parts;
mod m20240101_000074_add_precon_deck_cards_card_id_index;
mod m20240101_000075_add_sealed_contents_component;
mod m20240101_000076_add_cards_folded_onto_id;
mod m20240101_000077_add_precon_decks_price_cents;
mod m20240101_000078_add_cards_keywords_trgm_index;
mod m20240101_000079_backfill_cards_produced_mana;
mod m20240101_000080_create_booster_tables;
mod m20240101_000081_add_card_price_history_etched;
mod m20240101_000082_create_combos_tables;
mod m20240101_000083_add_cards_external_ids;
mod m20240101_000084_add_products_game_product_type_index;
mod m20240101_000085_add_sealed_contents_exclusive;
mod m20240101_000086_create_play_tables;
mod m20240101_000087_create_oauth_tables;
mod m20240101_000088_add_cards_set_code_released_at_index;
mod m20240101_000089_add_cards_listing_index;
mod m20240101_000090_add_cards_oracle_id_set_code_index;
mod m20240101_000091_create_oracle_tags_tables;
mod m20240101_000092_create_deck_snapshots;
mod m20240101_000093_add_play_seats_assistant;
mod m20240101_000094_add_play_seats_assistant_user_index;
mod m20240101_000095_create_play_assistant_tombstones;
mod m20240101_000096_create_league_tables;
mod m20240101_000097_add_life_seat_league_player;
mod m20240101_000098_create_binder_tables;
mod m20240101_000099_create_binder_reservations;
mod m20240101_000100_add_life_events_session_counter_index;
mod m20240101_000101_create_printer_tables;
mod m20240101_000102_add_binder_cover_slots;
mod m20240101_000103_generalise_paired_devices;
mod m20240101_000104_create_life_device_changes;
mod m20240101_000105_create_card_display_states;
mod m20240101_000106_create_life_device_proposals;
mod m20240101_000107_add_cli_auth_codes_redirect_uri;

// The printer → paired-device rename's data-preservation check, run on SQLite in its own
// module and on Postgres by `integration_pg.rs`.
#[cfg(test)]
pub(crate) use m20240101_000103_generalise_paired_devices::preservation as paired_devices_preservation;

#[cfg(test)]
pub(crate) use m20240101_000023_consolidate_foil_star_holdings::consolidate_foil_star_holdings;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20240101_000001_create_users_table::Migration),
            Box::new(m20240101_000002_create_refresh_tokens_table::Migration),
            Box::new(m20240101_000003_add_replaced_by_to_refresh_tokens::Migration),
            Box::new(m20240101_000004_create_card_sets_table::Migration),
            Box::new(m20240101_000005_create_cards_table::Migration),
            Box::new(m20240101_000006_create_ingest_state_table::Migration),
            Box::new(m20240101_000007_add_text_stats_to_cards::Migration),
            Box::new(m20240101_000008_create_card_price_history_table::Migration),
            Box::new(m20240101_000009_add_cards_oracle_id_index::Migration),
            Box::new(m20240101_000010_create_collection_items_table::Migration),
            Box::new(m20240101_000011_create_collection_sources_table::Migration),
            Box::new(m20240101_000012_add_collection_source_smart::Migration),
            Box::new(m20240101_000013_add_scryfall_fields_to_cards::Migration),
            Box::new(m20240101_000014_add_user_email_verified_at::Migration),
            Box::new(m20240101_000015_create_email_tokens_table::Migration),
            Box::new(m20240101_000016_create_wishlist_items_table::Migration),
            Box::new(m20240101_000017_make_user_password_hash_nullable::Migration),
            Box::new(m20240101_000018_add_tcgplayer_ids_to_cards::Migration),
            Box::new(m20240101_000019_create_products_table::Migration),
            Box::new(m20240101_000020_create_product_price_history_table::Migration),
            Box::new(m20240101_000021_create_sealed_contents_table::Migration),
            Box::new(m20240101_000022_add_recency_and_prune_indexes::Migration),
            Box::new(m20240101_000023_consolidate_foil_star_holdings::Migration),
            Box::new(m20240101_000024_add_cards_set_code_collector_number_index::Migration),
            Box::new(m20240101_000025_add_browse_sort_and_email_prune_indexes::Migration),
            Box::new(m20240101_000026_add_cards_game_finishes_index::Migration),
            Box::new(m20240101_000027_add_cards_trgm_search_indexes::Migration),
            Box::new(m20240101_000028_create_sealed_components_table::Migration),
            Box::new(m20240101_000029_add_msrp_to_products::Migration),
            Box::new(m20240101_000030_create_api_keys_table::Migration),
            Box::new(m20240101_000031_add_card_price_history_covering_index::Migration),
            Box::new(m20240101_000032_create_card_fingerprints_table::Migration),
            Box::new(m20240101_000033_add_cards_subtype_facet_index::Migration),
            Box::new(m20240101_000034_add_cards_subtype_partial_index::Migration),
            Box::new(m20240101_000035_create_wishlist_product_items_table::Migration),
            Box::new(m20240101_000036_add_username_and_discriminator_to_users::Migration),
            Box::new(m20240101_000037_create_collection_visibility_table::Migration),
            Box::new(m20240101_000038_drop_user_display_name::Migration),
            Box::new(m20240101_000039_add_collection_display_prefs::Migration),
            Box::new(m20240101_000040_create_deck_folders_table::Migration),
            Box::new(m20240101_000041_create_decks_table::Migration),
            Box::new(m20240101_000042_create_deck_sections_table::Migration),
            Box::new(m20240101_000043_create_deck_cards_table::Migration),
            Box::new(m20240101_000044_add_cards_foil_variant_star_index::Migration),
            Box::new(m20240101_000045_add_sealed_components_child_product_index::Migration),
            Box::new(m20240101_000046_add_refresh_token_family::Migration),
            Box::new(m20240101_000047_add_user_currency::Migration),
            Box::new(m20240101_000048_add_auth_session_version::Migration),
            Box::new(m20240101_000049_create_collection_product_items_table::Migration),
            Box::new(m20240101_000050_add_price_history_latest_date_indexes::Migration),
            Box::new(m20240101_000051_add_wishlist_visibility::Migration),
            Box::new(m20240101_000052_create_cli_auth_codes_table::Migration),
            Box::new(m20240101_000053_tune_price_history_autovacuum::Migration),
            Box::new(m20240101_000054_create_sld_drop_snapshot_table::Migration),
            Box::new(m20240101_000055_create_card_rulings_table::Migration),
            Box::new(m20240101_000056_create_price_alerts_table::Migration),
            Box::new(m20240101_000057_create_alert_channels_table::Migration),
            Box::new(m20240101_000058_add_alert_channel_enabled_flags::Migration),
            Box::new(m20240101_000059_add_price_alert_scan_indexes::Migration),
            Box::new(m20240101_000060_add_alert_channel_release_flags::Migration),
            Box::new(m20240101_000061_create_release_notifications_table::Migration),
            Box::new(m20240101_000062_add_deck_section_is_maybeboard::Migration),
            Box::new(m20240101_000063_create_art_tags_tables::Migration),
            Box::new(m20240101_000064_create_life_counter_tables::Migration),
            Box::new(m20240101_000065_add_life_seat_commander::Migration),
            Box::new(m20240101_000066_add_card_art_tags_illustration_index::Migration),
            Box::new(m20240101_000067_add_life_event_counters::Migration),
            Box::new(m20240101_000068_add_cards_illustration_index::Migration),
            Box::new(m20240101_000069_add_deck_cards_section_index::Migration),
            Box::new(m20240101_000070_add_user_accent::Migration),
            Box::new(m20240101_000071_create_precon_decks_tables::Migration),
            Box::new(m20240101_000072_drop_collection_sources_table::Migration),
            Box::new(m20240101_000073_add_cards_token_parts::Migration),
            Box::new(m20240101_000074_add_precon_deck_cards_card_id_index::Migration),
            Box::new(m20240101_000075_add_sealed_contents_component::Migration),
            Box::new(m20240101_000076_add_cards_folded_onto_id::Migration),
            Box::new(m20240101_000077_add_precon_decks_price_cents::Migration),
            Box::new(m20240101_000078_add_cards_keywords_trgm_index::Migration),
            Box::new(m20240101_000079_backfill_cards_produced_mana::Migration),
            Box::new(m20240101_000080_create_booster_tables::Migration),
            Box::new(m20240101_000081_add_card_price_history_etched::Migration),
            Box::new(m20240101_000082_create_combos_tables::Migration),
            Box::new(m20240101_000083_add_cards_external_ids::Migration),
            Box::new(m20240101_000084_add_products_game_product_type_index::Migration),
            Box::new(m20240101_000085_add_sealed_contents_exclusive::Migration),
            Box::new(m20240101_000086_create_play_tables::Migration),
            Box::new(m20240101_000087_create_oauth_tables::Migration),
            Box::new(m20240101_000088_add_cards_set_code_released_at_index::Migration),
            Box::new(m20240101_000089_add_cards_listing_index::Migration),
            Box::new(m20240101_000090_add_cards_oracle_id_set_code_index::Migration),
            Box::new(m20240101_000091_create_oracle_tags_tables::Migration),
            Box::new(m20240101_000092_create_deck_snapshots::Migration),
            Box::new(m20240101_000093_add_play_seats_assistant::Migration),
            Box::new(m20240101_000094_add_play_seats_assistant_user_index::Migration),
            Box::new(m20240101_000095_create_play_assistant_tombstones::Migration),
            Box::new(m20240101_000096_create_league_tables::Migration),
            Box::new(m20240101_000097_add_life_seat_league_player::Migration),
            Box::new(m20240101_000098_create_binder_tables::Migration),
            Box::new(m20240101_000099_create_binder_reservations::Migration),
            Box::new(m20240101_000100_add_life_events_session_counter_index::Migration),
            Box::new(m20240101_000101_create_printer_tables::Migration),
            Box::new(m20240101_000102_add_binder_cover_slots::Migration),
            Box::new(m20240101_000103_generalise_paired_devices::Migration),
            Box::new(m20240101_000104_create_life_device_changes::Migration),
            Box::new(m20240101_000105_create_card_display_states::Migration),
            Box::new(m20240101_000106_create_life_device_proposals::Migration),
            Box::new(m20240101_000107_add_cli_auth_codes_redirect_uri::Migration),
        ]
    }
}
