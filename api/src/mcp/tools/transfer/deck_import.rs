//! `import_deck`: a **new** deck from a provider link or a pasted deck export, through the REST
//! deck import's body (`decks::import_deck_for`, `POST /api/decks/{game}/import`) — the sibling
//! `deck_import/` pipeline (provider categories/boards become sections, the 2000-row cap, the
//! deck cap, all-or-nothing create, nothing created when no card matches), never the
//! collection reconcile engine.
//!
//! A write (refused by `server.rs`'s dispatch for a read-only credential), not destructive —
//! it only ever creates a deck. It charges the REST route's `Import` class
//! ([`rate::DECK_IMPORT`]) after the argument-shape checks, before any DB work or fetch.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::deck_import::{DeckImportFileFormat, MAX_DECK_IMPORT_ROWS};
use crate::handlers::decks::{DeckImportRequest, MAX_DECK_NAME, import_deck_for};

use super::super::decks::DeckSummary;
use super::super::{
    ToolContext, ToolFailure, check_len, input_schema, rate, resolve_game, trimmed,
    write_open_world,
};
use super::collection_import::{MAX_PROVIDER_CHARS, MAX_URL_CHARS};
use super::{DECK_IMPORT_CONFIRMATION, sample_truncated};

pub const NAME: &str = "import_deck";

/// How pasted deck `content` is laid out — the REST import's `format`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum DeckFileFormat {
    /// The provider's deck CSV export.
    Csv,
    /// A plain deck list, one card per line, section headers on their own lines.
    Text,
}

impl From<DeckFileFormat> for DeckImportFileFormat {
    fn from(format: DeckFileFormat) -> Self {
        match format {
            DeckFileFormat::Csv => Self::Csv,
            DeckFileFormat::Text => Self::Text,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ImportDeckInput {
    /// Which site the deck comes from: "archidekt", "moxfield", "manabox" or "mythictools".
    /// For a plain pasted list from anywhere else, "moxfield" reads the common
    /// "1 Sol Ring (C21) 263" format.
    #[schemars(length(min = 1, max = 50))]
    pub provider: String,
    /// A public deck link at the provider, e.g. "https://archidekt.com/decks/123456"
    /// (Archidekt only; Moxfield links are disabled — paste its export instead). Give exactly
    /// one of `url` and `content`.
    #[schemars(length(max = 500))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub url: Option<String>,
    /// The pasted deck export (with `format`). Give exactly one of `url` and `content`.
    #[serde(default)]
    #[schemars(with = "String")]
    pub content: Option<String>,
    /// With `content`: "text" (a deck list) or "csv" (the provider's deck CSV; required for
    /// Archidekt, whose text export is not accepted).
    #[serde(default)]
    #[schemars(with = "DeckFileFormat")]
    pub format: Option<DeckFileFormat>,
    /// With `content`: the new deck's name (1–200 characters; default "Imported <provider>
    /// deck"). A linked deck keeps the provider's name.
    #[schemars(length(max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// File cards from a generic "Mainboard" into type sections (Creatures, Lands, …).
    /// Default true; a provider's own categories are always kept.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub auto_categorize: Option<bool>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ImportDeckOutput {
    /// The new deck (its `deck_id` is what every deck tool takes).
    pub deck: DeckSummary,
    /// The provider the deck was read as.
    pub provider: String,
    /// Card rows in the source.
    pub total_rows: usize,
    /// Distinct cards that matched the catalog and are in the deck.
    pub matched_cards: usize,
    /// Distinct cards that matched nothing and were left out of the deck.
    pub unmatched_cards: usize,
    /// Up to 20 of the left-out cards, as the source named them.
    pub unmatched_sample: Vec<String>,
    /// Whether more cards were left out than `unmatched_sample` lists.
    pub unmatched_sample_truncated: bool,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Create a NEW deck for the user from another site's deck: either `url`, a public \
             deck link (`provider` \"archidekt\"; Moxfield links are disabled — paste its \
             export instead), or `content`, a pasted deck export with its `format` (\"text\": \
             one card per line such as \"1 Sol Ring (C21) 263\" or \"4 Lightning Bolt\", foil \
             tagged \"*F*\", section headers such as \"Commander\" or \"Sideboard\" on their \
             own lines; \"csv\": the provider's deck CSV) and an optional `name`. The source's \
             categories and boards become the deck's sections (the commander goes in the \
             section named \"Commander\"); with `auto_categorize` (default true) a plain \
             mainboard is filed into type sections. At most {MAX_DECK_IMPORT_ROWS} card rows; \
             the whole request is capped at 256 KiB. Cards not in the catalog are left out \
             (and counted, with a sample of up to 20); if none match, no deck is created. It \
             never changes an existing deck or the collection — to add cards to a deck use \
             add_deck_cards. Returns the new deck (deck_id, name, format, card count, …) and \
             the match counts. {} {DECK_IMPORT_CONFIRMATION}",
            rate::DECK_IMPORT.sentence()
        ),
        input_schema::<ImportDeckInput>(),
    )
    .with_title("Import deck")
    .with_annotations(write_open_world("Import deck", false))
}

/// The REST request a valid call makes, after the argument-shape checks (no DB work).
fn request(input: ImportDeckInput) -> Result<DeckImportRequest, ToolFailure> {
    let provider = trimmed(Some(&input.provider))
        .ok_or_else(|| ToolFailure::new("provider must not be empty"))?;
    check_len("provider", provider, MAX_PROVIDER_CHARS)?;
    let name = trimmed(input.name.as_deref());
    let content = input
        .content
        .as_deref()
        .filter(|content| !content.trim().is_empty());
    let url = trimmed(input.url.as_deref());
    match (url, content) {
        (Some(_), Some(_)) | (None, None) => {
            return Err(ToolFailure::new(
                "give exactly one of url (a deck link) or content (a pasted deck export)",
            ));
        }
        (Some(url), None) => {
            check_len("url", url, MAX_URL_CHARS)?;
            if name.is_some() || input.format.is_some() {
                return Err(ToolFailure::new(
                    "name and format go with pasted content: a linked deck keeps the \
                     provider's name (rename it afterwards with update_deck)",
                ));
            }
        }
        (None, Some(_)) => {
            if input.format.is_none() {
                return Err(ToolFailure::new(
                    "pasted content needs its format: \"text\" or \"csv\"",
                ));
            }
            if let Some(name) = name {
                check_len("name", name, MAX_DECK_NAME)?;
            }
        }
    }
    Ok(DeckImportRequest {
        provider: provider.to_string(),
        source: url.map(str::to_string),
        contents: content.map(str::to_string),
        format: input.format.map(DeckImportFileFormat::from),
        name: name.map(str::to_string),
        auto_categorize: input.auto_categorize.unwrap_or(true),
    })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ImportDeckInput,
) -> Result<ImportDeckOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let request = request(input)?;

