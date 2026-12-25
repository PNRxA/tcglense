//! The compact per-kind shapes `get_deck_analysis` answers with, projected from the REST
//! analysis DTOs. Every caveat a DTO carries survives: a `null` stays `null` (unknown, never
//! zero or empty), exact counts stay beside every capped list (with `truncated`, or a page
//! and `has_more` for pricing's rows), the bracket stays a floor, combos keep `available`,
//! the goldfish echoes its seed. What goes: presentation-only fields (chart colours and
//! labels, the bracket ladder, section ids — a library's sections are named instead — the
//! roles' per-printing filter map) and full card payloads, which become [`CardLine`]s.
//!
//! This file holds the reads about the deck's shape (stats, mana, roles, bracket, and
//! legality in `get_deck`'s own compact shape) and the shared caps; [`super::cards`] the
//! ones that list cards (tokens, combos, pricing, goldfish), and [`super::suggestions`] the
//! suggestions, which arrive as the analytics cache's JSON body.
//!
//! [`CardLine`]: crate::mcp::dto::CardLine

use serde::Serialize;

use crate::handlers::decks::{
    DeckAnalytics, DeckBracketCard, DeckBracketCategory, DeckBracketEstimate, DeckBracketSignal,
    DeckComposition, DeckGroupOdds, DeckLegality, DeckManaBase, DeckManaColor, DeckManaDemandCard,
    DeckManaSource, DeckManaStatus, DeckOddsGroup, DeckRole, DeckRoleCard, DeckRoleGroup,
    DeckRoles, DeckRotationSummary, DeckStatItem,
};
use crate::mcp::tools::decks::{LegalityIssue, LegalitySummary};

use super::sections::AnalysisSections;

/// Most names listed per composition's copies-by-name list (`distinct_names` is exact).
pub const MAX_LISTED_NAMES: usize = 20;
/// Most cards listed per role, bracket category or colour's sources (their counts are exact).
pub const MAX_LISTED_CARDS: usize = 25;
/// Most tokens listed (`total` is exact).
pub const MAX_LISTED_TOKENS: usize = 50;
/// Most source cards listed per token (`source_count` is exact).
pub const MAX_LISTED_TOKEN_SOURCES: usize = 10;
/// Most combos listed in each of `combos` and `almost` (their counts are exact).
pub const MAX_LISTED_COMBOS: usize = 25;
/// A combo's description and prerequisites are cut to this many characters (its `url` has
/// the whole text).
pub const MAX_COMBO_TEXT_CHARS: usize = 400;
/// Pricing rows per page — most expensive first, so page 1 keeps the ones that matter; the
/// `page` input walks the rest.
pub const MAX_LISTED_PRICE_LINES: usize = 50;

/// The bracket's standing caveat, on every bracket result.
pub const BRACKET_NOTE: &str = "An estimate and a floor, not a verdict: the lowest bracket \
     (2, 3, 4 or 5) the deck's cards do not rule out. Bracket 1 differs from 2 only in intent, \
     which a list cannot show, and fast mana, combos and extra-turn plans are not checked; read \
     `reasons` and `caveats`.";

/// The first `max` of `items`, and whether any were left out.
pub(super) fn capped<T>(items: Vec<T>, max: usize) -> (Vec<T>, bool) {
    let truncated = items.len() > max;
    (items.into_iter().take(max).collect(), truncated)
}

/// Whether a list capped below an exact `count` left any out.
pub(super) fn short_of(listed: usize, count: i64) -> bool {
    i64::try_from(listed).unwrap_or(i64::MAX) < count
}

// ---------- stats ----------

