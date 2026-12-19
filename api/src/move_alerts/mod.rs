//! **Big-move alerts** — "tell me when a card I own moves by at least X% over a window".
//!
//! A collection-wide, opt-in subscription on the user's `alert_channels` row
//! (`collection_move_{enabled,percent,window_days,min_price,direction}`, vocabulary in
//! [`settings`]), delivered over the same Discord / Telegram / optional-email fan-out every
//! evaluator shares ([`crate::notifications::deliver_to_user_outcome`]) and latched in its own
//! ledger, `price_move_notifications` ([`ledger`]). Singles in the **collection** only — never
//! the wish list (not owned) or sealed products.
//!
//! **What "moved" means.** Per game, `latest` is the newest **completely captured** card-price
//! date (the completed-capture stamp, else the raw newest — the market trends' own
//! `reference_date`) and the baseline the newest capture at or before `latest − window days`
//! (the trends' own seek). A `(card, finish)` moved when it is priced on both dates and
//! `|latest − baseline| / baseline ≥ percent`, in the subscriber's direction, with the higher
//! of the two prices at or above their floor. Pairs are formed through the trends' seam
//! (`handlers::catalog::trends::slices`), so an item released after the baseline and an
//! implausible pair are dropped exactly as the trends drop them. Per copy: a holding's counts
//! only decide which finishes are candidates (`quantity > 0` → regular, `foil_quantity > 0` →
//! foil; etched is a price, never a holding). A folded foil-★ printing is its own card id with
//! its own price history, so the release dates are read over **every** printing, not the
//! listed ones — a held ★ resolves.
//!
//! **Scale.** One shared computation per `(game, window)` — two whole-day slices merged in Rust
//! into the `(card, finish)` pairs that moved at least [`settings::MIN_PERCENT`] (the lowest
//! threshold anyone may pick) — made lazily, only for a window some subscriber uses, and kept
//! across passes until the game's **capture key** changes ([`PassState`]). Subscribers are
//! keyset-paginated by `alert_channels.id` ([`USER_BATCH`] a page); per subscriber the pass
//! reads only the narrow holdings columns, intersects in Rust, then the cooldown rows and the
//! names of the cards a message shows. No per-row subplan, no DB connection held across a send
//! (every read is its own statement; nothing is transactional), and with no subscriber the pass
//! is one empty page read per game.
//!
//! **The capture key** ([`CaptureKey`]) is `latest` **plus** the completed-capture stamp's
//! `finished_at` — never the date alone. The sync tick stamps today's capture complete
//! *before* the provider refresh (from the last-known prices) and re-captures today's rows
//! afterwards, re-stamping the same date; only `finished_at` shows that rewrite. (The price
//! epoch the market-trends memo keys on is in-process and moves only on the replica that ran
//! the sync — this task may run on another.) A changed key clears the cached movers and is a
//! full pass, so a pass that ran in the gap against the stale slice is re-done against the
//! fresh one; the ledger's cooldown (rows are stamped with the capture *date*) keeps anything
//! it already delivered from going out twice.
//!
//! **Incremental passes** ([`PassState`], in-process, owned by the task loop; a restart or a
//! leadership change starts empty = one full pass):
//! - a game whose capture key differs from the one its last *completed* pass evaluated gets a
//!   **full** pass — every subscriber;
//! - otherwise only subscribers whose `alert_channels.updated_at` is at or after the last
//!   completed pass's **start** (a settings change, a channel just configured) **or** who are
//!   in the game's retry set are evaluated — nothing else can change a verdict between two
//!   captures but the holdings, and a holdings change is picked up by the next capture's full
//!   pass;
//! - a pass is **completed** when every read succeeded. A delivery that failed to a user with
//!   a usable channel (`Delivery::Failed`; `NoChannel` is not a failure — configuring one
//!   bumps `updated_at`, which the narrowed pass picks up) doesn't hold the cursor back: that
//!   user goes in the game's retry set (at most [`MAX_RETRY_USERS`]; past it the set is
//!   dropped and the game's next pass is one full pass, logged), re-evaluated by the next
//!   pass, so one permanently broken channel costs one user's reads a tick, never a full
//!   pass. An incomplete pass keeps the old cursor, so the next tick re-runs it; the ledger's
//!   cooldown makes a re-run idempotent for everyone already delivered to.
//!
//! **Delivery is a digest** — one message per subscriber per game per pass ([`fold::digest`]);
//! every mover it covers (those counted as "…and N more" included) is latched **only after** a
//! channel accepted it. **Cooldown:** a `(card, finish)` whose ledger row was measured to a date
//! after `latest − window days` isn't re-notified, whichever way it moves — at most one alert
//! per card and finish per window. Rows measured more than [`PRUNE_AFTER_DAYS`] before the
//! game's `latest` **capture date** are pruned each pass — relative to the capture, never the
//! clock, so a stalled capture can't prune a row its own cooldown still reads.

