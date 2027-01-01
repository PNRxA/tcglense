use std::{env, net::IpAddr, path::PathBuf};

use chrono::NaiveTime;
use url::{Host, Url};

use crate::auth::app_redirect::parse_app_redirect_uris;
use crate::print_assistant::settings::{self, PrintAssistantConfig};

/// Application configuration, sourced from environment variables.
///
/// `Debug` is implemented manually so the signing secret is never printed.
#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub jwt_secret: String,
    /// Lifetime of an access JWT, in minutes (short-lived).
    pub access_token_expiry_minutes: i64,
    /// Lifetime of an opaque refresh token, in days (long-lived).
    pub refresh_token_expiry_days: i64,
    /// Whether the refresh cookie is marked `Secure` (HTTPS-only).
    pub cookie_secure: bool,
    /// Network interface to bind. Defaults to 127.0.0.1; set 0.0.0.0 in dev/containers.
    pub host: String,
    pub port: u16,
    /// Whether the process should run in maintenance mode. Startup still connects to
    /// the database and applies migrations, but background jobs are skipped and the
    /// HTTP router serves only liveness; readiness and application traffic return 503.
    pub maintenance_mode: bool,
    /// Public origin where the SPA is served (e.g. `https://tcglense.app`), used to
    /// build the absolute `<loc>` URLs in the DB-backed sitemaps (see
    /// [`crate::handlers::sitemap`]). Defaults to the Vite dev origin; set it to the
    /// real site origin in production. Trailing slashes are trimmed so URL joins
    /// never double up.
    pub public_site_url: String,
    /// The oldest version of the packaged mobile app this API still supports
    /// (`MIN_APP_VERSION`, e.g. `1.2.0`), served through `GET /api/config` so an older build
    /// can ask its user to update. Unset = no minimum. Advisory: the API refuses nothing on it.
    pub min_app_version: Option<String>,
    /// Extra origins whose pages may call the REST API cross-origin (`CORS_ALLOWED_ORIGINS`,
    /// comma-separated), meant for the packaged app's webview (`capacitor://localhost`,
    /// `https://localhost`). They never get `Access-Control-Allow-Credentials` and don't apply
    /// to the MCP or OAuth client endpoints — see `router::cors_layer`. Default empty.
    pub cors_allowed_origins: Vec<String>,
    /// The packaged app's sign-in callbacks (`APP_AUTH_REDIRECT_URIS`, comma-separated): the
    /// only non-loopback places `/cli-login` may send a one-time code, matched as exact strings.
    /// Default empty, which turns the app sign-in off — see [`Self::app_sign_in_enabled`].
    pub app_auth_redirect_uris: Vec<String>,
    /// Base directory for downloaded assets; card images live under `images/`.
    pub data_dir: PathBuf,
    /// `User-Agent` sent to Scryfall (their API guidelines require a descriptive one).
    pub scryfall_user_agent: String,
    /// `User-Agent` sent on every TCGCSV (https://tcgcsv.com) request — the daily
    /// sealed-product sweep and the historic price backfill. TCGCSV blocks
    /// generic/unset User-Agents, so a descriptive one
    /// (with a contact URL/email) is required. Not a secret.
    pub tcgcsv_user_agent: String,
    /// Master switch for the gap-aware TCGCSV historic price backfill (see
    /// [`crate::tcgcsv`], issue #655). Default `false` (opt-in): a first walk over
    /// TCGCSV's daily archives can take a while and hits an external service, so it
    /// never runs unless explicitly enabled. When `true`, each boot fills exactly
    /// the days missing from the daily price history — a no-gap boot is a couple of
    /// count queries.
    pub price_backfill_enabled: bool,
    /// Cap on how far back the price backfill's walkable window reaches. `0` (the
    /// default) = every archive day since TCGCSV's first (2024-02-08); `N` = only
    /// the most recent `N` days (gap days outside the window are logged as
    /// unfillable, not filled). Useful to bound a first run.
    pub price_backfill_days: u32,
    /// `User-Agent` sent to Moxfield, when set. Moxfield's API sits behind bot
    /// protection that rejects unknown clients; they approve specific User-Agent
    /// strings on request (email support@moxfield.com). Unset = requests go out with
    /// the client's default UA (and will likely be rejected with a clear error).
    pub moxfield_user_agent: Option<String>,
    /// API key for [Resend](https://resend.com), the transactional-email provider
    /// (verification + password-reset mail). Unset = email sending is disabled:
    /// sends are skipped and logged instead (offline dev / tests). A credential —
    /// redacted in `Debug`.
    pub resend_api_key: Option<String>,
    /// `From` address on outbound email, e.g. `TCGLense <no-reply@tcglense.app>`.
    /// The domain must be verified with the email provider; the default is
    /// Resend's shared onboarding sender, which only delivers to the Resend
    /// account owner's own address (fine for dev, set a real one in production).
    pub email_from: String,
    /// API token for [Cloudflare Email Service](https://developers.cloudflare.com/email-service/),
    /// the alternative transactional-email provider (same three messages as Resend).
    /// A credential — redacted in `Debug`. Paired with [`Self::cloudflare_account_id`]
    /// (both set or both unset — enforced at boot by [`validate_cloudflare_email_pair`]);
    /// unset = Cloudflare sending is not used. Resend takes precedence when both
    /// providers are configured (see [`crate::email::Emailer::from_config`]).
    pub cloudflare_email_api_token: Option<String>,
    /// Cloudflare account id — it rides in the Email Service send URL
    /// (`/accounts/{id}/email/sending/send`). Not a credential on its own (it appears
    /// in dashboard URLs), so printed in `Debug`. Pairs with
    /// [`Self::cloudflare_email_api_token`].
    pub cloudflare_account_id: Option<String>,
    /// Cloudflare Turnstile secret key, used to verify the CAPTCHA token the
    /// browser widget produces on the auth forms. A credential — redacted in
    /// `Debug`. Unset = CAPTCHA verification is disabled (checks pass; no widget
    /// is expected). Must be paired with [`Self::turnstile_site_key`] (both set or
    /// both unset — enforced at boot by [`validate_turnstile_pair`]).
    pub turnstile_secret_key: Option<String>,
    /// Cloudflare Turnstile *public* site key — the value the browser widget is
    /// keyed with. **Not** a secret (it ships in the page), so it is printed in
    /// `Debug` and served to the SPA at runtime via `GET /api/config`. Serving it
    /// at runtime (rather than baking it into the web bundle as the old
    /// `VITE_TURNSTILE_SITE_KEY` build arg did) lets the published Docker image
    /// point at any Turnstile key without a rebuild. Pairs with
    /// [`Self::turnstile_secret_key`]; unset = no widget is rendered.
    pub turnstile_site_key: Option<String>,
    /// Whether to trust `X-Forwarded-For` / `Forwarded` when resolving the client
    /// IP for rate limiting. Default `false` (use the socket peer). Enable ONLY
    /// when the API sits behind a trusted reverse proxy that sets the header —
    /// trusting it when directly exposed lets a client spoof its IP and dodge the
    /// per-IP limits.
    pub trust_proxy_headers: bool,
    /// Master switch for the per-IP auth rate limiting. Default `true`; set
    /// `false` to defer entirely to an upstream WAF/proxy limiter.
    pub rate_limit_enabled: bool,
    /// Connection URL for a Redis backing the rate limiters (per-IP + per-user),
    /// e.g. `redis://127.0.0.1:6379`. Unset = the limiters run in-memory /
    /// per-process (single-instance posture). Set it so a multi-instance deploy
    /// shares one limiter state. Both plain `redis://` and TLS `rediss://` (a hosted
    /// endpoint like Upstash reached over the public internet) are supported. The URL
    /// may embed a password — redacted in `Debug`. If it's set but Redis is
    /// unreachable at boot, the server starts degraded (in-memory) with a warning
    /// rather than failing (see [`crate::ratelimit::AuthRateLimiter`]).
    pub redis_url: Option<String>,
    /// Whether to import card data from providers on startup (disable in tests).
    pub sync_on_startup: bool,
    /// How often to re-import card data after the startup import, in hours.
    /// Defaults to 24 (daily); `0` disables the periodic refresh (startup only).
    /// Only takes effect when `sync_on_startup` is enabled.
    pub sync_interval_hours: u64,
    /// The time of day (UTC) the card sync runs at, from `SYNC_TIME_UTC` (`HH:MM`), plus
    /// every `sync_interval_hours` after it when that is below 24. `None` (the default)
    /// counts from the last completed tick's start instead, so self-hosts don't all reach the
    /// public mirror at one moment. Only set alongside an interval that divides 24 hours; a
    /// malformed time or an incompatible interval refuses to boot. **Not** a secret.
    pub sync_time_utc: Option<NaiveTime>,
    /// Seed a small dummy offline catalog instead of importing real card data.
    /// When true this takes precedence over `sync_on_startup`/`sync_interval_hours`:
    /// the server inserts deterministic fake sets/cards on boot and performs NO
    /// network sync. For offline dev, CI, and tests; never enable in production.
    pub seed_dummy_data: bool,
    /// Run the image proxy in "CDN mode": don't cache card images / set icons on
    /// local disk. The origin still fetches each asset from the provider on demand
    /// and serves it with the same `immutable` cache headers, but skips persisting
    /// it — meant for deployments fronted by a CDN that caches those responses, so
    /// the origin needs no writable image directory and is only hit on a CDN cache
    /// miss. Leave false when no CDN sits in front, or every view re-fetches
    /// upstream. See [`crate::catalog::images`].
    pub cdn_mode: bool,
    /// Optional S3-compatible object-storage bucket backing the lazy image cache
    /// (`IMAGE_BUCKET_*`). `Some` = the bucket is the image store — it takes precedence
    /// over both the disk directory and [`Self::cdn_mode`], so a deployment on ephemeral
    /// disk keeps each fetched asset across redeploys. All-or-nothing at boot (see
    /// [`resolve_image_bucket`]); its credentials are redacted in `Debug`. See
    /// [`crate::catalog::images::bucket`].
    pub image_bucket: Option<ImageBucketConfig>,
    /// Optional directory of static web assets (the built SPA) for the API to serve
    /// itself. When set, any request not matched by an `/api/...` route falls back to
    /// this directory, and unknown paths resolve to its `index.html` so client-side
    /// SPA routes work. Unset (the default) = the API serves only `/api` and returns
    /// its normal 404 for everything else, so existing API-only deployments are
    /// unaffected. This powers the single-process "combined" Docker image (the API
    /// and SPA in one container); the split deployment (Caddy serving the SPA and
    /// proxying `/api`) leaves it unset. See [`crate::router`].
    pub web_root: Option<PathBuf>,
    /// Where an API **without** [`Self::web_root`] fetches the SPA shell (`index.html`) from —
    /// the split deploy's web server, e.g. `http://web/index.html` (`WEB_SHELL_URL`). When set
    /// (and `WEB_ROOT` isn't), the API serves SPA *documents* itself — each page's real head
    /// tags and a `404` for unknown paths (`handlers::spa`) — for the requests the web server's
    /// Caddy forwards; the shell is cached briefly and revalidated. Unset (the default) = the
    /// API serves only `/api` (and the root sitemaps/discovery documents). With `WEB_ROOT`
    /// also set, `WEB_ROOT`'s own `index.html` wins and this is ignored.
    pub web_shell_url: Option<String>,
    /// Fetch the raw provider datasets (Scryfall bulk cards + sets, MTGJSON
    /// `AllPrintings`, TCGCSV catalog/prices) **directly from the upstream services**
    /// rather than from a TCGLense mirror. Default `false`: a self-host reads from the
    /// mirror at [`Self::dataset_mirror_url`] instead, offloading the upstreams and
    /// riding the mirror's CDN. The mirror host itself sets this `true` (it's the one
    /// origin that must talk to the real services). See [`crate::datasets`].
    pub sync_from_upstream: bool,
    /// Base origin of the TCGLense mirror the sync reads datasets from when
    /// [`Self::sync_from_upstream`] is false (the default). Defaults to the public site
    /// (`https://tcglense.com`). Trailing slashes are trimmed so URL joins never double
    /// up. Ignored when syncing from upstream.
    pub dataset_mirror_url: String,
    /// Whether this instance **serves** the dataset mirror endpoints (`/api/mirror/*`)
    /// so other TCGLense instances can pull the datasets from it. Default `false` — an
    /// ordinary self-host is a mirror *consumer*, not a provider; only the public site
    /// enables this (alongside `SYNC_FROM_UPSTREAM=true`). Off by default so a self-host
    /// doesn't become an open proxy to the upstream services. See
    /// [`crate::handlers::mirror`].
    pub mirror_enabled: bool,
    /// Whether new-account registration is accepted. Default `false` (closed). Set
    /// `true` only when the signup dependencies are ready: `POST /api/auth/register` and
    /// `/complete-registration` are refused with a `403`, a password reset can't
    /// *activate* a still-pending (password-less) account either, and the SPA
    /// renders [`Self::signups_disabled_message`] and disables its signup form (the
    /// flag + message reach it via `GET /api/config`). Gates **only** new-account
    /// creation — existing users keep signing in, refreshing, and resetting their
    /// (already-set) passwords normally. **Not** a secret.
    pub signups_enabled: bool,
    /// Optional operator-set notice shown to visitors when
    /// [`Self::signups_enabled`] is `false` (e.g. "signups are paused while we
    /// scale up"). Unset = a generic fallback (see
    /// [`Self::signups_disabled_notice`]). Shown to end users, so **not** a secret.
    pub signups_disabled_message: Option<String>,
    /// Master switch for the **opt-in** visual-scanner fingerprint build (see
    /// [`crate::catalog::fingerprints`]). Default `false`: an ordinary self-host never
    /// fetches card images — it imports a prebuilt index instead. Set `true` only on the
    /// operator instance that builds the index once (a throttled, `small`-size,
    /// hash-and-discard walk of the catalogue), which is then distributed via the
    /// dataset mirror. **Not** a secret.
    pub fingerprint_build_enabled: bool,
    /// The raw `OAUTH_ENABLED` flag: turn on the **OAuth 2.1 authorization server** (see
    /// [`crate::oauth`]) — the `.well-known` metadata documents, dynamic client
    /// registration, the consent preview/approve calls behind the SPA's `/oauth/authorize`
    /// page, the token and revocation endpoints and the grant-management list — so that
    /// clients (the project's command-line client, among others) can obtain a token for the
    /// REST API ([`Self::api_resource_url`]). Default `false`. **Never read it directly to
    /// gate OAuth behaviour**: [`Self::oauth_enabled`] is the gate (it is also on whenever
    /// [`Self::mcp_enabled`] is). **Not** a secret.
    pub oauth_explicitly_enabled: bool,
    /// Master switch for the **remote MCP endpoint** (`MCP_ENABLED`) hosted MCP clients
    /// (claude.ai, ChatGPT, Claude Code) talk to. It implies the OAuth authorization server
    /// ([`Self::oauth_enabled`]) and additionally gates the MCP-specific pieces: the MCP
    /// protected-resource documents (`/.well-known/oauth-protected-resource[/api/mcp]`) and
    /// the MCP resource [`Self::mcp_resource_url`] as an authorization target. Default
    /// `false`: when off **none** of those routes are registered (they 404). **Not** a
    /// secret.
    pub mcp_enabled: bool,
    /// Master switch for **thermal token printers** (`PRINTERS_ENABLED`, see
    /// [`crate::printers`]): pairing a small receipt printer (an ESP32 + 58 mm head) to an
    /// account with a pairing code, and the print queue it polls. Default `false`: when off
    /// **none** of the `/api/printers…` routes are registered (they 404), the MCP printer
    /// tools are not listed, and a `tcgp_` printer token is a plain `401` everywhere.
    /// **Not** a secret.
    pub printers_enabled: bool,
    /// Master switch for **life-counter devices** (`LIFE_DEVICES_ENABLED`, see
    /// [`crate::life_devices`]): pairing a small table device (an ESP32 with a knob) to an
    /// account with a pairing code, and the protocol it uses to list, start, read and change
    /// the account's life-counter games. Default `false`: when off **none** of the
    /// `/api/life-devices…` routes are registered (they 404) and a `tcgd_` device token is a
    /// plain `401` everywhere (it is anyway, everywhere but those routes). **Not** a secret.
    pub life_devices_enabled: bool,
    /// Master switch for **card displays** (`CARD_DISPLAYS_ENABLED`, see
    /// [`crate::card_displays`]): pairing an e-paper device to an account with a pairing code,
    /// sending it a card, and the protocol it uses to learn, fetch and acknowledge what to
    /// show. Default `false`: when off **none** of the `/api/card-displays…` routes are
    /// registered (they 404) and a `tcge_` device token is a plain `401` everywhere (it is
    /// anyway, everywhere but those routes). **Not** a secret.
    pub card_displays_enabled: bool,
    /// The **print assistant** (`PRINT_ASSISTANT_ENABLED`, see [`crate::print_assistant`]): a
    /// request spoken to a paired life counter ("two treasures") turned by Claude into prints to
    /// confirm there. `Some` only when complete: printers, life-counter devices,
    /// `ANTHROPIC_API_KEY`, `PRINT_ASSISTANT_MODEL` and `ELEVENLABS_API_KEY`, or the boot fails.
    /// `None` (the default) = off: none of its routes are registered. Both keys are **secret**,
    /// redacted by the struct's own `Debug`.
    pub print_assistant: Option<PrintAssistantConfig>,
    /// Version tag stamped on built fingerprints and used to load the match index.
    /// Bump it to invalidate every stored fingerprint and force a rebuild when the hash
    /// algorithm changes (it also cache-busts the client). Default `1`.
    pub fingerprint_algo_version: i32,
    /// How many ranked matches a scan returns (clamped to `[1, 25]`) — the candidate
    /// list the manual scanner lets the user pick from. Default `8`.
    pub fingerprint_top_k: u32,
    /// Largest Hamming distance (of 256 bits) still returned as a **candidate** for the
    /// user to pick from; a query with nothing within this radius resolves to no match
    /// rather than a distant false positive. Generous so a weak (off-angle) but plausible
    /// scan still offers the right card to pick. Default `96`.
    pub fingerprint_max_distance: u32,
    /// Whether an ordinary self-host **imports** the prebuilt fingerprint index from the
    /// dataset mirror ([`Self::dataset_mirror_url`]) so its visual scanner works without
    /// ever fetching card images (see [`crate::catalog::fingerprint_sync`]). Default
    /// `true` — the hassle-free posture. Ignored on the index-building operator instance
    /// ([`Self::fingerprint_build_enabled`] takes precedence, since it produces the index
    /// locally); set `false` to opt a self-host out of the scanner / any outbound pull.
    /// **Not** a secret.
    pub fingerprint_import_enabled: bool,
    /// Whether this instance **imports** the Secret Lair drop snapshot from the dataset mirror
    /// ([`Self::dataset_mirror_url`]) daily. Those curated drop titles aren't in the bulk card
    /// API, so the mirror origin scrapes Scryfall's gallery and re-serves them and every other
    /// instance pulls them from there (see [`crate::scryfall::sld_sync`]). Default `true` — the
    /// hassle-free posture that keeps a self-host's drop titles current. Ignored on the mirror
    /// origin ([`Self::mirror_enabled`] takes precedence: it scrapes the source itself). Set
    /// `false` to keep only the committed fallback snapshot / opt out of the outbound pull.
    /// **Not** a secret.
    pub sld_drops_import_enabled: bool,
    /// Whether the card-sync tick also syncs the **Commander Spellbook combo database**
    /// (issue #683) — the dataset behind the deck page's "Combos" panel and the card page's
    /// "Combos with". Default `true`. Pulled from the dataset mirror's compact snapshot
    /// (`/api/mirror/spellbook/combos`) unless `SYNC_FROM_UPSTREAM` is set, in which case
    /// the upstream bulk export is fetched and parsed directly (the mirror origin's job).
    /// ETag-gated, so an unchanged day costs one conditional request. Set `false` to opt
    /// out of the dataset entirely (the combo reads then answer "no combo data").
    /// **Not** a secret.
    pub combos_sync_enabled: bool,
    /// How often the **mirror origin** asks Commander Spellbook for the export, in days
    /// (`COMBOS_UPSTREAM_INTERVAL_DAYS`, default 30; `0` = every card-sync tick). Their API
    /// terms ask for sparse traffic and the dataset moves slowly, so the upstream document
    /// is fetched (conditionally, at that) far less often than the daily tick — a
    /// completed import younger than this is left alone. Consumers pulling the mirror's
    /// snapshot are unaffected: that poll costs upstream nothing. A failed import retries
    /// on the next tick regardless. **Not** a secret.
    pub combos_upstream_interval_days: u64,
    /// Master switch for the price-alert evaluation background task (issue #525). Default
    /// `true`: the task periodically re-prices every active alert against the live catalog
    /// prices and notifies its owner (Discord / Telegram / optional email) when a
    /// below/above threshold is crossed. Set `false` to stop all evaluation + delivery
    /// (users can still manage their alerts; nothing fires). **Not** a secret.
    pub alerts_enabled: bool,
    /// Whether the **email** alert channel is offered and delivered. Default `false` — email
    /// costs money at scale, so it's opt-in per deployment (the free Discord / Telegram
    /// channels are always available). When `false` the SPA hides the email toggle (via
    /// `GET /api/config`) and the evaluator never sends alert email, even for a user who
    /// enabled it while it was on. Delivery also still requires a configured
    /// [`Self::resend_api_key`]. **Not** a secret.
    pub alerts_email_enabled: bool,
    /// How often, in minutes, the price-alert evaluator re-checks every active alert. Default
    /// `60` (hourly) — catalog prices refresh at most daily, so a tighter cadence buys little.
    /// Clamped to at least 1 where read; ignored when [`Self::alerts_enabled`] is `false`.
    pub alerts_interval_minutes: u64,
    /// Master switch for the **release-notification** background task
    /// ([`crate::release_alerts`]). Default `true`: the task periodically finds Secret Lair
    /// drops and regular sets releasing the next day and delivers a heads-up to users who opted
    /// in (per-user, in their notification settings), over the same channels as price alerts.
    /// Independent of [`Self::alerts_enabled`] so a deployment can run one without the other.
    /// Set `false` to stop all release heads-ups. **Not** a secret.
    pub release_alerts_enabled: bool,
    /// Log a request that takes at least this many milliseconds to answer
    /// ([`crate::slow_requests`]). Default `1000`, like sqlx's slow-statement threshold; `0` =
    /// off. **Not** a secret.
    pub slow_request_ms: u64,
}

