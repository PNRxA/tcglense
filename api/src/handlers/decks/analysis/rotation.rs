//! What a Standard deck loses at the next rotation: a heads-up beside the legality verdict,
//! never part of it — a deck whose cards leave next month is legal today.
//!
//! Two readers of one fold ([`fold_leaving`]): the legality read names the cards
//! ([`deck_rotation`]), the deck list only counts them ([`deck_rotations_by_deck`]). Which cards
//! leave, and when, is [`crate::catalog::rotation`]'s to say.

use std::collections::HashMap;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use serde::Serialize;

use super::DeckAnalysisInput;
use super::formats::normalize_format_key;
use crate::catalog::rotation::{self, RotatingSet, Rotation};
use crate::db::Dialect;
use crate::entities::prelude::{Card, DeckCard};
use crate::entities::{card, deck, deck_card};
use crate::error::AppError;
use crate::handlers::decks::maybeboard_section_ids;
use crate::handlers::decks::needed::identity_key;

/// One card of a deck that leaves Standard at the next rotation (every printing and section
/// folded, as in the legality issues).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckRotationCard {
    /// External card id of one printing (for keys/links).
    pub card_id: String,
    pub name: String,
    /// Copies across every section and printing (regular + foil).
    pub quantity: i64,
}

/// What a Standard deck loses at the next rotation. Informational: it never changes `legal`,
/// `issues` or `violations`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckRotation {
    /// The day the cards stop being legal in tabletop Standard (`YYYY-MM-DD`).
    pub rotates_on: String,
    /// Every set that leaves at this rotation, whether or not the deck runs it.
    pub sets: Vec<RotatingSet>,
    /// The leaving cards, alphabetical.
    pub cards: Vec<DeckRotationCard>,
    /// Their copies: the sum of `cards[].quantity`.
    pub copies: i64,
    /// Every leaving **printing** in the deck, by external card id — what a deck view chips
    /// onto a tile.
    pub card_ids: Vec<String>,
}

/// [`DeckRotation`] as counts, for a deck list row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DeckRotationSummary {
    /// The day the cards stop being legal in tabletop Standard (`YYYY-MM-DD`).
    pub rotates_on: String,
    /// Distinct cards leaving.
    pub cards: i64,
    /// Copies of them (regular + foil).
    pub copies: i64,
}

impl From<&DeckRotation> for DeckRotationSummary {
    fn from(rotation: &DeckRotation) -> Self {
        Self {
            rotates_on: rotation.rotates_on.clone(),
            cards: rotation.cards.len() as i64,
            copies: rotation.copies,
        }
    }
}

/// One leaving deck row, borrowed from whichever shape the caller loaded.
struct LeavingRow<'a> {
    card_id: &'a str,
    oracle_id: Option<&'a str>,
    name: &'a str,
    copies: i64,
}

/// Fold leaving rows into one entry per card, alphabetical. By card identity (the oracle id,
/// else the name), named by the plainer printing when a reversible `Name // Name` one sits
/// beside it — the legality issues' own rule.
fn fold_leaving<'a>(rows: impl IntoIterator<Item = LeavingRow<'a>>) -> Vec<DeckRotationCard> {
    let mut cards: Vec<DeckRotationCard> = Vec::new();
    let mut index_by_card: HashMap<String, usize> = HashMap::new();
    for row in rows {
        let key = identity_key(row.oracle_id, row.name);
        match index_by_card.get(&key) {
            Some(&index) => {
                let card = &mut cards[index];
                card.quantity += row.copies;
                if card.name.contains("//") && !row.name.contains("//") {
                    card.name = row.name.to_string();
                    card.card_id = row.card_id.to_string();
                }
            }
            None => {
                index_by_card.insert(key, cards.len());
                cards.push(DeckRotationCard {
                    card_id: row.card_id.to_string(),
                    name: row.name.to_string(),
                    quantity: row.copies,
                });
            }
        }
    }
    cards.sort_by_cached_key(|card| (card.name.to_lowercase(), card.name.clone()));
    cards
}

/// What a deck in the format `format_key` loses at `next`: `None` for any format but Standard,
/// without an upcoming rotation, or when nothing in the deck proper leaves (a maybeboard card is
/// under consideration, not played; a sideboard card is played).
pub(super) fn deck_rotation(
    format_key: &str,
    input: &DeckAnalysisInput,
    next: Option<&Rotation>,
) -> Option<DeckRotation> {
    let next = next.filter(|_| format_key == rotation::FORMAT)?;
    let mut leaving = input.deck_proper();
    leaving.retain(|entry| rotation::is_leaving(entry.facts.legalities.as_ref()));
    if leaving.is_empty() {
        return None;
    }
    let cards = fold_leaving(leaving.iter().map(|entry| LeavingRow {
        card_id: &entry.facts.id,
        oracle_id: entry.facts.oracle_id.as_deref(),
        name: &entry.facts.name,
        copies: entry.signed_copies(),
    }));
    let mut card_ids: Vec<String> = leaving.iter().map(|e| e.facts.id.clone()).collect();
    card_ids.sort_unstable();
    card_ids.dedup();
    Some(DeckRotation {
        rotates_on: next.date(),
        sets: next.sets.to_vec(),
        copies: cards.iter().map(|card| card.quantity).sum(),
        cards,
        card_ids,
    })
}

