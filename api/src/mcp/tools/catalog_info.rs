//! `get_catalog_info`: the small vocabularies and facts other tools take as exact strings,
//! plus how fresh the catalog is — through the REST routes' own cores:
//!
//! - the deck format vocabulary (`GET /api/games/{game}/formats`,
//!   [`crate::handlers::decks::deck_formats_for`]) — what `create_deck` / `update_deck`'s free
//!   text `format` is matched against for legality;
//! - the sealed-product types (the `types` half of `GET …/products/facets`,
//!   [`crate::handlers::catalog::product_types`]) — `search_products`' `type`;
//! - the precon deck types with counts (the `types` half of `GET …/precons/facets`,
//!   [`crate::handlers::precons::precon_types`]) — `search_precons`' `type`;
//! - catalog freshness: the card-data import status (`GET …/status`,
//!   [`crate::handlers::catalog::ingest_status_for`]) **without** its free-text `detail` (a
//!   progress note or an error message — not needed to say how current a price is), the status
//!   and end time of the sealed-product and sealed-contents syncs (their stored version strings
//!   are internal hashes, so they are left out), and the newest daily price-snapshot date of
//!   cards and of sealed products (an index-only read: `(game, as_of_date, …)` leads both
//!   price-history tables).
//!
//! Read-only, the same answer for every caller, General rate class like the REST routes.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::prelude::DateTimeUtc;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};

use crate::catalog::ingest_state;
use crate::entities::prelude::{CardPriceHistory, ProductPriceHistory};
use crate::entities::{card_price_history, product_price_history};
use crate::error::AppError;
use crate::handlers::catalog::{ingest_status_for, product_types};
use crate::handlers::decks::{DeckFormat, deck_formats_for};
use crate::handlers::precons::{PreconTypeRef, precon_types};
use crate::state::AppState;

use super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};

pub const NAME: &str = "get_catalog_info";

/// Most product types / precon types listed; more sets `truncated` (the counts stay exact).
/// Both vocabularies are a few dozen entries today.
pub const MAX_TYPES: usize = 200;

/// What `get_catalog_info` reports, one section each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum CatalogSection {
    /// The deck formats legality is tracked for.
    Formats,
    /// The sealed-product types search_products' `type` takes.
    ProductTypes,
    /// The precon deck types search_precons' `type` takes.
    PreconTypes,
    /// When the card, price and sealed data were last refreshed.
    Freshness,
}