    // The `Import` charge the REST route pays — after the shape checks, before the core
    // fetches, parses or writes anything.
    rate::DECK_IMPORT.charge(ctx, NAME).await?;

    let imported = import_deck_for(ctx.state, ctx.principal.user.id, &game, request).await?;
    Ok(ImportDeckOutput {
        deck: DeckSummary::new(ctx.links, imported.deck),
        provider: imported.provider,
        total_rows: imported.total_rows,
        matched_cards: imported.matched_cards,
        unmatched_cards: imported.unmatched_cards,
        unmatched_sample_truncated: sample_truncated(
            imported.unmatched_cards,
            &imported.unmatched_sample,
        ),
        unmatched_sample: imported.unmatched_sample,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(url: Option<&str>, content: Option<&str>) -> ImportDeckInput {
        ImportDeckInput {
            provider: "moxfield".to_string(),
            url: url.map(str::to_string),
            content: content.map(str::to_string),
            format: content.map(|_| DeckFileFormat::Text),
            name: None,
            auto_categorize: None,
            game: None,
        }
    }

    #[test]
    fn exactly_one_source_and_the_content_options_only_with_content() {
        let pasted = request(input(None, Some("1 Sol Ring"))).expect("valid");
        assert_eq!(pasted.contents.as_deref(), Some("1 Sol Ring"));
        assert_eq!(pasted.format, Some(DeckImportFileFormat::Text));
        assert!(pasted.auto_categorize);
        let linked = request(input(Some(" https://archidekt.com/decks/1 "), None)).expect("valid");
        assert_eq!(
            linked.source.as_deref(),
            Some("https://archidekt.com/decks/1")
        );

        assert!(request(input(None, None)).is_err());
        assert!(request(input(Some("x"), Some("1 Sol Ring"))).is_err());
        assert!(request(input(None, Some("   "))).is_err());
        // A name or format beside a link would be silently ignored, so it is refused.
        let mut named_link = input(Some("x"), None);
        named_link.name = Some("Mine".to_string());
        assert!(request(named_link).is_err());
        let mut formatted_link = input(Some("x"), None);
        formatted_link.format = Some(DeckFileFormat::Csv);
        assert!(request(formatted_link).is_err());
        // Pasted content needs its format, and a name within the deck rule.
        let mut unformatted = input(None, Some("1 Sol Ring"));
        unformatted.format = None;
        assert!(request(unformatted).is_err());
        let mut long_name = input(None, Some("1 Sol Ring"));
        long_name.name = Some("n".repeat(MAX_DECK_NAME + 1));
        assert!(request(long_name).is_err());
        let mut blank_provider = input(None, Some("1 Sol Ring"));
        blank_provider.provider = "  ".to_string();
        assert!(request(blank_provider).is_err());
    }
}
