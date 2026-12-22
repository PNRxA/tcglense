//! Per-user limiter: the [`UserRateLimiters`] limiter set + the [`user_rate_limit`]
//! axum middleware guarding the authenticated API surface. See the module docs in
//! [`super`].

use std::time::Duration;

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

use crate::{
    auth::{bearer::UnresolvedDelegated, jwt::decode_token},
    config::Config,
    state::AppState,
};

use super::retry_after_from_wait;

/// A per-user limiter keyed by the authenticated user's id (`users.id`), decoded
/// from the request's access token.
pub(super) type UserKeyedLimiter = RateLimiter<i32, DefaultKeyedStateStore<i32>, DefaultClock>;

/// The per-user rate-limit classes for the authenticated API surface. Each gets its
/// own keyed limiter + quota, so a burst of imports can't spend a browse session's
/// budget and vice versa (mirroring [`super::per_ip::IpRoute`]'s per-IP split).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UserRoute {
    /// General authenticated requests — collection reads, absolute-count edits,
    /// batch owned-count lookups, `me`. A generous ceiling for a signed-in human.
    General,
    /// The whole-collection analytics reads that scan every held card/product
    /// against its full captured daily price history (`value-history`, `movers`), seek
    /// every held item's two daily anchors (`value-change`), fold
    /// every held card into the `breakdown` (the wish-list twin included), or
    /// stream the entire holding as a file (the CSV `export` and the uncapped
    /// card-list `cards/export` drains, the wish-list twin included). Each is far
    /// heavier than a page read and un-cacheable (`no-store`, per-user), so it gets a
    /// bucket tighter than `General` — capping how fast one account can drive
    /// full-history revaluation scans against the weak prod Postgres — but roomier
    /// than `Import`, since a human flips chart ranges in bursts.
    Analytics,
    /// The expensive collection/deck import and file/paste-upload endpoints, which do
    /// real server-side work (an upstream fetch, a parse of untrusted content, or
    /// database writes). A much tighter cap.
    Import,
    /// A signed-in request that checks the account's password (deleting the account). The
    /// per-IP `Login` class covers it too, but a stolen session guessing from many addresses
    /// is only bounded by the account.
    Credential,
}

