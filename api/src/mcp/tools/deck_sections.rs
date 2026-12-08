//! Section addressing for the deck tools. Sections are unique **by name** within a deck, so
//! the tools address them by name — never by internal id — resolved once per call: exact
//! first, then ASCII-case-insensitive.
//!
//! A missing target section is created through the REST create's core
//! ([`crate::handlers::decks::create_section_in`] — its cap, uniqueness and append
//! position), with its maybeboard flag seeded by
//! [`crate::handlers::decks::is_maybeboard_section_name`]; removal never creates one.

use std::collections::HashMap;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};

use crate::entities::prelude::{DeckCard, DeckSection};
use crate::entities::{deck, deck_card, deck_section};
use crate::error::AppError;
use crate::handlers::decks::{create_section_in, is_maybeboard_section_name};
use crate::state::AppState;

use super::ToolFailure;

/// The default section a card with no `section` and no type section is filed under.
pub const FALLBACK_SECTION: &str = "Mainboard";

/// A deck's sections, in display order, looked up by name.
#[derive(Debug, Clone)]
pub struct DeckSections {
    sections: Vec<deck_section::Model>,
}

impl DeckSections {
    /// Every section of `deck`, in display order (position, then id).
    pub async fn load(state: &AppState, deck: &deck::Model) -> Result<Self, ToolFailure> {
        let sections = DeckSection::find()
            .filter(deck_section::Column::DeckId.eq(deck.id))
            .order_by_asc(deck_section::Column::Position)
            .order_by_asc(deck_section::Column::Id)
            .all(&state.db)
            .await
            .map_err(|e| ToolFailure::from(AppError::from(e)))?;
        Ok(Self { sections })
    }

    /// The section called `name` ([`find_by_name`]'s rule).
    pub fn find(&self, name: &str) -> Option<&deck_section::Model> {
        find_by_name(&self.sections, name, |s| &s.name)
    }

    /// The section with internal id `id`.
    pub fn by_id(&self, id: i32) -> Option<&deck_section::Model> {
        self.sections.iter().find(|s| s.id == id)
    }

