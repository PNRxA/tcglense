//! Background maintenance tasks spawned at startup: refresh-token pruning and,
//! depending on config, either an offline dummy-catalog seed or the periodic
//! card-data sync. Split out of `main` so the orchestration reads at a glance.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use reqwest::Client;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};

use crate::{
    analytics_cache::AnalyticsCache,
    catalog,
    catalog::fingerprint_tasks::{
        FingerprintBuild, fingerprint_build, fingerprint_import, spawn_fingerprint_build,
        spawn_fingerprint_import,
    },
    datasets::SyncSource,
    email::Emailer,
    entities::{prelude::User, user},
    ratelimit::{AuthRateLimiter, UserRateLimiter},
    scryfall::sld_tasks::{spawn_sld_import, spawn_sld_scrape},
    state::AppState,
};

/// Publicly-known credentials for the offline dev/e2e account seeded in dummy
/// mode: a ready-made, already-verified account to sign in with, so the
/// Playwright e2e suite's login/session journeys don't have to register first
/// (offline registration works too — with no email provider the register
/// response carries the completion token — but a stable seeded account keeps
/// those tests independent of the registration flow). Only ever seeded behind
/// `SEED_DUMMY_DATA` — never enable it in production.
const DEV_USER_EMAIL: &str = "e2e@tcglense.test";
const DEV_USER_PASSWORD: &str = "password123";

/// Seed the verified offline dev/e2e user (dummy mode only). Idempotent like
/// the catalog seed: an existing row is left untouched. Errors are logged, not
/// fatal — the catalog is still usable without the account.
async fn seed_dev_user(db: &DatabaseConnection) {
    match User::find()
        .filter(user::Column::Email.eq(DEV_USER_EMAIL))
        .one(db)
        .await
    {
        Ok(Some(_)) => return,
        Ok(None) => {}
        Err(err) => {
            tracing::warn!(error = %err, "failed to look up the dummy dev user");
            return;
        }
    }

    let password_hash = match crate::auth::password::hash_password(DEV_USER_PASSWORD) {
        Ok(hash) => hash,
        Err(err) => {
            tracing::warn!(error = %err, "failed to hash the dummy dev user password");
            return;
        }
    };
    let now = Utc::now();
    let result = user::ActiveModel {
        email: Set(DEV_USER_EMAIL.to_string()),
        password_hash: Set(Some(password_hash)),
        // A ready-made handle (`dev_tester-0001`) so the offline account can exercise the
        // public-collection pages without a signup round trip.
        username: Set(Some("dev_tester".to_string())),
        discriminator: Set(Some(1)),
        created_at: Set(now),
        updated_at: Set(now),
        email_verified_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(db)
    .await;
    match result {
        Ok(_) => tracing::info!("seeded the verified offline dev/e2e user {DEV_USER_EMAIL}"),
        Err(err) => tracing::warn!(error = %err, "failed to seed the dummy dev user"),
    }
}

/// Days a pending (password-less) account may linger before maintenance deletes it.
/// Comfortably past the 24h registration-completion token and the 1h reset token that
/// are the only things that could ever activate the row, so pruning strands nothing —
/// a re-POST to `/api/auth/register` simply recreates it.
const PENDING_USER_TTL_DAYS: i64 = 7;

/// Delete pending (never-completed) account rows older than [`PENDING_USER_TTL_DAYS`].
///
/// `POST /api/auth/register` inserts a permanent password-less `users` row for every
/// unseen address (email-first sign-up). Now that registration is public, bot signups
/// would grow the table unbounded even though the completion tokens that could ever
/// finish them are pruned within a day — so sweep the abandoned rows too. The FK
/// `ON DELETE CASCADE` from `refresh_token` / `email_token` clears any stragglers; a
/// real (password-having) account never matches, so existing users are untouched.
async fn prune_stale_pending_users(db: &DatabaseConnection) -> Result<u64, sea_orm::DbErr> {
    let cutoff = Utc::now() - chrono::Duration::days(PENDING_USER_TTL_DAYS);
    let result = User::delete_many()
        .filter(user::Column::PasswordHash.is_null())
        .filter(user::Column::CreatedAt.lt(cutoff))
        .exec(db)
        .await?;
    Ok(result.rows_affected)
}

/// Periodic maintenance: prune expired refresh + email tokens, dead (expired or
/// revoked) API keys, and stale pending (never-completed) accounts so those tables
/// can't grow unbounded, and drop replenished
/// rate-limiter keys (both the per-IP
/// and the per-user sets) so those keyspaces can't either. When a limiter is
/// Redis-backed its keys self-evict via `PEXPIRE`, so `retain_recent` there only
/// sweeps the in-memory fail-open fallback (cheap and harmless). The first tick
/// fires immediately, then every 6 hours.
fn spawn_maintenance(
    db: DatabaseConnection,
    rate_limiters: Arc<AuthRateLimiter>,
    user_rate_limiters: Arc<UserRateLimiter>,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(6 * 60 * 60));
        loop {
            ticker.tick().await;
            match crate::auth::refresh::prune_expired(&db).await {
                Ok(n) if n > 0 => tracing::info!("pruned {n} expired refresh tokens"),
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "failed to prune expired refresh tokens")
                }
            }
            match crate::auth::email_token::prune_expired(&db).await {
                Ok(n) if n > 0 => tracing::info!("pruned {n} expired email tokens"),
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "failed to prune expired email tokens")
                }
            }
            match crate::auth::api_key::prune_dead(&db).await {
                Ok(n) if n > 0 => tracing::info!("pruned {n} dead api keys"),
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "failed to prune dead api keys")
                }
            }
            match crate::auth::cli_auth::prune_dead(&db).await {
                Ok(n) if n > 0 => tracing::info!("pruned {n} dead cli auth codes"),
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "failed to prune dead cli auth codes")
                }
            }
            prune_oauth(&db).await;
            prune_printers(&db).await;
            match prune_stale_pending_users(&db).await {
                Ok(n) if n > 0 => {
                    tracing::info!("pruned {n} stale pending (never-completed) accounts")
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "failed to prune stale pending accounts")
                }
            }
            rate_limiters.retain_recent();
            user_rate_limiters.retain_recent();
        }
    });
}

