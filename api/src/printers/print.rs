//! Printing a catalog card — the one core behind every door: the SPA's print dialog (and its
//! preview), `POST /api/printers/{id}/print` for API keys and OAuth apps, and the MCP
//! `print_card` tool — and a slip ([`super::slips`]: a tabletop helper or a custom token, which
//! may carry a catalog card's art; `POST /api/printers/{id}/slips` and its preview), through the
//! same renderer. The server renders the card ([`super::render`]) and queues the raster
//! through the same queue engine a raw upload uses ([`super::jobs::enqueue`]: the same
//! 20-job cap, TTL and long-poll wake).
//!
//! The order holds no DB connection across slow work: the ownership check and the card
//! lookup are single short queries; the art comes through the image cache (no DB); the render
//! runs on the blocking pool under [`RENDER_LIMIT`]; only then is the job inserted.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use chrono::{DateTime, Utc};
use tokio::sync::Semaphore;

use super::{
    MAX_QUEUED_JOBS_PER_PRINTER,
    art_memo::{CROPS, CropKey},
    jobs::{self, Cancel, Enqueue, JobRow, NewJob},
    render::{
        self, RenderedPrint,
        art::ArtImage,
        content::{ArtSource, card_print_plan},
        layout::TooLong,
    },
    slips::{SlipArt, SlipSpec, art_footer},
};
use crate::{
    catalog::images::CachedImage,
    devices::DeviceKind,
    entities::card,
    error::AppError,
    handlers::{
        catalog::{
            CardFaceImage, artist_stats::printed_art_credit, card_art_crop, card_art_image,
            fetch_card_face_image,
        },
        shared::{load_card, require_game},
    },
    state::AppState,
};

/// Most copies of one job.
pub const MAX_COPIES: i32 = 10;
/// Longest external card id accepted.
pub const MAX_CARD_ID_CHARS: usize = 64;

/// At most this many renders at once in the process (each is a few milliseconds of CPU and
/// a few MB of scratch; the per-user Import class bounds how often one account asks).
static RENDER_LIMIT: Semaphore = Semaphore::const_new(4);

/// Renders kept for reuse — a preview followed by its print renders once. Keyed on the card
/// row's identity and `updated_at` (a re-synced card renders afresh) and
/// [`render::RENDER_VERSION`]. Only complete renders (every art crop present) are kept, so a
/// transient art failure is retried on the next call. Tiny and cleared wholesale when full.
static MEMO: LazyLock<Mutex<HashMap<MemoKey, Arc<RenderedPrint>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
const MEMO_CAPACITY: usize = 64;

type MemoKey = (String, String, DateTime<Utc>, u32);

pub fn printer_not_found() -> AppError {
    AppError::NotFound("printer not found".to_string())
}

/// The most jobs [`jobs_for`] lists.
pub(crate) const MAX_LISTED_JOBS: u64 = 50;

/// `copies` 1..=[`MAX_COPIES`], defaulting to 1 (`422` otherwise).
pub fn check_copies(copies: Option<i32>) -> Result<i32, AppError> {
    let copies = copies.unwrap_or(1);
    if !(1..=MAX_COPIES).contains(&copies) {
        return Err(AppError::Validation(format!(
            "copies must be between 1 and {MAX_COPIES}"
        )));
    }
    Ok(copies)
}

/// `id` trimmed, when it is a plausible external card id: 1–[`MAX_CARD_ID_CHARS`] characters
/// (`422` naming `field` otherwise).
pub fn check_card_id<'a>(field: &str, id: &'a str) -> Result<&'a str, AppError> {
    let id = id.trim();
    if id.is_empty() || id.chars().count() > MAX_CARD_ID_CHARS {
        return Err(AppError::Validation(format!(
            "{field} must be 1 to {MAX_CARD_ID_CHARS} characters"
        )));
    }
    Ok(id)
}

