//! The `get_deck_analysis` kinds that list cards — tokens, combos, pricing and the
//! goldfish hand — projected compactly (full card payloads become [`CardLine`]s, long lists
//! are capped beside their exact counts). The shared caps and the rest of the kinds are in
//! [`super::project`].

use std::collections::HashMap;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::Serialize;

use crate::entities::deck_section;
use crate::entities::prelude::DeckSection;
use crate::error::AppError;
use crate::handlers::decks::{
    DeckCombo, DeckComboMissing, DeckComboPiece, DeckCombos, DeckPricing, DeckPricingLine,
    DeckToken, DeckTokenSource, DeckTokens, GoldfishHand,
};
use crate::mcp::dto::{CardLine, truncate_chars};
use crate::state::AppState;

use super::project::{
    MAX_COMBO_TEXT_CHARS, MAX_LISTED_COMBOS, MAX_LISTED_PRICE_LINES, MAX_LISTED_TOKEN_SOURCES,
    MAX_LISTED_TOKENS, capped, short_of,
};

// ---------- tokens ----------

#[derive(Debug, Serialize)]
pub struct TokensOut {
    /// Most-made first. Says which tokens to bring, never how many.
    pub tokens: Vec<TokenOut>,
    /// Tokens the deck makes (exact).
    pub total: usize,
    pub truncated: bool,
    /// Deck cards not yet checked for tokens; while non-zero the list is a floor, not the
    /// whole answer.
    pub unchecked_count: i64,
}

#[derive(Debug, Serialize)]
pub struct TokenOut {
    /// Distinguishes tokens that share a name.
    pub key: String,
    pub name: String,
    pub type_line: Option<String>,
    /// A printing of the token; `null` when the catalog holds none.
    pub card: Option<CardLine>,
    /// The deck's cards that make it, capped.
    pub sources: Vec<DeckTokenSource>,
    /// Distinct deck cards that make it (exact).
    pub source_count: i64,
    pub sources_truncated: bool,
}

fn token(token: DeckToken) -> TokenOut {
    let sources: Vec<DeckTokenSource> = token
        .sources
        .into_iter()
        .take(MAX_LISTED_TOKEN_SOURCES)
        .collect();
    TokenOut {
        sources_truncated: short_of(sources.len(), token.source_count),
        sources,
        key: token.key,
        name: token.name,
        type_line: token.type_line,
        card: token.card.map(CardLine::from),
        source_count: token.source_count,
    }
}

pub fn tokens(tokens: DeckTokens) -> TokensOut {
    let total = tokens.tokens.len();
    let (listed, truncated) = capped(tokens.tokens, MAX_LISTED_TOKENS);
    TokensOut {
        tokens: listed.into_iter().map(token).collect(),
        total,
        truncated,
        unchecked_count: tokens.unchecked_count,
    }
}

// ---------- combos ----------

#[derive(Debug, Serialize)]
pub struct CombosOut {
    /// `false` = no combo data on this server: the lists are then unknown, not empty.
    pub available: bool,
    /// Combos the deck can assemble, fewest pieces first, then most-played.
    pub combos: Vec<ComboOut>,
    /// Exact.
    pub combo_count: i64,
    pub combos_truncated: bool,
    /// Combos exactly one card (or template, or commander swap) away, most-played first.
    pub almost: Vec<ComboOut>,
    /// Exact.
    pub almost_count: i64,
    pub almost_truncated: bool,
    /// Attribution: the data is Commander Spellbook's.
    pub source: String,
    pub source_url: String,
}

#[derive(Debug, Serialize)]
pub struct ComboOut {
    pub id: String,
    /// The combo's page on Commander Spellbook (the whole description is there).
    pub url: String,
    pub identity: Vec<String>,
    /// `null` = no mana needed (unlike most of this tool's nulls, this one means none).
    pub mana_needed: Option<String>,
    /// `null` = no prerequisites beyond the pieces.
    pub prerequisites: Option<String>,
    pub description: String,
    pub produces: Vec<String>,
    /// Wildcard requirements ("a sacrifice outlet") — always counted as missing.
    pub templates: Vec<String>,
    /// Higher is more played.
    pub popularity: i32,
    /// `null` = upstream set no tag.
    pub bracket_tag: Option<String>,
    pub pieces: Vec<DeckComboPiece>,
    /// What the deck still needs — empty for a combo it can assemble.
    pub missing: Vec<DeckComboMissing>,
}

fn combo(combo: DeckCombo) -> ComboOut {
    let summary = combo.summary;
    ComboOut {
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
        pieces: combo.pieces,
        missing: combo.missing,
    }
}