/// Bound the thermal-printer tables (`printers::prune`): dead pairings, token-less
/// printers nobody can collect any more, expired queued jobs' rasters, day-old job rows.
/// A no-op on empty tables, so the 6-hourly maintenance runs it whatever the flag; while
/// `PRINTERS_ENABLED` [`spawn_printer_maintenance`] also runs it every few minutes so
/// queued rasters don't sit in the database for hours.
async fn prune_printers(db: &DatabaseConnection) {
    match crate::printers::prune::run(db).await {
        Ok(pruned) => {
            if pruned != crate::printers::prune::Pruned::default() {
                tracing::info!(?pruned, "pruned printer pairings and jobs");
            }
        }
        Err(err) => tracing::warn!(error = %err, "failed to prune printer pairings and jobs"),
    }
}

/// The printers' own short-period housekeeping (`PRINTERS_ENABLED` only); see
/// [`prune_printers`]. Every rule it applies is also enforced where the rows are read, so
/// its period only bounds storage.
fn spawn_printer_maintenance(db: DatabaseConnection) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(5 * 60));
        // The first tick is immediate; the 6-hourly maintenance already covers boot.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            prune_printers(&db).await;
        }
    });
}

/// Bound the OAuth authorization server's tables (a no-op when OAuth is off and
/// they are empty). Order matters: tokens, then grants (whose "lapsed" test looks at the
/// surviving refresh tokens), then clients (deleted once they hold no grant at all).
async fn prune_oauth(db: &DatabaseConnection) {
    let passes: [(&str, Result<u64, crate::error::AppError>); 4] = [
        (
            "dead oauth codes",
            crate::oauth::codes::prune_dead(db).await,
        ),
        (
            "dead oauth tokens",
            crate::oauth::tokens::prune_dead(db).await,
        ),
        (
            "dead oauth grants",
            crate::oauth::grants::prune_dead(db).await,
        ),
        (
            "unused oauth clients",
            crate::oauth::clients::prune_unused(db).await,
        ),
    ];
    for (what, result) in passes {
        match result {
            Ok(n) if n > 0 => tracing::info!("pruned {n} {what}"),
            Ok(_) => {}
            Err(err) => tracing::warn!(error = %err, "failed to prune {what}"),
        }
    }
}

/// Run the derived-price passes once, off the startup path. Normally
/// [`catalog::refresh_all`] does all three every sync tick, but when the periodic sync is
/// disabled (`SYNC_ON_STARTUP=false`) they never run.
///
/// The price enrichment matters there because the `m..023` migration may have folded legacy
/// foil-★ holdings onto their nonfoil base, whose foil price would then stay empty and value
/// those copies at $0 (issue #209). The listing fold matters because `m..076` ships
/// `cards.folded_onto_id` empty: until this runs, every catalog grid still shows a folded
/// star beside its base. The precon value fold matters for the same reason one migration
/// later: `m..077` ships `precon_decks.price_cents` empty, and without a tick nothing else
/// would ever price the browse tiles. All are no-ops on a fresh/dummy catalog.
fn spawn_derived_price_passes(db: DatabaseConnection, analytics: Arc<AnalyticsCache>) {
    tokio::spawn(async move {
        match crate::scryfall::enrich_foil_variant_prices(&db).await {
            Ok(rows) if rows > 0 => {
                tracing::info!(rows, "enriched foil-variant base prices");
                // Prices changed outside any user action: orphan every user's cached
                // analytics bodies (#413).
                bump_all_price_epochs(&analytics).await;
            }
            Ok(_) => {}
            Err(err) => tracing::error!(error = %err, "foil-variant price enrichment failed"),
        }
        refresh_foil_variant_folds(&db).await;
        refresh_precon_values(&db).await;
        // The display fold rewrites `cards.folded_onto_id` — a catalog input of the
        // memoised catalog reads (the grids' membership the trends and the almanac count
        // over) — after the bump above, so turn them over once more now the boot passes
        // are done. One extra recompute per boot, on the no-sync path only.
        bump_all_price_epochs(&analytics).await;
    });
}