/// Queue a validated job on the caller's printer and wake its long poll. `404` for a
/// foreign/unknown printer, `422` for a full queue.
pub async fn queue(
    state: &AppState,
    printer_id: i32,
    user_id: i32,
    job: NewJob,
) -> Result<JobRow, AppError> {
    let outcome = jobs::enqueue(&state.db, printer_id, user_id, job).await?;
    queued(state, printer_id, outcome)
}

/// What an enqueue came to, once its transaction is over: the job, its printer's long poll
/// woken, or the refusal in the words every door uses.
pub(crate) fn queued(
    state: &AppState,
    printer_id: i32,
    outcome: Enqueue,
) -> Result<JobRow, AppError> {
    match outcome {
        Enqueue::Queued(row) => {
            state.device_signals.wake(printer_id);
            Ok(row)
        }
        Enqueue::NotFound => Err(printer_not_found()),
        Enqueue::QueueFull => Err(AppError::Validation(format!(
            "this printer already has {MAX_QUEUED_JOBS_PER_PRINTER} jobs waiting; wait for \
             them to print or cancel some"
        ))),
    }
}

/// `404` unless `printer_id` is one of `user_id`'s printers.
pub async fn require_printer(
    state: &AppState,
    printer_id: i32,
    user_id: i32,
) -> Result<crate::entities::paired_device::Model, AppError> {
    crate::devices::store::find_for_user(&state.db, DeviceKind::Printer, printer_id, user_id)
        .await?
        .ok_or_else(printer_not_found)
}

/// Run CPU-bound render work on the blocking pool, bounded by [`RENDER_LIMIT`] — the one
/// process-wide render budget, shared with the card displays (`crate::card_displays::raster`).
///
/// The permit moves into the blocking closure, so it is held exactly as long as the render
/// runs: a request dropped mid-render (a client hang-up) can't release it early while the
/// blocking task keeps going, which would let more than the cap run at once.
pub(crate) async fn on_render_pool<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, AppError> {
    let permit = RENDER_LIMIT
        .acquire()
        .await
        .map_err(|_| AppError::Internal("render limiter closed".to_string()))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|err| AppError::Internal(format!("render task failed: {err}")))
}

fn too_long(TooLong(rows): TooLong) -> AppError {
    AppError::Validation(format!(
        "this card is too long to print on one strip ({rows} rows at the smallest text size; \
         the printer takes at most {})",
        super::raster::MAX_HEIGHT_DOTS
    ))
}

/// The art of `card`, one crop per slot, through the lazy image cache (no DB connection held).
/// `None` where it could not be had.
async fn fetch_art(
    state: &AppState,
    game: &str,
    card: &card::Model,
    slots: &[ArtSource],
) -> Vec<Option<CachedImage>> {
    let mut crops = Vec::with_capacity(slots.len());
    for slot in slots {
        crops.push(card_art_crop(state, game, card, slot.face).await);
    }
    crops
}

/// Decode fetched crops (`None` for one that doesn't). CPU work: call it on the render pool.
fn decode_art(crops: Vec<Option<CachedImage>>) -> Vec<Option<ArtImage>> {
    crops
        .into_iter()
        .map(|crop| crop.and_then(|crop| ArtImage::decode(&crop.bytes)))
        .collect()
}

/// A card rendered for printing.
pub struct CardRender {
    pub card: card::Model,
    pub title: String,
    pub print: Arc<RenderedPrint>,
}

impl CardRender {
    /// The job that prints it, `copies` times.
    pub(crate) fn job(&self, copies: i32) -> NewJob {
        NewJob {
            title: self.title.clone(),
            card_id: Some(self.card.external_id.clone()),
            copies,
            height: i32::try_from(self.print.height).unwrap_or(i32::MAX),
            raster: self.print.raster.clone(),
        }
    }
}

