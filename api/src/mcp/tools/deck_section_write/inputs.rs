//! The four section tools' inputs (their JSON Schemas are what the assistant sees).

use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use super::super::decks::MAX_SECTION_CHARS;
use super::{MAX_REORDER_SECTIONS, MAX_SECTION_POSITION};

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CreateDeckSectionInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// The new section's name (1–100 characters), e.g. "Sideboard", "Tokens" — not one the
    /// deck has, ignoring case.
    #[schemars(length(min = 1, max = MAX_SECTION_CHARS))]
    pub name: String,
    /// true to put the section outside the deck (a maybeboard: its cards count toward
    /// nothing). Omitted = true only for a maybeboard name ("Maybeboard", "Maybe board",
    /// "Considering").
    #[serde(default)]
    #[schemars(with = "bool")]
    pub is_maybeboard: Option<bool>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdateDeckSectionInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// The section to change, by name (case-insensitive).
    #[schemars(length(min = 1, max = MAX_SECTION_CHARS))]
    pub section: String,
    /// A new name (1–100 characters), not another section's (ignoring case). Omitted =
    /// unchanged.
    #[schemars(length(min = 1, max = MAX_SECTION_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub new_name: Option<String>,
    /// true = a maybeboard (outside the deck: its cards count toward nothing); false = part
    /// of the deck. Omitted = unchanged.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub is_maybeboard: Option<bool>,
    /// A new sort key (0–10000; sections are listed lowest first). Only this section
    /// moves — no other is renumbered. Omitted = unchanged.
    #[schemars(range(min = 0, max = MAX_SECTION_POSITION))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub position: Option<i64>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct DeleteDeckSectionInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// The section to delete, by name (case-insensitive).
    #[schemars(length(min = 1, max = MAX_SECTION_CHARS))]
    pub section: String,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
    /// true to preview: nothing is written, and the answer is what the call would return, marked `preview: true`. Default false.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub preview: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ReorderDeckSectionsInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// Every one of the deck's section names (case-insensitive), each once, in the new
    /// order.
    #[schemars(length(min = 1, max = MAX_REORDER_SECTIONS))]
    pub sections: Vec<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}
