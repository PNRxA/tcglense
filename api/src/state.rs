use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use sea_orm::{ConnectionTrait, DatabaseConnection};

use crate::analytics_cache::AnalyticsCache;
use crate::auth::password::hash_password;
use crate::captcha::Captcha;
use crate::catalog::fingerprints::FingerprintIndex;
use crate::catalog::images::{ImageBucket, ImageCache};
use crate::collection_import::ProviderSettings;
use crate::collection_import::jobs::ImportQueue;
use crate::config::Config;
use crate::currency::CurrencyRates;
use crate::email::Emailer;
use crate::error::AppError;
use crate::handlers::catalog::almanac::AlmanacCache;
use crate::handlers::catalog::artist_stats::ArtistStatsCache;
use crate::handlers::catalog::commander_stats::CommanderStatsCache;
use crate::handlers::catalog::product_index_cache::ProductCardIndexCache;
use crate::handlers::catalog::reprints::ReprintStatsCache;
use crate::handlers::catalog::trends::MarketTrendsCache;
use crate::handlers::collection::{AnchorSeeks, PreconCatalogCache};
use crate::handlers::precons::stats::PreconStatsCache;
use crate::handlers::spa::SpaDocuments;
use crate::handlers::tools::play::registry::PlayRegistry;
use crate::print_assistant::PrintAssistant;
use crate::ratelimit::{AuthRateLimiter, SpendLimiter, UserRateLimiter};

/// The fixed plaintext whose Argon2 hash backs the login timing-equalizer (see
/// `dummy_password_hash`). Its value is irrelevant to security — only the cost of
/// verifying against its hash matters — but it is the one canonical constant so
/// production and the test harness stay identically wired.
const TIMING_EQUALIZER_PLAINTEXT: &str = "tcglense-timing-equalizer";

