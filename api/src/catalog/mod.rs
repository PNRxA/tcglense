//! Game-agnostic card catalog.
//!
//! Holds the registry of supported trading-card games and the entry points for
//! refreshing their card data ([`refresh_all`]) or seeding a dummy offline catalog
//! ([`seed_all`]). Adding a TCG is two steps: add a [`Game`] entry here and route it
//! to a provider in those dispatchers. Everything downstream (entities, handlers,
//! routes, the SPA) is already generic over `game`.

pub(crate) mod capture_state;
pub mod fingerprint_sync;
pub(crate) mod fingerprint_tasks;
pub mod fingerprints;
pub mod images;
pub mod ingest_state;
pub mod keywords;
pub mod precon_values;
pub mod releases;
pub mod rules;
pub mod sealed_exclusives;
pub mod sld_product_dates;
pub(crate) mod sync_schedule;
pub(crate) mod sync_state;

use reqwest::Client;
use sea_orm::{ConnectionTrait, DatabaseBackend, DatabaseConnection};
use serde::Serialize;

/// Static metadata describing a supported game (serialised to the SPA).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct Game {
    /// Stable id slug used in URLs and the `game` column, e.g. `"mtg"`.
    #[schema(value_type = String)]
    pub id: &'static str,
    #[schema(value_type = String)]
    pub name: &'static str,
    #[schema(value_type = String)]
    pub publisher: &'static str,
    /// Upstream data source, shown as attribution in the UI.
    #[schema(value_type = String)]
    pub data_source: &'static str,
}

/// Every game the app knows about.
pub const GAMES: &[Game] = &[Game {
    id: crate::scryfall::GAME,
    name: "Magic: The Gathering",
    publisher: "Wizards of the Coast",
    data_source: "Scryfall",
}];

/// Look up a game by its id slug.
pub fn find(id: &str) -> Option<&'static Game> {
    GAMES.iter().find(|game| game.id == id)
}