const ALL_SECTIONS: [CatalogSection; 4] = [
    CatalogSection::Formats,
    CatalogSection::ProductTypes,
    CatalogSection::PreconTypes,
    CatalogSection::Freshness,
];

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetCatalogInfoInput {
    /// Which sections to return: any of "formats", "product_types", "precon_types",
    /// "freshness". Omit for all four.
    #[schemars(length(min = 1, max = 4))]
    #[serde(default)]
    #[schemars(with = "Vec<CatalogSection>")]
    pub include: Option<Vec<CatalogSection>>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetCatalogInfoOutput {
    pub game: String,
    /// Every format legality is tracked for, in display order: `key` (the legality key),
    /// `label` (what `create_deck` stores when given it), `group`, the other spellings
    /// (`aliases`) that resolve to it, and whether it is one of the most played.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formats: Option<Vec<DeckFormat>>,
    /// Every sealed-product type, alphabetical — search_products' `type`, exactly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_types: Option<TypeList<String>>,
    /// Every precon deck type with its deck count, most decks first — search_precons'
    /// `type`, exactly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precon_types: Option<TypeList<PreconTypeRef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freshness: Option<Freshness>,
    /// How to read the sections returned.
    pub note: &'static str,
}

/// A bounded vocabulary: up to [`MAX_TYPES`] entries, with the exact count.
#[derive(Debug, Serialize)]
pub struct TypeList<T> {
    pub types: Vec<T>,
    /// How many there are in all.
    pub total: usize,
    /// Whether more exist than were listed.
    pub truncated: bool,
}

impl<T> TypeList<T> {
    fn new(all: Vec<T>) -> Self {
        let total = all.len();
        Self {
            types: all.into_iter().take(MAX_TYPES).collect(),
            total,
            truncated: total > MAX_TYPES,
        }
    }
}

/// When the catalog's data was last refreshed.
#[derive(Debug, Serialize)]
pub struct Freshness {
    /// The card data (cards, sets, rules text and the live card prices), from Scryfall's daily
    /// bulk file.
    pub cards: CardDataStatus,
    /// The newest daily card price-history snapshot ("YYYY-MM-DD"), or null before the first.
    pub card_prices_as_of: Option<String>,
    /// The sealed products and their live prices, from TCGCSV.
    pub sealed_products: DatasetStatus,
    /// The newest daily sealed-product price-history snapshot ("YYYY-MM-DD"), or null.
    pub sealed_prices_as_of: Option<String>,
    /// What sealed products contain (cards, packs, booster odds) and the precon decklists,
    /// from MTGJSON.
    pub sealed_contents: DatasetStatus,
}

/// The card-data import, as `GET /api/games/{game}/status` reports it minus its free-text
/// detail.
#[derive(Debug, Serialize)]
pub struct CardDataStatus {
    /// "idle" (never imported), "running", "complete" or "error".
    pub status: String,
    /// When the last import run ended (a failed one included).
    pub finished_at: Option<DateTimeUtc>,
    /// The provider's own timestamp of the card data now served: the live card prices are as
    /// of this.
    pub source_updated_at: Option<String>,
    pub sets_imported: i32,
    pub cards_imported: i32,
}

/// A provider sync's state.
#[derive(Debug, Serialize)]
pub struct DatasetStatus {
    /// "idle" (never synced), "running", "complete" or "error".
    pub status: String,
    /// When the last run ended (a failed one included).
    pub finished_at: Option<DateTimeUtc>,
}

impl DatasetStatus {
    fn from_row(row: Option<crate::entities::ingest_state::Model>) -> Self {
        match row {
            Some(row) => Self {
                status: row.status,
                finished_at: row.finished_at,
            },
            None => Self {
                status: "idle".to_string(),
                finished_at: None,
            },
        }
    }
}

const NOTE: &str = "formats: a deck's format is free text, but deck analysis (legality, the \
     command zone, the bracket) only understands a format whose key, label or alias appears \
     here (case and punctuation ignored) — pass the label, e.g. \"Commander\". product_types / precon_types: the exact \
     strings search_products' and search_precons' `type` take. freshness: a sync runs about \
     daily; \"error\" means the last refresh failed and the previous data is still served, \
     \"running\" that one is underway. Prices are in USD, except get_card's `eur` and `tix`.";

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Read the catalog's vocabularies and how current it is. `formats`: every deck format \
         legality is tracked for (key, label, group, accepted aliases, popular) — what \
         create_deck and update_deck's `format` should name. `product_types`: every sealed \
         product type (e.g. \"collector_display\"), exactly as search_products' `type` takes \
         it. `precon_types`: every precon deck type with its deck count (e.g. \"Commander \
         Deck\"), exactly as search_precons' `type` takes it. `freshness`: when the card data \
         (and the live card prices) was last imported and the provider's own timestamp of it, \
         the newest daily card and sealed price snapshots, and the state of the sealed product \
         and sealed contents syncs — use it to say how current a price is. Pass `include` to \
         read only some sections (all four by default); lists are capped at 200 with exact \
         `total`s.",
        input_schema::<GetCatalogInfoInput>(),
    )
    .with_title("Get catalog info")
    .with_annotations(read_only("Get catalog info"))
}

/// The sections a call asks for, in the fixed order (none named = all; an empty list is
/// refused, as a schema `minItems` the client may not enforce).
fn sections(include: Option<&[CatalogSection]>) -> Result<Vec<CatalogSection>, ToolFailure> {
    match include {
        None => Ok(ALL_SECTIONS.to_vec()),
        Some([]) => Err(ToolFailure::new(
            "include must name at least one section, or be omitted for all",
        )),
        Some(wanted) => Ok(ALL_SECTIONS
            .into_iter()
            .filter(|section| wanted.contains(section))
            .collect()),
    }
}

/// The newest `as_of_date` in a game's card price history (index-only: `game` seeks, the
/// scan walks `as_of_date` descending and stops at the first entry).
async fn newest_card_snapshot(state: &AppState, game: &str) -> Result<Option<String>, AppError> {
    Ok(CardPriceHistory::find()
        .select_only()
        .column(card_price_history::Column::AsOfDate)
        .filter(card_price_history::Column::Game.eq(game))
        .order_by_desc(card_price_history::Column::AsOfDate)
        .limit(1)
        .into_tuple::<String>()
        .one(&state.db)
        .await?)
}

