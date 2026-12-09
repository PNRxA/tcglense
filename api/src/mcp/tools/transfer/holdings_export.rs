//! `export_holdings`: the user's collection or wish list as importable text, one bounded page
//! per call, built from the REST exports' own cores — the collection CSV
//! (`collection_csv_rows` + `build_collection_csv`, `GET /api/collection/{game}/export`) and
//! the card-list exports (`collection_cards_export_statement` /
//! `wishlist_cards_export_statement`, the listings' own builders, rendered by
//! `card_export::holdings_export_page`, `GET …/cards/export`). Every query hands its
//! connection back before the next; nothing else is awaited.
//!
//! A read, but the REST exports ride the per-user `Analytics` class, so every call charges it
//! ([`rate::HOLDINGS_EXPORT`]) after the argument-shape checks.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::collection::{
    CollectionCsvFormat, ListParams, build_collection_csv, collection_cards_export_statement,
    collection_csv_rows,
};
use crate::handlers::shared::card_export::{CardExportFormat, holdings_export_page};
use crate::handlers::shared::require_game;
use crate::handlers::wishlist::wishlist_cards_export_statement;

use super::super::MAX_SEARCH_SYNTAX_CHARS;
use super::super::adjust::HoldingList;
use super::super::holdings_list::{
    HeldFinish, HeldListOptions, HoldingSort, SortDirection, check_held_params,
};
use super::super::products::MAX_SET_CHARS;
use super::super::{
    ToolContext, ToolFailure, check_len, input_schema, rate, read_only, resolve_game, trimmed,
};
use super::{PageInfo, Paging};

pub const NAME: &str = "export_holdings";

/// The shapes `export_holdings` writes: the card-list exports' two (both lists) and the
/// collection CSV's two (the collection only).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum HoldingsExportFormat {
    /// "4 Sol Ring (LTC) 284" per held finish, foil copies on a second line tagged " *F*".
    #[default]
    Text,
    /// Card names only, each once.
    Names,
    /// An Archidekt collection CSV (collection only).
    Archidekt,
    /// A Moxfield collection CSV (collection only).
    Moxfield,
}

impl HoldingsExportFormat {
    /// The collection CSV shape, for the two CSV formats.
    fn csv(self) -> Option<&'static str> {
        match self {
            Self::Archidekt => Some("archidekt"),
            Self::Moxfield => Some("moxfield"),
            Self::Text | Self::Names => None,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ExportHoldingsInput {
    /// Which list to export: "collection" (default) or "wishlist".
    #[serde(default)]
    #[schemars(with = "HoldingList")]
    pub list: Option<HoldingList>,
    /// "text" (default), "names", or — collection only — "archidekt" / "moxfield" (CSV).
    #[serde(default)]
    #[schemars(with = "HoldingsExportFormat")]
    pub format: Option<HoldingsExportFormat>,
    /// "text" / "names" only: a search filter in the site's card-search syntax, e.g.
    /// "t:creature c:g" — only the held cards it matches.
    #[schemars(length(max = MAX_SEARCH_SYNTAX_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub filter: Option<String>,
    /// "text" / "names" only: only cards from this set code, e.g. "dsk".
    #[schemars(length(max = 20))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set: Option<String>,
    /// "text" / "names" only, with `set`: also the set's related sub-sets (its promos,
    /// tokens, commander decks), as in list_holdings.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub include_related: Option<bool>,
    /// "text" / "names" only: row order, as in list_holdings (default "updated": most
    /// recently changed first).
    #[serde(default)]
    #[schemars(with = "HoldingSort")]
    pub sort: Option<HoldingSort>,
    /// "text" / "names" only: "asc" or "desc"; default is the sort's natural direction.
    #[serde(default)]
    #[schemars(with = "SortDirection")]
    pub dir: Option<SortDirection>,
    /// "text" / "names" only: which held counter `min_copies` / `max_copies` read — "any"
    /// (default), "regular" or "foil" (the latter two also keep only cards held in that
    /// finish), as in list_holdings.
    #[serde(default)]
    #[schemars(with = "HeldFinish")]
    pub finish: Option<HeldFinish>,
    /// "text" / "names" only: only cards held in at least this many copies (of `finish`).
    #[schemars(range(min = 0))]
    #[serde(default)]
    #[schemars(with = "i32")]
    pub min_copies: Option<i32>,
    /// "text" / "names" only: only cards held in at most this many copies (of `finish`).
    #[schemars(range(min = 0))]
    #[serde(default)]
    #[schemars(with = "i32")]
    pub max_copies: Option<i32>,
    /// Rows per page (1–500, default 200).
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
pub struct ExportHoldingsOutput {
    pub list: HoldingList,
    pub format: HoldingsExportFormat,
    /// What to save this page as.
    pub filename: String,
    /// The page's file contents.
    pub content: String,
    #[serde(flatten)]
    pub page_info: PageInfo,
    /// What a row is, and how pages fit together.
    pub note: &'static str,
}

const TEXT_NOTE: &str = "A row is a held card (printing): one line per finish, foil copies on \
     a \" *F*\" line. Each page is a card list import_collection or the site reads back on its \
     own; ask for next_page while truncated.";
const NAMES_NOTE: &str = "A row is a card name, each listed once whatever printings and \
     copies are held; ask for next_page while truncated.";
const CSV_NOTE: &str = "A row is a held card (printing): one CSV line per finish. Every page \
     repeats the header, so each is an importable file on its own; ask for next_page while \
     truncated.";

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Export the user's card collection or wish list (`list`) as importable text, a \
             page at a time: `format` \"text\" (default; \"4 Sol Ring (LTC) 284\" per held \
             finish, foil on a \" *F*\" line — the line format import_collection and the \
             deck importers read), \"names\" (each card name once), or for the collection \
             only \"archidekt\" / \"moxfield\" (those sites' collection CSVs, sorted by name). \
             \"text\" and \"names\" take list_holdings' narrowing — an optional `filter` \
             (card-search syntax, matching what a card is, never what is held), `set` (with \
             `include_related`), and the held-copy filters `finish` / `min_copies` / \
             `max_copies` — and its order (`sort`, `dir`; default most recently changed \
             first). Returns `content` (the page as a \
             file), its `filename`, `rows`, the exact `total_rows`, and `truncated` / \
             `next_page` when more remain (`limit` 1–500 rows, default 200) — show or save \
             the content as it is. Sealed products are not included. {}",
            rate::HOLDINGS_EXPORT.sentence()
        ),
        input_schema::<ExportHoldingsInput>(),
    )
    .with_title("Export collection or wish list")
    .with_annotations(read_only("Export collection or wish list"))
}

