//! Logic shared between the public catalog handlers ([`crate::handlers::catalog`])
//! and the authenticated holdings handlers ([`crate::handlers::collection`] +
//! [`crate::handlers::wishlist`]): pagination, card DTOs, game/set/card lookups,
//! card sorting, drop grouping, search compilation, holdings valuation, and the
//! entity-agnostic holdings DTOs/params. Extracted so the handler modules stop
//! re-implementing the same helpers and never import from a sibling.
//!
//! Nothing here may import from `handlers::catalog`, `handlers::collection`, or
//! `handlers::wishlist` — the dependency only ever flows *into* `shared`.

pub(crate) mod breakdown;
pub(crate) mod buy_list;
pub(crate) mod card_export;
pub(crate) mod card_page;
pub(crate) mod cheapest;
pub(crate) mod combos;
pub(crate) mod download;
pub(crate) mod dto;
pub(crate) mod epoch_memo;
pub(crate) mod grouping;
pub(crate) mod holdings;
pub(crate) mod holdings_adjust;
pub(crate) mod holdings_move;
pub(crate) mod lookup;
pub(crate) mod pagination;
pub(crate) mod price_window;
pub(crate) mod pricing;
pub(crate) mod product_holdings;
pub(crate) mod product_holdings_adjust;
pub(crate) mod rng;
pub(crate) mod search;
pub(crate) mod sort;
pub(crate) mod type_line;
pub(crate) mod validate;
pub(crate) mod valuation;

pub(crate) use breakdown::{HoldingBreakdown, HoldingBreakdownRow};
pub(crate) use buy_list::{
    BUY_LIST_MAX_ROWS, BuyList, BuyListCard, BuyListProduct, build_buy_list, cap_rows,
    card_row_from_model, load_buy_list_cards, product_rows,
};
pub(crate) use card_export::{CardExportFormat, render_catalog_export, render_holdings_export};
pub(crate) use card_page::{fetch_card_page, fetch_card_rows};
pub(crate) use cheapest::{PricedPrinting, load_cheapest_by_oracle, priced_printings_by_oracle};
pub(crate) use download::{csv_download, text_download};
pub(crate) use dto::{CardDetailResponse, CardResponse, stored_faces};
pub(crate) use grouping::{
    filter_drops_by_title, group_into_drops, group_into_subtypes, paginate_buckets,
    require_drop_table,
};
pub(crate) use holdings::{
    CollectionDropGroup, CollectionEntry, CollectionQuantities, CollectionSetsResponse,
    CollectionSort, CollectionSubtypeGroup, CollectionSummary, CopyFilter, HoldingSummaryRow,
    ListParams, MAX_OWNED_IDS, OwnedCountsRequest, OwnedCountsResponse, SetQuantitiesRequest,
    SetsParams, SummaryParams, build_collection_sets, copies_expr, dedupe_ids, holding_drop_page,
    holding_subtype_page, narrow_export_statement, narrow_summary_rows, resolve_holdings_list,
    resolve_set_scope, summarize_holdings, validate_quantity,
};
pub(crate) use holdings_adjust::{
    AdjustQuantitiesRequest, HoldingDelta, adjust_card_holding, adjust_card_holding_in,
};
pub(crate) use holdings_move::{move_card_holding, move_card_holding_in};
pub(crate) use lookup::{
    identity_printing_ids, load_card, load_group_set_codes, load_set, require_game,
    require_same_card,
};
pub(crate) use pagination::{
    DEFAULT_DROP_PAGE_SIZE, DEFAULT_PAGE_SIZE, DataBody, MAX_DROP_PAGE_SIZE, MAX_PAGE_SIZE, Page,
    SearchGroup, build_page, resolve_page, trim_query,
};
pub(crate) use pricing::{PriceParams, PriceRange, cutoff_date, downsample_rows};
pub(crate) use product_holdings::{
    ProductHoldingListParams, ProductResponse, load_product, product_response, set_name,
    set_name_map,
};
pub(crate) use product_holdings_adjust::{adjust_product_holding, adjust_product_holding_in};
pub(crate) use search::{
    WordSets, every_word_in_name_or_set_with, every_word_matches, every_word_matches_with,
    leading_words_rank, search_condition, search_words, starts_with_rank, term_names_a_set,
};
pub(crate) use sort::{SortDir, SortField, apply_card_sort};
pub(crate) use type_line::split_type_line;
pub(crate) use validate::{validate_name, validate_optional};
#[cfg(test)]
pub(crate) use valuation::BULK_THRESHOLD_CENTS;
pub(crate) use valuation::{cheapest_single_cents, format_cents};
