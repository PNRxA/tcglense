//! The printing tools: `print_card` over [`crate::printers::print::print_card_for`], the one
//! core the SPA and the REST print route use; `print_slip` over the slip core
//! (`printers::slips` validates, `print_slip_for` renders and queues); `print_test_page` over
//! the REST test print's core. The card and slip prints charge their REST routes' Import class
//! in-tool ([`crate::mcp::tools::rate::PRINT`]) after the shape checks, before any DB work;
//! the test print's route is General, so it charges nothing.

use chrono::Utc;
use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::mcp::tools::{
    DEFAULT_GAME, ToolContext, ToolFailure, check_range, input_schema, item_id, rate::PRINT,
    resolve_game, write,
};
use crate::printers::{
    jobs::JobRow,
    print::{MAX_CARD_ID_CHARS, MAX_COPIES, print_card_for, print_slip_for, test_print_for},
    render::RenderedPrint,
    slips::{
        CUSTOM_NAME_MAX, CUSTOM_PT_MAX, CUSTOM_TEXT_MAX, CUSTOM_TYPE_LINE_MAX, CustomSlipInput,
        HelperSlip, SlipArtInput, slip_spec,
    },
};

use super::{check_enabled, length_mm, resolve_id};

pub const CARD_NAME: &str = "print_card";
pub const SLIP_NAME: &str = "print_slip";
pub const TEST_PAGE_NAME: &str = "print_test_page";

/// The sentence `print_card`'s description ends with.
pub const PRINT_CONFIRMATION: &str = "Paper comes out and a print cannot be undone: only call \
     this after showing the user the card (name, set, collector number), the printer (its \
     name) and the number of copies, and getting their explicit confirmation.";

/// The sentence `print_slip`'s description ends with.
pub const SLIP_CONFIRMATION: &str = "A print cannot be undone: only call this after showing \
     the user the slip (which helper, or a custom token's full text — name, type line, text, \
     power/toughness — and the card, set and number whose art it uses), the printer (its name) \
     and the number of copies, and getting their explicit confirmation.";

/// The sentence `print_test_page`'s description ends with.
pub const TEST_PAGE_CONFIRMATION: &str = "Only call this after showing the user which printer \
     (its name) it prints on and getting their explicit confirmation.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct PrintCardInput {
    /// From list_printers.
    #[schemars(range(min = 1))]
    pub printer_id: i64,
    /// A printing's `id` (search_cards, list_printings).
    #[schemars(length(min = 1, max = MAX_CARD_ID_CHARS))]
    pub card_id: String,
    /// Default 1.
    #[serde(default)]
    #[schemars(range(min = 1, max = MAX_COPIES))]
    #[schemars(with = "i32")]
    pub copies: Option<i32>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// The helper ids, off the core's own list — so the schema can never name another set.
pub(crate) fn helper_ids() -> Vec<&'static str> {
    HelperSlip::ALL.into_iter().map(HelperSlip::id).collect()
}

// The REST `CustomSlipRequest`'s twin: `printers::slips::custom_slip` is the one validator, the
// bounds here are its constants. Closed (`deny_unknown_fields`): the dispatch's undeclared-
// argument guard reads top-level keys only, and a dropped `subtype` would print a wrong token.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(deny_unknown_fields)]
pub struct CustomToken {
    #[schemars(length(min = 1, max = CUSTOM_NAME_MAX))]
    pub name: String,
    /// E.g. "Token Creature — Beast".
    #[serde(default)]
    #[schemars(with = "String", length(max = CUSTOM_TYPE_LINE_MAX))]
    pub type_line: Option<String>,
    /// Rules text: a newline starts a paragraph, {T}-style symbols print as symbols.
    #[serde(default)]
    #[schemars(with = "String", length(max = CUSTOM_TEXT_MAX))]
    pub text: Option<String>,
    /// Goes with toughness: both or neither.
    #[serde(default)]
    #[schemars(with = "String", length(max = CUSTOM_PT_MAX))]
    pub power: Option<String>,
    #[serde(default)]
    #[schemars(with = "String", length(max = CUSTOM_PT_MAX))]
    pub toughness: Option<String>,
    /// Prints this card's art: a printing's `id`. If the user wants art or asks you to pick it,
    /// find a fitting card with search_cards (`art:` slugs from search_art_tags).
    #[serde(default)]
    #[schemars(with = "String", length(min = 1, max = MAX_CARD_ID_CHARS))]
    pub art_card_id: Option<String>,
}