/// Render `card_id` of `game` exactly as it would print: `404` for an unknown game or card,
/// `422` for a malformed id or a card too long for one strip.
pub async fn render_card_for(
    state: &AppState,
    game: &str,
    card_id: &str,
) -> Result<CardRender, AppError> {
    require_game(game)?;
    let card_id = check_card_id("card_id", card_id)?;
    let card = load_card(state, game, card_id).await?;
    let plan = card_print_plan(&card);
    let title = plan.title.clone();
    let key: MemoKey = (
        game.to_string(),
        card.external_id.clone(),
        card.updated_at,
        render::RENDER_VERSION,
    );
    if let Some(print) = MEMO.lock().ok().and_then(|memo| memo.get(&key).cloned()) {
        return Ok(CardRender { card, title, print });
    }
    let crops = fetch_art(state, game, &card, &plan.art).await;
    let print = on_render_pool(move || render::render_card(&plan, &decode_art(crops)))
        .await?
        .map_err(too_long)?;
    let print = Arc::new(print);
    if print.missing_art == 0
        && let Ok(mut memo) = MEMO.lock()
    {
        if memo.len() >= MEMO_CAPACITY {
            memo.clear();
        }
        memo.insert(key, print.clone());
    }
    Ok(CardRender { card, title, print })
}

/// A queued card print.
pub struct PrintedCard {
    pub job: JobRow,
    pub card: card::Model,
    pub print: Arc<RenderedPrint>,
}

/// Print `card_id` of `game` on `printer_id`, `copies` times: the one core every door calls.
/// The printer is checked first (a foreign printer is `404` before any rendering), then the
/// card is rendered and queued.
pub async fn print_card_for(
    state: &AppState,
    user_id: i32,
    printer_id: i32,
    game: &str,
    card_id: &str,
    copies: Option<i32>,
) -> Result<PrintedCard, AppError> {
    let copies = check_copies(copies)?;
    require_printer(state, printer_id, user_id).await?;
    let render = render_card_for(state, game, card_id).await?;
    let job = queue(state, printer_id, user_id, render.job(copies)).await?;
    let CardRender { card, print, .. } = render;
    Ok(PrintedCard { job, card, print })
}

fn slip_too_long(TooLong(rows): TooLong, with_art: bool) -> AppError {
    AppError::Validation(format!(
        "this slip is too long to print on one strip ({rows} rows at the smallest text size; \
         the printer takes at most {}); shorten its text{}",
        super::raster::MAX_HEIGHT_DOTS,
        if with_art {
            " or leave out the art"
        } else {
            ""
        }
    ))
}

/// The art a slip prints: whose, and where its crop comes from. Not fetched yet.
pub(crate) struct SlipArtwork {
    pub game: String,
    pub card: card::Model,
    pub image: CardFaceImage,
}

impl SlipArtwork {
    /// Which card and printing this is, for a person: `Beast M11 #174`.
    fn label(&self) -> ArtLabel {
        ArtLabel {
            card: self.card.name.clone(),
            printing: format!(
                "{} #{}",
                self.card.set_code.to_uppercase(),
                self.card.collector_number
            ),
        }
    }

    /// The printed footer: the crop is one picture, so only who painted that one.
    fn footer(&self) -> String {
        art_footer(printed_art_credit(
            self.card.layout.as_deref(),
            self.card.artist.as_deref(),
            self.card.artist_ids.as_deref(),
        ))
    }
}

/// The card and printing a slip's art comes from, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtLabel {
    pub card: String,
    /// `M11 #174`: what tells one printing of the card from the next.
    pub printing: String,
}

/// The art a slip asks for: `404` for an unknown game or card (the card print's own answer),
/// `422` for a card that has no image to print — the art was asked for, so its absence is told
/// rather than printed around.
async fn slip_artwork(state: &AppState, art: &SlipArt) -> Result<SlipArtwork, AppError> {
    require_game(&art.game)?;
    let card = load_card(state, &art.game, &art.card_id).await?;
    let Some(image) = card_art_image(&card) else {
        return Err(AppError::Validation(format!(
            "{} ({} #{}) has no art to print; choose another card or printing",
            card.name,
            card.set_code.to_uppercase(),
            card.collector_number
        )));
    };
    Ok(SlipArtwork {
        game: art.game.clone(),
        card,
        image,
    })
}