/// Shared, cheaply-clonable application state passed to every handler.
#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
    pub config: Arc<Config>,
    /// Precomputed Argon2 hash of a fixed dummy password, used by login to
    /// equalize timing on the user-not-found path (mitigating user enumeration).
    /// Computed once at startup so the request path can never degrade to a
    /// fast no-op if hashing were to fail.
    pub dummy_password_hash: Arc<str>,
    /// Lazy cache + downloader for card images (disk, object-storage bucket, or
    /// pass-through in CDN mode).
    pub images: Arc<ImageCache>,
    /// Shared outbound HTTP client for request-path provider calls (e.g. importing a
    /// collection from Archidekt). Follows redirects and carries the app User-Agent;
    /// `reqwest::Client` is internally reference-counted, so cloning it is cheap.
    pub http: reqwest::Client,
    /// Dedicated client for price-alert notifications (Discord webhooks + Telegram), built
    /// with redirects **disabled** and a whole-request timeout. Kept separate from `http`
    /// (which follows redirects and has no overall timeout) because a Discord webhook URL is
    /// user-supplied: disabling redirects means a host-allow-listed URL can't bounce to an
    /// internal service (SSRF), and the timeout means a hung endpoint can't stall a send.
    pub notify_http: reqwest::Client,
    /// Daily USD exchange rates for display conversion, fetched lazily and shared across
    /// requests. The service keeps its last good snapshot through provider outages.
    pub currency_rates: Arc<CurrencyRates>,
    /// Background queue + per-provider rate limiters for collection imports/syncs (they run
    /// asynchronously because the provider rate limits make them slow).
    pub imports: Arc<ImportQueue>,
    /// Outbound transactional email (verification / password-reset links); a
    /// logging no-op when no provider key is configured.
    pub email: Arc<Emailer>,
    /// CAPTCHA verifier for the auth endpoints; a pass-through when no key is set.
    pub captcha: Arc<Captcha>,
    /// Per-IP rate limiters for the auth endpoints (in-memory, or Redis-backed when
    /// `REDIS_URL` is configured; see [`crate::ratelimit::AuthRateLimiter`]).
    pub rate_limiters: Arc<AuthRateLimiter>,
    /// Per-user rate limiters for the authenticated API surface (collection + `me`),
    /// keyed by the access-token user id (in-memory, or Redis-backed; see
    /// [`crate::ratelimit::UserRateLimiter`]).
    pub user_rate_limiters: Arc<UserRateLimiter>,
    /// Version-keyed response cache for the collection analytics pair
    /// (value-history / movers) — Redis-backed when configured, else in-process;
    /// see [`crate::analytics_cache::AnalyticsCache`].
    pub analytics_cache: Arc<AnalyticsCache>,
    /// Runs the collection analytics reads' per-holding anchor queries, split by item id, and
    /// bounds them all at half the DB pool. See `crate::handlers::collection::anchor_seeks`.
    pub anchor_seeks: Arc<AnchorSeeks>,
    /// Process-local memo for a sealed product's folded card index, with single-flight
    /// coalescing — `/products/{id}/cards` and `/products/{id}/cards/sections` build the
    /// same index from the same rows and the SPA calls them together, so without this a
    /// cold product page computes it twice, concurrently. See
    /// [`crate::handlers::catalog::product_index_cache`].
    pub product_card_index: Arc<ProductCardIndexCache>,
    /// Process-local memo of every precon's decklist folded by gameplay identity — the
    /// caller-independent side of the collection's "what can I build" ranking, keyed on the
    /// precon tables' rebuild and the game's price epoch. See
    /// `crate::handlers::collection::buildable`.
    pub precon_catalog: Arc<PreconCatalogCache>,
    /// Process-local memo of the catalog-wide market trends: one computation per game and
    /// window, keyed on the game's price epoch. See `crate::handlers::catalog::trends`.
    pub market_trends: Arc<MarketTrendsCache>,
    /// Process-local memo of the precon catalog stats: one body per game, keyed on the price
    /// epoch and the precon tables' rebuild. See `crate::handlers::precons::stats`.
    pub precon_stats: Arc<PreconStatsCache>,
    /// Process-local memo of the catalog almanac's four bodies: one computation per game,
    /// keyed on the game's price epoch. See `crate::handlers::catalog::almanac`.
    pub almanac: Arc<AlmanacCache>,
    /// Process-local memo of the reprint statistics: one body per game, keyed on the game's
    /// price epoch. See `crate::handlers::catalog::reprints`.
    pub reprint_stats: Arc<ReprintStatsCache>,
    /// Process-local memo of each game's commander landscape, keyed on its price epoch. See
    /// `crate::handlers::catalog::commander_stats`.
    pub commander_stats: Arc<CommanderStatsCache>,
    /// The live **play tables**: every online room with a socket on it, plus the state the
    /// socket loop mutates. Process-local by design — a table is a live conversation between
    /// the tabs connected to *this* instance, and the authoritative copy is written back to
    /// `play_rooms.state` by a background sweeper rather than read per action. See
    /// [`crate::handlers::tools::play::registry`].
    pub play: Arc<PlayRegistry>,
    /// The paired devices' long-poll wake-ups keyed by **device id** (`crate::devices::signals`):
    /// an enqueue on this instance ends the target printer's `jobs/next?wait=` at once, a card
    /// sent or cleared the target card display's `state?wait=`, and an
    /// unpair or a password reset ends any kind's waiting poll. Empty unless a device feature
    /// is on.
    pub device_signals: Arc<crate::devices::signals::Signals>,
    /// The life counter's long-poll wake-ups keyed by **life session id**: every life core
    /// that changes what a paired life counter shows wakes it after its commit
    /// (`handlers::tools::life::notify_changed`). Empty unless a device is waiting.
    pub life_signals: Arc<crate::devices::signals::Signals>,
    /// The visual scanner's in-memory perceptual-hash match index. Empty until loaded
    /// from the `card_fingerprint` table at startup (and rebuilt after each build /
    /// sync pass) by [`crate::tasks`]. Read behind the lock — each scan clones the
    /// inner `Arc` and matches against it without holding the lock (see
    /// [`Self::fingerprint_index`]); a rebuild swaps the inner `Arc` wholesale.
    pub fingerprint_index: Arc<RwLock<Arc<FingerprintIndex>>>,
    /// Process-local memo of the catalog artist & art-tag statistics, keyed on the game's
    /// catalog epoch. See `crate::handlers::catalog::artist_stats`.
    pub artist_stats: Arc<ArtistStatsCache>,
    /// Startup gate: `true` once the boot-time schema migrations have finished, so the
    /// router may serve application traffic. `main.rs` binds the TCP listener *before*
    /// running migrations (so `/api/health` answers within the platform's health-check
    /// window even when a large migration takes minutes), flips this to `false` for that
    /// window, then back to `true` when `Migrator::up` completes. While it is `false` the
    /// startup gate keeps liveness up, drains readiness, and 503s every other request so
    /// no handler runs against a half-migrated schema (see [`crate::build_router`]).
    /// Defaults to `true` so the test/lib harnesses — which build state over an
    /// already-migrated DB — serve immediately with the gate open.
    pub migrations_complete: Arc<AtomicBool>,
    /// The SPA document service (`handlers::spa`): the cached shell + render permits, when
    /// the API serves documents (`WEB_ROOT` or `WEB_SHELL_URL`); `None` = it serves none.
    pub spa: Option<Arc<SpaDocuments>>,
    /// The print assistant's running half (its clients to Claude and ElevenLabs, and what bounds
    /// them); `None` while `PRINT_ASSISTANT_ENABLED` is off.
    pub print_assistant: Option<Arc<PrintAssistant>>,
    /// The spend caps in front of those paid services. Unlike the rate limiters it fails
    /// closed (see `ratelimit`'s `spend` module).
    pub spend: Arc<SpendLimiter>,
}