/// Refresh catalog data for every supported game from its provider. For MTG this
/// covers the Scryfall card sync and, on top of it, the TCGCSV sealed-product sweep
/// (both version-gated, so an unchanged tick is cheap). `tcgcsv_user_agent` is the
/// descriptive UA TCGCSV requires; `source` decides whether each provider's dataset is
/// pulled from the upstream service or a TCGLense mirror (see [`crate::datasets`]). A
/// failure for one game/source is logged and does not abort the others.
///
/// Returns whether **every provider dataset pass succeeded** (a version-gated skip is a
/// success). The sync loop records a completed tick — and with it the boot deferral and
/// the full-interval sleep — only on `true`; an errored pass must instead retry soon,
/// and must never persist a completion a restart would then defer against (a tick that
/// imported nothing while stamping "complete" would freeze the catalog for a full
/// interval with no operator lever — the review finding on the 2026-08 outage fix).
/// The derived-price passes (foil enrichment/folds, precon values, SLD dates) stay
/// log-only: they read data already in the DB, so the next successful tick re-derives
/// them; only the passes that pull *upstream* data feed the flag.
pub async fn refresh_all(
    db: &DatabaseConnection,
    client: &Client,
    tcgcsv_user_agent: &str,
    source: &crate::datasets::SyncSource,
) -> bool {
    let mut providers_succeeded = true;
    for game in GAMES {
        match game.id {
            crate::scryfall::GAME => {
                // The four Scryfall datasets below (cards, rulings, art tags, oracle tags)
                // each read one entry out of the same small bulk-data catalog. Fetch it
                // once and lend it to all four: one request per tick instead of four
                // identical ones, so a transport blip has a quarter as many chances to cost
                // a dataset its whole sync interval — the expected loss is unchanged (one
                // failure now skips four datasets instead of one skipping one), but the
                // failure events are a quarter as many and so is the load on Scryfall.
                //
                // A failed fetch skips all four: none of them can resolve a download URL
                // without it. It deliberately does *not* mark `ingest_state` errors — no
                // import was attempted, so each dataset stays legitimately `complete` at
                // its current version and the next tick's version gates short-circuit
                // normally instead of forcing an unnecessary full re-download.
                let catalog = match crate::scryfall::client::BulkCatalog::fetch(
                    client,
                    &source.scryfall_bulk_data_url(),
                )
                .await
                {
                    Ok(catalog) => Some(catalog),
                    Err(err) => {
                        // `?err` not `%err`: the Debug chain carries the underlying
                        // cause (connect refused / timed out / DNS), which the Display
                        // form flattens to an undiagnosable "error sending request".
                        tracing::error!(
                            game = game.id,
                            error = ?err,
                            "scryfall bulk catalog fetch failed; skipping its datasets this tick"
                        );
                        providers_succeeded = false;
                        None
                    }
                };
                if let Some(catalog) = &catalog
                    && let Err(err) = crate::scryfall::refresh(db, client, source, catalog).await
                {
                    tracing::error!(game = game.id, error = %err, "card data refresh failed");
                    providers_succeeded = false;
                }
                // Copy each foil-★ variant's foil price onto its nonfoil base card (issue
                // #209), so a consolidated foil holding values correctly. Runs every tick —
                // even when the version-gated import above was skipped — before the daily
                // snapshot (`snapshot_all`), so the enriched price lands in history too.
                match crate::scryfall::enrich_foil_variant_prices(db).await {
                    Ok(rows) if rows > 0 => {
                        tracing::info!(game = game.id, rows, "enriched foil-variant base prices")
                    }
                    Ok(_) => {}
                    Err(err) => tracing::error!(
                        game = game.id,
                        error = %err,
                        "foil-variant price enrichment failed"
                    ),
                }
                // Recompute which foil-★ variants are folded onto their nonfoil base for
                // display (`cards.folded_onto_id`). Runs right after the enrichment above —
                // same pairs, same tick — so a newly-imported star is hidden from the grids
                // in the same pass that gives its base the foil price.
                crate::tasks::refresh_foil_variant_folds(db).await;
                // Card rulings ("Notes and Rules Information", issue #522): official
                // clarifications keyed by oracle_id. Runs after the card sync so it can
                // scope rulings to stored cards' gameplay ids; version-gated independently,
                // so an unchanged tick is skipped.
                if let Some(catalog) = &catalog
                    && let Err(err) =
                        crate::scryfall::rulings::refresh(db, client, source, catalog).await
                {
                    tracing::error!(game = game.id, error = %err, "card rulings refresh failed");
                    providers_succeeded = false;
                }
                // Tagger art tags (issue #140): community "what's in the artwork" labels
                // keyed by illustration_id, behind the `art:` search filter. Runs after
                // the card sync so taggings scope to stored artworks; version-gated
                // independently, so an unchanged tick is skipped.
                if let Some(catalog) = &catalog
                    && let Err(err) =
                        crate::scryfall::tags::refresh::<crate::scryfall::tags::ArtTags>(
                            db, client, source, catalog,
                        )
                        .await
                {
                    tracing::error!(game = game.id, error = %err, "art tags refresh failed");
                    providers_succeeded = false;
                }
                // Tagger oracle tags (issue #760): community "what does this card do"
                // labels keyed by oracle_id, behind the `otag:` / `function:` search
                // filters. The art-tag engine over another kind: runs after the card sync
                // so taggings scope to stored cards; version-gated independently in its
                // own `(mtg, oracle_tags)` row, so an unchanged tick is skipped.
                if let Some(catalog) = &catalog
                    && let Err(err) = crate::scryfall::tags::refresh::<
                        crate::scryfall::tags::OracleTags,
                    >(db, client, source, catalog)
                    .await
                {
                    tracing::error!(game = game.id, error = %err, "oracle tags refresh failed");
                    providers_succeeded = false;
                }
                // The Commander Spellbook combo database (issue #683): which cards go
                // infinite together, keyed by oracle_id. Its own document with its own
                // conditional-GET version gate (an unchanged day is one 304), pulled from
                // the mirror's compact snapshot — or, on the origin, the upstream export.
                // **Deliberately not in the providers flag**: the dataset is optional (its
                // own off-switch, and the reads degrade to `available: false`), and its
                // mirror source legitimately answers 404 until the origin has completed an
                // import — an origin still on a pre-#683 build, or one that opted out. Were
                // that fatal, every self-host behind such an origin would never record a
                // completed tick: hourly full retries, no boot deferral, and on a fresh
                // install neither the price backfill nor the fingerprint build ever
                // spawned. So a failure is logged, left in `ingest_state` (status `error`,
                // retried next tick) and otherwise stands aside — the sld-drops /
                // fingerprint-import stance for the other two origin-derived datasets.
                if let Err(err) = crate::spellbook::refresh(db, client, source).await {
                    tracing::error!(game = game.id, error = %err, "combo database refresh failed");
                }
                // Sealed products (TCGCSV). Runs after the card sync so cards exist for
                // the later historic price backfill to join against.
                if let Err(err) =
                    crate::tcgcsv::ingest::refresh(db, client, tcgcsv_user_agent, source).await
                {
                    tracing::error!(game = game.id, error = %err, "product data refresh failed");
                    providers_succeeded = false;
                }
                // Sealed-product contents (MTGJSON): which sealed products each card is
                // found in / can be pulled from. Runs last, after both cards + products
                // exist to resolve its Scryfall-id / TCGplayer-id references against.
                if let Err(err) = crate::mtgjson::ingest::refresh(db, client, source).await {
                    tracing::error!(game = game.id, error = %err, "sealed-contents refresh failed");
                    providers_succeeded = false;
                }
                // Preconstructed-deck values (`precon_decks.price_cents`), folded from the
                // live card prices. Runs after the sealed-contents sync above (which owns
                // the precon rebuild, and leaves the column NULL) and every tick — even
                // when the version-gated syncs were skipped — because card prices move on
                // ticks the precon tables don't (see `catalog::precon_values`).
                crate::tasks::refresh_precon_values(db).await;
                // Booster exclusivity (`sealed_contents.exclusive`), the cross-product
                // "only this family's boosters pull this card" split. Runs after the
                // contents sync (which owns the rebuild, and leaves the column `false`)
                // and every tick — even when the version-gated syncs were skipped —
                // because the judgement also reads `products.product_type`, which the
                // TCGCSV sweep moves independently (see `catalog::sealed_exclusives`).
                crate::tasks::refresh_sealed_exclusives(db, game.id).await;
                // Secret Lair per-product release dates, derived from each product's own
                // contents (its `contains` cards' modal release date). Runs after the contents
                // sync so the rows exist to read, and every tick — even when the version-gated
                // syncs above were skipped — so a card-date change or newly-ingested contents
                // re-stamps. TCGCSV files every SLD drop under one group with a single rolling
                // `publishedOn`, so without this SLD products can't be ordered by release date
                // (see `sld_product_dates`).
                match crate::catalog::sld_product_dates::restamp_from_contents(db).await {
                    Ok(changed) if changed > 0 => tracing::info!(
                        game = game.id,
                        changed,
                        "restamped Secret Lair product release dates from contents"
                    ),
                    Ok(_) => {}
                    Err(err) => tracing::error!(
                        game = game.id,
                        error = %err,
                        "Secret Lair product date restamp failed"
                    ),
                }
            }
            other => {
                tracing::warn!(game = other, "no data provider wired for game; skipping");
            }
        }
    }
    // After every game's passes, so after the tick's last writer of `cards` (the arm above's
    // upsert, foil-price enrichment and foil fold): refresh its stats + visibility map, which
    // the partial upsert otherwise leaves stale until a >20% churn wakes autovacuum.
    maintain_cards(db).await;
    providers_succeeded
}