/// Stamp `sealed_contents.exclusive` once at boot on the **no-sync path**, beside
/// [`spawn_derived_price_passes`] — the same wiring `precon_values` and the foil-variant
/// fold have, and for the same reason: when the periodic sync is disabled nothing else would
/// ever run the pass. Kept separate from that bundle only because it is not a price pass.
///
/// On the sync-enabled path it is **deliberately not run at boot**. `m..085` ships the
/// column `false`, and the first tick is deferred by `ingest_state::initial_delay` — up to a
/// full `SYNC_INTERVAL_HOURS` — so a deploy carrying the migration serves every booster
/// without its exclusive split until that tick lands. That is the same one-interval gap
/// `m..076` accepted for the foil fold (duplicate star tiles until the first tick), taken
/// over a full read of every booster's membership rows on every restart, forever, to cover a
/// window that occurs once. If that read is ever gated to a no-op when its inputs are
/// unchanged, running it on both boot paths becomes free and this decision should be
/// revisited.
///
/// A no-op on a fresh/dummy catalog (the dummy seed runs its own pass over the rows it just
/// wrote).
fn spawn_sealed_exclusives(db: DatabaseConnection) {
    tokio::spawn(async move {
        for game in crate::catalog::GAMES {
            refresh_sealed_exclusives(&db, game.id).await;
        }
    });
}

/// Recompute `precon_decks.price_cents` from the live card prices, logging what moved.
/// Shared by the boot one-shot above and the sync tick
/// ([`crate::catalog::refresh_all`]), so the fold can't be wired into one and not the other.
pub(crate) async fn refresh_precon_values(db: &DatabaseConnection) {
    match crate::catalog::precon_values::refresh_precon_values(db).await {
        Ok(0) => {}
        Ok(changed) => tracing::info!(changed, "refreshed preconstructed-deck values"),
        Err(err) => tracing::error!(error = %err, "precon value refresh failed"),
    }
}

/// Recompute `sealed_contents.exclusive` for one game, logging what moved. Shared by the
/// boot one-shot above and the sync tick ([`crate::catalog::refresh_all`]), so the
/// derivation can't be wired into one and not the other — the sync tick calls it inside its
/// own per-game arm, which is why the game is a parameter rather than a loop in here.
///
/// A stamp that changed rows is followed by a `VACUUM (ANALYZE) sealed_contents`
/// ([`crate::catalog::maintain_sealed_contents`], Postgres only): the `UPDATE` clears the
/// visibility map the post-rebuild vacuum just set, and autovacuum won't notice a churn that
/// small. An unchanged stamp issues nothing.
pub(crate) async fn refresh_sealed_exclusives(db: &DatabaseConnection, game: &str) {
    match crate::catalog::sealed_exclusives::refresh_sealed_exclusives(db, game).await {
        Ok(0) => {}
        Ok(changed) => {
            tracing::info!(game, changed, "refreshed booster exclusivity flags");
            crate::catalog::maintain_sealed_contents(db).await;
        }
        Err(err) => {
            tracing::error!(game, error = %err, "booster exclusivity refresh failed")
        }
    }
}

/// Recompute `cards.folded_onto_id` for every game, logging what moved. Shared by the boot
/// one-shot above and the sync tick, so the fold can't be wired into one and not the other.
pub(crate) async fn refresh_foil_variant_folds(db: &DatabaseConnection) {
    for game in crate::catalog::GAMES {
        match crate::scryfall::refresh_foil_variant_folds(db, game.id).await {
            Ok((0, 0)) => {}
            Ok((folded, cleared)) => tracing::info!(
                game = game.id,
                folded,
                cleared,
                "refreshed foil-variant display folds"
            ),
            Err(err) => tracing::error!(
                game = game.id,
                error = %err,
                "foil-variant fold refresh failed"
            ),
        }
    }
}

/// The dummy-mode boot: seed the offline catalog and the dev account, then advance every
/// game's price epoch — the seed rewrote every catalog input (cards, sets, prices and their
/// history, rulings, tags, the ingest stamps), exactly as a sync tick does, and it runs
/// *after* `/api/ready` is already answering, so a catalog memo filled mid-seed (the market
/// trends, the almanac) must turn over once it is whole, like after a tick.
pub(crate) async fn seed_dummy_catalog(state: &AppState) {
    catalog::seed_all(&state.db).await;
    seed_dev_user(&state.db).await;
    bump_all_price_epochs(&state.analytics_cache).await;
}

/// Advance every game's analytics price epoch — called after any background pass
/// that may have changed price/history rows (sync tick, backfill, foil enrichment),
/// so cached value-history/movers bodies never outlive the data they were computed
/// from (#413).
async fn bump_all_price_epochs(analytics: &AnalyticsCache) {
    for game in catalog::GAMES {
        analytics.bump_prices(game.id).await;
    }
}

/// Parameters for the gap-aware TCGCSV historic price backfill, when enabled. `None`
/// disables it. Passed into the card-sync task so the backfill can start once the
/// first card sync has populated `cards.tcgplayer_id` (its join key).
struct BackfillConfig {
    user_agent: String,
    days: u32,
}

