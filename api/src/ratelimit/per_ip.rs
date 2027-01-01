//! Per-IP auth limiter: the [`RateLimiters`] limiter set + the [`rate_limit`] axum
//! middleware guarding the unauthenticated auth endpoints. See the module docs in
//! [`super`].

use std::{net::IpAddr, time::Duration};

use axum::{
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use governor::{
    Quota, RateLimiter,
    clock::{Clock, DefaultClock},
    state::keyed::DefaultKeyedStateStore,
};
use nonzero_ext::nonzero;
use serde_json::json;

use crate::{client_ip::resolve_client_ip, state::AppState};

use super::{rate_limit_key, retry_after_from_wait};

pub(super) type KeyedLimiter = RateLimiter<IpAddr, DefaultKeyedStateStore<IpAddr>, DefaultClock>;

/// The per-IP rate-limited route classes: the four unauthenticated auth surfaces,
/// plus the two unauthenticated public read surfaces (issue #413 — before that the
/// public catalog and sharing routes had **no** limiter of any kind, so scripted
/// enumeration could drive expensive scans against the DB unthrottled). Each gets
/// its own limiter + quota; the quotas below are deliberately generous for a human
/// and tight for a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IpRoute {
    /// Credential submission — the brute-force / credential-stuffing surface: login, and the
    /// password typed again to delete an account (one budget, so it is no second way to guess).
    Login,
    /// Account creation — bot-signup surface.
    Register,
    /// Email-sending endpoints — mail-bombing surface (on top of the per-user
    /// token cooldown).
    EmailSend,
    /// Emailed-token consumption (verify-email / reset-password /
    /// complete-registration) — token-guessing surface (already infeasible
    /// against 256-bit tokens; this just caps abuse).
    Token,
    /// The DB-query public catalog reads (`/api/games/…` search, autocomplete,
    /// set/product/card pages). The image/icon proxies are deliberately excluded —
    /// one legitimate browse-grid page load fires dozens of art requests — as are
    /// the import-status poll (the SPA polls it several times a second during an
    /// import) and the authed scan POST (per-user limited already).
    PublicCatalog,
    /// The unauthenticated public-sharing surface (`/api/u/…` profile/collection
    /// reads plus the body-keyed owned-counts POST — the latter is uncacheable at
    /// every HTTP layer, so this limiter is its only shield).
    PublicHoldings,
    /// The guest-facing half of the play table (`/api/tools/{game}/play/…` room
    /// reads, deck loads, ready toggles and the socket upgrade). A guest has no
    /// account, so the per-user limiter these would otherwise ride cannot key them —
    /// this is the only quota they have. The live traffic is the socket, not these,
    /// so a lobby's HTTP chatter is small and the quota can be tight.
    PlayPublic,
    /// Taking a seat specifically. Split out of [`Self::PlayPublic`] because it is the
    /// one route that *writes a row per call* — without its own tighter quota, one IP
    /// could fill every table on the instance with junk seats at the read rate.
    PlayJoin,
    /// OAuth dynamic client registration (`/api/oauth/register`, OAuth enabled): one row
    /// per call. Deliberately loose — hosted MCP clients (claude.ai, ChatGPT) register from
    /// a handful of shared egress IPs on behalf of *every* user, so a tight per-IP quota
    /// would lock a whole platform out; the maintenance prune reaps never-used clients.
    OAuthRegister,
    /// The OAuth token endpoint (`/api/oauth/token`): code exchanges and refreshes — and
    /// the RFC 7009 revocation endpoint (`/api/oauth/revoke`) beside it. Loose for the same
    /// shared-egress reason; every credential they accept is 256-bit, so the quota caps
    /// cost, not guessing.
    OAuthToken,
    /// The remote MCP endpoint (`/api/mcp`, `MCP_ENABLED`). Every real call is
    /// authenticated and rides the per-user General bucket too; this is only the backstop
    /// against unauthenticated floods. It runs **outside** the per-user limiter on this
    /// route, so an over-quota request is a 429 before any credential lookup; one under the
    /// quota with a junk delegated bearer costs a single lookup (the limiter's miss is
    /// stashed for the MCP auth) before its 401.
    /// Deliberately generous: hosted assistants (claude.ai, ChatGPT) reach the endpoint from a
    /// small shared pool of egress addresses on behalf of *all* their users, so a per-IP number
    /// sized for one person would throttle unrelated users together.
    Mcp,
    /// A thermal printer opening a pairing (`/api/printers/device/pair`, `PRINTERS_ENABLED`):
    /// unauthenticated and a row per call, so tight — a device pairs once, and retries only
    /// after a 10-minute code lapses. The maintenance prune reaps the expired rows.
    PrinterPair,
    /// A printer polling for its token while the user approves (`/api/printers/device/token`,
    /// every ~5 s for at most 10 minutes). Unauthenticated, but every secret it accepts is
    /// 256-bit, so the quota caps cost, not guessing; sized for several printers pairing
    /// behind one NAT at once.
    PrinterToken,
    /// A paired printer's job routes (`/api/printers/device/jobs/…`: the long poll, raster
    /// chunks, acks). Each call is one indexed token lookup; a printer long-polls ≤ 25 s at a
    /// time and fetches a raster in a few 16 KiB chunks, so a handful of calls a minute each
    /// — sized for a shop's worth of printers behind one address while capping a junk-token
    /// flood.
    PrinterDevice,
    /// The signed-in pairing preview/approve (`/api/printers/pairing/…`): already per-user
    /// limited (session-only), this class bounds code guessing across accounts from one
    /// address.
    PrinterClaim,
    /// A life counter opening a pairing (`/api/life-devices/device/pair`,
    /// `LIFE_DEVICES_ENABLED`): the printer's [`Self::PrinterPair`] twin, a row per call.
    LifeDevicePair,
    /// A life counter polling for its token (`/api/life-devices/device/token`): the
    /// printer's [`Self::PrinterToken`] twin.
    LifeDeviceToken,
    /// A paired life counter's game routes (`/api/life-devices/device/games…`: list, start,
    /// the long poll, a life delta). Write-heavier than a printer — a busy seat coalesces to
    /// a few deltas a second beside its poll — so sized for several devices at one table
    /// behind one NAT while still capping a junk-token flood.
    LifeDevice,
    /// A paired life counter's three voice-print routes (`…/games/{id}/voice/{transcribe,assist}`
    /// and `…/voice/proposals/{id}/print`): one spoken print is three calls, each of them a
    /// paid upstream call or a server-side render, so far tighter than [`Self::LifeDevice`].
    /// The per-user spend caps are what bound the money; this caps an address.
    LifeDeviceVoice,
    /// The signed-in life-counter pairing preview/approve (`/api/life-devices/pairing/…`):
    /// the printer's [`Self::PrinterClaim`] twin.
    LifeDeviceClaim,
    /// A card display opening a pairing (`/api/card-displays/device/pair`,
    /// `CARD_DISPLAYS_ENABLED`): the printer's [`Self::PrinterPair`] twin, a row per call.
    CardDisplayPair,
    /// A card display polling for its token (`/api/card-displays/device/token`): the
    /// printer's [`Self::PrinterToken`] twin.
    CardDisplayToken,
    /// A paired card display's frame routes (`/api/card-displays/device/state` and
    /// `…/frames/…`: the state poll, raster chunks, acks): the printer's
    /// [`Self::PrinterDevice`] twin, and quieter — a display mostly sleeps.
    CardDisplayDevice,
    /// The signed-in card-display pairing preview/approve (`/api/card-displays/pairing/…`):
    /// the printer's [`Self::PrinterClaim`] twin.
    CardDisplayClaim,
}