impl std::fmt::Debug for Config {
    /// Redacts `jwt_secret` so the signing key can never leak via `{:?}`/logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &redact_database_url(&self.database_url))
            .field("jwt_secret", &"[redacted]")
            .field(
                "access_token_expiry_minutes",
                &self.access_token_expiry_minutes,
            )
            .field("refresh_token_expiry_days", &self.refresh_token_expiry_days)
            .field("cookie_secure", &self.cookie_secure)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("maintenance_mode", &self.maintenance_mode)
            .field("slow_request_ms", &self.slow_request_ms)
            .field("public_site_url", &self.public_site_url)
            .field("min_app_version", &self.min_app_version)
            .field("cors_allowed_origins", &self.cors_allowed_origins)
            .field("app_auth_redirect_uris", &self.app_auth_redirect_uris)
            .field("data_dir", &self.data_dir)
            .field("scryfall_user_agent", &self.scryfall_user_agent)
            .field("tcgcsv_user_agent", &self.tcgcsv_user_agent)
            .field("price_backfill_enabled", &self.price_backfill_enabled)
            .field("price_backfill_days", &self.price_backfill_days)
            // The Moxfield-approved UA is a credential (it's what their allow-list
            // keys on), so print only whether one is configured.
            .field(
                "moxfield_user_agent",
                &self.moxfield_user_agent.as_ref().map(|_| "[redacted]"),
            )
            // The Resend API key is a credential; print only whether one is set.
            .field(
                "resend_api_key",
                &self.resend_api_key.as_ref().map(|_| "[redacted]"),
            )
            .field("email_from", &self.email_from)
            // The Cloudflare Email Service token is a credential; print only whether set.
            .field(
                "cloudflare_email_api_token",
                &self
                    .cloudflare_email_api_token
                    .as_ref()
                    .map(|_| "[redacted]"),
            )
            // The account id is an identifier (it shows in dashboard URLs), not a
            // secret, and is useless without the token — print it plainly.
            .field("cloudflare_account_id", &self.cloudflare_account_id)
            // The Turnstile secret is a credential; print only whether one is set.
            .field(
                "turnstile_secret_key",
                &self.turnstile_secret_key.as_ref().map(|_| "[redacted]"),
            )
            // The site key is public (it ships in the page), so print it plainly.
            .field("turnstile_site_key", &self.turnstile_site_key)
            .field("trust_proxy_headers", &self.trust_proxy_headers)
            .field("rate_limit_enabled", &self.rate_limit_enabled)
            // A Redis URL may embed a password; print only whether one is configured.
            .field("redis_url", &self.redis_url.as_ref().map(|_| "[redacted]"))
            .field("sync_on_startup", &self.sync_on_startup)
            .field("sync_interval_hours", &self.sync_interval_hours)
            .field("sync_time_utc", &self.sync_time_utc)
            .field("seed_dummy_data", &self.seed_dummy_data)
            .field("cdn_mode", &self.cdn_mode)
            // Its own `Debug` redacts the access key pair.
            .field("image_bucket", &self.image_bucket)
            .field("web_root", &self.web_root)
            .field("web_shell_url", &self.web_shell_url)
            .field("sync_from_upstream", &self.sync_from_upstream)
            .field("dataset_mirror_url", &self.dataset_mirror_url)
            .field("mirror_enabled", &self.mirror_enabled)
            // The signups flag + its user-facing message are not secrets (the
            // message is shown to end users), so both print plainly.
            .field("signups_enabled", &self.signups_enabled)
            .field("signups_disabled_message", &self.signups_disabled_message)
            .field("fingerprint_build_enabled", &self.fingerprint_build_enabled)
            .field("oauth_explicitly_enabled", &self.oauth_explicitly_enabled)
            .field("mcp_enabled", &self.mcp_enabled)
            .field("printers_enabled", &self.printers_enabled)
            .field("life_devices_enabled", &self.life_devices_enabled)
            .field("card_displays_enabled", &self.card_displays_enabled)
            // Its own `Debug` redacts the two API keys.
            .field("print_assistant", &self.print_assistant)
            .field("fingerprint_algo_version", &self.fingerprint_algo_version)
            .field("fingerprint_top_k", &self.fingerprint_top_k)
            .field("fingerprint_max_distance", &self.fingerprint_max_distance)
            .field(
                "fingerprint_import_enabled",
                &self.fingerprint_import_enabled,
            )
            .field("sld_drops_import_enabled", &self.sld_drops_import_enabled)
            .field("combos_sync_enabled", &self.combos_sync_enabled)
            .field(
                "combos_upstream_interval_days",
                &self.combos_upstream_interval_days,
            )
            // Alert knobs are not secrets (the per-user webhook/token credentials live in
            // the `alert_channels` table, redacted there, never in Config).
            .field("alerts_enabled", &self.alerts_enabled)
            .field("alerts_email_enabled", &self.alerts_email_enabled)
            .field("alerts_interval_minutes", &self.alerts_interval_minutes)
            .field("release_alerts_enabled", &self.release_alerts_enabled)
            .finish()
    }
}

