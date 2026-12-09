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
use super::sections::AnalysisSections;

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
    /// Rows a cheaper printing would save money on — across the whole deck, not this page.
    pub swappable_count: i64,
    /// This page's rows: most expensive first (unpriced last), 50 a page.
    pub lines: Vec<PriceLineOut>,
    /// Rows in the deck proper (exact) — every page's together.
    pub line_count: usize,
    /// This page (1-based).
    pub page: u32,
    /// Whether a later page has more rows.
    pub has_more: bool,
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

/// The whole deck's totals, and `page`'s rows of the core's stable order (price, then name,
/// then the row's identity) — the paging is a window over one answer, never a re-fold.
pub fn pricing(pricing: DeckPricing, sections: &HashMap<i32, String>, page: u32) -> PricingOut {
    let line_count = pricing.lines.len();
    let skip = (page.max(1) as usize - 1).saturating_mul(MAX_LISTED_PRICE_LINES);
    let lines: Vec<DeckPricingLine> = pricing
        .lines
        .into_iter()
        .skip(skip)
        .take(MAX_LISTED_PRICE_LINES)
        .collect();
    let has_more = skip.saturating_add(lines.len()) < line_count;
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
        page,
        has_more,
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
    /// The sections shuffled as the library, by name, in display order.
    pub sections: Vec<String>,
}

pub fn goldfish(hand: GoldfishHand, sections: &AnalysisSections) -> GoldfishOut {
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
        sections: sections.names(&hand.section_ids),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::card;
    use crate::handlers::shared::CardResponse;

    fn line(index: usize) -> DeckPricingLine {
        DeckPricingLine {
            card: CardResponse::from(card::Model {
                name: format!("Card {index:03}"),
                external_id: format!("id-{index}"),
                ..crate::test_support::card_model(index as i32 + 1)
            }),
            section_id: 1,
            quantity: 1,
            foil_quantity: 0,
            price_usd: Some("1.00".into()),
            cheapest: None,
            saving_usd: None,
        }
    }

    fn deck(rows: usize) -> DeckPricing {
        DeckPricing {
            lines: (0..rows).map(line).collect(),
            total_usd: Some(format!("{rows}.00")),
            cheapest_total_usd: Some("1.00".into()),
            saving_usd: Some("2.00".into()),
            unpriced_count: 0,
            swappable_count: 77,
        }
    }

    #[test]
    fn pricing_pages_reach_every_row_with_whole_deck_totals() {
        let sections: HashMap<i32, String> = [(1, "Mainboard".to_string())].into();
        let rows = MAX_LISTED_PRICE_LINES * 2 + 7;
        let mut seen: Vec<String> = Vec::new();
        for page in 1..=3 {
            let out = pricing(deck(rows), &sections, page);
            // Totals are the deck's on every page, never this page's.
            assert_eq!(out.line_count, rows);
            assert_eq!(out.total_usd.as_deref(), Some("107.00"));
            assert_eq!(out.cheapest_total_usd.as_deref(), Some("1.00"));
            assert_eq!(out.swappable_count, 77);
            assert_eq!(out.page, page);
            assert_eq!(out.has_more, page < 3, "page {page}");
            let expected = if page < 3 { MAX_LISTED_PRICE_LINES } else { 7 };
            assert_eq!(out.lines.len(), expected, "page {page}");
            assert!(out.lines.iter().all(|l| l.section == "Mainboard"));
            seen.extend(out.lines.into_iter().map(|l| l.card.id));
        }
        // Every row once, in the core's order.
        assert_eq!(
            seen,
            (0..rows).map(|i| format!("id-{i}")).collect::<Vec<_>>()
        );
        // Past the end: no rows, no more — and still the deck's totals.
        let past = pricing(deck(rows), &sections, 4);
        assert!(past.lines.is_empty() && !past.has_more);
        assert_eq!(past.line_count, rows);
        let small = pricing(deck(3), &sections, 1);
        assert_eq!((small.lines.len(), small.has_more), (3, false));
    }

    #[test]
    fn the_goldfish_names_its_library() {
        let sections = AnalysisSections::from_pairs(&[(4, "Main"), (5, "Side")], "deck");
        let hand = GoldfishHand {
            seed: 1,
            mulligans: 1,
            opening: 7,
            draws: 2,
            to_bottom: 0,
            hand: Vec::new(),
            bottomed: Vec::new(),
            library_size: 50,
            library_total: 60,
            section_ids: vec![5, 4],
        };
        let out = goldfish(hand, &sections);
        assert_eq!(out.sections, ["Main", "Side"]);
        assert_eq!((out.draws, out.mulligans, out.seed), (2, 1, 1));
    }
}