impl IpRoute {
    /// Map a request path to its rate-limit class, or `None` for a route we
    /// don't limit (refresh/logout/me are legitimate high-frequency session ops;
    /// images/icons and the status poll are legitimate high-frequency reads).
    pub(super) fn from_path(path: &str) -> Option<Self> {
        match path {
            "/api/auth/login" | "/api/auth/account/delete" => return Some(Self::Login),
            "/api/auth/register" => return Some(Self::Register),
            "/api/auth/forgot-password" | "/api/auth/resend-verification" => {
                return Some(Self::EmailSend);
            }
            "/api/auth/verify-email"
            | "/api/auth/reset-password"
            | "/api/auth/complete-registration"
            | "/api/auth/cli/token" => return Some(Self::Token),
            "/api/oauth/register" => return Some(Self::OAuthRegister),
            "/api/oauth/token" | "/api/oauth/revoke" => return Some(Self::OAuthToken),
            "/api/mcp" => return Some(Self::Mcp),
            "/api/printers/device/pair" => return Some(Self::PrinterPair),
            "/api/printers/device/token" => return Some(Self::PrinterToken),
            "/api/printers/pairing/preview" | "/api/printers/pairing/approve" => {
                return Some(Self::PrinterClaim);
            }
            "/api/life-devices/device/pair" => return Some(Self::LifeDevicePair),
            "/api/life-devices/device/token" => return Some(Self::LifeDeviceToken),
            "/api/life-devices/pairing/preview" | "/api/life-devices/pairing/approve" => {
                return Some(Self::LifeDeviceClaim);
            }
            "/api/card-displays/device/pair" => return Some(Self::CardDisplayPair),
            "/api/card-displays/device/token" => return Some(Self::CardDisplayToken),
            "/api/card-displays/pairing/preview" | "/api/card-displays/pairing/approve" => {
                return Some(Self::CardDisplayClaim);
            }
            _ => {}
        }
        // Every other device route (the job long poll, raster, ack): one class.
        if path.starts_with("/api/printers/device/") {
            return Some(Self::PrinterDevice);
        }
        // The life counter's voice-print routes: matched by position, so no id can pick the class.
        if let Some(rest) = path.strip_prefix("/api/life-devices/device/")
            && matches!(
                rest.split('/').collect::<Vec<_>>().as_slice(),
                ["games", _, "voice", ..] | ["voice", ..]
            )
        {
            return Some(Self::LifeDeviceVoice);
        }
        // Every other life-counter game route (list, start, read/poll, life delta): one class.
        if path.starts_with("/api/life-devices/device/") {
            return Some(Self::LifeDevice);
        }
        // Every card-display frame route (state, raster, ack): one class.
        if path.starts_with("/api/card-displays/device/") {
            return Some(Self::CardDisplayDevice);
        }

        if let Some(rest) = path.strip_prefix("/api/games/") {
            // Art, the status poll, and the authed scan stay un-limited (see the
            // variant docs); everything else under a game is a DB-query read. The
            // exclusions are matched **structurally** against the exact route
            // shapes — a bare suffix match would let an attacker-chosen `{id}`
            // segment (e.g. `/cards/scan`, `/products/status`) dodge the limiter
            // while still reaching a per-request DB lookup.
            let segments: Vec<&str> = rest.split('/').collect();
            let excluded = matches!(
                segments.as_slice(),
                [_game, "scan"]
                    | [_game, "status"]
                    | [_game, "sets", _, "icon"]
                    | [_game, "cards", _, "image"]
                    | [_game, "products", _, "image"]
            );
            if excluded {
                return None;
            }
            return Some(Self::PublicCatalog);
        }
        if path.starts_with("/api/u/") {
            return Some(Self::PublicHoldings);
        }

        // The play table's guest half. Matched structurally rather than by suffix: the
        // room code is attacker-chosen, so a code spelling `join` must not let a read
        // land in the write class (or the reverse).
        if let Some(rest) = path.strip_prefix("/api/tools/")
            && let Some((_game, rest)) = rest.split_once('/')
            && let Some(rest) = rest.strip_prefix("play/rooms")
        {
            let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
            return match segments.as_slice() {
                // `/rooms` itself is the host's session-only list/create — per-user limited.
                [] => None,
                [_code, "join"] => Some(Self::PlayJoin),
                _ => Some(Self::PlayPublic),
            };
        }

        None
    }