/// Connection settings for the optional image bucket (`IMAGE_BUCKET_*`), already
/// validated by [`resolve_image_bucket`]. `Debug` prints the endpoint, name, region and
/// URL style but redacts the access key pair.
#[derive(Clone)]
pub struct ImageBucketConfig {
    /// Bare `https` origin of the S3 API (e.g. `https://nyc3.digitaloceanspaces.com`);
    /// `http` only on a loopback host (a local MinIO).
    pub endpoint: Url,
    pub name: String,
    pub region: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    /// `true` = path-style URLs (`<endpoint>/<bucket>/<key>`, MinIO-style); `false` (the
    /// default) = virtual-hosted (`<bucket>.<endpoint host>/<key>`, as Spaces/AWS/R2 use).
    pub path_style: bool,
}

impl std::fmt::Debug for ImageBucketConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageBucketConfig")
            .field("endpoint", &self.endpoint.as_str())
            .field("name", &self.name)
            .field("region", &self.region)
            // Treated like the secret: an access key id is half a credential.
            .field("access_key_id", &"[redacted]")
            .field("secret_access_key", &"[redacted]")
            .field("path_style", &self.path_style)
            .finish()
    }
}

/// The five `IMAGE_BUCKET_*` variables that must be set together (`IMAGE_BUCKET_PATH_STYLE`
/// is an optional modifier).
const IMAGE_BUCKET_REQUIRED_VARS: [&str; 5] = [
    "IMAGE_BUCKET_ENDPOINT",
    "IMAGE_BUCKET_NAME",
    "IMAGE_BUCKET_REGION",
    "IMAGE_BUCKET_ACCESS_KEY_ID",
    "IMAGE_BUCKET_SECRET_ACCESS_KEY",
];

/// Resolve the optional image bucket from the (already-read) env values, in
/// [`IMAGE_BUCKET_REQUIRED_VARS`] order. None set = `Ok(None)` (feature off); all set and
/// valid = `Ok(Some)`. Some-but-not-all is an error naming what's missing (a half-configured
/// store can't sign a request, and silently running without it would quietly put the
/// provider back on every CDN miss). Kept pure (no env access, no panic) so the boot-closed
/// check is unit-testable; [`Config::from_env`] turns `Err` into a startup panic. Values
/// are trimmed (a pasted trailing newline would otherwise break signing); none is ever
/// echoed in an error.
fn resolve_image_bucket(
    values: [Option<&str>; 5],
    path_style: bool,
) -> Result<Option<ImageBucketConfig>, String> {
    let values = values.map(|v| v.map(str::trim).filter(|v| !v.is_empty()));
    let missing: Vec<&str> = IMAGE_BUCKET_REQUIRED_VARS
        .iter()
        .zip(&values)
        .filter(|(_, value)| value.is_none())
        .map(|(name, _)| *name)
        .collect();
    if missing.len() == IMAGE_BUCKET_REQUIRED_VARS.len() {
        return Ok(None);
    }
    let [
        Some(endpoint),
        Some(name),
        Some(region),
        Some(access_key_id),
        Some(secret),
    ] = values
    else {
        return Err(format!(
            "The image bucket is partially configured: {} must also be set. Set all of {} \
             together to use an object-storage image store, or unset all of them.",
            missing.join(", "),
            IMAGE_BUCKET_REQUIRED_VARS.join(", ")
        ));
    };
    let endpoint = validate_image_bucket_endpoint(endpoint)?;
    if !path_style && matches!(endpoint.host(), Some(Host::Ipv4(_) | Host::Ipv6(_))) {
        return Err(
            "IMAGE_BUCKET_ENDPOINT is an IP address, which can't carry a virtual-hosted bucket \
             name; set IMAGE_BUCKET_PATH_STYLE=true."
                .to_string(),
        );
    }
    let name_ok = (3..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric());
    // Virtual-hosted style prefixes the name onto the endpoint host itself, so an endpoint
    // that already carries it (the Spaces "Origin Endpoint",
    // `https://<bucket>.nyc3.digitaloceanspaces.com`) would address `<bucket>.<bucket>.…`
    // and every request would fail open with only a throttled warning. Refuse it at boot.
    if !path_style
        && name_ok
        && endpoint
            .host_str()
            .is_some_and(|host| host.to_ascii_lowercase().starts_with(&format!("{name}.")))
    {
        return Err(
            "IMAGE_BUCKET_ENDPOINT already includes the bucket name; use the bare region \
             endpoint (e.g. https://nyc3.digitaloceanspaces.com), not the bucket's Origin \
             Endpoint"
                .to_string(),
        );
    }
    if !name_ok {
        return Err(
            "IMAGE_BUCKET_NAME must be a valid bucket name: 3-63 characters of lowercase \
             letters, digits, '.' and '-', starting and ending with a letter or digit."
                .to_string(),
        );
    }
    Ok(Some(ImageBucketConfig {
        endpoint,
        name: name.to_string(),
        region: region.to_string(),
        access_key_id: access_key_id.to_string(),
        secret_access_key: secret.to_string(),
        path_style,
    }))
}