/// Capture today's daily price snapshot for every supported game, then refresh the
/// history tables' planner stats ([`maintain_price_history`]).
///
/// Runs on every sync tick **after** [`refresh_all`], reading the already-committed
/// `cards` rows rather than the streaming import — so the daily series stays
/// continuous even when [`refresh_all`] is version-gated and skips the import (it
/// just records today's date with the last-known prices).
pub async fn snapshot_all(db: &DatabaseConnection) {
    capture_snapshots(db).await;

    // Refresh the price-history tables' planner stats + visibility map now that the
    // capture has appended today's rows, so the collection analytics reads stay fast.
    maintain_price_history(db).await;
}

/// The capture half of [`snapshot_all`]: upsert today's `(game, entity, as_of_date)` price
/// rows from the live price columns, without the follow-up `VACUUM (ANALYZE)`. The sync
/// tick also runs this **before** [`refresh_all`] as insurance — securing today's history
/// row with the last-known prices up front, so a killed, OOM'd, or hung import can no
/// longer cost the day's snapshot (the 2026-08 outage); the history upsert's changed-guard
/// makes the post-refresh re-capture touch only rows whose prices actually moved. A failure
/// for one game is logged and does not abort the others. Each table's capture that returns
/// `Ok` is then stamped complete ([`capture_state`]) — the day a whole-day-slice reader (the
/// market trends) may take as its latest, since the batched upsert is not one transaction.
pub async fn capture_snapshots(db: &DatabaseConnection) {
    let as_of_date = crate::scryfall::format_date(chrono::Utc::now().date_naive());
    for game in GAMES {
        match game.id {
            crate::scryfall::GAME => {
                // Cards.
                match crate::scryfall::snapshot_prices(db, game.id, &as_of_date).await {
                    Ok(rows) => {
                        tracing::info!(
                            game = game.id,
                            rows,
                            as_of = %as_of_date,
                            "captured daily card price snapshot"
                        );
                        capture_state::record_completed(
                            db,
                            game.id,
                            capture_state::CARD_CAPTURE,
                            &as_of_date,
                            rows,
                        )
                        .await;
                    }
                    Err(err) => {
                        tracing::error!(game = game.id, error = %err, "card price snapshot failed")
                    }
                }
                // Sealed products.
                match crate::tcgcsv::price_history::snapshot_prices(db, game.id, &as_of_date).await
                {
                    Ok(rows) => {
                        tracing::info!(
                            game = game.id,
                            rows,
                            as_of = %as_of_date,
                            "captured daily product price snapshot"
                        );
                        capture_state::record_completed(
                            db,
                            game.id,
                            capture_state::PRODUCT_CAPTURE,
                            &as_of_date,
                            rows,
                        )
                        .await;
                    }
                    Err(err) => {
                        tracing::error!(game = game.id, error = %err, "product price snapshot failed")
                    }
                }
            }
            other => {
                tracing::warn!(game = other, "no price snapshot wired for game; skipping");
            }
        }
    }
}