pub(crate) mod fold;
mod ledger;
pub(crate) mod settings;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{Duration, NaiveDate};
use sea_orm::prelude::DateTimeUtc;
use sea_orm::{
    ColumnTrait, Condition, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};

use crate::catalog::GAMES;
use crate::email::Emailer;
use crate::entities::prelude::{AlertChannel, Card, CollectionItem};
use crate::entities::{alert_channel, card, collection_item};
use crate::error::AppError;
use crate::handlers::catalog::trends::slices::{
    History, ReleaseDays, SliceRow, load_card_releases, load_slice, parse_day, reference_capture,
    snapshot_date,
};
use crate::notifications::{self, Delivery};
use crate::scryfall::format_date;

use fold::{CardLabel, DIGEST_LINES, Holding, Movers};
use settings::MoveSettings;

/// Keyset page size when scanning subscribers (the release evaluator's bound).
const USER_BATCH: u64 = 2_000;

/// Ledger rows measured more than this many days before the game's latest capture date are
/// pruned — twice the longest window, so no row a cooldown could still read is ever dropped
/// (a cooldown reads rows after `latest − window`, and `latest` never moves back).
const PRUNE_AFTER_DAYS: i64 = 2 * settings::MAX_WINDOW_DAYS as i64;

/// The most users a game's retry set holds; past it the set is dropped and the game's next
/// pass is a full one (see the module docs).
#[cfg(not(test))]
const MAX_RETRY_USERS: usize = 1_000;
#[cfg(test)]
const MAX_RETRY_USERS: usize = 3;

/// What a game's movers and completed pass were computed against: the latest completely
/// captured date and the capture stamp's `finished_at`, which a same-day re-capture moves
/// (see the module docs). `finished_at` is `None` when no capture has been stamped (`date` is
/// then the raw newest date).
#[derive(Debug, Clone, PartialEq, Eq)]
struct CaptureKey {
    date: String,
    finished_at: Option<DateTimeUtc>,
}

/// The evaluator's in-process cursor, owned by the task loop across ticks (see the module docs).
#[derive(Debug, Default)]
pub(crate) struct PassState {
    /// The start of the last completed pass: a narrowed pass evaluates subscribers whose
    /// settings changed at or after it. `None` = every game gets a full pass.
    since: Option<DateTimeUtc>,
    games: HashMap<&'static str, GameState>,
}

#[derive(Debug, Default)]
struct GameState {
    /// The capture the last completed pass of this game evaluated every subscriber against.
    completed: Option<CaptureKey>,
    /// The capture [`Self::movers`] were computed against.
    cached: Option<CaptureKey>,
    /// The shared movers map per window (days), for [`Self::cached`].
    movers: HashMap<i32, Arc<Movers>>,
    /// Users whose delivery failed (or whose evaluation errored) in the last pass: the next
    /// narrowed pass evaluates them too. At most [`MAX_RETRY_USERS`].
    retry: HashSet<i32>,
}

/// One pass's lazily read inputs for one game, shared by every window computed in it.
#[derive(Default)]
struct Inputs {
    now: Option<Vec<SliceRow>>,
    releases: Option<ReleaseDays>,
}