/// The bucket endpoint must be a bare origin: `https`, or `http` only on a loopback host
/// (a local MinIO) — the request carries a signature and the image bytes, so it must not
/// cross a network in the clear. No credentials, path, query or fragment (the bucket name
/// and object key are appended to it).
fn validate_image_bucket_endpoint(raw: &str) -> Result<Url, String> {
    let url =
        Url::parse(raw).map_err(|_| "IMAGE_BUCKET_ENDPOINT must be an absolute URL".to_string())?;
    let loopback = match url.host() {
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if url.host().is_none() || !(url.scheme() == "https" || (url.scheme() == "http" && loopback)) {
        return Err(
            "IMAGE_BUCKET_ENDPOINT must use https (http is allowed only for a loopback host, \
             e.g. a local MinIO)"
                .to_string(),
        );
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
    {
        return Err(
            "IMAGE_BUCKET_ENDPOINT must be a bare origin with no credentials, path, query, or \
             fragment (e.g. https://nyc3.digitaloceanspaces.com)"
                .to_string(),
        );
    }
    Ok(url)
}

/// Clearly-labelled, publicly-known insecure secret for local development only.
/// It is used **only** when `ALLOW_INSECURE_DEV_SECRET=true` is set explicitly;
/// every other deployment must supply a real `JWT_SECRET` or the server refuses
/// to start. A warning is logged whenever this fallback is used.
const DEV_ONLY_JWT_SECRET: &str = "dev-only-insecure-jwt-secret-do-not-use-in-production";

/// The old `.env.example` value was long enough to pass the length check despite
/// being public. Reject it explicitly so an existing copied config cannot silently
/// become a shared production signing key after an upgrade.
const LEGACY_EXAMPLE_JWT_SECRET: &str =
    "change-me-run-openssl-rand-hex-32-to-generate-a-real-secret";

/// Minimum acceptable length (in bytes) for a real `JWT_SECRET`. HS256 keys
/// shorter than this are brute-forceable offline.
const MIN_JWT_SECRET_LEN: usize = 32;

/// Resend's shared onboarding sender is intentionally development-only: it can
/// deliver only to the Resend account owner's address, not arbitrary signups.
const DEFAULT_EMAIL_FROM: &str = "TCGLense <onboarding@resend.dev>";

/// Generic notice shown when new signups are disabled (`SIGNUPS_ENABLED=false`)
/// and no custom `SIGNUPS_DISABLED_MESSAGE` is configured. Surfaced both in the
/// register endpoints' `403` body and on the SPA's signup page.
const DEFAULT_SIGNUPS_DISABLED_MESSAGE: &str =
    "New account registration is temporarily disabled. Please check back later.";

/// Resolve and validate the JWT signing secret from the (already-read) env value.
///
/// Returns the secret the server should sign with, or an `Err(message)` the
/// caller turns into a startup panic. Kept as a pure function (no env access, no
/// panics) so the boot-closed security policy — reject a missing, blank, public,
/// or too-short secret unless `ALLOW_INSECURE_DEV_SECRET` opts in — is directly
/// unit-testable without mutating process-global environment state.
///
/// A blank/whitespace value is treated as "absent" so an empty `JWT_SECRET=` in a
/// stray `.env` can't silently sign tokens with the public dev key. A non-blank
/// value with surrounding whitespace is rejected: invisible suffixes must not let
/// a public example value bypass the identity check or become a guessable key.
fn resolve_jwt_secret(
    provided: Option<&str>,
    allow_insecure_dev_secret: bool,
) -> Result<String, String> {
    match provided {
        Some(secret) if !secret.trim().is_empty() => {
            if secret != secret.trim() {
                return Err(
                    "JWT_SECRET must not contain leading or trailing whitespace. Generate a \
                     clean unique secret, e.g. `openssl rand -hex 32`."
                        .to_string(),
                );
            }
            if matches!(secret, DEV_ONLY_JWT_SECRET | LEGACY_EXAMPLE_JWT_SECRET) {
                return Err(
                    "JWT_SECRET is set to a public development/example value. Generate a \
                            unique secret, e.g. `openssl rand -hex 32`."
                        .to_string(),
                );
            }
            if secret.len() < MIN_JWT_SECRET_LEN {
                return Err(format!(
                    "JWT_SECRET is too short ({} bytes); use at least {MIN_JWT_SECRET_LEN} bytes \
                     of high-entropy randomness, e.g. `openssl rand -hex 32`.",
                    secret.len()
                ));
            }
            Ok(secret.to_string())
        }
        _ => {
            if !allow_insecure_dev_secret {
                return Err(
                    "JWT_SECRET must be set. Refusing to start with the public, \
                            compiled-in dev-only signing secret. Set JWT_SECRET to a unique \
                            high-entropy value, or set ALLOW_INSECURE_DEV_SECRET=true for local \
                            development only."
                        .to_string(),
                );
            }
            tracing::warn!(
                "JWT_SECRET is not set; using the INSECURE, publicly-known dev-only secret \
                 because ALLOW_INSECURE_DEV_SECRET is enabled. NEVER enable this outside \
                 local development."
            );
            Ok(DEV_ONLY_JWT_SECRET.to_string())
        }
    }
}

/// Validate the Turnstile key pairing: the secret (server-side token verification)
/// and the public site key (the browser widget) must be set together or not at all.
///
/// Setting only one silently breaks CAPTCHA: with only the site key the widget
/// renders but the API never verifies the token; with only the secret — the more
/// dangerous case now that the SPA reads the site key from `GET /api/config` — the
/// widget can't render, yet the API demands a token, so *every* auth submission
/// 400s. Kept pure (no env access, no panic) so the boot-closed check is
/// unit-testable; [`Config::from_env`] turns `Err` into a startup panic.
fn validate_turnstile_pair(secret_key: Option<&str>, site_key: Option<&str>) -> Result<(), String> {
    match (secret_key.is_some(), site_key.is_some()) {
        (true, false) => Err(
            "TURNSTILE_SECRET_KEY is set but TURNSTILE_SITE_KEY is not. Both \
             must be set together: the API verifies the CAPTCHA token with the secret while the \
             browser widget is keyed with the site key (served to the SPA via GET /api/config). \
             Set TURNSTILE_SITE_KEY too, or unset both to disable CAPTCHA."
                .to_string(),
        ),
        (false, true) => Err(
            "TURNSTILE_SITE_KEY is set but TURNSTILE_SECRET_KEY is not. Both \
             must be set together: the browser widget would render but the API would not verify \
             its token. Set TURNSTILE_SECRET_KEY too, or unset both to disable CAPTCHA."
                .to_string(),
        ),
        _ => Ok(()),
    }
}

/// Cloudflare Email Service needs both an API token and the account id (the id rides
/// in the send URL `/accounts/{id}/email/sending/send`). A half-set pair can't send,
/// so fail the boot closed with a precise message rather than silently degrading to
/// "email disabled" — mirrors [`validate_turnstile_pair`]. Kept pure (no env access,
/// no panic); [`Config::from_env`] turns `Err` into a startup panic.
fn validate_cloudflare_email_pair(
    api_token: Option<&str>,
    account_id: Option<&str>,
) -> Result<(), String> {
    match (api_token.is_some(), account_id.is_some()) {
        (true, false) => Err(
            "CLOUDFLARE_EMAIL_API_TOKEN is set but CLOUDFLARE_ACCOUNT_ID is not. Both must be \
             set together: the account id rides in the Email Service send URL. Set \
             CLOUDFLARE_ACCOUNT_ID too, or unset both to disable Cloudflare sending."
                .to_string(),
        ),
        (false, true) => Err(
            "CLOUDFLARE_ACCOUNT_ID is set but CLOUDFLARE_EMAIL_API_TOKEN is not. Both must be \
             set together: the token authenticates the Email Service send call. Set \
             CLOUDFLARE_EMAIL_API_TOKEN too, or unset both to disable Cloudflare sending."
                .to_string(),
        ),
        _ => Ok(()),
    }
}

/// True when some transactional-email provider is fully configured: a Resend API key,
/// or a complete Cloudflare Email Service pair. Drives the public-deployment
/// mailbox-proof gates, which don't care *which* provider ends up sending the mail.
fn email_provider_configured(
    resend_api_key: Option<&str>,
    cloudflare_email_api_token: Option<&str>,
    cloudflare_account_id: Option<&str>,
) -> bool {
    resend_api_key.is_some()
        || (cloudflare_email_api_token.is_some() && cloudflare_account_id.is_some())
}

/// Resolve `SYNC_TIME_UTC` against the sync interval. Unset or blank = `Ok(None)`. A value
/// that isn't a 24-hour `HH:MM`, or an interval that can't keep the same times every day, is
/// an error: quietly syncing at some other hour is exactly what the setting exists to stop.
/// An interval of `0` has no schedule, so the time is ignored with a warning. Kept pure (no
/// env access, no panic); [`Config::from_env`] turns `Err` into a startup panic.
fn resolve_sync_time(raw: Option<&str>, interval_hours: u64) -> Result<Option<NaiveTime>, String> {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return Ok(None);
    };
    if interval_hours == 0 {
        tracing::warn!("SYNC_TIME_UTC is ignored because SYNC_INTERVAL_HOURS=0 syncs only at boot");
        return Ok(None);
    }
    // chrono also takes `4:00`; the length check keeps to the one documented shape.
    let time = NaiveTime::parse_from_str(raw, "%H:%M")
        .ok()
        .filter(|_| raw.len() == 5)
        .ok_or_else(|| {
            format!("SYNC_TIME_UTC must be a 24-hour UTC time written HH:MM, such as 16:00; got {raw:?}.")
        })?;
    if !24_u64.is_multiple_of(interval_hours) {
        return Err(format!(
            "SYNC_TIME_UTC needs SYNC_INTERVAL_HOURS to divide 24 (1, 2, 3, 4, 6, 8, 12 or 24), \
             so the sync runs at the same times every day; it is {interval_hours}. Change the \
             interval, or unset SYNC_TIME_UTC."
        ));
    }
    Ok(Some(time))
}

/// Parse a boolean-ish env var, accepting the common truthy spellings
/// (`1`/`true`/`yes`/`on`, case- and whitespace-insensitive). A set-but-not-truthy
/// value reads as `false`; only an unset var falls back to `default`.
fn env_bool(key: &str, default: bool) -> bool {
    match env::var(key) {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => default,
    }
}

/// Read an env var, returning `None` if it is unset or blank/whitespace-only.
/// The returned string is the raw value (not trimmed).
fn env_trimmed(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.trim().is_empty())
}

/// Parse an env var into `T`, returning `None` if unset, blank, or unparseable.
/// `pub(crate)` so the DB pool sizing in [`crate::db`] reuses the same trim/blank
/// semantics instead of hand-rolling its own numeric env parsing.
pub(crate) fn env_parse<T: std::str::FromStr>(key: &str) -> Option<T> {
    env_trimmed(key).and_then(|v| v.trim().parse::<T>().ok())
}

/// Whether this looks like an internet-facing deployment rather than local dev.
/// This drives both fail-closed auth validation and advisory posture warnings. The
/// signal is a non-local `PUBLIC_SITE_URL` (which a real deploy must set for correct
/// sitemap/email links) or a concrete non-local bind host. Wildcard and private
/// addresses remain local so container and LAN development can opt into the explicit
/// development-only auth bypass.
fn looks_like_production(host: &str, public_site_url: &str) -> bool {
    let site_is_local = Url::parse(public_site_url).ok().is_some_and(|url| {
        url.host().is_some_and(|host| match host {
            Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
            Host::Ipv4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
            Host::Ipv6(ip) => {
                ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
            }
        })
    });
    let host_is_local = host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| match ip {
                IpAddr::V4(ip) => {
                    ip.is_loopback() || ip.is_unspecified() || ip.is_private() || ip.is_link_local()
                }
                IpAddr::V6(ip) => {
                    ip.is_loopback()
                        || ip.is_unspecified()
                        || ip.is_unique_local()
                        || ip.is_unicast_link_local()
                }
            });
    !site_is_local || !host_is_local
}

/// `WEB_SHELL_URL` must be an absolute `http(s)` URL with a host and no credentials.
fn validate_web_shell_url(raw: &str) -> Result<String, String> {
    let url = Url::parse(raw).map_err(|e| format!("WEB_SHELL_URL is not a valid URL: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(
            "WEB_SHELL_URL must be an absolute http(s) URL, e.g. http://web/index.html".into(),
        );
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("WEB_SHELL_URL must not carry credentials".into());
    }
    Ok(url.to_string())
}

/// Validate and canonicalise the configured public SPA origin. Email links carry
/// credentials, so accepting an arbitrary string (credentials, query, fragment,
/// or a non-HTTP scheme) is both an operational footgun and a phishing risk.
fn normalize_public_site_url(raw: &str) -> Result<String, String> {
    let value = raw.trim().trim_end_matches('/');
    let url = Url::parse(value)
        .map_err(|_| "PUBLIC_SITE_URL must be an absolute http(s) origin".to_string())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
    {
        return Err(
            "PUBLIC_SITE_URL must be a bare http(s) origin with no credentials, path, query, or fragment"
                .to_string(),
        );
    }
    Ok(url.origin().ascii_serialization())
}

/// `MIN_APP_VERSION` must be one to three dot-separated numbers (`2`, `1.4`, `1.2.3`) — the
/// shape app-store versions take and the one `web/src/lib/appVersion.ts` compares. A value the
/// app couldn't read would silently disable the update prompt, so it refuses to boot instead.
fn validate_min_app_version(raw: &str) -> Result<String, String> {
    let parts: Vec<&str> = raw.split('.').collect();
    let numeric = |part: &&str| {
        // The length bound keeps every part exact in the app's JavaScript numbers.
        (1..=9).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())
    };
    if parts.len() > 3 || !parts.iter().all(numeric) {
        return Err(format!(
            "MIN_APP_VERSION must be a dotted numeric version such as 1.2.3, got {raw:?}"
        ));
    }
    Ok(raw.to_string())
}

/// Parse `CORS_ALLOWED_ORIGINS`: comma-separated origins, each spelled exactly as a browser
/// sends it in `Origin` (`scheme://host[:port]`, lowercase, no default port, no trailing slash).
/// The router compares bytes, so any other spelling would never match — and `*` or `null` would
/// open the API to every page or every sandboxed frame — hence a refusal to boot for all of them.
fn parse_cors_allowed_origins(raw: &str) -> Result<Vec<String>, String> {
    let mut origins: Vec<String> = Vec::new();
    for entry in raw.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        if entry.contains('*') || bare_origin(entry).as_deref() != Some(entry) {
            return Err(format!(
                "CORS_ALLOWED_ORIGINS entries must be bare origins exactly as a browser sends \
                 them (scheme://host[:port], e.g. capacitor://localhost), with no wildcard, \
                 path or default port; got {entry:?}"
            ));
        }
        if !origins.iter().any(|o| o == entry) {
            origins.push(entry.to_string());
        }
    }
    Ok(origins)
}

/// The origin of an absolute URL as a browser serialises it, or `None` without a host.
fn bare_origin(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    let host = url.host_str().filter(|h| !h.is_empty())?;
    // `Url::origin` is opaque (`null`) for an app scheme such as `capacitor`, so it is built
    // from the parts; `port` is already `None` for a scheme's default port.
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!(
        "{}://{}{port}",
        url.scheme(),
        host.to_ascii_lowercase()
    ))
}

