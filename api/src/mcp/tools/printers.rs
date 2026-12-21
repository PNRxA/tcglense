//! The thermal-printer tools, listed only when the instance runs with `PRINTERS_ENABLED`
//! (`server.rs` drops them from the tool list otherwise, so a call is an unknown tool):
//! `list_printers` reads the user's paired printers and `print_card` prints a catalog card on
//! one — through [`crate::printers::print::print_card_for`], the one core the SPA and the REST
//! print route use, so it renders and queues exactly as they do.
//!
//! Pairing, renaming and unpairing a printer are never reachable here (session-only on REST).
//! `print_card` is a write (`is_write_tool`) with no `preview` and no carve-out: paper comes
//! out, so it cannot be undone and the user confirms the exact card, printer and copies first
//! ([`PRINT_CONFIRMATION`]). It charges the REST print route's Import class in-tool
//! ([`super::rate::PRINT`]) after its shape checks, before any DB work.

use chrono::{DateTime, Utc};
use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::devices::{DeviceKind, store as devices};
use crate::printers::{
    jobs,
    print::{MAX_CARD_ID_CHARS, MAX_COPIES, print_card_for},
};

use super::rate::PRINT;
use super::{
    ToolContext, ToolFailure, check_range, input_schema, item_id, read_only, resolve_game, write,
};

pub const LIST_NAME: &str = "list_printers";
pub const PRINT_NAME: &str = "print_card";

/// The sentence `print_card`'s description ends with.
pub const PRINT_CONFIRMATION: &str = "Paper comes out and a print cannot be undone: only call \
     this after showing the user the card (name, set, collector number), the printer (its \
     name) and the number of copies, and getting their explicit confirmation.";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListPrintersInput {}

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

#[derive(Debug, Serialize)]
pub struct PrinterSummary {
    pub printer_id: i32,
    pub name: String,
    pub model: Option<String>,
    /// Polled for jobs in the last minute; an offline printer prints a queued job only if
    /// it comes back within 10 minutes.
    pub online: bool,
    pub last_seen_at: Option<DateTime<Utc>>,
    /// Jobs waiting to print.
    pub queued_jobs: u64,
}

#[derive(Debug, Serialize)]
pub struct ListPrintersOutput {
    pub printers: Vec<PrinterSummary>,
    /// Set when the user has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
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

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "The user's paired thermal (card-token) printers: online or not, jobs waiting. \
         Pairing is done in the app, never here.",
        input_schema::<ListPrintersInput>(),
    )
    .with_title("List printers")
    .with_annotations(read_only("List printers"))
}

pub fn print_tool() -> Tool {
    Tool::new(
        PRINT_NAME,
        format!(
            "Print a card (every face, with its art) on a printer; a job not printed within \
             10 minutes expires. {} {PRINT_CONFIRMATION}",
            PRINT.sentence()
        ),
        input_schema::<PrintCardInput>(),
    )
    .with_title("Print card")
    .with_annotations(write("Print card", false))
}

fn feature_off() -> ToolFailure {
    ToolFailure::new("printers are not enabled on this TCGLense")
}

pub async fn list(
    ctx: &ToolContext<'_>,
    _input: ListPrintersInput,
) -> Result<ListPrintersOutput, ToolFailure> {
    if !ctx.state.config.printers_enabled {
        return Err(feature_off());
    }
    let now = Utc::now();
    let mut printers = Vec::new();
    for printer in
        devices::list_for_user(&ctx.state.db, DeviceKind::Printer, ctx.principal.user.id).await?
    {
        let queued_jobs = jobs::queued_count(&ctx.state.db, printer.id).await?;
        printers.push(PrinterSummary {
            online: devices::is_online(&printer, now),
            printer_id: printer.id,
            name: printer.name,
            model: printer.model,
            last_seen_at: printer.last_seen_at,
            queued_jobs,
        });
    }
    let note = printers.is_empty().then(|| {
        format!(
            "No printer is paired. The user pairs one on the printers page in the TCGLense app \
             ({}).",
            ctx.links.printers_page()
        )
    });
    Ok(ListPrintersOutput { printers, note })
}

pub async fn print(
    ctx: &ToolContext<'_>,
    input: PrintCardInput,
) -> Result<PrintCardOutput, ToolFailure> {
    if !ctx.state.config.printers_enabled {
        return Err(feature_off());
    }
    // Shape checks first, then the rate class, then the core (which does the DB work).
    let game = resolve_game(input.game.as_deref())?;
    let printer_id = i32::try_from(input.printer_id)
        .ok()
        .filter(|id| *id >= 1)
        .ok_or_else(|| ToolFailure::new("printer_id must be a positive integer"))?;
    let card_id = item_id("card_id", &input.card_id, MAX_CARD_ID_CHARS)?.to_string();
    let copies = check_range("copies", input.copies.unwrap_or(1), MAX_COPIES)?;
    PRINT.charge(ctx, PRINT_NAME).await?;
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
        layout: printed
            .print
            .preset
            .map_or("regular", |preset| preset.as_str())
            .to_string(),
        // 8 dots a millimetre at 203 dpi.
        length_mm: u32::try_from(printed.print.height.div_ceil(8)).unwrap_or(u32::MAX),
        missing_art: u32::try_from(printed.print.missing_art).unwrap_or(u32::MAX),
    })
}