/// Kick off the historic price backfill (once cards exist) as its own detached task,
/// so a long walk over TCGCSV's daily archives never blocks the periodic card-sync
/// ticker. The backfill is gap-aware (issue #655): each run fills exactly the days
/// missing from the daily price history, so a run with nothing missing is a cheap
/// no-op — which is what makes spawning it on every boot both safe and useful (an
/// outage's gap days heal themselves without operator action). Errors are logged,
/// never fatal.
///
/// The walk itself is leader-gated by the [`crate::db_lock::PRICE_BACKFILL`] advisory
/// lock for its whole duration: without a lock, N replicas booting with a prior sync
/// recorded would all plan the same gap days and walk TCGCSV's archives at once —
/// double-fetching an external service and racing their `ingest_state` bookkeeping
/// writes. Skipping when a peer holds the lock is correct: the job is global; the
/// holder fills the gaps, or the next boot's run re-plans whatever is still missing.
fn spawn_price_backfill(
    db: DatabaseConnection,
    http: Client,
    cfg: BackfillConfig,
    source: SyncSource,
    analytics: Arc<AnalyticsCache>,
    database_url: String,
) {
    tokio::spawn(async move {
        let Some(lease) = crate::db_lock::AdvisoryLock::try_acquire(
            &db,
            &database_url,
            crate::db_lock::PRICE_BACKFILL,
        )
        .await
        else {
            tracing::info!("tcgcsv price backfill skipped: another replica is backfilling");
            return;
        };
        match crate::tcgcsv::backfill::run(&db, &http, &cfg.user_agent, cfg.days, &source).await {
            // A completed backfill rewrote history rows: orphan cached analytics (#413).
            Ok(()) => bump_all_price_epochs(&analytics).await,
            Err(err) => tracing::error!(error = %err, "tcgcsv price backfill failed"),
        }
        lease.release().await;
    });
}

/// How soon a tick that lost the leader lock to a peer is retried. A lock probe is one
/// dedicated dial + one query — no provider traffic — so retrying often is cheap, and a
/// transient blocker (a peer mid-sync during a deploy overlap, a lock stranded on a
/// dying leader's session until the lease keepalives reap it) costs minutes of snapshot
/// delay, where the old boot-anchored ticker waited a whole `SYNC_INTERVAL_HOURS` —
/// which turned one unlucky restart into a lost snapshot day, and a nightly same-time
/// restart into the 2026-08 week-long outage.
const SYNC_RETRY_DELAY: Duration = Duration::from_secs(15 * 60);

/// How soon a tick that ran but did **not** complete — a provider pass errored, or the
/// body hit [`SYNC_TICK_DEADLINE`] — is retried. Longer than [`SYNC_RETRY_DELAY`]
/// because this retry re-attempts real provider fetches (potentially the ~500 MB bulk
/// download): hourly bounds the load on an upstream that is down for the day, while
/// still healing ~24x faster than waiting out the full interval.
const SYNC_FAILURE_RETRY_DELAY: Duration = Duration::from_secs(60 * 60);

/// Watchdog ceiling on one card-sync tick body (snapshot + refresh + snapshot). Even a
/// first full import finishes well inside this; the deadline exists so a wedged await —
/// e.g. a query on a half-open connection after a DB failover (there is no runtime
/// `statement_timeout`) — can no longer hold the leader lock forever and starve every
/// future tick on every replica. On timeout the attempt is abandoned (in-flight work is
/// cancelled at its next await; a `spawn_blocking` task lingers to completion — for the
/// MTGJSON pass that includes its streamed download, bounded by the shared client's read
/// timeout rather than this deadline), releasing the lease frees the lock, and the loop
/// retries after [`SYNC_RETRY_DELAY`].
const SYNC_TICK_DEADLINE: Duration = Duration::from_secs(4 * 60 * 60);

/// One card-sync tick body, bounded by [`SYNC_TICK_DEADLINE`]. Capture today's price
/// snapshot from the last-known prices **first** — securing the day's history row before
/// anything long-running or killable happens, exactly what a version-gated tick records
/// anyway — then refresh from the providers, then snapshot again so fresh prices land in
/// today's row (the history upsert's changed-guard touches only rows whose prices moved).
///
/// Returns whether the tick truly completed: the body finished inside the deadline AND
/// every provider pass succeeded (`refresh_all`'s flag). Both failure modes must retry
/// soon, must not be recorded as a completed sync — a stamped "completion" that imported
/// nothing would freeze the catalog for a full interval with restarts as no-ops, since
/// the boot deferral reads that stamp — and must not spawn the once-per-boot
/// backfill/fingerprint follow-ups.
async fn run_sync_tick(
    db: &DatabaseConnection,
    http: &Client,
    tcgcsv_user_agent: &str,
    source: &SyncSource,
) -> bool {
    let body = async {
        catalog::capture_snapshots(db).await;
        let providers_succeeded = catalog::refresh_all(db, http, tcgcsv_user_agent, source).await;
        catalog::snapshot_all(db).await;
        providers_succeeded
    };
    match tokio::time::timeout(SYNC_TICK_DEADLINE, body).await {
        // Provider failures were already logged (per-dataset) inside refresh_all.
        Ok(providers_succeeded) => providers_succeeded,
        Err(_) => {
            tracing::error!(
                deadline_secs = SYNC_TICK_DEADLINE.as_secs(),
                "card-sync tick exceeded its deadline; abandoning this attempt"
            );
            false
        }
    }
}

