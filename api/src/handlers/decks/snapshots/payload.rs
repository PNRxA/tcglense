//! The snapshot **document**: a deck's sections and cards, serialized whole into
//! `deck_snapshots.payload` (one text column — `docs/tradeoffs.md` §Decks), versioned so a
//! later shape can still read today's rows.
//!
//! Capture writes it from the live tables ([`SnapshotPayload::encode`]); the read, the diff and
//! the restore read it back through [`SnapshotPayload::decode`], which **validates** it before
//! anything is built from it: a payload is only ever written by this module from a deck that was
//! within the deck bounds, but a stored row is data, and a corrupt or hand-edited one must not
//! become a deck with more sections than [`MAX_SECTIONS_PER_DECK`], two sections of one name,
//! a count past [`MAX_CARD_QUANTITY`], or two rows that collide on the
//! `(deck_id, card_id, section_id)` unique index. Anything it cannot repair is refused whole
//! (an internal error — the row is unreadable), never half-restored. The same
//! [`SnapshotPayload::validate`] runs on a fresh capture, so a deck it would refuse is refused
//! at take time (a `422`) rather than stored unreadable.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::entities::collection_item::MAX_CARD_QUANTITY;
use crate::error::AppError;

use super::super::{MAX_SECTION_NAME, MAX_SECTIONS_PER_DECK};

/// The payload version this build writes (and the only one it reads so far). A change to
/// the shape bumps it and teaches [`SnapshotPayload::decode`] the old one.
pub(crate) const PAYLOAD_VERSION: u32 = 1;

/// The whole snapshot document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SnapshotPayload {
    /// [`PAYLOAD_VERSION`] at write time.
    pub v: u32,
    /// The deck's sections in display order.
    pub sections: Vec<SnapshotSection>,
    /// Every card row, each pointing at its section by index into `sections`.
    pub cards: Vec<SnapshotCard>,
}

/// One section (every `deck_sections` column that is the section's content, not its row
/// bookkeeping).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SnapshotSection {
    pub name: String,
    /// The section's stored position at capture. Restores keep the *order* (the array's),
    /// compacted to `0..n` like every clone — this is kept for fidelity, not read back.
    pub position: i32,
    pub is_maybeboard: bool,
}

/// One card row (every `deck_cards` column that is content) plus the card's **name**, so a
/// card whose catalog row has since gone can still be reported by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SnapshotCard {
    /// Index into [`SnapshotPayload::sections`].
    pub section: usize,
    /// The internal `cards.id` (the same id `deck_cards.card_id` holds).
    pub card_id: i32,
    pub name: String,
    pub quantity: i32,
    pub foil_quantity: i32,
}

impl SnapshotPayload {
    /// Serialize for storage.
    pub(crate) fn encode(&self) -> Result<String, AppError> {
        serde_json::to_string(self)
            .map_err(|err| AppError::Internal(format!("encode deck snapshot: {err}")))
    }

