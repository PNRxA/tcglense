//! The card facts a bot and the auto-build judge a card by — a handful of catalog columns,
//! read once per request (never a whole `cards` row) and reduced to integers so every score
//! is exact and platform-independent.

use std::collections::HashMap;

use sea_orm::FromQueryResult;

use crate::handlers::decks::is_basic_land_type_line;
use crate::handlers::shared::valuation::price_cents;

/// The five colours in WUBRG order; a colour set is a bitmask over this order.
pub const COLORS: [char; 5] = ['W', 'U', 'B', 'R', 'G'];

/// Facts by internal card id.
pub type FactsMap = HashMap<i32, CardFacts>;

/// A card's rarity as the bots weigh it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rarity {
    #[default]
    Common,
    Uncommon,
    Rare,
    Mythic,
    /// Special / bonus / anything else upstream names.
    Other,
}

impl Rarity {
    fn parse(raw: Option<&str>) -> Self {
        match raw.unwrap_or_default().to_ascii_lowercase().as_str() {
            "common" => Self::Common,
            "uncommon" => Self::Uncommon,
            "rare" => Self::Rare,
            "mythic" => Self::Mythic,
            _ => Self::Other,
        }
    }
}

/// The columns the facts are read from (`select_only` — a `cards` row is ~70 columns).
#[derive(Debug, FromQueryResult)]
pub struct CardFactsRow {
    pub id: i32,
    pub rarity: Option<String>,
    pub colors: Option<String>,
    pub color_identity: Option<String>,
    pub mana_cost: Option<String>,
    pub cmc: Option<f64>,
    pub type_line: Option<String>,
    pub edhrec_rank: Option<i32>,
    pub price_usd: Option<String>,
}

/// What a bot (and the auto-build) knows about a card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardFacts {
    /// Colour bitmask over [`COLORS`].
    pub colors: u8,
    /// Coloured mana symbols in the cost, per colour (a hybrid symbol counts for both).
    pub pips: [u8; 5],
    pub rarity: Rarity,
    /// Mana value, rounded down.
    pub cmc: u32,
    pub is_land: bool,
    pub is_basic_land: bool,
    pub is_creature: bool,
    pub edhrec_rank: Option<i32>,
    /// Regular (non-foil) price in cents — a weak power proxy, never a reason on its own.
    pub price_cents: Option<i64>,
}

impl CardFacts {
    pub fn from_row(row: &CardFactsRow) -> Self {
        let type_line = row.type_line.as_deref().unwrap_or_default();
        // Colours as stated. The sync stores no `colors` for a colourless card (`[]` → NULL),
        // so an empty column on a single-faced card **is** colourless — an Azorius Signet
        // (identity W/U) fits any deck. Only a multi-faced card (`A // B`), whose colours can
        // live on its faces alone, falls back: first to the pips of whatever cost the row
        // holds, then to its identity, the nearest stand-in the row always has.
        let colors = match row.colors.as_deref() {
            Some(raw) if !raw.trim().is_empty() => color_mask(raw),
            _ if type_line.contains("//") => {
                let from_cost = pips(row.mana_cost.as_deref().unwrap_or_default())
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| **n > 0)
                    .fold(0u8, |mask, (at, _)| mask | (1 << at));
                if from_cost != 0 {
                    from_cost
                } else {
                    color_mask(row.color_identity.as_deref().unwrap_or_default())
                }
            }
            _ => 0,
        };
        let front = type_line
            .split("//")
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        Self {
            colors,
            pips: pips(row.mana_cost.as_deref().unwrap_or_default()),
            rarity: Rarity::parse(row.rarity.as_deref()),
            cmc: row
                .cmc
                .filter(|c| c.is_finite() && *c > 0.0)
                .map_or(0, |c| c.min(99.0) as u32),
            is_land: front.contains("land"),
            is_basic_land: is_basic_land_type_line(row.type_line.as_deref()),
            is_creature: front.contains("creature"),
            edhrec_rank: row.edhrec_rank,
            price_cents: price_cents(row.price_usd.as_deref())
                .map(|c| i64::try_from(c).unwrap_or(i64::MAX)),
        }
    }
}

/// A colour bitmask from any text naming colour letters (`"W,U"`, `"WU"`).
pub fn color_mask(raw: &str) -> u8 {
    let mut mask = 0u8;
    for ch in raw.chars() {
        if let Some(at) = COLORS.iter().position(|c| *c == ch.to_ascii_uppercase()) {
            mask |= 1 << at;
        }
    }
    mask
}

/// The letters of a colour bitmask, in WUBRG order.
pub fn color_letters(mask: u8) -> Vec<String> {
    COLORS
        .iter()
        .enumerate()
        .filter(|(at, _)| mask & (1 << at) != 0)
        .map(|(_, c)| c.to_string())
        .collect()
}

/// Coloured mana symbols per colour in a mana cost: every `{…}` symbol counts once for each
/// colour letter inside it, so `{W/U}` is a white and a blue pip and `{2}` none.
fn pips(cost: &str) -> [u8; 5] {
    let mut out = [0u8; 5];
    for symbol in cost.split('{').skip(1) {
        let symbol = symbol.split('}').next().unwrap_or_default();
        for (at, c) in COLORS.iter().enumerate() {
            if symbol.chars().any(|ch| ch == *c) {
                out[at] = out[at].saturating_add(1);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(colors: Option<&str>, cost: &str, type_line: &str) -> CardFactsRow {
        CardFactsRow {
            id: 1,
            rarity: Some("Uncommon".to_string()),
            colors: colors.map(str::to_string),
            color_identity: Some("G".to_string()),
            mana_cost: Some(cost.to_string()),
            cmc: Some(3.0),
            type_line: Some(type_line.to_string()),
            edhrec_rank: None,
            price_usd: Some("0.25".to_string()),
        }
    }

    #[test]
    fn facts_read_colours_pips_and_types() {
        let facts = CardFacts::from_row(&row(Some("W,U"), "{1}{W}{W/U}", "Creature — Bird"));
        assert_eq!(facts.colors, 0b00011);
        assert_eq!(facts.pips, [2, 1, 0, 0, 0]);
        assert_eq!(facts.rarity, Rarity::Uncommon);
        assert_eq!(facts.cmc, 3);
        assert!(facts.is_creature && !facts.is_land);
        assert_eq!(facts.price_cents, Some(25));
        assert_eq!(color_letters(facts.colors), vec!["W", "U"]);

        // No colours stated on a single-faced card: colourless, whatever its identity (a
        // land that taps for green, a Signet) — it fits any deck.
        assert_eq!(CardFacts::from_row(&row(None, "", "Land")).colors, 0);
        assert_eq!(
            CardFacts::from_row(&row(None, "{2}", "Artifact")).colors,
            0,
            "a colourless artifact with a coloured identity is colourless"
        );
        // A multi-faced card with its colours on its faces: the cost's pips, else the identity.
        assert_eq!(
            CardFacts::from_row(&row(None, "", "Creature — Human // Creature — Insect")).colors,
            0b10000
        );
        assert_eq!(
            CardFacts::from_row(&row(None, "{1}{R}", "Sorcery // Sorcery")).colors,
            0b01000
        );
        let basic = CardFacts::from_row(&row(Some(""), "", "Basic Land — Forest"));
        assert!(basic.is_land && basic.is_basic_land);
    }
}
