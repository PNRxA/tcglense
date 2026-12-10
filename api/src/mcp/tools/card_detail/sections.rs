//! `get_card`'s optional sections, each one REST route's core over the already-loaded card
//! row, projected compactly and bounded: `/rulings` ([`card_ruling_list`]), `/prices`
//! ([`card_price_history`]), `/combos` ([`card_combo_list`], plus the deck analysis'
//! "any combo data?" probe, [`combo_data_available`]), `/sealed` ([`card_sealed_refs`]),
//! `/precons` ([`card_precon_page`]), `/art-tags` ([`card_art_tag_list`]) and `/oracle-tags`
//! ([`card_oracle_tag_list`]).

use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::entities::card;
use crate::handlers::catalog::{
    card_art_tag_list, card_combo_list, card_oracle_tag_list, card_price_history, card_ruling_list,
    card_sealed_refs,
};
use crate::handlers::precons::{CardPreconsParams, card_precon_page};
use crate::handlers::shared::combos::combo_data_available;
use crate::mcp::dto::truncate_chars;

use super::super::products::ProductSummary;
use super::super::{ToolContext, ToolFailure};
use crate::error::AppError;

/// Most combos listed (`total` is exact; the core itself stops at 50).
pub const MAX_LISTED_COMBOS: usize = 25;
/// A combo's description and prerequisites are cut to this many characters (its `url` has
/// the whole text).
pub const MAX_COMBO_TEXT_CHARS: usize = 400;
/// Most sealed products listed (`total` is exact).
pub const MAX_LISTED_PRODUCTS: usize = 50;
/// Precons per `precons_page`.
pub const PRECON_PAGE_SIZE: u64 = 25;
/// Most price points returned — the newest kept. Every range is already downsampled, so this
/// only bites on a very long "all" series.
pub const MAX_PRICE_POINTS: usize = 120;
/// What a card's product memberships do and do not mean — the sealed wording rule.
pub const PRODUCTS_NOTE: &str = "Only `membership: \"contains\"` means the card is in every \
     copy of the product. \"booster\" means it can be pulled from the product's boosters and \
     \"variable\" that it may be included — neither is contents. No quantities are known.";

/// A section `get_card` can add.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "snake_case")]
pub enum CardSection {
    /// Official rulings, oldest first.
    Rulings,
    /// The printing's price history over `range`.
    PriceHistory,
    /// Commander Spellbook combos the card is a piece of.
    Combos,
    /// Sealed products the printing is in or can be pulled from.
    Products,
    /// Preconstructed decks containing any printing of the card.
    Precons,
    /// Tags describing what the artwork depicts.
    ArtTags,
    /// Tags describing what the card does — its function or role.
    OracleTags,
}

/// A price-history window (the REST route's `range`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
pub enum PriceRangeArg {
    /// The last 7 days, daily.
    #[serde(rename = "7d")]
    Days7,
    /// The last 30 days, daily.
    #[serde(rename = "30d")]
    Days30,
    /// The last year, weekly (the default).
    #[default]
    #[serde(rename = "1y")]
    Year1,
    /// The last 2 years, fortnightly.
    #[serde(rename = "2y")]
    Years2,
    /// The last 3 years, monthly.
    #[serde(rename = "3y")]
    Years3,
    /// All of history, every ~2 months.
    #[serde(rename = "all")]
    All,
}

impl PriceRangeArg {
    /// The REST route's `range` token.
    pub fn token(self) -> &'static str {
        match self {
            Self::Days7 => "7d",
            Self::Days30 => "30d",
            Self::Year1 => "1y",
            Self::Years2 => "2y",
            Self::Years3 => "3y",
            Self::All => "all",
        }
    }
}

/// Keep the newest `max` of an oldest-first series: `(kept, truncated)`.
pub fn newest<T>(mut points: Vec<T>, max: usize) -> (Vec<T>, bool) {
    let truncated = points.len() > max;
    if truncated {
        points.drain(..points.len() - max);
    }
    (points, truncated)
}

// ---------- rulings ----------

#[derive(Debug, Serialize)]
pub struct RulingOut {
    /// Who issued it: "wotc" or "scryfall".
    pub source: String,
    /// "YYYY-MM-DD".
    pub published_at: String,
    pub comment: String,
}

pub async fn rulings(
    ctx: &ToolContext<'_>,
    game: &str,
    card: &card::Model,
) -> Result<Vec<RulingOut>, ToolFailure> {
    Ok(card_ruling_list(ctx.state, game, card)
        .await?
        .into_iter()
        .map(|ruling| RulingOut {
            source: ruling.source,
            published_at: ruling.published_at,
            comment: ruling.comment,
        })
        .collect())
}

// ---------- price history ----------