/// An encoded crop, and whether it is worth keeping: not one already kept, nor a stale copy.
struct SlipCrop {
    bytes: Arc<Vec<u8>>,
    keep: bool,
}

/// The crop of `art`, from the memo or else the image cache (no DB connection held). `None`
/// when it can't be had right now.
async fn slip_crop(state: &AppState, art: &SlipArtwork, key: &CropKey) -> Option<SlipCrop> {
    if let Some(bytes) = CROPS.get(key) {
        return Some(SlipCrop { bytes, keep: false });
    }
    let image = fetch_card_face_image(state, &art.game, &art.image)
        .await
        .ok()?;
    Some(SlipCrop {
        bytes: Arc::new(image.bytes),
        keep: !image.stale,
    })
}

/// A slip rendered for printing.
pub struct SlipRender {
    pub title: String,
    pub print: RenderedPrint,
    /// Whose art was asked for (printed or not: `print.missing_art`).
    pub art: Option<ArtLabel>,
}

impl SlipRender {
    /// The job that prints it, `copies` times.
    pub(crate) fn job(&self, copies: i32) -> NewJob {
        NewJob {
            title: self.title.clone(),
            card_id: None,
            copies,
            height: i32::try_from(self.print.height).unwrap_or(i32::MAX),
            raster: self.print.raster.clone(),
        }
    }
}

/// Render a validated slip exactly as it would print, through the one renderer on the blocking
/// pool. Without art it touches no DB and fetches nothing. A custom token's art is its card's
/// crop, looked up ([`slip_artwork`]: `404` / `422`) and then fetched; one that can't be fetched
/// or decoded right now prints text-only, counted in `missing_art` and not credited. `422` for a
/// slip too long for one strip (never truncated). The render isn't memoised (milliseconds of
/// CPU); a crop that decoded and is current is ([`super::art_memo`]), so previewing a token as
/// it is typed asks the image cache — which may be the provider itself — for it once.
pub async fn render_slip_for(state: &AppState, spec: &SlipSpec) -> Result<SlipRender, AppError> {
    let art = match spec.art() {
        None => None,
        Some(art) => Some(slip_artwork(state, art).await?),
    };
    render_slip(state, spec, art).await
}

/// [`render_slip_for`] once the art's card is known.
pub(crate) async fn render_slip(
    state: &AppState,
    spec: &SlipSpec,
    art: Option<SlipArtwork>,
) -> Result<SlipRender, AppError> {
    let mut plan = spec.plan();
    let title = plan.title.clone();
    let label = art.as_ref().map(SlipArtwork::label);
    let artwork = match art {
        None => None,
        Some(art) => {
            let key = CropKey {
                game: art.game.clone(),
                cache_key: art.image.cache_key().to_string(),
                source_url: art.image.source_url().to_string(),
            };
            Some((slip_crop(state, &art, &key).await, key, art.footer()))
        }
    };
    let with_art = artwork.is_some();
    let print = on_render_pool(move || {
        let mut slots = Vec::new();
        if let Some((crop, key, footer)) = artwork {
            let decoded = crop.and_then(|crop| {
                let decoded = ArtImage::decode(&crop.bytes)?;
                if crop.keep {
                    CROPS.put(key, crop.bytes);
                }
                Some(decoded)
            });
            if decoded.is_some() {
                plan.footer = footer;
            }
            slots.push(decoded);
        }
        render::render_card(&plan, &slots)
    })
    .await?
    .map_err(|too_long| slip_too_long(too_long, with_art))?;
    Ok(SlipRender {
        title,
        print,
        art: label,
    })
}