impl CustomToken {
    fn input(&self) -> CustomSlipInput<'_> {
        CustomSlipInput {
            name: &self.name,
            type_line: self.type_line.as_deref(),
            text: self.text.as_deref(),
            power: self.power.as_deref(),
            toughness: self.toughness.as_deref(),
            art: self.art_card_id.as_deref().map(|card_id| SlipArtInput {
                game: DEFAULT_GAME,
                card_id,
            }),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct PrintSlipInput {
    /// From list_printers.
    #[schemars(range(min = 1))]
    pub printer_id: i64,
    /// A tabletop reminder in fixed wording; day_night prints both sides, ring is The Ring
    /// Tempts You.
    #[serde(default)]
    #[schemars(with = "String", extend("enum" = helper_ids()))]
    pub helper: Option<String>,
    /// A token with the text given here (copy the user's or a card's wording exactly); Latin
    /// letters and common punctuation only.
    #[serde(default)]
    #[schemars(with = "CustomToken")]
    pub custom: Option<CustomToken>,
    /// Default 1.
    #[serde(default)]
    #[schemars(range(min = 1, max = MAX_COPIES))]
    #[schemars(with = "i32")]
    pub copies: Option<i32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct PrintTestPageInput {
    /// From list_printers.
    #[schemars(range(min = 1))]
    pub printer_id: i64,
}

#[derive(Debug, Serialize)]
pub struct PrintedCardSummary {
    pub card_id: String,
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub url: String,
}

#[derive(Debug, Serialize)]
pub struct PrintCardOutput {
    pub job_id: i32,
    /// "queued" until the printer takes it.
    pub status: String,
    pub printer_id: i32,
    pub copies: i32,
    pub card: PrintedCardSummary,
    /// "regular", or "compact" (smaller text) for a long card.
    pub layout: String,
    /// Paper length, millimetres.
    pub length_mm: u32,
    /// Art crops that could not be fetched (printed without art).
    pub missing_art: u32,
}

/// What `print_slip` and `print_test_page` queued.
#[derive(Debug, Serialize)]
pub struct PrintSlipOutput {
    pub job_id: i32,
    /// "queued" until the printer takes it.
    pub status: String,
    pub printer_id: i32,
    /// The job's title: the helper's or the custom token's name.
    pub title: String,
    pub copies: i32,
    /// "regular" or "compact"; absent for the test page (it has the one layout).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// Paper length, millimetres.
    pub length_mm: u32,
    /// Set (to 1) only when the chosen art could not be fetched: it prints without it.
    #[serde(skip_serializing_if = "is_zero")]
    pub missing_art: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl PrintSlipOutput {
    /// `print` is the slip's render; the test page has none to tell of.
    fn of(job: JobRow, printer_id: i32, print: Option<&RenderedPrint>) -> Self {
        Self {
            job_id: job.id,
            status: job.display_status(Utc::now()).as_str().to_string(),
            printer_id,
            title: job.title,
            copies: job.copies,
            layout: print.map(layout_of),
            missing_art: print.map_or(0, |print| print.missing_art),
            length_mm: length_mm(usize::try_from(job.height).unwrap_or(0)),
        }
    }
}

fn layout_of(print: &RenderedPrint) -> String {
    print
        .preset
        .map_or("regular", |preset| preset.as_str())
        .to_string()
}

pub fn card_tool() -> Tool {
    Tool::new(
        CARD_NAME,
        format!(
            "Print a card (every face, with its art) on a printer. {} {PRINT_CONFIRMATION}",
            PRINT.sentence()
        ),
        input_schema::<PrintCardInput>(),
    )
    .with_title("Print card")
    .with_annotations(write("Print card", false))
}

pub fn slip_tool() -> Tool {
    Tool::new(
        SLIP_NAME,
        format!(
            "Print a slip on a printer: exactly one of `helper` or `custom`. For a \
             token that is a catalog card, use print_card. One too long for a strip is \
             refused, never cut. {} {SLIP_CONFIRMATION}",
            PRINT.sentence()
        ),
        input_schema::<PrintSlipInput>(),
    )
    .with_title("Print slip")
    .with_annotations(write("Print slip", false))
}

pub fn test_page_tool() -> Tool {
    Tool::new(
        TEST_PAGE_NAME,
        format!(
            "Print the calibration strip on a printer, to check it works. {TEST_PAGE_CONFIRMATION}"
        ),
        input_schema::<PrintTestPageInput>(),
    )
    .with_title("Print test page")
    .with_annotations(write("Print test page", false))
}

pub async fn card(
    ctx: &ToolContext<'_>,
    input: PrintCardInput,
) -> Result<PrintCardOutput, ToolFailure> {
    check_enabled(ctx)?;
    // Shape checks first, then the rate class, then the core (which does the DB work).
    let game = resolve_game(input.game.as_deref())?;
    let printer_id = resolve_id("printer_id", input.printer_id)?;
    let card_id = item_id("card_id", &input.card_id, MAX_CARD_ID_CHARS)?.to_string();
    let copies = check_range("copies", input.copies.unwrap_or(1), MAX_COPIES)?;
    PRINT.charge(ctx, CARD_NAME).await?;
    let printed = print_card_for(
        ctx.state,
        ctx.principal.user.id,
        printer_id,
        &game,
        &card_id,
        Some(copies),
    )
    .await?;
    let card = printed.card;
    Ok(PrintCardOutput {
        job_id: printed.job.id,
        status: printed.job.display_status(Utc::now()).as_str().to_string(),
        printer_id,
        copies: printed.job.copies,
        card: PrintedCardSummary {
            url: ctx.links.card_page(&game, &card.external_id),
            card_id: card.external_id,
            name: card.name,
            set_code: card.set_code,
            collector_number: card.collector_number,
        },
        layout: layout_of(&printed.print),
        length_mm: length_mm(printed.print.height),
        missing_art: u32::try_from(printed.print.missing_art).unwrap_or(u32::MAX),
    })
}

pub async fn slip(
    ctx: &ToolContext<'_>,
    input: PrintSlipInput,
) -> Result<PrintSlipOutput, ToolFailure> {
    check_enabled(ctx)?;
    // The REST route's order: the slip's and the copies' shape, the rate class, then the core
    // (the printer, the render, the queue).
    let printer_id = resolve_id("printer_id", input.printer_id)?;
    let spec = slip_spec(
        input.helper.as_deref(),
        input.custom.as_ref().map(CustomToken::input),
    )?;
    let copies = check_range("copies", input.copies.unwrap_or(1), MAX_COPIES)?;
    PRINT.charge(ctx, SLIP_NAME).await?;
    let (job, print) = print_slip_for(
        ctx.state,
        ctx.principal.user.id,
        printer_id,
        &spec,
        Some(copies),
    )
    .await?;
    Ok(PrintSlipOutput::of(job, printer_id, Some(&print)))
}

// The REST test print is in the General class, so nothing is charged here.
pub async fn test_page(
    ctx: &ToolContext<'_>,
    input: PrintTestPageInput,
) -> Result<PrintSlipOutput, ToolFailure> {
    check_enabled(ctx)?;
    let printer_id = resolve_id("printer_id", input.printer_id)?;
    let job = test_print_for(ctx.state, ctx.principal.user.id, printer_id).await?;
    Ok(PrintSlipOutput::of(job, printer_id, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The helpers and bounds the model reads off the schema are the core's own.
    #[test]
    fn the_slip_schema_mirrors_the_core() {
        let schema = serde_json::Value::Object((*slip_tool().input_schema).clone());
        let helpers: Vec<&str> = schema["properties"]["helper"]["enum"]
            .as_array()
            .expect("an enum")
            .iter()
            .filter_map(|id| id.as_str())
            .collect();
        assert_eq!(helpers, HelperSlip::ALL.map(HelperSlip::id));
        let custom = &schema["properties"]["custom"];
        assert_eq!(custom["additionalProperties"], false);
        assert_eq!(custom["required"], serde_json::json!(["name"]));
        for (field, max) in [
            ("name", CUSTOM_NAME_MAX),
            ("type_line", CUSTOM_TYPE_LINE_MAX),
            ("text", CUSTOM_TEXT_MAX),
            ("power", CUSTOM_PT_MAX),
            ("toughness", CUSTOM_PT_MAX),
            ("art_card_id", MAX_CARD_ID_CHARS),
        ] {
            assert_eq!(custom["properties"][field]["maxLength"], max, "{field}");
        }
        let copies = &schema["properties"]["copies"];
        assert_eq!(copies["minimum"], 1);
        assert_eq!(copies["maximum"], MAX_COPIES);
    }
}
