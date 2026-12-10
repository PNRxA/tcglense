//! `import_collection` / `get_import_job`: a one-off import into the user's card collection,
//! from pasted content (the REST paste/upload body, `collection::file_import_for`, which runs
//! inline and answers the import summary) or from a provider link (the REST link import's
//! body, `collection::start_import_for`, which enqueues a background job and answers its id —
//! `get_import_job` reads it, through `collection::import_job_for`).
//!
//! Every rule is the pipeline's own: the sniff order (Mythic Tools → ManaBox → Archidekt →
//! Moxfield CSV → a plain card list, last), the `text_list` line grammar, a nameless line
//! resolving to the newest non-★ printing, a replace that matches nothing refused, Moxfield's
//! link import off (its 422 message passes through) — nothing is re-implemented here.
//!
//! `import_collection` is a write (refused by `server.rs`'s dispatch for a read-only
//! credential) and destructive: `replace` deletes every holding the import does not hold. It
//! charges the REST import routes' `Import` class ([`rate::COLLECTION_IMPORT`]) after the
//! argument-shape checks, before any DB work. `get_import_job` is a read on General (the REST
//! job poll's class).
//!
//! With `preview: true` ([`preview`]) pasted content runs the same pipeline stopped before
//! its plan is applied (`collection::file_import_preview_for` — the existing-star fold the
//! plan is computed against runs in a transaction of the engine's own, rolled back) and answers the import summary
//! the real call would, marked `preview: true`, with nothing written and no analytics bump;
//! it still charges the `Import` class. A link import runs in a background job, so it has no
//! preview: `preview: true` with a `url` is refused with the shape checks, before any charge,
//! job or provider fetch.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::collection_import::{ImportSummary, ReconcileMode};
use crate::handlers::collection::{
    ImportJobResponse, ImportRequest, file_import_for, file_import_preview_for, import_job_for,
    start_import_for,
};

use super::super::{
    ToolContext, ToolFailure, check_len, input_schema, preview, rate, read_only, resolve_game,
    trimmed, write_open_world,
};
use super::{COLLECTION_IMPORT_CONFIRMATION, sample_truncated};

pub const IMPORT_NAME: &str = "import_collection";
pub const JOB_NAME: &str = "get_import_job";
/// Longest `url`, in characters (after trimming).
pub const MAX_URL_CHARS: usize = 500;
/// Longest `provider`, in characters (after trimming).
pub const MAX_PROVIDER_CHARS: usize = 50;
/// The REST paste route's "nothing was sent" message, for the tool's pasted content.
const EMPTY_CONTENT: &str = "paste your collection first";

/// How an import is applied to the collection — the REST import's reconcile modes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum ImportMode {
    /// Add the imported counts on top of what the user already owns (the default).
    #[default]
    Merge,
    /// Set each imported card to the imported counts; cards not in the import are left as
    /// they are.
    Overwrite,
    /// Make the collection exactly the import: set the imported cards and DELETE every owned
    /// card the import does not contain.
    Replace,
}

impl ImportMode {
    /// The REST mode value (`?mode=` / the link import body's `mode`).
    fn as_str(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Overwrite => "overwrite",
            Self::Replace => "replace",
        }
    }

    fn reconcile(self) -> ReconcileMode {
        match self {
            Self::Merge => ReconcileMode::Merge,
            Self::Overwrite => ReconcileMode::Overwrite,
            Self::Replace => ReconcileMode::Replace,
        }
    }
}