/// Import card data from each provider in the background so the server is available
/// immediately (the SPA shows import progress via the status route), then re-import
/// on a fixed interval to pick up Scryfall's newer prices/sets. The import is
/// idempotent and version-gated, so a tick with no upstream change is cheap (a small
/// bulk-data catalog check, no ~500 MB download).
///
/// The attempt schedule is anchored to the last *completed* tick persisted in
/// `ingest_state` ([`crate::catalog::sync_state`]), not to boot time: at boot the first
/// attempt is deferred by the remainder of the interval since that completion (so a
/// restart minutes after a success doesn't immediately re-import), a completed tick
/// sleeps the full interval, and an incomplete one — lock held by a peer, or over the
/// [`SYNC_TICK_DEADLINE`] — retries after [`SYNC_RETRY_DELAY`]. The old boot-anchored
/// `interval` ticker retried a lost tick a *day* later, at the same wall-clock instant
/// as the restart that cost it — a schedule that never self-healed (the 2026-08
/// snapshot outage).
///
/// After the first completed sync (so `cards.tcgplayer_id` is populated), the
/// gap-aware TCGCSV historic price backfill is spawned if `backfill` is `Some` —
/// immediately at boot when a prior completion is already recorded, so missing
/// history days heal on every boot.
fn spawn_card_sync(
    db: DatabaseConnection,
    http: Client,
    sync_interval_hours: u64,
    tcgcsv_user_agent: String,
    mut backfill: Option<BackfillConfig>,
    mut fingerprint: Option<FingerprintBuild>,
    source: SyncSource,
    analytics: Arc<AnalyticsCache>,
    database_url: String,
) {
    tokio::spawn(async move {
        if sync_interval_hours == 0 {
            // Periodic refresh disabled: import once on startup only. The leader
            // lock keeps a second replica booting mid-import from starting its own
            // full import (the version gate only short-circuits on a *completed*
            // one); Postgres-only, trivially held on SQLite, fails open on error.
            // This one-shot branch has no later tick to retry on, so it *waits*
            // (blocking acquire) rather than skipping: if the leader finishes,
            // the version gate makes this pass a cheap no-op; if the leader
            // crashed mid-import, its session lock died with it and this replica
            // takes over instead of nobody ever syncing.
            tracing::info!("startup card sync: waiting for the sync leader lock");
            let lease = crate::db_lock::AdvisoryLock::acquire(
                &db,
                &database_url,
                crate::db_lock::CARD_SYNC,
            )
            .await;
            let completed = run_sync_tick(&db, &http, &tcgcsv_user_agent, &source).await;
            // Prices/history may have changed even on an incomplete attempt (the import
            // flushes in batches): orphan cached analytics either way (#413).
            bump_all_price_epochs(&analytics).await;
            lease.release().await;
            if completed {
                crate::catalog::sync_state::record_completed(&db).await;
                if let Some(cfg) = backfill.take() {
                    spawn_price_backfill(
                        db.clone(),
                        http.clone(),
                        cfg,
                        source.clone(),
                        analytics,
                        database_url,
                    );
                }
                // Cards now exist, so the opt-in fingerprint build can walk them.
                if let Some(cfg) = fingerprint.take() {
                    spawn_fingerprint_build(db.clone(), cfg);
                }
            } else {
                // No later tick exists in this posture, so just say why nothing more
                // will happen this boot (the next boot re-attempts immediately —
                // nothing was recorded).
                tracing::warn!(
                    "startup card sync incomplete; skipping the once-per-boot follow-ups"
                );
            }
            return;
        }
        // A recorded prior completion proves a full sync has run against this database
        // (cards + tcgplayer ids exist), so the once-per-boot follow-ups need not wait out
        // the boot deferral below for *this* process's first tick.
        let last = crate::catalog::sync_state::last_completed(&db).await;
        if last.is_some() {
            if let Some(cfg) = backfill.take() {
                spawn_price_backfill(
                    db.clone(),
                    http.clone(),
                    cfg,
                    source.clone(),
                    analytics.clone(),
                    database_url.clone(),
                );
            }
            if let Some(cfg) = fingerprint.take() {
                spawn_fingerprint_build(db.clone(), cfg);
            }
        }
        let interval = Duration::from_secs(sync_interval_hours.saturating_mul(60 * 60));
        let mut delay =
            crate::catalog::ingest_state::initial_delay(last, sync_interval_hours, Utc::now());
        if !delay.is_zero() {
            tracing::info!(
                defer_secs = delay.as_secs(),
                "card sync completed recently; deferring the first tick"
            );
        }
        loop {
            tokio::time::sleep(delay).await;
            // Leader-gate the attempt: exactly one replica refreshes + snapshots at a
            // time. A losing replica retries soon rather than in a full interval — a
            // crashed leader's session lock auto-releases, a killed one's lingering
            // session is reaped by the lease keepalives (see `db_lock`), and a healthy
            // leader's completed work makes the retry a cheap version-gated pass.
            let Some(lease) = crate::db_lock::AdvisoryLock::try_acquire(
                &db,
                &database_url,
                crate::db_lock::CARD_SYNC,
            )
            .await
            else {
                tracing::info!(
                    retry_secs = SYNC_RETRY_DELAY.as_secs(),
                    "card-sync tick skipped: the sync lock is held elsewhere (another \
                     replica — or, on a single instance, a killed predecessor's session \
                     awaiting the keepalive reap)"
                );
                delay = SYNC_RETRY_DELAY;
                continue;
            };
            let completed = run_sync_tick(&db, &http, &tcgcsv_user_agent, &source).await;
            // Prices/history may have changed even on an incomplete attempt (the import
            // flushes in batches): orphan cached analytics either way (#413).
            bump_all_price_epochs(&analytics).await;
            lease.release().await;
            delay = if completed {
                crate::catalog::sync_state::record_completed(&db).await;
                interval
            } else {
                // Provider error or deadline: retry re-attempts real fetches, so back
                // off further than the lock-probe retry. Nothing is recorded, so a
                // restart still forces an immediate re-attempt (the operator lever
                // docs/tradeoffs.md promises).
                tracing::warn!(
                    retry_secs = SYNC_FAILURE_RETRY_DELAY.as_secs(),
                    "card-sync tick incomplete; retrying"
                );
                SYNC_FAILURE_RETRY_DELAY
            };
            if completed {
                // After the first completed sync, cards carry their tcgplayer_id, so
                // the historic backfill can join against them. `take` ensures it's
                // only spawned once per boot.
                if let Some(cfg) = backfill.take() {
                    spawn_price_backfill(
                        db.clone(),
                        http.clone(),
                        cfg,
                        source.clone(),
                        analytics.clone(),
                        database_url.clone(),
                    );
                }
                // Same one-time spawn for the opt-in fingerprint build (cards now exist
                // to walk); its own loop then re-scans on the sync interval for new cards.
                if let Some(cfg) = fingerprint.take() {
                    spawn_fingerprint_build(db.clone(), cfg);
                }
            }
        }
    });
}

