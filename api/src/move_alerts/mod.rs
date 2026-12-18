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
//! across passes until the game's latest capture moves ([`PassState`]). Subscribers are
//! keyset-paginated by `alert_channels.id` ([`USER_BATCH`] a page); per subscriber the pass
//! reads only the narrow holdings columns, intersects in Rust, then the cooldown rows and the
//! names of the cards a message shows. No per-row subplan, no DB connection held across a send
//! (every read is its own statement; nothing is transactional), and with no subscriber the pass
//! is one empty page read per game.
//!
//! **Incremental passes** ([`PassState`], in-process, owned by the task loop; a restart or a
//! leadership change starts empty = one full pass):
//! - a game whose latest capture date differs from the one its last *completed* pass evaluated
//!   gets a **full** pass — every subscriber;
//! - otherwise only subscribers whose `alert_channels.updated_at` is at or after the last
//!   completed pass's **start** (a settings change, a channel just configured) are evaluated —
//!   nothing else can change a verdict between two captures but the holdings, and a holdings
//!   change is picked up by the next capture's full pass;
//! - a pass is **completed** only when every read succeeded and no delivery failed to a user
//!   with a usable channel (`Delivery::Failed`; `NoChannel` is not a failure — configuring one
//!   bumps `updated_at`, which the narrowed pass picks up). An incomplete pass keeps the old
//!   cursor, so the next tick re-runs it; the ledger's cooldown makes a re-run idempotent for
//!   everyone already delivered to.
//!
//! **Delivery is a digest** — one message per subscriber per game per pass ([`fold::digest`]);
//! every mover it covers (those counted as "…and N more" included) is latched **only after** a
//! channel accepted it. **Cooldown:** a `(card, finish)` whose ledger row was measured to a date
//! after `latest − window days` isn't re-notified, whichever way it moves — at most one alert
//! per card and finish per window. Rows older than [`PRUNE_AFTER_DAYS`] are pruned each pass.

pub(crate) mod fold;
mod ledger;
pub(crate) mod settings;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{Duration, NaiveDate};
use sea_orm::prelude::DateTimeUtc;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

use crate::catalog::GAMES;
use crate::email::Emailer;
use crate::entities::prelude::{AlertChannel, Card, CollectionItem};
use crate::entities::{alert_channel, card, collection_item};
use crate::error::AppError;
use crate::handlers::catalog::trends::slices::{
    History, ReleaseDays, SliceRow, load_card_releases, load_slice, parse_day, reference_date,
    snapshot_date,
};
use crate::notifications::{self, Delivery};
use crate::scryfall::format_date;

use fold::{CardLabel, DIGEST_LINES, Holding, Movers};
use settings::MoveSettings;

/// Keyset page size when scanning subscribers (the release evaluator's bound).
const USER_BATCH: u64 = 2_000;

/// Ledger rows measured more than this many days ago are pruned — twice the longest window,
/// so no row a cooldown could still read is ever dropped.
const PRUNE_AFTER_DAYS: i64 = 2 * settings::MAX_WINDOW_DAYS as i64;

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
    /// The latest capture date the last completed pass of this game evaluated every subscriber
    /// against.
    completed_latest: Option<String>,
    /// The latest capture date [`Self::movers`] were computed against.
    cached_latest: Option<String>,
    /// The shared movers map per window (days), for [`Self::cached_latest`].
    movers: HashMap<i32, Arc<Movers>>,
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
    let cutoff = format_date(now.date_naive() - Duration::days(PRUNE_AFTER_DAYS));
    if let Err(err) = ledger::prune(db, &cutoff).await {
        tracing::warn!(error = %err, "failed to prune the big-move ledger");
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

/// One game's pass; `true` when it completed.
async fn evaluate_game(
    db: &DatabaseConnection,
    delivering: &Delivering<'_>,
    state: &mut PassState,
    game: &'static str,
    now: DateTimeUtc,
) -> bool {
    let latest = match reference_date(db, History::Cards, game).await {
        Ok(Some(latest)) => latest,
        // No card price history at all: nothing can have moved.
        Ok(None) => return true,
        Err(err) => {
            tracing::warn!(error = %err, game, "big-move alerts: failed to read the latest capture");
            return false;
        }
    };
    let since = state.since;
    let game_state = state.games.entry(game).or_default();
    if game_state.cached_latest.as_deref() != Some(latest.as_str()) {
        game_state.movers.clear();
        game_state.cached_latest = Some(latest.clone());
    }
    let narrowed = match since {
        Some(since) if game_state.completed_latest.as_deref() == Some(latest.as_str()) => {
            Some(since)
        }
        _ => None,
    };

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
            query = query.filter(alert_channel::Column::UpdatedAt.gte(since));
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
                return false;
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
                    return false;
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
                Ok(false) => completed = false,
                Err(err) => {
                    tracing::warn!(error = %err, user_id, game, "big-move alerts: failed to evaluate a subscriber");
                    completed = false;
                }
            }
        }

        if page_len < USER_BATCH {
            break;
        }
    }
    if completed {
        game_state.completed_latest = Some(latest);
    }
    completed
}

/// The shared movers map for `(game, window_days)` against `latest`: cached across passes
/// until `latest` moves, else computed from the baseline slice and the (once-per-pass) latest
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
/// failed (the pass must re-run); `Ok(true)` otherwise (sent, nothing to send, or no channel).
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