#[derive(Debug, Serialize)]
pub struct PriceHistoryOut {
    /// The window asked for.
    pub range: PriceRangeArg,
    /// Oldest first; prices are USD decimal strings, `null` = no price that day.
    pub points: Vec<CardPricePointOut>,
    /// Whether older points were dropped to stay within the cap.
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct CardPricePointOut {
    /// "YYYY-MM-DD".
    pub date: String,
    pub usd: Option<String>,
    pub usd_foil: Option<String>,
    pub usd_etched: Option<String>,
}

pub async fn price_history(
    ctx: &ToolContext<'_>,
    game: &str,
    card: &card::Model,
    range: PriceRangeArg,
) -> Result<PriceHistoryOut, ToolFailure> {
    let series = card_price_history(ctx.state, game, card, Some(range.token())).await?;
    let (points, truncated) = newest(series, MAX_PRICE_POINTS);
    Ok(PriceHistoryOut {
        range,
        points: points
            .into_iter()
            .map(|point| CardPricePointOut {
                date: point.date,
                usd: point.usd,
                usd_foil: point.usd_foil,
                usd_etched: point.usd_etched,
            })
            .collect(),
        truncated,
    })
}

// ---------- combos ----------

#[derive(Debug, Serialize)]
pub struct CombosOut {
    /// `false` = no combo data on this server: an empty list is then unknown, not "none".
    pub available: bool,
    /// Most-played first.
    pub combos: Vec<CardComboOut>,
    /// Combos the card is a piece of (exact).
    pub total: i64,
    pub truncated: bool,
    /// Attribution: the data is Commander Spellbook's.
    pub source: String,
    pub source_url: String,
}

#[derive(Debug, Serialize)]
pub struct CardComboOut {
    pub id: String,
    /// The combo's page on Commander Spellbook (the whole description is there).
    pub url: String,
    pub identity: Vec<String>,
    /// `null` = no mana needed.
    pub mana_needed: Option<String>,
    /// `null` = no prerequisites beyond the pieces.
    pub prerequisites: Option<String>,
    pub description: String,
    pub produces: Vec<String>,
    /// Wildcard requirements ("a sacrifice outlet").
    pub templates: Vec<String>,
    /// Higher is more played.
    pub popularity: i32,
    /// `null` = upstream set no tag.
    pub bracket_tag: Option<String>,
    pub pieces: Vec<ComboPieceOut>,
}

#[derive(Debug, Serialize)]
pub struct ComboPieceOut {
    pub name: String,
    pub quantity: i32,
    /// It has to be in the command zone.
    pub must_be_commander: bool,
    /// A printing of it (`null` when the catalog holds none).
    pub card_id: Option<String>,
}

pub async fn combos(
    ctx: &ToolContext<'_>,
    game: &str,
    card: &card::Model,
) -> Result<CombosOut, ToolFailure> {
    let available = combo_data_available(&ctx.state.db, game)
        .await
        .map_err(AppError::from)?;
    let found = card_combo_list(ctx.state, game, card).await?;
    let listed: Vec<_> = found.combos.into_iter().take(MAX_LISTED_COMBOS).collect();
    Ok(CombosOut {
        available,
        truncated: i64::try_from(listed.len()).unwrap_or(i64::MAX) < found.total,
        combos: listed
            .into_iter()
            .map(|combo| {
                let summary = combo.summary;
                CardComboOut {
                    id: summary.id,
                    url: summary.url,
                    identity: summary.identity,
                    mana_needed: summary.mana_needed,
                    prerequisites: summary
                        .prerequisites
                        .map(|text| truncate_chars(&text, MAX_COMBO_TEXT_CHARS)),
                    description: truncate_chars(&summary.description, MAX_COMBO_TEXT_CHARS),
                    produces: summary.produces,
                    templates: summary.templates,
                    popularity: summary.popularity,
                    bracket_tag: summary.bracket_tag,
                    pieces: combo
                        .pieces
                        .into_iter()
                        .map(|piece| ComboPieceOut {
                            name: piece.name,
                            quantity: piece.quantity,
                            must_be_commander: piece.must_be_commander,
                            card_id: piece.card_id,
                        })
                        .collect(),
                }
            })
            .collect(),
        total: found.total,
        source: found.source,
        source_url: found.source_url,
    })
}

// ---------- sealed products ----------

#[derive(Debug, Serialize)]
pub struct ProductsOut {
    /// `contains` first, then `booster`, then `variable`; by name within each.
    pub products: Vec<CardProductOut>,
    /// Products listing this printing (exact).
    pub total: usize,
    pub truncated: bool,
    /// What `membership` means — read it before describing contents.
    pub note: &'static str,
}

#[derive(Debug, Serialize)]
pub struct CardProductOut {
    #[serde(flatten)]
    pub product: ProductSummary,
    /// "contains" (in every copy), "booster" (can be pulled) or "variable" (may be included).
    pub membership: String,
    /// The card appears in this product only as a foil.
    pub foil_only: bool,
}

pub async fn products(
    ctx: &ToolContext<'_>,
    game: &str,
    card: &card::Model,
) -> Result<ProductsOut, ToolFailure> {
    let refs = card_sealed_refs(ctx.state, game, card).await?;
    let total = refs.len();
    Ok(ProductsOut {
        products: refs
            .into_iter()
            .take(MAX_LISTED_PRODUCTS)
            .map(|entry| CardProductOut {
                product: ProductSummary::new(ctx.links, game, entry.product),
                membership: entry.membership,
                foil_only: entry.foil,
            })
            .collect(),
        total,
        truncated: total > MAX_LISTED_PRODUCTS,
        note: PRODUCTS_NOTE,
    })
}

// ---------- precons ----------

#[derive(Debug, Serialize)]
pub struct PreconsOut {
    /// Newest deck first.
    pub precons: Vec<CardPreconOut>,
    pub page: u64,
    /// Precons containing the card (exact).
    pub total: u64,
    /// Whether a later `precons_page` has more.
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct CardPreconOut {
    /// get_precon's `slug`.
    pub slug: String,
    pub name: String,
    pub set_code: String,
    /// e.g. "Commander Deck".
    pub deck_type: String,
    pub released_at: Option<String>,
    /// Copies of the card in the deck — any board, any printing, any finish.
    pub quantity: i64,
    /// Every copy is foil.
    pub foil_only: bool,
    /// A copy sits in the deck's command zone.
    pub commander: bool,
    /// An absolute link to the precon's page on the site.
    pub url: String,
}

pub async fn precons(
    ctx: &ToolContext<'_>,
    game: &str,
    card: &card::Model,
    page: u32,
) -> Result<PreconsOut, ToolFailure> {
    let params = CardPreconsParams {
        page: Some(u64::from(page)),
        page_size: Some(PRECON_PAGE_SIZE),
    };
    let found = card_precon_page(ctx.state, game, card, &params).await?;
    Ok(PreconsOut {
        precons: found
            .data
            .into_iter()
            .map(|entry| CardPreconOut {
                url: ctx.links.precon_page(game, &entry.precon.slug),
                slug: entry.precon.slug,
                name: entry.precon.name,
                set_code: entry.precon.set_code,
                deck_type: entry.precon.deck_type,
                released_at: entry.precon.released_at,
                quantity: entry.quantity,
                foil_only: entry.foil,
                commander: entry.commander,
            })
            .collect(),
        page: found.page,
        total: found.total,
        has_more: found.has_more,
    })
}

// ---------- art tags ----------

pub type ArtTagsOut = Vec<ArtTagOut>;

#[derive(Debug, Serialize)]
pub struct ArtTagOut {
    /// The value the art:<slug> search filter takes.
    pub slug: String,
    pub label: String,
}

pub async fn art_tags(
    ctx: &ToolContext<'_>,
    game: &str,
    card: &card::Model,
) -> Result<ArtTagsOut, ToolFailure> {
    Ok(card_art_tag_list(ctx.state, game, card)
        .await?
        .into_iter()
        .map(|tag| ArtTagOut {
            slug: tag.slug,
            label: tag.label,
        })
        .collect())
}

// ---------- oracle tags ----------

pub type OracleTagsOut = Vec<OracleTagOut>;

#[derive(Debug, Serialize)]
pub struct OracleTagOut {
    /// The value the otag:<slug> search filter takes.
    pub slug: String,
    pub label: String,
}

pub async fn oracle_tags(
    ctx: &ToolContext<'_>,
    game: &str,
    card: &card::Model,
) -> Result<OracleTagsOut, ToolFailure> {
    Ok(card_oracle_tag_list(ctx.state, game, card)
        .await?
        .into_iter()
        .map(|tag| OracleTagOut {
            slug: tag.slug,
            label: tag.label,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_series_keeps_its_newest_points() {
        let (kept, truncated) = newest((1..=5).collect::<Vec<_>>(), 3);
        assert_eq!(kept, [3, 4, 5]);
        assert!(truncated);
        let (kept, truncated) = newest(vec![1, 2], 3);
        assert_eq!(kept, [1, 2]);
        assert!(!truncated);
    }

    #[test]
    fn range_tokens_are_the_rest_routes() {
        for (range, token) in [
            (PriceRangeArg::Days7, "7d"),
            (PriceRangeArg::Days30, "30d"),
            (PriceRangeArg::Year1, "1y"),
            (PriceRangeArg::Years2, "2y"),
            (PriceRangeArg::Years3, "3y"),
            (PriceRangeArg::All, "all"),
        ] {
            assert_eq!(range.token(), token);
            // The wire spelling is the token too.
            assert_eq!(serde_json::to_value(range).unwrap(), token);
            crate::handlers::shared::PriceRange::parse(token).expect("a REST range");
        }
        assert_eq!(PriceRangeArg::default(), PriceRangeArg::Year1);
    }

    #[test]
    fn the_products_note_keeps_the_sealed_wording_rule() {
        assert!(PRODUCTS_NOTE.contains("Only `membership: \"contains\"`"));
        assert!(PRODUCTS_NOTE.contains("neither is contents"));
    }
}