    /// Per-IP quota: a sustained rate plus an initial burst allowance (governor's
    /// GCRA lets the cell start full, so up to `burst` requests are allowed
    /// immediately, then one every `period/burst`).
    pub(super) fn quota(self) -> Quota {
        match self {
            // ~10 attempts/min: a human mistypes a few times; a stuffer can't grind.
            Self::Login => Quota::per_minute(nonzero!(10u32)),
            // A handful of accounts per minute from one IP.
            Self::Register => Quota::per_minute(nonzero!(5u32)).allow_burst(nonzero!(5u32)),
            // Tight — one address can't be mail-bombed via these.
            Self::EmailSend => Quota::per_minute(nonzero!(5u32)).allow_burst(nonzero!(5u32)),
            // Looser — a user may click an emailed link a couple of times.
            Self::Token => Quota::per_minute(nonzero!(20u32)),
            // ~300/min (5/s sustained, burst 300): far above any human browse /
            // type-ahead session (matching the authed General quota) and above a
            // CDN edge's SWR back-fill, while capping a scraper grinding the
            // search/autocomplete scans against the weak prod Postgres.
            Self::PublicCatalog => Quota::per_minute(nonzero!(300u32)),
            // ~120/min (2/s sustained): a public collection view is 3-4 reads per
            // landing and 2-3 per browse page, so this is roomy for a human and a
            // hard wall for scraping someone's shared collection.
            Self::PublicHoldings => Quota::per_minute(nonzero!(120u32)),
            // ~60/min: a lobby is a handful of calls plus one socket, and the socket
            // (which carries the actual play traffic) has its own per-connection
            // bucket, so this only has to cover human clicking.
            Self::PlayPublic => Quota::per_minute(nonzero!(60u32)),
            // ~20/min: joining is a row per call, and nobody legitimately sits down
            // twenty times a minute.
            Self::PlayJoin => Quota::per_minute(nonzero!(20u32)),
            // ~30/min per IP: a shared hosted-client egress registering for many users at
            // once, still a wall for one script filling the clients table.
            Self::OAuthRegister => Quota::per_minute(nonzero!(30u32)),
            // ~120/min per IP: hourly refreshes for many users behind one egress, plus the
            // code exchanges of fresh connections.
            Self::OAuthToken => Quota::per_minute(nonzero!(120u32)),
            // ~600/min per IP: a shared hosted-assistant egress carrying many users' tool
            // calls (each user is also capped at 300/min by the per-user General bucket).
            Self::Mcp => Quota::per_minute(nonzero!(600u32)),
            // ~10/min, burst 10: a device opens one pairing per 10-minute code.
            Self::PrinterPair => Quota::per_minute(nonzero!(10u32)),
            // ~120/min: twelve polls a minute per pairing device, ten devices at once.
            Self::PrinterToken => Quota::per_minute(nonzero!(120u32)),
            // ~300/min: a long-polling printer makes a few calls a minute (a wait=0 poller
            // every 2 s, 30); room for ten busy printers behind one NAT.
            Self::PrinterDevice => Quota::per_minute(nonzero!(300u32)),
            // ~30/min: a person types a code a few times at most.
            Self::PrinterClaim => Quota::per_minute(nonzero!(30u32)),
            // The printer's pairing quotas, for the same reasons.
            Self::LifeDevicePair => Quota::per_minute(nonzero!(10u32)),
            Self::LifeDeviceToken => Quota::per_minute(nonzero!(120u32)),
            // ~600/min: a device at a busy table sends up to ~4 coalesced deltas a second in
            // a burst beside its long poll; room for several devices behind one NAT.
            Self::LifeDevice => Quota::per_minute(nonzero!(600u32)),
            // ~30/min: ten spoken prints, a table's worth; one account is allowed five a minute.
            Self::LifeDeviceVoice => Quota::per_minute(nonzero!(30u32)),
            Self::LifeDeviceClaim => Quota::per_minute(nonzero!(30u32)),
            // The printer's four quotas, for the same reasons.
            Self::CardDisplayPair => Quota::per_minute(nonzero!(10u32)),
            Self::CardDisplayToken => Quota::per_minute(nonzero!(120u32)),
            Self::CardDisplayDevice => Quota::per_minute(nonzero!(300u32)),
            Self::CardDisplayClaim => Quota::per_minute(nonzero!(30u32)),
        }
    }