/// Refresh the price-history tables' planner statistics and visibility map after a
/// capture (**Postgres only**), so the collection analytics reads — value-history,
/// movers, and the per-card price chart — keep the per-entity index-seek plan and stay
/// index-only.
///
/// Why this is needed and not left to autovacuum: the daily capture inserts one row per
/// priced entity into a multi-million-row, never-pruned table, and Postgres's default
/// autovacuum triggers are *scale-factor* based, so on a table that large they only fire
/// after ~0.1–0.2·N changes — months of daily captures (`m…053` lowers those thresholds as
/// a backstop). Until an autovacuum runs, two things degrade the analytics reads:
/// stale stats make the planner demote `{card,product}_id IN (…owned…)` from a per-entity
/// index seek to an in-memory filter that scans the whole game's date window (measured on
/// an 18M-row Postgres 16 repro: a 30-day, 956-card value-history read went 6.7 s → 0.16 s
/// after `ANALYZE`), and a stale visibility map turns the covering index's index-only scan
/// into per-row heap-visibility fetches (the churned-VM cliff `m…031` warns about). A
/// `VACUUM (ANALYZE)` right here fixes both.
///
/// It rides the sync tick's leader lock (so only one replica runs it), takes only a
/// `SHARE UPDATE EXCLUSIVE` lock (never blocks readers/writers), and — because `as_of_date`
/// grows monotonically so each day's rows append at the heap's tail — normally scans just
/// that fresh tail. `VACUUM` cannot run inside a transaction; `execute_unprepared` runs it
/// autocommit. A failure is logged and never aborts the tick. A no-op on SQLite (single
/// writer, no MVCC visibility map; its planner stats are a deliberate non-goal).
pub async fn maintain_price_history(db: &DatabaseConnection) {
    // Both never-pruned history tables the capture just wrote to.
    vacuum_analyze(
        db,
        &["card_price_history", "product_price_history"],
        "refreshed price-history stats + visibility map",
        "post-capture VACUUM (ANALYZE) failed",
    )
    .await;
}