/// [`newest_card_snapshot`]'s sealed-product twin.
async fn newest_product_snapshot(state: &AppState, game: &str) -> Result<Option<String>, AppError> {
    Ok(ProductPriceHistory::find()
        .select_only()
        .column(product_price_history::Column::AsOfDate)
        .filter(product_price_history::Column::Game.eq(game))
        .order_by_desc(product_price_history::Column::AsOfDate)
        .limit(1)
        .into_tuple::<String>()
        .one(&state.db)
        .await?)
}

async fn freshness(state: &AppState, game: &str) -> Result<Freshness, AppError> {
    let cards = ingest_status_for(state, game).await?;
    let sealed_products =
        ingest_state::load(&state.db, game, crate::tcgcsv::PRODUCTS_DATASET).await?;
    let sealed_contents = ingest_state::load(&state.db, game, crate::mtgjson::DATASET).await?;
    Ok(Freshness {
        cards: CardDataStatus {
            status: cards.status,
            finished_at: cards.finished_at,
            source_updated_at: cards.source_updated_at,
            sets_imported: cards.sets_imported,
            cards_imported: cards.cards_imported,
        },
        card_prices_as_of: newest_card_snapshot(state, game).await?,
        sealed_products: DatasetStatus::from_row(sealed_products),
        sealed_prices_as_of: newest_product_snapshot(state, game).await?,
        sealed_contents: DatasetStatus::from_row(sealed_contents),
    })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetCatalogInfoInput,
) -> Result<GetCatalogInfoOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let wanted = sections(input.include.as_deref())?;
    let state = ctx.state;
    let mut output = GetCatalogInfoOutput {
        game,
        formats: None,
        product_types: None,
        precon_types: None,
        freshness: None,
        note: NOTE,
    };
    for section in wanted {
        let game = output.game.as_str();
        match section {
            CatalogSection::Formats => output.formats = Some(deck_formats_for(game)),
            CatalogSection::ProductTypes => {
                output.product_types = Some(TypeList::new(product_types(state, game).await?))
            }
            CatalogSection::PreconTypes => {
                output.precon_types = Some(TypeList::new(precon_types(state, game).await?))
            }
            CatalogSection::Freshness => output.freshness = Some(freshness(state, game).await?),
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_default_to_all_in_a_fixed_order_and_refuse_an_empty_list() {
        assert_eq!(sections(None).ok(), Some(ALL_SECTIONS.to_vec()));
        assert_eq!(
            sections(Some(&[CatalogSection::Freshness, CatalogSection::Formats])).ok(),
            Some(vec![CatalogSection::Formats, CatalogSection::Freshness])
        );
        assert_eq!(
            sections(Some(&[CatalogSection::Formats, CatalogSection::Formats])).ok(),
            Some(vec![CatalogSection::Formats])
        );
        assert!(sections(Some(&[])).is_err());
    }

    #[test]
    fn a_section_reads_as_its_wire_name() {
        let parsed: GetCatalogInfoInput = serde_json::from_value(serde_json::json!({
            "include": ["formats", "product_types", "precon_types", "freshness"]
        }))
        .expect("parses");
        assert_eq!(parsed.include, Some(ALL_SECTIONS.to_vec()));
        assert!(
            serde_json::from_value::<GetCatalogInfoInput>(
                serde_json::json!({ "include": ["sets"] })
            )
            .is_err()
        );
    }

    #[test]
    fn a_type_list_is_capped_with_an_exact_total() {
        let short = TypeList::new(vec!["a".to_string(), "b".to_string()]);
        assert_eq!(
            (short.types.len(), short.total, short.truncated),
            (2, 2, false)
        );
        let long = TypeList::new((0..MAX_TYPES + 5).collect::<Vec<_>>());
        assert_eq!(long.types.len(), MAX_TYPES);
        assert_eq!(long.total, MAX_TYPES + 5);
        assert!(long.truncated);
    }

    #[test]
    fn a_missing_sync_row_reads_as_idle() {
        let idle = DatasetStatus::from_row(None);
        assert_eq!(idle.status, "idle");
        assert!(idle.finished_at.is_none());
    }

    #[test]
    fn the_description_points_the_deck_and_search_tools_here() {
        let description = tool().description.unwrap_or_default().to_string();
        for phrase in [
            "create_deck and update_deck's `format`",
            "search_products' `type`",
            "search_precons' `type`",
            "how current a price is",
        ] {
            assert!(description.contains(phrase), "{phrase}");
        }
        assert!(NOTE.contains("USD"));
    }
}
