//! The thermal-printer tools, listed only when the instance runs with `PRINTERS_ENABLED`
//! (`server.rs` drops [`NAMES`] from the tool list otherwise, so a call is an unknown tool):
//! `list_printers` (here), the prints ([`print`]: a card, a text-only slip, the test page) and
//! the queue ([`jobs`]: list a printer's jobs, cancel one). Each runs the core its REST route
//! runs, so it renders, queues and refuses exactly as that route does.
//!
//! The writes have no `preview` and no carve-out: paper comes out, so a print cannot be undone
//! and the user confirms what is printed, and where, first.
//!
//! Never here: pairing, renaming and unpairing a printer (session-only on REST), the device
//! protocol, and the raw-raster enqueue (`POST /api/printers/{id}/jobs`) — a model cannot
//! usefully author bitmap bytes, and the user could not confirm what they would print.

pub mod jobs;
pub mod print;

use chrono::{DateTime, Utc};
use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::devices::{DeviceKind, store as devices};
use crate::printers::jobs as queue;

use super::{ToolContext, ToolFailure, input_schema, read_only};

pub const LIST_NAME: &str = "list_printers";

/// Every printer tool: what `server::tool_list_for` drops without `PRINTERS_ENABLED`.
pub const NAMES: [&str; 6] = [
    LIST_NAME,
    print::CARD_NAME,
    print::SLIP_NAME,
    print::TEST_PAGE_NAME,
    jobs::LIST_NAME,
    jobs::CANCEL_NAME,
];

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListPrintersInput {}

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

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "The user's paired thermal (card-token) printers: online or not, jobs waiting. \
         A queued job not printed within 10 minutes expires, so an offline printer may never \
         print it. Pairing is done in the app, never here.",
        input_schema::<ListPrintersInput>(),
    )
    .with_title("List printers")
    .with_annotations(read_only("List printers"))
}

/// The flag, re-checked by every printer tool (a disabled tool is not even listed).
fn check_enabled(ctx: &ToolContext<'_>) -> Result<(), ToolFailure> {
    if ctx.state.config.printers_enabled {
        Ok(())
    } else {
        Err(ToolFailure::new(
            "printers are not enabled on this TCGLense",
        ))
    }
}

/// A `printer_id` / `job_id` argument as the internal id (`1..=i32::MAX`).
fn resolve_id(field: &str, id: i64) -> Result<i32, ToolFailure> {
    i32::try_from(id)
        .ok()
        .filter(|id| *id >= 1)
        .ok_or_else(|| ToolFailure::new(format!("{field} must be a positive integer")))
}

/// Paper length in whole millimetres, rounded up (8 dots a millimetre at 203 dpi).
fn length_mm(rows: usize) -> u32 {
    u32::try_from(rows.div_ceil(8)).unwrap_or(u32::MAX)
}

pub async fn list(
    ctx: &ToolContext<'_>,
    _input: ListPrintersInput,
) -> Result<ListPrintersOutput, ToolFailure> {
    check_enabled(ctx)?;
    let now = Utc::now();
    let mut printers = Vec::new();
    for printer in
        devices::list_for_user(&ctx.state.db, DeviceKind::Printer, ctx.principal.user.id).await?
    {
        let queued_jobs = queue::queued_count(&ctx.state.db, printer.id).await?;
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