/// Refresh the planner statistics and visibility map of the tables the sealed-contents
/// sync rebuilds **wholesale** (**Postgres only**), right after its rebuild transaction
/// commits.
///
/// For `sealed_contents` this is **not** the last word on its visibility map: the same tick
/// then runs the exclusivity stamp (`tasks::refresh_sealed_exclusives`), whose `UPDATE`
/// re-stamps every exclusive row the rebuild wrote as `false` and clears the all-visible bit
/// on the pages it touches — so the stamp re-vacuums the table itself
/// ([`maintain_sealed_contents`]). This pass still matters for it: it supplies the fresh stats
/// the stamp's own reads plan against, and it is what remains if the stamp fails.
///
/// Why this is needed and different from [`maintain_price_history`]'s case: that table is
/// append-only and the problem is a slow autovacuum trigger. Here the rebuild is a
/// `DELETE`-everything + `INSERT`-everything inside one transaction, so at commit the dead
/// tuples are *the entire previous table* — several hundred thousand rows for
/// `sealed_contents` alone — and every page's visibility bit is cleared. Postgres is then
/// planning against statistics describing rows that no longer exist. That is precisely the
/// state the product page's reads are most sensitive to: the manifest's
/// `(game, product_id)` seeks, the booster odds' `sealed_packs`/`booster_sheets` lookups,
/// and the precon browse's facets all degrade from index seeks into scans, and a stale
/// visibility map turns every index-only scan into per-row heap fetches.
///
/// Called from `mtgjson::ingest::refresh_inner` rather than from the tick, so it runs
/// **only on a tick that actually rebuilt** — the ETag/fallback/SLD/derivation gate returns
/// before the transaction on an unchanged file, and a no-op tick should pay nothing. It
/// inherits the tick's leader lock and deadline for free. Children before parents, matching
/// the delete order. `VACUUM` cannot run inside a transaction; `execute_unprepared` runs it
/// autocommit, and it takes only `SHARE UPDATE EXCLUSIVE` so it never blocks the catalog
/// reads. A failure is logged and never fails the sync. A no-op on SQLite (single writer,
/// no MVCC visibility map; its planner stats are a deliberate non-goal — several search
/// leaves are tuned for a statistics-free planner).
pub async fn maintain_sealed_tables(db: &DatabaseConnection) {
    // Every table the rebuild transaction empties and refills.
    vacuum_analyze(
        db,
        &[
            "sealed_packs",
            "booster_sheets",
            "booster_configs",
            "precon_deck_cards",
            "precon_decks",
            "sealed_components",
            "sealed_contents",
        ],
        "refreshed sealed-table stats + visibility map",
        "post-rebuild VACUUM (ANALYZE) failed",
    )
    .await;
}