    /// The deck's section names, comma-separated (for an error the assistant can act on).
    pub fn names(&self) -> String {
        if self.sections.is_empty() {
            return "(none)".to_string();
        }
        self.sections
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The per-item error for a section name this deck does not have.
    pub fn unknown(&self, name: &str) -> String {
        format!(
            "this deck has no section named '{}'; its sections are: {}",
            name.trim(),
            self.names()
        )
    }

    /// The section [`crate::handlers::decks::delete_section_in`] re-files section `id`'s
    /// cards into: the first other section in display order (lowest position, ties lowest
    /// id — the core's own rule), whatever its name or maybeboard flag. `None` when `id` is
    /// the deck's only section.
    pub fn fallback_for(&self, id: i32) -> Option<&deck_section::Model> {
        self.sections.iter().find(|s| s.id != id)
    }

    /// Resolve a whole new order — every name by [`find_by_name`]'s rule — to section ids,
    /// requiring it to name each of the deck's sections exactly once. Anything else (an
    /// unknown name, a section named twice, a section left out) is an `Err` naming what is
    /// wrong and the deck's sections, for a call that then writes nothing.
    pub fn resolve_order(&self, names: &[String]) -> Result<Vec<i32>, String> {
        let mut ids: Vec<i32> = Vec::with_capacity(names.len());
        let mut unknown: Vec<&str> = Vec::new();
        let mut repeated: Vec<&str> = Vec::new();
        for name in names {
            match self.find(name) {
                Some(section) if ids.contains(&section.id) => {
                    if !repeated.contains(&section.name.as_str()) {
                        repeated.push(&section.name);
                    }
                }
                Some(section) => ids.push(section.id),
                None => unknown.push(name.trim()),
            }
        }
        let missing: Vec<&str> = self
            .sections
            .iter()
            .filter(|s| !ids.contains(&s.id))
            .map(|s| s.name.as_str())
            .collect();
        if unknown.is_empty() && repeated.is_empty() && missing.is_empty() {
            return Ok(ids);
        }
        let quoted = |names: &[&str]| {
            names
                .iter()
                .map(|n| format!("'{n}'"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut problems = Vec::new();
        if !unknown.is_empty() {
            problems.push(format!("no section named {}", quoted(&unknown)));
        }
        if !repeated.is_empty() {
            problems.push(format!("named more than once: {}", quoted(&repeated)));
        }
        if !missing.is_empty() {
            problems.push(format!("missing: {}", quoted(&missing)));
        }
        Err(format!(
            "sections must name each of this deck's sections exactly once ({}), so nothing \
             was changed; its sections are: {}",
            problems.join("; "),
            self.names()
        ))
    }

    /// Add a stand-in for a section a call is about to create, for a dry run over a copy
    /// ([`Clone`]) — never on the instance whose sections are then written to. It gets a
    /// negative id (no real section has one), unique within this instance, and is returned.
    pub fn placeholder(&mut self, deck: &deck::Model, name: &str) -> i32 {
        let id = -1 - i32::try_from(self.sections.len()).unwrap_or(i32::MAX - 1);
        let now = chrono::Utc::now();
        self.sections.push(deck_section::Model {
            id,
            deck_id: deck.id,
            name: name.trim().to_string(),
            position: i32::MAX,
            is_maybeboard: is_maybeboard_section_name(name),
            created_at: now,
            updated_at: now,
        });
        id
    }

    /// Create every name in `wanted` the deck does not have yet (each once, in order,
    /// matching case-insensitively against the existing and the newly created ones), and
    /// return the names created. A failure (the section cap, say) fails the whole call —
    /// the caller has written no card yet.
    pub async fn create_missing(
        &mut self,
        state: &AppState,
        deck: &deck::Model,
        wanted: &[String],
    ) -> Result<Vec<String>, ToolFailure> {
        let mut created = Vec::new();
        for name in wanted {
            if self.find(name).is_some() {
                continue;
            }
            let section =
                create_section_in(state, deck, name, is_maybeboard_section_name(name)).await?;
            created.push(section.name.clone());
            self.sections.push(section);
        }
        Ok(created)
    }
}

/// The item of `items` whose name (`name_of`) is `name` (trimmed): an exact match first,
/// then an ASCII-case-insensitive one — the one section-name rule every deck tool reads.
pub fn find_by_name<'a, T>(
    items: &'a [T],
    name: &str,
    name_of: impl Fn(&T) -> &str,
) -> Option<&'a T> {
    let name = name.trim();
    items.iter().find(|item| name_of(item) == name).or_else(|| {
        items
            .iter()
            .find(|item| name_of(item).eq_ignore_ascii_case(name))
    })
}

/// For each internal card id, the sections of `deck` holding a row of that exact printing.
pub async fn holding_sections(
    state: &AppState,
    deck: &deck::Model,
    card_ids: Vec<i32>,
) -> Result<HashMap<i32, Vec<i32>>, ToolFailure> {
    let mut holders: HashMap<i32, Vec<i32>> = HashMap::new();
    if card_ids.is_empty() {
        return Ok(holders);
    }
    let rows = DeckCard::find()
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .filter(deck_card::Column::CardId.is_in(card_ids))
        .all(&state.db)
        .await
        .map_err(|e| ToolFailure::from(AppError::from(e)))?;
    for row in rows {
        holders.entry(row.card_id).or_default().push(row.section_id);
    }
    Ok(holders)
}

/// The one section holding a printing, when the call named none: none or several is a
/// per-item error (several names them and asks for the section).
pub fn sole_holder<'a>(
    sections: &'a DeckSections,
    holders: Option<&Vec<i32>>,
    field: &str,
) -> Result<&'a deck_section::Model, String> {
    let held: Vec<&deck_section::Model> = holders
        .map(|ids| ids.iter().filter_map(|id| sections.by_id(*id)).collect())
        .unwrap_or_default();
    match held.as_slice() {
        [] => Err("this card is not in this deck".to_string()),
        [only] => Ok(only),
        several => Err(format!(
            "this card is in several sections ({}); name one in `{field}`",
            several
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn section(id: i32, name: &str) -> deck_section::Model {
        deck_section::Model {
            id,
            deck_id: 1,
            name: name.to_string(),
            position: id,
            is_maybeboard: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn lookup_is_exact_first_then_case_insensitive() {
        let sections = DeckSections {
            sections: vec![section(1, "lands"), section(2, "Lands"), section(3, "Ramp")],
        };
        assert_eq!(sections.find("Lands").map(|s| s.id), Some(2));
        assert_eq!(sections.find("lands").map(|s| s.id), Some(1));
        assert_eq!(sections.find(" RAMP ").map(|s| s.id), Some(3));
        assert!(sections.find("Removal").is_none());
        assert!(sections.unknown("Removal").contains("lands, Lands, Ramp"));
    }

    #[test]
    fn a_new_order_names_every_section_exactly_once() {
        let sections = DeckSections {
            sections: vec![
                section(1, "Creatures"),
                section(2, "Lands"),
                section(3, "Ramp"),
            ],
        };
        let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(
            sections.resolve_order(&names(&["ramp", " Lands ", "Creatures"])),
            Ok(vec![3, 2, 1])
        );
        let missing = sections
            .resolve_order(&names(&["Ramp", "Lands"]))
            .unwrap_err();
        assert!(missing.contains("missing: 'Creatures'"), "{missing}");
        assert!(missing.contains("Creatures, Lands, Ramp"), "{missing}");
        let repeated = sections
            .resolve_order(&names(&["Ramp", "ramp", "Lands", "Creatures"]))
            .unwrap_err();
        assert!(repeated.contains("more than once: 'Ramp'"), "{repeated}");
        let unknown = sections
            .resolve_order(&names(&["Ramp", "Lands", "Creatures", "Tokens"]))
            .unwrap_err();
        assert!(unknown.contains("no section named 'Tokens'"), "{unknown}");
        assert!(sections.resolve_order(&[]).is_err());
    }

    #[test]
    fn the_fallback_is_the_first_other_section() {
        let sections = DeckSections {
            sections: vec![section(1, "Commander"), section(2, "Lands")],
        };
        assert_eq!(sections.fallback_for(1).map(|s| s.id), Some(2));
        assert_eq!(sections.fallback_for(2).map(|s| s.id), Some(1));
        let only = DeckSections {
            sections: vec![section(1, "Commander")],
        };
        assert!(only.fallback_for(1).is_none());
    }

    #[test]
    fn the_sole_holder_is_required_when_no_section_is_named() {
        let sections = DeckSections {
            sections: vec![section(1, "Creatures"), section(2, "Maybeboard")],
        };
        assert!(sole_holder(&sections, None, "section").is_err());
        assert_eq!(
            sole_holder(&sections, Some(&vec![2]), "section").map(|s| s.id),
            Ok(2)
        );
        let several = sole_holder(&sections, Some(&vec![1, 2]), "section").unwrap_err();
        assert!(several.contains("Creatures, Maybeboard"), "{several}");
    }
}
