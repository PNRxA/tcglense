//! `export_deck`: one of the user's decks as importable text, through the REST deck export's
//! own halves (`decks::deck_export_rows` + `render_deck_export`, `GET …/{deck_id}/export`)
//! after `load_deck` — so someone else's deck, another game's or an unknown id is the one
//! "deck not found". One deck is bounded, but a cube can run to thousands of rows, so the
//! rows are paged like the other exports; every page restates the section it starts in.
//! A read on General (the REST route's class: one deck, not the whole collection).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::decks::{
    DeckExportFormat, DeckExportRows, deck_export_rows, load_deck, render_deck_export,
};

use super::super::{
    ToolContext, ToolFailure, input_schema, read_only, resolve_deck_id, resolve_game,
};
use super::{PageInfo, Paging};

pub const NAME: &str = "export_deck";

/// The deck export's shapes, named for an assistant (REST's `moxfield-text` is "text").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum DeckExportArg {
    /// A deck list: each section's name on its own line, then "1 Sol Ring (C21) 263" per
    /// card, foil copies tagged " *F*".
    #[default]
    Text,
    /// Archidekt's deck CSV (sections in its Categories column).
    Archidekt,
    /// Moxfield's deck CSV (sections in its Board column).
    Moxfield,
}

impl DeckExportArg {
    /// The REST `?format=` value.
    fn rest_value(self) -> &'static str {
        match self {
            Self::Text => "moxfield-text",
            Self::Archidekt => "archidekt",
            Self::Moxfield => "moxfield",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ExportDeckInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// "text" (default), "archidekt" or "moxfield".
    #[serde(default)]
    #[schemars(with = "DeckExportArg")]
    pub format: Option<DeckExportArg>,
    /// Card rows per page (1–500, default 200).
    #[schemars(range(min = 1, max = 500))]
    #[serde(default)]
    #[schemars(with = "u16")]
    pub limit: Option<u16>,
    /// Which page (1-based, default 1).
    #[schemars(range(min = 1, max = 10000))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ExportDeckOutput {
    pub deck_id: i32,
    pub deck_name: String,
    pub format: DeckExportArg,
    /// What to save this page as.
    pub filename: String,
    /// The page's file contents.
    pub content: String,
    #[serde(flatten)]
    pub page_info: PageInfo,
    /// What a row is, and how pages fit together.
    pub note: &'static str,
}

const NOTE: &str = "A row is one card printing in one section (one line per finish). Every \
     section is exported, maybeboards included; each page restates the section it starts in \
     (and a CSV page its header), so each reads back on its own through import_deck or the \
     deck sites. Ask for next_page while truncated.";

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Export one of the user's decks (a `deck_id` from list_decks) as importable text: \
         `format` \"text\" (default; each section's name, then \"1 Sol Ring (C21) 263\" per \
         card, foil tagged \" *F*\" — the line format import_deck and most deck sites read), \
         \"archidekt\" or \"moxfield\" (those sites' deck CSVs). Exact printings, finishes, \
         quantities and every section (maybeboards included) are kept. Returns `content` (the \
         page as a file), its `filename`, `rows`, the exact `total_rows`, and `truncated` / \
         `next_page` when more remain (`limit` 1–500 card rows, default 200) — show or save \
         the content as it is.",
        input_schema::<ExportDeckInput>(),
    )
    .with_title("Export deck")
    .with_annotations(read_only("Export deck"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ExportDeckInput,
) -> Result<ExportDeckOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let paging = Paging::new(input.page, input.limit)?;
    let format = input.format.unwrap_or_default();

    // Someone else's, another game's or an unknown deck is the one "deck not found".
    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;
    let rest_format = DeckExportFormat::parse(Some(format.rest_value()))?;
    let DeckExportRows { rows, sections } = deck_export_rows(ctx.state, &deck).await?;
    // As the file: a row whose card is gone from the catalog is not written, so not counted.
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|(_, card)| card.is_some())
        .collect();
    let range = paging.range(rows.len());
    let written = range.len();
    let file = render_deck_export(rest_format, &game, deck.id, &rows[range], &sections)?;
    Ok(ExportDeckOutput {
        deck_id: deck.id,
        deck_name: deck.name,
        format,
        filename: paging.filename(&file.filename, rows.len()),
        content: file.content,
        page_info: paging.info(written, rows.len()),
        note: NOTE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_is_a_rest_export_format() {
        for format in [
            DeckExportArg::Text,
            DeckExportArg::Archidekt,
            DeckExportArg::Moxfield,
        ] {
            assert!(DeckExportFormat::parse(Some(format.rest_value())).is_ok());
        }
        assert_eq!(
            DeckExportFormat::parse(Some(DeckExportArg::Text.rest_value())).ok(),
            Some(DeckExportFormat::MoxfieldText)
        );
    }
}