/// The evaluator's environment: what delivery needs.
pub(crate) struct Delivering<'a> {
    pub(crate) notify_http: &'a reqwest::Client,
    pub(crate) emailer: &'a Emailer,
    pub(crate) email_globally_enabled: bool,
    pub(crate) public_site_url: &'a str,
}

/// Run one pass over every game. `now` is injected (the pass start and the ledger stamp) so
/// tests are deterministic. Returns whether the pass completed (and advanced the cursor).
pub(crate) async fn evaluate_all(
    db: &DatabaseConnection,
    delivering: &Delivering<'_>,
    state: &mut PassState,
    now: DateTimeUtc,
) -> bool {
    let mut completed = true;
    for game in GAMES {
        completed &= evaluate_game(db, delivering, state, game.id, now).await;
    }
    if completed {
        state.since = Some(now);
    }
    completed
}

/// `date` minus `days`, as a snapshot-date string.
fn days_before(date: &str, days: i32) -> Result<String, AppError> {
    let parsed = NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map_err(|e| AppError::Internal(format!("unparseable snapshot date {date:?}: {e}")))?;
    Ok(format_date(parsed - Duration::days(i64::from(days))))
}

/// The game's current [`CaptureKey`], or `None` with no card price history at all.
async fn capture_key(db: &DatabaseConnection, game: &str) -> Result<Option<CaptureKey>, AppError> {
    Ok(reference_capture(db, game)
        .await?
        .map(|(date, finished_at)| CaptureKey { date, finished_at }))
}

/// One game's pass; `true` when it completed (every read succeeded).
async fn evaluate_game(
    db: &DatabaseConnection,
    delivering: &Delivering<'_>,
    state: &mut PassState,
    game: &'static str,
    now: DateTimeUtc,
) -> bool {
    let key = match capture_key(db, game).await {
        Ok(Some(key)) => key,
        // No card price history at all: nothing can have moved.
        Ok(None) => return true,
        Err(err) => {
            tracing::warn!(error = %err, game, "big-move alerts: failed to read the latest capture");
            return false;
        }
    };
    let latest = key.date.clone();
    // Relative to the capture, never the clock (see the module docs).
    match days_before(&latest, PRUNE_AFTER_DAYS as i32) {
        Ok(cutoff) => {
            if let Err(err) = ledger::prune(db, game, &cutoff).await {
                tracing::warn!(error = %err, game, "failed to prune the big-move ledger");
            }
        }
        Err(err) => tracing::warn!(error = %err, game, "failed to prune the big-move ledger"),
    }
    let since = state.since;
    let game_state = state.games.entry(game).or_default();
    if game_state.cached.as_ref() != Some(&key) {
        game_state.movers.clear();
        game_state.cached = Some(key.clone());
    }
    let narrowed = match since {
        Some(since) if game_state.completed.as_ref() == Some(&key) => Some(since),
        _ => None,
    };
    let retrying = std::mem::take(&mut game_state.retry);
    let mut failed: HashSet<i32> = HashSet::new();

    let mut inputs = Inputs::default();
    let mut completed = true;
    let mut after: i32 = 0;
    loop {
        type Row = (i32, i32, i32, i32, String, String);
        let mut query = AlertChannel::find()
            .select_only()
            .column(alert_channel::Column::Id)
            .column(alert_channel::Column::UserId)
            .column(alert_channel::Column::CollectionMovePercent)
            .column(alert_channel::Column::CollectionMoveWindowDays)
            .column(alert_channel::Column::CollectionMoveMinPrice)
            .column(alert_channel::Column::CollectionMoveDirection)
            .filter(alert_channel::Column::CollectionMoveEnabled.eq(true))
            .filter(alert_channel::Column::Id.gt(after));
        if let Some(since) = narrowed {
            let mut changed = Condition::any().add(alert_channel::Column::UpdatedAt.gte(since));
            if !retrying.is_empty() {
                changed =
                    changed.add(alert_channel::Column::UserId.is_in(retrying.iter().copied()));
            }
            query = query.filter(changed);
        }
        let page: Vec<Row> = match query
            .order_by_asc(alert_channel::Column::Id)
            .limit(USER_BATCH)
            .into_tuple()
            .all(db)
            .await
        {
            Ok(page) => page,
            Err(err) => {
                tracing::warn!(error = %err, game, "big-move alerts: failed to load a subscriber page");
                return abandon(game_state, retrying, failed);
            }
        };
        let Some(&(last_id, ..)) = page.last() else {
            break;
        };
        after = last_id;
        let page_len = page.len() as u64;

        for (_, user_id, percent, window_days, min_price, direction) in page {
            let Some(settings) =
                MoveSettings::from_row(percent, window_days, &min_price, &direction)
            else {
                tracing::warn!(
                    user_id,
                    "big-move alerts: skipping unparseable stored settings"
                );
                continue;
            };
            let movers = match movers_for(
                db,
                game,
                &latest,
                settings.window_days,
                game_state,
                &mut inputs,
            )
            .await
            {
                Ok(movers) => movers,
                Err(err) => {
                    tracing::warn!(error = %err, game, "big-move alerts: failed to compute movers");
                    return abandon(game_state, retrying, failed);
                }
            };
            if movers.is_empty() {
                continue;
            }
            match evaluate_user(
                db, delivering, user_id, game, &latest, &settings, &movers, now,
            )
            .await
            {
                Ok(true) => {}
                // A failed delivery: retried for this user alone, never a reason to hold the
                // cursor (and with it every other subscriber) back.
                Ok(false) => {
                    failed.insert(user_id);
                }
                Err(err) => {
                    tracing::warn!(error = %err, user_id, game, "big-move alerts: failed to evaluate a subscriber");
                    failed.insert(user_id);
                    completed = false;
                }
            }
        }

        if page_len < USER_BATCH {
            break;
        }
    }
    if failed.len() > MAX_RETRY_USERS {
        tracing::warn!(
            game,
            failed = failed.len(),
            cap = MAX_RETRY_USERS,
            "big-move alerts: too many failed deliveries to retry one by one; the next pass is a full pass"
        );
        game_state.completed = None;
        return completed;
    }
    game_state.retry = failed;
    if completed {
        game_state.completed = Some(key);
    }
    completed
}