/// The rotation counts of every Standard deck among `decks` that loses something, keyed by deck
/// id — the deck list's [`deck_rotation`], over the same rows (the deck proper, inner-joined to
/// its cards) through the same fold. One narrow query that reads only the leaving rows, and
/// none at all without an upcoming rotation or a Standard deck.
pub(crate) async fn deck_rotations_by_deck<C: sea_orm::ConnectionTrait>(
    db: &C,
    decks: &[deck::Model],
) -> Result<HashMap<i32, DeckRotationSummary>, AppError> {
    let Some(next) = rotation::current() else {
        return Ok(HashMap::new());
    };
    let deck_ids: Vec<i32> = decks
        .iter()
        .filter(|d| normalize_format_key(d.format.as_deref()) == Some(rotation::FORMAT))
        .map(|d| d.id)
        .collect();
    if deck_ids.is_empty() {
        return Ok(HashMap::new());
    }
    type Row = (i32, String, Option<String>, String, i32, i32);
    let rows: Vec<Row> = DeckCard::find()
        .select_only()
        .column(deck_card::Column::DeckId)
        .column(card::Column::ExternalId)
        .column(card::Column::OracleId)
        .column(card::Column::Name)
        .column(deck_card::Column::Quantity)
        .column(deck_card::Column::FoilQuantity)
        .inner_join(Card)
        .filter(deck_card::Column::DeckId.is_in(deck_ids.iter().copied()))
        .filter(deck_card::Column::SectionId.not_in_subquery(maybeboard_section_ids(deck_ids)))
        .filter(rotation::leaving_condition(Dialect::from_backend(
            db.get_database_backend(),
        )))
        .into_tuple()
        .all(db)
        .await?;

    let mut by_deck: HashMap<i32, Vec<LeavingRow<'_>>> = HashMap::new();
    for (deck_id, card_id, oracle_id, name, quantity, foil_quantity) in &rows {
        by_deck.entry(*deck_id).or_default().push(LeavingRow {
            card_id,
            oracle_id: oracle_id.as_deref(),
            name,
            copies: i64::from(*quantity) + i64::from(*foil_quantity),
        });
    }
    Ok(by_deck
        .into_iter()
        .map(|(deck_id, rows)| {
            let cards = fold_leaving(rows);
            let summary = DeckRotationSummary {
                rotates_on: next.date(),
                cards: cards.len() as i64,
                copies: cards.iter().map(|card| card.quantity).sum(),
            };
            (deck_id, summary)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::decks::analysis::AnalysisEntry;
    use crate::handlers::decks::analysis::legality::analyse_legality_at;
    use crate::handlers::decks::analysis::test_fixtures::{deck, entry, section};

    fn next() -> Option<&'static Rotation> {
        rotation::upcoming("2026-12-01".parse().unwrap())
    }

    fn standard(entry: AnalysisEntry, now: &str, then: &str) -> AnalysisEntry {
        entry.legal("standard", now).legal("future", then)
    }

    #[test]
    fn leaving_cards_fold_across_printings_and_sections() {
        let printing = |id: &str, name: &str, section_id, quantity, foil| {
            let mut row = standard(
                entry(id, name, section_id, quantity, foil),
                "legal",
                "not_legal",
            );
            row.facts.oracle_id = Some(format!("o-{}", name.split(" // ").next().unwrap()));
            row
        };
        let input = deck(
            vec![
                section(1, "Main", false),
                section(2, "Sideboard", false),
                section(3, "Cuts", true),
            ],
            vec![
                printing("s1", "Sleepy // Sleepy", 1, 1, 0),
                printing("s2", "Sleepy", 1, 1, 1),
                printing("a1", "Awake", 2, 2, 0),
                printing("a1", "Awake", 1, 1, 0),
                printing("m1", "Maybe", 3, 4, 0),
                // Stays through a printing in a staying set; banned; no data; half the data.
                standard(entry("r", "Reprint", 1, 4, 0), "legal", "legal"),
                standard(entry("b", "Banned", 1, 1, 0), "banned", "not_legal"),
                entry("u", "Unknown", 1, 1, 0),
                entry("h", "Half", 1, 1, 0).legal("standard", "legal"),
            ],
        );
        let rotation = deck_rotation("standard", &input, next()).expect("two cards leave");
        assert_eq!(rotation.rotates_on, "2027-01-29");
        assert_eq!(rotation.sets.len(), 7);
        let cards: Vec<_> = rotation
            .cards
            .iter()
            .map(|c| (c.card_id.as_str(), c.name.as_str(), c.quantity))
            .collect();
        assert_eq!(cards, [("a1", "Awake", 3), ("s2", "Sleepy", 3)]);
        assert_eq!(rotation.copies, 6);
        assert_eq!(rotation.card_ids, ["a1", "s1", "s2"]);
        assert_eq!(DeckRotationSummary::from(&rotation).cards, 2);
    }

    #[test]
    fn only_an_upcoming_rotation_of_a_standard_deck_is_reported() {
        let input = deck(
            vec![section(1, "Main", false)],
            vec![
                standard(entry("a", "A", 1, 1, 0), "legal", "not_legal").legal("pioneer", "legal"),
            ],
        );
        assert!(deck_rotation("standard", &input, next()).is_some());
        assert!(deck_rotation("pioneer", &input, next()).is_none());
        assert!(deck_rotation("standard", &input, None).is_none());
    }

    #[test]
    fn a_rotation_never_changes_the_verdict() {
        let input = deck(
            vec![section(1, "Main", false)],
            vec![standard(entry("a", "A", 1, 4, 0), "legal", "not_legal")],
        );
        let before = analyse_legality_at(Some("Standard"), &input, next()).unwrap();
        let after = analyse_legality_at(Some("Standard"), &input, None).unwrap();
        assert!(before.rotation.is_some() && after.rotation.is_none());
        assert_eq!(before.legal, after.legal);
        assert_eq!(before.issues.len(), after.issues.len());
        assert_eq!(before.violations.len(), after.violations.len());
    }
}