pub fn combos(combos: DeckCombos) -> CombosOut {
    let listed: Vec<DeckCombo> = combos.combos.into_iter().take(MAX_LISTED_COMBOS).collect();
    let almost: Vec<DeckCombo> = combos.almost.into_iter().take(MAX_LISTED_COMBOS).collect();
    CombosOut {
        available: combos.available,
        combos_truncated: short_of(listed.len(), combos.combo_count),
        combos: listed.into_iter().map(combo).collect(),
        combo_count: combos.combo_count,
        almost_truncated: short_of(almost.len(), combos.almost_count),
        almost: almost.into_iter().map(combo).collect(),
        almost_count: combos.almost_count,
        source: combos.source,
        source_url: combos.source_url,
    }
}

// ---------- pricing ----------

#[derive(Debug, Serialize)]
pub struct PricingOut {
    /// The deck's value as held, maybeboard excluded — the same figure get_deck reports.
    /// `null` when nothing is priced.
    pub total_usd: Option<String>,
    /// The value if every row with a known saving took its cheapest printing.
    pub cheapest_total_usd: Option<String>,
    /// The summed known savings.
    pub saving_usd: Option<String>,
    /// Rows with no price in either finish; while non-zero `total_usd` is a floor.
    pub unpriced_count: i64,
    /// Rows a cheaper printing would save money on.
    pub swappable_count: i64,
    /// Most expensive first (unpriced last), capped.
    pub lines: Vec<PriceLineOut>,
    /// Rows in the deck proper (exact).
    pub line_count: usize,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct PriceLineOut {
    pub card: CardLine,
    pub section: String,
    pub quantity: i32,
    pub foil_quantity: i32,
    /// The row's value as held; `null` = unpriced, never zero.
    pub price_usd: Option<String>,
    /// The cheapest priced printing at the row's own finish split (possibly the held one);
    /// `null` when none is priced in every finish the row holds.
    pub cheapest: Option<CheapestOut>,
    /// `price_usd` minus the cheapest's; `null` when either side is unknown.
    pub saving_usd: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CheapestOut {
    pub card: CardLine,
    /// What the row would cost as this printing.
    pub price_usd: String,
}

/// The deck's section names by id, for the pricing rows (the deck is already proven the
/// caller's by the pricing core).
pub async fn section_names(
    state: &AppState,
    deck_id: i32,
) -> Result<HashMap<i32, String>, AppError> {
    Ok(DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck_id))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|section| (section.id, section.name))
        .collect())
}

fn price_line(line: DeckPricingLine, sections: &HashMap<i32, String>) -> PriceLineOut {
    PriceLineOut {
        card: CardLine::from(line.card),
        section: sections.get(&line.section_id).cloned().unwrap_or_default(),
        quantity: line.quantity,
        foil_quantity: line.foil_quantity,
        price_usd: line.price_usd,
        cheapest: line.cheapest.map(|cheapest| CheapestOut {
            card: CardLine::from(cheapest.card),
            price_usd: cheapest.price_usd,
        }),
        saving_usd: line.saving_usd,
    }
}

pub fn pricing(pricing: DeckPricing, sections: &HashMap<i32, String>) -> PricingOut {
    let line_count = pricing.lines.len();
    let (lines, truncated) = capped(pricing.lines, MAX_LISTED_PRICE_LINES);
    PricingOut {
        total_usd: pricing.total_usd,
        cheapest_total_usd: pricing.cheapest_total_usd,
        saving_usd: pricing.saving_usd,
        unpriced_count: pricing.unpriced_count,
        swappable_count: pricing.swappable_count,
        lines: lines
            .into_iter()
            .map(|line| price_line(line, sections))
            .collect(),
        line_count,
        truncated,
    }
}

// ---------- goldfish ----------

#[derive(Debug, Serialize)]
pub struct GoldfishOut {
    /// The seed this hand was shuffled with — pass it back as `seed` to deal it again.
    pub seed: u32,
    pub mulligans: u32,
    /// Opening hand size dealt.
    pub opening: u32,
    /// Cards drawn past the opening hand.
    pub draws: u32,
    /// Cards still to put on the bottom (one per mulligan, London).
    pub to_bottom: u32,
    /// The hand, in draw order.
    pub hand: Vec<CardLine>,
    pub bottomed: Vec<CardLine>,
    /// Cards left in the library.
    pub library_size: i64,
    /// The shuffled library's size before dealing.
    pub library_total: i64,
}

pub fn goldfish(hand: GoldfishHand) -> GoldfishOut {
    GoldfishOut {
        seed: hand.seed,
        mulligans: hand.mulligans,
        opening: hand.opening,
        draws: hand.draws,
        to_bottom: hand.to_bottom,
        hand: hand.hand.into_iter().map(CardLine::from).collect(),
        bottomed: hand.bottomed.into_iter().map(CardLine::from).collect(),
        library_size: hand.library_size,
        library_total: hand.library_total,
    }
}