/// Re-vacuum `sealed_contents` after the booster-exclusivity stamp changed rows
/// (**Postgres only**). Called by `tasks::refresh_sealed_exclusives` — the one wrapper both
/// the sync tick and the no-sync boot one-shot go through — only when the stamp reports
/// `changed > 0`, so the steady state issues nothing.
///
/// Why: the rebuild writes the column's `false` default, so every rebuild is followed by a
/// full re-stamp — an `UPDATE` of every exclusive row (69,443 on the real catalog, scattered
/// across the heap) seconds after [`maintain_sealed_tables`] set the visibility map.
/// Reproduced through this code path on a local Postgres 16 with the real catalog (1,402,481
/// rows): 20,734 of 20,734 pages all-visible before the stamp, **2,453** after. Autovacuum
/// does not fire (69k dead tuples is far under the default 20% scale factor of a 1.4M-row
/// table), so the map stayed that way until the next rebuild — which re-stamps again — and
/// every index-only scan of the table paid one heap fetch per row: the release calendar's
/// `contains` lookup read **816** pages cold (809 of them heap fetches) for a
/// `2025-09-01..2026-03-31` window and **2,050** for `2022-02-03..2022-12-04`. This
/// `VACUUM (ANALYZE)` (0.44 s there) takes them to **23** and **173**.
///
/// Same contract as the other `maintain_*` passes: `SHARE UPDATE EXCLUSIVE` only, autocommit,
/// a failure is a `warn` and never fails the caller; a no-op on SQLite.
pub(crate) async fn maintain_sealed_contents(db: &DatabaseConnection) {
    vacuum_analyze(
        db,
        &["sealed_contents"],
        "refreshed sealed_contents stats + visibility map after the exclusivity stamp",
        "post-stamp VACUUM (ANALYZE) failed",
    )
    .await;
}

/// Refresh `cards`' planner statistics and visibility map once per sync tick
/// (**Postgres only**), called at the end of [`refresh_all`] — after its last writer of
/// `cards` (the Scryfall upsert, the foil-variant price enrichment and the foil-variant
/// fold; nothing later in the tick writes the table).
///
/// Why: the daily upsert rewrites only the rows that changed (`scryfall::ingest`'s
/// `upsert_changed_guard`), and default autovacuum fires only at 20% dead tuples, so any
/// day's churn under that leaves the visibility map stale until a later, bigger day. Every
/// index-only scan of `cards` then pays heap fetches. Simulated on a local Postgres 16 with
/// the real catalog (111,109 cards, cold cache): after rewriting 10% of the rows (no
/// autovacuum triggered) only 12,829 of 25,529 pages were all-visible, the existing
/// index-only scan behind `scryfall::subtypes::sets_with_subtypes` (`/sets` and the release
/// calendar) went from **25 → 6,935** page reads (9,509 heap fetches), and `m..088`'s
/// covering scan for the calendar's Secret Lair drops from **17 → 184** (1,403 heap fetches).
/// A `VACUUM (ANALYZE) cards` after that churn (3.1 s cold) restored both (25 / 21 reads).
///
/// Unconditional per tick: no "rows were written" signal reaches here without threading new
/// return values through the providers, and a `VACUUM` skips all-visible pages, so a tick
/// that changed nothing pays roughly the `ANALYZE` sample. It runs inside the tick body, so it
/// inherits the leader lock and the deadline, and it sits before `snapshot_all` (which only
/// reads `cards`). Same contract as the other `maintain_*` passes: `SHARE UPDATE EXCLUSIVE`
/// only, autocommit, a failure is a `warn` and never fails the tick; a no-op on SQLite.
pub(crate) async fn maintain_cards(db: &DatabaseConnection) {
    vacuum_analyze(
        db,
        &["cards"],
        "refreshed cards stats + visibility map",
        "post-sync VACUUM (ANALYZE) of cards failed",
    )
    .await;
}