/// Internet-facing deployments must not inherit development auth behavior. Keep
/// the convenient local bypasses, but fail startup before serving a public app
/// whose signup links cannot prove mailbox ownership or whose cookies ride HTTP.
fn validate_public_auth_posture(
    host: &str,
    public_site_url: &str,
    jwt_secret: &str,
    cookie_secure: bool,
    email_provider_configured: bool,
    email_from: &str,
    signups_enabled: bool,
    turnstile_secret_key: Option<&str>,
    allow_insecure_dev_auth: bool,
) -> Result<(), String> {
    let public = looks_like_production(host, public_site_url);
    if !public {
        if signups_enabled && !email_provider_configured && !allow_insecure_dev_auth {
            return Err(
                "ALLOW_INSECURE_DEV_AUTH=true is required to enable local signups without email; this bypass permits registration without mailbox proof"
                    .to_string(),
            );
        }
        return Ok(());
    }
    if allow_insecure_dev_auth {
        return Err(
            "ALLOW_INSECURE_DEV_AUTH cannot be used by an internet-facing deployment".to_string(),
        );
    }
    if !public_site_url.starts_with("https://") {
        return Err("PUBLIC_SITE_URL must use https for an internet-facing deployment".to_string());
    }
    if jwt_secret == DEV_ONLY_JWT_SECRET {
        return Err(
            "ALLOW_INSECURE_DEV_SECRET cannot be used by an internet-facing deployment".to_string(),
        );
    }
    if !cookie_secure {
        return Err("COOKIE_SECURE must be true for an internet-facing deployment".to_string());
    }
    if signups_enabled {
        if !email_provider_configured {
            return Err(
                "an email provider (RESEND_API_KEY, or CLOUDFLARE_EMAIL_API_TOKEN + CLOUDFLARE_ACCOUNT_ID) is required before enabling signups on an internet-facing deployment; refusing the mailbox-proof bypass"
                    .to_string(),
            );
        }
        if sender_uses_resend_dev(email_from) {
            return Err(
                "EMAIL_FROM cannot use resend.dev when public signups are enabled; configure a sender on your verified domain"
                    .to_string(),
            );
        }
        if turnstile_secret_key.is_none() {
            return Err(
                "TURNSTILE_SECRET_KEY and TURNSTILE_SITE_KEY are required before enabling signups on an internet-facing deployment"
                    .to_string(),
            );
        }
    }
    Ok(())
}

fn sender_uses_resend_dev(value: &str) -> bool {
    let value = value.trim().to_ascii_lowercase();
    let address = value
        .split_once('<')
        .and_then(|(_, tail)| tail.split_once('>'))
        .map_or(value.as_str(), |(address, _)| address.trim());
    address
        .rsplit_once('@')
        .is_some_and(|(_, domain)| domain == "resend.dev" || domain.ends_with(".resend.dev"))
}

fn redact_database_url(database_url: &str) -> String {
    if database_url.starts_with("sqlite:") {
        return database_url.to_string();
    }
    database_url
        .split_once("://")
        .map(|(scheme, _)| format!("{scheme}://[redacted]"))
        .unwrap_or_else(|| "[redacted]".to_string())
}