    /// Stable Redis key-class token for this route (`rl:auth:<class>:<ip>`). Kept
    /// next to the enum so the key naming can't drift from the variants.
    pub(super) fn class(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::Register => "register",
            Self::EmailSend => "email_send",
            Self::Token => "token",
            Self::PublicCatalog => "public_catalog",
            Self::PublicHoldings => "public_holdings",
            Self::PlayPublic => "play_public",
            Self::PlayJoin => "play_join",
            Self::OAuthRegister => "oauth_register",
            Self::OAuthToken => "oauth_token",
            Self::Mcp => "mcp",
            Self::PrinterPair => "printer_pair",
            Self::PrinterToken => "printer_token",
            Self::PrinterDevice => "printer_device",
            Self::PrinterClaim => "printer_claim",
            Self::LifeDevicePair => "life_device_pair",
            Self::LifeDeviceToken => "life_device_token",
            Self::LifeDevice => "life_device",
            Self::LifeDeviceVoice => "life_device_voice",
            Self::LifeDeviceClaim => "life_device_claim",
            Self::CardDisplayPair => "card_display_pair",
            Self::CardDisplayToken => "card_display_token",
            Self::CardDisplayDevice => "card_display_device",
            Self::CardDisplayClaim => "card_display_claim",
        }
    }
}

/// One keyed limiter per auth route class, plus the shared clock (for computing
/// `Retry-After`). Held in `AppState` and cloned cheaply (each limiter is an
/// `Arc` internally via the shared state store).
pub struct RateLimiters {
    login: KeyedLimiter,
    register: KeyedLimiter,
    email_send: KeyedLimiter,
    token: KeyedLimiter,
    public_catalog: KeyedLimiter,
    public_holdings: KeyedLimiter,
    play_public: KeyedLimiter,
    play_join: KeyedLimiter,
    oauth_register: KeyedLimiter,
    oauth_token: KeyedLimiter,
    mcp: KeyedLimiter,
    printer_pair: KeyedLimiter,
    printer_token: KeyedLimiter,
    printer_device: KeyedLimiter,
    printer_claim: KeyedLimiter,
    life_device_pair: KeyedLimiter,
    life_device_token: KeyedLimiter,
    life_device: KeyedLimiter,
    life_device_voice: KeyedLimiter,
    life_device_claim: KeyedLimiter,
    card_display_pair: KeyedLimiter,
    card_display_token: KeyedLimiter,
    card_display_device: KeyedLimiter,
    card_display_claim: KeyedLimiter,
    clock: DefaultClock,
}