    /// Check the document is one a deck can be restored from, returning why not. It accepts
    /// every state a live deck can legally be in — so a payload [`capture`](super::capture)
    /// writes passes — and refuses the rest: no sections or more than
    /// [`MAX_SECTIONS_PER_DECK`]; a section name that is blank, over [`MAX_SECTION_NAME`]
    /// characters, or **exactly** equal to another's (compared as stored, like the
    /// `(deck_id, name)` unique index — names differing only by whitespace are two sections);
    /// a card in an unknown section or with a count outside `0..=`[`MAX_CARD_QUANTITY`].
    ///
    /// [`decode`](Self::decode) runs it on every stored row; `take_snapshot_in` runs it on a
    /// fresh capture so a deck it can't represent is refused at take time, never stored
    /// unreadable.
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if self.v != PAYLOAD_VERSION {
            return Err("unknown payload version");
        }
        if self.sections.is_empty() || self.sections.len() as u64 > MAX_SECTIONS_PER_DECK {
            return Err("section count out of bounds");
        }
        let mut names = HashSet::with_capacity(self.sections.len());
        for section in &self.sections {
            if section.name.trim().is_empty()
                || section.name.chars().count() > MAX_SECTION_NAME
                || !names.insert(section.name.as_str())
            {
                return Err("bad section name");
            }
        }
        for card in &self.cards {
            if card.section >= self.sections.len() {
                return Err("card in an unknown section");
            }
            if !(0..=MAX_CARD_QUANTITY).contains(&card.quantity)
                || !(0..=MAX_CARD_QUANTITY).contains(&card.foil_quantity)
            {
                return Err("count out of bounds");
            }
        }
        Ok(())
    }

    /// Parse and [`validate`](Self::validate) a stored payload (see the module doc). Duplicate
    /// `(section, card)` rows are merged (counts summed, capped at [`MAX_CARD_QUANTITY`]) and
    /// empty rows dropped; everything else that is out of bounds refuses the payload.
    pub(crate) fn decode(raw: &str) -> Result<Self, AppError> {
        let unreadable = |why: &str| AppError::Internal(format!("unreadable deck snapshot: {why}"));
        let parsed: SnapshotPayload =
            serde_json::from_str(raw).map_err(|_| unreadable("not a snapshot document"))?;
        parsed.validate().map_err(unreadable)?;

        let mut cards: Vec<SnapshotCard> = Vec::with_capacity(parsed.cards.len());
        let mut index: HashMap<(usize, i32), usize> = HashMap::new();
        for card in parsed.cards {
            if card.quantity == 0 && card.foil_quantity == 0 {
                continue;
            }
            match index.get(&(card.section, card.card_id)) {
                Some(&at) => {
                    let row = &mut cards[at];
                    row.quantity = (row.quantity + card.quantity).min(MAX_CARD_QUANTITY);
                    row.foil_quantity =
                        (row.foil_quantity + card.foil_quantity).min(MAX_CARD_QUANTITY);
                }
                None => {
                    index.insert((card.section, card.card_id), cards.len());
                    cards.push(card);
                }
            }
        }
        Ok(SnapshotPayload {
            v: parsed.v,
            sections: parsed.sections,
            cards,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SnapshotPayload {
        SnapshotPayload {
            v: PAYLOAD_VERSION,
            sections: vec![
                SnapshotSection {
                    name: "Commander".into(),
                    position: 0,
                    is_maybeboard: false,
                },
                SnapshotSection {
                    name: "Maybeboard".into(),
                    position: 7,
                    is_maybeboard: true,
                },
            ],
            cards: vec![
                SnapshotCard {
                    section: 0,
                    card_id: 11,
                    name: "Krenko, Mob Boss".into(),
                    quantity: 1,
                    foil_quantity: 0,
                },
                SnapshotCard {
                    section: 1,
                    card_id: 12,
                    name: "Sol Ring".into(),
                    quantity: 2,
                    foil_quantity: 1,
                },
            ],
        }
    }

    #[test]
    fn a_payload_round_trips_through_its_text_column() {
        let payload = sample();
        let raw = payload.encode().unwrap();
        assert!(raw.starts_with("{\"v\":1,"), "{raw}");
        assert_eq!(SnapshotPayload::decode(&raw).unwrap(), payload);
    }

    #[test]
    fn names_differing_only_by_whitespace_are_two_sections() {
        // The live unique index compares names as stored, so a deck can hold both (an import
        // truncating a long name to a trailing space did) — decode must read it back whole.
        let mut payload = sample();
        payload.sections[1].name = "Commander ".into();
        let decoded = SnapshotPayload::decode(&payload.encode().unwrap()).unwrap();
        assert_eq!(decoded.sections[0].name, "Commander");
        assert_eq!(decoded.sections[1].name, "Commander ");
    }

    #[test]
    fn duplicate_rows_merge_and_empty_rows_drop() {
        let mut payload = sample();
        payload.cards.push(SnapshotCard {
            section: 1,
            card_id: 12,
            name: "Sol Ring".into(),
            quantity: MAX_CARD_QUANTITY,
            foil_quantity: 1,
        });
        payload.cards.push(SnapshotCard {
            section: 0,
            card_id: 99,
            name: "Nothing".into(),
            quantity: 0,
            foil_quantity: 0,
        });
        let decoded = SnapshotPayload::decode(&payload.encode().unwrap()).unwrap();
        assert_eq!(decoded.cards.len(), 2);
        assert_eq!(decoded.cards[1].quantity, MAX_CARD_QUANTITY);
        assert_eq!(decoded.cards[1].foil_quantity, 2);
    }

    #[test]
    fn out_of_bounds_payloads_are_refused_whole() {
        let refused = |payload: SnapshotPayload| {
            let raw = payload.encode().unwrap();
            assert!(SnapshotPayload::decode(&raw).is_err(), "{raw}");
        };
        let mut wrong_version = sample();
        wrong_version.v = 99;
        refused(wrong_version);

        let mut no_sections = sample();
        no_sections.sections.clear();
        no_sections.cards.clear();
        refused(no_sections);

        let mut too_many = sample();
        too_many.sections = (0..=MAX_SECTIONS_PER_DECK)
            .map(|i| SnapshotSection {
                name: format!("S{i}"),
                position: i as i32,
                is_maybeboard: false,
            })
            .collect();
        refused(too_many);

        let mut duplicate_name = sample();
        duplicate_name.sections[1].name = "Commander".into();
        refused(duplicate_name);

        let mut blank_name = sample();
        blank_name.sections[1].name = "   ".into();
        refused(blank_name);

        let mut long_name = sample();
        long_name.sections[1].name = "x".repeat(MAX_SECTION_NAME + 1);
        refused(long_name);

        let mut dangling = sample();
        dangling.cards[0].section = 5;
        refused(dangling);

        let mut negative = sample();
        negative.cards[0].quantity = -1;
        refused(negative);

        let mut oversized = sample();
        oversized.cards[0].foil_quantity = MAX_CARD_QUANTITY + 1;
        refused(oversized);

        assert!(SnapshotPayload::decode("not json").is_err());
    }
}