/// Make sure a wholesale-swap transaction's commit **flushes its WAL locally** (**Postgres
/// only**; a no-op on SQLite), so the [`vacuum_analyze`] its caller runs right after the commit
/// can mark the new pages all-visible. Call it first thing inside the swap transaction (the
/// setting is transaction-local, and never leaks onto the pooled connection).
///
/// Why: under `synchronous_commit = off` (a cluster default some deployments and benchmark
/// rigs choose) `COMMIT` returns before its WAL record is flushed, and until it is, `VACUUM`
/// may not set the rows' commit hint bits — so it can't mark a single page of the just-loaded
/// table all-visible (`lazy_scan_prune`'s async-commit rule). Reproduced on a Postgres 16 with
/// `synchronous_commit = off` through the real sync: every swapped table's post-swap `VACUUM`
/// ran and left `relallvisible = 0` (`card_art_tags` 0 of 11,254 pages); the same `VACUUM`
/// issued a moment later set all 3,097 of `card_rulings`' pages. One flush per swap costs
/// nothing next to the swap itself.
///
/// It only ever raises `off` to `local`: `local` is exactly the flush `VACUUM` needs and never
/// waits on a synchronous standby (`on` would, and could hang the swap behind a standby that
/// is down), and any other setting — `local`, `remote_write`, `on`, `remote_apply` — already
/// flushes locally, so the operator's stricter choice is left untouched.
pub(crate) async fn commit_swap_synchronously<C: ConnectionTrait>(
    txn: &C,
) -> Result<(), sea_orm::DbErr> {
    if txn.get_database_backend() == DatabaseBackend::Postgres {
        txn.execute_unprepared(
            "SELECT set_config('synchronous_commit', 'local', true) \
             WHERE current_setting('synchronous_commit') = 'off'",
        )
        .await?;
    }
    Ok(())
}

/// The one Postgres-only `VACUUM` + `ANALYZE` loop behind every `maintain_*` pass — and behind
/// the wholesale-swap ingests (`scryfall::tags::store`, `scryfall::rulings`,
/// `spellbook::ingest::replace_combos`), which call it right after their swap transaction
/// commits: each table in turn, `refreshed` logged at `info` on success, `failed` at `warn` on
/// error — never propagated, so maintenance can't fail the sync that calls it. `VACUUM` cannot
/// run inside a transaction; `execute_unprepared` runs it autocommit, so callers pass the
/// plain connection, never a transaction. A no-op on SQLite (single writer, no MVCC visibility
/// map; its planner stats are a deliberate non-goal). `tables` are fixed literals or entity
/// table names, so the `format!` carries no untrusted input.
pub(crate) async fn vacuum_analyze(
    db: &DatabaseConnection,
    tables: &[&str],
    refreshed: &str,
    failed: &str,
) {
    if db.get_database_backend() != DatabaseBackend::Postgres {
        return;
    }
    // Every `VACUUM` first, then every `ANALYZE` — not `VACUUM (ANALYZE)` table by table. An
    // `ANALYZE` commits a transaction (its `pg_statistic` rows); on a cluster running
    // `synchronous_commit = off` that commit's WAL is not yet flushed when the next table's
    // `VACUUM` starts, and the commit LSN Postgres checks before setting a tuple's hint bits is
    // kept per *group* of transaction ids, so the swap's own (already flushed) rows can share a
    // group with that later, unflushed `ANALYZE` — and that `VACUUM` then marks no page
    // all-visible. Reproduced on Postgres 16 with a two-table swap: `VACUUM a; ANALYZE a;
    // VACUUM b` left `b` at 0 of 1 all-visible pages, `VACUUM a; VACUUM b; ANALYZE …` at 1 of 1.
    // A plain `VACUUM` assigns no transaction id, so the first pass can't poison the next.
    let mut vacuumed = Vec::with_capacity(tables.len());
    for &table in tables {
        match db.execute_unprepared(&format!("VACUUM \"{table}\"")).await {
            Ok(_) => vacuumed.push(table),
            Err(err) => tracing::warn!(table, error = %err, "{failed}"),
        }
    }
    for table in vacuumed {
        match db.execute_unprepared(&format!("ANALYZE \"{table}\"")).await {
            Ok(_) => tracing::info!(table, "{refreshed}"),
            Err(err) => tracing::warn!(table, error = %err, "{failed}"),
        }
    }
}