#[derive(Debug, Serialize)]
pub struct StatsOut {
    /// The deck proper (maybeboards excluded; command zone and sideboard included).
    pub deck: CompositionOut,
    /// The library the odds are drawn from: by default everything but maybeboards, the
    /// command zone and the sideboard; the `sections` input picks others.
    pub library: CompositionOut,
    /// The sections that formed `library`, by name, in display order.
    pub library_sections: Vec<String>,
    /// Draw odds for `card` (or the library's most-copied card); `null` only when the
    /// library is empty.
    pub odds: Option<OddsOut>,
    /// Whether `card` named a card in the library (exact name); `null` when no card was
    /// asked for. When `false` the odds are for the most-copied card instead.
    pub card_found: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct CompositionOut {
    /// Copies, regular + foil.
    pub total_copies: i64,
    /// Distinct printings.
    pub unique_cards: i64,
    pub land_copies: i64,
    /// Copy-weighted mean mana value of the nonlands; `null` when there are none.
    pub average_mana_value: Option<f64>,
    /// Nonland copies by mana value: keys "0".."6", then "7+" — every mana value of 7 or more.
    pub mana_curve: Vec<Bucket>,
    /// Copies per colour-identity letter (a card counts once per colour; "C" colourless).
    pub colors: Vec<Bucket>,
    /// Copies per card type on the front face.
    pub card_types: Vec<Bucket>,
    /// Copies by card name, most-copied first, capped.
    pub most_copied: Vec<NameCopies>,
    /// Distinct card names (exact).
    pub distinct_names: usize,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct Bucket {
    pub key: String,
    pub count: i64,
}

#[derive(Debug, Serialize)]
pub struct NameCopies {
    pub name: String,
    pub copies: i64,
}

#[derive(Debug, Serialize)]
pub struct OddsOut {
    pub name: String,
    /// Copies of it in the library.
    pub copies: i64,
    pub library_size: i64,
    /// Cards seen the headline figure assumes (after clamping).
    pub cards_seen: i64,
    /// P(at least one copy) after `cards_seen` cards.
    pub at_least_one: f64,
    /// `curve[i]` = P(at least one copy) after `i + 1` cards, up to 30.
    pub curve: Vec<f64>,
}

/// The mana curve keyed by its **label** — the REST curve's last bucket is `key: "7"`,
/// `label: "7+"` (every mana value of 7 or more), and a bare "7" would read as exactly seven.
fn curve_buckets(items: Vec<DeckStatItem>) -> Vec<Bucket> {
    items
        .into_iter()
        .map(|item| Bucket {
            key: item.label,
            count: item.count,
        })
        .collect()
}

fn buckets(items: Vec<DeckStatItem>) -> Vec<Bucket> {
    items
        .into_iter()
        .map(|item| Bucket {
            key: item.key,
            count: item.count,
        })
        .collect()
}

fn composition(composition: DeckComposition) -> CompositionOut {
    let distinct_names = composition.card_odds.len();
    let (most_copied, truncated) = capped(composition.card_odds, MAX_LISTED_NAMES);
    CompositionOut {
        total_copies: composition.total_copies,
        unique_cards: composition.unique_cards,
        land_copies: composition.land_copies,
        average_mana_value: composition.average_mana_value,
        mana_curve: curve_buckets(composition.mana_curve),
        colors: buckets(composition.colors),
        card_types: buckets(composition.card_types),
        most_copied: most_copied
            .into_iter()
            .map(|odds| NameCopies {
                name: odds.name,
                copies: odds.copies,
            })
            .collect(),
        distinct_names,
        truncated,
    }
}

pub fn stats(
    analytics: DeckAnalytics,
    card: Option<&str>,
    sections: &AnalysisSections,
) -> StatsOut {
    let odds = analytics.odds.map(|odds| OddsOut {
        name: odds.name,
        copies: odds.copies,
        library_size: odds.library_size,
        cards_seen: odds.cards_seen,
        at_least_one: odds.at_least_one,
        curve: odds.curve,
    });
    let card_found = card.map(|card| odds.as_ref().is_some_and(|odds| odds.name == card));
    StatsOut {
        deck: composition(analytics.deck),
        library: composition(analytics.library),
        library_sections: sections.names(&analytics.library_section_ids),
        odds,
        card_found,
    }
}

// ---------- odds ----------

#[derive(Debug, Serialize)]
pub struct GroupOddsOut {
    /// P(every condition holds) after `cards_seen` cards — a floor when `is_floor`.
    pub probability: f64,
    /// Cards seen the headline figure assumes (after clamping to the library).
    pub cards_seen: i64,
    /// `curve[i]` = P(every condition holds) after `i + 1` cards, up to 30.
    pub curve: Vec<f64>,
    pub library_size: i64,
    /// The sections that formed the library, by name, in display order.
    pub library_sections: Vec<String>,
    /// Copies in command-zone sections outside the library (by default the whole command
    /// zone; `sections` can name it into the library): never drawn, in no group.
    pub command_zone_copies: i64,
    /// Each condition, in the order asked.
    pub conditions: Vec<OddsConditionOut>,
    /// Whether some group is a role, so every figure is a floor (the true odds can only be
    /// higher).
    pub is_floor: bool,
    /// What the numbers do not cover (never empty).
    pub caveats: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct OddsConditionOut {
    /// "cards", "lands", "role" or "section".
    pub group: &'static str,
    /// The group's label: the names, "Lands", the role's label, or "Section: <name>".
    pub label: String,
    /// The role, for a role group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<DeckRole>,
    pub min: i64,
    /// `null` = no upper bound.
    pub max: Option<i64>,
    /// Copies of the group in the library — what the group resolved to.
    pub copies: i64,
    /// This condition alone after `cards_seen` cards.
    pub probability: f64,
    /// For a cards group: names asked for that are not in the library.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unmatched_names: Vec<String>,
    pub is_floor: bool,
}

pub fn odds(odds: DeckGroupOdds, sections: &AnalysisSections) -> GroupOddsOut {
    GroupOddsOut {
        probability: odds.probability,
        cards_seen: odds.cards_seen,
        curve: odds.curve,
        library_size: odds.library_size,
        library_sections: sections.names(&odds.library_section_ids),
        command_zone_copies: odds.command_zone_copies,
        conditions: odds
            .conditions
            .into_iter()
            .map(|condition| {
                let (group, role) = match &condition.group {
                    DeckOddsGroup::Cards { .. } => ("cards", None),
                    DeckOddsGroup::Lands => ("lands", None),
                    DeckOddsGroup::Role { role } => ("role", Some(*role)),
                    DeckOddsGroup::Section { .. } => ("section", None),
                };
                OddsConditionOut {
                    group,
                    label: condition.label,
                    role,
                    min: condition.min,
                    max: condition.max,
                    copies: condition.copies,
                    probability: condition.probability,
                    unmatched_names: condition.unmatched_names,
                    is_floor: condition.is_floor,
                }
            })
            .collect(),
        is_floor: odds.is_floor,
        caveats: odds.caveats,
    }
}

// ---------- mana ----------

#[derive(Debug, Serialize)]
pub struct ManaOut {
    /// Copies the spells are cast from: the library plus the command zone.
    pub deck_size: i64,
    /// The Karsten table column judged against (40, 60, 80 or 99).
    pub table_size: i64,
    /// Copies in the library — the sources' pool.
    pub library_size: i64,
    pub land_count: i64,
    /// One ledger per colour demanded or produced, WUBRG then colourless.
    pub colors: Vec<ManaColorOut>,
    /// Library cards not yet checked for what they produce; while non-zero every source
    /// count is a floor.
    pub unchecked_count: i64,
    /// What the numbers assume (never empty).
    pub caveats: Vec<String>,
    /// Where the thresholds come from.
    pub source: String,
}

#[derive(Debug, Serialize)]
pub struct ManaColorOut {
    pub color: String,
    pub label: String,
    /// Hard pips of this colour, copy-weighted.
    pub pips: i64,
    /// Hybrid / twobrid / Phyrexian pips this colour could pay — reported, never counted.
    pub hybrid_pips: i64,
    /// Distinct cards with a hard pip of this colour (exact).
    pub demand_count: i64,
    /// The most demanding of them.
    pub demand: Vec<DeckManaDemandCard>,
    pub demand_truncated: bool,
    /// Sources in the library, copy-weighted (lands and nonland producers).
    pub sources: i64,
    pub land_sources: i64,
    pub nonland_sources: i64,
    /// Distinct cards producing this colour (exact).
    pub source_count: i64,
    /// Those cards, lands first, capped.
    pub source_cards: Vec<DeckManaSource>,
    pub source_cards_truncated: bool,
    /// Sources the most demanding spell needs; `null` when nothing demands the colour.
    pub sources_needed: Option<i64>,
    pub shortfall: i64,
    pub status: DeckManaStatus,
    pub verdict: String,
}

fn mana_color(color: DeckManaColor) -> ManaColorOut {
    let demand_truncated = short_of(color.demand.len(), color.demand_count);
    let source_cards: Vec<DeckManaSource> = color
        .source_cards
        .into_iter()
        .take(MAX_LISTED_CARDS)
        .collect();
    ManaColorOut {
        source_cards_truncated: short_of(source_cards.len(), color.source_count),
        source_cards,
        color: color.color,
        label: color.label,
        pips: color.pips,
        hybrid_pips: color.hybrid_pips,
        demand_count: color.demand_count,
        demand: color.demand,
        demand_truncated,
        sources: color.sources,
        land_sources: color.land_sources,
        nonland_sources: color.nonland_sources,
        source_count: color.source_count,
        sources_needed: color.sources_needed,
        shortfall: color.shortfall,
        status: color.status,
        verdict: color.verdict,
    }
}

pub fn mana(base: DeckManaBase) -> ManaOut {
    ManaOut {
        deck_size: base.deck_size,
        table_size: base.table_size,
        library_size: base.library_size,
        land_count: base.land_count,
        colors: base.colors.into_iter().map(mana_color).collect(),
        unchecked_count: base.unchecked_count,
        caveats: base.caveats,
        source: base.source,
    }
}

// ---------- roles ----------

#[derive(Debug, Serialize)]
pub struct RolesOut {
    /// Every role, in a stable order, whether or not the deck holds any.
    pub roles: Vec<RoleOut>,
    /// Distinct card names in the deck proper.
    pub card_count: i64,
    /// Distinct names that matched no role — the roles are not a partition of the deck.
    pub unclassified_count: i64,
}

#[derive(Debug, Serialize)]
pub struct RoleOut {
    pub role: DeckRole,
    pub label: String,
    /// What the role counts, and the near-miss it deliberately doesn't.
    pub description: String,
    /// Distinct card names in the role (exact).
    pub count: i64,
    /// Copies across those names.
    pub copies: i64,
    pub cards: Vec<DeckRoleCard>,
    pub truncated: bool,
}

fn role(group: DeckRoleGroup) -> RoleOut {
    let cards: Vec<DeckRoleCard> = group.cards.into_iter().take(MAX_LISTED_CARDS).collect();
    RoleOut {
        truncated: short_of(cards.len(), group.count),
        cards,
        role: group.role,
        label: group.label,
        description: group.description,
        count: group.count,
        copies: group.copies,
    }
}

pub fn roles(roles: DeckRoles) -> RolesOut {
    RolesOut {
        roles: roles.roles.into_iter().map(role).collect(),
        card_count: roles.card_count,
        unclassified_count: roles.unclassified_count,
    }
}

// ---------- bracket ----------

#[derive(Debug, Serialize)]
pub struct BracketOut {
    /// What the number is (and is not).
    pub note: &'static str,
    /// The format it was estimated for (always Commander).
    pub format: String,
    /// 2, 3, 4 or 5 — the floor.
    pub bracket: i32,
    pub label: String,
    pub description: String,
    /// Why it landed where it did, most decisive first.
    pub reasons: Vec<String>,
    /// What the estimate could not see (never empty).
    pub caveats: Vec<String>,
    /// Every category, whether or not the deck holds any.
    pub categories: Vec<BracketCategoryOut>,
    /// Whether nothing in the list rules out bracket 1 (true exactly at bracket 2) — still
    /// the builder's call.
    pub exhibition_possible: bool,
    /// The date (`YYYY-MM-DD`) of the bracket definitions the estimate applies.
    pub rules_as_of: String,
    /// The Wizards article those definitions were published in.
    pub rules_source: String,
}

#[derive(Debug, Serialize)]
pub struct BracketCategoryOut {
    pub signal: DeckBracketSignal,
    pub label: String,
    pub description: String,
    /// Distinct card names in the category (exact).
    pub count: i64,
    /// Whether this category set the estimate.
    pub decisive: bool,
    pub cards: Vec<DeckBracketCard>,
    pub truncated: bool,
}

fn bracket_category(category: DeckBracketCategory) -> BracketCategoryOut {
    let cards: Vec<DeckBracketCard> = category.cards.into_iter().take(MAX_LISTED_CARDS).collect();
    BracketCategoryOut {
        truncated: short_of(cards.len(), category.count),
        cards,
        signal: category.signal,
        label: category.label,
        description: category.description,
        count: category.count,
        decisive: category.decisive,
    }
}

pub fn bracket(estimate: DeckBracketEstimate) -> BracketOut {
    BracketOut {
        note: BRACKET_NOTE,
        format: estimate.format_label,
        bracket: estimate.bracket,
        label: estimate.label,
        description: estimate.description,
        reasons: estimate.reasons,
        caveats: estimate.caveats,
        categories: estimate
            .categories
            .into_iter()
            .map(bracket_category)
            .collect(),
        exhibition_possible: estimate.exhibition_possible,
        rules_as_of: estimate.rules_as_of,
        rules_source: estimate.rules_source,
    }
}

// ---------- legality ----------

/// The `/legality` verdict in the shape `get_deck` embeds ([`LegalitySummary`]), so the two
/// tools read the same: the format, `legal`, the offending cards (by name, with copies), the
/// deck-wide breaches and `unknown_count`. The per-printing `card_statuses` map (a filter
/// aid for the deck page) is dropped. Uncapped, as in `get_deck`: one issue per distinct
/// offending name and a handful of deck-wide breaches.
pub fn legality(verdict: DeckLegality) -> LegalitySummary {
    LegalitySummary {
        rotation: verdict.rotation.as_ref().map(DeckRotationSummary::from),
        format: verdict.format_label,
        legal: verdict.legal,
        issues: verdict
            .issues
            .into_iter()
            .map(|issue| LegalityIssue {
                name: issue.name,
                status: issue.status,
                quantity: issue.quantity,
            })
            .collect(),
        violations: verdict.violations,
        unknown_count: verdict.unknown_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_report_what_they_left_out() {
        assert_eq!(capped(vec![1, 2, 3], 2), (vec![1, 2], true));
        assert_eq!(capped(vec![1, 2], 2), (vec![1, 2], false));
        assert!(short_of(25, 26));
        assert!(!short_of(3, 3));
    }

    #[test]
    fn a_verdict_carries_the_rotation_as_counts() {
        use crate::handlers::decks::analyse_legality;
        use crate::handlers::decks::test_fixtures::{deck, entry, section};

        let input = deck(
            vec![section(1, "Main", false)],
            vec![
                entry("a", "A", 1, 3, 1)
                    .legal("standard", "legal")
                    .legal("future", "not_legal"),
            ],
        );
        let rotation = |format| legality(analyse_legality(Some(format), &input).unwrap()).rotation;
        assert_eq!(
            rotation("Standard"),
            Some(DeckRotationSummary {
                rotates_on: "2027-01-29".to_string(),
                cards: 1,
                copies: 4,
            })
        );
        assert_eq!(rotation("Modern"), None);
    }

    #[test]
    fn the_bracket_note_says_floor() {
        assert!(BRACKET_NOTE.contains("a floor, not a verdict"));
    }
}