/// The card-list filters, checked (no DB work): only the text shapes take them.
fn list_params(
    input: &ExportHoldingsInput,
    format: HoldingsExportFormat,
) -> Result<ListParams, ToolFailure> {
    let filter = trimmed(input.filter.as_deref());
    let set = trimmed(input.set.as_deref());
    let options = HeldListOptions {
        include_related: input.include_related,
        sort: input.sort,
        dir: input.dir,
        finish: input.finish,
        min_copies: input.min_copies,
        max_copies: input.max_copies,
    };
    if format.csv().is_some() && (filter.is_some() || set.is_some() || options.is_given()) {
        return Err(ToolFailure::new(
            "filter and set go with the text and names formats, as do include_related, \
             sort, dir, finish, min_copies and max_copies; a CSV export is the whole \
             collection, sorted by name",
        ));
    }
    if let Some(filter) = filter {
        check_len("filter", filter, MAX_SEARCH_SYNTAX_CHARS)?;
    }
    if let Some(set) = set {
        check_len("set", set, MAX_SET_CHARS)?;
    }
    let params = options.apply(ListParams {
        q: filter.map(str::to_string),
        // Set codes are stored lower-case (the catalog search folds them the same way).
        set: set.map(str::to_lowercase),
        ..ListParams::default()
    });
    // The listing's own order / copy-bound checks, before the rate charge.
    check_held_params(&params)?;
    Ok(params)
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ExportHoldingsInput,
) -> Result<ExportHoldingsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let list = input.list.unwrap_or_default();
    let format = input.format.unwrap_or_default();
    if matches!(list, HoldingList::Wishlist) && format.csv().is_some() {
        return Err(ToolFailure::new(
            "the archidekt and moxfield formats export the collection only; export the wish \
             list as text or names",
        ));
    }
    let params = list_params(&input, format)?;
    let paging = Paging::new(input.page, input.limit)?;

    // The `Analytics` charge every REST export pays — after the shape checks, before any
    // DB work.
    rate::HOLDINGS_EXPORT.charge(ctx, NAME).await?;

    let user_id = ctx.principal.user.id;
    let state = ctx.state;
    let (filename, content, page_info, note) = match format.csv() {
        Some(shape) => {
            let csv_format = CollectionCsvFormat::parse(Some(shape))?;
            // As the file: a holding whose card row is gone is not written, so not counted.
            let rows: Vec<_> = collection_csv_rows(state, user_id, &game)
                .await?
                .into_iter()
                .filter(|(_, card)| card.is_some())
                .collect();
            let range = paging.range(rows.len());
            let written = range.len();
            let content = build_collection_csv(csv_format, &rows[range])?;
            let filename = format!("tcglense-{game}-collection-{}.csv", csv_format.slug());
            (
                paging.filename(&filename, rows.len()),
                content,
                paging.info(written, rows.len()),
                CSV_NOTE,
            )
        }
        None => {
            let game_meta = require_game(&game)?;
            let statement = match list {
                HoldingList::Collection => {
                    collection_cards_export_statement(state, game_meta, user_id, &game, &params)
                        .await?
                }
                HoldingList::Wishlist => {
                    wishlist_cards_export_statement(state, game_meta, user_id, &game, &params)
                        .await?
                }
            };
            let (card_format, note) = match format {
                HoldingsExportFormat::Names => (CardExportFormat::Names, NAMES_NOTE),
                _ => (CardExportFormat::Text, TEXT_NOTE),
            };
            let page = holdings_export_page(
                &state.db,
                statement,
                card_format,
                paging.offset(),
                paging.limit,
            )
            .await?;
            let list_slug = match list {
                HoldingList::Collection => "collection",
                HoldingList::Wishlist => "wishlist",
            };
            let filename = card_format.filename(&format!("tcglense-{game}-{list_slug}"));
            (
                paging.filename(&filename, page.total_rows),
                page.content,
                paging.info(page.rows, page.total_rows),
                note,
            )
        }
    };
    Ok(ExportHoldingsOutput {
        list,
        format,
        filename,
        content,
        page_info,
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(
        format: HoldingsExportFormat,
        filter: Option<&str>,
        set: Option<&str>,
    ) -> ExportHoldingsInput {
        ExportHoldingsInput {
            list: None,
            format: Some(format),
            filter: filter.map(str::to_string),
            set: set.map(str::to_string),
            include_related: None,
            sort: None,
            dir: None,
            finish: None,
            min_copies: None,
            max_copies: None,
            limit: None,
            page: None,
            game: None,
        }
    }

    #[test]
    fn the_text_shapes_forward_the_listings_order_and_held_filters() {
        let call = ExportHoldingsInput {
            include_related: Some(true),
            sort: Some(HoldingSort::Price),
            dir: Some(SortDirection::Desc),
            finish: Some(HeldFinish::Foil),
            min_copies: Some(2),
            max_copies: Some(4),
            ..input(HoldingsExportFormat::Text, None, Some(" DSK "))
        };
        let params = list_params(&call, HoldingsExportFormat::Text).expect("valid");
        assert_eq!(params.set.as_deref(), Some("dsk"));
        assert_eq!(params.include_related, Some(true));
        assert_eq!(params.sort.as_deref(), Some("price"));
        assert_eq!(params.dir.as_deref(), Some("desc"));
        assert_eq!(params.finish.as_deref(), Some("foil"));
        assert_eq!((params.min_copies, params.max_copies), (Some(2), Some(4)));

        // The listing's own copy-bound rules refuse before anything is charged or read.
        for (min, max) in [(Some(-1), None), (Some(3), Some(2))] {
            let call = ExportHoldingsInput {
                min_copies: min,
                max_copies: max,
                ..input(HoldingsExportFormat::Names, None, None)
            };
            assert!(
                list_params(&call, HoldingsExportFormat::Names).is_err(),
                "{min:?} {max:?}"
            );
        }
        // A CSV export is the whole collection: none of them applies.
        for format in [
            HoldingsExportFormat::Archidekt,
            HoldingsExportFormat::Moxfield,
        ] {
            let call = ExportHoldingsInput {
                sort: Some(HoldingSort::Name),
                ..input(format, None, None)
            };
            assert!(list_params(&call, format).is_err());
        }
    }

    #[test]
    fn only_the_text_shapes_take_a_filter() {
        let params = list_params(
            &input(
                HoldingsExportFormat::Text,
                Some(" t:creature "),
                Some("dsk"),
            ),
            HoldingsExportFormat::Text,
        )
        .expect("valid");
        assert_eq!(params.q.as_deref(), Some("t:creature"));
        assert_eq!(params.set.as_deref(), Some("dsk"));
        for format in [
            HoldingsExportFormat::Archidekt,
            HoldingsExportFormat::Moxfield,
        ] {
            assert!(list_params(&input(format, Some("t:creature"), None), format).is_err());
            assert!(list_params(&input(format, None, Some("dsk")), format).is_err());
            // Blank filters are absent.
            assert!(list_params(&input(format, Some("  "), None), format).is_ok());
        }
        let long = "x".repeat(MAX_SEARCH_SYNTAX_CHARS + 1);
        assert!(
            list_params(
                &input(HoldingsExportFormat::Names, Some(&long), None),
                HoldingsExportFormat::Names
            )
            .is_err()
        );
    }

    #[test]
    fn the_csv_formats_name_the_collection_export_shapes() {
        for format in [
            HoldingsExportFormat::Archidekt,
            HoldingsExportFormat::Moxfield,
        ] {
            let shape = format.csv().expect("a CSV shape");
            assert!(CollectionCsvFormat::parse(Some(shape)).is_ok());
        }
        assert_eq!(HoldingsExportFormat::Text.csv(), None);
        assert_eq!(HoldingsExportFormat::default(), HoldingsExportFormat::Text);
    }
}
