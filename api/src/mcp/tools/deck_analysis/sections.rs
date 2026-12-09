//! The `sections` input of `get_deck_analysis`'s "stats" and "goldfish" kinds — which of the
//! deck's sections form the shuffled library — resolved from **names** to the section ids
//! the REST reads take (`?sections=1,2`), and the answer's library ids named back.
//!
//! Names resolve the way every deck tool resolves them ([`find_by_name`]: exact, then
//! ASCII-case-insensitive when that finds exactly one); an unknown or ambiguous name refuses
//! the call before any analysis runs, naming the deck's sections. A deck's sections are its
//! `deck_section` rows, read only once the deck is proven readable (the caller's own via
//! `load_deck`, a public one via the share's gate) so a refusal never names another user's
//! sections; a precon's are the fixed vocabulary its analysis builds
//! ([`precon_analysis_sections`]).

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};

use crate::entities::deck_section;
use crate::entities::prelude::DeckSection;
use crate::error::AppError;
use crate::handlers::precons::precon_analysis_sections;
use crate::mcp::tools::ToolFailure;
use crate::mcp::tools::deck_sections::find_by_name;
use crate::state::AppState;

/// One source's sections, `(id, name)` in display order.
#[derive(Debug, Clone)]
pub(super) struct AnalysisSections {
    sections: Vec<(i32, String)>,
    /// "deck" or "precon", for the refusal.
    what: &'static str,
}

impl AnalysisSections {
    /// A deck's sections. The caller has already proven the deck readable.
    pub(super) async fn of_deck(state: &AppState, deck_id: i32) -> Result<Self, ToolFailure> {
        let sections = DeckSection::find()
            .filter(deck_section::Column::DeckId.eq(deck_id))
            .order_by_asc(deck_section::Column::Position)
            .order_by_asc(deck_section::Column::Id)
            .all(&state.db)
            .await
            .map_err(|e| ToolFailure::from(AppError::from(e)))?
            .into_iter()
            .map(|section| (section.id, section.name))
            .collect();
        Ok(Self {
            sections,
            what: "deck",
        })
    }

    /// A precon's sections: the fixed vocabulary its analysis reads build.
    pub(super) fn of_precon() -> Self {
        Self {
            sections: precon_analysis_sections()
                .map(|(id, name)| (id, name.to_string()))
                .collect(),
            what: "precon",
        }
    }

    #[cfg(test)]
    pub(super) fn from_pairs(pairs: &[(i32, &str)], what: &'static str) -> Self {
        Self {
            sections: pairs
                .iter()
                .map(|(id, n)| (*id, (*n).to_string()))
                .collect(),
            what,
        }
    }

    /// `names` (already trimmed, each non-blank) as the REST reads' `sections` parameter —
    /// comma-separated ids, each once, in the order first named. `None` (the default
    /// library) when `names` is empty. Any unknown or ambiguous name refuses the whole call.
    pub(super) fn resolve(&self, names: &[String]) -> Result<Option<String>, ToolFailure> {
        if names.is_empty() {
            return Ok(None);
        }
        let mut ids: Vec<i32> = Vec::with_capacity(names.len());
        let mut problems: Vec<String> = Vec::new();
        for name in names {
            match find_by_name(&self.sections, name, |(_, n)| n.as_str()) {
                Ok(Some((id, _))) => {
                    if !ids.contains(id) {
                        ids.push(*id);
                    }
                }
                Ok(None) => problems.push(format!("no section named '{}'", name.trim())),
                Err(ambiguous) => problems.push(ambiguous),
            }
        }
        if !problems.is_empty() {
            return Err(ToolFailure::new(format!(
                "sections: {}; this {}'s sections are: {}",
                problems.join("; "),
                self.what,
                self.names_all()
            )));
        }
        Ok(Some(
            ids.iter().map(i32::to_string).collect::<Vec<_>>().join(","),
        ))
    }

    /// The names of `ids` (the library an answer was drawn from), in display order.
    pub(super) fn names(&self, ids: &[i32]) -> Vec<String> {
        self.sections
            .iter()
            .filter(|(id, _)| ids.contains(id))
            .map(|(_, name)| name.clone())
            .collect()
    }

    fn names_all(&self) -> String {
        if self.sections.is_empty() {
            return "(none)".to_string();
        }
        self.sections
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| (*n).to_string()).collect()
    }

    #[test]
    fn names_resolve_to_the_rest_parameter() {
        let deck = AnalysisSections::from_pairs(
            &[(7, "Mainboard"), (8, "Commander"), (9, "Sideboard")],
            "deck",
        );
        assert_eq!(deck.resolve(&[]).unwrap(), None);
        // Case-insensitively when unique; each id once, in the order first named.
        assert_eq!(
            deck.resolve(&names(&["sideboard", "Mainboard", "SIDEBOARD"]))
                .unwrap()
                .as_deref(),
            Some("9,7")
        );
        let unknown = deck.resolve(&names(&["Mainboard", "Lands"])).unwrap_err().0;
        assert!(unknown.contains("no section named 'Lands'"), "{unknown}");
        assert!(
            unknown.contains("this deck's sections are: Mainboard, Commander, Sideboard"),
            "{unknown}"
        );
        assert_eq!(deck.names(&[9, 7]), ["Mainboard", "Sideboard"]);
    }

    #[test]
    fn a_name_only_case_tells_apart_is_ambiguous() {
        let deck = AnalysisSections::from_pairs(&[(1, "Lands"), (2, "lands")], "deck");
        assert_eq!(
            deck.resolve(&names(&["lands"])).unwrap().as_deref(),
            Some("2")
        );
        assert!(
            deck.resolve(&names(&["LANDS"]))
                .unwrap_err()
                .0
                .contains("ambiguous")
        );
    }

    #[test]
    fn a_precon_has_the_fixed_vocabulary() {
        let precon = AnalysisSections::of_precon();
        assert_eq!(
            precon
                .resolve(&names(&["deck", "Command zone"]))
                .unwrap()
                .as_deref(),
            Some("1,0")
        );
        let message = precon.resolve(&names(&["Mainboard"])).unwrap_err().0;
        assert!(
            message.contains("this precon's sections are: Command zone, Deck, Sideboard"),
            "{message}"
        );
        assert_eq!(precon.names(&[1]), ["Deck"]);
    }
}
