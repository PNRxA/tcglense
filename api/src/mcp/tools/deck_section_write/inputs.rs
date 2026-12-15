//! The four section tools' inputs (their JSON Schemas are what the assistant sees).

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use super::super::decks::MAX_SECTION_CHARS;
use super::{MAX_REORDER_SECTIONS, MAX_SECTION_POSITION};

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CreateDeckSectionInput {
    /// From list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Not one the deck has, ignoring case.
    #[schemars(length(min = 1, max = MAX_SECTION_CHARS))]
    pub name: String,
    /// Omitted = true only for "Maybeboard", "Maybe board" or "Considering";
    /// given, it wins over the name.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub is_maybeboard: Option<bool>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdateDeckSectionInput {
    /// From list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Its name (case-insensitive).
    #[schemars(length(min = 1, max = MAX_SECTION_CHARS))]
    pub section: String,
    /// Not another section's, ignoring case.
    #[schemars(length(min = 1, max = MAX_SECTION_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub new_name: Option<String>,
    /// true = a maybeboard (outside the deck); false = part of the deck.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub is_maybeboard: Option<bool>,
    /// Sort key, lowest listed first; only this section moves.
    #[schemars(range(min = 0, max = MAX_SECTION_POSITION))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub position: Option<i64>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct DeleteDeckSectionInput {
    /// From list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Its name (case-insensitive).
    #[schemars(length(min = 1, max = MAX_SECTION_CHARS))]
    pub section: String,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
    /// Dry run: writes nothing, answers what the real call would, marked `preview: true`.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub preview: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ReorderDeckSectionsInput {
    /// From list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Every one of the deck's section names (case-insensitive), each once, in the new
    /// order (get_deck lists them).
    #[schemars(length(min = 1, max = MAX_REORDER_SECTIONS))]
    pub sections: Vec<String>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}
