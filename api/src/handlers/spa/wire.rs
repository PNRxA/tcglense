//! The slices of the wire DTOs the page metadata reads, as `Deserialize` views.
//!
//! The browser builds a page's head from the JSON it fetched; the server builds the same head
//! from the same DTOs, serialised to that JSON and read back through these views (see
//! [`super::load`]). Going through the wire shape — rather than reading the Rust structs'
//! fields directly — keeps the port honest: the golden fixture's inputs are wire JSON, and a
//! renamed wire field fails to deserialise here (the page then falls back to the plain shell)
//! instead of silently reading `None`.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaCard {
    pub id: String,
    pub name: String,
    pub set_code: String,
    pub set_name: String,
    pub collector_number: String,
    pub rarity: Option<String>,
    pub lang: String,
    pub released_at: Option<String>,
    pub mana_cost: Option<String>,
    pub cmc: Option<f64>,
    pub type_line: Option<String>,
    pub oracle_text: Option<String>,
    pub power: Option<String>,
    pub toughness: Option<String>,
    pub loyalty: Option<String>,
    pub color_identity: Vec<String>,
    pub prices: MetaCardPrices,
    pub has_image: bool,
    pub faces: Vec<MetaFace>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaCardPrices {
    pub usd: Option<String>,
    pub usd_foil: Option<String>,
    pub usd_etched: Option<String>,
    pub eur: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaFace {
    pub oracle_text: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaProduct {
    pub id: String,
    pub name: String,
    pub set_code: String,
    pub set_name: Option<String>,
    pub product_type: String,
    pub url: Option<String>,
    pub has_image: bool,
    pub prices: MetaProductPrices,
    pub msrp: Option<String>,
    pub released_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaProductPrices {
    pub usd: Option<String>,
    pub usd_foil: Option<String>,
}

/// A linked catalog entity on a component — only its id is read (for the `isRelatedTo` URL).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaRef {
    pub id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaComponent {
    pub name: String,
    pub quantity: i64,
    pub product: Option<MetaRef>,
    pub card: Option<MetaRef>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaPrecon {
    pub slug: String,
    pub name: String,
    pub set_code: String,
    pub set_name: Option<String>,
    pub deck_type: String,
    pub card_count: i64,
    pub product: Option<MetaProduct>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaKeyword {
    pub name: String,
    pub slug: String,
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaRulesSource {
    pub name: String,
}

/// Any rule entry shape (`RuleEntry` / `RuleRef`): the fields every one carries.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaRuleEntry {
    pub number: String,
    pub text: String,
    pub heading: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetaRuleLookup {
    pub source: MetaRulesSource,
    pub rule: MetaRuleEntry,
    pub ancestors: Vec<MetaRuleEntry>,
    pub children: Vec<MetaRuleEntry>,
}