impl UserRoute {
    /// Classify an authenticated request path into its per-user quota class. `{game}`
    /// is a path variable, so this matches on the trailing segments after
    /// `/api/collection/{game}`, `/api/wishlist/{game}`, or `/api/decks/{game}`;
    /// everything else (reads, edits, `me`, an unknown path) falls into the generous
    /// [`Self::General`] bucket.
    pub(super) fn from_path(path: &str) -> Self {
        if path == "/api/auth/account/delete" {
            return Self::Credential;
        }

        if let Some(rest) = path.strip_prefix("/api/collection/")
            && let Some((_game, tail)) = rest.split_once('/')
        {
            if matches!(tail, "import" | "import/csv" | "import/text") {
                return Self::Import;
            }
            // Whole-collection × full-history scans, the whole-collection breakdown
            // (issue #680) and the CSV and card-list export streams: heavy and
            // un-cacheable at the HTTP layer, so tighter than General but not as tight
            // as Import.
            if matches!(
                tail,
                "value-history"
                    | "value-change"
                    | "movers"
                    | "breakdown"
                    | "export"
                    | "cards/export"
            ) {
                return Self::Analytics;
            }
            // "What can I build" (issue #762): every precon's decklist against the whole
            // collection (the ranking), or one precon's shortfall priced through the needed
            // fold (the detail and its buy list) — the collection analytics' shape, so their
            // bucket.
            if tail.starts_with("buildable/") {
                return Self::Analytics;
            }
        }

        // Adding someone's public deck to the caller's collection is the owner-deck write
        // below addressed by handle (`/api/u/{handle}/decks/{id}/collection`): the same
        // import-engine work, so the same bucket.
        if let Some(rest) = path.strip_prefix("/api/u/")
            && let Some((_handle, tail)) = rest.split_once('/')
            && tail.starts_with("decks/")
            && tail.rsplit('/').next() == Some("collection")
        {
            return Self::Import;
        }

        // The wish list's card-list export and breakdown are the collection ones' twins:
        // the same uncapped whole-holdings drain / scan, so the same tighter bucket. Its
        // shopping list (`buy-list`, issue #292) is the same shape one size down — a
        // `COUNT(*)` over the whole filtered wish list plus a 500-row projection, and a
        // product page besides — so it rides the same bucket rather than the browse budget.
        if let Some(rest) = path.strip_prefix("/api/wishlist/")
            && let Some((_game, "cards/export" | "breakdown" | "buy-list")) = rest.split_once('/')
        {
            return Self::Analytics;
        }

        // Binders: importing a set's / sealed product's contents (`{binder_id}/import`, up to
        // the 1,080-slot cap in one transaction, a linked binder's collection reads and adds
        // included) is a bulk write the size of an import, so the import's bucket; its dry run
        // (`import/preview`) plans the same thing against the whole collection without
        // writing — the analytics' shape. (Create-with-import charges `Import` in-handler.)
        // Filling a linked binder's reserved slots from the collection
        // (`{binder_id}/reservations/fill`) is the import's write over its gaps — up to the
        // slot cap in one transaction, a whole-collection cover read — so the same bucket, as
        // is adding the gaps to the wish list (`{binder_id}/reservations/wishlist`, one wish-list
        // write per distinct gap card in one transaction, after the same cover read). The gaps'
        // shopping list (`{binder_id}/reservations/buy-list`) is that cover read without a
        // write, shaped like the other buy lists — the analytics bucket they ride.
        if let Some(rest) = path.strip_prefix("/api/binders/")
            && let Some((_game, tail)) = rest.split_once('/')
        {
            if tail == "import/preview" {
                return Self::Analytics;
            }
            match tail.split_once('/') {
                Some((_binder, "import" | "reservations/fill" | "reservations/wishlist")) => {
                    return Self::Import;
                }
                Some((_binder, "reservations/buy-list")) => return Self::Analytics,
                _ => {}
            }
        }

        // The life counter's play stats: every finished game's seats plus a grouped aggregate
        // over their whole event history — a whole-history scan, so the analytics bucket. The
        // per-deck record beside it (`life/decks`) predates the class and stays General.
        if let Some(rest) = path.strip_prefix("/api/tools/")
            && let Some((_game, "life/stats")) = rest.split_once('/')
        {
            return Self::Analytics;
        }

        // Thermal printers: a card print renders the card server-side — an art fetch through
        // the image cache plus a few milliseconds of CPU — and queues paper, so it takes the
        // expensive-write bucket the imports use; its preview is the same render as a read
        // (memoised per card), so the analytics bucket. A slip print (`{id}/slips`) queues
        // paper too, so the same Import bucket; the slip preview (`slips/preview`) and the
        // slip catalog stay General on purpose — no art, no DB, a few milliseconds under the
        // render limit, and the SPA re-previews as a custom token is typed. The printer id is
        // a path segment.
        if let Some(rest) = path.strip_prefix("/api/printers/") {
            if rest == "preview" {
                return Self::Analytics;
            }
            if let Some((id, "print" | "slips")) = rest.split_once('/')
                && id != "slips"
            {
                return Self::Import;
            }
        }

        // Card displays: a preview renders a card for the display's panel — the printer preview's
        // shape (memoised), so its bucket. Sending a card only stores what to show, so it stays
        // General. The display id is a path segment (`pairing/preview` is not one).
        if let Some(rest) = path.strip_prefix("/api/card-displays/")
            && let Some((id, "preview")) = rest.split_once('/')
            && id != "pairing"
        {
            return Self::Analytics;
        }

        if let Some(rest) = path.strip_prefix("/api/decks/")
            && let Some((_game, tail)) = rest.split_once('/')
        {
            // Saving a simulated opening as a deck (`from-opening`, issue #763) re-runs a
            // seeded opening of up to 1,200 cards and writes them in one transaction — a bulk
            // write the size of an import, so the import's bucket.
            if matches!(tail, "import" | "from-opening") {
                return Self::Import;
            }
            // The deck shopping list as bulk-buy rows (issue #292): the wish-list buy list's
            // deck twin, so the same tighter bucket it has — a whole-account demand scan
            // against the whole collection on every call.
            if tail == "needed/buy-list" {
                return Self::Analytics;
            }
            // Held cards shared across decks (issue #762): the same whole-account demand scan
            // against the whole collection, so the same tighter bucket. The plain `needed`
            // list it sits beside stays General (it predates the class and keeps its budget).
            if tail == "shared-cards" {
                return Self::Analytics;
            }
            // "Add to collection" (`{deck_id}/collection` and `precons/{slug}/collection`):
            // the deck's or precon's rows through the collection importer's own `merge` —
            // the foil-★ pair scan, a full read of the caller's holdings and one upsert per
            // card in a transaction — i.e. exactly the work the CSV/paste import does inline,
            // so it takes that write's bucket rather than General's 300/min.
            if tail.rsplit('/').next() == Some("collection") {
                return Self::Import;
            }
            // Deck analysis (issue #596): each of these folds every card in the deck, the
            // goldfish shuffles one slot per copy on top, and the token read follows the fold
            // with a catalog lookup per referenced token printing — as does the pricing
            // breakdown (issue #672), which loads every priced printing of every card in the
            // deck, and the suggestions read (issue #684), which scans the caller's whole
            // collection. The group odds (issue #763) fold the library and run a bounded DP.
            // Cheap for a real deck, but the same "whole-holdings scan per
            // request" shape as the collection analytics above, so the same tighter bucket
            // rather than the generous General one.
            if matches!(
                tail.rsplit('/').next(),
                Some(
                    "stats"
                        | "odds"
                        | "legality"
                        | "bracket"
                        | "tokens"
                        | "mana"
                        | "roles"
                        | "goldfish"
                        | "pricing"
                        | "combos"
                        | "suggestions"
                )
            ) {
                return Self::Analytics;
            }
        }

        Self::General
    }