impl Default for RateLimiters {
    fn default() -> Self {
        // `keyed` builds each limiter on `DefaultClock` (the global quanta clock);
        // the `clock` we keep for `Retry-After` reads the same timeline, so
        // `wait_time_from` lines up with each limiter's internal instants.
        Self {
            login: RateLimiter::keyed(IpRoute::Login.quota()),
            register: RateLimiter::keyed(IpRoute::Register.quota()),
            email_send: RateLimiter::keyed(IpRoute::EmailSend.quota()),
            token: RateLimiter::keyed(IpRoute::Token.quota()),
            public_catalog: RateLimiter::keyed(IpRoute::PublicCatalog.quota()),
            public_holdings: RateLimiter::keyed(IpRoute::PublicHoldings.quota()),
            play_public: RateLimiter::keyed(IpRoute::PlayPublic.quota()),
            play_join: RateLimiter::keyed(IpRoute::PlayJoin.quota()),
            oauth_register: RateLimiter::keyed(IpRoute::OAuthRegister.quota()),
            oauth_token: RateLimiter::keyed(IpRoute::OAuthToken.quota()),
            mcp: RateLimiter::keyed(IpRoute::Mcp.quota()),
            printer_pair: RateLimiter::keyed(IpRoute::PrinterPair.quota()),
            printer_token: RateLimiter::keyed(IpRoute::PrinterToken.quota()),
            printer_device: RateLimiter::keyed(IpRoute::PrinterDevice.quota()),
            printer_claim: RateLimiter::keyed(IpRoute::PrinterClaim.quota()),
            life_device_pair: RateLimiter::keyed(IpRoute::LifeDevicePair.quota()),
            life_device_token: RateLimiter::keyed(IpRoute::LifeDeviceToken.quota()),
            life_device: RateLimiter::keyed(IpRoute::LifeDevice.quota()),
            life_device_voice: RateLimiter::keyed(IpRoute::LifeDeviceVoice.quota()),
            life_device_claim: RateLimiter::keyed(IpRoute::LifeDeviceClaim.quota()),
            card_display_pair: RateLimiter::keyed(IpRoute::CardDisplayPair.quota()),
            card_display_token: RateLimiter::keyed(IpRoute::CardDisplayToken.quota()),
            card_display_device: RateLimiter::keyed(IpRoute::CardDisplayDevice.quota()),
            card_display_claim: RateLimiter::keyed(IpRoute::CardDisplayClaim.quota()),
            clock: DefaultClock::default(),
        }
    }
}

impl RateLimiters {
    fn limiter(&self, route: IpRoute) -> &KeyedLimiter {
        match route {
            IpRoute::Login => &self.login,
            IpRoute::Register => &self.register,
            IpRoute::EmailSend => &self.email_send,
            IpRoute::Token => &self.token,
            IpRoute::PublicCatalog => &self.public_catalog,
            IpRoute::PublicHoldings => &self.public_holdings,
            IpRoute::PlayPublic => &self.play_public,
            IpRoute::PlayJoin => &self.play_join,
            IpRoute::OAuthRegister => &self.oauth_register,
            IpRoute::OAuthToken => &self.oauth_token,
            IpRoute::Mcp => &self.mcp,
            IpRoute::PrinterPair => &self.printer_pair,
            IpRoute::PrinterToken => &self.printer_token,
            IpRoute::PrinterDevice => &self.printer_device,
            IpRoute::PrinterClaim => &self.printer_claim,
            IpRoute::LifeDevicePair => &self.life_device_pair,
            IpRoute::LifeDeviceToken => &self.life_device_token,
            IpRoute::LifeDevice => &self.life_device,
            IpRoute::LifeDeviceVoice => &self.life_device_voice,
            IpRoute::LifeDeviceClaim => &self.life_device_claim,
            IpRoute::CardDisplayPair => &self.card_display_pair,
            IpRoute::CardDisplayToken => &self.card_display_token,
            IpRoute::CardDisplayDevice => &self.card_display_device,
            IpRoute::CardDisplayClaim => &self.card_display_claim,
        }
    }

    /// Check one request against `route`'s limiter for `ip`. `Ok(())` if allowed;
    /// `Err(retry_after)` (rounded up to whole seconds, min 1) if limited.
    pub(super) fn check(&self, route: IpRoute, ip: IpAddr) -> Result<(), Duration> {
        match self.limiter(route).check_key(&rate_limit_key(ip)) {
            Ok(()) => Ok(()),
            Err(not_until) => {
                let wait = not_until.wait_time_from(self.clock.now());
                Err(retry_after_from_wait(wait))
            }
        }
    }

    /// Drop keys whose limiter cell has fully replenished, bounding memory. Called
    /// periodically from the maintenance task.
    pub(super) fn retain_recent(&self) {
        self.login.retain_recent();
        self.register.retain_recent();
        self.email_send.retain_recent();
        self.token.retain_recent();
        self.public_catalog.retain_recent();
        self.public_holdings.retain_recent();
        self.play_public.retain_recent();
        self.play_join.retain_recent();
        self.oauth_register.retain_recent();
        self.oauth_token.retain_recent();
        self.mcp.retain_recent();
        self.printer_pair.retain_recent();
        self.printer_token.retain_recent();
        self.printer_device.retain_recent();
        self.printer_claim.retain_recent();
        self.life_device_pair.retain_recent();
        self.life_device_token.retain_recent();
        self.life_device.retain_recent();
        self.life_device_voice.retain_recent();
        self.life_device_claim.retain_recent();
        self.card_display_pair.retain_recent();
        self.card_display_token.retain_recent();
        self.card_display_device.retain_recent();
        self.card_display_claim.retain_recent();
    }
}