/// Periodic price-alert evaluation (issue #525): every `interval_minutes` the evaluator
/// re-prices every armed alert against the live catalog prices and notifies owners on a
/// below/above threshold crossing (Discord / Telegram / optional email). The first tick
/// fires immediately (against whatever prices are loaded), then on the interval; a run that
/// overran is skipped rather than fired back-to-back. Only spawned when `ALERTS_ENABLED`.
#[allow(clippy::too_many_arguments)]
fn spawn_alert_evaluation(
    db: DatabaseConnection,
    notify_http: Client,
    email: Arc<Emailer>,
    public_site_url: String,
    email_globally_enabled: bool,
    interval_minutes: u64,
    database_url: String,
) {
    tokio::spawn(async move {
        // saturating_mul so an absurd interval can't overflow the seconds; `.max(1)` keeps
        // the period non-zero (tokio::time::interval panics on a zero period).
        let period = Duration::from_secs(interval_minutes.max(1).saturating_mul(60));
        let mut ticker = tokio::time::interval(period);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // The change-narrowing cursor: only re-evaluate alerts whose own row or whose target
        // price changed since the last completed pass. `None` on start (and after a restart /
        // leadership change) forces one full pass to establish the baseline — safe because
        // starting from an *older* cursor only ever over-evaluates (idempotent), never misses.
        let mut since: Option<chrono::DateTime<Utc>> = None;
        loop {
            ticker.tick().await;
            // Leader-gate the tick like the card sync: exactly one replica evaluates +
            // delivers per tick, so a multi-replica deployment doesn't send each triggered
            // alert once per replica. Non-leaders skip; the lock frees with the leader's
            // session (a crashed leader self-heals next tick). No-op on SQLite; fails open.
            let Some(lease) = crate::db_lock::AdvisoryLock::try_acquire(
                &db,
                &database_url,
                crate::db_lock::ALERTS,
            )
            .await
            else {
                tracing::debug!("alert evaluation tick skipped: another replica is evaluating");
                continue;
            };
            // Stamp the pass start *before* evaluating, so a change that lands mid-pass is
            // caught next pass (its updated_at >= this start) rather than being skipped.
            let pass_start = Utc::now();
            let completed = crate::alerts::evaluate_all(
                &db,
                &notify_http,
                &email,
                &public_site_url,
                email_globally_enabled,
                since,
            )
            .await;
            // Advance the change cursor ONLY if the pass scanned every candidate. If a batch
            // load errored mid-scan, keep the old `since` so the next pass re-scans the same
            // window — otherwise a verdict flip in an un-scanned batch would be narrowed out of
            // every future pass. Re-scanning is safe (idempotent, an older cursor over-evaluates).
            if completed {
                since = Some(pass_start);
            }
            lease.release().await;
        }
    });
}