/// Print a validated slip on `printer_id`, `copies` times. The body's shape (`copies`, and
/// the slip itself, validated by the caller) is checked first, then the printer (a foreign
/// printer is `404` before any rendering), then the art's card, then the slip is rendered and
/// queued (`card_id: None`, whatever art it borrows: it is not a print of that card).
pub async fn print_slip_for(
    state: &AppState,
    user_id: i32,
    printer_id: i32,
    spec: &SlipSpec,
    copies: Option<i32>,
) -> Result<(JobRow, RenderedPrint), AppError> {
    let copies = check_copies(copies)?;
    require_printer(state, printer_id, user_id).await?;
    let render = render_slip_for(state, spec).await?;
    let job = queue(state, printer_id, user_id, render.job(copies)).await?;
    Ok((job, render.print))
}

/// Queue the calibration test print on `printer_id`.
pub async fn test_print_for(
    state: &AppState,
    user_id: i32,
    printer_id: i32,
) -> Result<JobRow, AppError> {
    let printer = require_printer(state, printer_id, user_id).await?;
    let when = Utc::now().format("%Y-%m-%d %H:%M UTC").to_string();
    let name = printer.name.clone();
    let print = on_render_pool(move || render::test_print::render_test_print(&name, &when)).await?;
    let job = NewJob {
        title: "Test print".to_string(),
        card_id: None,
        copies: 1,
        height: i32::try_from(print.height).unwrap_or(i32::MAX),
        raster: print.raster,
    };
    queue(state, printer_id, user_id, job).await
}

/// The printer's most recent jobs ([`MAX_LISTED_JOBS`], newest first, never a raster): the core
/// of the REST job list and the MCP `list_print_jobs`. `404` for a foreign/unknown printer.
pub(crate) async fn jobs_for(
    state: &AppState,
    user_id: i32,
    printer_id: i32,
) -> Result<Vec<JobRow>, AppError> {
    require_printer(state, printer_id, user_id).await?;
    jobs::list(&state.db, printer_id, MAX_LISTED_JOBS).await
}

/// Cancel a job still waiting in the queue: the core of the REST cancel and the MCP
/// `cancel_print_job`. One `404` for a foreign or unknown printer or job; `409` for a job the
/// printer already claimed, or one that finished, was canceled or expired.
pub(crate) async fn cancel_job_for(
    state: &AppState,
    user_id: i32,
    printer_id: i32,
    job_id: i32,
) -> Result<(), AppError> {
    match jobs::cancel(&state.db, printer_id, user_id, job_id).await? {
        Cancel::Canceled => Ok(()),
        Cancel::NotFound => Err(AppError::NotFound("job not found".to_string())),
        Cancel::NotQueued => Err(AppError::Conflict(
            "this job is no longer waiting in the queue".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_default_to_one_and_are_bounded() {
        assert_eq!(check_copies(None).ok(), Some(1));
        assert_eq!(check_copies(Some(10)).ok(), Some(10));
        assert!(check_copies(Some(0)).is_err());
        assert!(check_copies(Some(11)).is_err());
    }

    /// A request dropped mid-render must not hand its permit back while the blocking render
    /// still runs — the permit lives in the blocking closure, not the async future.
    #[tokio::test]
    async fn a_dropped_request_keeps_its_permit_until_the_render_ends() {
        let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
        let (finish_tx, finish_rx) = std::sync::mpsc::channel::<()>();
        let request = tokio::spawn(on_render_pool(move || {
            started_tx.send(()).ok();
            finish_rx.recv().ok();
        }));
        tokio::task::spawn_blocking(move || started_rx.recv())
            .await
            .expect("join")
            .expect("the render started");
        // The client hangs up: the request future is dropped while the render still runs.
        request.abort();
        let _ = request.await;
        // Other tests may hold permits too; this render's own must still be one of them.
        assert!(RENDER_LIMIT.available_permits() < 4);
        finish_tx.send(()).ok();
    }
}