/// A pass abandoned part-way (a page or the movers failed to read): keep every user it owed a
/// retry — the earlier set and this pass's failures — for the re-run, within the cap (past it,
/// the game's next pass is a full one). Always `false`.
fn abandon(game_state: &mut GameState, mut retrying: HashSet<i32>, failed: HashSet<i32>) -> bool {
    retrying.extend(failed);
    if retrying.len() > MAX_RETRY_USERS {
        tracing::warn!(
            failed = retrying.len(),
            cap = MAX_RETRY_USERS,
            "big-move alerts: too many failed deliveries to retry one by one; the next pass is a full pass"
        );
        game_state.completed = None;
    } else {
        game_state.retry = retrying;
    }
    false
}

/// The shared movers map for `(game, window_days)` against `latest`: cached across passes
/// until the capture key changes, else computed from the baseline slice and the (once-per-pass) latest
/// slice and release dates.
async fn movers_for(
    db: &DatabaseConnection,
    game: &str,
    latest: &str,
    window_days: i32,
    game_state: &mut GameState,
    inputs: &mut Inputs,
) -> Result<Arc<Movers>, AppError> {
    if let Some(movers) = game_state.movers.get(&window_days) {
        return Ok(movers.clone());
    }
    let target = days_before(latest, window_days)?;
    let movers = match snapshot_date(db, History::Cards, game, Some(&target)).await? {
        None => Movers::default(),
        Some(baseline) => {
            let baseline_day = parse_day(Some(&baseline)).ok_or_else(|| {
                AppError::Internal(format!("unparseable snapshot date {baseline:?}"))
            })?;
            let prev = load_slice(db, History::Cards, game, &baseline).await?;
            if inputs.now.is_none() {
                inputs.now = Some(load_slice(db, History::Cards, game, latest).await?);
            }
            if inputs.releases.is_none() {
                inputs.releases = Some(load_card_releases(db, game).await?);
            }
            Movers::from_slices(
                &prev,
                inputs.now.as_deref().unwrap_or_default(),
                inputs.releases.as_ref().unwrap_or(&ReleaseDays::EMPTY),
                baseline_day,
            )
        }
    };
    let movers = Arc::new(movers);
    game_state.movers.insert(window_days, movers.clone());
    Ok(movers)
}