/// How often the release-notification evaluator runs. Release dates move at most daily, so a
/// few checks a day is ample; the `release_notifications` ledger makes extra passes free
/// (already-notified releases are skipped), and the look-ahead window spans a day so no exact
/// cadence is required to catch "tomorrow".
const RELEASE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// Periodic release-notification evaluation ([`crate::release_alerts`]): every
/// [`RELEASE_CHECK_INTERVAL`] the evaluator finds Secret Lair drops and regular sets releasing
/// the next day and delivers a heads-up to users who opted in, over their configured channels.
/// Edge-triggered via the `release_notifications` ledger (one heads-up per user per release).
/// The first tick fires immediately, then on the interval; an overrun run is skipped rather
/// than fired back-to-back. Leader-gated like the price-alert evaluator so a multi-replica
/// deployment delivers each heads-up once. Only spawned when `RELEASE_ALERTS_ENABLED`.
fn spawn_release_notifications(
    db: DatabaseConnection,
    notify_http: Client,
    email: Arc<Emailer>,
    public_site_url: String,
    email_globally_enabled: bool,
    database_url: String,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(RELEASE_CHECK_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            // Leader-gate the tick so exactly one replica evaluates + delivers per tick. No-op
            // on SQLite; fails open. The lock frees with the leader's session.
            let Some(lease) = crate::db_lock::AdvisoryLock::try_acquire(
                &db,
                &database_url,
                crate::db_lock::RELEASE_ALERTS,
            )
            .await
            else {
                tracing::debug!("release-notification tick skipped: another replica is evaluating");
                continue;
            };
            crate::release_alerts::evaluate_all(
                &db,
                &notify_http,
                &email,
                email_globally_enabled,
                &public_site_url,
                Utc::now(),
            )
            .await;
            lease.release().await;
        }
    });
}

/// Periodic big-move evaluation ([`crate::move_alerts`]): every `interval_minutes` (the
/// price-alert interval — captures land at most daily, and a pass between two captures only
/// evaluates subscribers whose settings changed) the evaluator compares each game's latest
/// complete card-price capture against each subscribed window's baseline and delivers one
/// digest per subscriber. The [`crate::move_alerts::PassState`] cursor lives here, across ticks:
/// a restart or a leadership change starts it empty (one full pass). The first tick fires
/// immediately; an overrun tick is skipped. Leader-gated with its own lock key so a
/// multi-replica deployment delivers each digest once. Only spawned when `MOVE_ALERTS_ENABLED`.
fn spawn_move_alerts(
    db: DatabaseConnection,
    notify_http: Client,
    email: Arc<Emailer>,
    public_site_url: String,
    email_globally_enabled: bool,
    interval_minutes: u64,
    database_url: String,
) {
    tokio::spawn(async move {
        let period = Duration::from_secs(interval_minutes.max(1).saturating_mul(60));
        let mut ticker = tokio::time::interval(period);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut pass_state = crate::move_alerts::PassState::default();
        loop {
            ticker.tick().await;
            let Some(lease) = crate::db_lock::AdvisoryLock::try_acquire(
                &db,
                &database_url,
                crate::db_lock::MOVE_ALERTS,
            )
            .await
            else {
                tracing::debug!("big-move alert tick skipped: another replica is evaluating");
                // Another replica delivers meanwhile; whatever this one remembers may be stale,
                // so the next pass it leads is a full one (the ledger dedups).
                pass_state = crate::move_alerts::PassState::default();
                continue;
            };
            let delivering = crate::move_alerts::Delivering {
                notify_http: &notify_http,
                emailer: &email,
                email_globally_enabled,
                public_site_url: &public_site_url,
            };
            crate::move_alerts::evaluate_all(&db, &delivering, &mut pass_state, Utc::now()).await;
            lease.release().await;
        }
    });
}