impl Config {
    /// Build a [`Config`] from the process environment, applying sane defaults.
    pub fn from_env() -> Self {
        let database_url = env::var("DATABASE_URL")
            .unwrap_or_else(|_| "sqlite://tcglense.db?mode=rwc".to_string());

        let cookie_secure = env_bool("COOKIE_SECURE", false);

        // The insecure compiled-in fallback secret is *opt-in only*. By default an
        // absent JWT_SECRET fails the boot closed, so a misconfigured production
        // deploy can never silently sign tokens with a publicly-known key — even if
        // COOKIE_SECURE was forgotten (e.g. TLS terminated at a reverse proxy).
        let allow_insecure_dev_secret = env_bool("ALLOW_INSECURE_DEV_SECRET", false);

        let provided_secret = env::var("JWT_SECRET").ok();
        let jwt_secret =
            match resolve_jwt_secret(provided_secret.as_deref(), allow_insecure_dev_secret) {
                Ok(secret) => secret,
                Err(message) => panic!("{message}"),
            };

        let access_token_expiry_minutes = env_parse::<i64>("ACCESS_TOKEN_EXPIRY_MINUTES")
            .filter(|m| *m > 0)
            .unwrap_or(15);

        let refresh_token_expiry_days = env_parse::<i64>("REFRESH_TOKEN_EXPIRY_DAYS")
            .filter(|d| *d > 0)
            .unwrap_or(30);

        // Default to loopback so an operator who only sets PORT does not expose the
        // API on every interface. Containers/dev set HOST=0.0.0.0 explicitly.
        let host = env_trimmed("HOST").unwrap_or_else(|| "127.0.0.1".to_string());

        let port = env_parse::<u16>("PORT").unwrap_or(8080);

        // Opt-in operational posture for planned upgrades. Migrations run before the
        // router is built, while normal traffic and background jobs stay disabled.
        let maintenance_mode = env_bool("MAINTENANCE_MODE", false);

        // Public origin of the SPA, used for the absolute <loc>s in the sitemaps.
        // Defaults to the Vite dev origin so dev/e2e produce valid URLs. Trailing
        // slashes are trimmed so `base + "/cards/..."` never yields a doubled slash.
        let public_site_url_raw =
            env_trimmed("PUBLIC_SITE_URL").unwrap_or_else(|| "http://localhost:5173".to_string());
        let public_site_url = normalize_public_site_url(&public_site_url_raw)
            .unwrap_or_else(|message| panic!("{message}"));

        let min_app_version = env_trimmed("MIN_APP_VERSION").map(|raw| {
            validate_min_app_version(&raw).unwrap_or_else(|message| panic!("{message}"))
        });

        let cors_allowed_origins =
            parse_cors_allowed_origins(&env_trimmed("CORS_ALLOWED_ORIGINS").unwrap_or_default())
                .unwrap_or_else(|message| panic!("{message}"));

        let app_auth_redirect_uris = parse_app_redirect_uris(
            &env_trimmed("APP_AUTH_REDIRECT_URIS").unwrap_or_default(),
            &public_site_url,
        )
        .unwrap_or_else(|message| panic!("{message}"));

        let data_dir = env_trimmed("DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("./data"));

        let scryfall_user_agent = env_trimmed("SCRYFALL_USER_AGENT")
            .unwrap_or_else(|| "TCGLense/0.1 (+https://github.com/PNRxA/tcglense)".to_string());

        // TCGCSV blocks generic UAs; reuse the Scryfall default's shape as a fallback.
        let tcgcsv_user_agent = env_trimmed("TCGCSV_USER_AGENT")
            .unwrap_or_else(|| "TCGLense/0.1 (+https://github.com/PNRxA/tcglense)".to_string());

        // The gap-aware historic price backfill is opt-in (off by default); `0` days = all archives.
        let price_backfill_enabled = env_bool("PRICE_BACKFILL_ENABLED", false);
        let price_backfill_days = env_parse::<u32>("PRICE_BACKFILL_DAYS").unwrap_or(0);

        // Moxfield only serves approved User-Agents (see the struct field); no default.
        let moxfield_user_agent = env_trimmed("MOXFIELD_USER_AGENT");

        // Unset = email sending disabled (sends are logged instead) — see the field.
        let resend_api_key = env_trimmed("RESEND_API_KEY");

        // Resend's shared onboarding sender only delivers to the account owner's
        // own address — enough for dev; production sets a verified-domain sender.
        let email_from =
            env_trimmed("EMAIL_FROM").unwrap_or_else(|| DEFAULT_EMAIL_FROM.to_string());

        // Cloudflare Email Service: the alternative provider (see the fields). The token
        // is the credential; the account id rides in the send URL. A half-set pair can't
        // send, so fail the boot closed (both-or-neither) rather than silently disabling
        // email. Resend still wins if both providers are configured.
        let cloudflare_email_api_token = env_trimmed("CLOUDFLARE_EMAIL_API_TOKEN");
        let cloudflare_account_id = env_trimmed("CLOUDFLARE_ACCOUNT_ID");
        if let Err(message) = validate_cloudflare_email_pair(
            cloudflare_email_api_token.as_deref(),
            cloudflare_account_id.as_deref(),
        ) {
            panic!("{message}");
        }

        // Unset = CAPTCHA disabled (checks pass) — see the field.
        let turnstile_secret_key = env_trimmed("TURNSTILE_SECRET_KEY");
        // The public site key, served to the SPA at runtime via GET /api/config
        // (so the shipped web bundle needs no rebuild to change it). Paired with the
        // secret — a mismatched pair fails the boot closed (see the field docs).
        let turnstile_site_key = env_trimmed("TURNSTILE_SITE_KEY");
        if let Err(message) = validate_turnstile_pair(
            turnstile_secret_key.as_deref(),
            turnstile_site_key.as_deref(),
        ) {
            panic!("{message}");
        }

        // Only trust proxy IP headers when explicitly opted in (see the field);
        // rate limiting is on by default.
        let trust_proxy_headers = env_bool("TRUST_PROXY_HEADERS", false);
        let rate_limit_enabled = env_bool("RATE_LIMIT_ENABLED", true);

        // Unset = the rate limiters run in-memory / per-process (see the field).
        let redis_url = env_trimmed("REDIS_URL");

        // Importing card data is the default; tests and offline runs disable it.
        let sync_on_startup = env_bool("SYNC_ON_STARTUP", true);

        // Re-import cadence after the startup import. Default daily; `0` means
        // "startup only" (no periodic refresh). An unparseable value falls back to
        // the default rather than disabling refreshes silently.
        let sync_interval_hours = env_parse::<u64>("SYNC_INTERVAL_HOURS").unwrap_or(24);
        // Optional fixed time of day for the tick; validated at boot (see the field docs).
        let sync_time_utc =
            resolve_sync_time(env_trimmed("SYNC_TIME_UTC").as_deref(), sync_interval_hours)
                .unwrap_or_else(|message| panic!("{message}"));
        // Seed a dummy offline catalog instead of syncing real data. Parsed like the
        // other boolean flags; main.rs gives it precedence over the sync settings.
        let seed_dummy_data = env_bool("SEED_DUMMY_DATA", false);

        // Skip on-disk image caching when a CDN fronts the origin (see the field docs).
        let cdn_mode = env_bool("CDN_MODE", false);

        // Optional object-storage image store; all-or-nothing, validated at boot so a bad
        // value never surfaces on a request path (see the field docs).
        let image_bucket = resolve_image_bucket(
            IMAGE_BUCKET_REQUIRED_VARS
                .map(env_trimmed)
                .each_ref()
                .map(Option::as_deref),
            env_bool("IMAGE_BUCKET_PATH_STYLE", false),
        )
        .unwrap_or_else(|message| panic!("{message}"));

        // Optional static-SPA directory the API serves itself (the single-process
        // combined image); unset = the API serves only /api (see the field docs).
        let web_root = env_trimmed("WEB_ROOT").map(PathBuf::from);
        // Optional URL of the SPA shell for an API that serves documents without the bundle
        // on disk (split deploys); validated so a typo fails at boot, not per request.
        let web_shell_url = env_trimmed("WEB_SHELL_URL")
            .map(|raw| validate_web_shell_url(&raw).unwrap_or_else(|message| panic!("{message}")));
        if web_root.is_some() && web_shell_url.is_some() {
            tracing::warn!(
                "WEB_ROOT and WEB_SHELL_URL are both set; WEB_ROOT's index.html is used"
            );
        }

        // Dataset source: a self-host reads the big provider files from the TCGLense
        // mirror by default (offloading the upstreams / riding the mirror CDN). The
        // mirror host sets SYNC_FROM_UPSTREAM=true to talk to the real services.
        let sync_from_upstream = env_bool("SYNC_FROM_UPSTREAM", false);
        let dataset_mirror_url = env_trimmed("DATASET_MIRROR_URL")
            .map(|v| v.trim().trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "https://tcglense.com".to_string());
        // Serving the mirror is off by default so a self-host isn't an open proxy; the
        // public site turns it on (paired with SYNC_FROM_UPSTREAM=true).
        let mirror_enabled = env_bool("MIRROR_ENABLED", false);

        // New signups are closed by default. Opening registration is an explicit
        // launch action; existing logins are untouched. Local development may opt
        // into the no-email token bypass separately below.
        let signups_enabled = env_bool("SIGNUPS_ENABLED", false);
        let signups_disabled_message = env_trimmed("SIGNUPS_DISABLED_MESSAGE");
        let allow_insecure_dev_auth = env_bool("ALLOW_INSECURE_DEV_AUTH", false);

        // The visual-scanner fingerprint build is opt-in and off by default (only the
        // operator's index-building instance sets it); the match knobs have sane
        // defaults and are clamped where read.
        let fingerprint_build_enabled = env_bool("FINGERPRINT_BUILD_ENABLED", false);
        // The OAuth authorization server and the remote MCP endpoint are both opt-in: off,
        // none of their routes exist. `MCP_ENABLED` implies the authorization server (see
        // `Config::oauth_enabled`).
        let oauth_explicitly_enabled = env_bool("OAUTH_ENABLED", false);
        let mcp_enabled = env_bool("MCP_ENABLED", false);
        // Thermal token printers: opt-in like OAuth/MCP — off, none of their routes exist.
        let printers_enabled = env_bool("PRINTERS_ENABLED", false);
        // Life-counter devices: opt-in the same way.
        let life_devices_enabled = env_bool("LIFE_DEVICES_ENABLED", false);
        // Card displays: opt-in the same way.
        let card_displays_enabled = env_bool("CARD_DISPLAYS_ENABLED", false);
        // The print assistant: opt-in, and on only when complete (fail the boot otherwise).
        let print_assistant = settings::resolve(settings::RawSettings {
            enabled: env_bool("PRINT_ASSISTANT_ENABLED", false),
            printers_enabled,
            life_devices_enabled,
            anthropic_api_key: env_trimmed("ANTHROPIC_API_KEY").as_deref(),
            model: env_trimmed("PRINT_ASSISTANT_MODEL").as_deref(),
            user_daily_limit: env_trimmed("PRINT_ASSISTANT_USER_DAILY_LIMIT").as_deref(),
            daily_limit: env_trimmed("PRINT_ASSISTANT_DAILY_LIMIT").as_deref(),
            elevenlabs_api_key: env_trimmed("ELEVENLABS_API_KEY").as_deref(),
            stt_model: env_trimmed("ELEVENLABS_STT_MODEL").as_deref(),
            voice_user_daily_limit: env_trimmed("PRINT_ASSISTANT_VOICE_USER_DAILY_LIMIT")
                .as_deref(),
            voice_daily_limit: env_trimmed("PRINT_ASSISTANT_VOICE_DAILY_LIMIT").as_deref(),
        })
        .unwrap_or_else(|message| panic!("{message}"));
        let fingerprint_algo_version = env_parse::<i32>("FINGERPRINT_ALGO_VERSION").unwrap_or(1);
        let fingerprint_top_k = env_parse::<u32>("FINGERPRINT_TOP_K")
            .filter(|k| *k > 0)
            .unwrap_or(8)
            .min(25);
        let fingerprint_max_distance = env_parse::<u32>("FINGERPRINT_MAX_DISTANCE")
            .unwrap_or(96)
            .min(256);
        // On by default so an ordinary self-host's scanner just works (it pulls the tiny
        // prebuilt index from the mirror); the build instance ignores it (it has its own).
        let fingerprint_import_enabled = env_bool("FINGERPRINT_IMPORT_ENABLED", true);
        // On by default so a self-host's Secret Lair drop titles stay fresh (pulled from the
        // mirror daily); the mirror origin ignores it (it scrapes the source itself).
        let sld_drops_import_enabled = env_bool("SLD_DROPS_IMPORT_ENABLED", true);
        // On by default so the deck page's combo panel just works on a self-host (a
        // conditional fetch of the mirror's compact snapshot per sync tick).
        let combos_sync_enabled = env_bool("COMBOS_SYNC_ENABLED", true);
        // Sparse on purpose: the source asks for it, and combos change on the order of a
        // set release, not a day.
        let combos_upstream_interval_days =
            env_parse::<u64>("COMBOS_UPSTREAM_INTERVAL_DAYS").unwrap_or(30);

        // Price alerts (issue #525): evaluation runs by default; the email channel is
        // off by default (it costs money at scale — the free Discord/Telegram channels
        // are always on). An unparseable / zero interval falls back to hourly.
        let alerts_enabled = env_bool("ALERTS_ENABLED", true);
        let alerts_email_enabled = env_bool("ALERTS_EMAIL_ENABLED", false);
        let alerts_interval_minutes = env_parse::<u64>("ALERTS_INTERVAL_MINUTES")
            .filter(|m| *m > 0)
            .unwrap_or(60);
        // Release heads-ups (Secret Lair drops + new sets) — on by default, its own switch so
        // it can run independently of price alerts.
        let release_alerts_enabled = env_bool("RELEASE_ALERTS_ENABLED", true);
        let slow_request_ms = env_parse::<u64>("SLOW_REQUEST_MS").unwrap_or(1000);

        if let Err(message) = validate_public_auth_posture(
            &host,
            &public_site_url,
            &jwt_secret,
            cookie_secure,
            email_provider_configured(
                resend_api_key.as_deref(),
                cloudflare_email_api_token.as_deref(),
                cloudflare_account_id.as_deref(),
            ),
            &email_from,
            signups_enabled,
            turnstile_secret_key.as_deref(),
            allow_insecure_dev_auth,
        ) {
            panic!("{message}");
        }

        Config {
            database_url,
            jwt_secret,
            access_token_expiry_minutes,
            refresh_token_expiry_days,
            cookie_secure,
            host,
            port,
            maintenance_mode,
            public_site_url,
            min_app_version,
            cors_allowed_origins,
            app_auth_redirect_uris,
            data_dir,
            scryfall_user_agent,
            tcgcsv_user_agent,
            price_backfill_enabled,
            price_backfill_days,
            moxfield_user_agent,
            resend_api_key,
            email_from,
            cloudflare_email_api_token,
            cloudflare_account_id,
            turnstile_secret_key,
            turnstile_site_key,
            trust_proxy_headers,
            rate_limit_enabled,
            redis_url,
            sync_on_startup,
            sync_interval_hours,
            sync_time_utc,
            seed_dummy_data,
            cdn_mode,
            image_bucket,
            web_root,
            web_shell_url,
            sync_from_upstream,
            dataset_mirror_url,
            mirror_enabled,
            signups_enabled,
            signups_disabled_message,
            fingerprint_build_enabled,
            oauth_explicitly_enabled,
            mcp_enabled,
            printers_enabled,
            life_devices_enabled,
            card_displays_enabled,
            print_assistant,
            fingerprint_algo_version,
            fingerprint_top_k,
            fingerprint_max_distance,
            fingerprint_import_enabled,
            sld_drops_import_enabled,
            combos_sync_enabled,
            combos_upstream_interval_days,
            alerts_enabled,
            alerts_email_enabled,
            alerts_interval_minutes,
            release_alerts_enabled,
            slow_request_ms,
        }
    }

    /// Whether this configuration looks like an internet-facing deployment (a
    /// non-local `PUBLIC_SITE_URL` or bind host) rather than local dev — the same
    /// signal that drives the boot-closed auth validation and posture warnings.
    /// Exposed so runtime code can adopt a production-safe posture: the disabled
    /// emailer uses it to avoid logging live reset/verification tokens on a public
    /// host (see [`crate::email::Emailer`]).
    pub fn looks_like_production(&self) -> bool {
        looks_like_production(&self.host, &self.public_site_url)
    }

    /// The OAuth 2.1 authorization server's issuer identifier (RFC 8414 `issuer`, and the
    /// `iss` parameter on every authorization response): exactly [`Self::public_site_url`],
    /// which is already a normalised bare origin (no path, no trailing slash).
    pub fn oauth_issuer(&self) -> &str {
        &self.public_site_url
    }

    /// Whether a paired life counter can ask for a print by voice: the print assistant is on
    /// (which needs all the rest, see [`settings::resolve`]). The one gate for the device's voice
    /// routes, the `voice_print` it is told and what the pairing page says it may do.
    pub fn life_voice_print_enabled(&self) -> bool {
        self.print_assistant.is_some()
    }

    /// The public site origin to hand to clients that build links for *other people* (the
    /// SPA's share and invite links, through `GET /api/config`), or `None` when
    /// `PUBLIC_SITE_URL` names this machine only. The setting defaults to the Vite dev origin
    /// (and the homelab compose file to `http://localhost:8080`), so a loopback value means
    /// "not configured": a self-host reached over its LAN address must keep sharing links to
    /// the address the visitor is on, never to `localhost`. A private LAN address is a real
    /// choice and is returned.
    pub fn shareable_site_url(&self) -> Option<&str> {
        let url = Url::parse(&self.public_site_url).ok()?;
        let this_machine_only = match url.host()? {
            Host::Domain(domain) => domain == "localhost" || domain.ends_with(".localhost"),
            Host::Ipv4(ip) => ip.is_loopback() || ip.is_unspecified(),
            Host::Ipv6(ip) => ip.is_loopback() || ip.is_unspecified(),
        };
        (!this_machine_only).then_some(self.public_site_url.as_str())
    }

    /// Whether the packaged app can sign in on this deployment (`APP_AUTH_REDIRECT_URIS` names
    /// at least one callback). It gates both halves of the app lane: a sign-in code for an app
    /// callback, and `/api/auth/refresh` + `/api/auth/logout` reading a token from the body.
    pub fn app_sign_in_enabled(&self) -> bool {
        !self.app_auth_redirect_uris.is_empty()
    }

    /// Whether the OAuth 2.1 authorization server is on: `OAUTH_ENABLED` **or**
    /// `MCP_ENABLED` (the MCP endpoint is useless without it). The one gate for every OAuth
    /// route and for accepting a `tcgo_` bearer anywhere.
    pub fn oauth_enabled(&self) -> bool {
        self.oauth_explicitly_enabled || self.mcp_enabled
    }

    /// The canonical URL of the protected MCP resource (RFC 9728 `resource`, RFC 8707
    /// audience): `{PUBLIC_SITE_URL}/api/mcp`. An access token whose grant was approved for
    /// it is accepted by the MCP endpoint and nowhere else.
    pub fn mcp_resource_url(&self) -> String {
        format!("{}/api/mcp", self.public_site_url)
    }

    /// The canonical URL of the protected REST API resource: `{PUBLIC_SITE_URL}/api`. An
    /// access token whose grant was approved for it is accepted by the REST extractors
    /// (with API-key semantics) and never by the MCP endpoint.
    pub fn api_resource_url(&self) -> String {
        format!("{}/api", self.public_site_url)
    }

    /// The user-facing notice to show when new signups are disabled
    /// (`signups_enabled == false`): the operator-configured
    /// `SIGNUPS_DISABLED_MESSAGE`, or [`DEFAULT_SIGNUPS_DISABLED_MESSAGE`] when
    /// none is set. Shared by the register endpoints' `403` body and the copy the
    /// SPA renders (served via `GET /api/config`), so the two never drift.
    pub fn signups_disabled_notice(&self) -> String {
        self.signups_disabled_message
            .clone()
            .unwrap_or_else(|| DEFAULT_SIGNUPS_DISABLED_MESSAGE.to_string())
    }

    /// The set of insecure-production-posture warnings that apply to this config.
    ///
    /// These are hardening gaps that are *fine* in local dev (which is why they are
    /// defaults) but risky on an internet-facing deploy, and nothing forces the
    /// operator to close them. Returned as a list (empty in a normal local-dev
    /// posture) so the triggered set is unit-testable without capturing log output;
    /// [`Self::warn_insecure_production_posture`] is the thin logging wrapper `main`
    /// calls. Each warning is advisory only — it never changes behaviour.
    fn production_posture_warnings(&self) -> Vec<&'static str> {
        if !looks_like_production(&self.host, &self.public_site_url) {
            return Vec::new();
        }

        let mut warnings = Vec::new();

        // Finding 1: an un-`Secure` refresh cookie rides plaintext HTTP.
        if !self.cookie_secure {
            warnings.push(
                "COOKIE_SECURE is false but this looks like a production deployment: the \
                 long-lived refresh-token cookie will be sent over plaintext HTTP and can be \
                 intercepted (session takeover). Set COOKIE_SECURE=true and serve the API over \
                 HTTPS.",
            );
        }

        // Finding 2: no CAPTCHA on the auth endpoints (per-IP limit only, no account
        // lockout) — distributed credential-stuffing across many IPs isn't capped.
        if self.rate_limit_enabled && self.turnstile_secret_key.is_none() {
            warnings.push(
                "TURNSTILE_SECRET_KEY is not set but this looks like a production deployment: the \
                 auth endpoints have no CAPTCHA, so login/registration are guarded only by the \
                 per-IP rate limit (distributed credential-stuffing across many IPs is not capped \
                 per account). Set TURNSTILE_SECRET_KEY and TURNSTILE_SITE_KEY.",
            );
        }

        // Finding 3: the in-memory limiter's per-IP keyspace is only swept every 6h,
        // so a flood from many source IPs can grow memory unboundedly between sweeps.
        if self.rate_limit_enabled && self.redis_url.is_none() {
            warnings.push(
                "REDIS_URL is not set but this looks like a production deployment: the rate \
                 limiters run in-memory and their per-IP keyspace is only swept every 6 hours, so \
                 a flood from many source IPs can grow memory unboundedly between sweeps. Set \
                 REDIS_URL (its keys self-evict) for any internet-facing deploy, or front the API \
                 with a WAF.",
            );
        }

        warnings
    }