/// Seed a dummy offline catalog for every supported game. Mirrors [`refresh_all`]
/// but takes no HTTP client — seeding never touches the network — and dispatches per
/// game to its provider's offline seeder. A failure for one game is logged and does
/// not abort the others.
pub async fn seed_all(db: &DatabaseConnection) {
    for game in GAMES {
        let result = match game.id {
            crate::scryfall::GAME => match crate::scryfall::seed(db).await {
                // The dummy combos ride the dummy cards' oracle ids, so they seed after.
                Ok(()) => crate::spellbook::dummy::seed(db).await,
                Err(err) => Err(err),
            },
            other => {
                tracing::warn!(game = other, "no dummy seeder wired for game; skipping");
                continue;
            }
        };
        if let Err(err) = result {
            tracing::error!(game = game.id, error = %err, "dummy catalog seed failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tick whose provider fetches all fail must report failure, so the sync loop
    /// retries soon and never records a completion the boot deferral would then wait
    /// out — a tick that imported nothing while stamping "complete" would freeze the
    /// catalog for a full interval with restarts as no-ops (the review's confirmed
    /// finding on the 2026-08 outage fix).
    #[tokio::test]
    async fn refresh_all_reports_failure_when_no_provider_is_reachable() {
        let db = crate::test_support::migrated_memory_db().await;
        let client = Client::new();
        // A mirror origin nothing listens on: every dataset fetch fails fast, offline.
        let source = crate::datasets::SyncSource::new(false, "http://127.0.0.1:9");
        assert!(!refresh_all(&db, &client, "tcglense-tests", &source).await);
    }

    /// The `VACUUM (ANALYZE)` passes are Postgres-only: on SQLite each is a silent no-op,
    /// including the post-stamp one on its `changed > 0` path (the steady-state `changed ==
    /// 0` path and `maintain_cards` also run inside the `refresh_all` test above).
    #[tokio::test]
    async fn maintenance_passes_are_noops_on_sqlite() {
        use crate::entities::prelude::SealedContent;
        use crate::entities::sealed_content;
        use sea_orm::sea_query::Expr;
        use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};

        let db = crate::test_support::migrated_memory_db().await;
        seed_all(&db).await;
        let exclusive = || {
            SealedContent::find()
                .filter(sealed_content::Column::Exclusive.eq(true))
                .count(&db)
        };
        let stamped = exclusive().await.unwrap();

        // Drift every flag to `true` so the tick's stamp has rows to change (it clears what
        // the derivation doesn't flag) and takes the re-vacuum branch.
        let drifted = SealedContent::update_many()
            .col_expr(sealed_content::Column::Exclusive, Expr::value(true))
            .exec(&db)
            .await
            .unwrap()
            .rows_affected;
        assert!(
            drifted > stamped,
            "the dummy catalog has unflagged contents rows to drift"
        );
        crate::tasks::refresh_sealed_exclusives(&db, crate::scryfall::GAME).await;
        assert_eq!(
            exclusive().await.unwrap(),
            stamped,
            "the stamp restores the derived flags"
        );

        maintain_cards(&db).await;
        maintain_sealed_contents(&db).await;
        maintain_sealed_tables(&db).await;
        maintain_price_history(&db).await;
    }
}