/// Axum middleware: enforce the per-IP limit for the request's auth route class.
/// A non-auth path, a disabled limiter, or an unresolvable client IP all pass
/// through. A limited request is a `429` carrying `Retry-After` and the standard
/// `{ "error": … }` body.
pub async fn rate_limit(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if !state.config.rate_limit_enabled {
        return next.run(request).await;
    }
    let Some(route) = IpRoute::from_path(request.uri().path()) else {
        return next.run(request).await;
    };

    let peer = request
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|ci| ci.0.ip());
    let Some(ip) = resolve_client_ip(request.headers(), peer, state.config.trust_proxy_headers)
    else {
        // No resolvable client IP: nothing to key on, so fail open.
        return next.run(request).await;
    };

    match state.rate_limiters.check(route, ip).await {
        Ok(()) => next.run(request).await,
        Err(retry_after) => {
            tracing::info!(%ip, path = %request.uri().path(), "auth request rate-limited");
            (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after.as_secs().to_string())],
                axum::Json(json!({ "error": "too many requests; please slow down" })),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_allows_the_burst_then_blocks() {
        let limiters = RateLimiters::default();
        let ip: IpAddr = "203.0.113.7".parse().unwrap();

        // Register allows a burst of 5, then the 6th is limited.
        for i in 0..5 {
            assert!(
                limiters.check(IpRoute::Register, ip).is_ok(),
                "request {i} within the burst should pass"
            );
        }
        let retry = limiters
            .check(IpRoute::Register, ip)
            .expect_err("the 6th register is limited");
        assert!(retry.as_secs() >= 1);
    }

    #[test]
    fn ipv6_addresses_are_keyed_by_their_64_prefix() {
        let limiters = RateLimiters::default();
        // Two addresses in the same /64 share a bucket, so rotating within it
        // can't dodge the limit.
        let a: IpAddr = "2001:db8:abcd:1234::1".parse().unwrap();
        let b: IpAddr = "2001:db8:abcd:1234:ffff:ffff:ffff:ffff".parse().unwrap();
        for _ in 0..5 {
            let _ = limiters.check(IpRoute::Register, a);
        }
        assert!(
            limiters.check(IpRoute::Register, b).is_err(),
            "a sibling /128 in the same /64 shares the bucket"
        );

        // A different /64 has its own budget.
        let c: IpAddr = "2001:db8:abcd:9999::1".parse().unwrap();
        assert!(limiters.check(IpRoute::Register, c).is_ok());
    }

    #[test]
    fn auth_route_classifies_each_endpoint() {
        // The three token-consuming endpoints share the looser Token class — in
        // particular email-first registration's completion step, so it isn't
        // silently unlimited or lumped in with account creation.
        assert_eq!(
            IpRoute::from_path("/api/auth/complete-registration"),
            Some(IpRoute::Token)
        );
        assert_eq!(
            IpRoute::from_path("/api/auth/verify-email"),
            Some(IpRoute::Token)
        );
        assert_eq!(
            IpRoute::from_path("/api/auth/reset-password"),
            Some(IpRoute::Token)
        );
        // The CLI's code-for-session exchange is an unauthenticated token
        // consumption, so it rides the same Token class.
        assert_eq!(
            IpRoute::from_path("/api/auth/cli/token"),
            Some(IpRoute::Token)
        );

        // Re-proving the password to delete an account shares login's budget.
        for path in ["/api/auth/login", "/api/auth/account/delete"] {
            assert_eq!(IpRoute::from_path(path), Some(IpRoute::Login), "{path}");
        }

        // Account creation and the email-sending endpoints keep their own classes.
        assert_eq!(
            IpRoute::from_path("/api/auth/register"),
            Some(IpRoute::Register)
        );
        assert_eq!(
            IpRoute::from_path("/api/auth/forgot-password"),
            Some(IpRoute::EmailSend)
        );
        assert_eq!(
            IpRoute::from_path("/api/auth/resend-verification"),
            Some(IpRoute::EmailSend)
        );

        // The OAuth authorization server's two unauthenticated POSTs have their own
        // (deliberately loose) classes; its session-only consent and grant routes are
        // per-user limited instead, so they stay out of here.
        assert_eq!(
            IpRoute::from_path("/api/oauth/register"),
            Some(IpRoute::OAuthRegister)
        );
        assert_eq!(
            IpRoute::from_path("/api/oauth/token"),
            Some(IpRoute::OAuthToken)
        );
        // RFC 7009 revocation rides the token endpoint's class.
        assert_eq!(
            IpRoute::from_path("/api/oauth/revoke"),
            Some(IpRoute::OAuthToken)
        );
        assert_eq!(IpRoute::from_path("/api/oauth/authorize"), None);
        assert_eq!(IpRoute::from_path("/api/oauth/authorize/preview"), None);
        assert_eq!(IpRoute::from_path("/api/auth/oauth-grants"), None);

        // The MCP endpoint has its own generous backstop class; only the exact path.
        assert_eq!(IpRoute::from_path("/api/mcp"), Some(IpRoute::Mcp));
        assert_eq!(IpRoute::from_path("/api/mcp/x"), None);

        // The printer device protocol and the signed-in pairing claim have their own
        // classes; the rest of the printer surface is per-user limited only.
        assert_eq!(
            IpRoute::from_path("/api/printers/device/pair"),
            Some(IpRoute::PrinterPair)
        );
        assert_eq!(
            IpRoute::from_path("/api/printers/device/token"),
            Some(IpRoute::PrinterToken)
        );
        for device in [
            "/api/printers/device/jobs/next",
            "/api/printers/device/jobs/7/raster",
            "/api/printers/device/jobs/7/ack",
        ] {
            assert_eq!(
                IpRoute::from_path(device),
                Some(IpRoute::PrinterDevice),
                "{device}"
            );
        }
        for claim in [
            "/api/printers/pairing/preview",
            "/api/printers/pairing/approve",
        ] {
            assert_eq!(IpRoute::from_path(claim), Some(IpRoute::PrinterClaim));
        }
        for per_user_only in ["/api/printers", "/api/printers/3", "/api/printers/3/jobs"] {
            assert_eq!(IpRoute::from_path(per_user_only), None, "{per_user_only}");
        }

        // The card displays mirror the printer's classes too.
        for (path, route, class, per_minute) in [
            (
                "/api/card-displays/device/pair",
                IpRoute::CardDisplayPair,
                "card_display_pair",
                10,
            ),
            (
                "/api/card-displays/device/token",
                IpRoute::CardDisplayToken,
                "card_display_token",
                120,
            ),
            (
                "/api/card-displays/device/state",
                IpRoute::CardDisplayDevice,
                "card_display_device",
                300,
            ),
            (
                "/api/card-displays/device/frames/41ab/raster",
                IpRoute::CardDisplayDevice,
                "card_display_device",
                300,
            ),
            (
                "/api/card-displays/device/frames/41ab/ack",
                IpRoute::CardDisplayDevice,
                "card_display_device",
                300,
            ),
            (
                "/api/card-displays/pairing/preview",
                IpRoute::CardDisplayClaim,
                "card_display_claim",
                30,
            ),
            (
                "/api/card-displays/pairing/approve",
                IpRoute::CardDisplayClaim,
                "card_display_claim",
                30,
            ),
        ] {
            assert_eq!(IpRoute::from_path(path), Some(route), "{path}");
            assert_eq!(route.class(), class);
            assert_eq!(route.quota().burst_size().get(), per_minute, "{class}");
        }
        for per_user_only in [
            "/api/card-displays",
            "/api/card-displays/3",
            "/api/card-displays/3/card",
            "/api/card-displays/3/preview",
        ] {
            assert_eq!(IpRoute::from_path(per_user_only), None, "{per_user_only}");
        }

        // The life-counter devices mirror the printer's classes.
        assert_eq!(
            IpRoute::from_path("/api/life-devices/device/pair"),
            Some(IpRoute::LifeDevicePair)
        );
        assert_eq!(
            IpRoute::from_path("/api/life-devices/device/token"),
            Some(IpRoute::LifeDeviceToken)
        );
        for device in [
            "/api/life-devices/device/games",
            "/api/life-devices/device/games/42",
            "/api/life-devices/device/games/42/players/7/life",
            // Not a voice route, whatever its ids spell.
            "/api/life-devices/device/games/voice",
            "/api/life-devices/device/games/42/players/voice/life",
        ] {
            assert_eq!(
                IpRoute::from_path(device),
                Some(IpRoute::LifeDevice),
                "{device}"
            );
        }
        // Its voice-print routes have their own, tighter class.
        for voice in [
            "/api/life-devices/device/games/42/voice/transcribe",
            "/api/life-devices/device/games/42/voice/assist",
            "/api/life-devices/device/voice/proposals/3f9a/print",
        ] {
            assert_eq!(
                IpRoute::from_path(voice),
                Some(IpRoute::LifeDeviceVoice),
                "{voice}"
            );
        }
        assert_eq!(IpRoute::LifeDeviceVoice.quota().burst_size().get(), 30);
        for claim in [
            "/api/life-devices/pairing/preview",
            "/api/life-devices/pairing/approve",
        ] {
            assert_eq!(IpRoute::from_path(claim), Some(IpRoute::LifeDeviceClaim));
        }
        for per_user_only in ["/api/life-devices", "/api/life-devices/3"] {
            assert_eq!(IpRoute::from_path(per_user_only), None, "{per_user_only}");
        }
        // Distinct Redis key classes.
        let classes = [
            IpRoute::LifeDevicePair.class(),
            IpRoute::LifeDeviceToken.class(),
            IpRoute::LifeDevice.class(),
            IpRoute::LifeDeviceVoice.class(),
            IpRoute::LifeDeviceClaim.class(),
        ];
        assert_eq!(
            classes,
            [
                "life_device_pair",
                "life_device_token",
                "life_device",
                "life_device_voice",
                "life_device_claim"
            ]
        );

        // Session ops we deliberately don't per-IP limit fall through to `None`.
        assert_eq!(IpRoute::from_path("/api/auth/refresh"), None);
    }

    #[test]
    fn public_surfaces_classify_with_their_exclusions() {
        // The DB-query catalog reads are limited (issue #413)...
        for catalog in [
            "/api/games/mtg/cards",
            "/api/games/mtg/card-names",
            "/api/games/mtg/cards/abc123",
            "/api/games/mtg/cards/abc123/prices",
            "/api/games/mtg/sets",
            "/api/games/mtg/products/17/cards/sections",
            "/api/games/mtg/rules",
            "/api/games/mtg/rules/702.19b",
            "/api/games/mtg/trends",
            "/api/games/mtg/stats/precons",
        ] {
            assert_eq!(
                IpRoute::from_path(catalog),
                Some(IpRoute::PublicCatalog),
                "{catalog} should be the public-catalog class"
            );
        }

        // ...but the art proxies (dozens per legitimate grid page), the SPA's
        // ingest-status poll, and the authed scan POST are deliberately not.
        for excluded in [
            "/api/games/mtg/cards/abc123/image",
            "/api/games/mtg/products/17/image",
            "/api/games/mtg/sets/neo/icon",
            "/api/games/mtg/status",
            "/api/games/mtg/scan",
        ] {
            assert_eq!(
                IpRoute::from_path(excluded),
                None,
                "{excluded} is un-limited"
            );
        }

        // The exclusions are structural, not suffix matches: an attacker-chosen
        // `{id}` segment spelling an excluded word still routes to a DB-query
        // handler (get_card / get_set / get_product) and MUST stay limited.
        for dodge in [
            "/api/games/mtg/cards/scan",
            "/api/games/mtg/cards/image",
            "/api/games/mtg/cards/status",
            "/api/games/mtg/sets/icon",
            "/api/games/mtg/products/status",
            "/api/games/mtg/products/17/icon",
        ] {
            assert_eq!(
                IpRoute::from_path(dodge),
                Some(IpRoute::PublicCatalog),
                "{dodge} must not dodge the limiter"
            );
        }

        // The bare game list is static (no DB) and un-limited.
        assert_eq!(IpRoute::from_path("/api/games"), None);

        // The public sharing surface — including the body-keyed owned POST, its
        // only shield — is the holdings class.
        for holdings in [
            "/api/u/alice-1234",
            "/api/u/alice-1234/mtg",
            "/api/u/alice-1234/mtg/summary",
            "/api/u/alice-1234/mtg/owned",
            "/api/u/alice-1234/decks/7",
        ] {
            assert_eq!(
                IpRoute::from_path(holdings),
                Some(IpRoute::PublicHoldings),
                "{holdings} should be the public-holdings class"
            );
        }

        // The play table's guest half is limited, with joining (a row per call) in its
        // own tighter class; the host's session-only list/create is per-user limited
        // instead, so it stays out of here.
        for play in [
            "/api/tools/mtg/play/rooms/ABC234",
            "/api/tools/mtg/play/rooms/ABC234/ws",
            "/api/tools/mtg/play/rooms/ABC234/seats/7/deck",
            "/api/tools/mtg/play/rooms/ABC234/seats/7/ready",
            "/api/tools/mtg/play/rooms/ABC234/seats/7",
        ] {
            assert_eq!(
                IpRoute::from_path(play),
                Some(IpRoute::PlayPublic),
                "{play} should be the play-public class"
            );
        }
        assert_eq!(
            IpRoute::from_path("/api/tools/mtg/play/rooms/ABC234/join"),
            Some(IpRoute::PlayJoin)
        );
        assert_eq!(IpRoute::from_path("/api/tools/mtg/play/rooms"), None);
        // The life counter is authenticated end to end, so it has no per-IP class.
        assert_eq!(IpRoute::from_path("/api/tools/mtg/life/sessions"), None);
        // A room code spelling a static segment stays in the read class — the match is
        // structural, so it can't be talked into the write one.
        assert_eq!(
            IpRoute::from_path("/api/tools/mtg/play/rooms/join"),
            Some(IpRoute::PlayPublic)
        );

        // Sitemaps / OpenAPI / config / mirror stay un-limited (crawler-driven or
        // DB-free; the CDN owns their caching story).
        for other in ["/api/sitemap.xml", "/api/openapi.json", "/api/config"] {
            assert_eq!(IpRoute::from_path(other), None, "{other} is un-limited");
        }
    }

    #[test]
    fn limits_are_per_ip_and_per_route() {
        let limiters = RateLimiters::default();
        let a: IpAddr = "203.0.113.1".parse().unwrap();
        let b: IpAddr = "203.0.113.2".parse().unwrap();

        // Exhaust register for `a`.
        for _ in 0..5 {
            let _ = limiters.check(IpRoute::Register, a);
        }
        assert!(limiters.check(IpRoute::Register, a).is_err());

        // A different IP is unaffected...
        assert!(limiters.check(IpRoute::Register, b).is_ok());
        // ...and a different route for the same IP has its own budget.
        assert!(limiters.check(IpRoute::Login, a).is_ok());
    }
}