    /// Per-user quota: a sustained rate with an initial burst allowance (governor's
    /// GCRA starts the cell full, so up to `burst` requests pass immediately, then
    /// one every `period/burst`). `Quota::per_minute(n)` sets both to `n`.
    pub(super) fn quota(self) -> Quota {
        match self {
            // ~300/min (5/s): plenty for a human browsing + editing a collection
            // (list + summary + batch owned-count lookups per page), tight for a
            // script grinding the API.
            Self::General => Quota::per_minute(nonzero!(300u32)),
            // ~30/min (1 every 2s): comfortably absorbs a human flipping the value
            // chart / movers through its range toggles in a burst, while capping a
            // script to ~10× fewer full-history revaluation scans than General.
            Self::Analytics => Quota::per_minute(nonzero!(30u32)),
            // Imports are heavy and already globally serialised; a low per-user cap
            // stops one account queuing / CSV-spamming them.
            Self::Import => Quota::per_minute(nonzero!(10u32)),
            // ~5/min: a person mistypes a password a few times; nobody needs a sixth.
            Self::Credential => Quota::per_minute(nonzero!(5u32)),
        }
    }

    /// Stable Redis key-class token for this route (`rl:user:<class>:<uid>`). Kept
    /// next to the enum so the key naming can't drift from the variants.
    pub(super) fn class(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Analytics => "analytics",
            Self::Import => "import",
            Self::Credential => "credential",
        }
    }
}

/// The per-user classes an in-process caller may charge itself through
/// [`charge_user_class`]: a caller reached through a path the middleware classifies as
/// [`UserRoute::General`] (the one `/api/mcp` route) that does a stricter class's work.
/// `General` is deliberately absent — the middleware has already charged it for the
/// request, so this seam can never charge it a second time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StricterClass {
    /// The [`UserRoute::Analytics`] bucket (deck analysis, whole-holdings scans).
    Analytics,
    /// The [`UserRoute::Import`] bucket (the import engine's writes, e.g. add-to-collection).
    Import,
}

impl StricterClass {
    fn route(self) -> UserRoute {
        match self {
            Self::Analytics => UserRoute::Analytics,
            Self::Import => UserRoute::Import,
        }
    }

    /// The class's sustained budget, in charges a minute — read off the very [`Quota`]
    /// its buckets are built from, so a caller that names the budget (an MCP tool's
    /// description or refusal) can never drift from the limit that is enforced.
    pub(crate) fn per_minute(self) -> u32 {
        let interval = self.route().quota().replenish_interval().as_millis().max(1);
        u32::try_from(60_000 / interval).unwrap_or(u32::MAX)
    }
}

/// Charge one unit of `route` for `user_id` — the single check both the
/// [`user_rate_limit`] middleware and [`charge_user_class`] go through, so the two share
/// the switch, the buckets (same key, same quota, in-memory and Redis arms alike) and the
/// Redis arm's fail-open fallback. `Ok(())` = allowed (or limiting is off);
/// `Err(retry_after)` = limited.
async fn charge(state: &AppState, route: UserRoute, user_id: i32) -> Result<(), Duration> {
    if !state.config.rate_limit_enabled {
        return Ok(());
    }
    state.user_rate_limiters.check(route, user_id).await
}

/// Charge one unit of a stricter per-user class for an already-authenticated `user_id`,
/// against the very buckets the REST routes of that class drain, so an in-process caller
/// and the REST surface share one budget. `Err(retry_after)` (whole seconds, min 1) when
/// the class is exhausted — the caller must then refuse the work before doing any of it.
/// Fails open like the middleware: a Redis error falls back to the in-memory limiter, and
/// a disabled limiter (`RATE_LIMIT_ENABLED=false`) always allows.
pub(crate) async fn charge_user_class(
    state: &AppState,
    class: StricterClass,
    user_id: i32,
) -> Result<(), Duration> {
    charge(state, class.route(), user_id).await
}

/// One keyed limiter per per-user route class, plus the shared clock (for computing
/// `Retry-After`). Held in [`AppState`] and cloned cheaply (each limiter is `Arc`-y
/// internally via its shared state store). The per-user complement to
/// [`super::per_ip::RateLimiters`].
pub struct UserRateLimiters {
    general: UserKeyedLimiter,
    analytics: UserKeyedLimiter,
    import: UserKeyedLimiter,
    credential: UserKeyedLimiter,
    clock: DefaultClock,
}

impl Default for UserRateLimiters {
    fn default() -> Self {
        Self {
            general: RateLimiter::keyed(UserRoute::General.quota()),
            analytics: RateLimiter::keyed(UserRoute::Analytics.quota()),
            import: RateLimiter::keyed(UserRoute::Import.quota()),
            credential: RateLimiter::keyed(UserRoute::Credential.quota()),
            clock: DefaultClock::default(),
        }
    }
}

