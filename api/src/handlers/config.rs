use axum::{Json, extract::State, response::IntoResponse};
use serde::Serialize;

use crate::state::AppState;

/// Public, unauthenticated runtime configuration the SPA needs before it renders
/// the auth forms — chiefly the Cloudflare Turnstile *site* key (a public value,
/// safe to expose). Served at runtime so the published web bundle needs no rebuild
/// to point at a different Turnstile key: the key is set on the API
/// (`TURNSTILE_SITE_KEY`) and fetched by the SPA here, instead of being baked into
/// the bundle at build time as the old `VITE_TURNSTILE_SITE_KEY` arg was.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PublicConfig {
    /// Whether the API is accepting application traffic. `true` when
    /// `MAINTENANCE_MODE` is set **and** while the boot-time schema migrations are
    /// still running (the startup window presents as maintenance). The config route
    /// remains available and non-cacheable then, so an already-cached SPA can replace
    /// its normal shell with the maintenance screen.
    pub maintenance_mode: bool,
    /// The Cloudflare Turnstile public site key, or `null` when CAPTCHA is disabled
    /// (no `TURNSTILE_SECRET_KEY`/`TURNSTILE_SITE_KEY` set) — the SPA then skips the
    /// widget. The API is the source of truth for whether a token is required.
    pub turnstile_site_key: Option<String>,
    /// The site's public origin (`PUBLIC_SITE_URL`, no trailing slash), which the SPA builds
    /// share links, invite links and canonical URLs from — or `null` when it names a loopback
    /// host (the unset default), in which case the SPA uses the origin it was loaded from.
    pub public_site_url: Option<String>,
    /// The oldest packaged-app version this deployment supports (`MIN_APP_VERSION`, e.g.
    /// `1.2.0`), or `null` for no minimum (the default). An older app build tells its user to
    /// update; the web SPA, always the deployed version, ignores it.
    pub min_app_version: Option<String>,
    /// The packaged app's sign-in callbacks (`APP_AUTH_REDIRECT_URIS`), empty when the app
    /// sign-in is off. The `/cli-login` page navigates to one of these only on an exact match;
    /// `POST /api/auth/cli/authorize` checks the same list, and is the source of truth.
    pub app_auth_redirect_uris: Vec<String>,
    /// Whether new-account registration is currently accepted. Closed by default;
    /// when `false`, the SPA shows
    /// `signups_disabled_message` and disables the signup form. The API is the
    /// source of truth — it rejects `register` regardless of what the SPA renders.
    /// Existing users can always still sign in; this gates only registration.
    pub signups_enabled: bool,
    /// The notice to show when `signups_enabled` is `false` (the configured
    /// `SIGNUPS_DISABLED_MESSAGE`, or a generic fallback). `null` while signups are
    /// enabled, so the SPA can key purely off a non-null value.
    pub signups_disabled_message: Option<String>,
    /// Whether the price-alert **email** channel is offered on this deployment
    /// (`ALERTS_EMAIL_ENABLED` set **and** an email provider configured). The free
    /// Discord/Telegram channels are always available; the SPA uses this only to show or
    /// hide the email-alert toggle. The `/api/alerts/channels` endpoint is the source of
    /// truth (its `email_available` mirrors this).
    pub alerts_email_enabled: bool,
    /// Whether this deployment runs the OAuth authorization server (`OAUTH_ENABLED`, or
    /// `MCP_ENABLED`, which implies it). The SPA uses this only for display: it lets the
    /// API & apps page's "Connected apps" card show its loading state before the grants list
    /// answers, instead of staying hidden until then. The grants endpoint itself (404 when
    /// OAuth is off) remains the source of truth.
    pub oauth_enabled: bool,
    /// Whether this deployment serves the remote MCP endpoint at `/api/mcp`
    /// (`MCP_ENABLED`). The SPA uses this only for display: to show or hide the homepage's
    /// "AI assistants" row and the MCP server URL + custom-connector instructions on the
    /// API & apps page's "Connected apps" card; OAuth can be on (`OAUTH_ENABLED`) with MCP
    /// off. The endpoint itself is the source of truth.
    pub mcp_enabled: bool,
    /// The MCP server URL to give an assistant — `{PUBLIC_SITE_URL}/api/mcp`, exactly the
    /// `resource` the MCP protected-resource metadata names (RFC 9728 requires the URL a
    /// client is configured with to match it) — or `null` when `mcp_enabled` is `false`.
    /// The SPA shows this rather than composing one from the origin it was loaded from,
    /// which differs when the site answers on more than one host.
    pub mcp_url: Option<String>,
    /// Whether this deployment supports pairing thermal token printers
    /// (`PRINTERS_ENABLED`). The SPA uses this only for display — to show or hide the
    /// printers page and the "print" actions; the `/api/printers…` routes themselves (404
    /// when off) are the source of truth.
    pub printers_enabled: bool,
    /// Whether this deployment supports pairing life-counter devices
    /// (`LIFE_DEVICES_ENABLED`). Display only — to show or hide the life-devices page and
    /// the life counter's live refresh; the `/api/life-devices…` routes themselves (404 when
    /// off) are the source of truth.
    pub life_devices_enabled: bool,
    /// Whether this deployment supports pairing e-paper card displays
    /// (`CARD_DISPLAYS_ENABLED`). Display only — to show or hide the card-displays page and
    /// the "send to display" actions; the `/api/card-displays…` routes themselves (404 when
    /// off) are the source of truth.
    pub card_displays_enabled: bool,
    /// Whether a paired life counter can print by voice (`PRINT_ASSISTANT_ENABLED`). Display
    /// only — for what the life-devices and pairing pages say such a device may send and
    /// print; the app itself has no such feature.
    pub life_voice_print_enabled: bool,
}