    /// Emit a loud startup warning for each insecure-production-posture gap (see
    /// [`Self::production_posture_warnings`]). No-op in a normal local-dev posture.
    pub fn warn_insecure_production_posture(&self) {
        for message in self.production_posture_warnings() {
            tracing::warn!("{message}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_the_jwt_secret() {
        let config = Config {
            database_url: "postgres://tcglense:database-password@db/tcglense".to_string(),
            jwt_secret: "super-secret-signing-key-value".to_string(),
            cookie_secure: true,
            ..crate::test_support::test_config()
        };

        let rendered = format!("{config:?}");
        assert!(rendered.contains("[redacted]"));
        assert!(!rendered.contains("super-secret-signing-key-value"));
        assert!(!rendered.contains("database-password"));
    }

    // ----- SYNC_TIME_UTC -----

    #[test]
    fn a_sync_time_is_optional_and_parsed_as_hh_mm() {
        assert_eq!(resolve_sync_time(None, 24), Ok(None));
        assert_eq!(resolve_sync_time(Some("  "), 24), Ok(None));
        let at = |h, m| Ok(NaiveTime::from_hms_opt(h, m, 0));
        assert_eq!(resolve_sync_time(Some("16:00"), 24), at(16, 0));
        assert_eq!(resolve_sync_time(Some(" 00:05\n"), 6), at(0, 5));
        // An unset time never constrains the interval.
        assert_eq!(resolve_sync_time(None, 5), Ok(None));
    }

    #[test]
    fn a_malformed_sync_time_refuses_to_boot() {
        for bad in [
            "4pm", "24:00", "16:60", "4:00", "16", "16:00:00", "16:00Z", "+4:00",
        ] {
            let err = resolve_sync_time(Some(bad), 24).unwrap_err();
            assert!(err.contains("SYNC_TIME_UTC"), "{bad}: {err}");
        }
    }

    #[test]
    fn a_sync_time_needs_an_interval_that_divides_the_day() {
        for hours in [1, 2, 3, 4, 6, 8, 12, 24] {
            assert!(resolve_sync_time(Some("16:00"), hours).is_ok());
        }
        for hours in [5, 7, 36, 48, u64::MAX] {
            let err = resolve_sync_time(Some("16:00"), hours).unwrap_err();
            assert!(err.contains("SYNC_INTERVAL_HOURS"), "{hours}: {err}");
        }
        // Startup-only has no schedule to set.
        assert_eq!(resolve_sync_time(Some("16:00"), 0), Ok(None));
    }

    // ----- Image bucket (all-or-nothing, boot-closed) -----

    const FULL_BUCKET: [Option<&str>; 5] = [
        Some("https://nyc3.digitaloceanspaces.com"),
        Some("tcglense-images"),
        Some("nyc3"),
        Some("FAKE-ACCESS-KEY-ID"),
        Some("fake-secret-access-key"),
    ];

    #[test]
    fn image_bucket_is_off_when_nothing_is_set() {
        assert!(resolve_image_bucket([None; 5], false).unwrap().is_none());
        // Blank values count as unset; the path-style modifier alone turns nothing on.
        assert!(
            resolve_image_bucket([Some("  "); 5], true)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn image_bucket_is_on_when_fully_configured() {
        let bucket = resolve_image_bucket(FULL_BUCKET, false)
            .unwrap()
            .expect("configured");
        assert_eq!(
            bucket.endpoint.as_str(),
            "https://nyc3.digitaloceanspaces.com/"
        );
        assert_eq!(bucket.name, "tcglense-images");
        assert_eq!(bucket.region, "nyc3");
        assert!(!bucket.path_style);
    }

    #[test]
    fn a_partial_image_bucket_fails_naming_what_is_missing() {
        let mut partial = FULL_BUCKET;
        partial[3] = None;
        partial[4] = None;
        let err = resolve_image_bucket(partial, false).unwrap_err();
        assert!(err.contains("IMAGE_BUCKET_ACCESS_KEY_ID, IMAGE_BUCKET_SECRET_ACCESS_KEY"));
        assert!(!err.contains("tcglense-images"), "values are never echoed");

        // Just the secrets (the dashboard set before the spec) is partial too.
        let err =
            resolve_image_bucket([None, None, None, Some("k"), Some("s")], false).unwrap_err();
        assert!(err.contains(
            "IMAGE_BUCKET_ENDPOINT, IMAGE_BUCKET_NAME, IMAGE_BUCKET_REGION must also be set"
        ));
    }

    #[test]
    fn image_bucket_endpoint_must_be_https_or_loopback_http_and_bare() {
        let with_endpoint = |endpoint: &str, path_style: bool| {
            let mut values = FULL_BUCKET;
            values[0] = Some(endpoint);
            resolve_image_bucket(values, path_style)
        };
        assert!(with_endpoint("http://nyc3.digitaloceanspaces.com", false).is_err());
        assert!(with_endpoint("http://10.0.0.5:9000", true).is_err());
        assert!(with_endpoint("ftp://nyc3.digitaloceanspaces.com", false).is_err());
        assert!(with_endpoint("nyc3.digitaloceanspaces.com", false).is_err());
        assert!(
            with_endpoint("https://nyc3.digitaloceanspaces.com/tcglense-images", false).is_err()
        );
        assert!(with_endpoint("https://nyc3.digitaloceanspaces.com/?x=1", false).is_err());
        assert!(with_endpoint("https://user:pw@nyc3.digitaloceanspaces.com", false).is_err());
        // A local MinIO over plain http is fine on loopback (path-style for an IP host).
        assert!(with_endpoint("http://localhost:9000", false).is_ok());
        assert!(with_endpoint("http://127.0.0.1:9000", true).is_ok());
        assert!(
            with_endpoint("http://127.0.0.1:9000", false).is_err(),
            "an IP host can't carry a virtual-hosted bucket name"
        );
        // The Spaces "Origin Endpoint" already carries the bucket name: refused (virtual-hosted
        // style would prefix it twice), naming the fix — but fine for path style.
        let err = with_endpoint("https://tcglense-images.nyc3.digitaloceanspaces.com", false)
            .unwrap_err();
        assert!(err.contains("already includes the bucket name"), "{err}");
        assert!(
            with_endpoint("https://TCGLENSE-IMAGES.nyc3.digitaloceanspaces.com", false).is_err()
        );
        assert!(with_endpoint("https://tcglense-images.nyc3.digitaloceanspaces.com", true).is_ok());
        assert!(
            with_endpoint("https://tcglense-images-cdn.example.com", false).is_ok(),
            "only a `<name>.` host prefix counts"
        );
        // A trailing slash is still a bare origin; surrounding whitespace is trimmed.
        assert!(with_endpoint(" https://nyc3.digitaloceanspaces.com/ ", false).is_ok());
    }

    #[test]
    fn image_bucket_name_must_be_a_valid_bucket_name() {
        for bad in [
            "ab",
            "Tcglense",
            "tcglense_images",
            "-tcglense",
            "tcglense.",
        ] {
            let mut values = FULL_BUCKET;
            values[1] = Some(bad);
            assert!(resolve_image_bucket(values, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn debug_redacts_the_image_bucket_keys() {
        let config = Config {
            image_bucket: resolve_image_bucket(FULL_BUCKET, false).unwrap(),
            ..crate::test_support::test_config()
        };
        let rendered = format!("{config:?}");
        assert!(rendered.contains("tcglense-images"));
        assert!(rendered.contains("nyc3.digitaloceanspaces.com"));
        assert!(!rendered.contains("FAKE-ACCESS-KEY-ID"));
        assert!(!rendered.contains("fake-secret-access-key"));
    }

    // ----- JWT secret policy (boot-closed) -----

    #[test]
    fn jwt_secret_accepts_a_real_high_entropy_value() {
        let good = "0123456789abcdef0123456789abcdef"; // 32 bytes
        assert_eq!(good.len(), MIN_JWT_SECRET_LEN);
        assert_eq!(resolve_jwt_secret(Some(good), false).as_deref(), Ok(good));
    }

    #[test]
    fn jwt_secret_rejects_the_public_dev_constant_even_when_long() {
        // The dev constant is longer than the minimum, so it must be rejected on
        // identity, not length — otherwise the public key would pass the gate.
        assert!(DEV_ONLY_JWT_SECRET.len() >= MIN_JWT_SECRET_LEN);
        assert!(resolve_jwt_secret(Some(DEV_ONLY_JWT_SECRET), false).is_err());
        // Even with the insecure opt-in, an *explicitly* configured public secret
        // is still rejected (the opt-in only covers an absent secret).
        assert!(resolve_jwt_secret(Some(DEV_ONLY_JWT_SECRET), true).is_err());
    }

    #[test]
    fn jwt_secret_rejects_the_legacy_public_example_even_when_long() {
        assert!(LEGACY_EXAMPLE_JWT_SECRET.len() >= MIN_JWT_SECRET_LEN);
        assert!(resolve_jwt_secret(Some(LEGACY_EXAMPLE_JWT_SECRET), false).is_err());
        assert!(resolve_jwt_secret(Some(LEGACY_EXAMPLE_JWT_SECRET), true).is_err());
    }

    #[test]
    fn jwt_secret_rejects_surrounding_whitespace() {
        let good = "0123456789abcdef0123456789abcdef";
        for wrapped in [
            format!(" {good}"),
            format!("{good} "),
            format!("{good}\n"),
            format!(" {DEV_ONLY_JWT_SECRET}"),
            format!("{LEGACY_EXAMPLE_JWT_SECRET} "),
        ] {
            assert!(resolve_jwt_secret(Some(&wrapped), false).is_err());
            assert!(resolve_jwt_secret(Some(&wrapped), true).is_err());
        }
    }

    #[test]
    fn jwt_secret_rejects_a_too_short_value() {
        let short = "a".repeat(MIN_JWT_SECRET_LEN - 1);
        assert!(resolve_jwt_secret(Some(&short), false).is_err());
        assert!(resolve_jwt_secret(Some(&short), true).is_err());
    }

    #[test]
    fn jwt_secret_treats_absent_or_blank_as_unset() {
        // Absent / blank / whitespace-only all fail closed without the opt-in.
        assert!(resolve_jwt_secret(None, false).is_err());
        assert!(resolve_jwt_secret(Some(""), false).is_err());
        assert!(resolve_jwt_secret(Some("   "), false).is_err());
    }

    #[test]
    fn jwt_secret_insecure_opt_in_falls_back_only_when_unset() {
        // With the explicit opt-in, an unset secret degrades to the dev constant.
        assert_eq!(
            resolve_jwt_secret(None, true).as_deref(),
            Ok(DEV_ONLY_JWT_SECRET)
        );
        assert_eq!(
            resolve_jwt_secret(Some("   "), true).as_deref(),
            Ok(DEV_ONLY_JWT_SECRET)
        );
    }

    // ----- Turnstile key pairing (boot-closed) -----

    #[test]
    fn turnstile_pair_accepts_both_set_or_both_unset() {
        assert!(validate_turnstile_pair(None, None).is_ok());
        assert!(validate_turnstile_pair(Some("secret"), Some("0xSITEKEY")).is_ok());
    }

    #[test]
    fn turnstile_pair_rejects_only_the_secret() {
        // The dangerous case: the API would demand a token the widget can't produce.
        let err = validate_turnstile_pair(Some("secret"), None).unwrap_err();
        assert!(err.contains("TURNSTILE_SITE_KEY"));
    }

    #[test]
    fn turnstile_pair_rejects_only_the_site_key() {
        let err = validate_turnstile_pair(None, Some("0xSITEKEY")).unwrap_err();
        assert!(err.contains("TURNSTILE_SECRET_KEY"));
    }

    // ----- Insecure-production-posture startup warnings -----

    #[test]
    fn production_detection_treats_local_dev_as_non_production() {
        // The shipped dev defaults (loopback host, localhost site URL) are not prod.
        assert!(!looks_like_production("127.0.0.1", "http://localhost:5173"));
        // A container binding 0.0.0.0 with a still-local site URL isn't flagged.
        assert!(!looks_like_production("0.0.0.0", "http://localhost:5173"));
        assert!(!looks_like_production("::1", "http://127.0.0.1:8080"));
        assert!(!looks_like_production(
            "0.0.0.0",
            "http://192.168.1.20:8080"
        ));
        assert!(!looks_like_production("10.0.0.5", "http://localhost:5173"));
        // A real public site URL is production even when the process binds a
        // wildcard/private container interface.
        assert!(looks_like_production("0.0.0.0", "https://tcglense.app"));
        assert!(looks_like_production("10.0.0.5", "https://tcglense.app"));
        // Hostname parsing must be exact: an attacker-controlled domain merely
        // containing the word localhost is still an internet-facing origin.
        assert!(looks_like_production(
            "0.0.0.0",
            "https://localhost.example.com"
        ));
    }

    #[test]
    fn public_site_url_accepts_only_a_bare_http_origin() {
        assert_eq!(
            normalize_public_site_url(" https://tcglense.app/ ").as_deref(),
            Ok("https://tcglense.app")
        );
        assert!(normalize_public_site_url("javascript:alert(1)").is_err());
        assert!(normalize_public_site_url("https://user:pass@example.com").is_err());
        assert!(normalize_public_site_url("https://example.com/app").is_err());
        assert!(normalize_public_site_url("https://example.com/?next=evil").is_err());
    }

    #[test]
    fn min_app_version_accepts_only_a_dotted_numeric_version() {
        for good in ["1", "1.4", "1.2.3", "10.0.12"] {
            assert_eq!(validate_min_app_version(good).as_deref(), Ok(good));
        }
        for bad in [
            "",
            "v1.2.3",
            "1.2.3-beta",
            "1.2.3+4",
            "1..3",
            ".1",
            "1.",
            "1.2.3.4",
            "latest",
            "1.-2",
            "1. 2",
            "1.9999999999",
            "١.٢",
        ] {
            assert!(validate_min_app_version(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn cors_allowed_origins_are_exact_bare_origins() {
        assert_eq!(parse_cors_allowed_origins(""), Ok(vec![]));
        assert_eq!(
            parse_cors_allowed_origins(
                " capacitor://localhost, https://localhost,http://localhost,\
                 https://app.example:8443,,https://localhost "
            ),
            Ok([
                "capacitor://localhost",
                "https://localhost",
                "http://localhost",
                "https://app.example:8443",
            ]
            .map(str::to_string)
            .to_vec())
        );
        for bad in [
            "*",
            "null",
            "localhost",
            "https://*",
            "https://*.example.com",
            "capacitor://*",
            "https://",
            "capacitor://",
            "file:///",
            "file://localhost",
            "https://app.example/",
            "https://app.example/path",
            "https://app.example?q=1",
            "https://app.example#top",
            "https://user@app.example",
            "https://user:pass@app.example",
            // Spellings no browser sends, which would silently never match.
            "https://app.example:443",
            "HTTPS://app.example",
            "https://App.Example",
            "capacitor://LocalHost",
            "https://app.example https://other.example",
        ] {
            assert!(parse_cors_allowed_origins(bad).is_err(), "{bad:?}");
            // One bad entry refuses the whole list.
            let list = format!("https://localhost,{bad}");
            assert!(parse_cors_allowed_origins(&list).is_err(), "{list:?}");
        }
    }

    #[test]
    fn a_loopback_site_url_is_not_shareable() {
        let shareable = |site: &str| {
            Config {
                public_site_url: site.to_string(),
                ..crate::test_support::test_config()
            }
            .shareable_site_url()
            .map(str::to_string)
        };
        // The unset default, the homelab compose default and their numeric spellings.
        for local in [
            "http://localhost:5173",
            "http://localhost:8080",
            "http://app.localhost:8080",
            "http://127.0.0.1:8080",
            "http://[::1]:8080",
            "http://0.0.0.0:8080",
        ] {
            assert_eq!(shareable(local), None, "{local}");
        }
        for public in ["https://cards.example", "http://192.168.1.20:8080"] {
            assert_eq!(shareable(public).as_deref(), Some(public));
        }
    }

    #[test]
    fn internet_facing_auth_posture_fails_closed() {
        let public_site = "https://tcglense.app";
        let real_secret = "0123456789abcdef0123456789abcdef";

        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                "http://tcglense.app",
                real_secret,
                true,
                true, // email provider configured
                "TCGLense <hello@tcglense.app>",
                true,
                Some("turnstile-secret"),
                false,
            )
            .is_err()
        );
        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                public_site,
                DEV_ONLY_JWT_SECRET,
                true,
                true, // email provider configured
                "TCGLense <hello@tcglense.app>",
                true,
                Some("turnstile-secret"),
                false,
            )
            .is_err()
        );
        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                public_site,
                real_secret,
                true,
                false, // no email provider
                "TCGLense <hello@tcglense.app>",
                true,
                Some("turnstile-secret"),
                false,
            )
            .is_err()
        );
        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                public_site,
                real_secret,
                true,
                true, // email provider configured
                DEFAULT_EMAIL_FROM,
                true,
                Some("turnstile-secret"),
                false,
            )
            .is_err()
        );
        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                public_site,
                real_secret,
                true,
                true, // email provider configured
                "TCGLense <hello@tcglense.app>",
                true,
                None,
                false,
            )
            .is_err()
        );
        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                public_site,
                real_secret,
                false,
                true, // email provider configured
                "TCGLense <hello@tcglense.app>",
                true,
                Some("turnstile-secret"),
                false,
            )
            .is_err()
        );
        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                public_site,
                real_secret,
                true,
                true, // email provider configured
                "TCGLense <hello@tcglense.app>",
                true,
                Some("turnstile-secret"),
                true,
            )
            .is_err()
        );
        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                public_site,
                real_secret,
                true,
                true, // email provider configured
                "TCGLense <hello@tcglense.app>",
                true,
                Some("turnstile-secret"),
                false,
            )
            .is_ok()
        );
        // Closed registration is a safe bootstrap posture while the operator is
        // still provisioning the widget keys.
        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                public_site,
                real_secret,
                true,
                false, // no email provider
                DEFAULT_EMAIL_FROM,
                false,
                None,
                false,
            )
            .is_ok()
        );
    }

    #[test]
    fn local_no_email_signup_bypass_requires_an_explicit_opt_in() {
        assert!(
            validate_public_auth_posture(
                "127.0.0.1",
                "http://localhost:5173",
                DEV_ONLY_JWT_SECRET,
                false,
                false, // no email provider
                DEFAULT_EMAIL_FROM,
                true,
                None,
                false,
            )
            .is_err()
        );
        assert!(
            validate_public_auth_posture(
                "127.0.0.1",
                "http://localhost:5173",
                DEV_ONLY_JWT_SECRET,
                false,
                false, // no email provider
                DEFAULT_EMAIL_FROM,
                true,
                None,
                true,
            )
            .is_ok()
        );
    }

    #[test]
    fn resend_development_sender_detection_handles_display_names_and_case() {
        assert!(sender_uses_resend_dev(DEFAULT_EMAIL_FROM));
        assert!(sender_uses_resend_dev("Example <USER@RESEND.DEV>"));
        assert!(sender_uses_resend_dev("user@mail.resend.dev"));
        assert!(!sender_uses_resend_dev("TCGLense <hello@tcglense.app>"));
        assert!(!sender_uses_resend_dev("user@resend.dev.example.com"));
    }

    #[test]
    fn cloudflare_email_pair_must_be_set_together() {
        assert!(validate_cloudflare_email_pair(None, None).is_ok());
        assert!(validate_cloudflare_email_pair(Some("cf_token"), Some("acct123")).is_ok());
        // A half-set pair can't send, so it fails the boot closed.
        assert!(validate_cloudflare_email_pair(Some("cf_token"), None).is_err());
        assert!(validate_cloudflare_email_pair(None, Some("acct123")).is_err());
    }

    #[test]
    fn email_provider_is_configured_by_resend_or_a_complete_cloudflare_pair() {
        assert!(email_provider_configured(Some("re_live_key"), None, None));
        assert!(email_provider_configured(
            None,
            Some("cf_token"),
            Some("acct123")
        ));
        assert!(email_provider_configured(
            Some("re_live_key"),
            Some("cf_token"),
            Some("acct123"),
        ));
        // Neither provider, or a half-set Cloudflare pair, is unconfigured.
        assert!(!email_provider_configured(None, None, None));
        assert!(!email_provider_configured(None, Some("cf_token"), None));
        assert!(!email_provider_configured(None, None, Some("acct123")));
    }

    #[test]
    fn cloudflare_email_satisfies_the_public_signup_mailbox_gate() {
        // A public deployment with signups on but no Resend key still boots when a
        // Cloudflare Email Service pair is configured — the mailbox-proof gate is
        // provider-agnostic.
        assert!(
            validate_public_auth_posture(
                "0.0.0.0",
                "https://tcglense.app",
                "0123456789abcdef0123456789abcdef",
                true,
                email_provider_configured(None, Some("cf_token"), Some("acct123")),
                "TCGLense <hello@tcglense.app>",
                true,
                Some("turnstile-secret"),
                false,
            )
            .is_ok()
        );
    }

    #[test]
    fn a_local_dev_posture_emits_no_posture_warnings() {
        // Dev defaults: insecure cookie / no CAPTCHA / no Redis are all fine locally,
        // so nothing is warned about (the warnings would just train operators to
        // ignore them).
        let config = Config {
            host: "127.0.0.1".to_string(),
            public_site_url: "http://localhost:5173".to_string(),
            cookie_secure: false,
            turnstile_secret_key: None,
            redis_url: None,
            rate_limit_enabled: true,
            ..crate::test_support::test_config()
        };
        assert!(config.production_posture_warnings().is_empty());
    }

    #[test]
    fn a_production_posture_with_every_gap_warns_about_all_three() {
        let config = Config {
            host: "0.0.0.0".to_string(),
            public_site_url: "https://tcglense.app".to_string(),
            cookie_secure: false,
            turnstile_secret_key: None,
            redis_url: None,
            rate_limit_enabled: true,
            ..crate::test_support::test_config()
        };
        let warnings = config.production_posture_warnings();
        assert_eq!(warnings.len(), 3, "cookie + captcha + redis: {warnings:?}");
        assert!(warnings.iter().any(|w| w.contains("COOKIE_SECURE")));
        assert!(warnings.iter().any(|w| w.contains("TURNSTILE_SECRET_KEY")));
        assert!(warnings.iter().any(|w| w.contains("REDIS_URL")));
    }

    #[test]
    fn a_hardened_production_posture_emits_no_warnings() {
        let config = Config {
            host: "0.0.0.0".to_string(),
            public_site_url: "https://tcglense.app".to_string(),
            cookie_secure: true,
            turnstile_secret_key: Some("turnstile-secret".to_string()),
            turnstile_site_key: Some("0xTURNSTILE-SITE-KEY".to_string()),
            redis_url: Some("redis://127.0.0.1:6379".to_string()),
            rate_limit_enabled: true,
            ..crate::test_support::test_config()
        };
        assert!(config.production_posture_warnings().is_empty());
    }

    #[test]
    fn disabling_rate_limiting_suppresses_the_captcha_and_redis_warnings() {
        // With RATE_LIMIT_ENABLED=false the operator has deferred to an upstream
        // WAF, so the CAPTCHA/Redis warnings (which are about that layer) don't
        // apply — but the cookie warning, which is transport-level, still does.
        let config = Config {
            host: "0.0.0.0".to_string(),
            public_site_url: "https://tcglense.app".to_string(),
            cookie_secure: false,
            turnstile_secret_key: None,
            redis_url: None,
            rate_limit_enabled: false,
            ..crate::test_support::test_config()
        };
        let warnings = config.production_posture_warnings();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("COOKIE_SECURE"));
    }
}