/// Spawn all background tasks: the refresh-token pruner (always) plus, depending on
/// config, either the offline dummy-catalog seed or the periodic card-data sync.
///
/// SEED_DUMMY_DATA takes precedence over SYNC_ON_STARTUP / SYNC_INTERVAL_HOURS:
/// seed a small offline dummy catalog and perform NO network sync (no startup
/// import, no periodic refresh). We await it here rather than spawning — unlike
/// the ~500 MB real import it's a handful of local inserts, so the catalog is
/// present before the first request (handy for CI/e2e). A seed error is logged but
/// does not abort startup. Never enable this outside dev/CI/test.
pub async fn start(state: &AppState, http: &Client) {
    spawn_maintenance(
        state.db.clone(),
        state.rate_limiters.clone(),
        state.user_rate_limiters.clone(),
    );

    if state.config.printers_enabled {
        spawn_printer_maintenance(state.db.clone());
    }

    // The play tool's persistence + eviction sweeper: the live tables are in memory (see
    // `handlers::tools::play::registry`), and this is what writes the dirty ones back and
    // drops the ones nobody is connected to. Started here rather than from the router so it
    // is not part of the request path — and so the drained maintenance router, which serves
    // no application traffic, never runs it.
    crate::handlers::tools::play::registry::spawn_sweeper(state.play.clone(), state.db.clone());

    // Price-alert evaluation (issue #525): independent of the catalog sync — it only reads
    // the current price columns and the alert tables, so it runs in every mode (including
    // dummy/offline, where it simply no-ops until a user configures a channel). Off entirely
    // when ALERTS_ENABLED=false.
    if state.config.alerts_enabled {
        spawn_alert_evaluation(
            state.db.clone(),
            state.notify_http.clone(),
            state.email.clone(),
            state.config.public_site_url.clone(),
            state.config.alerts_email_enabled,
            state.config.alerts_interval_minutes,
            state.config.database_url.clone(),
        );
    }

    // Release heads-ups (Secret Lair drops + new sets): reads only the alert channels + catalog
    // release dates and the notified-ledger, so it runs in every mode (it simply no-ops until a
    // user opts in and a release nears). Its own switch — independent of price alerts.
    if state.config.release_alerts_enabled {
        spawn_release_notifications(
            state.db.clone(),
            state.notify_http.clone(),
            state.email.clone(),
            state.config.public_site_url.clone(),
            state.config.alerts_email_enabled,
            state.config.database_url.clone(),
        );
    }

    // Big-move alerts (a card you own moved X% over a window): reads the alert channels, the
    // card price history, the collection and its own ledger, so it runs in every mode (a no-op
    // until a user opts in). Its own switch; it shares the price-alert interval.
    if state.config.move_alerts_enabled {
        spawn_move_alerts(
            state.db.clone(),
            state.notify_http.clone(),
            state.email.clone(),
            state.config.public_site_url.clone(),
            state.config.alerts_email_enabled,
            state.config.alerts_interval_minutes,
            state.config.database_url.clone(),
        );
    }

    // Load any already-built / imported fingerprint index into memory before serving, so
    // the visual scanner works immediately on an instance that imported a prebuilt index
    // (the common self-host case — it never runs the build itself). Empty on a fresh DB;
    // the build task (if enabled) refreshes it after each pass. Non-fatal on error.
    match catalog::fingerprints::load_index(&state.db, state.config.fingerprint_algo_version).await
    {
        Ok(index) => {
            if !index.is_empty() {
                tracing::info!(count = index.len(), "loaded card-fingerprint match index");
            }
            state.set_fingerprint_index(index);
        }
        Err(err) => {
            tracing::warn!(error = %err, "failed to load card-fingerprint match index at startup")
        }
    }

    if state.config.seed_dummy_data {
        tracing::warn!(
            "SEED_DUMMY_DATA enabled: seeding a dummy offline catalog and skipping all \
             network card-data sync. Never enable this in production."
        );
        seed_dummy_catalog(state).await;
    } else if state.config.sync_on_startup {
        // The historic price backfill runs only outside dummy mode (real cards must
        // exist to join against) and when enabled.
        let backfill = state.config.price_backfill_enabled.then(|| BackfillConfig {
            user_agent: state.config.tcgcsv_user_agent.clone(),
            days: state.config.price_backfill_days,
        });
        // The opt-in visual-scanner fingerprint build (off by default); spawned after the
        // first sync populates cards to walk (see `spawn_card_sync`).
        let fingerprint = state
            .config
            .fingerprint_build_enabled
            .then(|| fingerprint_build(state));
        spawn_card_sync(
            state.db.clone(),
            http.clone(),
            state.config.sync_interval_hours,
            state.config.tcgcsv_user_agent.clone(),
            backfill,
            fingerprint,
            SyncSource::from_config(&state.config),
            state.analytics_cache.clone(),
            state.config.database_url.clone(),
        );
    } else {
        tracing::info!("SYNC_ON_STARTUP disabled; skipping card-data import");
        // No sync will run the derived-price passes per tick, so do them once here against
        // the existing catalog — otherwise a foil-★ holding folded by the m..023 migration
        // values at $0 (issue #209) and `m..077`'s precon values never populate.
        spawn_derived_price_passes(state.db.clone(), state.analytics_cache.clone());
        spawn_sealed_exclusives(state.db.clone());
        // Cards already exist from a prior run (no sync this boot); if the operator opted
        // into the fingerprint build, run it against the existing catalogue.
        if state.config.fingerprint_build_enabled {
            spawn_fingerprint_build(state.db.clone(), fingerprint_build(state));
        }
    }

    // A self-host that doesn't build the index imports the prebuilt one from the dataset
    // mirror, so its visual scanner works with **zero** card-image fetches — the whole
    // point of the opt-in operator build. Skipped in dummy mode (offline) and on the
    // builder instance itself (`fingerprint_build_enabled` produces the index locally, so
    // importing would fight the build). Independent of the card sync: it needs no cards,
    // only the tiny hash index. Off via `FINGERPRINT_IMPORT_ENABLED=false`.
    if !state.config.seed_dummy_data
        && state.config.fingerprint_import_enabled
        && !state.config.fingerprint_build_enabled
    {
        spawn_fingerprint_import(state.db.clone(), fingerprint_import(state, http));
    }

    // Secret Lair drop titles aren't in the bulk card API — they're scraped from Scryfall's
    // gallery. The mirror origin re-scrapes daily and serves the fresh snapshot; every other
    // instance imports it from the mirror daily. Both fall back to the committed `sld_drops.json`
    // until the first fetch. Independent of the card sync (the snapshot is tiny and needs no
    // cards). Skipped in dummy mode (offline).
    if !state.config.seed_dummy_data {
        if state.config.mirror_enabled {
            // The origin is the source of truth: scrape Scryfall's gallery directly.
            spawn_sld_scrape(
                state.db.clone(),
                http.clone(),
                state.config.scryfall_user_agent.clone(),
                state.config.sync_interval_hours,
            );
        } else if state.config.sld_drops_import_enabled {
            // Everyone else pulls the origin's snapshot from the mirror.
            spawn_sld_import(
                state.db.clone(),
                http.clone(),
                state.config.dataset_mirror_url.clone(),
                state.config.sync_interval_hours,
            );
        }
    }
}