/// `GET /api/config` -> `200 { "maintenance_mode": …, "turnstile_site_key": … ,
/// "public_site_url": …, "min_app_version": …, "app_auth_redirect_uris": …,
/// "signups_enabled": …, "signups_disabled_message": …, "alerts_email_enabled": …,
/// "oauth_enabled": …, "mcp_enabled": …, "mcp_url": …, "printers_enabled": …,
/// "life_devices_enabled": …, "card_displays_enabled": …,
/// "life_voice_print_enabled": … }`.
///
/// Registered in the private (no-store) router group: the value only changes on a
/// redeploy and the payload is tiny, so there is nothing to cache. Panic-free.
pub async fn public_config(State(state): State<AppState>) -> impl IntoResponse {
    let signups_enabled = state.config.signups_enabled;
    // The boot-migration window presents as maintenance (see the startup gate in
    // `router`), so the SPA shows its maintenance screen until the schema is ready.
    let migrating = !state
        .migrations_complete
        .load(std::sync::atomic::Ordering::Acquire);
    Json(PublicConfig {
        maintenance_mode: state.config.maintenance_mode || migrating,
        turnstile_site_key: state.config.turnstile_site_key.clone(),
        public_site_url: state.config.shareable_site_url().map(str::to_string),
        min_app_version: state.config.min_app_version.clone(),
        app_auth_redirect_uris: state.config.app_auth_redirect_uris.clone(),
        signups_enabled,
        // Only surface the notice when signups are actually off, so the SPA renders
        // it iff the message is non-null.
        signups_disabled_message: (!signups_enabled)
            .then(|| state.config.signups_disabled_notice()),
        // The free Discord/Telegram channels are always on; only email is gated per
        // deployment (it costs money at scale) and needs a real email provider too.
        alerts_email_enabled: state.config.alerts_email_enabled && state.email.is_enabled(),
        oauth_enabled: state.config.oauth_enabled(),
        mcp_enabled: state.config.mcp_enabled,
        mcp_url: state
            .config
            .mcp_enabled
            .then(|| state.config.mcp_resource_url()),
        printers_enabled: state.config.printers_enabled,
        life_devices_enabled: state.config.life_devices_enabled,
        card_displays_enabled: state.config.card_displays_enabled,
        life_voice_print_enabled: state.config.life_voice_print_enabled(),
    })
}