impl AppState {
    /// Assemble the shared state from its already-built dependencies, owning the
    /// wiring that must stay identical between production (`main.rs`) and the
    /// security-test harness: the precomputed timing-equalizer hash, the on-disk
    /// image cache rooted at `DATA_DIR/images`, and the background import queue.
    ///
    /// `http` follows redirects (provider data/import calls); `image_http` disables
    /// them (the image proxy). `redis` is the optional shared Redis connection
    /// backing the rate limiters (`Some` only when `REDIS_URL` is set and Redis was
    /// reachable at boot; `None` = in-memory / per-process). Returns `Err` only if
    /// hashing the timing-equalizer constant fails (or the image bucket's URL can't be
    /// built), so callers `.expect` it at startup rather than degrade the timing defense
    /// to a fast no-op.
    pub fn new(
        config: Config,
        db: DatabaseConnection,
        http: reqwest::Client,
        image_http: reqwest::Client,
        redis: Option<redis::aio::ConnectionManager>,
    ) -> Result<Self, AppError> {
        let dummy_password_hash: Arc<str> = hash_password(TIMING_EQUALIZER_PLAINTEXT)?.into();
        // The alert-notification client: no redirects (a user-supplied Discord webhook URL
        // must not be able to bounce to an internal host) and a bounded whole-request
        // timeout (these are small POSTs, unlike the streaming bulk downloads `http` serves,
        // so a global timeout is safe here). Built from config's User-Agent for parity.
        let notify_http = reqwest::Client::builder()
            .user_agent(config.scryfall_user_agent.clone())
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| AppError::Internal(format!("failed to build notify HTTP client: {e}")))?;
        // A configured object-storage bucket overrides both the disk dir and CDN mode as
        // the image store (see `catalog::images`). Config already validated it, so an
        // `Err` here is a boot failure, never a request-path one.
        let image_bucket = config
            .image_bucket
            .as_ref()
            .map(ImageBucket::new)
            .transpose()
            .map_err(AppError::Internal)?;
        if let Some(bucket) = &config.image_bucket {
            tracing::info!(
                bucket = %bucket.name,
                endpoint = %bucket.endpoint,
                "image cache stores in an object-storage bucket"
            );
        }
        let images = Arc::new(
            ImageCache::new(config.data_dir.join("images"), image_http, config.cdn_mode)
                .with_bucket(image_bucket),
        );
        // Deployment-level provider settings (e.g. Moxfield's approved User-Agent) are
        // captured into the import queue so background workers don't need the config.
        let imports = Arc::new(ImportQueue::default().with_settings(ProviderSettings {
            moxfield_user_agent: config.moxfield_user_agent.clone(),
        }));
        // Sends ride the shared client (with a per-request timeout); the key and
        // From address are captured here so handlers just call `state.email`.
        let email = Arc::new(Emailer::from_config(&config, http.clone()));
        // CAPTCHA verifier (Turnstile, or a pass-through when unconfigured) rides
        // the same shared client; the per-IP auth limiters are in-memory.
        let captcha = Arc::new(Captcha::from_config(&config, http.clone()));
        // The daily FX-rate cache. `from_config` points it at the dataset mirror on a
        // consumer (so rates are pulled from the main server, not the upstream provider) or
        // straight at the provider on the mirror origin / an upstream-mode instance.
        let currency_rates = Arc::new(CurrencyRates::from_config(&config));
        // Redis-backed when a connection was established at boot, else in-memory.
        // `ConnectionManager: Clone`, so the limiter sets and the analytics cache
        // all share the one multiplexed connection.
        let rate_limiters = Arc::new(AuthRateLimiter::new(redis.clone()));
        let user_rate_limiters = Arc::new(UserRateLimiter::new(redis.clone()));
        let spend = Arc::new(SpendLimiter::new(config.redis_url.is_some(), redis.clone()));
        let analytics_cache = Arc::new(AnalyticsCache::new(redis));
        // The notification client suits its speech calls too: no redirects (they carry a key
        // and a recording) and small requests, with their own timeout.
        let print_assistant = config
            .print_assistant
            .as_ref()
            .map(|settings| PrintAssistant::from_config(settings, notify_http.clone()))
            .transpose()
            .map_err(AppError::Internal)?
            .map(Arc::new);
        let pool_size = crate::db::pool_max_connections(&db);
        let spa = SpaDocuments::from_config(&config, pool_size);
        let config_ref = Arc::new(config);
        Ok(Self {
            db,
            config: config_ref.clone(),
            dummy_password_hash,
            images,
            http,
            notify_http,
            currency_rates,
            imports,
            email,
            captcha,
            rate_limiters,
            user_rate_limiters,
            analytics_cache,
            anchor_seeks: Arc::new(AnchorSeeks::new(pool_size)),
            product_card_index: Arc::new(ProductCardIndexCache::default()),
            precon_catalog: Arc::new(PreconCatalogCache::default()),
            market_trends: Arc::new(MarketTrendsCache::default()),
            precon_stats: Arc::new(PreconStatsCache::default()),
            almanac: Arc::new(AlmanacCache::default()),
            reprint_stats: Arc::new(ReprintStatsCache::default()),
            commander_stats: Arc::new(CommanderStatsCache::default()),
            play: Arc::new(PlayRegistry::default()),
            device_signals: Arc::new(crate::devices::signals::Signals::default()),
            life_signals: Arc::new(crate::devices::signals::Signals::default()),
            fingerprint_index: Arc::new(RwLock::new(Arc::new(FingerprintIndex::default()))),
            artist_stats: Arc::new(ArtistStatsCache::default()),
            // Gate open by default (harnesses build over a migrated DB); `main.rs`
            // closes it while the boot migrations run.
            migrations_complete: Arc::new(AtomicBool::new(true)),
            spa,
            print_assistant,
            spend,
        })
    }

    /// The SQL [`Dialect`] of the live connection, for handlers compiling
    /// backend-specific SQL.
    pub fn dialect(&self) -> crate::db::Dialect {
        crate::db::Dialect::from_backend(self.db.get_database_backend())
    }

    /// A snapshot of the current fingerprint match index. Clones the inner `Arc` under
    /// a brief read lock and returns it, so the caller matches against a stable index
    /// without holding the lock across the (sync, few-ms) Hamming scan — and a
    /// concurrent rebuild that swaps the inner `Arc` never disturbs an in-flight scan.
    pub fn fingerprint_index(&self) -> Arc<FingerprintIndex> {
        self.fingerprint_index
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Swap in a freshly-built fingerprint match index (called after a build / sync
    /// pass loads the current fingerprints from the table).
    pub fn set_fingerprint_index(&self, index: FingerprintIndex) {
        *self
            .fingerprint_index
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Arc::new(index);
    }
}