impl UserRateLimiters {
    fn limiter(&self, route: UserRoute) -> &UserKeyedLimiter {
        match route {
            UserRoute::General => &self.general,
            UserRoute::Analytics => &self.analytics,
            UserRoute::Import => &self.import,
            UserRoute::Credential => &self.credential,
        }
    }

    /// Check one request against `route`'s limiter for `user_id`. `Ok(())` if
    /// allowed; `Err(retry_after)` (rounded up to whole seconds, min 1) if limited.
    pub(super) fn check(&self, route: UserRoute, user_id: i32) -> Result<(), Duration> {
        match self.limiter(route).check_key(&user_id) {
            Ok(()) => Ok(()),
            Err(not_until) => {
                let wait = not_until.wait_time_from(self.clock.now());
                Err(retry_after_from_wait(wait))
            }
        }
    }

    /// Drop keys whose limiter cell has fully replenished, bounding memory. Called
    /// periodically from the maintenance task alongside
    /// [`super::per_ip::RateLimiters::retain_recent`].
    pub(super) fn retain_recent(&self) {
        self.general.retain_recent();
        self.analytics.retain_recent();
        self.import.retain_recent();
        self.credential.retain_recent();
    }
}

/// Pull the raw `Authorization: Bearer <token>` value out of a request, if present
/// and non-empty (the shared `auth::bearer` parse). Used by the JWT and delegated-credential
/// resolvers below.
fn bearer_token(request: &Request) -> Option<&str> {
    crate::auth::bearer::bearer_token(request.headers())
}

/// Pull the authenticated user id out of a request's `Authorization: Bearer` access
/// token, decoding (but deliberately *not* DB-loading) it — the rate check must be
/// cheap and run before any query. Returns `None` for an unauthenticated request or
/// an invalid/expired token: either way there's no user to key on, so the per-user
/// limiter is skipped.
fn bearer_user_id(request: &Request, config: &Config) -> Option<i32> {
    let token = bearer_token(request)?;
    decode_token(token, config).ok()?.sub.parse::<i32>().ok()
}

/// A delegated bearer credential the per-user limiter must resolve against the DB to find
/// its user: an API key (`tcgl_`) or an OAuth access token (`tcgo_`). Owned — rather than a
/// borrow of the request — deliberately: the caller resolves it across an `.await`, and
/// holding a `&Request` across that await would make the middleware future non-`Send`
/// (axum's `Body` isn't `Sync`).
enum DelegatedBearer {
    ApiKey(String),
    OAuth(String),
}

/// Extract a [`DelegatedBearer`], if the request carries one. A `tcgo_` token counts only
/// while OAuth is enabled — otherwise it is just an invalid credential, never a DB lookup
/// (the extractor 401s it the same way). `None` for a missing / JWT / unknown-label token.
fn bearer_delegated_token(request: &Request, config: &Config) -> Option<DelegatedBearer> {
    let token = bearer_token(request)?;
    if token.starts_with(crate::auth::api_key::KEY_PLAINTEXT_PREFIX) {
        Some(DelegatedBearer::ApiKey(token.to_owned()))
    } else if config.oauth_enabled() && token.starts_with(crate::oauth::ACCESS_TOKEN_PREFIX) {
        Some(DelegatedBearer::OAuth(token.to_owned()))
    } else {
        None
    }
}

/// Resolve a delegated credential to its user id, stashing the (no-stamp) resolution in the
/// request extensions for the auth extractor / MCP middleware to consume (`auth::bearer`).
/// An OAuth token resolves for **any** audience here — the limiter only keys on the user;
/// the consumer's `authenticate` is what refuses a token for the other resource. `None` =
/// no user to key on: a definitive miss (unknown / expired / revoked) also stashes an
/// [`UnresolvedDelegated`] marker so the consumer answers its `401` without a second
/// lookup; a lookup *error* stashes nothing, so the consumer retries it.
async fn resolve_delegated(
    state: &AppState,
    request: &mut Request,
    bearer: DelegatedBearer,
) -> Option<i32> {
    let (token, resolved) = match bearer {
        DelegatedBearer::ApiKey(token) => {
            let found = crate::auth::api_key::resolve_for_rate_limit(&state.db, &token).await;
            let found = found.map(|pre| {
                pre.map(|pre| {
                    let user_id = pre.resolved.user.id;
                    request.extensions_mut().insert(pre);
                    user_id
                })
            });
            (token, found)
        }
        DelegatedBearer::OAuth(token) => {
            let found = crate::oauth::resolve_for_rate_limit(&state.db, &token).await;
            let found = found.map(|pre| {
                pre.map(|pre| {
                    let user_id = pre.resolved.user.id;
                    request.extensions_mut().insert(pre);
                    user_id
                })
            });
            (token, found)
        }
    };
    match resolved {
        Ok(Some(user_id)) => Some(user_id),
        Ok(None) => {
            request
                .extensions_mut()
                .insert(UnresolvedDelegated::for_token(&token));
            None
        }
        Err(_) => None,
    }
}