impl From<ReconcileMode> for ImportMode {
    fn from(mode: ReconcileMode) -> Self {
        match mode {
            ReconcileMode::Merge => Self::Merge,
            ReconcileMode::Overwrite => Self::Overwrite,
            ReconcileMode::Replace => Self::Replace,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ImportCollectionInput {
    /// The pasted collection: a card list, one card per line ("2 Sol Ring (C21) 263", foil
    /// copies tagged "*F*", or just "4 Lightning Bolt"), or the whole text of a ManaBox,
    /// Mythic Tools, Archidekt or Moxfield collection CSV export. The format is detected.
    /// Give exactly one of `content` and `url`.
    #[serde(default)]
    #[schemars(with = "String")]
    pub content: Option<String>,
    /// A public collection link (or id) at the `provider`, e.g.
    /// "https://archidekt.com/collection/v2/12345". Give exactly one of `content` and `url`.
    #[schemars(length(max = 500))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub url: Option<String>,
    /// With `url` only: whose link it is — "archidekt" (Moxfield links cannot be imported;
    /// paste its CSV export as `content` instead).
    #[schemars(length(max = 50))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub provider: Option<String>,
    /// How the import is applied: "merge" (default — adds on top), "overwrite" (sets the
    /// imported cards' counts) or "replace" (the collection becomes exactly the import:
    /// everything else is deleted).
    #[serde(default)]
    #[schemars(with = "ImportMode")]
    pub mode: Option<ImportMode>,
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
pub struct GetImportJobInput {
    /// The `job_id` import_collection returned for a link import.
    #[schemars(range(min = 1))]
    pub job_id: u64,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// What an import did — the REST import summary, named for an assistant.
#[derive(Debug, Serialize)]
pub struct ImportOutcome {
    /// How it was applied.
    pub mode: ImportMode,
    /// The format the source was read as ("archidekt", "moxfield", "manabox" or
    /// "mythictools" — a plain card list reads as "mythictools").
    pub read_as: &'static str,
    /// Card rows in the source, before rows of the same card were added together.
    pub total_rows: usize,
    /// Distinct cards (printings) in the source.
    pub distinct_cards: usize,
    /// Distinct cards that matched the catalog and were applied.
    pub matched_cards: usize,
    /// Distinct cards that matched nothing in the catalog and were skipped.
    pub unmatched_cards: usize,
    /// Up to 20 of the skipped cards, as the source named them ("Name (set #number)" or a
    /// card id).
    pub unmatched_sample: Vec<String>,
    /// Whether more cards were skipped than `unmatched_sample` lists.
    pub unmatched_sample_truncated: bool,
    /// Regular copies the import applied across the matched cards.
    pub regular_copies: i64,
    /// Foil copies the import applied across the matched cards.
    pub foil_copies: i64,
    /// Cards deleted from the collection because the import did not hold them (only ever
    /// non-zero in replace mode).
    pub removed_cards: usize,
}

impl From<ImportSummary> for ImportOutcome {
    fn from(summary: ImportSummary) -> Self {
        Self {
            mode: summary.mode.into(),
            read_as: summary.provider,
            total_rows: summary.total_rows,
            distinct_cards: summary.distinct_cards,
            matched_cards: summary.matched_cards,
            unmatched_cards: summary.unmatched_cards,
            unmatched_sample_truncated: sample_truncated(
                summary.unmatched_cards,
                &summary.unmatched_sample,
            ),
            unmatched_sample: summary.unmatched_sample,
            regular_copies: summary.regular_copies,
            foil_copies: summary.foil_copies,
            removed_cards: summary.removed_cards,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ImportCollectionOutput {
    /// "content" (imported now) or "url" (queued in the background).
    pub source: &'static str,
    pub mode: ImportMode,
    /// "complete" for pasted content; "queued" for a link — poll get_import_job.
    pub status: &'static str,
    /// A link import's job, for get_import_job.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_id: Option<u64>,
    /// What a pasted import did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<ImportOutcome>,
    /// What to do next.
    pub note: &'static str,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

#[derive(Debug, Serialize)]
pub struct ImportJobOutput {
    pub job_id: u64,
    /// "queued" | "running" | "complete" | "error".
    pub status: &'static str,
    /// While running: provider rows fetched so far, and the total once the provider says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<JobProgress>,
    /// When complete: what the import did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<ImportOutcome>,
    /// When the job failed: why (nothing more is applied).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub note: &'static str,
}

#[derive(Debug, Serialize)]
pub struct JobProgress {
    pub fetched_rows: u32,
    pub total_rows: Option<u32>,
}

impl From<ImportJobResponse> for ImportJobOutput {
    fn from(job: ImportJobResponse) -> Self {
        let note = match job.status {
            "queued" | "running" => JOB_PENDING_NOTE,
            _ => JOB_DONE_NOTE,
        };
        Self {
            job_id: job.job_id,
            status: job.status,
            progress: job.progress.map(|progress| JobProgress {
                fetched_rows: progress.fetched,
                total_rows: progress.total,
            }),
            result: job.summary.map(ImportOutcome::from),
            error: job.error,
            note,
        }
    }
}

const CONTENT_NOTE: &str = "The import is done: report the counts, and the unmatched cards \
     if any (they were skipped).";
const PREVIEW_NOTE: &str = "A preview: nothing was imported. Show the user these counts — \
     for replace, that removed_cards cards would be deleted from the collection — and the \
     unmatched cards if any (they would be skipped); only with their explicit confirmation, \
     call again without preview.";
/// The refusal of `preview: true` beside a `url`.
const NO_LINK_PREVIEW: &str = "preview is not available for a link import: it runs in the \
     background. Show the user the link and the mode instead, or paste the collection's \
     export as content to preview it.";
const QUEUED_NOTE: &str = "The import runs in the background (imports queue one at a time and \
     a large collection takes minutes): call get_import_job with this job_id until its status \
     is complete or error, then report the result.";
const JOB_PENDING_NOTE: &str = "Still in progress: call get_import_job again in a little while.";
const JOB_DONE_NOTE: &str = "Finished: report the result (or the error) to the user. A \
     finished job is kept for 15 minutes.";

pub fn import_tool() -> Tool {
    Tool::new(
        IMPORT_NAME,
        format!(
            "Import cards into the user's card collection — a one-off import (nothing is \
             remembered or synced afterwards) from exactly one of: `content`, a pasted card \
             list (one card per line, e.g. \"2 Sol Ring (C21) 263\", \"1 Sol Ring (C21) 263 \
             *F*\" for foil, or \"4 Lightning Bolt\", which takes the newest printing) or the \
             whole text of a ManaBox, Mythic Tools, Archidekt or Moxfield collection CSV \
             export (detected from its header); or `url`, a public collection link with its \
             `provider` (\"archidekt\"; Moxfield links are disabled — paste its CSV export \
             instead; ManaBox and Mythic Tools have no links). The whole request is capped \
             at 256 KiB, so split a longer paste into several merge calls. `mode`: \"merge\" \
             (default) adds the imported counts on top of what the user owns; \"overwrite\" \
             sets each imported card to the imported counts and leaves other cards alone; \
             \"replace\" makes the collection exactly the import — every owned card not in \
             it is DELETED (refused when nothing in the import matches the catalog, so the \
             collection is never wiped). A card naming a printing that is not in the catalog \
             is skipped, never swapped for another printing. Pasted content is imported now \
             and the answer has the counts (matched, skipped with a sample of up to 20, \
             copies, removed); a link is queued in the background and answers a job_id for \
             get_import_job. `preview: true` (pasted content only — a link cannot be \
             previewed) answers the same counts without importing anything. Never touches \
             the wish list or decks. {} {COLLECTION_IMPORT_CONFIRMATION}",
            rate::COLLECTION_IMPORT.sentence()
        ),
        input_schema::<ImportCollectionInput>(),
    )
    .with_title("Import collection")
    .with_annotations(write_open_world("Import collection", true))
}

pub fn job_tool() -> Tool {
    Tool::new(
        JOB_NAME,
        "Read a collection link import started by import_collection: its status (\"queued\" \
         while it waits its turn, \"running\" with the rows fetched so far, \"complete\" with \
         what it did — counts, skipped cards with a sample of up to 20, copies, removed — or \
         \"error\" with why). Only the user's own jobs; a finished job is kept for 15 minutes, \
         and an unknown or expired job_id is \"import job not found\".",
        input_schema::<GetImportJobInput>(),
    )
    .with_title("Get import job")
    .with_annotations(read_only("Get import job"))
}

/// What a valid call imports from, after the argument-shape checks (no DB work).
#[derive(Debug, PartialEq, Eq)]
enum Source<'a> {
    Content(&'a str),
    Url { url: &'a str, provider: &'a str },
}

fn source(input: &ImportCollectionInput) -> Result<Source<'_>, ToolFailure> {
    let provider = trimmed(input.provider.as_deref());
    // Content is passed on as given (a CSV's leading/trailing whitespace is harmless, and a
    // blank paste is the REST route's own "nothing pasted").
    let content = input
        .content
        .as_deref()
        .filter(|content| !content.trim().is_empty());
    match (content, trimmed(input.url.as_deref())) {
        (Some(_), Some(_)) | (None, None) => Err(ToolFailure::new(
            "give exactly one of content (a pasted card list or CSV export) or url (a \
             collection link, with its provider)",
        )),
        (Some(content), None) => {
            if provider.is_some() {
                return Err(ToolFailure::new(
                    "provider goes with url only: pasted content's format is detected",
                ));
            }
            Ok(Source::Content(content))
        }
        (None, Some(url)) => {
            check_len("url", url, MAX_URL_CHARS)?;
            let provider = provider
                .ok_or_else(|| ToolFailure::new("a url needs its provider (\"archidekt\")"))?;
            check_len("provider", provider, MAX_PROVIDER_CHARS)?;
            Ok(Source::Url { url, provider })
        }
    }
}

pub async fn import(
    ctx: &ToolContext<'_>,
    input: ImportCollectionInput,
) -> Result<ImportCollectionOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let source = source(&input)?;
    let mode = input.mode.unwrap_or_default();
    let user_id = ctx.principal.user.id;
    let is_preview = preview::requested(input.preview);
    // A link import is a background job: there is no plan to show before it runs. Refused
    // with the shape checks — nothing charged, queued or fetched.
    if is_preview && matches!(source, Source::Url { .. }) {
        return Err(ToolFailure::new(NO_LINK_PREVIEW));
    }

    // The `Import` charge — REST's by-path classification of every import route, restated:
    // after the shape checks, before the cores read or write anything.
    rate::COLLECTION_IMPORT.charge(ctx, IMPORT_NAME).await?;

    match source {
        Source::Content(content) => {
            let (mode_str, bytes) = (Some(mode.as_str()), content.as_bytes());
            let summary = if is_preview {
                file_import_preview_for(ctx.state, user_id, &game, mode_str, bytes, EMPTY_CONTENT)
                    .await?
            } else {
                file_import_for(ctx.state, user_id, &game, mode_str, bytes, EMPTY_CONTENT).await?
            };
            Ok(ImportCollectionOutput {
                source: "content",
                mode,
                status: "complete",
                job_id: None,
                result: Some(summary.into()),
                note: if is_preview {
                    PREVIEW_NOTE
                } else {
                    CONTENT_NOTE
                },
                preview: is_preview,
            })
        }
        Source::Url { url, provider } => {
            let job_id = start_import_for(
                ctx.state,
                user_id,
                game,
                ImportRequest {
                    provider: provider.to_string(),
                    source: url.to_string(),
                    mode: mode.reconcile(),
                },
            )?;
            Ok(ImportCollectionOutput {
                source: "url",
                mode,
                status: "queued",
                job_id: Some(job_id),
                result: None,
                note: QUEUED_NOTE,
                preview: false,
            })
        }
    }
}

pub async fn job(
    ctx: &ToolContext<'_>,
    input: GetImportJobInput,
) -> Result<ImportJobOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    // Someone else's job and an unknown id are the core's one "import job not found".
    Ok(import_job_for(ctx.state, ctx.principal.user.id, &game, input.job_id)?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(
        content: Option<&str>,
        url: Option<&str>,
        provider: Option<&str>,
    ) -> ImportCollectionInput {
        ImportCollectionInput {
            content: content.map(str::to_string),
            url: url.map(str::to_string),
            provider: provider.map(str::to_string),
            mode: None,
            game: None,
            preview: None,
        }
    }

    #[test]
    fn exactly_one_source_with_its_provider() {
        assert_eq!(
            source(&input(Some("1 Sol Ring"), None, None)).ok(),
            Some(Source::Content("1 Sol Ring"))
        );
        assert_eq!(
            source(&input(None, Some(" https://a/1 "), Some(" archidekt "))).ok(),
            Some(Source::Url {
                url: "https://a/1",
                provider: "archidekt"
            })
        );
        // A blank content beside a url is absent, so the call is the url.
        assert!(source(&input(Some("  \n"), Some("x"), Some("archidekt"))).is_ok());
        for bad in [
            input(None, None, None),
            input(Some("  "), None, None),
            input(Some("1 Sol Ring"), Some("x"), Some("archidekt")),
            input(Some("1 Sol Ring"), None, Some("archidekt")),
            input(None, Some("x"), None),
            input(
                None,
                Some(&"u".repeat(MAX_URL_CHARS + 1)),
                Some("archidekt"),
            ),
            input(None, Some("x"), Some(&"p".repeat(MAX_PROVIDER_CHARS + 1))),
        ] {
            assert!(source(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn modes_default_to_merge_and_map_onto_the_rest_modes() {
        assert_eq!(ImportMode::default(), ImportMode::Merge);
        for mode in [
            ImportMode::Merge,
            ImportMode::Overwrite,
            ImportMode::Replace,
        ] {
            assert_eq!(ImportMode::from(mode.reconcile()), mode);
            let json = serde_json::to_value(mode).expect("serialises");
            assert_eq!(json, mode.as_str());
        }
    }

    #[test]
    fn the_outcome_says_when_the_unmatched_sample_is_partial() {
        let summary = ImportSummary {
            provider: "mythictools",
            mode: ReconcileMode::Replace,
            total_rows: 30,
            distinct_cards: 25,
            matched_cards: 3,
            unmatched_cards: 22,
            unmatched_sample: vec!["x".to_string(); 20],
            regular_copies: 3,
            foil_copies: 0,
            removed_cards: 4,
        };
        let outcome = ImportOutcome::from(summary);
        assert!(outcome.unmatched_sample_truncated);
        assert_eq!(outcome.mode, ImportMode::Replace);
        assert_eq!(outcome.removed_cards, 4);
    }
}