/// Evaluate one subscriber: pick their movers, drop the cooling ones, send one digest, and
/// latch what it named once a channel accepted it. `Ok(false)` = a delivery to a usable channel
/// failed (the user goes in the retry set); `Ok(true)` otherwise (sent, nothing to send, or no channel).
#[allow(clippy::too_many_arguments)]
async fn evaluate_user(
    db: &DatabaseConnection,
    delivering: &Delivering<'_>,
    user_id: i32,
    game: &str,
    latest: &str,
    settings: &MoveSettings,
    movers: &Movers,
    now: DateTimeUtc,
) -> Result<bool, AppError> {
    let holdings: Vec<(i32, i32, i32)> = CollectionItem::find()
        .select_only()
        .column(collection_item::Column::CardId)
        .column(collection_item::Column::Quantity)
        .column(collection_item::Column::FoilQuantity)
        .filter(collection_item::Column::UserId.eq(user_id))
        .filter(collection_item::Column::Game.eq(game))
        .into_tuple()
        .all(db)
        .await?;
    let holdings: Vec<Holding> = holdings
        .into_iter()
        .map(|(card_id, quantity, foil_quantity)| Holding {
            card_id,
            quantity,
            foil_quantity,
        })
        .collect();

    // Pick before the cooldown read so a subscriber with nothing moving costs one query.
    let candidates = fold::pick(&holdings, movers, settings, &HashSet::new());
    if candidates.is_empty() {
        return Ok(true);
    }
    let cutoff = days_before(latest, settings.window_days)?;
    let cooling = ledger::cooling(db, user_id, game, &cutoff).await?;
    let picked: Vec<_> = candidates
        .into_iter()
        .filter(|row| !cooling.contains(&(row.card_id, row.foil)))
        .collect();
    if picked.is_empty() {
        return Ok(true);
    }

    let labels = card_labels(db, game, &picked).await?;
    let notification = fold::digest(game, &picked, &labels, settings, delivering.public_site_url);
    let delivery = notifications::deliver_to_user_outcome(
        db,
        delivering.notify_http,
        delivering.emailer,
        delivering.email_globally_enabled,
        user_id,
        &notification,
    )
    .await;
    match delivery {
        Delivery::Delivered => {
            // A failed latch after a delivery is logged, not retried: re-running the pass
            // would re-send what the user already has.
            if let Err(err) = ledger::record(db, user_id, game, latest, &picked, now).await {
                tracing::warn!(error = %err, user_id, game, "big-move alerts: delivered but failed to record the ledger");
            }
            Ok(true)
        }
        Delivery::NoChannel => Ok(true),
        Delivery::Failed => Ok(false),
    }
}

/// The names of the cards a digest shows (the first [`DIGEST_LINES`] movers).
async fn card_labels(
    db: &DatabaseConnection,
    game: &str,
    picked: &[fold::MoveRow],
) -> Result<HashMap<i32, CardLabel>, AppError> {
    let ids: HashSet<i32> = picked
        .iter()
        .take(DIGEST_LINES)
        .map(|row| row.card_id)
        .collect();
    let rows: Vec<(i32, String, String, String, String)> = Card::find()
        .select_only()
        .column(card::Column::Id)
        .column(card::Column::Name)
        .column(card::Column::SetCode)
        .column(card::Column::CollectorNumber)
        .column(card::Column::ExternalId)
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::Id.is_in(ids))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, set_code, collector_number, external_id)| {
            (
                id,
                CardLabel {
                    name,
                    set_code,
                    collector_number,
                    external_id,
                },
            )
        })
        .collect())
}