/// Axum middleware: enforce the per-user limit for an authenticated request's class.
/// An unauthenticated request (no/invalid bearer token) or a disabled limiter passes
/// through untouched. A limited request is a `429` carrying `Retry-After` and the
/// standard `{ "error": … }` body — mirroring [`super::per_ip::rate_limit`], and
/// layered inside `no_store_layer` so the `429` is never shared-cached.
pub async fn user_rate_limit(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    if !state.config.rate_limit_enabled {
        return next.run(request).await;
    }
    // A session JWT resolves without a DB hit; fall back to an API-key / OAuth-token
    // lookup so delegated traffic is throttled per user rather than bypassing the cap —
    // landing in the **same** bucket as the user's session. The token is extracted (owned)
    // before the await so no `&request` borrow is held across it (which would make this
    // future non-`Send`). The resolution is the full one (credential ⋈ user) and is
    // stashed in the request extensions so the auth extractor consumes it instead of
    // re-querying — one point SELECT per keyed request where there used to be three
    // (issue #413).
    let user_id = match bearer_user_id(&request, &state.config) {
        Some(id) => id,
        None => match bearer_delegated_token(&request, &state.config) {
            Some(bearer) => match resolve_delegated(&state, &mut request, bearer).await {
                Some(user_id) => user_id,
                None => return next.run(request).await,
            },
            // No authenticated user to key on: nothing to limit here.
            None => return next.run(request).await,
        },
    };

    let route = UserRoute::from_path(request.uri().path());
    match charge(&state, route, user_id).await {
        Ok(()) => next.run(request).await,
        Err(retry_after) => {
            tracing::info!(
                user_id,
                path = %request.uri().path(),
                "authenticated request rate-limited per user"
            );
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
    fn user_import_class_allows_its_burst_then_blocks() {
        let limiters = UserRateLimiters::default();
        let user = 7;

        // The import class allows a burst of 10, then the 11th is limited.
        for i in 0..10 {
            assert!(
                limiters.check(UserRoute::Import, user).is_ok(),
                "import {i} within the burst should pass"
            );
        }
        let retry = limiters
            .check(UserRoute::Import, user)
            .expect_err("the 11th import is limited");
        assert!(retry.as_secs() >= 1);
    }

    #[test]
    fn deleting_an_account_rides_the_credential_class_alone() {
        assert_eq!(
            UserRoute::from_path("/api/auth/account/delete"),
            UserRoute::Credential
        );
        assert_eq!(UserRoute::from_path("/api/auth/me"), UserRoute::General);

        let limiters = UserRateLimiters::default();
        for _ in 0..5 {
            assert!(limiters.check(UserRoute::Credential, 7).is_ok());
        }
        assert!(limiters.check(UserRoute::Credential, 7).is_err());
        assert!(limiters.check(UserRoute::General, 7).is_ok());
    }

    #[test]
    fn user_general_class_allows_its_burst_then_blocks() {
        let limiters = UserRateLimiters::default();
        let user = 9;

        // The general class allows a burst of 300, then the 301st is limited — proof
        // that the authenticated read/edit surface IS throttled per user, not just the
        // tight import class. (At 300/min a replenished cell is ~200ms away, so the
        // retry is a positive sub-second wait rather than the import class's >=1s.)
        for i in 0..300 {
            assert!(
                limiters.check(UserRoute::General, user).is_ok(),
                "general request {i} within the burst should pass"
            );
        }
        let retry = limiters
            .check(UserRoute::General, user)
            .expect_err("the 301st general request is limited");
        assert!(
            !retry.is_zero(),
            "a limited request reports a positive retry-after"
        );
    }

    #[test]
    fn user_limits_are_per_user() {
        let limiters = UserRateLimiters::default();

        // Exhaust the import burst for user 1.
        for _ in 0..10 {
            let _ = limiters.check(UserRoute::Import, 1);
        }
        assert!(limiters.check(UserRoute::Import, 1).is_err());

        // A different user has its own budget and is unaffected.
        assert!(limiters.check(UserRoute::Import, 2).is_ok());
    }

    #[test]
    fn user_route_classes_are_independent() {
        let limiters = UserRateLimiters::default();
        let user = 42;

        // Exhaust the tight import class for the user...
        for _ in 0..10 {
            let _ = limiters.check(UserRoute::Import, user);
        }
        assert!(limiters.check(UserRoute::Import, user).is_err());

        // ...the general class is a separate, far larger budget — well past the
        // import burst (10), a browse session keeps flowing.
        for i in 0..50 {
            assert!(
                limiters.check(UserRoute::General, user).is_ok(),
                "general request {i} should pass while imports are exhausted"
            );
        }
    }

    #[test]
    fn user_analytics_class_allows_its_burst_then_blocks() {
        let limiters = UserRateLimiters::default();
        let user = 11;

        // The analytics class allows a burst of 30, then the 31st is limited — proof
        // the whole-collection × full-history scans (value-history / movers / export)
        // are capped tighter than the general read surface.
        for i in 0..30 {
            assert!(
                limiters.check(UserRoute::Analytics, user).is_ok(),
                "analytics request {i} within the burst should pass"
            );
        }
        let retry = limiters
            .check(UserRoute::Analytics, user)
            .expect_err("the 31st analytics request is limited");
        assert!(
            !retry.is_zero(),
            "a limited request reports a positive retry-after"
        );

        // A different class for the same user has its own budget (independence).
        assert!(limiters.check(UserRoute::General, user).is_ok());
    }

    #[test]
    fn user_route_classifies_expensive_endpoints() {
        // The import / sync / file-upload / paste endpoints are the tight class.
        assert_eq!(
            UserRoute::from_path("/api/collection/mtg/import"),
            UserRoute::Import
        );
        assert_eq!(
            UserRoute::from_path("/api/collection/mtg/import/csv"),
            UserRoute::Import
        );
        assert_eq!(
            UserRoute::from_path("/api/collection/mtg/import/text"),
            UserRoute::Import
        );
        assert_eq!(
            UserRoute::from_path("/api/decks/mtg/import"),
            UserRoute::Import
        );
        // Saving a simulated opening as a deck writes up to 1,200 cards in one go (#763).
        assert_eq!(
            UserRoute::from_path("/api/decks/mtg/from-opening"),
            UserRoute::Import
        );
        // Adding a deck or a precon to the collection runs the same reconcile engine the
        // CSV/paste import does, so it shares its bucket.
        assert_eq!(
            UserRoute::from_path("/api/decks/mtg/7/collection"),
            UserRoute::Import
        );
        assert_eq!(
            UserRoute::from_path("/api/decks/mtg/precons/turtle-power-tmc/collection"),
            UserRoute::Import
        );
        assert_eq!(
            UserRoute::from_path("/api/u/alice-0001/decks/7/collection"),
            UserRoute::Import
        );
        // A server-rendered card print is an expensive write; its preview the same render
        // as a read; the rest of the printer surface (raw raster, test print, lists) General.
        assert_eq!(
            UserRoute::from_path("/api/printers/3/print"),
            UserRoute::Import
        );
        assert_eq!(
            UserRoute::from_path("/api/printers/preview"),
            UserRoute::Analytics
        );
        // A slip print queues paper like a card print; the slip preview and catalog are
        // deliberately General (no art, no DB — re-previewed while a custom token is typed).
        assert_eq!(
            UserRoute::from_path("/api/printers/3/slips"),
            UserRoute::Import
        );
        for general in [
            "/api/printers",
            "/api/printers/3/jobs",
            "/api/printers/3/test-print",
            "/api/printers/3/print/x",
            "/api/printers/3/slips/x",
            "/api/printers/slips",
            "/api/printers/slips/preview",
            "/api/printers/slips/slips",
        ] {
            assert_eq!(
                UserRoute::from_path(general),
                UserRoute::General,
                "{general}"
            );
        }
        // A card display's preview renders; sending a card only stores what to show.
        assert_eq!(
            UserRoute::from_path("/api/card-displays/3/preview"),
            UserRoute::Analytics
        );
        for general in [
            "/api/card-displays",
            "/api/card-displays/3",
            "/api/card-displays/3/card",
            "/api/card-displays/3/preview/x",
            "/api/card-displays/pairing/preview",
            "/api/card-displays/pairing/approve",
        ] {
            assert_eq!(
                UserRoute::from_path(general),
                UserRoute::General,
                "{general}"
            );
        }
        // A binder import lays a whole set into one transaction; its dry run plans it
        // against the collection without writing. Every other binder route stays General.
        assert_eq!(
            UserRoute::from_path("/api/binders/mtg/7/import"),
            UserRoute::Import
        );
        assert_eq!(
            UserRoute::from_path("/api/binders/mtg/import/preview"),
            UserRoute::Analytics
        );
        // Filling the reserved gaps from the collection is the import's write over its gaps.
        assert_eq!(
            UserRoute::from_path("/api/binders/mtg/7/reservations/fill"),
            UserRoute::Import
        );
        // Adding the gaps to the wish list is a bulk write after the same cover read; their
        // shopping list is a buy list like the others.
        assert_eq!(
            UserRoute::from_path("/api/binders/mtg/7/reservations/wishlist"),
            UserRoute::Import
        );
        assert_eq!(
            UserRoute::from_path("/api/binders/mtg/7/reservations/buy-list"),
            UserRoute::Analytics
        );
        for general in [
            "/api/binders/mtg",
            "/api/binders/mtg/7",
            "/api/binders/mtg/7/cards",
            "/api/binders/mtg/7/arrange",
            "/api/binders/mtg/7/reservations",
            "/api/binders/mtg/7/reservations/0",
            "/api/binders/mtg/import",
        ] {
            assert_eq!(
                UserRoute::from_path(general),
                UserRoute::General,
                "{general}"
            );
        }

        // The whole-collection × full-history analytics reads + the export streams
        // (CSV and the uncapped card-list drains, the wish-list twin included) are the
        // intermediate analytics class (heavier than a page read, cheaper than an
        // import). A deck export is bounded to one deck, so it stays general.
        for analytics in [
            "/api/collection/mtg/value-history",
            "/api/collection/mtg/value-change",
            "/api/collection/mtg/movers",
            "/api/collection/mtg/breakdown",
            "/api/wishlist/mtg/breakdown",
            "/api/collection/mtg/export",
            "/api/collection/mtg/cards/export",
            "/api/wishlist/mtg/cards/export",
            "/api/wishlist/mtg/buy-list",
            "/api/decks/mtg/needed/buy-list",
            "/api/decks/mtg/shared-cards",
            // "What can I build" (issue #762): the precon ranking, a precon's missing cards
            // and their buy list.
            "/api/collection/mtg/buildable/precons",
            "/api/collection/mtg/buildable/precons/turtle-power-tmc",
            "/api/collection/mtg/buildable/precons/turtle-power-tmc/buy-list",
            // Deck analysis: each folds every card in the deck (issue #596).
            "/api/decks/mtg/7/stats",
            "/api/decks/mtg/7/odds",
            "/api/decks/mtg/7/legality",
            "/api/decks/mtg/7/bracket",
            "/api/decks/mtg/7/tokens",
            "/api/decks/mtg/7/mana",
            "/api/decks/mtg/7/roles",
            "/api/decks/mtg/7/goldfish",
            "/api/decks/mtg/7/pricing",
            "/api/decks/mtg/7/combos",
            "/api/decks/mtg/7/suggestions",
            // Personal play stats over every finished life-counter game.
            "/api/tools/mtg/life/stats",
        ] {
            assert_eq!(
                UserRoute::from_path(analytics),
                UserRoute::Analytics,
                "{analytics} should be the analytics class"
            );
        }

        // Reads, edits, job polling, and non-collection authenticated routes are general
        // (the rest of the wishlist surface included — it has no expensive import twin).
        for general in [
            "/api/collection/mtg",
            "/api/collection/mtg/summary",
            "/api/collection/mtg/sets",
            "/api/collection/mtg/cards/some-external-id",
            "/api/collection/mtg/import/jobs/1",
            "/api/decks/mtg",
            "/api/decks/mtg/1/export",
            "/api/decks/mtg/needed",
            "/api/u/alice-0001/decks/7/copy",
            "/api/wishlist/mtg",
            "/api/wishlist/mtg/counts",
            "/api/wishlist/mtg/cards/some-external-id",
            "/api/tools/mtg/life/decks",
            "/api/tools/mtg/life/sessions",
            "/api/auth/me",
        ] {
            assert_eq!(
                UserRoute::from_path(general),
                UserRoute::General,
                "{general} should be the general class"
            );
        }
    }

    /// A state over a fresh in-memory DB (in-memory limiters: no Redis), with
    /// `rate_limit_enabled` as given.
    async fn limited_state(rate_limit_enabled: bool) -> AppState {
        let config = Config {
            rate_limit_enabled,
            ..crate::test_support::test_config()
        };
        let db = crate::test_support::migrated_memory_db().await;
        let http = reqwest::Client::builder().build().expect("http");
        AppState::new(config, db, http.clone(), http, None).expect("state")
    }

    /// Insert a user and mint a session JWT for it, as the REST middleware would see it.
    async fn user_with_token(state: &AppState, email: &str) -> (i32, String) {
        use sea_orm::EntityTrait;
        let user_id = crate::test_support::insert_user(&state.db, email).await;
        let user = crate::entities::prelude::User::find_by_id(user_id)
            .one(&state.db)
            .await
            .expect("load user")
            .expect("user row");
        let token = crate::auth::jwt::encode_token(&user, &state.config).expect("token");
        (user_id, token)
    }

    /// One request through the real [`user_rate_limit`] middleware (path-classified), in
    /// front of a handler that always answers 200.
    async fn rest_status(state: &AppState, path: &str, token: &str) -> StatusCode {
        use tower::ServiceExt;
        let app = axum::Router::new()
            .fallback(|| async { StatusCode::OK })
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                user_rate_limit,
            ));
        let request = Request::builder()
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(axum::body::Body::empty())
            .expect("request");
        app.oneshot(request).await.expect("response").status()
    }

    #[test]
    fn a_stricter_class_names_its_quota_per_minute() {
        assert_eq!(StricterClass::Analytics.per_minute(), 30);
        assert_eq!(StricterClass::Import.per_minute(), 10);
    }

    #[tokio::test]
    async fn a_charged_class_allows_its_burst_then_refuses_with_a_wait() {
        let state = limited_state(true).await;
        for (class, burst) in [(StricterClass::Analytics, 30), (StricterClass::Import, 10)] {
            let user = 100 + burst;
            for i in 0..burst {
                assert!(
                    charge_user_class(&state, class, user).await.is_ok(),
                    "{class:?} charge {i} within the burst should pass"
                );
            }
            let wait = charge_user_class(&state, class, user)
                .await
                .expect_err("the charge past the burst is refused");
            assert!(wait.as_secs() >= 1, "{class:?} reports a Retry-After");
        }
    }

    #[tokio::test]
    async fn charges_and_rest_requests_drain_one_budget() {
        let state = limited_state(true).await;

        // Analytics: 20 deck-analysis reads over REST + 10 in-process charges = the burst.
        let (alice, alice_token) = user_with_token(&state, "alice@example.com").await;
        for _ in 0..20 {
            assert_eq!(
                rest_status(&state, "/api/decks/mtg/7/stats", &alice_token).await,
                StatusCode::OK
            );
        }
        for _ in 0..10 {
            assert!(
                charge_user_class(&state, StricterClass::Analytics, alice)
                    .await
                    .is_ok()
            );
        }
        assert!(
            charge_user_class(&state, StricterClass::Analytics, alice)
                .await
                .is_err(),
            "the 31st analytics unit is refused, whichever way the first 30 came"
        );
        assert_eq!(
            rest_status(&state, "/api/decks/mtg/7/mana", &alice_token).await,
            StatusCode::TOO_MANY_REQUESTS,
            "and the REST route sees the same exhausted bucket"
        );

        // Import: 5 charges first, then 5 REST add-to-collection writes; the 11th refuses.
        let (bob, bob_token) = user_with_token(&state, "bob@example.com").await;
        for _ in 0..5 {
            assert!(
                charge_user_class(&state, StricterClass::Import, bob)
                    .await
                    .is_ok()
            );
        }
        for _ in 0..5 {
            assert_eq!(
                rest_status(&state, "/api/decks/mtg/7/collection", &bob_token).await,
                StatusCode::OK
            );
        }
        assert_eq!(
            rest_status(&state, "/api/collection/mtg/import", &bob_token).await,
            StatusCode::TOO_MANY_REQUESTS
        );
        assert!(
            charge_user_class(&state, StricterClass::Import, bob)
                .await
                .is_err()
        );

        // Neither seam touched the General bucket: a plain read still passes.
        assert_eq!(
            rest_status(&state, "/api/collection/mtg", &bob_token).await,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn charged_classes_and_users_are_independent() {
        let state = limited_state(true).await;
        for _ in 0..10 {
            let _ = charge_user_class(&state, StricterClass::Import, 1).await;
        }
        assert!(
            charge_user_class(&state, StricterClass::Import, 1)
                .await
                .is_err()
        );
        // The same user's analytics bucket is its own...
        assert!(
            charge_user_class(&state, StricterClass::Analytics, 1)
                .await
                .is_ok()
        );
        // ...and so is another user's import bucket.
        assert!(
            charge_user_class(&state, StricterClass::Import, 2)
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn a_disabled_limiter_always_allows_a_charge() {
        let state = limited_state(false).await;
        for _ in 0..50 {
            assert!(
                charge_user_class(&state, StricterClass::Import, 3)
                    .await
                    .is_ok()
            );
        }
    }

    /// A delegated bearer the lookup finds dead leaves a miss marker for exactly that
    /// credential (so the consumer answers 401 without a second lookup); a live one leaves
    /// its resolution and no marker.
    #[tokio::test]
    async fn a_dead_delegated_bearer_stashes_a_miss_marker() {
        let config = Config {
            oauth_explicitly_enabled: true,
            ..crate::test_support::test_config()
        };
        let db = crate::test_support::migrated_memory_db().await;
        let http = reqwest::Client::builder().build().expect("http");
        let state = AppState::new(config, db, http.clone(), http, None).expect("state");

        for junk in ["tcgo_not_a_token", "tcgl_not_a_key"] {
            let mut request = Request::builder()
                .uri("/api/collection/mtg")
                .header(header::AUTHORIZATION, format!("Bearer {junk}"))
                .body(axum::body::Body::empty())
                .expect("request");
            let bearer = bearer_delegated_token(&request, &state.config).expect("delegated");
            assert_eq!(resolve_delegated(&state, &mut request, bearer).await, None);
            let miss = request
                .extensions()
                .get::<UnresolvedDelegated>()
                .expect("miss marker");
            assert!(miss.matches(junk));
        }

        let user_id = crate::test_support::insert_user(&state.db, "live@example.com").await;
        let key = crate::auth::api_key::issue_api_key(
            &state.db,
            user_id,
            "k",
            crate::auth::api_key::ApiKeyScope::Read,
            None,
        )
        .await
        .expect("key")
        .plaintext;
        let mut request = Request::builder()
            .uri("/api/collection/mtg")
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .body(axum::body::Body::empty())
            .expect("request");
        let bearer = bearer_delegated_token(&request, &state.config).expect("delegated");
        assert_eq!(
            resolve_delegated(&state, &mut request, bearer).await,
            Some(user_id)
        );
        assert!(request.extensions().get::<UnresolvedDelegated>().is_none());
        assert!(
            request
                .extensions()
                .get::<crate::auth::api_key::PreresolvedApiKey>()
                .is_some()
        );
    }
}
