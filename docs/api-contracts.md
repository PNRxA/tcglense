# HTTP API contracts

The full HTTP JSON API reference for the TCGLense backend (`api/`): auth, the public
card catalog, sealed products, per-user collection (incl. import/CSV), and the wish
list. `CLAUDE.md` is the always-loaded core (a short pointer lives there); **this file is
the on-demand detail** — read it when you're adding or changing an endpoint, wiring a new
client call, or need the exact wire shape, status codes, params, or ordering of a route.

Base URL `http://localhost:8080`, all routes under `/api`. Every response — success or
error — is JSON. Errors are always `{ "error": string }`, with two exceptions: the OAuth
authorization server's registration, token and revocation endpoints answer their own
errors in the RFC `{ "error": code, "error_description": string }` shape (see
[OAuth authorization server](#oauth-authorization-server) — a `429` from their rate
limiter and an internal `500` are still `{ "error": string }`), and a delegated
credential's `403` refusal adds a stable `code` beside `error` (`read_only_credential` /
`session_required` — see [machine-readable refusals](#public-api--api-keys-issue-284)), as do
a few branchable `409`/`422`s (e.g. the life-counter device protocol's `game_finished` /
`change_id_reused` — see [life-counter devices](#life-counter-devices-api-contract)).
A malformed JSON body is `400`,
a missing/wrong `Content-Type` is `415`, and a schema/validation failure is `422` (the
`JsonBody` extractor maps each kind to its correct status; the client message is fixed and
the parser detail is logged only).

## Auth API contract

`User` shape: `{ id: number, email: string, created_at: string (RFC3339 UTC), username:
string | null, discriminator: number | null, handle: string | null, currency: string,
accent: string }`.
`currency` is the account's ISO 4217 display preference (`USD` by default; one of
`USD`/`AUD`/`CAD`/`EUR`/`GBP`/`JPY`/`NZD`). Catalog prices and valuation fields remain
canonical USD on the API. `accent` is the UI accent-colour preset slug (`pink` by
default; one of `pink`/`ember`/`violet`/`teal`/`blue`/`green` — the design system's
validated presets, see `docs/design-system.md`).

**Two-token model:** a short-lived **access token** (JWT, 15 min, returned as
`access_token`, kept in memory on the client) plus a long-lived **refresh token**
(opaque, 30 days, delivered only as the `tcglense_refresh` httpOnly cookie, stored
server-side as a SHA-256 hash).

**Email-first registration (issue #176):** register takes `{ email, redirect? }` and always
answers a generic `200 { completion_token: null }` — a new, a pending, and an
already-registered address are indistinguishable (no enumeration oracle; the pre-#176
duplicate-email `409` is gone). A new address creates a **pending** account
(`users.password_hash` is now nullable — `NULL` = pending, cannot sign in) and emails a
**completion link** (`{PUBLIC_SITE_URL}/complete-registration?token=…`, a
`complete_registration` email-token, 24h, single-use, issued through the 60s cooldown,
sent fire-and-forget off the request path); re-POSTing register re-sends it for a
pending address (the cooldown collapses bursts) and sends nothing for an activated one.
`POST /api/auth/complete-registration` then consumes the token, sets the first password
(+ optional public username), stamps the email verified (using the link proves mailbox
ownership), and **signs the user in** (`access_token` + refresh cookie) — the two-step
account creation. The password rules are checked **before** the token is spent (a weak
password doesn't burn the single-use link), and the token is refused (`401`) once the
account already has a password, so a completion link can never double as a password
reset. Accounts created before #176 keep working unchanged: they already hold a
password (the nullable-`password_hash` migration touches no existing rows), and any
still-unverified ones are the accounts login's `403` gate and `resend-verification`
continue to serve (accounts predating email verification itself were grandfathered as
verified by *that* feature's migration).

**No-email dev bypass:** when **no email provider is configured** (neither
`RESEND_API_KEY` nor the Cloudflare Email Service pair — `Emailer::is_enabled()` is
false), the completion link can't be delivered, so register hands it back instead: the response's `completion_token` carries
the token (its **only** non-null case), and the SPA drives straight to the set-password
page — the offline dev/CI/e2e journey stays completable through the real two-step UI.
Login's unverified-`403` gate is likewise skipped in this posture. This is the dev/CI
posture and requires the explicit local-only `ALLOW_INSECURE_DEV_AUTH=true` opt-in (the
e2e suite runs this way); the test suites use a mail *sink* (which counts as enabled) so
`completion_token` stays null and they exercise the real email-first flow end to end.
Internet-facing configurations reject that flag and refuse to enable signups while the
email bypass is active.

| Method & path | Body | Success | Notes |
|---------------|------|---------|-------|
| `POST /api/auth/register` | `{ email, redirect? }` | `200 { completion_token }` — `completion_token` is **always `null`** (the link is emailed) unless email is disabled (dev bypass: the token is returned so the SPA can drive the set-password step) | generic (a new, pending, or already-registered address are identical — no `409`) · a safe same-origin `redirect` is carried through the completion link; external/malformed values are ignored · `422` invalid email · `403` when `SIGNUPS_ENABLED=false` (message from `SIGNUPS_DISABLED_MESSAGE` or generic; checked **before** the CAPTCHA — see `GET /api/config`) |
| `POST /api/auth/complete-registration` | `{ token, password, username? }` | `200 { access_token, user }` + refresh cookie — finishes registration: sets the first password, verifies the email, and signs in | `401 "invalid or expired token"` (also once the account already has a password) · `422` weak password (checked **before** the token is spent) · `403` when `SIGNUPS_ENABLED=false` (so a link minted before signups closed can't finalise a new account) |
| `POST /api/auth/login` | `{ email, password }` | `200 { access_token, user }` + refresh cookie | `401 "invalid email or password"` (generic — incl. a pending password-less account, same dummy-hash timing) · `403 "email not verified"` (skipped when email is disabled; now only reachable by grandfathered accounts) |
| `POST /api/auth/refresh` | — (refresh cookie) | `200 { access_token, user }` + **rotated** cookie; returning identity with the token prevents stale/cross-tab account state | `401` if missing/invalid/expired/reuse-burned (clears cookie), as `{ error, code }` with `code` one of `refresh_missing` / `refresh_invalid` / `refresh_superseded`; a benign concurrent superseded-token submit returns `401` **without** clearing a newer cookie. With `APP_AUTH_REDIRECT_URIS` set, a token in the JSON body is used instead — see **App sign-in** below |
| `POST /api/auth/logout` | — (refresh cookie) | `204` (revokes that login family + clears cookie) | idempotent · body token as for refresh |
| `GET /api/auth/me` | — (`Authorization: Bearer <access_token>`) | `200 { user }` | `401` if missing/invalid/expired |
| `PUT /api/auth/currency` | `{ currency }` (`Authorization: Bearer <access_token>`) | `200 User` — persists the account's preferred display currency | `422` unsupported currency · read-only API key `403` |
| `PUT /api/auth/accent` | `{ accent }` (`Authorization: Bearer <access_token>`) | `200 User` — persists the account's UI accent-colour preset | `422` non-preset slug · read-only API key `403` |
| `POST /api/auth/verify-email` | `{ token }` | `204` (stamps `users.email_verified_at`; no session) | `401 "invalid or expired token"` |
| `POST /api/auth/resend-verification` | `{ email }` | `204` **always** (anti-enumeration; async send, 60s cooldown; only re-sends for a grandfathered password-bearing unverified account — a pending registration re-sends via `register`) | `422` invalid email shape |
| `POST /api/auth/forgot-password` | `{ email }` | `204` **always** (anti-enumeration; async send, 60s cooldown) | `422` invalid email shape |
| `POST /api/auth/reset-password` | `{ token, password }` | `204` (re-hashes the password, invalidates **every access and refresh session, plus every programmatic `tcgl_` API key,** plus sibling reset links, verifies a still-unverified email — so forgot/reset also activates a pending password-less account) | `401` bad token · `422` weak password (checked **before** the token is spent) · `403` when `SIGNUPS_ENABLED=false` **and** the account is still pending (password-less) — this reset-activation is the same new-account creation the signup gate refuses; a genuine reset for an already-active account still works |
| `POST /api/auth/account/delete` | `{ password }` (`Authorization: Bearer <access_token>`) | `204` + cleared refresh cookie — **permanently** deletes the account and everything it owns: every session, API key, app grant and paired device stops working at once, its public pages 404, the play tables it hosts close, and the address can register again. A receipt is emailed when a provider is configured | **session-only** (an API key or OAuth token = `403` with `code: "session_required"`) · `403 "incorrect password"` (never `401`; nothing is deleted, the cookie is kept) · `401` signed out, already deleted, or the password was reset meanwhile · `422` missing or over-long password · `429` after 5 a minute per account, or login's 10 a minute per IP (one shared budget) · `503` another write of the account's stayed open too long (nothing is deleted; try again). No CAPTCHA |
| `POST /api/auth/cli/authorize` | `{ code_challenge, client_name?, redirect_uri? }` (`Authorization: Bearer <access_token>`) | `201 { code, expires_in }` — mints a one-time authorization code for the CLI browser sign-in, bound to the caller's session generation and the PKCE `code_challenge` (`SHA-256(verifier)` hex). The SPA's `/cli-login` consent page calls this and relays `code` to the CLI over the loopback redirect | **session-only** (a `tcgl_` API key = `403`, like key management — a key can't bootstrap a new session) · `422` if `code_challenge` isn't 64 hex chars, or if `redirect_uri` (the packaged app's; the CLI sends none) isn't exactly an `APP_AUTH_REDIRECT_URIS` entry · `code` expires in 5 min, single-use |
| `POST /api/auth/cli/token` | `{ code, code_verifier, redirect_uri? }` | `200 { access_token, user }` + refresh cookie — exchanges the one-time code + its PKCE verifier for a session, identical to `login` (so the CLI holds a refreshable session) | unauthenticated (the code + verifier **are** the credential) · `401 "invalid or expired code"` for an unknown/expired/already-spent code or a verifier that doesn't match the challenge (generic — no oracle); a wrong verifier does **not** burn the code · a password reset landing after the code was minted invalidates it (session-generation check) · a code authorized with a `redirect_uri` answers differently — see **App sign-in** below |
| `GET /api/health` | — | `200 { status: "ok" }` (including maintenance mode) | — |
| `GET /api/ready` | — | `200 { status: "ready" }` after a database round-trip | `503 { status: "unavailable" }` without internal details when storage is unavailable · `503 { status: "maintenance" }` when `MAINTENANCE_MODE=true` **or** while the boot migrations are still running (the listener binds first so `/api/health` stays 200; the site presents as maintenance until the schema is ready) |
| `GET /api/config` | — | `200 { maintenance_mode: bool, turnstile_site_key: string \| null, public_site_url: string \| null, min_app_version: string \| null, app_auth_redirect_uris: string[], signups_enabled: bool, signups_disabled_message: string \| null, alerts_email_enabled: bool, oauth_enabled: bool, mcp_enabled: bool, mcp_url: string \| null, printers_enabled: bool, life_devices_enabled: bool, card_displays_enabled: bool, life_voice_print_enabled: bool }` — public runtime config the SPA reads on boot and before rendering the auth forms; remains available during maintenance so a cached SPA can switch to its maintenance screen (`maintenance_mode` is `true` when `MAINTENANCE_MODE=true` **or** while the boot migrations are still running); `public_site_url` is `PUBLIC_SITE_URL` (a bare origin), or `null` when that names a loopback host — the unset default — (`Config::shareable_site_url`): the SPA builds share links, invite links and canonical URLs from it, and from its own origin when `null`; `min_app_version` is `MIN_APP_VERSION` (one to three dot-separated numbers) or `null` when unset — the oldest packaged mobile app build this deployment supports, compared app-side by `web/src/lib/appVersion.ts`; the web SPA ignores it and the API refuses nothing on it; `app_auth_redirect_uris` is `APP_AUTH_REDIRECT_URIS` (`[]` when unset), the only non-loopback targets `/cli-login` will navigate to; `signups_disabled_message` is non-null only when `signups_enabled` is `false`; `alerts_email_enabled` is `ALERTS_EMAIL_ENABLED` **and** an email provider configured (shows/hides the email-alert toggle; `/api/alerts/channels`' `email_available` is the source of truth); `oauth_enabled` is `Config::oauth_enabled()` — `OAUTH_ENABLED` **or** `MCP_ENABLED` (display-only: lets the API & apps page's "Connected apps" card show its loading state before `GET /api/auth/oauth-grants` answers instead of staying hidden; that endpoint's 404 when off stays the source of truth); `mcp_enabled` mirrors `MCP_ENABLED` (shows/hides the MCP URL + connector instructions on the API & apps page's "Connected apps" card — `OAUTH_ENABLED` alone leaves it `false`); `mcp_url` is the MCP server URL to configure an assistant with, `{PUBLIC_SITE_URL}/api/mcp` — exactly the `resource` the MCP protected-resource metadata names — when `mcp_enabled`, else `null` (the card shows it rather than composing one from the page's own origin); `printers_enabled` mirrors `PRINTERS_ENABLED`, `life_devices_enabled` `LIFE_DEVICES_ENABLED` and `card_displays_enabled` `CARD_DISPLAYS_ENABLED` (display-only: the device pages, their API & apps links and print buttons, and the live life game's refresh; their routes' 404 when off stays the source of truth); `life_voice_print_enabled` says a paired life counter can print by voice (display-only: what the pairing and life-devices pages say it may do); `no-store` | — |
| `GET /api/currencies` | — | `200 { base: "USD", as_of: "YYYY-MM-DD", rates: Record<string, number> }` — daily display rates; `rates.USD` is `1`; after 12h the last-good snapshot is returned immediately while one background refresh runs, with a hard seven-day stale limit | `502` when no snapshot exists or the last-good snapshot is over seven days old and refresh is unavailable |

With `MAINTENANCE_MODE=true`, startup still applies database migrations but does not
start background jobs. Apart from the two probes and uncached runtime config above,
every API and combined-image SPA/static request returns a non-cacheable
`503 { error: "service is under maintenance", code: "maintenance" }`. The machine-readable
code lets an already-open SPA replace its normal shell after any application request.

The **boot-migration window presents identically**: the API binds its listener before
running the schema migrations (so `/api/health` answers the platform health check even
when a large migration takes minutes), and a startup gate serves that same maintenance
`503` — plus `maintenance_mode: true` from `/api/config` and `{ status: "maintenance" }`
from `/api/ready` — until the migrations finish, so no request touches a half-migrated
schema. A migration failure exits the process so the deploy rolls back.

**Anti-abuse (all seven auth mutation endpoints above):** each request body may carry
a `captcha_token` (Cloudflare Turnstile). When `TURNSTILE_SECRET_KEY` is set the
token is **required** — a missing/rejected one is `400 "captcha …"` (deliberately
not 401/403, so it never collides with login's `403`), verified **before** any
account lookup so it leaks nothing. A successful Siteverify response must also match
`PUBLIC_SITE_URL`'s hostname and the widget's `auth` action. When the key is unset,
CAPTCHA is disabled and
the field is ignored (dev/tests). The paired **public** site key
(`TURNSTILE_SITE_KEY`, set together with the secret) is served to the SPA via
`GET /api/config`, so the browser renders the widget with a runtime-supplied key —
the published web bundle needs no rebuild. Independently, a **per-IP rate limiter** guards
these endpoints (login/register/email-send/token classes, each its own quota);
over-limit is `429` + `Retry-After`. The client IP is the socket peer by default,
or the `X-Forwarded-For`/`Forwarded` client when `TRUST_PROXY_HEADERS=true` (set
only behind a trusted proxy). `refresh`/`logout`/`me` are neither CAPTCHA-gated nor
*per-IP* rate-limited (legitimate high-frequency session ops); `me`, being an
authenticated (bearer) route, does still carry the generous **per-user** general
limit (~300/min) — see the per-user rate-limiting note in `docs/tradeoffs.md`.

Security rules baked in: emails trimmed + lowercased (case-insensitive accounts,
also enforced at the DB via `COLLATE NOCASE`); password 8–1024 chars, email must
contain `@` and be ≤ 254 chars; login returns a **generic** 401 (with timing
equalization on user-not-found, against a dummy hash precomputed at startup).
Access JWTs are HS256 with `exp`, decoded with the algorithm pinned to HS256.
**Refresh tokens are single-use** — every `/refresh` rotates them (claimed via an
atomic conditional `UPDATE`, with the claim, session-generation check, successor
insert, lineage link, user load, and any reuse revocation in **one transaction**
serialized per user, so a dropped request or DB failure rolls the rotation back)
with **lineage-based reuse detection**. Each token records its successor and login
family: replaying a token whose successor was itself consumed burns that family only,
while a benign concurrent double-submit whose successor is still active is rejected
without touching the cookie. A revoked token is never exchanged for a new one, and
replaying an old token cannot revoke a separately-created login family. Access and
refresh tokens capture the user's session generation; password reset advances it so
already-minted access JWTs fail immediately. The cookie is `HttpOnly; SameSite=Lax; Path=/api/auth;
Secure=COOKIE_SECURE` (SameSite=Lax mitigates CSRF on `/refresh` and `/logout`).
**Email tokens** (registration-completion 24h, verification 24h, reset 1h) mirror the
refresh-token storage:
32 CSPRNG bytes hex-encoded, only the SHA-256 hex persisted (`email_tokens`, whose
`purpose` column is filtered in the claim so a completion token can't be spent
as a reset — nor vice versa), single-use via the same atomic conditional `UPDATE`,
pruned by the same 6h background task. The emailed links point at the SPA
(`{PUBLIC_SITE_URL}/complete-registration?token=…`, `/verify-email?token=…`,
`/reset-password?token=…`); mail goes
out through one of two interchangeable HTTPS providers on the shared client (10s
per-request timeout): **Resend** (`RESEND_API_KEY`) or **Cloudflare Email Service**
(`CLOUDFLARE_EMAIL_API_TOKEN` + `CLOUDFLARE_ACCOUNT_ID`) — configure exactly one;
Resend wins if both are set. With no provider configured sending is **disabled**:
the message — including the link — is logged instead, so offline dev and the test
suites work with zero network (the security-test harness swaps in a capturing mailbox). The SPA captures
each query token into memory and immediately replaces the visible URL without it;
production responses also set `Referrer-Policy: no-referrer`.

**CLI browser sign-in** lets the `tcglense` CLI authenticate without taking a
password in the terminal — the OAuth 2.0 native-app loopback flow (RFC 8252) with
PKCE. The CLI binds a `127.0.0.1:<port>` listener and opens
`{PUBLIC_SITE_URL}/cli-login?redirect_uri=…&state=…&code_challenge=…&name=…`; the
SPA's consent page (signed-in only) POSTs `/api/auth/cli/authorize` and redirects
the browser back to the loopback `redirect_uri` with a one-time `code`, which the
CLI exchanges at `/api/auth/cli/token` (presenting the private PKCE `code_verifier`)
for a normal session. The codes reuse the token-store idioms above: 32 CSPRNG bytes
hex-encoded, only the SHA-256 hex persisted (`cli_auth_codes`), single-use via an
atomic conditional `UPDATE`, a tight 5-minute expiry, bound to a PKCE challenge and
the account's session generation, and pruned by the same 6h background task.
Authorizing is session-only (an API key can't bootstrap a session), so a leaked key
can't start the flow.

**App sign-in** is the same flow for the packaged mobile app, on only when
`APP_AUTH_REDIRECT_URIS` lists its callback. The app opens
`{site}/cli-login?redirect_uri=<callback>&state=…&code_challenge=…` in the system browser (never
an embedded webview); after the click the browser goes to `<callback>?code=…&state=…`, or
`<callback>?error=access_denied&state=…`. The PKCE challenge is the CLI's: the SHA-256 of the
verifier in **hex**, not RFC 7636's base64url. `name` is ignored in this lane.

| Call | Request | Response |
|---|---|---|
| `POST /api/auth/cli/authorize` (the page, with the user's session) | `{ code_challenge, client_name, redirect_uri }` | `201 { code, expires_in }`, the code bound to that `redirect_uri` · `422` for any other URI |
| `POST /api/auth/cli/token` | `{ code, code_verifier, redirect_uri }` | `200 { access_token, refresh_token, user }`, **no `Set-Cookie`** · the generic `401` when `redirect_uri` is missing or differs (this spends the code) or is no longer listed |
| `POST /api/auth/refresh` | `{ refresh_token }` | `200 { access_token, refresh_token, user }` with the **rotated** token · `401` with a stable `code`: `refresh_invalid` = sign in again, `refresh_superseded` = this token was already rotated and its successor hasn't been used, `refresh_missing` = no token arrived (or the setting is off) |
| `POST /api/auth/logout` | `{ refresh_token }` | `204`, always |

A request is in **body mode** when its `Content-Type` is `application/json` and the body has a
non-null `refresh_token`. The cookie is then neither read, set nor cleared, even if both are
present and the body's token is bad. Any other body (empty, malformed, over 4 KiB) is the cookie
path, as is every request while the setting is off. All of these answer `Cache-Control: no-store`.
Rotation, reuse detection, password reset and account deletion are the cookie's.

## Public API & API keys (issue #284)

TCGLense exposes a **public HTTP API**. Two surfaces:

- **Anonymous, read-only** — the whole card catalog and sealed-product data
  (`/api/games/...`, documented in the two sections below) needs no
  authentication. These are the same CDN-cacheable reads the SPA uses.
- **Per-user, key-authenticated** — a signed-in user mints an **API key** to
  reach *their own* collection + wish list programmatically (the `/api/collection/*`
  and `/api/wishlist/*` routes).

**Interactive docs:** an OpenAPI 3.1 document is served at `GET /api/openapi.json`
(machine-readable — import into Postman/Insomnia/codegen; a public, CDN-cacheable read
in the public router group). The SPA renders it as an interactive Scalar "try it out"
reference at the `/docs` route (`DocsView.vue`, `@scalar/api-reference`) — a branded
page linked from the sidebar and the footer, and listed in the sitemap. Each
operation carries a short `summary` (the sidebar title) plus the fuller `description`;
keep both when adding an endpoint.

**How a key authenticates.** A key is presented exactly like an access token —
`Authorization: Bearer tcgl_<hex>` — and rides the **same** collection/wish-list
endpoints (no separate route surface). The `AuthUser` extractor branches on the
`tcgl_` label: a `tcgl_`-prefixed credential is resolved against the `api_keys`
table (one indexed lookup on the SHA-256 hash) to the owning user; anything else
is decoded as a JWT. So every existing per-user endpoint accepts either credential
with no per-handler change.

**Scopes.** A key is `read` (GET only) or `read_write`. Enforcement is at the
extractor: read endpoints use `AuthUser` (accepts a session or **any** valid key);
mutating endpoints use `WritableUser` (a session or a `read_write` key — a
**read-only key is `403 Forbidden`**, since the credential is real but lacks the
scope). The batch-count `POST`s (`/owned`, `/counts`) are reads, so a read-only key
may call them. Note a bad/expired/revoked key is `401` (the credential itself is
invalid), while a valid read-only key on a write is `403` (valid but unauthorized).

**Key management** (`/api/auth/api-keys`) is **session-only** — the `SessionUser`
extractor rejects an API-key credential with `403`, so a leaked key can neither
mint more keys nor enumerate/revoke its siblings.

**Machine-readable refusals.** These two `403`s — a valid delegated credential (API key or
OAuth access token) that the route refuses — carry a stable `code` beside the human
`error` message (the maintenance response's `{ error, code }` shape), so a client branches
on `code`, never on the English text (`AppError::CredentialRefused`, raised only by the
extractors in `auth/extractor.rs`):

| `code` | When | Example body |
|--------|------|--------------|
| `read_only_credential` | a `read` key or a `read`-only OAuth grant on a `WritableUser` write | `{"error": "this api key is read-only; a read_write key is required to modify data", "code": "read_only_credential"}` |
| `session_required` | an API key or OAuth token on a `SessionUser` route (key management, consent, grant management, alerts, …) or a `MaybeUser` play route | `{"error": "api keys cannot manage api keys; sign in to manage keys", "code": "session_required"}` |

Every other error body is unchanged (`{"error": "…"}` only).

| Method & path | Body | Success | Notes |
|---------------|------|---------|-------|
| `POST /api/auth/api-keys` | `{ name, scope, expires_in_days? }` | `201 CreatedApiKey` `{ id, name, scope, key, key_prefix, created_at, expires_at }` — `key` is the **plaintext**, returned **once** (never again) | `scope` ∈ `read`/`read_write` (else `422`); `expires_in_days` optional (omit/null = never; `0` or `> 3650` = `422`); a blank/over-100-char `name` = `422`; exceeding the per-user cap (**25** active keys) = `409`. Session-only (an API-key credential = `403`) |
| `GET /api/auth/api-keys` | — | `200 ApiKeyList` `{ data: ApiKeyInfo[] }` — active keys, newest first; **metadata only** (never the plaintext or hash) | `ApiKeyInfo = { id, name, scope, key_prefix, created_at, last_used_at, expires_at }`. Session-only |
| `DELETE /api/auth/api-keys/{id}` | — | `204` — soft-revoke (idempotent for an already-revoked key) | `404` if the key doesn't exist or belongs to another user (ids don't leak across accounts). Session-only |

**Storage & lifecycle** mirror the refresh/email-token design (`auth::api_key`):
`tcgl_` + 32 CSPRNG bytes hex-encoded, only the **SHA-256 hex** persisted (fast hash
is correct for a high-entropy secret — not argon2, which is for passwords), the
plaintext returned once and never logged; `key_prefix` (`tcgl_<8 hex>`) is stored so
the UI can identify a key after the secret is gone. `last_used_at` is a best-effort,
throttled (≤ once/60s) stamp; revocation is a `revoked_at` soft delete (audit trail,
an in-flight request sees it); `expires_at` is optional. Dead keys (expired or
revoked) are pruned by the 6h maintenance loop. Model: `entities/api_key.rs`
(`api_keys`, unique on `token_hash`, `user_id` FK → `users` `ON DELETE CASCADE`).

**Rate limiting.** Key-authenticated traffic is throttled under the **same per-user
quota** as session traffic: the per-user limiter (`ratelimit::user_rate_limit`) tries
the JWT fast-path first and, on a `tcgl_` token (or, when OAuth is on, a `tcgo_` OAuth
access token of either audience), resolves the credential to its user id (one indexed
lookup) so delegated requests can't bypass the cap — a user's session, keys and OAuth
tokens all share one bucket. Key *creation* rides the
generous `general` per-user quota (session-authed).

## OAuth authorization server

On when `OAUTH_ENABLED` **or** `MCP_ENABLED` (`Config::oauth_enabled`; both default
**off** — when off, **none** of the routes below exist and each 404s, and a `tcgo_` bearer
is an ordinary invalid credential, `401`). Clients authenticate with OAuth 2.1: discover
this server from the `.well-known` documents, register themselves dynamically (RFC 7591),
send the user's browser to the SPA's consent page, exchange a PKCE-protected code for
tokens, and end their own grant with RFC 7009 revocation. Hosted MCP clients (claude.ai,
ChatGPT, Claude Code) ask for the **MCP resource**; the command-line client (or any other
app) asks for the **REST API resource** and then calls the ordinary REST API with the
token. Domain: `api/src/oauth/`; handlers: `api/src/handlers/oauth/`. None of these routes
is in the OpenAPI document (each sits in `INTENTIONALLY_UNDOCUMENTED` with a reason).

**Identifiers.** Issuer = `PUBLIC_SITE_URL` exactly (`Config::oauth_issuer`). Two
protected resources (`oauth::OAuthAudience`, wire `resource_kind`):

| `resource_kind` | Resource URL | Available | Token accepted by |
|-----------------|--------------|-----------|-------------------|
| `"mcp"` | `{PUBLIC_SITE_URL}/api/mcp` (`Config::mcp_resource_url`) | `MCP_ENABLED` only | the MCP endpoint only |
| `"api"` | `{PUBLIC_SITE_URL}/api` (`Config::api_resource_url`) | whenever OAuth is on | every REST route an API key reaches, with API-key semantics (see [below](#access-tokens-are-bound-to-one-resource)) |

A token is bound to the resource its grant was approved for and is a `401` at the other.
Scopes: `read`,
`write` (space-delimited; `write` implies `read`), `offline_access` accepted and ignored;
an authorization request with no scope (or only `offline_access`) means `read write`; any
other token is `invalid_scope`. A grant's scope maps onto `ApiKeyScope::{Read, ReadWrite}`.
Public clients only (`token_endpoint_auth_method: "none"`, never a client secret).

**Credentials** — all opaque, random, stored only as SHA-256 hex:

| Credential | Shape | Lifetime |
|------------|-------|----------|
| client id | `tcgc_` + 64 hex | until pruned: no grant left (none obtained, or every one dead 30+ days and pruned) and neither registered nor used for 30 days. A pruned id is `invalid_client` at the token endpoint; at the consent page it is an "invalid connection link" error telling the user to remove and re-add the connection in the app (the RFC forbids redirecting to an unknown client, so the client itself never hears of it) |
| authorization code | 64 hex | 120 s, single use |
| access token | `tcgo_` + 64 hex | 1 hour (`expires_in: 3600`) |
| refresh token | `tcgr_` + 64 hex | 60 days from its own issue; rotated on every use |

None starts with `tcgl_` (the API-key label); the REST extractors branch on `tcgl_` and
`tcgo_` separately.

### Discovery (root-level, public, `Cache-Control: public, max-age=3600`, ETag'd)

`GET /.well-known/oauth-authorization-server` (RFC 8414):

```json
{
  "issuer": "https://tcglense.com",
  "authorization_endpoint": "https://tcglense.com/oauth/authorize",
  "token_endpoint": "https://tcglense.com/api/oauth/token",
  "registration_endpoint": "https://tcglense.com/api/oauth/register",
  "revocation_endpoint": "https://tcglense.com/api/oauth/revoke",
  "revocation_endpoint_auth_methods_supported": ["none"],
  "response_types_supported": ["code"],
  "grant_types_supported": ["authorization_code", "refresh_token"],
  "code_challenge_methods_supported": ["S256"],
  "token_endpoint_auth_methods_supported": ["none"],
  "scopes_supported": ["read", "write", "offline_access"],
  "authorization_response_iss_parameter_supported": true
}
```

`authorization_endpoint` is an **SPA page**, not an API route. `client_id_metadata_document_supported`
is deliberately not advertised (not implemented).

`GET /.well-known/oauth-protected-resource/api` (RFC 9728, the REST API resource —
whenever OAuth is on):

```json
{
  "resource": "https://tcglense.com/api",
  "authorization_servers": ["https://tcglense.com"],
  "scopes_supported": ["read", "write"],
  "bearer_methods_supported": ["header"],
  "resource_name": "TCGLense API"
}
```

`GET /.well-known/oauth-protected-resource` **and**
`GET /.well-known/oauth-protected-resource/api/mcp` (RFC 9728, the MCP resource, identical
bodies — **`MCP_ENABLED` only**, 404 otherwise):

```json
{
  "resource": "https://tcglense.com/api/mcp",
  "authorization_servers": ["https://tcglense.com"],
  "scopes_supported": ["read", "write"],
  "bearer_methods_supported": ["header"],
  "resource_name": "TCGLense"
}
```

These are explicit routes (they win over the combined image's SPA fallback); split
deploys must proxy them to the API exactly like `/sitemap.xml` (see `deploy/*.Caddyfile`
and the Vite dev proxy). Every discovery path that is **not** served — any of these with
its flag off, a path-suffixed variant (`/.well-known/oauth-authorization-server/api/mcp`),
and `/.well-known/openid-configuration[/…]`, which this server never serves — is a 404,
never the SPA's `index.html` (the combined image has explicit catch-alls; split deploys
proxy all three `.well-known` families to the API).

### `POST /api/oauth/register` — dynamic client registration (RFC 7591)

Unauthenticated, JSON (`Content-Type: application/json`), body ≤ 32 KiB, per-IP
`oauth_register` class (30/min), `no-store`.

- `redirect_uris` (required): 1–10 strings, each ≤ 2000 bytes, an absolute `https://` URL
  or `http://` on a loopback host (`localhost`, `127.0.0.1`, `[::1]`); no fragment, no
  userinfo, no whitespace/control characters. Anything else — `javascript:`, `data:`,
  custom schemes, `http://` to a real host — is `invalid_redirect_uri`. Stored verbatim
  (duplicates collapsed).
- `client_name` (optional): control characters and bidi controls (U+061C, U+200E/F,
  U+202A–E, U+2066–9) stripped, trimmed, capped at 100 chars; blank → `null` (the same
  sanitiser re-runs whenever a stored name is read back). A non-string is `invalid_client_metadata`.
- Every other standard field (`grant_types`, `response_types`,
  `token_endpoint_auth_method`, `scope`, `client_uri`, `logo_uri`, `contacts`,
  `software_id`, …) is tolerated and **ignored** — a logo or client URI is never stored or
  rendered.

`201`:

```json
{
  "client_id": "tcgc_…",
  "client_id_issued_at": 1764547200,
  "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"],
  "client_name": "Claude",
  "grant_types": ["authorization_code", "refresh_token"],
  "response_types": ["code"],
  "token_endpoint_auth_method": "none"
}
```

Errors: `400 {"error": "invalid_redirect_uri" | "invalid_client_metadata",
"error_description": "…"}` (wrong content type / non-object body / unreadable body →
`invalid_client_metadata`; missing/empty/oversized/invalid `redirect_uris` →
`invalid_redirect_uri`).

### The consent page: `POST /api/oauth/authorize/preview` and `POST /api/oauth/authorize`

The browser lands on the SPA's `/oauth/authorize?…` with the raw authorization request;
the page relays those query parameters as JSON. Both calls are **`SessionUser`** (an API
key or an OAuth access token is `403`, anonymous `401`), sit in the private group (per-user General quota,
`no-store`), and run the **same** validation (`oauth::authorize::validate`) — approve never
trusts that a preview happened. Neither redirects the browser itself.

Request body (every field optional on the wire; TS `OAuthAuthorizeParams`):
`{ client_id?, redirect_uri?, response_type?, scope?, state?, code_challenge?,
code_challenge_method?, resource? }`.

Validation order (RFC 6749 §4.1.2.1):

1. Unknown/missing `client_id`, or a `redirect_uri` that is missing or not registered for
   that client → **`400 {"error": "…"}`** (the app's normal shape) with **no redirect
   target** — the page shows an error and must not redirect.
   Matching is exact string comparison, except a loopback redirect URI ignores the port
   (RFC 8252 §7.3): `http://localhost/callback` registered matches
   `http://localhost:51234/callback`; scheme, host, path and query must still agree.
2. Anything else → `200 { "kind": "redirect", … }` (shape below) — the error as data for
   the page to show in place, plus the `redirect_to` it offers behind an explicit click
   (`<redirect_uri>?…&error=…&error_description=…&state=…&iss=<issuer>`, `state` only when
   one was given). The preview **never** causes navigation by itself: registration is
   open, so a registered redirect URI is not a trusted one (RFC 9700 §4.11.2). `response_type ≠ code` →
   `unsupported_response_type`; missing `code_challenge`, `code_challenge_method ≠ S256`,
   or a challenge that isn't 43 base64url chars → `invalid_request`; a bad scope →
   `invalid_scope`; a `resource` that is neither the MCP resource (only with `MCP_ENABLED`)
   nor the REST API resource (compared ignoring scheme/host case and one trailing slash) →
   `invalid_target`. An absent `resource` means the MCP resource when `MCP_ENABLED`, else
   the REST API resource.

**Preview** success (TS `OAuthAuthorizePreview`, a discriminated union on `kind`):

```json
{
  "kind": "consent",
  "client": { "name": "Claude", "redirect_host": "claude.ai", "loopback": false },
  "scopes": ["read", "write"],
  "resource": "https://tcglense.com/api/mcp",
  "resource_kind": "mcp",
  "printers": false
}
```

`client.name` is the client's self-declared (sanitised) name, possibly `null`;
`redirect_host` is `host[:port]` of the redirect URI this request will deliver the code
to; `loopback` flags a loopback URI (an app on the user's machine). `scopes` is the
normalised requested set. `resource` is the canonical URL the token will be bound to and
`resource_kind` (TS `OAuthResourceKind`) says which it is: `"mcp"` or `"api"`.
`printers` is `Config::printers_enabled`: whether the grant also covers the printer routes
and tools, so the page words printing. It rides the preview — never `/api/config`, fetched
separately and possibly late or failed — so the wording can't render without it.

A client error (validation step 2):

```json
{
  "kind": "redirect",
  "client": { "name": "Claude", "redirect_host": "claude.ai", "loopback": false },
  "error": "unsupported_response_type",
  "error_description": "only response_type=code is supported",
  "redirect_to": "https://claude.ai/cb?error=unsupported_response_type&error_description=only+response_type%3Dcode+is+supported&state=xyz&iss=https%3A%2F%2Ftcglense.com"
}
```

`client` is the same summary as the consent variant's (where the error would be delivered;
`name` self-reported, possibly `null`); `error` is the RFC 6749 code; `error_description`
is a fixed, server-authored string that never quotes the request (for `invalid_scope`:
`unknown scope; supported scopes are read, write and offline_access`) — still rendered as
text, never markup. The page renders these and follows
`redirect_to` only on the user's click.

**Authorize** body (TS `OAuthAuthorizeRequest`): the same parameters plus
`"decision": "approve" | "deny"` (TS `OAuthDecision`) and optional
`"granted_scope": "read" | "read write"` (a downgrade; wider than requested, or any other
spelling, is `422`). Answers `200 { "redirect_to": "…" }` (TS `OAuthAuthorizeResponse`):

- deny → `redirect_uri` + `error=access_denied`, `error_description`, `state`, `iss`;
- approve → a single-use code (TTL 120 s) bound to the user, the client, the **exact**
  `redirect_uri` string presented, the `code_challenge`, the granted scope and the resource
  → `redirect_uri` + `code`, `state`, `iss`;
- a validation failure runs the preview's same validation: an HTTP error, or (for a step-2
  client error — reachable only after the user clicked) just `{ "redirect_to": "…" }`
  carrying the error.

Redirect URLs are built server-side with the `url` crate, appending to any query the
registered URI already carries.

### `POST /api/oauth/token` — the token endpoint

Unauthenticated, `application/x-www-form-urlencoded`, body ≤ 16 KiB, per-IP
`oauth_token` class (120/min, shared with `/api/oauth/revoke`). Every response the
endpoint itself gives carries `Cache-Control: no-store` and `Pragma: no-cache`, and its
errors are RFC 6749 §5.2: `400 {"error", "error_description"}` with `invalid_request`
(missing parameter, repeated parameter, wrong content type, malformed body),
`invalid_client` (unknown `client_id`), `invalid_grant`, `unsupported_grant_type`,
`invalid_scope`, `invalid_target`. Two answers come from outside the handler and use the
app's shape instead: a `429` from the per-IP limiter (`{"error": "…"}`, `Retry-After`,
`Cache-Control: no-store`, no `Pragma`) and an internal failure's `500` (`{"error": "…"}`).

- `grant_type=authorization_code`: `code`, `redirect_uri`, `client_id`, `code_verifier`,
  `resource?`. Unknown / spent / expired code, another client's code, a `redirect_uri` not
  byte-identical to the one stored, or a verifier that isn't 43–128 chars of
  `[A-Za-z0-9-._~]` hashing (`BASE64URL-NOPAD(SHA256)`) to the challenge → the same generic
  `invalid_grant`; a `resource` other than the code's → `invalid_target`. A code minted
  before the user's latest password reset (it records the session generation it was
  approved at) is `invalid_grant` too. The verifier is checked **before** the code is
  spent (a wrong verifier can't burn it); the spend is an atomic conditional update, made
  under the same per-user lock a password reset takes. Success creates the grant (recording
  the `host[:port]` of the redirect URI the code was delivered to) and its first token
  pair.
  **Presenting an already-spent code is `invalid_grant` and revokes the grant its first
  exchange created** (OAuth 2.1).
- `grant_type=refresh_token`: `refresh_token`, `client_id`, `scope?`, `resource?`. The
  presented token is spent atomically and a new access + refresh pair returned. `scope`
  may restate the grant's scope (or name only `offline_access`) but **not change it** —
  narrowing on refresh is unsupported and answers `invalid_scope` (re-authorize for a
  narrower grant). Revoked grant, expired token, another client's token → `invalid_grant`;
  a `resource` other than the grant's → `invalid_target` (the new pair keeps the grant's
  audience).
  A spent refresh token presented again within **5 seconds** of its spend is a benign
  race (`invalid_grant`, grant untouched); after that it is reuse and **revokes the whole
  grant**.

Success:

```json
{
  "access_token": "tcgo_…",
  "token_type": "Bearer",
  "expires_in": 3600,
  "refresh_token": "tcgr_…",
  "scope": "read write"
}
```

### `POST /api/oauth/revoke` — token revocation (RFC 7009)

Unauthenticated, `application/x-www-form-urlencoded`, body ≤ 4 KiB, per-IP `oauth_token`
class (shared with the token endpoint). Parameters: `token` (required — an access or a
refresh token), `client_id` (required), `token_type_hint` (optional, only a hint: ignored).
If the token is on record (live, rotated out or expired but not yet pruned) and its grant
belongs to that client, **the grant is revoked**, which kills every access and refresh token
it issued. Every well-formed request answers **`200` with an empty body** — including an
unknown token, another client's token and an unknown `client_id` (never an oracle). A
missing/empty `token` or `client_id`, a repeated parameter or a non-form body is
`400 {"error": "invalid_request", "error_description": "…"}`. Every response the endpoint
itself gives carries `Cache-Control: no-store` and `Pragma: no-cache`; a `429` from the
shared per-IP class and an internal `500` are the app's `{"error": "…"}` (the `429` with
`Retry-After` and `no-store`, no `Pragma`).

### Grant management: `/api/auth/oauth-grants`

`SessionUser` (an API key or OAuth token is `403`), private group, mirroring API-key
management.

| Method & path | Success | Notes |
|---------------|---------|-------|
| `GET /api/auth/oauth-grants` | `200 OAuthGrantList` `{ data: OAuthGrantInfo[] }`, newest first | `OAuthGrantInfo = { id, client_name, redirect_host, scope, resource_kind, created_at, last_used_at }`. Only **live** grants (not revoked, still holding an unspent unexpired refresh token). `redirect_host` is the `host[:port]` of the redirect URI the grant's authorization code was delivered to — the host the consent page showed (a client may register several hosts; this is never just the first one registered); `scope` is `"read"` / `"read write"`; `resource_kind` is `"mcp"` / `"api"`; `last_used_at` is the last access-token authentication (throttled ≤ once/60 s) |
| `DELETE /api/auth/oauth-grants/{id}` | `204` (idempotent) | Revokes the grant and thereby every access and refresh token it issued. `404` for an unknown id or another user's grant |

### Access tokens are bound to one resource

An access token is presented as `Authorization: Bearer tcgo_…` and is accepted only at the
resource its grant was approved for; at the other it is the same `401` as an unknown token
(`oauth::resolve_access_token(db, token, audience)` /
`PreresolvedOAuthToken::authenticate(db, audience)`).

- **REST API resource (`"api"`).** Accepted on the REST API exactly like an API key — a
  delegated credential (`AuthMethod::OAuth(scope)`): every `AuthUser` read; every
  `WritableUser` write only for a `read write` grant (a `read` grant is `403 {"error":
  "this app was granted read-only access; re-authorise it with write access to modify
  data", "code": "read_only_credential"}`); every `SessionUser` route — API-key
  management, the consent calls, grant management, alert settings, … — and the play
  table's `MaybeUser` routes are `403` with `"code": "session_required"` (see
  [machine-readable refusals](#public-api--api-keys-issue-284)). It
  rides the same per-user rate-limit bucket as the user's session and API keys. An
  unknown, expired or revoked token is `401`.
- **MCP resource (`"mcp"`).** Accepted only by the MCP endpoint; `401` on every REST route.

## MCP server

`POST /api/mcp` — a [Model Context Protocol](https://modelcontextprotocol.io) server over
Streamable HTTP, on only when `MCP_ENABLED` (otherwise `404`). Domain: `api/src/mcp/`; the
protocol layer is the official `rmcp` SDK. Not part of the OpenAPI document.

**Credentials.** `Authorization: Bearer` with either an OAuth access token issued for the
resource `{PUBLIC_SITE_URL}/api/mcp` (`tcgo_…`, obtained by the client through the
[authorization server](#oauth-authorization-server)) or an API key (`tcgl_…`). A session
JWT, a token issued for the REST API resource, or a missing / unknown / expired / revoked
credential is answered before any JSON-RPC with:

```http
HTTP/1.1 401 Unauthorized
WWW-Authenticate: Bearer resource_metadata="{PUBLIC_SITE_URL}/.well-known/oauth-protected-resource/api/mcp", scope="read write"
Cache-Control: no-store
Content-Type: application/json

{"error":"authentication required: …"}
```

(`, error="invalid_token"` is appended when a credential was presented but rejected.) A
`read` key / `read` grant may call the read tools; the write tools answer it with
`isError: true` ("this connection is read-only …" — reconnect allowing changes, or use a
`read_write` API key; nothing was changed) and write nothing.

**Transport.**

- Stateless: no `Mcp-Session-Id` is issued or read. `POST` only; `GET`/`DELETE` are `405`.
- Every request is answered with one `application/json` body (no SSE). A notification
  (e.g. `notifications/initialized`) is `202` with no body.
- Both protocol eras: the legacy handshake (`initialize` with `2024-11-05`, `2025-03-26`,
  `2025-06-18` or `2025-11-25`, then `tools/list`, `tools/call`, `prompts/list`,
  `prompts/get`, `resources/list`, `resources/templates/list`, `resources/read`, `ping`), and
  the stateless `2026-07-28` revision (`server/discover`; every request carries
  `_meta["io.modelcontextprotocol/protocolVersion" | "/clientInfo" | "/clientCapabilities"]`
  and the `MCP-Protocol-Version`, `Mcp-Method` and — for `tools/call`, `prompts/get` and
  `resources/read` — `Mcp-Name` headers;
  results carry `resultType: "complete"`). The client must send
  `Accept: application/json, text/event-stream` and `Content-Type: application/json` (`406` /
  `415` otherwise).
- `Host` must be the host of `PUBLIC_SITE_URL` (any port) or a loopback name, else `403`. A
  present `Origin` must be `PUBLIC_SITE_URL`'s origin or a loopback origin (any port), else
  `403`; no `Origin` passes. Request body ≤ 256 KiB (`413`).
- **No CORS: browser-based clients are not supported.** Neither this endpoint nor the OAuth
  discovery, registration, token and revocation endpoints send
  `Access-Control-Allow-Origin` for any origin but the Vite dev server's (they are outside
  `CORS_ALLOWED_ORIGINS`), so a web page that
  calls them directly from another origin is blocked by the browser — the loopback `Origin`
  allowance above does not change that. Hosted clients (claude.ai, ChatGPT) and Claude Code
  call server-side or natively; the MCP Inspector works in CLI mode or through its local
  proxy, not by calling the endpoint from its web page.
- Rate limits: a per-IP class (600/min), checked **first**, then the user's per-user General
  bucket (300/min, shared with their session, keys and REST tokens) — so a request over the
  per-IP quota is refused before any credential lookup. A limited request is `429` with
  `Retry-After`. Fourteen tools also spend a stricter per-user class, the same bucket their REST
  routes drain (`tools/rate.rs`, one `Budget` each): the **Analytics** class (30/min — one
  budget shared with every REST analytics read, buy list and export) for `get_deck_analysis`
  (every source and kind; `ANALYSIS`), `get_holdings_analysis` (kinds `breakdown`,
  `value_history`, `value_change`, `movers` only; `HOLDINGS_ANALYSIS`), `get_buy_list`
  (`BUY_LIST`, every source), `get_shared_cards` (`SHARED_CARDS`), `get_buildable_precons` and
  `get_needed_cards` **with a `precon`** (`BUILDABLE`) and `export_holdings` (every page;
  `HOLDINGS_EXPORT`); the **Import** class
  (10/min — shared with every REST import route and add-to-collection) for
  `add_deck_to_collection` (`COLLECTION_ADD`), `import_collection` (both sources;
  `COLLECTION_IMPORT`), `import_deck` (`DECK_IMPORT`), `create_deck` **with
  `from_opening`** (`OPENING_DECK`), `fill_binder_gaps` (`BINDER_FILL`) and
  `add_binder_gaps_to_wish_list` (`BINDER_WISHLIST`) — previews included — and, with printers
  on, `print_card` and `print_slip` (`PRINT`). That refusal is a tool result with
  `isError: true` naming the wait in seconds (not a `429`), and nothing is computed or
  written. Every other tool — the public `handle` reads, `get_needed_cards` without a
  `precon` and `create_deck` without `from_opening` included — rides the General bucket only. Every response is `Cache-Control: no-store`.

**Server.** `serverInfo.name` `"tcglense"`, capabilities `tools`, `prompts` and `resources`
(the last two bare: no `listChanged`, no `subscribe`), and `instructions` (`server.rs`
`INSTRUCTIONS`, at most 3,000 characters — clients truncate instructions, Claude Code at 4,096)
in order of importance: what TCGLense is and that each tool's description is its manual; the
confirmation rule, stated generically — before any tool that changes something, show the user
exactly what will change (the tool's description says what to show) and get explicit
confirmation; where a tool takes `preview: true`, call it with that first, show the result and
make the real call only after explicit confirmation (a preview writes nothing and answers what
the real call would, but still needs a write-capable connection and counts against the same rate
limits); no other tool takes `preview`, and a write tool refuses an argument it does not list —
and the **only** exceptions, both scoped as the carve-out sentences are: `change_life` /
`undo_life_change` only for a change the user explicitly stated (never inferred or guessed; ask
when the player, counter or amount is ambiguous; report the resulting totals), and the four
play-table writes (join, load, leave only on the user's explicit request naming the room; moves
at the assistant's own seat in that room without per-move confirmation; never another seat, room
or tool); then conventions (card and product quantities are deltas — report the resulting
counts; a deck by `deck_id`, its sections by name — the commander in the one named Commander — a
folder by `folder_id`; prices in USD unless a field says otherwise, `get_account` for the display
currency; a `handle` reads only what that user made public; `get_catalog_info` for exact
format/type strings and freshness); then where to start per area (`search_cards` with
`search_art_tags` / `search_oracle_tags`, `add_cards`, `list_holdings` / `get_holdings_analysis`,
`list_decks` / `get_deck` / `get_deck_analysis`, `snapshot_deck` before a multi-step deck edit
and `restore_deck_snapshot` to undo, `search_rules` citing rule numbers and `effective_date`,
`list_life_games` with `status: "active"`, `list_leagues`, `join_play_room` with
`get_play_table`'s description as the how-to), and the pointer to the deck resources
(`tcglense://deck/{deck_id}`) and the prompts. Everything the instructions used to spell out —
what to show for each kind of change, the snapshot workflow, the search idioms, the analysis
caveats, rate limits, the play-table loop, honesty and hidden information, the deck seal — is in
the description of the tool it concerns (`docs/invariants.md` § MCP server).

**Prompts.** `prompts/list` returns six static workflows (`mcp/prompts/`), each with a
`title`, `description` and argument metadata: `upgrade_precon { precon, budget? }`,
`tune_mana_base { deck }`, `review_deck { deck }`, `budget_deck { deck, budget? }`,
`finish_deck { deck }`, `game_night` (none). `deck` is a deck name (or part of one) or a
`deck_id`; an omitted `budget` makes the prompt ask for one. `prompts/get` answers
`{ description, messages: [{ role: "user", content: { type: "text", text } }] }` — one user
message naming the tools to call, reading no user data. Each argument is a string (`null` =
absent), sanitised (every whitespace character but a plain space → a space, so
U+2028/U+2029/U+0085 cannot open a line; other control characters, bidi controls and Unicode
tag characters U+E0000–U+E007F dropped; trimmed), ≤ 200 characters after that (`MAX_ARGUMENT_CHARS`), and appears in the text only as
a quoted JSON string. An unknown prompt, an argument the prompt does not take, a non-string
value, an over-long value or a missing required one is JSON-RPC `-32602`.

**Resources.** Only the caller's own decks (`mcp/resources.rs`):

- URI `tcglense://deck/{deck_id}` — the one entry of `resources/templates/list`.
- `resources/list` — the caller's decks as `{ uri, name, title, description: "<format or
  No format> deck, <n> card(s)", mimeType: "application/json" }`: the `list_decks` core's first
  page, most recently updated first, at most 100 (`MAX_DECKS_LISTED`), no `nextCursor`. A deck
  in play against the caller's assistant (the deck seal, below) is described as `"<format> deck,
  in play against you at play table <code> (readable when that game ends)"` — no card count.
- `resources/read` — `{ contents: [{ uri, mimeType: "application/json", text }] }`, where
  `text` is exactly `get_deck`'s output (`tools::decks::get`, the same `structuredContent`)
  serialised as JSON.
- A foreign, unknown or malformed deck id and any other URI (only the canonical form parses:
  no sign, leading zero, suffix or other scheme) are one error `{ code, message: "resource not
  found" }` — `-32002` in the legacy era, `-32602` in the 2026-07-28 era (rmcp rewrites it).
- A deck in play against the caller's assistant is `-32600` with the seal's message (`deck <id>
  is in play against you at play table <code>, …`) — never "resource not found".
- An internal failure (the `list_decks` / `get_deck` core's `AppError::Internal`, logged and
  reported generically, or serialising the read's result) is JSON-RPC `-32603` — resources have
  no `isError` result. A request with no principal would be `-32600`, but auth runs before
  JSON-RPC, so that answer is unreachable.
- A `read` credential may list and read; nothing writes. Prompts and resources ride the
  per-IP class and the General bucket like every request (no Analytics / Import charge). 2026-07-28 results carry `cacheScope: "private"`, `ttlMs: 0` (absent for
  legacy peers).

**Tools.** Every tool takes an optional `game` (default `"mtg"`). A result carries the output
below as `structuredContent` and the same JSON as one text block. A validation failure (a
cap exceeded, an unknown game, an empty query) or a core error is a result with
`isError: true` and a message; arguments that do not deserialise, or an unknown tool, are a
JSON-RPC `-32602`.

**Preview (`preview?: bool`, issue #774).** Sixteen write tools take `preview` (default
`false`): `add_cards`, `remove_cards`, `change_card_printings`, `add_products`,
`remove_products`, `add_deck_to_collection`, `import_collection`, `import_deck`,
`add_deck_cards`, `remove_deck_cards`, `move_deck_cards`, `change_deck_card_printings`,
`delete_deck_section`, `restore_deck_snapshot`, `fill_binder_gaps`,
`add_binder_gaps_to_wish_list`. With `preview: true` nothing is written and the
answer is the tool's normal output — the counts, per-item `error`s, created sections, deleted
section's `moved_to`, restored and skipped cards the real call would answer from the same
state — plus `preview: true`; a real call's output has **no** `preview` key. Per tool: the
collection-side tools and the deck card tools answer resulting counts as if applied (items in
one call see each other; a refused item is refused as it would be); `import_collection` (pasted
content only) carries `note` "A preview: nothing was imported. Show the user these counts — for
replace, that removed_cards cards would be deleted from the collection — and the unmatched cards
if any (they would be skipped); only with their explicit confirmation, call again without
preview."; `import_deck` (pasted content only) answers the deck it would create with
`deck.deck_id` and `deck.url` `null`; `restore_deck_snapshot` omits `undo_snapshot` (none is
kept); none of the deck tools carries `auto_snapshot` on a preview. A `url` source with
`preview: true` is `isError` before anything is charged, queued or fetched —
`import_collection`: "preview is not available for a link import: it runs in the background.
Show the user the link and the mode instead, or paste the collection's export as content to
preview it."; `import_deck`: "preview is not available for a link import: nothing was fetched
or created. Show the user the link and the provider instead, or paste the deck's export as
content to preview it". **An undeclared argument on a write tool is refused, never ignored:**
`preview` (any value) on one of the other forty-five write tools (the four play-table writes and the ten league writes included) is `isError` — "<tool> has no
preview (it does not take `preview`), so nothing was changed. Show the user exactly what the
call will change, get their explicit confirmation, then call <tool> again without `preview`."
— any other key a write tool's input schema does not list (a misspelled `previw`) is `isError`
naming the key and the tool's arguments ("… does not take `previw`, so nothing was changed. Its
arguments are: …"), and a `preview` that is not `true`/`false` (`null` included) is `isError`
("`preview` must be true or false … so nothing was changed") — where serde alone would drop
the key or read `null` as absent and run the real write. Checked in the dispatch right after the write-scope
refusal (a read-only credential still gets that one), against the tools' advertised schemas;
read tools ignore an unknown argument as before. A preview is a write call: a read-only
credential is refused exactly as for the real call, and it charges the real call's rate class (Import for
`add_deck_to_collection`, `import_collection` and `import_deck`). `create_deck` takes no
`preview`.

**Automatic snapshot (`auto_snapshot`, issue #774).** A real (non-preview) call of
`add_deck_cards`, `remove_deck_cards`, `move_deck_cards`, `change_deck_card_printings`,
`create_deck_section`, `update_deck_section`, `delete_deck_section` or `reorder_deck_sections`
first saves an `assistant` snapshot of the deck (label "Before an assistant's edit") unless the
deck's newest `assistant` snapshot is under 30 minutes old, and answers it as
`auto_snapshot: SnapshotSummary` (below) — absent when none was taken (inside the window, or a
deck the snapshot payload can't represent; the edit goes ahead either way — only a database
error fails the call). Restoring its
`snapshot_id` with `restore_deck_snapshot` puts the deck back as it was before that call,
undoing every edit since. The snapshot is committed before the edit, so it exists even if the
edit then fails. No other tool, and no REST route, takes one.

**Tool order.** `tools/list` is a fixed order (`server.rs` `tool_list()`, pinned by a unit
test), grouped by what each tool works on: the card catalog (`search_cards`,
`list_printings`, `search_art_tags`, `search_oracle_tags`, `search_keywords`, `search_rules`, `list_releases`, `get_card`,
`list_sets`, `get_set`, `get_catalog_info`), the user's cards (`get_holdings`, `add_cards`, `remove_cards`,
`change_card_printings`, `list_holdings`, `get_holdings_analysis`), the user's sealed products
(`get_product_holdings`, `list_product_holdings`, `add_products`, `remove_products`),
importing and exporting (`import_collection`, `get_import_job`, `export_holdings`,
`import_deck`, `export_deck`), precons and sealed products in the catalog (`search_precons`,
`get_precon`, `get_buildable_precons`, `search_products`, `get_product`, `get_product_analysis`), decks read and
analysed (`list_decks`, `get_deck`, `get_deck_analysis`, `compare_decks`, `get_needed_cards`,
`get_buy_list`, `find_decks_with_card`, `get_shared_cards`), the deck itself (`create_deck`, `update_deck`,
`delete_deck`, `copy_deck`), its cards and printings (`add_deck_cards`, `remove_deck_cards`,
`move_deck_cards`, `change_deck_card_printings`), its sections (`create_deck_section`,
`update_deck_section`, `delete_deck_section`, `reorder_deck_sections`), its snapshots
(`list_deck_snapshots`, `snapshot_deck`, `restore_deck_snapshot`, `delete_deck_snapshot`), deck folders
(`list_deck_folders`, `create_deck_folder`, `rename_deck_folder`, `delete_deck_folder`,
`move_deck_to_folder`), `add_deck_to_collection`, binders (`list_binders`, `get_binder`,
`find_binders_with_card`, `fill_binder_gaps`, `add_binder_gaps_to_wish_list`), the account,
sharing and public profiles
(`get_account`, `get_sharing`, `set_sharing`, `get_public_profile`), the life counter (`list_life_games`,
`get_life_game`, `get_deck_records`, `start_life_game`, `change_life`, `undo_life_change`,
`finish_life_game`, `update_life_game`, `delete_life_game`, `add_life_player`,
`update_life_player`, `remove_life_player`, `reorder_life_players`), leagues over it
(`list_leagues`, `get_league`, `create_league`, `update_league`, `delete_league`,
`add_league_player`, `update_league_player`, `remove_league_player`, `pair_league_round`,
`add_league_match`, `delete_league_match`, `start_league_match`), the online play table
(`join_play_room`, `load_play_deck`, `get_play_table`, `play_action`, `leave_play_room`), and
price alerts (`list_price_alerts`, `create_price_alert`, `update_price_alert`,
`delete_price_alert`), and last — listed only with `PRINTERS_ENABLED` — the thermal printers
(`list_printers`, `print_card`, `print_slip`, `print_test_page`, `list_print_jobs`,
`cancel_print_job`) — one hundred and eleven tools (one hundred and five without
printers), fifty read and sixty-one write (the three prints are writes, not destructive). The
thirty-one **destructive** writes
are `remove_cards`, `change_card_printings` (it removes copies and can delete a row), `remove_products`, `import_collection` (replace mode deletes),
`update_deck`, `delete_deck`, `remove_deck_cards`, `change_deck_card_printings`,
`update_deck_section`, `delete_deck_section`, `restore_deck_snapshot` (it replaces the deck's
cards and sections), `delete_deck_snapshot`, `rename_deck_folder`, `delete_deck_folder`,
`set_sharing` (publishing cannot be taken back), `undo_life_change`, `update_life_game`,
`delete_life_game`, `update_life_player`, `remove_life_player`, `update_league`,
`delete_league`, `update_league_player`, `remove_league_player`, `delete_league_match`,
`load_play_deck` (it replaces
the seat's deck), `play_action` (a move, a concession above all, cannot be taken back),
`leave_play_room`, `update_price_alert`, `delete_price_alert` and `cancel_print_job` (the queued
print is dropped).

`CardSummary` (the card shape of the search, printings and collection tools):

```json
{ "id": "…external card id…", "name": "Sol Ring", "set_code": "cmr", "set_name": "Commander Legends",
  "collector_number": "472", "rarity": "uncommon", "usd": "1.25", "usd_foil": null,
  "image_url": "{PUBLIC_SITE_URL}/api/games/mtg/cards/{id}/image?size=normal",
  "url": "{PUBLIC_SITE_URL}/cards/mtg/cards/{id}" }
```

`image_url` is `null` when the card has no image. `usd`/`usd_foil` are decimal strings or
`null`.

**`compact: true`** (`search_cards`, `list_printings`, `list_holdings`; default `false`, one
input with one meaning on all three — the two card listings share one doc comment, and
`list_holdings`' names only `url`, the one link its rows ever carried; pinned by a unit test).
Each `search_cards` / `list_printings` row leaves out `image_url`, `url` and `set_name`; a
`list_holdings` row leaves out `url`; and the output gains one top-level object built by `Links::card_templates` — the
same functions as the real links, pinned by a substitution test:

```json
"links": { "card_page": "{PUBLIC_SITE_URL}/cards/mtg/cards/{id}",
           "card_image": "{PUBLIC_SITE_URL}/api/games/mtg/cards/{id}/image?size=normal" }
```

`{id}` is literal: put a row's `id` (percent-encoded, as ids already are in practice) in its
place. A compact `search_cards` / `list_printings` row is `{ id, name, set_code,
collector_number, rarity, usd, usd_foil, no_image? }` — `no_image: true` only for a card with
no image (what a full row's `image_url: null` says). A compact `list_holdings` row is
`{ ...CardLine, quantity, foil_quantity, no_image? }` with the same marker (a held row has no
`image_url` to be `null`, so the marker is the only way to tell). Absent or `false`, the wire
shape is unchanged (no `links`, no `no_image`). The descriptions (`tools::COMPACT_HINT`, true for
all three: "cards drop their links (and set name, where the row has one)") say to use it for
long listings and that before changing the collection the image link is still shown — from
`links.card_image`, never for a `no_image: true` card, or a non-compact lookup — which is also
how each says an imageless compact card is marked.

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `search_cards` | read-only | `queries?: string[]` (1–20, each trimmed 1–200 chars), `filter?: string` (≤ 1000 chars after trim — `tools::MAX_SEARCH_SYNTAX_CHARS`, room for `set:<code> unique:prints (cn:1 or …)` with ~90 numbers; the compiler's own 4096-byte / 256-token / depth-64 bounds still apply; blank = absent) — at least one of the two; `limit?`: 1–100 with one query or a filter alone, 1–10 each with several queries — default 25 for a listing (a filter with at most one query), else 5; `page?: 1–1000` (default 1; above 1 only with a `filter` and at most one query — a lookup never pages); `compact?: bool` (above) | `{ results: [{ query, cards: CardSummary[], has_more, note?, error? }], page, links? }` (`links` and compact rows only with `compact: true`). **Without `filter`** — per query, up to `limit` distinct names (the universal search's card leg, in its order), each as one printing: a query word that is **exactly a set code** pins that set even when it is also part of the name (`eld` in "Shieldbreaker") — the name's printing in that set, the one with a collector number the query names if any, else the newest non-foil-★ one there; otherwise the **newest non-foil-★ printing of that exact name** (the importers' bare-name rule, `resolve_newest_printing_by_name` — no other filter, so during a preview season it can be a spoiled, not-yet-released printing) when every query word is in the card's name, otherwise — a set-name word / collector number in the query matched — the printing that word picked (a collector number beside a code word is looked up in that set only, so `tla 129` is the `tla` printing) (for a set-name word that several sets share, the card leg's pick among them). One batched resolve + at most two batched fetches per call; `has_more` from the card leg's over-fetch. **With `filter`** — the all-cards listing's own grammar and builder (`art:<slug>`, `otag:<slug>`, `set:<code>`, `t:`, `c:`, `r:`, `year`, `a:`, `o:` …), compiled once up front (malformed = the whole call refused with the compiler's message): each query's words must all be in the card's name (never read as a set code or collector number — that is `set:` / `cn:`); with no `queries`, one result for the filter alone with `query: ""`; defaults one printing per card (`unique:cards`, grouped by oracle id, a printing that matched — so a set's showcase / borderless / extended variants and duplicate printings collapse into one row per name, and `set:x (cn:1 or cn:300)` answers one row when both numbers are the same card) and EDHREC rank ascending (unranked last, then name, then id), each overridden by the filter's own `unique:` / `order:` / `direction:`; **no** newest-printing swap; `has_more` from one row of over-fetch; `page` n starts at row `(n − 1) × limit` of the same order (`filter_cards`' `offset`; every order ends on the row id), so a whole result set is a loop until `has_more` is false — for every card in a set the descriptions (and `get_set`, and the server instructions) teach `set:<code> unique:prints` (`order:number` for collector order), whose walk matches `get_set`'s `card_count`, and set + numbers as `set:<code> unique:prints (cn:1 or cn:2 …)`; an empty first page carries `note` (an unknown art tag, oracle tag or set code matches nothing — check art tags with `search_art_tags` and oracle tags with `search_oracle_tags`) |
| `list_printings` | read-only | `card_id`, `page?: 1–1000` (default 1), `compact?: bool` | `{ printings: CardSummary[], page, total, has_more, links? }` — 60 a page: the requested printing first (page 1), then its other printings newest first, paged past the REST `/prints` 200-row cap (`other_printings_page`, the same order uncapped); `total` = every printing, the requested one included. The description also gives two one-call recipes (pinned by an HTTP test): the cheapest printing is `search_cards` with `filter: '!"Name" unique:prints order:usd direction:asc'`, `limit: 1` (`!"…"` = exact name; the price sort falls back to the foil price and puts unpriced last), and a held card's printings are `list_holdings` with `query: '!"Name"'` |
| `search_art_tags` | read-only | `queries: string[]` (1–20, each trimmed 1–100 chars — one singular word/phrase per thing in the artwork; tags are singular and matching is by substring, so the description steers the assistant to singular forms and to retry an empty list shorter), `limit?: 1–25` (default 10) | `{ results: [{ query, tags: [{ slug, label, count, description? }], error? }] }` — per query, the Tagger art tags whose slug or label contains it (the `GET /art-tags?q=` lookup core, in its order: starts-with first, then by `count`, then slug); `count` = distinct artworks carrying the tag (hierarchy-expanded); `description` omitted when the tag has none and cut to 200 characters (with `…`) otherwise. A slug is used as `art:<slug>` in `search_cards`' `filter`. Sequential per query |
| `search_oracle_tags` | read-only | `queries: string[]` (1–20, each trimmed 1–100 chars — one word or short phrase per role or function: `ramp`, `removal`, `draw`, `wipe`; an empty `tags` list means try a shorter or different word, not that no card fills the role), `limit?: 1–25` (default 10) | `{ results: [{ query, tags: [{ slug, label, count, description? }], error? }] }` — `search_art_tags`' twin over the one engine (`tools::tag_lookup`, `TagVocabulary::Oracle`): per query, the Tagger **oracle** tags whose slug or label contains it (the `GET /oracle-tags?q=` lookup core, same order); `count` = distinct **cards** (oracle ids — not printings, not artworks) carrying the tag, hierarchy-expanded; `description` as above. A slug is used as `otag:<slug>` (aliases `function:`, `oracletag:`) in `search_cards`' `filter` or `list_holdings`' `query`, with other terms (`otag:ramp id<=bg usd<2`); the description says a parent tag includes its children and an unknown slug matches nothing. Sequential per query |
| `search_keywords` | read-only | `queries: string[]` (1–20, each trimmed 1–100 chars — a keyword name), `limit?: 1–25` (default 3) | `{ results: [{ query, keywords: [{ name, kind, text, parameterized?, url, rule?, rule_url? }], has_more }] }` — per query, the rules-keyword glossary's own name search (`catalog::keywords::search`, the universal search's keyword leg): every query word in the keyword's **name** (never its explanation), names starting with the query first, then name order — so `"flying"` answers Flying first. `kind` is `ability` \| `action` \| `ability_word`; `text` the plain-English explanation; `parameterized` only when `true` (`Ward {2}`); `url` = `{PUBLIC_SITE_URL}/keywords/{game}/{slug}`; `rule` = the keyword's Comprehensive Rules number (`KeywordEntry::rule`, `702.19` for Trample) and `rule_url` = `{PUBLIC_SITE_URL}/rules/{game}/{rule}`, both absent when no rule is titled with the name (every ability word) — the description hands `rule` to `search_rules`. A static table, so no per-query `error`; an unknown match is `keywords: []`. The description points at `kw:<name>` in `search_cards`' `filter` for cards with a keyword |
| `search_rules` | read-only | `queries: string[]` (1–10, each trimmed 1–200 chars and ≤ 32 words — a rule number such as `702.19b` / `704` / `7`, optionally `rule` / `CR` / `§`-prefixed — `CR 702.19b`, `CR702.19b`, `rule: 704`, `§702.19b` — and bracketed, quoted or followed by punctuation as pasted, `(702.19b)` / `"704"` / `702.19b,`; or words), `limit?: 1–20` hits per word query (default 5) | `{ effective_date, source: { name, publisher, url }, results: [{ query, matched_as: "number" \| "words", rule?: { number, kind, heading?, text, examples?, child_count?, url }, ancestors?: [{ number, text }], children?: [{ number, kind, heading?, text, examples?, child_count? }], descendants_omitted?, total?, hits?: [{ number?, term?, kind, heading?, text, examples?, ancestors?, child_count?, url? }], has_more?, error?, truncated?, omitted? }], truncated? }` — over the vendored rulebook's own cores (`catalog::rules`). A query shaped like a rule number (the MCP tool's `as_rule_number` pre-trims the prefix, brackets, quotes and trailing punctuation, then `lookup::normalize_number` decides — the REST route's own parser, its canonicalisation unchanged; `draw 2 cards` / `20 life` stay words) is `Rulebook::lookup`: the rule, its ancestors outermost first (a heading's title, or a sentence cut to 150 characters), and its subrules under the lookup's bound (every descendant up to 32 KB of text, else direct children with their `child_count` and `descendants_omitted: true`); a number the rules lack is that query's `error`, **never** a word search. Words are `Rulebook::search` (every word at a word start, singular and plural matching each other, headings and glossary terms first) — `total` matched, the best `limit` `hits`, `has_more`; a glossary hit has a `term` and no `number`. `url` = `{PUBLIC_SITE_URL}/rules/{game}/{number}` for the rule asked for and each numbered hit, and `{PUBLIC_SITE_URL}/rules/{game}?q={term}` (percent-encoded; the rules page's own search, where the term ranks first) for a glossary hit — a term has no page of its own; children listed under a rule carry their number only, no `url`. Empty / false fields are omitted. **Per-call bound:** the results share 48 KiB of serialized JSON (`RESULT_BUDGET_BYTES`) in query order; a result past it keeps its rule and as many leading children / hits as fit and lists the rest in `omitted` (`truncated: true`), and one with no room at all is `{ query, matched_as, truncated: true }` — ask it again; the top-level `truncated` flags any cut. Everything is paid for inside the 48 KiB: each cut result's `omitted` and `truncated`, and — set aside before each result is fitted — the stub of every later query (its query echoed whole: ≤ ≈ 1.2 KB, a 200-character query of control characters JSON-escaped at six bytes each). So `results` never exceeds the budget and the whole answer stays ≤ 52 KiB (`MAX_OUTPUT_BYTES`, the budget plus the envelope; measured worst case ≈ 49.3 KB — ten `layers` at 20 hits; ten `707`s ≈ 48.9 KB, the largest lookup ≈ 23 KB; three `707`s then seven 200-control-character queries ≈ 48.6 KB). The description says to cite the rule numbers and the effective date, that the tool returns text and does not adjudicate, that the CR does not cover tournament policy (no MTR / IPG), and that a card's rulings come from `get_card` (`include: ["rulings"]`) and reminder text from `search_keywords`. General rate class |
| `list_releases` | read-only | `from?`, `to?` (`YYYY-MM-DD`, inclusive; default `from` = today UTC, `to` = `from` + 90 days; at most 366 days — the `GET /releases` window, validated by its core with its messages) | `{ from, to, calendar_url, sets: [{ code, name, set_type?, released_at, card_count, secret_lair?, url, precon_count?, precons?, product_count?, products? }], sets_omitted?, sets_next_from?, secret_lair_drops: [{ title, released_at, first_released_at?, usual_sale?: { queue_opens_at, starts_at }, sale_time_unknown?, product_count?, products?, url }], secret_lair_drops_omitted?, secret_lair_drops_next_from? }` — the release calendar's core (`handlers::catalog::release_calendar`), projected: the resolved window echoed; `calendar_url` = `/releases/{game}`; a set's `url` its set page, `secret_lair` only when `true`, `precons` / `products` the first 10 / 8 **names** beside exact counts (all four absent when zero); a drop's `url` = `/cards/{game}/sets/sld?drop={title}` (the calendar's own link), `first_released_at` only when the drop began before the window's `released_at` (a straggler listing — the REST payload's `sale: null` case, carried by a `serde(skip)` field the wire never sees), `usual_sale` = the REST `sale` (Wizards' usual schedule, RFC 3339 UTC — worded "usual" in the description), `sale_time_unknown` = the REST flag, sent only when `true` (the description has the assistant say the sale time is not known — never assume no queue or invent a time). At most 100 sets and 100 drops (date-ascending, so the latest are cut and counted in `*_omitted`); `*_next_from` is the first left-out entry's `released_at`, and a continuation call passes it as `from` — a cut can land inside one day (a superdrop), so entries already listed on that date appear again rather than the rest of that day being skipped. Both absent when nothing was cut |
| `get_holdings` | read-only | `card_ids: string[]` (1–100), `list?: "collection" \| "wishlist"`, `handle?` (≤ 25) | `{ handle?, holdings: [{ card_id, collection?: { quantity, foil_quantity }, wishlist?: { quantity, foil_quantity } }] }` — deduplicated, in input order; unheld or unknown ids read as zeros. Without `handle` both of the user's lists unless `list` narrows (a list not read is absent); with `handle` one public list per call (`list`, default collection) through `public_list_owner` — the `POST /api/u/{handle}[/wishlist]/{game}/owned` overlays' cores, an unknown handle and a private list the list's one not-found |
| `add_cards` | not read-only, not destructive, not idempotent | `list?: "collection" \| "wishlist"` (default collection), `items: [{ card_id (1–200), quantity?: 1–100 (default 1), foil?: bool }]` (1–50), `preview?` | `{ list, items: [{ card_id, card: CardSummary \| null, quantity, foil_quantity, error? }], preview? }` — the **resulting** absolute counts; an unknown `card_id` is that item's `error` (counts `null`) and the others still apply |
| `remove_cards` | not read-only, destructive, not idempotent | same as `add_cards` | same; a count saturates at zero and a card with both counts zero leaves the list |
| `change_card_printings` | not read-only, **destructive**, not idempotent | `list?: "collection" \| "wishlist"` (default collection), `items: [{ card_id (1–200), new_card_id (1–200), foil?: bool (default false), quantity?: 1–100 }]` (1–50), `preview?` | `{ list, items: [{ card_id, new_card_id, foil, from: CardSummary \| null, to: CardSummary \| null, moved, from_counts: { quantity, foil_quantity } \| null, to_counts: { … } \| null, error? }], preview? }` — each item moves `quantity` copies (omitted = every copy) of one finish (the foil count when `foil`, etched included; else the regular one) from `card_id` to `new_card_id` through `move_card_holding`: one transaction, both rows locked by writes first in card-id order, exactly the copies removed added (merging into a held row), a both-zero source row deleted. Refused on its item, nothing written for it: a different card ("replacement must be another printing of the same card"), the same printing, nothing held in that finish (`404` message), more than held ("only N regular copies … are held" — never saturated), a target over the per-card maximum, an unknown id (`from` / `to` `null`). Items apply in order (A→B then B→C works); `moved` / both counts `null` on a failed item. Ends with `tools::CARD_CONFIRMATION` (preview first); the description also asks to show both printings |

All `openWorldHint: false`. Quantities are deltas applied through the holdings `adjust`
core (atomic, saturating, both-zero deletes the row, analytics caches bumped — never on a
preview);
`change_card_printings` moves copies through the move core built on the same engine (atomic per
item, refusing rather than saturating, the same cache bump). An input over
a cap rejects the whole call and writes nothing.

**Precons, sealed products and decks.** Twelve more tools: `search_precons`, `get_precon`,
`search_products`, `get_product`, `list_decks`, `get_deck`, `create_deck`, `update_deck`,
`delete_deck`, `add_deck_cards`, `remove_deck_cards`, `move_deck_cards` (the folder, section,
printing, analysis, add-to-collection and sealed-product holding tools follow — below). They share a compact card shape, `CardLine` — a card
inside a decklist or a product list, cheaper than `CardSummary` (no image or page link; the
descriptions say `id` is the `card_id` the other tools take and that `search_cards` /
`list_printings` give a card's links):

```json
{ "id": "…external card id…", "name": "Sol Ring", "set_code": "cmr", "collector_number": "472",
  "type_line": "Artifact", "mana_cost": "{1}", "usd": "1.25", "usd_foil": null }
```

Page links are absolute and segment-encoded like `CardSummary.url`: a deck
`{PUBLIC_SITE_URL}/decks/{game}/{deck_id}`, a precon `{PUBLIC_SITE_URL}/decks/{game}/precons/{slug}`,
a sealed product `{PUBLIC_SITE_URL}/sealed/{game}/{product_id}` (our page, never the
provider's `ProductResponse.url`).

`PreconSummary = { slug, name, set_code, set_name, deck_type, released_at, color_identity,
card_count, sideboard_count, price_usd, face_card, url }` (`face_card` = the name of the
browse tile's face card — the commander when the deck has one, else the first card upstream
lists, so for a Jumpstart or starter deck it is not a commander — or `null`; `get_precon`'s
`board: "commander"` rows say what the command zone holds). `ProductSummary = { id, name,
set_code, set_name, product_type, released_at, usd, url }` (`usd` = the product's market
price). `DeckSummary = { deck_id, name, format, description, card_count, color_identity,
commanders: string[], value_usd, is_public, updated_at, url, folder_id }` (`folder_id` =
the folder the deck is filed under, a `list_deck_folders` id, or `null`) — the `deck_header` shaping:
`description` whole (≤ 4000 characters) in every tool but the deck listings — `list_decks`,
`get_public_profile` and `find_decks_with_card`, which cut it to 200 characters (with `…`,
one helper: `DeckSummary::listed`) — `update_deck` replaces a description whole, so an edit starts
from `get_deck`'s text (its description says so),
`card_count` / `value_usd` over the deck proper (maybeboard excluded), `commanders` the
command zone's card names (at most four; empty when the format has no command zone),
`updated_at` RFC 3339.

Input rules common to these tools: every string length counts characters **after
trimming**, and a blank optional string counts as absent (except in `update_deck`, where an
empty `format` / `description` clears that field and a blank `name` is refused); every cap is re-checked in the
tool (a schema annotation is documentation, not enforcement) and refuses the whole call as
`isError`; `deck_id` is an integer in `1..=2147483647` (else `isError` "deck_id must be a
positive integer"; a non-integer is `-32602`). `SectionSummary = { name, position,
is_maybeboard, card_count }` — every section of the deck in display order (by `position`,
lowest first; ties keep creation order), empty ones included, `card_count` = copies
(regular + foil).

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `search_precons` | read-only | all optional: `query?` (≤ 200 chars; every word must be in the deck's name), `set?` (set code, ≤ 20), `type?` (deck type exactly as returned, e.g. `"Commander Deck"`, ≤ 100), `sort?: "released" \| "name" \| "price"` (default `released`, newest first), `limit?: 1–25` (default 10), `page?: 1–1000` (default 1) | `{ precons: PreconSummary[], page, total, has_more }` — that page of the precon browse (`precon_page`, the one `filtered_query`); no filter = the newest precons |
| `get_precon` | read-only | `slug` (1–200 chars) | the `PreconSummary` fields + `format` + `cards: [{ ...CardLine, board: "commander" \| "main" \| "side", quantity, foil }]` (at most 500, `truncated`) + `product: { id, name, usd, url } \| null` (the sealed product it ships in). A row is a **single finish** — `foil: true` means that many foil copies, and one printing can appear twice. The description says to pass `slug` as `from_precon` to `create_deck`, or the card ids to `add_cards` / `add_deck_cards`. Unknown slug = `isError` |
| `get_buildable_precons` | read-only | all optional: `query?` (≤ 200), `set?` (≤ 20), `type?` (≤ 100; `deck_type` accepted as an alias), `sort?: "share" \| "cost"` (default `share`), `limit?: 1–25` (default 10), `page?: 1–1000` | `{ sort, precons: [{ ...PreconSummary, total, owned, missing_count, missing_cards, nonbasic_total, nonbasic_owned, nonbasic_missing_count, share, missing_cheapest_usd, missing_unpriced_cards }], page, total, has_more }` — `collection::buildable_precons_body` (the REST ranking's **cached body**, decoded): the same filters, order, counts and money rules as `GET /api/collection/{game}/buildable/precons` (copies of the deck proper, owned by identity capped per card, `share` over the non-basic cards, `missing_cheapest_usd` `null` — never free — and a floor while `missing_unpriced_cards` > 0; the user's own decks not subtracted). Charges **Analytics** after the argument checks ("… comparing the collection with precons … so nothing was read …") |
| `search_products` | read-only | all optional: `query?` (≤ 200 chars; every word must be in the product's name), `set?` (set code, ≤ 20), `type?` (product type exactly as returned, e.g. `"collector_display"`, ≤ 100), `sort?: "name" \| "price" \| "released"` (default `name`), `dir?: "asc" \| "desc"` (default the sort's natural one: name A–Z, priciest / newest first), `limit?: 1–25` (default 10), `page?: 1–1000` (default 1) | `{ products: ProductSummary[], page, total, has_more }` — that page of the sealed list (`product_page`, the REST `sort` / `dir` passed through) |
| `get_product` | read-only | `product_id` (1–200 chars), `section?: "contains" \| "exclusive" \| "booster" \| "variable"` (default `contains` — unless `component` is given), `component?` (a `component` value from `sections`, ≤ 200; alone it pages the **whole** component — every certainty, as REST's `?component=` — and with `section` just that section of it), `query?` (≤ 1000, `MAX_SEARCH_SYNTAX_CHARS`; the card search grammar — REST's `q`, passed to the section list too, so the manifest's counts and the page describe the matching cards), `sort?: "name" \| "number" \| "rarity" \| "cmc" \| "price" \| "released" \| "edhrec"` (default the product's own order; within each section), `dir?: "asc" \| "desc"` (only with `sort`), `page?: 1–10000` (default 1; `MAX_CARD_PAGE`) | `{ product: ProductSummary, components: [{ kind, name, quantity, product_id?, card_id? }], precons: [{ slug, name, card_count }], sections: [{ key, distinct_cards, component, inherited }], cards: { section, component, query, page, distinct_cards, has_more, items: [{ ...CardLine, membership, foil_only, exclusive }] }, note }` (`cards.distinct_cards` = the paged section's or component's distinct matching cards) (`cards.section` is `null` for a whole component; each item's `membership` — `contains` / `booster` / `variable` — says how certain it is) — the composition (`ProductComponent`; `quantity` counts pieces; `product_id` / `card_id` omitted when the piece links to none), the precons that ship in it (`precons_shipped_in`), the card-section manifest (`distinct_cards` = the section's count of **distinct** cards) and one page of 100 cards (`CARD_PAGE_SIZE`) from the chosen section or component; `foil_only` = the card appears in the product only as a foil, `exclusive` = a booster pull no other booster family of the set can open. `note` is a static string: only `contains` cards are guaranteed in every copy; `exclusive` / `booster` cards are the pool its boosters can open and `variable` cards may be included — not contents; card sections list each distinct card once with no quantities, and a deck product's exact counts come from `get_precon`. No field is "the number of cards in the product" (a section's count is `distinct_cards`). Unknown product = `isError`; an unknown section value = `-32602` (it does not deserialise) |
| `list_decks` | read-only | `query?` (≤ 200 chars; every whitespace-separated word must be in the deck's name, case-insensitive — the precon/product search rule, `every_word_matches`; over 32 words is `isError`), `handle?` (another player's public handle — see **Public reads by `handle`** below), `folder_id?` (the user's own decks filed in that folder; a folder that is not the caller's, another game's or unknown = the folder tools' "folder not found"; with `handle` refused — folders are private), `limit?: 1–100` (default 100), `page?: 1–1000` (default 1) | `{ decks: (DeckSummary \| InPlayDeck)[], page, total, has_more }` (`InPlayDeck` — a deck in play against the caller's assistant: `{ deck_id, name, format, is_public, updated_at, url, folder_id, in_play: true, room_code }`, no counts, colours, commanders, value or description) — the caller's decks for the game, most recently updated first (`user_decks`, the name filter applied in its query; the folder filter and the page cut in memory over its whole answer — at most 1000 decks a game, so no new SQL), `total` exact (the query and folder applied); each `description` cut to 200 characters (`DeckSummary::listed`). With `handle`: that player's **public** decks (`public_decks_for`, the `GET /api/u/{handle}/decks` core — across games, so narrowed to `game` and to `query`'s words in memory, case-insensitive), paged the same way; `url` = the public deck page, `folder_id` always `null`. No public deck (or an unknown handle) = `isError` "no public decks found for '{handle}' (…)"; public decks only in another game list `[]` |
| `get_deck` | read-only | `deck_id`, `section?` (a section name, ≤ 100, exact then case-insensitive; restricts `cards` to it), `handle?` (with it, `deck_id` is that player's public deck) | `{ deck: DeckSummary, sections: SectionSummary[], cards: [{ ...CardLine, section, quantity, foil_quantity }], truncated, maybeboard: { card_count, value_usd }, legality: { format, legal, issues: [{ name, status, quantity }], violations: [{ rule, severity, message }], unknown_count } \| null }` — `deck.card_count` / `value_usd` come from the deck detail's summary; `cards` by card name, at most 500 (`MAX_LIST_CARDS`; more sets `truncated`); `legality` is the `/legality` read's verdict without per-printing statuses: `format` is the format's **label** (e.g. `"Commander"`), `legal` = no card issue and no error-severity violation, `status` one of `banned` / `not_legal` / `commander_only` / `off_colour` / `over_limit` / `restricted` (most severe first), `violations` the `DeckRuleViolation` rows as REST sends them, `unknown_count` cards with no legality data; `null` when the deck's format is not legality-tracked (or unset) — built by the same projection as `get_deck_analysis`' `legality` kind (`deck_analysis::legality_summary`). An unknown `section` is `isError` "this deck has no section named 'X'; its sections are: …". With `handle`: the deck through `public_handle::public_deck` (`load_public_deck`, the public read's gate) held to the call's `game` — a private, unknown or other-game deck and an unknown handle are all `"deck not found"`; `url` is the public page, `folder_id` `null` |
| `create_deck` | not read-only, not destructive, not idempotent | `name?` (1–200; required unless `from_precon` or `from_opening` — "name is required unless from_precon or from_opening is given"), `from_opening?` (`{ product_id (1–200), seed (0–4294967295, required), copies? (1–36, default 1) }` — the REST `from-opening` save through `decks::deck_from_opening_for`: the pool in a `Pool` maybeboard beside an empty `Mainboard`, format-less, loose; at most one of `from_precon` / `from_opening` — both is `isError`, nothing written; a non-blank `format`/`description` or a `folder_id` with it is refused whole; charged to the **Import** class in-tool (`rate::OPENING_DECK`) after the shape checks, before any read; the output adds `opening` — the REST `DeckOpeningSummary`, `note` + `caveats` included), `format?` (≤ 50), `description?` (≤ 4000), `from_precon?` (a precon slug, ≤ 200), `cards?` (0–100 items, the `add_deck_cards` item shape), `folder_id?` (a `list_deck_folders` id; files the new deck there — not one of the caller's folders = `isError` "folder not found", nothing written; with `from_precon` refused whole: a precon copy starts in no folder, file it with `move_deck_to_folder`) | `{ deck: DeckSummary, sections: SectionSummary[], items? }` — `items` (per-item results as `add_deck_cards`) only when `cards` is non-empty; no `created_sections`. Without `from_precon`: a new deck with the default sections (`create_deck_for`). With it: a copy of the precon (`copy_precon_into_decks` — only the boards' sections, no empty defaults; `name` overrides the precon's name) — a **non-blank** `format` or `description` alongside `from_precon` is refused whole ("format and description cannot be given with from_precon: the copy takes the precon's format and description; change them afterwards with update_deck"), nothing written; a blank one counts as absent. `cards` are validated against the caps **before** the deck is created, then applied exactly as `add_deck_cards` — so the deck exists before they are: a later failure leaves the deck in place (none of `cards` written — their write is one transaction) and the call's `isError` message says so, naming the deck and its `deck_id` and telling the assistant to use `add_deck_cards` on it rather than call `create_deck` again (`deck_write::cards_not_added`). The echoed `description` is the whole stored text |
| `update_deck` | not read-only, **destructive** (it overwrites or clears stored values), not idempotent | `deck_id`, `name?` (1–200), `format?` (≤ 50), `description?` (≤ 4000) — at least one ("give at least one of name, format or description") | the `DeckSummary` at the top level (not wrapped), as stored — the description whole. An absent field is unchanged (the tool fills it from the loaded row; `update_deck_meta` replaces all three); an empty string clears `format` / `description`; a blank `name` is refused ("name must not be blank") |
| `delete_deck` | not read-only, **destructive**, not idempotent | `deck_id` | `{ deleted: { deck_id, name, card_count } }` (counted before the delete). Deletes the deck with all its sections and cards — cannot be undone; the description requires showing the deck's name and card count and an explicit confirmation naming that deck |
| `add_deck_cards` | not read-only, not destructive, not idempotent | `deck_id`, `items: [{ card_id (1–200 chars), quantity?: 1–100 (default 1), foil?: bool, section? (name, ≤ 100) }]` (1–100), `preview?` | `{ deck: { deck_id, name, card_count, url }, created_sections: string[], items: [{ card_id, card: CardLine \| null, section, quantity, foil_quantity, error? }], auto_snapshot?, preview? }` — `card_count` after the change (maybeboard excluded); `quantity` / `foil_quantity` are the card's resulting **absolute** counts in that section; on a failed item `section` / `quantity` / `foil_quantity` are `null` and `error` says why (`card` is `null` only for an unknown `card_id`). Target section: the named one, else the card's type section (`preset_section`), else `Mainboard`; a section the deck lacks (case-insensitive) is created and listed in `created_sections` |
| `remove_deck_cards` | not read-only, **destructive**, not idempotent | same as `add_deck_cards` | same (`created_sections` always `[]`). Target: the named section (unknown = that item's `error`, "this deck has no section named 'X'; its sections are: …"), else the single section holding that exact printing (none = "this card is not in this deck"; several = "this card is in several sections (A, B); name one in `section`"). A count saturates at zero; both zero removes the row; removing from a section that does not hold the printing writes nothing and reports 0/0 |
| `move_deck_cards` | not read-only, not destructive, not idempotent | `deck_id`, `items: [{ card_id (1–200 chars), to_section (name, 1–100), from_section? (name, ≤ 100) }]` (1–100), `preview?` | the `add_deck_cards` shape, counts = the resulting counts in `to_section`. Moves the printing's whole row (regular + foil) and merges it into a row already there (the REST move, `move_deck_card_between_on`, **one transaction per item** — not one for the call); items apply **in order**, each source resolved against the deck as the call's earlier items leave it (a dry run over the deck's sections and holders before any write, then again at apply time against a holder map updated after each successful move), so one printing can be moved twice in a call; a named `from_section` must exist (else "this deck has no section named 'X'; …") **and** hold the printing (else "this card is not in the section 'X'"); omitted = the single section holding it (the same per-item errors as remove, naming `from_section`); a missing `to_section` is created — only for an item whose dry-run source resolved, so a failed item never leaves an empty section (only a concurrent edit or a failure inside the move core can) — and listed in `created_sections`; a core failure on one item (`"card not in that section"`) is that item's `error` and the other items still apply |

Every deck tool loads the deck first: a deck that is not the caller's, another game's or
unknown is `isError` `"deck not found"`, the same for all three. Sections are addressed by
**name** (exact, then ASCII-case-insensitive when that finds exactly one; several
case-insensitive matches and no exact one — a pair REST's exact-name uniqueness allows — is
the item's or call's `isError` "'X' is ambiguous: this deck has sections named 'A', 'B' (they
differ only in case); give the exact name", and an add/move never creates a third variant);
the descriptions say the command zone is the
section named `Commander` (where the deck's commander, colours and legality are read),
`Sideboard` the sideboard, and `Maybeboard` sits outside the deck. Quantities are signed
**deltas**, never totals: `add_deck_cards` / `remove_deck_cards` apply every surviving item
in **one** `adjust_deck_cards` transaction, items naming the same card and section compose,
and a result over the per-row maximum fails the whole call with its message (no card
written). The calls are **not** atomic as a whole: missing target sections are created
(through `create_section_on`, each its own write) **before** the card write, and
`create_deck` creates the deck before its `cards` are applied, so a later failure leaves
the created sections / the deck in place and reports the error. An unknown `card_id`
("unknown card_id 'X'; use an id returned by search_cards") is that item's `error` and the
other items still apply; an input over a cap rejects the whole call. `create_deck`,
`update_deck` and `delete_deck`'s descriptions end with the shared confirmation rule
(`tools::DECK_CONFIRMATION`: show name, set, collector number, quantity, foil or not, section
and which deck, and get explicit confirmation); the three card tools' (and
`change_deck_card_printings`') with `tools::deck_cards::DECK_CARDS_CONFIRMATION` — the same
fields, after a `preview: true` call whose counts and sections are what is shown. The read-only refusal and the General
rate-limit bucket apply to these exactly as to the eight above, and they are all
`openWorldHint: false` (every write tool `idempotentHint: false`, through the one
`tools::write` annotation helper).

**Deck folders, sections, printings, analysis, add-to-collection and sealed-product
holdings.** Sixteen more tools (four read, twelve write), under the
same input rules, the same `"deck not found"` for a deck that is not the caller's (every
`deck_id` tool runs `load_deck` first) and the same read-only refusal. A folder is addressed
by `folder_id`, an integer in `1..=2147483647` (else `isError` "folder_id must be a positive
integer"); one that is not the caller's, another game's or unknown is `isError`
`"folder not found"`. `FolderSummary = { folder_id, name, deck_count }` (`deck_count` = decks
filed under it). The section tools answer `{ deck: { deck_id, name, card_count, url },
section?, deleted?, sections: SectionSummary[] }` — `section` the section created or
updated, as stored; `deleted` only from `delete_deck_section`; `sections` every section of
the deck after the change, in order; `auto_snapshot?` and, from `delete_deck_section`,
`preview?` (above). Each folder write tool's description ends with
`tools::FOLDER_CONFIRMATION`, `create_deck_section` / `update_deck_section` /
`reorder_deck_sections`' with `tools::SECTION_CONFIRMATION`, `delete_deck_section`'s with
`tools::deck_section_write::SECTION_DELETE_CONFIRMATION` (preview first; which deck and section,
and where its cards go — `deleted.moved_to`, `deleted.card_count`),
`change_deck_card_printings`' with `tools::deck_cards::DECK_CARDS_CONFIRMATION`, `add_products` /
`remove_products`' with `tools::PRODUCT_CONFIRMATION` (preview first), `snapshot_deck` /
`delete_deck_snapshot`'s with `tools::deck_snapshots::SNAPSHOT_CONFIRMATION` (which deck and
which snapshot and what the call does; a snapshot shown as a deck edit's first step is confirmed
with that edit), `restore_deck_snapshot`'s with `tools::deck_snapshots::RESTORE_CONFIRMATION`
(preview first; which deck and snapshot, and what the deck will gain and lose —
`compare_decks`, the preview's `restored_cards` and `skipped`), and `add_deck_to_collection`'s
with `tools::COLLECTION_ADD_CONFIRMATION` (preview first; which deck or precon, how many cards
and copies, and that calling it again adds them again). A snapshot is addressed by `snapshot_id`, an integer in
`1..=2147483647` (else `isError` "snapshot_id must be a positive integer"); one that is not that
deck's (even another of the caller's decks) or unknown is `isError` `"snapshot not found"`. The
snapshot tools are the General class like their REST twins — nothing is charged in-tool.

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `list_deck_snapshots` | read-only | `deck_id` | `{ deck: { deck_id, name, url }, snapshots: SnapshotSummary[] (newest first), max_manual: 25, max_auto: 5, max_assistant: 5 }`; `SnapshotSummary = { snapshot_id, label \| null, origin: "manual" \| "auto" \| "assistant", card_count (deck proper then), created_at }` (`list_deck_snapshots`, after `load_deck`) |
| `snapshot_deck` | not read-only, not destructive, not idempotent | `deck_id`, `label?` (≤ 100; blank = none) | `{ deck: { deck_id, name, url }, snapshot: SnapshotSummary }` (`take_deck_snapshot`; the 26th manual snapshot is the core's `422` message as `isError` — "a deck can keep at most 25 snapshots — delete one first"). The deck is not changed. Its description says to take one before a multi-step deck edit; `SNAPSHOT_CONFIRMATION` lets that snapshot be confirmed together with the edit it precedes |
| `restore_deck_snapshot` | not read-only, **destructive**, not idempotent | `deck_id`, `snapshot_id`, `preview?` | `{ deck: DeckSummary, restored: SnapshotSummary, undo_snapshot?: SnapshotSummary, restored_cards, skipped: DeckSnapshotMissingCard[], preview? }` (`restore_deck_snapshot_on`: one transaction, an automatic snapshot of the current state first — restoring `undo_snapshot` undoes the restore — then the sections and cards replaced; the header — name, format, description, folder, sharing — never changes; cards no longer in the catalog are skipped by name). A preview runs the whole restore — undo snapshot and its prune included — and rolls it back, so it omits `undo_snapshot` and leaves no snapshot added or pruned |
| `delete_deck_snapshot` | not read-only, **destructive**, not idempotent | `deck_id`, `snapshot_id` | `{ deck: { deck_id, name, url }, deleted: SnapshotSummary }` (read before the delete, `delete_deck_snapshot`). The deck is not changed |
| `list_deck_folders` | read-only | — | `{ folders: FolderSummary[] }`, alphabetical by name (`list_folders_for`) |
| `create_deck_folder` | not read-only, not destructive, not idempotent | `name` (1–100, unique among the user's folders for the game) | the new `FolderSummary` at the top level (`create_folder_for`: a blank name or the per-game folder cap is the core's `422` message, a taken name its `409` message — each as `isError`) |
| `rename_deck_folder` | not read-only, **destructive**, not idempotent | `folder_id`, `name` (1–100, unique) | the `FolderSummary` as stored (`rename_folder_for`; the folder is checked before the name). Its decks stay in it |
| `delete_deck_folder` | not read-only, **destructive**, not idempotent | `folder_id` | `{ deleted: { folder_id, name, decks_unfiled } }` (read before the delete). The folder's decks are **kept**, never deleted — they become unfiled (`delete_folder_for`, the FK's `ON DELETE SET NULL`) |
| `move_deck_to_folder` | not read-only, not destructive, not idempotent | `deck_id`, `folder_id?` (omitted = take the deck out of its folder) | the `DeckSummary` at the top level, with its new `folder_id` (`set_deck_folder`, after `load_deck` — so someone else's deck is `"deck not found"` whatever the folder). Cards untouched |
| `create_deck_section` | not read-only, not destructive, not idempotent | `deck_id`, `name` (1–100, not one the deck has **ignoring case** — else `isError` "a section named \"Lands\" already exists (section names are compared ignoring case), so nothing was changed; …", stricter than REST's exact-name 409), `is_maybeboard?` (omitted = `true` only for a maybeboard name — "Maybeboard", "Maybe board", "Considering" — the import rule; given, it wins over the name) | the section answer, `section` = the new one, appended last (`create_section_in`: the REST create's per-deck cap, as `isError`). The description says a name makes the command zone / sideboard but never a maybeboard |
| `update_deck_section` | not read-only, **destructive**, not idempotent | `deck_id`, `section` (name, 1–100, exact then case-insensitive), at least one of `new_name?` (1–100; not another section's name ignoring case — the `create_deck_section` message; the section's own name in another case is fine), `is_maybeboard?`, `position?` (0–10000) — else `isError` "give at least one of new_name, is_maybeboard or position" | the section answer, `section` = the updated one (`update_section_in`). A rename never changes `is_maybeboard` (the description says to set it explicitly when renaming to or from a maybeboard name). `position` moves only this section (no other is renumbered); flipping `is_maybeboard` moves the whole section in or out of the deck without touching its cards. An unknown `section` = `isError` naming the deck's sections. Never creates a section |
| `delete_deck_section` | not read-only, **destructive**, not idempotent | `deck_id`, `section` (name, 1–100), `preview?` | the section answer with `deleted: { name, card_count, moved_to }` — `card_count` = the copies (regular + foil) it held, `moved_to` = the section they were re-filed into: the deck's first remaining section in display order (lowest `position`, ties lowest id), whatever its name or maybeboard flag, merged with copies of the same printing already there (`delete_section_on`'s own rule, one transaction). The deck's last section cannot be deleted (the core's `409` message, as `isError`). Never creates a section |
| `reorder_deck_sections` | not read-only, not destructive, not idempotent | `deck_id`, `sections: string[]` (1–200 names, each 1–100) | the section answer in the new order, positions `0, 1, 2, …` (`reorder_sections_in`, one transaction). The list must name **every** section of the deck exactly once (case-insensitive): an unknown, ambiguous, repeated or missing name is `isError` ("sections must name each of this deck's sections exactly once (no section named 'X'; ambiguous — several sections match ignoring case, give the exact name: 'W'; named more than once: 'Y'; missing: 'Z'), so nothing was changed; its sections are: …") and nothing is written |
| `change_deck_card_printings` | not read-only, **destructive**, not idempotent | `deck_id`, `items: [{ card_id (1–200), new_card_id (1–200), section? (name, ≤ 100) }]` (1–100), `preview?` | `{ deck: { deck_id, name, card_count, url }, items: [{ card_id, new_card_id, from: CardLine \| null, to: CardLine \| null, section, quantity, foil_quantity, error? }], auto_snapshot?, preview? }` — `quantity` / `foil_quantity` = the new printing's resulting counts in `section` (merged with any copies already there); `section` and both counts `null` on a failed item, `from` / `to` `null` for an unknown id. Per item through `change_deck_card_printing_on`, **each its own transaction** (`touch_deck` first): `new_card_id` must be the same card (same `oracle_id`, or the same name when neither has one — else that item's `error`, the core's `422` message), both counts are kept, and a row of `new_card_id` the section already holds is merged into (counts summed). Source section: the named one, which must exist **and** hold `card_id` ("this card is not in the section 'X'"), else the single section holding it (none / several = that item's error, as `remove_deck_cards`); items apply in order against a holder map updated after each swap, so a printing swapped in can be swapped again. Unknown ids: "unknown card_id …" / "unknown new_card_id 'X'; use an id returned by list_printings". A failed item never stops the others. Never creates a section |
| `get_deck_analysis` | read-only | exactly one **source**: `deck_id` (one of the caller's decks), `deck_id` + `handle` (that player's public deck) or `precon` (a slug from `search_precons`, ≤ 200); a blank `handle` / `precon` counts as absent; none, or `precon` beside `deck_id` / `handle`, is `isError` "give exactly one source: deck_id (one of the user's decks), deck_id with handle (that user's public deck) or precon (…)", `handle` alone "handle names whose public deck to analyse: give that deck's deck_id with it". `kind: "stats" \| "odds" \| "legality" \| "mana" \| "roles" \| "bracket" \| "tokens" \| "combos" \| "pricing" \| "suggestions" \| "goldfish"` — an own deck every kind, a public deck every kind but `suggestions`, a precon every kind but `pricing` and `suggestions` (exactly the kinds each REST surface serves); an unsupported kind is `isError` naming why and the source's kinds. `stats` only: `card?` (an exact card name, ≤ 200; default the library's most-copied card); `stats` and `odds`: `cards_seen?` (1–30, default 7, also clamped to the library); `odds` only, and required there: `conditions: [{ group: "cards" \| "lands" \| "role" \| "section", names? (cards: 1–20 names, each a full card name or either half of a `//` name, as REST matches them), role? (role: `ramp` … `protection`), section? (section: a name, as `sections`), min? (0–8, default 1), max? (min–8; never on a role) }]` (1–4) — the REST grammar's conditions as JSON, validated by the core's own `validate_conditions` before the charge (a field for another group, a missing `role`/`section`, an unknown role, a bound out of range = `isError`; `conditions` with any other kind = `isError` "`conditions` applies only to kind \"odds\""), e.g. `[{ "group": "lands", "min": 2 }, { "group": "role", "role": "ramp" }]`; `goldfish` only: `seed?` (0–4294967295; omitted = random), `mulligans?` (0–6, default 0), `bottom?` (card ids from the dealt opening hand, at most one per mulligan — more is `isError` before the charge; each ≤ 200, no comma; one not in the hand is the core's `422`), `draws?` (0–100, default 0; REST allows 500), `opening?` (0–40, default 7); `stats`, `odds` and `goldfish`: `sections?` (≤ 200 section **names**, each ≤ 100, resolved exact then case-insensitive — a precon's are `Command zone`, `Deck`, `Sideboard`; omitted or empty = the default library; an unknown or ambiguous name is `isError` "sections: no section named 'X'; this deck's sections are: …", checked after the deck is proven readable, so another user's deck stays "deck not found") — sent to the core as REST's `?sections=` ids; `pricing` only: `page?` (1–10000, default 1). A kind-specific input with another kind is `isError` ("`seed`, `mulligans`, `bottom`, `draws` and `opening` apply only to kind \"goldfish\", not \"mana\""). All of these checks but the section names run before the rate charge | `{ deck_id?, handle?, precon?, kind, <kind>: … }` — `deck_id` for an own deck, `deck_id` + `handle` for a public one, `precon` (the slug) for a precon; absent keys omitted. Through the REST read's core for that source — own: `owned_deck_<kind>` (`/api/decks/{game}/{deck_id}/<kind>`, each `load_deck`s first); precon: `precon_<kind>_for` (`/api/games/{game}/precons/{slug}/<kind>`); public: `load_public_deck`, then `public_deck_<kind>_for` (`/api/u/{handle}/decks/{deck_id}/<kind>`) — all over the same `analyse_*` functions, compactly projected (below). Not found: own and public are the one `"deck not found"` (another user's, another game's, unknown, private, an unknown handle); a precon "preconstructed deck not found". Charges the per-user **Analytics** class first, for **every** source (after the argument checks, before any DB read): over 30 a minute — shared with the REST analysis reads — is `isError` "rate limited: deck analysis is limited to 30 calls a minute, shared with the deck analysis in the TCGLense app, so nothing was computed; wait N seconds before calling get_deck_analysis again (other tools are unaffected)" (`tools/rate.rs`, the figure read off the class's quota); a charged call that then fails (an unknown deck) has spent its unit, as on REST. A core's own error (e.g. the goldfish's oversized-library `422`) is `isError` with its message |
| `add_deck_to_collection` | not read-only, not destructive, not idempotent | exactly one of `deck_id` (one of the caller's decks; with `handle?`, that player's public deck) or `precon` (a precon slug, 1–200; a blank one counts as absent) — both or neither, or `handle` without `deck_id`, = `isError` "give exactly one of deck_id … or precon …"; `preview?` | `{ source: { kind: "deck", deck_id, name, card_count, url } \| { kind: "public_deck", deck_id, name, handle, card_count, url } \| { kind: "precon", slug, name, url }, added_to_collection: { distinct_cards, regular_copies, foil_copies, total_copies, skipped_cards }, preview? }` — every card of the deck proper plus its sideboard (maybeboards skipped; `decks::add_deck_cards_to_collection_with` after `load_deck`, or for a public deck after `public_handle::public_deck` — the REST public route's `load_public_deck`, held to `game`) or of every board of the precon (`precons::add_precon_cards_to_collection_with`) merged into the **caller's card collection** (never the owner's) through `collection_import::merge_holdings`: **additive and not idempotent** (a second call adds everything again); the wish list and the deck are untouched; `skipped_cards` = distinct cards no longer in the catalog. Charges the per-user **Import** class first (after the argument checks, before any DB read): over 10 a minute — shared with the REST imports and add-to-collection routes — is `isError` in the same shape as `get_deck_analysis`' ("rate limited: adding a deck to the collection is limited to 10 calls a minute, shared with imports in the TCGLense app, so nothing was added; wait N seconds …"). The cores' errors as `isError`: `"deck not found"`, "preconstructed deck not found", the `422`s (nothing to add; a deck over the importer's row cap) |
| `get_product_holdings` | read-only | `product_ids: string[]` (1–100, each ≤ 200; sealed product `id`s from `search_products` / `get_product`) | `{ holdings: [{ product_id, collection: { quantity, foil_quantity }, wishlist: { quantity, foil_quantity } }], note }` — deduplicated, in input order; unheld or unknown ids read as zeros (`collection::owned_product_counts` / `wishlist::wanted_product_counts`, the `POST …/products/owned` / `…/products/counts` reads) |
| `list_product_holdings` | read-only | `list?: "collection" \| "wishlist"` (default collection), `handle?` (another player's public handle — see **Public reads by `handle`** below), `query?` (≤ 200; every word in the product's name), `set?` (set code, ≤ 20), `limit?: 1–25` (default 10), `page?: 1–10000` (default 1) | `{ list, products: [{ product: ProductSummary, quantity, foil_quantity }], page, total, has_more, summary: { unique_products, total_products, total_value_usd }, note }` — one page of the list's sealed products, most recently changed first (`owned_products_page` / `wanted_products_page`; `query` is the in-process-only `ProductHoldingListParams.name`), `total` = matches in all; `summary` is the whole list's, unfiltered (`owned_product_summary` / `wanted_product_summary`) — `total_products` = sealed copies, not cards; `total_value_usd` a decimal string or `null`. With `handle`: that player's **public** list, through the public routes' cores (`public_products_for` + `public_product_summary_for`, or the `public_wishlist_*` twins — `GET /api/u/{handle}/{game}/products{,/summary}` / `…/wishlist/{game}/products{,/summary}`), each gated on that list's own visibility flag; a private list and an unknown handle are one `isError` per list ("no public collection found for '{handle}' in {game} (…)" / "no public wish list …") |
| `add_products` | not read-only, not destructive, not idempotent | `list?: "collection" \| "wishlist"` (default collection), `items: [{ product_id (1–200), quantity?: 1–100 (default 1), foil?: bool }]` (1–50), `preview?` | `{ list, items: [{ product_id, product: ProductSummary \| null, quantity, foil_quantity, error? }], note, preview? }` — the **resulting** sealed-copy counts on the list (no "changed" flag, as with `add_cards` / `remove_cards`: the counts are the answer). Per item through `adjust_product_holding` (signed deltas, never a total); an unknown `product_id` is that item's `error` ("unknown product_id 'X'; use an id returned by search_products"; `product` and counts `null`) and the others still apply; a result over the per-row maximum is that item's `error`, nothing written for it |
| `remove_products` | not read-only, **destructive**, not idempotent | same as `add_products` | same; a count saturates at zero, a product with both counts zero leaves the list, and removing an unheld product writes nothing and reads 0/0 |

Every sealed-product holding output carries the static `note`
(`tools::product_holdings::NOTE`): "Counts are sealed copies of each product, never the cards
inside it; holding a product does not hold its cards (get_holdings reads cards)." — and the
two write tools' descriptions say adding a product never adds its cards (that is `add_cards`
with `get_product`'s card ids, or `add_deck_to_collection` for a deck product). A collection
product write bumps the cached collection analytics exactly like the product `PUT`; a
wish-list product write bumps nothing (as the wish-list product `PUT`).

A precon is analysed as published: its rows are single finishes folded into one entry per
printing per board, and every result folds by card, so it reports what the deck "Copy to my
decks" makes would (pinned by test for legality and roles). `get_deck_analysis`' per-kind
shapes keep every caveat the REST DTO carries — a `null` is
unknown or not applicable, never zero or none (except a combo's `mana_needed`,
`prerequisites` and `bracket_tag`, where it means none, as on REST) — and drop presentation-only fields (chart
colours and labels, the bracket ladder, section ids, the roles' per-printing filter map);
cards become `CardLine`s, and every capped list keeps its exact count beside it with a
`truncated` flag (pricing's rows page instead):

- `stats`: `{ deck, library, library_sections, odds, card_found }` — `deck` (the deck
  proper) and `library` (by default minus maybeboards, the command zone and the sideboard;
  `sections` picks others; `library_sections` names the ones used) are each `{ total_copies,
  unique_cards, land_copies, average_mana_value, mana_curve, colors, card_types: [{ key,
  count }] (the curve keyed "0".."6", "7+" — REST's labels, so the open-ended top bucket
  never reads as exactly 7), most_copied: [{ name, copies }] (≤ 20), distinct_names,
  truncated }`; `odds` =
  `{ name, copies, library_size, cards_seen, at_least_one, curve }` (`null` only for an empty
  library); `card_found` `null` when no `card` was asked for, `false` when the odds fell back
  to the most-copied card.
- `mana`: `{ deck_size, table_size, library_size, land_count, colors: [{ color, label, pips,
  hybrid_pips, demand_count, demand, demand_truncated, sources, land_sources,
  nonland_sources, source_count, source_cards (≤ 25), source_cards_truncated,
  sources_needed, shortfall, status, verdict }], unchecked_count, caveats, source }` —
  Karsten's table; while `unchecked_count` is non-zero every source count is a floor.
- `roles`: `{ roles: [{ role, label, description, count, copies, cards (≤ 25), truncated }],
  card_count, unclassified_count }` — every role, held or not; not a partition of the deck.
- `bracket`: `null` unless the deck's format is Commander, else `{ note, format, bracket,
  label, description, reasons, caveats, categories: [{ signal, label, description, count,
  decisive, cards (≤ 25), truncated }], exhibition_possible, rules_as_of, rules_source }` —
  `bracket` is 2, 3, 4 or 5, a floor; `note` (static, `BRACKET_NOTE`) says so.
- `tokens`: `{ tokens: [{ key, name, type_line, card: CardLine | null, sources (≤ 10),
  source_count, sources_truncated }] (≤ 50), total, truncated, unchecked_count }` — which
  tokens, never how many.
- `combos`: `{ available, combos, combo_count, combos_truncated, almost, almost_count,
  almost_truncated, source, source_url }`, each list ≤ 25 of `{ id, url, identity,
  mana_needed, prerequisites, description, produces, templates, popularity, bracket_tag,
  pieces, missing }` (description and prerequisites cut to 400 characters; the combo's `url`
  has the whole text) — `available: false` means no combo data on the server: unknown, not
  "no combos".
- `pricing`: `{ total_usd, cheapest_total_usd, saving_usd, unpriced_count, swappable_count,
  lines: [{ card, section, quantity, foil_quantity, price_usd,
  cheapest: { card, price_usd } | null, saving_usd }] (50 a page, most expensive first),
  line_count, page, has_more }` — `total_usd`
  **is** the deck's value (maybeboard excluded; the figure `get_deck` reports); `section` is
  the section's name; `cheapest` is judged at the row's own finish split. `page` windows the
  core's one stable row order; `line_count`, the totals and `swappable_count` are the whole
  deck's on every page (a page past the end has no rows and `has_more: false`).
- `suggestions`: `{ format_key, format_label, color_identity, commanders: string[],
  candidate_count, scanned_count, cards: [{ ...CardLine, edhrec_rank, owned, roles }], top,
  roles: [{ role, label, in_deck, count, card_ids, truncated }], unclassified_count,
  caveats }` — the cached REST body (`owned_deck_suggestions_body`, the same
  `analytics_cache` key and bytes), parsed through a private mirror of its fields;
  `color_identity` `null` = no colour filter, `[]` = colourless; ranked by EDHREC's global
  popularity, not synergy.
- `goldfish`: `{ seed, mulligans, opening, draws, to_bottom, hand: CardLine[], bottomed:
  CardLine[], library_size, library_total, sections: string[] }` — `seed` echoed, so passing
  it back deals the same hand (the hand is a pure function of `seed`, `mulligans`, `bottom`,
  `draws`, `opening` and `sections`); `hand` is the opening hand minus `bottomed`, then the
  draws; `sections` names the library's sections.
- `legality`: `null` when the format is not one legality is tracked for (a deck with no
  format; a precon whose type states none — a Jumpstart theme, a starter deck) — never
  "illegal"; else `get_deck`'s own `legality` shape and verdict (`{ format, legal, issues,
  violations, unknown_count }`, the `/legality` read without per-printing statuses, uncapped —
  one issue per distinct offending name). A precon is judged against `precon_format` (a
  Commander precon as Commander), a public deck against its own format.

**Card, set and sealed-product detail.** Four more read tools over the public catalog's
cores — no rate class beyond General (their REST routes are per-IP public reads). Every
section-only or kind-only input given without its section / kind is refused, never ignored;
price history always passes a `range`, so the series is the server's downsampled one, capped
at 120 points with the newest kept.

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `get_card` | read-only | `card_id` (≤ 200, from `search_cards` / `list_printings`), `include?: ("rulings" \| "price_history" \| "combos" \| "products" \| "precons" \| "art_tags" \| "oracle_tags")[]` (deduplicated), `range?: "7d" \| "30d" \| "1y" \| "2y" \| "3y" \| "all"` (default `1y`; `price_history` only), `precons_page?: 1–1000` (`precons` only) | `{ card: { id, name, set_code, set_name, collector_number, rarity, lang, released_at, layout, mana_cost, cmc, type_line, oracle_text, power, toughness, loyalty, defense, colors, color_identity, keywords, produced_mana, faces? (multi-faced only), legalities (`null` = no data), prices: { usd, usd_foil, usd_etched, eur, tix }, finishes, artist, flavor_text, frame_effects, border_color, promo_types, reserved, promo, edhrec_rank, drop_name, image_url, url, store_ids: { tcgplayer_id, tcgplayer_etched_id, cardmarket_id, multiverse_ids, mtgo_id, mtgo_foil_id, arena_id }, buy_links: [{ store, region, url, exact_printing }] }, rulings?: [{ source, published_at, comment }], price_history?: { range, points: [{ date, usd, usd_foil, usd_etched }], truncated }, combos?: { available, combos (≤ 25, text cut to 400 characters), total, truncated, source, source_url }, products?: { products: [ProductSummary + { membership, foil_only }] (≤ 50), total, truncated, note }, precons?: { precons: [{ slug, name, set_code, deck_type, released_at, quantity, foil_only, commander, url }] (25 a page), page, total, has_more }, art_tags?: [{ slug, label }], oracle_tags?: [{ slug, label }] }` — `card_detail` (the `GET /cards/{id}` body, the folded foil-★ union included) plus one core per section (`card_ruling_list`, `card_price_history`, `card_combo_list` with `combo_data_available` — `available: false` = no combo data, unknown not "none" — `card_sealed_refs`, `card_precon_page`, `card_art_tag_list`, `card_oracle_tag_list` — both tag lists uncapped, rarest first, `[]` when none; oracle tags key on `oracle_id`, so every printing answers the same). Etched is a price only (the description says the collection tools count it as foil); the provider ids ride as `store_ids` (the detail's own, issue #686 — never on a search row) and `buy_links` mirrors `web/src/lib/buyLinks.ts`' card links for TCGplayer, Card Kingdom, Cardmarket and MTG Mate (`exact_printing: true` = the printing's product page by its TCGplayer / Cardmarket id, else the SPA's name search, `searchName` + `encodeURIComponent`); `keywords` is read off the card row. `products.note` (`PRODUCTS_NOTE`) keeps the sealed wording: only `membership: "contains"` is guaranteed. Unknown card = `isError` "card 'X' not found" |
| `list_sets` | read-only | `query?` (≤ 100; every word a substring of the name, or the exact code, case-insensitive), `set_type?` (≤ 50, exact, case-insensitive), `limit?: 1–100` (default 25), `page?: 1–1000` | `{ sets: [{ code, name, set_type, released_at, card_count, parent_set_code, has_drops, drop_noun, has_subtypes, url }], total, page, has_more, set_types: { <type>: count } }` — `all_sets` (`GET /sets`), newest first, filtered and paged in the tool; `set_types` counts the `query` matches per type |
| `get_set` | read-only | `code` (≤ 20), `drops_page?: 1–1000`, `drop?` (≤ 100, a drop-title filter) | `{ set: <list_sets row>, subtypes: [{ slug, title, card_count }] \| null (null unless `has_subtypes`), drops: { page, total, has_more, drops: [{ slug, title, released_at, card_count, cheapest_prints_usd, cards: [{ id, name, collector_number }] (≤ 30), cards_truncated, url }] } \| null (10 a page; null unless drop-grouped), note }` — `set_detail`, `set_subtype_page`, `set_drop_page`; no card list (`note` and the description point at `search_cards` with `set:<code> unique:prints` — the tool's default would fold a card's variants in the set into one row — whose walk matches `card_count`, and at `set:<code> unique:prints (cn:1 or …)` for collector numbers). `drop` / `drops_page` on a set without drops = `isError`; unknown set = "set 'X' not found" |
| `get_product_analysis` | read-only | `product_id` (≤ 200, from `search_products`), `kind: "price_history" \| "expected_value" \| "open" \| "containers"`, `range?` (`price_history` only, default `1y`), `seed?: 0–4294967295` and `copies?: 1–36` (default 1) (`open` only; seed omitted = random) | `{ product: ProductSummary, kind, <kind>: …, note }`. `price_history`: `{ range, points: [{ date, usd, usd_foil }] (≤ 120), truncated }` (`product_price_history`). `expected_value`: `{ available, reason?, ev_usd_per_copy, packs: [{ set_code, booster_code, name, packs_per_copy, expected_cards_per_pack, ev_usd_per_pack, priced_share, slots: [{ sheet, foil, expected_picks, ev_usd, distinct_cards, priced_share }], top (≤ 10) }], top (≤ 10, per-copy contribution), caveats }` (`product_expected_value`) — REST's `{ data: null }` is `available: false` + `reason` (`NO_EV`), never an error or a zero; the per-pack figures are renamed so none reads as a count of a copy's cards. `open`: `{ seed, copies, packs: [{ set_code, booster_code, name, cards: [{ card_id, name, set_code, collector_number, foil, sheet, price_usd }], value_usd }], value_usd, priced_count, unpriced_count, caveats }` (`product_opening`; the 36-pack / 1200-card bounds refuse before drawing; `seed` echoed). `containers`: `{ containers: [ProductSummary + { quantity }] (≤ 50), total, truncated }` (`product_container_list`). `note` = `PRICE_NOTE` / `EV_NOTE` (an average over many openings, not what a copy holds) / `OPEN_NOTE` (one simulated opening, not a copy's contents) / `CONTAINERS_NOTE` |

**The user's cards: listing and analytics.** Two read tools on the twins' listing, summary and
analytics cores — both take an optional `handle` (see **Public reads by `handle`** below).

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `list_holdings` | read-only | `list?: "collection" \| "wishlist"` (default collection), `handle?`, `query?` (≤ 1000, `MAX_SEARCH_SYNTAX_CHARS`; the listing's search grammar, as `search_cards`' `filter` — REST's `q`; `'!"Name"'` lists the held printings of one card, `otag:ramp id<=bg usd<2` the held ramp in Golgari colours under $2 — a role's slug from `search_oracle_tags`), `set?` (≤ 20), `include_related?: bool` (with `set`, the set's whole group), `sort?: "updated" \| "quantity" \| "name" \| "rarity" \| "released" \| "cmc" \| "price"` (default `updated`), `dir?: "asc" \| "desc"`, `finish?: "any" \| "regular" \| "foil"`, `min_copies?`, `max_copies?` (the copy-count filter — `ListParams` fields, never `q` leaves; a negative or inverted bound is the core's `isError`), `limit?: 1–100` (default 25; REST allows 200), `page?: 1–10000`, `compact?: bool` | `{ list, handle, cards: [{ ...CardLine, url, quantity, foil_quantity }], page, total, has_more, links? }` (`compact: true` drops each row's `url` for the `links` templates and marks an imageless card `no_image: true`) — one page through `collection::owned_list_page` / `wishlist::wanted_list_page` (`resolve_holdings_list` + the twin's query, the core `GET /api/{collection,wishlist}/{game}` and the `/api/u/{handle}` mirrors call), `total` exact. A malformed `query` is the core's `422` message |
| `get_holdings_analysis` | read-only | `kind: "summary" \| "sets" \| "set_drops" \| "set_subtypes" \| "set_missing" \| "product_sets" \| "breakdown" \| "value_history" \| "value_change" \| "movers"`, `list?` (default collection; `set_missing` and the last three are collection only — "the wish list has no value or price analytics", or for `set_missing` "a wish list is what is wanted, so nothing is missing from it"), `handle?` (`summary`, `sets`, `set_drops`, `set_subtypes`, `set_missing`, `product_sets` only), `set?` (≤ 20; optional for `summary`, required for `set_drops` / `set_subtypes` / `set_missing`), `include_related?` (`summary` with `set` only), `bulk_max_cents?: 0–1000000` (`summary`, `sets`, `breakdown` only — REST's cutoff, refused rather than clamped out of range), `page?: 1–1000` (`sets`, `product_sets`, `set_drops`, `set_subtypes`, `set_missing` only), `sort?: "price" \| "number"` (`set_missing` only, default `price`), `range?: "7d" \| "30d" \| "1y" \| "2y" \| "3y" \| "all"` (`value_history` only, default `30d`), `window?: "day" \| "week" \| "month" \| "year" \| "two_year" \| "three_year" \| "all_time"` (`value_change` / `movers` only, default `week`); an input for another kind is `isError` | `{ list, kind, handle, bulk_cutoff_cents?, <kind>: … }` (`bulk_cutoff_cents` — the cutoff applied, through REST's `resolve_bulk_threshold_cents`, default 100 — only for `summary`, `sets`, `breakdown`). `summary`: `{ set, unique_cards, total_copies, total_value_usd, bulk_value_usd }` (`collection::summary` / `wishlist::summary` over `resolve_set_scope`). `sets`: `{ sets: [{ code, name, released_at, set_cards, held_cards, completion_pct, held_copies, held_value_usd, held_bulk_value_usd, has_drops, has_subtypes, missing_cards, missing_value_usd, url }], page, total_sets, has_more }` (`owned_sets` / `wanted_sets`, newest set first, 50 a page; `completion_pct` `null` when the set lists no cards; `missing_cards` / `missing_value_usd` are the collection's `set_missing` totals for that page's sets — `collection::missing_totals_by_set`, three queries per page — always `null` on the wish list, and `null` for a set with no `card_sets` row (metadata not synced yet: the core leaves the code out, as `set_missing` answers that set not-found); `missing_cards` is the enumeration, so it can differ slightly from `set_cards − held_cards`). `set_missing`: `{ set, name, url, set_cards, held_cards, missing_cards, missing_value_usd, unpriced_missing, sort, cards: [CardLine] (≤ 100, no per-row link or image), page, has_more }` (`collection::missing_in_set_page`, a core with no REST route: the set's grid printings — `catalog_cards` — not covered by a held card's `COALESCE(folded_onto_id, id)`, so a held ★ covers its base; `price` = dearest cheapest-finish first, unpriced last, ties in collector order; `missing_value_usd` = one copy of each in its cheapest finish — the lower of `usd` and `usd_foil`, never etched — `null` when none is priced, the unpriced counted in `unpriced_missing`; an unknown set is the core's not-found). `set_drops` / `set_subtypes`: `{ set, groups: [{ slug, title, held_cards, held_copies, cards: [{ id, name, collector_number, quantity, foil_quantity }] (≤ 30), cards_truncated, url? (a drop's place on the set page) }], page, total_groups, has_more }` (`owned_drop_page` / `wanted_drop_page`, `owned_subtype_page` / `wanted_subtype_page` — the `…/sets/{code}/drops` / `…/subtypes` cores, 10 groups a page; only groups holding a card, so `held_cards` is never the drop's catalog size — `get_set` gives that; a set without drops is the core's `404` message). `product_sets`: `{ sets: [{ code, name, unique_products, total_products, total_value_usd, url }], page, total_sets, has_more, note }` (`owned_product_sets` / `wanted_product_sets`, 50 a page; `total_products` counts sealed copies, never cards — the sealed-holdings `note`). `breakdown`: `{ summary, rarity, color, card_type, finish: [{ key, cards, copies, value_usd }], top: [CardLine + { quantity, foil_quantity, value_usd }] (≤ 10), unpriced_cards }`. `value_history`: `{ range, points: [{ date, value_usd, sealed_value_usd }], point_count, truncated }` (the server-downsampled series, oldest first, ≤ 60 points with the newest kept). `value_change`: REST's payload `{ window, cards, sealed, total }`. `movers`: `{ window, as_of, card_gainers, card_losers, sealed_as_of, sealed_gainers, sealed_losers }` (≤ 5 each; one copy's price, never × copies). The last four read the cached REST body (`breakdown_body`, `value_history_body`, `value_change_body`, `movers_body` — the `analytics_cache` bytes, decoded through private mirrors in `holdings_analysis/project.rs`) and charge **Analytics** first ("rate limited: collection and wish-list analytics is limited to 30 calls a minute, …"); `summary`, `sets`, `set_drops`, `set_subtypes`, `set_missing` and `product_sets` are General (as on REST; `set_missing` like `set_drops`) |

**Importing and exporting.** Five tools (`tools/transfer/`): two writes, three reads. Every
import is one-off (no saved source); exports are bounded pages of the REST download's own
rows, so a long list is several calls, each with `next_page` until `truncated` is false.
`import_collection`'s description ends with `tools::transfer::COLLECTION_IMPORT_CONFIRMATION`
(for pasted content a preview first and its counts; for a link, which cannot be previewed, the
link — then the source, the mode and what it does — for replace that every card not in the
import will be removed from the collection, the preview's `removed_cards`), `import_deck`'s with
`DECK_IMPORT_CONFIRMATION` (for pasted content a preview first and the deck it returned — name,
card count, the cards left out; for a link the source and that the deck keeps the provider's
name — and that calling it again creates a second deck). The two imports are
the only tools of the one hundred and eleven marked `openWorldHint: true` (`tools::write_open_world`):
with a `url` the server fetches the deck or collection from the third-party site the user
names; every other tool reads and writes this server's own data only (pinned by the
annotation tests in `mcp/server.rs` and `security_tests/mcp.rs`).

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `import_collection` | not read-only, **destructive** (replace deletes), not idempotent, **open world** | exactly one of `content` (a pasted card list in the `text_list` grammar — `2 Sol Ring (C21) 263`, `*F*` foil — or the whole text of a ManaBox / Mythic Tools / Archidekt / Moxfield collection CSV, sniffed by the pipeline; a blank one counts as absent) or `url` (≤ 500) with its `provider` (≤ 50; required with `url`, refused with `content` — "provider goes with url only"); `mode?: "merge" \| "overwrite" \| "replace"` (default `merge`); `preview?` (with `content` only — with `url` it is `isError`, above). `content` is bounded by the 256 KiB request body | `content` → `{ source: "content", mode, status: "complete", result: { mode, read_as, total_rows, distinct_cards, matched_cards, unmatched_cards, unmatched_sample (≤ 20), unmatched_sample_truncated, regular_copies, foil_copies, removed_cards }, note, preview? }` — `collection::file_import_for` (the `…/import/text` / `…/import/csv` body, run inline; `read_as` = the format it was read as); a preview `file_import_preview_for` (the same checks and pipeline stopped before its plan is applied, its own `note`). `url` → `{ source: "url", mode, status: "queued", job_id, note }` — `collection::start_import_for` (the `POST …/import` body: provider, live-import gate, then the background job). The cores' errors as `isError` — the replace wipe guard (an import matching no card changes nothing), Moxfield link import disabled, ManaBox / Mythic Tools links unsupported, the queue full. Charges **Import** first ("… importing into the collection … so nothing was imported …"); a charged call that the core then refuses has spent its unit |
| `get_import_job` | read-only | `job_id` (from `import_collection`'s link import) | `{ job_id, status: "queued" \| "running" \| "complete" \| "error", progress?: { fetched_rows, total_rows } (running), result? (complete — `import_collection`'s `result`), error? (error), note }` — `collection::import_job_for` (the `GET …/import/jobs/{job_id}` body): owner- and game-scoped, so another user's, an unknown or an expired job (kept 15 minutes after it finishes, in process memory) is the one `isError` "import job not found". General class |
| `export_holdings` | read-only | `list?` (default collection), `format?: "text" \| "names" \| "archidekt" \| "moxfield"` (default `text`; the two CSVs collection only), `filter?` (≤ 1000, `MAX_SEARCH_SYNTAX_CHARS`, the listing's `q`), `set?` (≤ 20), and `list_holdings`' `include_related?`, `sort?`, `dir?`, `finish?`, `min_copies?`, `max_copies?` (the REST export's full `ListParams`, checked by its `sort_spec` / `copy_filter` before the charge) — `text` / `names` only; `limit?: 1–500` (default 200), `page?: 1–10000` | `{ list, format, filename, content, rows, total_rows, page, limit, truncated, next_page, note }` — `text` / `names`: the `…/cards/export` statement (`collection_cards_export_statement` / `wishlist_cards_export_statement`) paged by `card_export::holdings_export_page` (the drain's two-phase read, one page; a `text` row is a holding with one line per finish, a `names` row a distinct name); `archidekt` / `moxfield`: `collection_csv_rows` + `build_collection_csv` (the `GET /api/collection/{game}/export` body), every page repeating the header. `filename` is the REST download's, `-part-{page}` added when the export spans pages; a page past the end is `rows: 0`. Charges **Analytics** on every page ("… exporting the collection or wish list … so nothing was exported …") |
| `import_deck` | not read-only, not destructive, not idempotent, **open world** | `provider` (1–50: `archidekt` / `moxfield` / `manabox` / `mythictools`, checked by the core), exactly one of `url` (≤ 500) or `content`; with `content`, `format: "csv" \| "text"` (required) and `name?` (1–200; default "Imported <Provider> deck") — `name` / `format` beside `url` is `isError` (a linked deck keeps the provider's name); `auto_categorize?` (default true); `preview?` (with `content` only — with `url` it is `isError`, above) | `{ deck: DeckSummary (with `deck_id` and `url` `null` on a preview), provider, total_rows, matched_cards, unmatched_cards, unmatched_sample (≤ 20), unmatched_sample_truncated, preview? }` — `decks::plan_deck_import` then `finish_deck_import` (the two halves of the `POST /api/decks/{game}/import` body: the sibling `deck_import/` pipeline, the 2000-row cap, the deck cap, all or nothing — no deck when no card matches). Only ever creates a deck; a preview resolves exactly as the real call and runs the insert in a transaction it rolls back, so its card count, colours and commanders are those the deck would have. Charges **Import** first ("… importing a deck … so no deck was created …") |
| `export_deck` | read-only | `deck_id`, `format?: "text" \| "archidekt" \| "moxfield"` (default `text` = REST's `moxfield-text`), `limit?: 1–500` card rows (default 200), `page?: 1–10000` | `{ deck_id, deck_name, format, filename, content, rows, total_rows, page, limit, truncated, next_page, note }` — `load_deck` first, then `decks::deck_export_rows` + `render_deck_export` (the `GET …/{deck_id}/export` body split in two); a row is one printing in one section, every section exported (maybeboards included); each page restates its first section (text) or carries the header (CSV), so it imports on its own. General class (REST's) |

**Deck comparisons, needs, buy lists and copies.** Five reads and one write over the deck
handlers' cores split out as `pub(crate)` (`diff_decks_for`, `needed_cards_for`,
`needed_buy_list_for`, `wishlist_buy_list_for`, `decks_containing_for`, `shared_cards_for`,
`copy_deck_into_decks`; for a `precon`, the collection's `buildable_precon_detail_for` /
`buildable_precon_buy_list_for`). Every `deck_id` is `load_deck`ed first (`"deck not found"`), maybeboards
never count towards a need, and money is a decimal string or `null` (unpriced, never `"0.00"`).
`copy_deck`'s description ends with `tools::deck_copy::COPY_CONFIRMATION`.

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `compare_decks` | read-only | `deck_id` (the base), `other_deck_id` — both the caller's (the same deck twice is fine); `snapshot_id?` / `other_snapshot_id?` (≥ 1) — that side as it was at one of **its own** snapshots (another deck's, or an unknown one, = `isError` "snapshot not found", after both decks pass `load_deck`). Same deck + `snapshot_id` = what changed since the snapshot (REST `…/snapshots/{id}/diff`); same deck + `other_snapshot_id` = what restoring it would change | `{ base, other: { deck_id, name, format, total_cards, url, snapshot?: SnapshotSummary, missing?: DeckSnapshotMissingCard[] (≤ 200, the snapshot's cards no longer in the catalog — not compared), missing_total? } (the three snapshot fields only on a snapshot side), summary: { added, removed, changed, finish_changed, unchanged } (exact — REST's `DeckDiffSummary`), cards: DiffLine[] (≤ 200 — deck-wide over the deck proper, section-agnostic), cards_total, sections: [{ name, in_base, in_other, is_maybeboard, unchanged, entries: DiffLine[], entries_total }] (only the sections that differ, matched by name, maybeboards included and flagged; ≤ 200 entries across them), truncated }`; `DiffLine = { name, change: "added" \| "removed" \| "changed" \| "finish", base_quantity, other_quantity, delta, base_foil_quantity, other_foil_quantity, card_id, set_code, collector_number }` — the REST diff, **folded by card name** (a printing swap is no change; `finish` = the same copies split differently) |
| `get_needed_cards` | read-only | `mode?: "card" \| "printing"` (default `card` — any owned printing covers any wanted one), `demand?: "sum" \| "max"` (default `sum`; REST's `demand`), `deck_id?` (under `sum` that deck's share of the cross-deck shortfall, under `max` the deck on its own), **or** `precon?` (a slug, ≤ 200: that precon's missing cards instead — with `deck_id`, `mode` or `demand` it is `isError`), `limit?: 1–100` (default 50), `page?: 1–10000` | `{ mode, demand, deck: { deck_id, name, url } \| null, precon: (get_buildable_precons' row) \| null, totals (REST's `NeededTotals`, the whole list), cards: [{ card: CardLine, needed, required, owned, decks: [{ deck_id, name }] (≤ 10), deck_count, held_usd, cheapest_usd }], page, total, has_more }` — by name; a total is a floor while its unpriced count is non-zero. The decks' list is General (as on REST); with `precon` it is `collection::buildable_precon_detail_for` (REST's `…/buildable/precons/{slug}`: `decks` always `[]`, an unknown slug "preconstructed deck not found") and charges **Analytics** after the argument checks |
| `get_buy_list` | read-only | `source: "wishlist" \| "decks" \| "precon" \| "binder"`; decks only `mode?`, `demand?`, `deck_id?`; precon only — and required there — `precon` (a slug, ≤ 200; nothing else); binder only — and required there — `binder_id` (≥ 1; nothing else; `binder_id` with another source = `isError` "binder_id is for source \"binder\""); wish list only `filter?` (≤ 1000, `MAX_SEARCH_SYNTAX_CHARS`), `set?` (≤ 20) and `list_holdings`' `include_related?`, `sort?`, `dir?`, `finish?`, `min_copies?`, `max_copies?` (REST's full `ListParams`; a copy filter makes the list "filtered", so no products) — a parameter for the other source is refused; `limit?: 1–200` (default 100), `page?: 1–100` | `{ source, cards: [{ card_id, name, set_code, collector_number, quantity, foil_quantity, tcgplayer_id }] (this page; `foil_quantity` always 0 for decks), products: [{ product_id, name, quantity, foil_quantity }] (an unfiltered wish list, page 1 only), total_cards (past the 500-row cap too), listed_cards (≤ 500), total_products, page, has_more, truncated (the REST 500-row cap cut the list), tcgplayer_mass_entry: { url, rows_sent, rows_left_off, rows_by_name } \| null }` — `wishlist_buy_list_for` / `needed_buy_list_for` (the one `needed_rows` fold) / `collection::buildable_precon_buy_list_for` (that fold with the precon as the demand; an unknown slug "preconstructed deck not found") / `binders::gaps::buy_list::binder_gaps_buy_list_for` (the binder's gaps to buy — the REST `…/reservations/buy-list` body; a foreign or unknown binder "binder not found"). The Mass Entry link covers the whole ≤ 500-row list (cards, then products), rebuilt server-side exactly as `web/src/lib/bulkBuy.ts`' TCGplayer link (row format, `encodeURIComponent`, `\|\|` join, `productline=Magic`, the 7000-character `MASS_ENTRY_URL_BUDGET`, rows past it counted in `rows_left_off`); `null` when there is nothing to buy. Charges **Analytics** first ("… building a buy list … so nothing was read …") |
| `find_decks_with_card` | read-only | `card_id` (≤ 200; unknown = "card 'X' not found") | `{ card: CardLine, decks: [{ deck: DeckSummary, quantity, maybeboard_quantity, printings: [{ card_id, set_code, collector_number, quantity }] }] (most recently updated first, ≤ 100), total, truncated, not_searched? }` (`not_searched`: the caller's decks in play against their assistant, left out of the search and listed whatever the card — absent when none) — containment at gameplay identity (any printing); `quantity` counts the deck proper; each `deck` is the listings' summary (`DeckSummary::listed`: the description cut to 200 characters, as `list_decks` and `get_public_profile` cut it) |
| `get_shared_cards` | read-only | `deck_ids?: integer[]` (1–200 of the caller's deck ids) or `folder_id?` — not both (`isError`, as an empty list or a non-positive id); neither = every deck; `limit?: 1–100` (default 50), `page?: 1–10000` | `{ scope: { deck_count, folder: { folder_id, name } \| null }, totals: { cards, copies_short } (the whole list), cards: [{ card: CardLine, owned, required, short_by, decks: [{ deck_id, name, quantity }] (≤ 10), deck_count }], page, total, has_more }` — `shared_cards_for` (REST's `…/shared-cards` core): held cards two or more compared decks run in more copies than are held, by name; ownership any printing, finishes combined; maybeboards out, sideboards in; a foreign/unknown deck id `"deck not found"`, a foreign folder `"folder not found"`. Charges **Analytics** after the argument checks ("… comparing decks for shared cards … so nothing was read …") |
| `copy_deck` | not read-only, not destructive, not idempotent | `deck_id` (one of the caller's decks; with `handle?`, that player's public deck), `name?` (1–200; blank refused; default "<source name> (copy)") | `{ deck: DeckSummary, sections: SectionSummary[], copied_from: { deck_id, name, handle \| null, url } }` — `copy_deck_into_decks` (behind both REST copy routes, writing through `insert_deck_with_cards`): a new **private** deck of the caller's with every section (maybeboards included) and every row's counts verbatim; an own copy stays in the source's folder, a public copy starts unfiled; the per-game deck cap. A public source resolves through `public_handle::public_deck` (`load_public_deck`, held to `game`): an unknown handle, a private deck, another game's deck and another user's deck without a handle are the one `"deck not found"`. General class (as both REST copy routes) |

**Binders.** Three reads (General class, as on REST) and two previewable writes (the per-user
**Import** class, charged in-tool after the argument checks — previews included — as the REST
`…/reservations/{fill,wishlist}` are) over the binder handlers' cores (§ Binders in
[`invariants.md`](./invariants.md#binders)). A foreign, unknown or other-game binder is the
cores' one `isError` "binder not found" on every tool; `binder_id` is `1..=2147483647`
("binder_id must be a positive integer"). `at` locates a slot for a person: `"page P, pocket
K"` (1-based, a page being `rows × cols` pockets) or `"cover, pocket N"` (position `-N`).
`fill_binder_gaps` ends with `tools::binders::FILL_CONFIRMATION`,
`add_binder_gaps_to_wish_list` with `WISHLIST_CONFIRMATION` (both preview first).

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `list_binders` | read-only | — | `{ binders: [{ binder_id, name, description (cut to 200 characters), linked, is_public, rows, cols, cover_slots, card_count, value_usd, updated_at, url }], total }` — every binder of the game (≤ 100), most recently updated first (`binders::user_binders`, the `GET /api/binders/{game}` body) |
| `get_binder` | read-only | `binder_id`, `show?: "all" \| "cards" \| "gaps"` (default `all`), `limit?: 1–250` (default 100, per list), `page?: 1–1100` | `{ binder: { binder_id, name, description, linked, is_public, rows, cols, cover_slots, url }, summary: BinderSummary (the REST detail's, verbatim), cards?: { items: [{ at, position, ...CardLine, foil, missing_from_collection? (only when true) }], total, has_more }, gaps?: { items: [{ at, position, ...CardLine, fill_copy: { card_id, foil } \| null }], total, has_more }, page, unknown_cards?, unknown_gaps? }` — `load_binder` + `binder_detail` (owner); both lists in reading order (cover pockets in cover order, then the pages); a slot or reservation whose card left the catalog is only counted (`unknown_*`, absent when 0) |
| `find_binders_with_card` | read-only | `card_id` (≤ 200; unknown = "card 'X' not found") | `{ card: CardLine, binders: [{ binder_id, name, linked, url, quantity, foil_quantity, printings: [{ card_id, set_code, collector_number, quantity, foil_quantity, at: string[] (≤ 25, a foil copy suffixed " (foil)"), at_omitted? }] }], total }` — `binders_containing_for` with `BinderCardMatch::AnyPrinting`: **any printing** of the card (the REST `…/containing/{id}` matches the exact printing); copies only, never a gap |
| `fill_binder_gaps` | not read-only, not destructive, not idempotent | `binder_id`, `preview?` | `{ binder: { binder_id, name, url }, filled, remaining, placed: [{ at, position, ...CardLine, foil }] (≤ 200, reading order), preview? }` — `fill_reservations_on` (the `POST …/reservations/fill` body): the collection's free copies into a **linked** binder's gaps, nothing added to the collection; a standalone binder is the core's `422` message; nothing fillable = `filled: 0`, nothing written |
| `add_binder_gaps_to_wish_list` | not read-only, not destructive, not idempotent | `binder_id`, `preview?` | `{ binder: { binder_id, name, url }, added, cards_added, already_wanted, skipped_fillable, preview? }` — `add_gaps_to_wishlist` (the `POST …/reservations/wishlist` body; a preview `add_gaps_to_wishlist_in` on a rolled-back transaction, no analytics bump): the wish list raised to want at least each printing's gaps to buy; a second call adds nothing |

**Catalog info and the account.** Two small read tools, General rate class like their REST
routes. `get_catalog_info` reads the cores of `GET /api/games/{game}/formats`
(`decks::deck_formats_for`), the `types` halves of `…/products/facets` and `…/precons/facets`
(`catalog::product_types`, `precons::precon_types`) and `…/status`
(`catalog::ingest_status_for`), plus the sealed syncs' `ingest_state` rows and the newest
price-snapshot dates. `get_account` reads the credential's own user row and, for a non-USD
user only, `GET /api/currencies`' cached rate for that currency — prices stay `*_usd` in
every tool (see `tradeoffs.md` § MCP server).

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `get_catalog_info` | read-only | `include?: ("formats" \| "product_types" \| "precon_types" \| "freshness")[]` (1–4; omitted = all; `[]` refused) | `{ game, formats?: DeckFormat[] (the `/formats` rows: key, label, group, aliases, popular — display order), product_types?: { types: string[], total, truncated }, precon_types?: { types: [{ type, count }], total, truncated } (most decks first), freshness?: { cards: { status, finished_at, source_updated_at, sets_imported, cards_imported } (the `/status` body **without** `detail`), card_prices_as_of, sealed_products: { status, finished_at }, sealed_prices_as_of, sealed_contents: { status, finished_at } }, note }` — a section not asked for is absent; type lists capped at 200 with exact `total`; a missing sync row reads `status: "idle"`; `*_prices_as_of` is the newest `YYYY-MM-DD` price-history snapshot or `null` |
| `get_account` | read-only | — | `{ username \| null, handle \| null (both null until a username is chosen), currency (ISO code), usd_rate (units per 1 USD; 1 for USD; null when the feed is unavailable), rate_as_of (the rate's date; null for USD or no rate), note (how to quote prices) }` — never the email, id, accent or anything about credentials; account settings are not writable over MCP |

**Sharing and public profiles.** Two reads and one write over the visibility toggles' and
the public profile's cores (`collection_visibility_for` / `set_collection_visibility_for`, the
`wishlist_*` twins, `set_deck_visibility_for` after `load_deck`, `public_profile_for`,
`public_decks_for`). `set_sharing`'s description ends with `tools::sharing::SHARING_CONFIRMATION`
(which list or deck becomes visible to anyone on the internet — or stops being visible — and at
which public URL). No username can be set over MCP.

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `get_sharing` | read-only | — | `{ game, handle (null until the user has a username), profile_url, profile_public (the public profile resolves — anything public in any game), collection: { public, url }, wishlist: { public, url }, public_decks: [{ deck_id, name, format, url }] (the game's, most recently updated first, ≤ 100), public_deck_count, decks_truncated, note (the no-username explanation, else null) }` — `url` is the public link while public, else `null` |
| `set_sharing` | not read-only, **destructive**, not idempotent | `target: "collection" \| "wishlist" \| "deck"`, `public: bool`, `deck_id?` (required for `deck`, refused for the lists) | `{ target, public (the resulting state), deck? ({ deck_id, name, format, url }), handle, url (the public link now serving it; null once private), note }` — only the `public` flag is sent (display preferences untouched). Making something public without a username is the core's `409` as `isError` "… the user can choose one in TCGLense's account settings; nothing was changed"; a foreign or unknown deck is `"deck not found"`, checked **before** the username |
| `get_public_profile` | read-only | `handle` (1–25, case-insensitive) | `{ handle (canonical), username, member_since, url, collection: { unique_cards, total_cards, total_value_usd, url } \| null, wishlist: (same) \| null, decks: DeckSummary[] (public page links, `folder_id` null, descriptions cut to 200; ≤ 25), deck_count, decks_truncated }` — `public_profile_for` + `public_decks_for`, narrowed to `game`. An unknown handle and a player who shares nothing are one `isError` "no public profile found for 'X' (the handle is unknown, or its owner shares nothing)" |

**Public reads by `handle`.** `get_holdings` (one list per call), `list_holdings`,
`get_holdings_analysis` (`summary`, `sets`, `set_drops`, `set_subtypes`, `product_sets`),
`list_product_holdings`, `list_decks`, `get_deck`, `get_deck_analysis`, `copy_deck`,
`add_deck_to_collection` and `get_public_profile` take a player's public handle (their username,
`-` and four digits, e.g. `alice-0001`), validated by **one** helper with **one** length cap
(`tools/public_handle.rs`: `public_handle`, `MAX_HANDLE_CHARS` = 25 — the 20-character
`MAX_USERNAME_LEN`, `-` and the four-digit `MAX_DISCRIMINATOR`; trimmed, a blank optional
handle counts as absent). They read only through the public routes' own
resolvers and visibility gates (`require_public_handle` / `require_public_wishlist_handle`, the
`public_*_for` cores, `load_public_deck`), so an unknown handle, a malformed one and a list or
deck its owner keeps private are **one** answer per surface — `"deck not found"` for every
deck tool (`public_handle::public_deck`), one "no public … found for '{handle}' …" message per
list surface (`not_public` / `public_list_owner`: profile, collection, wish list, deck list —
so `list_holdings` and `list_product_holdings` on one list answer alike) — never an existence
oracle. A public deck must also be the call's `game`. A foreign deck's `folder_id`
(owner-private filing) is never reported, and its `url` is the public page
(`/u/{handle}/decks/{id}`). These reads ride the General bucket only — not REST's per-IP public
class — except where the work itself charges a class (`get_deck_analysis`' Analytics,
`add_deck_to_collection`'s Import).

**Life counter.** Thirteen tools (three read, ten write), in this fixed order: `list_life_games`,
`get_life_game`, `get_deck_records`, `start_life_game`, `change_life`, `undo_life_change`,
`finish_life_game`, then the management writes `update_life_game`, `delete_life_game`,
`add_life_player`, `update_life_player`, `remove_life_player`, `reorder_life_players`.
`start_life_game` and `finish_life_game` require explicit confirmation
(`tools::life::START_CONFIRMATION` / `FINISH_CONFIRMATION`), and so does every management
write (`GAME_EDIT_CONFIRMATION` for `update_life_game`, `GAME_DELETE_CONFIRMATION` for
`delete_life_game` — it cannot be undone and a finished game's result leaves its decks'
records — `PLAYER_CONFIRMATION` for add / update / reorder, `PLAYER_REMOVE_CONFIRMATION` for
`remove_life_player`): they are structural edits, never a stated life change. `change_life` and
`undo_life_change` are the one carve-out — their descriptions carry `tools::life::STATED_CHANGE`
(call only for a change the user explicitly stated) and never claim confirmation. No tool takes
a layout or a rotation, and none of the management tools writes a seat's life. Every answer
that is one game (`get_life_game` and every write that returns a game) carries `league` — the
league table it is (`{ league_id, league_name, match_id, round, table_number }`), absent when
none.

**Leagues.** Twelve tools (two read, ten write), after the life counter's, over the leagues'
REST cores (`handlers::tools::leagues`, `docs/invariants.md` § Tools: leagues): a league by its
`league_id` (`list_leagues`), a roster player by its `player_id` (`get_league`'s `players[].id`),
a table by its `match_id` (`rounds[].matches[].id`). Every write ends with its confirmation
sentence (`tools::leagues::LEAGUE_CONFIRMATION` for create / update, `LEAGUE_DELETE_CONFIRMATION`,
`LEAGUE_PLAYER_CONFIRMATION` for the roster tools, `LEAGUE_MATCH_CONFIRMATION` for the table
tools); none takes `preview`; all are the General class. `LeagueView` (what `get_league` and
every write but `delete_league` and `start_league_match` answer) is the REST `LeagueDetail`
bounded: the `League` header flattened with `url`, `players`, `standings`, `rounds` (the latest
three, or the one `round` asked for; at most 100 tables, newest round first and a cut round's
newest tables kept — so a table just added to the latest round is always in the answer),
`rounds_omitted` / `matches_omitted` (absent when 0; `round` + `table_page` reach a round's older
tables), `deck_records` (≤ 100) and `deck_records_total` (exact). A
foreign or unknown league, player or table is the cores' not-found; a finished league the 409.

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `list_life_games` | read-only | `status?: "active" \| "finished"` (default both), `limit?: 1–20` (default 10), `page?: 1–10000` (default 1) | `{ games: LifeGame[], page, total, has_more }`, newest started first (`list_sessions_for` with `offset = (page − 1) × limit`; `total` = `count_sessions_for`, exact under the same `status`); players carry no `counters` here |
| `get_life_game` | read-only | `game_id`, `history_page?: 1–10000` (default 1 = the newest 30 changes; each later page the 30 before) | `LifeGameDetail` (`get_session_for`) with that history page; a page past the oldest change is an empty `history` |
| `get_deck_records` | read-only | `deck_id?`, `page?: 1–1000` (default 1) | `{ records: [{ deck_id, deck_name, games, wins, losses, draws, win_rate, last_played_at }], page, total, has_more }` — the REST `LifeDeckRecord` rows (`deck_records_for`: finished games only, most-played first), 50 a page, `total` exact |
| `start_life_game` | not read-only, not destructive, not idempotent | `name?` (≤ 200), `format?` (≤ 50), `starting_life?: 1–9999`, `counters?: ("commander_damage" \| "poison" \| "energy" \| "experience")[]`, `players: [{ name?, deck_id?, commander_card_id?, starting_life? }]` (≤ 12; empty only with `from_game_id`), `from_game_id?` (rematch = REST `from_session_id`) | `LifeGameDetail` of the new game (`create_session_for`; layout/rotation are never inputs — a new game, or a rematch given a new seat list, gets the default layout for its player count; a rematch that copies the seats keeps the earlier game's layout and rotations). At most one of `deck_id` / `commander_card_id` per player (else refused before anything is read). A seat's deck is a `deck_id` from `list_decks` — the one way to name a deck; a foreign or unknown one is not found |
| `change_life` | not read-only, not destructive, not idempotent | `game_id`, `changes: [{ player_id, delta?: −1000…1000, set_to?, counter?: "life" \| "poison" \| "energy" \| "experience" \| "commander_damage" (default life), source_player_id? }]` (1–20) | `{ game_id, changes: [{ player_id, player_name, counter, source_player_id?, source_player_name?, value, event_id, error? }] }` — `value` is the counter's resulting value, `event_id` the change to undo; on a failed item both `null` and `error` set. Exactly one of `delta` / `set_to` (`set_to` within the counter's range: life −9999…9999, others 0…999), `source_player_id` required for and only for `commander_damage` and never the player itself — all validated before anything is written (one bad item refuses the call, `change N: …`). Then the game's ownership (foreign/unknown = not found) and active status (finished = conflict) are checked once for the whole call, and each item goes through `adjust_life_for` as its own event: an unknown player or untracked counter fails on its item and the others still apply. A commander-damage change never moves life |
| `undo_life_change` | not read-only, destructive, not idempotent | `game_id`, `event_id` | `LifeGameDetail` after the undo (`undo_life_event_for`: any change, the seat re-folded); a finished game is `isError` |
| `finish_life_game` | not read-only, not destructive, not idempotent | `game_id`, exactly one of `winner_player_id` or `draw: true` | `LifeGameDetail` of the finished game (`finish_session_for`: the winner `win`, everyone else `loss`, or `draw` for all); already finished is `isError` |
| `update_life_game` | not read-only, **destructive**, not idempotent | `game_id`, at least one of `name?` (≤ 200; `""` clears), `format?` (≤ 50; `""` clears), `counters?` (`start_life_game`'s set — replaces the whole set; `[]` turns every extra counter off) — none is refused before anything is read | `LifeGameDetail` after the edit (`update_session_for`, then `get_session_for`). An absent field is unchanged. Works on a **finished** game too, as REST (relabelling is not rewriting: results, life and history untouched); a counter switched off keeps its recorded values. Never takes `layout`, never touches seats or life |
| `delete_life_game` | not read-only, **destructive**, not idempotent | `game_id` | `{ deleted: true, game_id, name, format, status, players: string[], deck_records_changed }` — the game as it stood (`get_session_for`), then `delete_session_for`: active or finished, seats and history cascade away; `deck_records_changed` = a finished game had a deck seated (its result leaves those decks' records). Cannot be undone |
| `add_life_player` | not read-only, not destructive, not idempotent | `game_id`, then `start_life_game`'s player shape flattened: `name?` (≤ 60; default "Player N"), `deck_id?` (from `list_decks`), `commander_card_id?` (from `search_cards`), `starting_life?: 1–9999` | `LifeGameDetail` with the new seat appended (`add_player_for`): on its own full life (`starting_life`, else the game's), rotation the layout's default for its position. Both links refused before anything is read; at most 12 seats (the core's `422`); a finished game is a conflict; a foreign or unknown deck or card is not found |
| `update_life_player` | not read-only, **destructive**, not idempotent | `game_id`, `player_id`, at least one of `name?` (1–60), `deck_id?`, `commander_card_id?`, `clear_link?: true` — at most one of the last three ("a player has a deck or a commander, not both") | `LifeGameDetail` after the edit. A **patch** over the REST seat `PUT`'s full replace: the tool reads the game (`get_session_for`), merges the edit onto the seat as it stands (absent name / link kept, a new link replaces the old one, `clear_link` unlinks) and always resends the seat's stored rotation, then calls `update_player_for`. Never writes life or starting life. A finished game is a conflict; a player not in the game is "player not found" |
| `remove_life_player` | not read-only, **destructive**, not idempotent | `game_id`, `player_id` | `LifeGameDetail` after the removal (`remove_player_for`): the seat's own recorded changes cascade away with it, commander damage it dealt stays (`from_player_name: null`), the remaining seats are renumbered. The last seat is refused ("delete the game instead"); a finished game is a conflict |
| `reorder_life_players` | not read-only, not destructive, not idempotent | `game_id`, `player_ids: int[]` (1–12, checked before any read) | `LifeGameDetail` in the new order (`reorder_players_for`): exactly the game's seats, each once (else the core's `422` — partial, repeated, or another game's seat). Life and history unchanged; a finished game is a conflict |
| `list_leagues` | read-only | `page?: 1–8` (default 1) | `{ leagues: [League & { url }], page, total, has_more }` — `list_leagues_for`, newest first, 25 a page (at most 200 exist) |
| `get_league` | read-only | `league_id`, `round?: 1–100`, `table_page?: 1–10` (only with `round`, else an argument error; default 1 = the round's newest 100 tables, each later page the 100 before) | `LeagueView` (`get_league_for`) |
| `create_league` | not read-only, not destructive, not idempotent | `name` (1–200), `format?` (≤ 50), `pod_size?: 2–12` (default 4), `starting_life?: 1–9999` (default 40), `win_points?` / `draw_points?` / `loss_points?: 0–100` (default 3 / 1 / 0), `players?: string[]` (≤ 64) | `LeagueView` of the new league (`create_league_for`) |
| `update_league` | not read-only, **destructive**, not idempotent | `league_id`, at least one of `create_league`'s settings (`format: ""` clears) or `status?: "active" \| "finished"` (finish / reopen) | `LeagueView` (`update_league_for`; works on a finished league) |
| `delete_league` | not read-only, **destructive**, not idempotent | `league_id` | `{ deleted: true, league_id, name, player_count, round_count, match_count }` — read first, then `delete_league_for` (its life-counter games are kept) |
| `add_league_player` | not read-only, not destructive, not idempotent | `league_id`, `name` (1–60), at most one of `deck_id?` (from `list_decks`) / `commander_card_id?` | `LeagueView` (`add_league_player_for`) |
| `update_league_player` | not read-only, **destructive**, not idempotent | `league_id`, `player_id`, at least one of `name?`, `dropped?`, and at most one of `deck_id?` / `commander_card_id?` / `clear_link?: true` | `LeagueView` (`update_league_player_for`, a patch: a new link replaces the other) |
| `remove_league_player` | not read-only, **destructive**, not idempotent | `league_id`, `player_id` | `LeagueView` (`remove_league_player_for`; a player at any table is the 409 — drop them) |
| `pair_league_round` | not read-only, not destructive, not idempotent | `league_id`, `method?: "swiss" \| "random"` (default swiss), `pod_size?: 2–12` (this round only) | `LeagueView` with the new round (`create_round_for`; the latest round unfinished is the 409) |
| `add_league_match` | not read-only, not destructive, not idempotent | `league_id`, exactly one of `player_ids: int[]` (1–12, seat order; one = a bye) / `game_id` (a tracked game, attached), `round?: 1–100` (default the latest, else 1) | `LeagueView` (`create_match_for` / `attach_match_for`) |
| `delete_league_match` | not read-only, **destructive**, not idempotent | `league_id`, `match_id` | `LeagueView` (`delete_match_for`; the table's game is kept) |
| `start_league_match` | not read-only, not destructive, not idempotent | `league_id`, `match_id` | `LifeGameDetail` of the new game, with its `league` link (`start_match_for`); a bye or a table with a game is the 409 |
| `join_play_room` | not read-only, not destructive, not idempotent | `room_code` (≤ 16 chars), `name?` (1–32, default "Assistant") | `{ joined, room: PlayLobby }` — `assistant::join_as_assistant_for`: the caller's **assistant seat** at that table (its own chair, `user_id` NULL, never the caller's seat, whose token is never rotated). The caller must host the room or hold a seat in it — anyone else, and an unknown code, is the same `room not found`. A repeat answers the existing seat (`joined: false`); a new one needs a lobby (`this game has already started`) and a free chair (`this table is full`). `PlayLobby = { room_code, label, format, status, starting_life, max_players, your_seat_id, seats: [{ seat_id, name, is_you?, is_host?, is_assistant?, ready, deck_name?, deck_card_count?, commanders?, sideboard_count? (absent at 0), companions? }], url }` |
| `load_play_deck` | not read-only, destructive, not idempotent | `room_code`, exactly one of `deck_id` (the user's, from `list_decks`) / `precon` (slug), `ready?` (default true) | `{ room_code, seat }` — `seats::load_seat_deck_for` (the REST deck load's own body: command zone, a companion to the command zone and the sideboard to the seat's own hidden sideboard, the maybeboard skipped, the 400-card cap over all of it, unresolved names → 422; `seat` carries `sideboard_count` / `companions` — the sideboard's table ids exist only once the game starts, in `get_play_table`) then `set_seat_ready_for`. Lobby only (409 → `isError`) |
| `get_play_table` | read-only | `room_code`, `since_version?`, `wait_seconds?: 0–45` (default 0; over is refused), `wait_until?: "change" \| "your_turn"` (default `change`), `settle_seconds?: 0–15` (default 0; over is refused — inside a wait, keep waiting once it would answer until the version has stood that long, each change restarting it, never past `wait_seconds`; never for a wait begun in the lobby — the start answers at once — nor a `your_turn` wait on a table it named no `since_version`/`after_log_id` of, nor once the game is over or the seat out; for the own-turn `change` wait pass `since_version`, or it is met at once and only sleeps the settle), `detail?: "full" \| "summary"` (default `full`), `card_text?: bool` (default true; false = the full table with no rules text, no `omitted` note; no effect on a summary), `after_log_id?` (only log lines with a greater id), `log_entries?: 0–50` (default 15) | `{ lobby: PlayLobby }` before the game starts (either detail), else `{ table: PlayTable }` — or, with `detail: "summary"`, `{ summary: PlayTableSummary }`: `{ version, status, your_seat_id, turn, monarch?, initiative?, day_night?, winner?, seats: [{ seat_id, name, is_you?, life, hand_count, visible_hand_count? (another seat's hand cards revealed to the table or shown to the assistant's seat — named in the full table; absent at 0), library_count, library_top?: [card id], keeps_top_revealed?, sideboard_count? (absent at 0 — a count for every seat, the assistant's own too), counters?, flags?, out? }], log, omitted? }` from the same snapshot, hard-capped at 8 KiB (`MAX_SUMMARY_BYTES`; the oldest log lines shed first, counted). Both are `view::snapshot_for` with the **assistant seat** as viewer; the table: `{ version, status, format, your_seat_id, turn: { number, active_seat_id, yours, phase }, monarch?, initiative?, day_night?, winner?, seats: [{ seat_id, name, is_you?, is_host?, is_assistant?, deck_name?, life, counters?, commander_damage?, flags?, out?, library_count, library_top?, keeps_top_revealed?, hand_count, hand, battlefield, command?, graveyard?, graveyard_count, exile?, exile_count, sideboard_count? (absent at 0), sideboard? (the assistant's **own** seat only — its cards outside the game, with the ids `move_card` takes; no rules text) }], log: [{ id, kind (`action` / `chat` / `system` / `random`), seat_id?, text }], omitted? }` (`monarch` / `initiative` a seat id, `day_night` `day` / `night`, each absent when unset; `flags` e.g. `["citys_blessing"]`); a card is `{ id (the table's), name ("face-down card" when hidden), card_id?, mana_cost?, type_line?, stats?, text?, tapped?, face_down?, face?, revealed? (a hand card revealed to the table, or a shown library top — told apart by where it is listed), shown_to? (a hand card shown to particular seats: every seat on the assistant's own card, just its own seat id on another seat's; never on a card outside a hand), token?, commander?, companion?, counters?, commander_casts?, attached_to?, controller?, visible_to? }` (counters on graveyard / exile / command cards too; `visible_to`: on a face-down exiled card, the one seat that may look — absent = nobody; it is named, and shows its `commander_casts`, only when that is the assistant seat). A card's `text` is given once per distinct card face per table (catalog `card_id` + `face`, a name without one — the first copy in reading order carries it; a peek is separate and carries each card's text) and never for a basic land. Another seat's `hand` lists only what it revealed to the table or showed to the assistant's seat (`show_hand`) and its sideboard is only `sideboard_count`; no library is ever listed but its **shown top** — `library_top` (absent when empty), the cards a seat shows the whole table by `reveal_top` / `keep_top_revealed`, top first, the same for every viewer (the summary carries their ids, dropped with `"the seats' revealed library tops …"` only after its whole log) — (and while the assistant sits there, the decks loaded at the other seats are sealed from every tool — **The deck seal** below). Hard-capped at 48 KiB: sheds rules text, then older log lines, then graveyard/exile contents (counts stay), then every card's `mana_cost` / `type_line` / `stats`, then — last resort — whole cards from the end of the longest lists (other seats' battlefields first, then its own, then the command zones, revealed library tops — cut from their bottom —, the other seats' revealed or shown hand cards and the assistant's own sideboard — its `sideboard_count` stays — the assistant's own hand last), naming each step in `omitted` and each cut list as `"seat N's battlefield: K of M cards shown"`. With `after_log_id`, lines newer than it that `log_entries` cut (or the table no longer keeps) are counted in `omitted` (`"log lines after id N: K of M shown …"`). With `wait_seconds` it returns, for `wait_until: "change"`, once the version passes `since_version`; for `"your_turn"` (at once if it already holds, and at once on a table when neither `after_log_id` nor `since_version` is given — the caller hasn't read it; once finished or out it answers at once every time, so stop waiting), once the assistant's seat is active, the game is no longer `playing`, its seat is out, or another seat chats after `after_log_id` (else after the newest line when the wait began) — not on its own chat or the opponent's ordinary moves (a `random` line — a roll, a pick — included); in a lobby either mode returns on any lobby change (a removed seat included) and on the start; and in every mode when the room is closed (then "room not found") or leaves memory, when a newer wait by the same seat supersedes it (one wait per seat), or when the time is up — no DB connection held. A write-capable call marks the seat present on its first read |
| `play_action` | not read-only, destructive, not idempotent | `room_code`, exactly one of `action: PlayAction` or `actions: PlayAction[]` (1–20, `MAX_BATCH_ACTIONS`; `look_top` / `search_library` only last; both, neither, empty, over 20 or a peek before the end is refused with nothing applied) — the engine's `Action` tags and fields (`draw`, `shuffle`, `mulligan`, `move_card`, `move_library_card`, `reorder_top`, `bottom_random`, `tap`, `untap_all`, `toggle_face`, `set_face_down`, `let_look`, `counter`, `commander_cast`, `reveal`, `reveal_hand` (refused as a no-op when every card of a non-empty hand is already revealed), `show_hand` (`cards` omitted = the whole hand), `attach`, `take_control`, `give_control`, `create_token`, `clone_card`, `life`, `player_counter`, `commander_damage`, `set_designation`, `set_seat_flag`, `set_day_night` (`value` omitted = clear), `pass_turn`, `set_phase`, `roll` (with `count?`), `flip_coin`, `random_from_hand` (`reveal` is the same reveal as `reveal` / `reveal_hand`, refused as the same no-op on a fully revealed hand), `random_card` (its `zone` narrowed to `graveyard` / `exile` in the schema; its description says it never picks a face-down exiled card), `random_player`, `chat`, `look_top`, `search_library`, `move_from_library`, `reveal_top`, `keep_top_revealed`, `concede`, and the engine's many-card actions `move_cards`, `tap_cards`, `counter_cards` (1–400 distinct ids — **one** action each: all or nothing, one version and one log line; `move_cards` takes no `x`/`y`/`face`) and `redraw_hand` — forty-six tags; not to be confused with `actions`, which is several actions in a row, each its own version and log line, and may carry any of these as a step; a random result — `roll`, `flip_coin`, the `random_*` picks — is drawn by the table and allowed anywhere in a batch like any move, but the assistant learns it only from the answer, so the description tells it to put a move that depends on one in its next call; a `placement` is `"top"` / `"bottom"` / `{ "from_top": n }`; `zone` is `PlayZone` incl. `sideboard` — `move_card` brings a card out of the assistant's own sideboard or puts one of its own non-token cards into it, `move_library_card` may put a card it was shown there too, `move_from_library` never takes it); battlefield `x`/`y` omitted pass through as absent — the engine's auto-layout files the card into its type's row (the descriptions tell the assistant to omit them) — `create_token.count` 1, `move_card.face` absent = the front; a key a move does not list (`facedown`, a bare `untap_all` with `oops`) is a JSON-RPC `-32602` naming it — `PlayAction` is `deny_unknown_fields`, every variant's schema `additionalProperties: false` — read before any move of the call is made, never dropped (`null` = absent still). Never `set_active` / `end_game` (host) or `set_position`; `detail?: "full" \| "summary"` (default `full`); `after_log_id?` (both details: only the lines after it, the five newest, with a counted `"log lines after id N: K of M shown …"` note in `omitted` when more came) | `{ table: PlayTable (5 log lines, + 1 per further move of a batch), peek?: { kind, cards, total, omitted? }, applied?, refused? }`, or with `detail: "summary"` `{ summary: PlayTableSummary (5 log lines, + 1 per further move of a batch) + changed_cards: [card + { zone, seat_id }] + removed_card_ids, peek? }` — the changes are the assistant seat's **own patch** of the move (`view::patch_for` with it as viewer, returned by `apply_for_caller`) — for a batch, the applied moves' patches folded in order into their **net** effect (`summary::fold_patches`), each card as it is now: each changed card it may see (rules text only for one now in its own hand; `seat_id` the controller on the battlefield, else the owner — after a `draw`, the drawn cards), and in `removed_card_ids` the ones it can no longer see or that left the table (and the old id of a re-minted card, when its view held that id — a re-mint's new id it may not see is never listed; a later move of the same batch naming the old id is refused `no_such_card`); the summary's `version` is the final one (after any presence mark); hard-capped at 16 KiB (`MAX_MOVE_SUMMARY_BYTES`, less beside a peek: text, then costs/types/stats, then whole changed cards from the end, `"changed cards: K of N shown — read the whole table with get_play_table"`) — `registry::apply_for_caller`: one version, a patch to every socket (the first accepted move also marks the seat present: its own version and patch); the engine's refusal is `isError` with its code (`not_your_card`, `no_such_card`, `not_playing`, …) and changes nothing; every call is charged to the assistant seat's move meter (the socket's own bucket, 20/s burst 40, one token per move for the whole call before anything is applied; over it the call is an `isError` "too many moves at once at this table …" with nothing applied); `actions` is `registry::apply_batch_for_caller` — one table lock, each move through the same choke point in order (its own version, log line and socket patch), stopping at the first refused move with the ones before kept: refused at the first move = an `isError` (`"the first move of \`actions\` was refused — nothing was changed: <message> (<code>)"`; the single form's message is unchanged); later = a normal answer with `applied` (moves made) and `refused: { index, error: "<message> (<code>)" }` (the moves from `index` on were not made) — both only on the `actions` form; `peek` (look_top with text, search_library without) is answered only here, within 24 KiB (then costs, catalog ids, and the cards past those that fit are cut — the top kept, `total` the cards shown to the seat), and the table fits in what is left of 48 KiB |
| `leave_play_room` | not read-only, destructive, not idempotent | `room_code` | `{ left, room_code }` — `seats::remove_seat_for` on the assistant seat; lobby only (in a game: concede) |


**The deck seal** (`mcp/seal.rs`; rule `handlers/tools/play/seal.rs`). While the caller has an
assistant seat in a room that is a lobby or playing (not finished, not closed, touched within
12 hours), and the caller's assistant seat there is not out of the game (conceded or eliminated,
read from the live table — a room not in memory keeps to its row until a `get_play_table`
brings it back), every deck loaded (`source: "deck"`) at **another** seat of that room is sealed
for every credential at `/api/mcp` — the assistant's own seat's deck never is. An assistant that
gave up its seat with `leave_play_room` leaves a tombstone that keeps the room's decks sealed
for that account while the room is still a lobby (it lifts when the room closes, idles 12 h or
starts without the assistant; a re-join replaces it); a human removing the assistant seat
leaves none. A tool call whose
arguments name a sealed deck anywhere (`deck_id`, `other_deck_id`, `deck_ids`; reads, writes,
previews, `load_play_deck`, the life tools alike) is refused before it runs with `isError`
`"deck <id> is in play against you at play table <code>, so this connection can't read or
change it while that game is on — play from what your own seat sees. It can be read again when
the game ends (or the table is closed)."`; `resources/read` of it is `-32600` with the same
message. `list_decks` / `get_public_profile` show it as `InPlayDeck` (`in_play: true`,
`room_code`, no contents); `find_decks_with_card` leaves the caller's sealed decks out and lists
them in `not_searched` whatever the card; `get_needed_cards` and `get_buy_list` with `source:
"decks"` (any scope) and `get_shared_cards` without `deck_ids` answer `isError` `"this reads
across the user's decks, and deck <id> is in play against you at play table <code>: …"` while one
of the caller's own decks is sealed. A precon or pasted list at a seat is not sealed. REST and
the SPA are unaffected.

`LifeGame` (the life tools' game shape — the REST `LifeSession` minus `game`, `layout`, seat
`position`/`rotation`/`starting_life` and the `created_at`/`updated_at` stamps, plus an absolute
`url`):

```json
{ "id": 12, "name": null, "format": "commander", "status": "active", "starting_life": 40,
  "counters": ["commander_damage"], "started_at": "…", "finished_at": null,
  "url": "{PUBLIC_SITE_URL}/tools/mtg/life/12",
  "players": [{ "id": 31, "name": "Me", "life": 35, "deck_id": 4, "deck_name": "Atraxa Superfriends",
                "result": "none", "counters": {} },
              { "id": 32, "name": "Sam", "life": 40, "commander_card_id": "…", "commander_name": "…",
                "result": "none",
                "counters": { "commander_damage": [{ "from_player_id": 31, "from_player_name": "Me", "value": 5 }] } }] }
```

`deck_id`/`deck_name`/`commander_card_id`/`commander_name` are omitted when absent.
`counters` (only on a single game, never in `list_life_games`) has `poison` / `energy` /
`experience` when the game tracks that counter or the player has a recorded value for it
(`0` when tracked and untouched), and `commander_damage` (omitted when empty) per source
player — `from_player_name` is `null` for a seat that has left. `LifeGameDetail` is `LifeGame`
plus `history` — one page of at most **30** changes (page 1, all a write ever returns, is the
newest), oldest of them first, each `{ event_id, player_id, player_name, counter, delta,
value_after, kind: "adjust" | "set", source_player_id?, source_player_name?, at }` —
`history_page`, `history_total` (every change in the game, exact) and `history_truncated`
(older changes exist before this page — `get_life_game`'s next `history_page` reads them).

The life tools ride the life counter's cores, so their errors are those of the
[REST routes](#tools-api-contract--life-counter) (a foreign or unknown game, seat, event, deck
or card is not found; a finished game is a conflict; a value out of range is a validation
error), reported as `isError: true` with the core's message. The read-only refusal, the General
rate-limit bucket and `openWorldHint: false` apply to them as to the tools above.

**Price alerts.** Four tools (`tools/alerts/`), listed last: one read, three writes, each
write's description ending with `tools::alerts::ALERT_CONFIRMATION` (the card or sealed product,
name and set, the finish, the direction, the USD threshold, and for a change or deletion which
existing alert). They expose the alert **rules** only, through the [REST
routes'](#price-alerts-api-contract-issue-525) own cores; the delivery **channels** (Discord
webhook, Telegram bot, email, release heads-ups) can be neither read nor changed — a tool reports
only whether each would deliver (`Delivery`, below), never a webhook URL, token, chat id or
address. General class only (REST's alert routes have no stricter class). An alert is game-scoped
here: `list_price_alerts` lists the call's `game`, and an alert of another game is "alert not
found" to the writes.

`AlertSummary = { alert_id, game, target: { kind: "card" | "product", id, name, set_code,
current_price_usd, in_catalog, url }, finish, direction, threshold_usd, enabled, triggered,
last_triggered_at, last_price_usd, created_at }` — REST's `PriceAlert` built by the same
`build_alert_responses`, `enabled` = REST's `is_active`, `threshold_usd` a 2-dp string; an
orphaned target (catalog row gone) is REST's placeholder (`in_catalog: false`, `id` / `set_code`
/ `url` `null`). `Delivery = { discord, telegram, email, any_channel_enabled,
checked_every_minutes, settings_url, note }` — booleans from `handlers::alerts::delivery_status_for` (a
channel counts only when enabled **and** configured, the gates `notifications::deliver_to_user`
applies; email also needs `ALERTS_EMAIL_ENABLED` and a provider), `checked_every_minutes` =
`ALERTS_INTERVAL_MINUTES` (`null` when `ALERTS_ENABLED=false`), `settings_url` =
`{PUBLIC_SITE_URL}/alerts`, `note` set only when no channel delivers.

| Tool | Annotations | Input | Output |
|------|-------------|-------|--------|
| `list_price_alerts` | read-only | `limit?: 1–100` (default 25), `page?: 1–1000` | `{ alerts: AlertSummary[], page, total, has_more, delivery: Delivery }` — `handlers::alerts::alert_rows_for` (the `GET /api/alerts` query, at most the per-user 500) filtered to the game, most recently changed first; only the page is dressed |
| `create_price_alert` | not read-only, not destructive, not idempotent | exactly one of `card_id` (from `search_cards` / `list_printings`) or `product_id` (from `search_products`), each ≤ 200 (blank = absent); `direction: "below" \| "above"`; `threshold_usd` (a decimal string — a leading `$` dropped — or a JSON number); `finish?: "nonfoil" \| "foil" \| "etched"` (default `nonfoil`; etched cards only) | `{ alert: AlertSummary, delivery: Delivery }` — `handlers::alerts::create_alert_for` (the `POST /api/alerts` core: the field validators, a threshold above 0 and at most 1,000,000 USD, the target by external id — unknown = "card not found" / "product not found" — and the per-user cap of 500). A repeat makes a second alert |
| `update_price_alert` | not read-only, **destructive**, not idempotent | `alert_id`, at least one of `threshold_usd?`, `direction?`, `finish?`, `enabled?: bool` (none = `isError` before any read) | `{ alert: AlertSummary, previous: { finish, direction, threshold_usd, enabled }, rearmed }` — `load_alert` first (someone else's, another game's or unknown = the one "alert not found"), then `handlers::alerts::update_alert_for` (the `PUT /api/alerts/{id}` core): a new finish, direction or threshold re-arms the alert (`rearmed`), `enabled` alone does not. The target cannot be changed (delete and create) |
| `delete_price_alert` | not read-only, **destructive**, not idempotent | `alert_id` | `{ deleted: AlertSummary }` (dressed before the delete) — `load_alert`, then `handlers::alerts::delete_alert_for`. Cannot be undone |
| `list_printers` | read-only (only with `PRINTERS_ENABLED`) | — | `{ printers: [{ printer_id, name, model, online, last_seen_at, queued_jobs }], note? }` — `devices::store::list_for_user(…, DeviceKind::Printer, …)` (kind-filtered, so a life counter never appears) + `jobs::queued_count`; never a token; `note` (with the app's `/printers` link) when none is paired |
| `print_card` | not read-only, not destructive, not idempotent (only with `PRINTERS_ENABLED`) | `printer_id` (from `list_printers`), `card_id` (≤ 64), `copies?: 1–10`, `game?` — no `preview` | `{ job_id, status, printer_id, copies, card { card_id, name, set_code, collector_number, url }, layout, length_mm, missing_art }` — shape checks, then the Import charge (`tools::rate::PRINT`, shared with `POST /api/printers/{id}/print`), then `printers::print::print_card_for` (the REST print's core: render server-side, queue). Ends with `PRINT_CONFIRMATION` (card, printer, copies; a print cannot be undone) |
| `print_slip` | not read-only, not destructive, not idempotent (only with `PRINTERS_ENABLED`) | `printer_id`, exactly one of `helper?` (enum: `monarch`, `initiative`, `day_night`, `citys_blessing`, `ring`) or `custom?: { name ≤ 60, type_line? ≤ 60, text? ≤ 500, power? ≤ 4, toughness? ≤ 4 }` (an unknown key inside is `-32602`), `copies?: 1–10` — no `preview` | `{ job_id, status, printer_id, title, copies, layout, length_mm }` — `printers::slips::slip_spec` (the REST slip's one validator) and `copies`, then the Import charge (`PRINT`, shared with `POST /api/printers/{id}/slips`), then `print_slip_for`. Too long for one strip = `isError`, nothing queued. Ends with `SLIP_CONFIRMATION` (the helper or the custom token's full text, printer, copies) |
| `print_test_page` | not read-only, not destructive, not idempotent (only with `PRINTERS_ENABLED`) | `printer_id` | `{ job_id, status, printer_id, title, copies, length_mm }` — `test_print_for` (the REST test print's core), General class |
| `list_print_jobs` | read-only (only with `PRINTERS_ENABLED`) | `printer_id` | `{ printer_id, jobs: [{ job_id, title, card_id?, status, copies, length_mm, created_at, finished_at?, detail? }] }`, newest first, ≤ 50 — `jobs_for` (the REST job list's core); never a raster |
| `cancel_print_job` | not read-only, **destructive**, not idempotent (only with `PRINTERS_ENABLED`) | `printer_id`, `job_id` | `{ printer_id, job_id, status: "canceled" }` — `cancel_job_for` (the REST cancel's core): only a job still queued, else `isError` "this job is no longer waiting in the queue"; a foreign or unknown printer or job is one "job not found" |

## Card catalog API contract

Public (no auth), game-agnostic reads under `/api/games`. `{game}` is a slug like
`mtg`; an unknown game/set/card is `404`. The **card-list** endpoints (`.../cards`)
paginate with `?page` (1-based) + `?page_size` (default 60, max 200) and return
`{ data, page, page_size, total, has_more }`; `/api/games` and `/sets` return a
plain `{ data: [...] }`.

| Method & path | Returns |
|---------------|---------|
| `GET /api/games` | `{ data: Game[] }` — `Game = { id, name, publisher, data_source }` |
| `GET /api/games/{game}/status` | import status `{ status, detail, sets_imported, cards_imported, source_updated_at, finished_at }` (`status`: `idle`/`running`/`complete`/`error`) |
| `GET /api/games/{game}/sets` | `{ data: Set[] }`, newest first — `Set = { code, name, set_type, released_at, card_count, icon_svg_uri, parent_set_code, has_drops, drop_noun, has_subtypes }`. `drop_noun` names what one of a drop-grouped set's groups *is* — `"drop"` for the Secret Lair Drop set, `"treatment"` for The Zeta Set (whose gallery sections are print treatments) — and is `null` whenever `has_drops` is `false`; the SPA builds every group label from it. `has_subtypes` (data-derived) flags a set with special-treatment cards, browsable by sub-type — see the `/subtypes` endpoint below |
| `GET /api/games/{game}/sets/{code}` | one `Set` |
| `GET /api/games/{game}/sets/{code}/icon` | the set's SVG icon (cached image proxy) |
| `GET /api/games/{game}/sets/{code}/cards?q&page&page_size&include_related` | page of `Card` (optional `q` Scryfall-style search), by collector number. `include_related=true` spans the set's whole **group** — its top-level root plus every related sub-set (tokens/promos/decks) — grouped by set (set-code order), each set in collector order |
| `GET /api/games/{game}/sets/{code}/drops?q&page&page_size` | a drop-grouped set's cards broken into **Secret Lair drops** (Scryfall's curated gallery sections: `sld`'s drops, and The Zeta Set `slz`'s three print treatments — Photocopy / Photocopy Negatives / Color Banding — which the card data doesn't distinguish), **paginated by drop** — `{ data: DropGroup[], page, page_size, total, has_more }` where `DropGroup = { slug, title, card_count, cheapest_prints_usd, cards: Card[] }` and `total` counts drops. `cheapest_prints_usd` is the drop's "cheapest prints" total — for each **distinct** card in the drop (by gameplay identity/`oracle_id`, so a foil-variant printing isn't double-counted), the price of its cheapest available printing *anywhere in the catalog* (the lower of that printing's regular and foil price, so a card is floored at a cheap reprint rather than its Secret Lair printing), summed. A canonical USD decimal string (the SPA renders it in the display currency), or `null` when no card in the drop has a priced printing. Computed with one extra indexed `(game, oracle_id)` lookup scoped to the page's cards, through the shared cheapest-printing seam (`handlers::shared::cheapest`) the deck pricing breakdown reads too — so what counts as a candidate printing (non-folded, at least one USD price) is decided once for both. Drops keep Scryfall's order; within a drop, cards are by collector number. Cards not in the snapshot fall into a trailing `"Other"` group (`slug: null`). `404` if the set isn't drop-grouped (use `has_drops`); optional `q` filters cards, dropping now-empty drops |
| `GET /api/games/{game}/sets/{code}/subtypes?q&page&page_size` | a set's cards grouped by **sub-type** (card treatment: Borderless, Showcase, Extended Art, Full Art, …), **paginated by sub-type** — `{ data: SubtypeGroup[], page, page_size, total, has_more }` where `SubtypeGroup = { slug, title, card_count, cards: Card[] }` and `total` counts sub-types. The sub-type is **derived** from the card's print attributes (see `crate::scryfall::subtypes`); every card classifies, so `Normal` heads the list, then treatments. Unlike `/drops` this never `404`s (any set groups — one `Normal` group if plain; the SPA gates the view on `has_subtypes`); optional `q` filters cards, dropping now-empty sub-types |
| `GET /api/games/{game}/sets/{code}/stats` | `SetStats` — one set's **catalog statistics** (the set page's stats panel): `{ code, printings, cards, colors, rarities, mana_curve, curve_cards, average_mana_value, card_types, keywords, keyword_count, reprints, artists, artist_count, uncredited_printings, cost }`. `printings` = the set's grid rows (`set_grid_query`: a folded foil-★ is not a printing), `cards` = those folded by identity (`oracle_id`, else name). Buckets are `SetStatBucket = { key, count }`. Over **cards**: `colors` (colour identity, a partition: `white`/`blue`/`black`/`red`/`green`/`multicolor`/`colorless`, every land in `land`), `mana_curve` (8 buckets `0`..`6`, `7+` over `curve_cards` — lands, tokens/emblems/art cards/planes/schemes/vanguards, never-cast front types [Conspiracy/Attraction/Contraption/Stickers/Dungeon/Plane/Phenomenon/Scheme/Vanguard] and a NULL mana value excluded; `[]` when `curve_cards` is 0, `average_mana_value` then `null`; the average also leaves out a mana value above 16, an Un-card joke, still in `7+`; each card's facts come from its lowest-id printing carrying each one, else the first stored face — a `reversible_card` printing stores them per face), `card_types` (front face, `Creature`/`Artifact`/`Enchantment`/`Instant`/`Sorcery`/`Planeswalker`/`Land`/`Battle`/`Other`, a multi-typed card in each), `keywords` (top 10 by cards, ties by name; `keyword_count` distinct), `reprints` (`{ new_cards, reprints, unknown }` — new when any printing here is flagged not-a-reprint, unknown when none is flagged, never counted as new; `null` when no printing carries the flag). Over **printings**: `rarities` (canonical order, `unknown` last, a partition), `artists` (top 10 `{ name, printings }`; a joint `"A & B"` credit splits only with one artist id per name, ` // ` never — a different rule from the artist leaderboard's; `artist_count` distinct, `uncredited_printings`; the panel links each to the set's grid searching `a="<name>"`, which finds every printing the row counts — the name is always a whole run of the credit), `cost` (`null` when nothing is priced, else `{ total_usd, priced, unpriced, top, top_usd, top_share }` — one copy of each printing at `cheapest_single_cents`, the collection's missing-set value: equal to `missing_totals_by_set` for an empty collection; `top` = the 5 dearest `{ id, name, collector_number, price_usd, foil }` [ties in collector order; `foil` = the cheapest finish is the foil]; `top_share` (0–1) `null` under 6 priced printings or a zero total). Public, the same for every visitor, `PUBLIC_CATALOG_CACHE` + `ETag`; computed per request. `404` unknown game or set (case-insensitive code, like `/sets/{code}`) |
| `GET /api/games/{game}/cards?q&page&page_size&name` | page of `Card` (optional `q` Scryfall-style search; optional `name` = exact-name equality filter, the quick-add "printings of this name" step), by name |
| `GET /api/games/{game}/cards/preview?q&name&sort&dir&limit` | `SearchGroup<Card>` = `{ data: Card[], has_more }` — the **first `limit` rows** (default 8, max 25) of the same search `/cards` pages through (same `q`/`name`/`sort`/`dir`, same fold, built from the listing's own query so the two can never disagree), **without a `total`**: `has_more` comes from one row of over-fetch, never a `COUNT(*)`. For a surface that shows a handful of cards and never reads the count (the keyword glossary's example panel, whose `total` was a 5 s scan of the whole catalog for a number in a button label); a caller that shows the total, or page two, uses `/cards`. `404` unknown game, `422` malformed `q`/`sort` |
| `GET /api/games/{game}/cards/export?q&name&sort&dir&format` | the **whole result set** of that search, streamed as a `text/plain` attachment (no paging, no row cap — see **Search export** below). `404` unknown game, `422` malformed `q`/`sort`/`format` |
| `GET /api/games/{game}/sets/{code}/cards/export?q&include_related&sort&dir&format` | the same, scoped to a set (the set-cards listing's result set). `404` unknown game or set, `422` malformed `q`/`sort`/`format` |
| `GET /api/games/{game}/card-names?q&limit` | `{ data: string[] }` — up to `limit` (default 10, max 25) **distinct** card names containing `q` (case-insensitive; names *starting* with `q` first, then alphabetical). `[]` for a blank/absent `q`. Powers the collection/wish-list quick-add autocomplete |
| `GET /api/games/{game}/search?q&limit` | `SearchResults` — **one query across the catalog** (the homepage search box's read): `{ cards, sets, products, precons, keywords }`, each a `SearchGroup<T> = { data: T[], has_more }` of the top `limit` (default 5, max 10) matches of that kind — `Card` rows (**one per distinct name**, a representative printing each), and `CardSet` / `Product` / `PreconDeck` / `KeywordEntry` rows unchanged from their own listings (a set carries the set list's derived `has_subtypes` and folded `card_count`), so a client renders a hit with the tile it already has. Every leg applies the sealed/precon lists' name rule — each whitespace-separated word an order-independent, case-insensitive name substring — **never** the Scryfall grammar (a colon in a card name must not `422` every group at once; the full grammar is the card listing's), and leads each group with names that *start* with `q`. **Cards** widen it by one clause (issue #709): a word the name lacks may instead name the printing's **set** — a whole set code (`cmr`) or part of a set name (`legends`) — or, carrying a digit, be its **collector number** in a set another word names, so `sol ring cmr` answers Sol Ring represented by its Commander Legends printing and `cmr 129` answers that same printing with no name at all. A `q` that is itself a set name (`bloomburrow`, `oath of the gatewatch` — every word in one set's name, or a set code) matches cards by name alone, so it answers the `sets` group and no arbitrary cards; a bare number (`129`) answers none either. Within the group every row matched by name alone leads the rows a set word admitted (the widened rule appends, never reorders), then a name starting with more *leading* words of `q` ranks higher (`sol ring legends` still leads with Sol Ring over Parasol Ring). A set-name word needs three characters and a word naming more than 256 sets names none; a whole set code matches at any length, and a collector number beside it is looked up in that set only (`tla 129` is Avatar: The Last Airbender #129, never an Ou*tla*ws of Thunder Junction #129; beside a set-name word the number may sit in any set either names) — the code word itself still names every set whose name contains it too, so `urza brothers war` finds The Brothers' War's Urza though `war` is War of the Spark's code; the collector number is compared as typed, lower- and upper-cased. **Sets** match by name, or by the whole `q` as a set code (`cmr`, never a substring of one), newest first within a rank like `/sets`. Keywords match by name only, never reminder text. `has_more` comes from one row of over-fetch, never a `COUNT(*)`. The same for every visitor (the SPA adds the caller's own decks client-side from the deck list), so CDN/ETag-cached and per-IP limited like the autocomplete. Blank `q` = empty groups; `404` unknown game; `422` over 32 words |
| `GET /api/games/{game}/art-tags?q&limit` | `{ data: ArtTagEntry[] }` — Tagger **art tags** usable with the `art:` search filter, `ArtTagEntry = { slug, label, count, description }` (`count` = distinct stored artworks matching, hierarchy-expanded; tags matching nothing we store are absent). With `q`: up to `limit` (default 10, max 50) tags whose slug **or** label contains `q` (case-insensitive; starts-with matches first, then by `count`) — the advanced-search autocomplete. Without `q`: the game's **full** tag list ordered by slug — the SPA tag-browser payload (a few thousand entries; ETag/CDN-cached like every public catalog read). **Browse mode** (both kinds, one core): any of `sort` (`count` default — ties by slug — or `name` = slug order), `dir` (`asc`/`desc`; default `desc` for `count`, `asc` for `name`), `page` (1-based, default 1) or `page_size` (default 60, clamped to 1–200) answers a `Page<ArtTagEntry>` = `{ data, page, page_size, total, has_more }` instead, `q` then *filtering* (same substring match, no starts-with ranking, `limit` ignored); an unknown `sort`/`dir` is `422`; a far page is empty. `total: 0` with no `q` = no tags imported. Without those params the `{ data }` answer is unchanged |
| `GET /api/games/{game}/oracle-tags?q&limit` | `{ data: OracleTagEntry[] }` — Tagger **oracle (function) tags** usable with the `otag:` / `oracletag:` / `function:` search filters (issue #760), `OracleTagEntry = { slug, label, count, description }` — the `/art-tags` twin over the same kind-generic cores (`handlers/catalog/tags.rs`): same params, `limit` default/clamp (10, 1–50), ordering, full-list cap (20,000) and cache group. Its own DTO because `count` means something else: distinct **cards** (oracle ids, hierarchy-expanded) — not printings, not artworks. With `q`: the autocomplete matches; without: the full slug-ordered vocabulary (~4.6k tags) for the SPA's function-tag browser; browse mode (`sort`/`dir`/`page`/`page_size` → `Page<OracleTagEntry>`) exactly as `/art-tags`'. `404` unknown game |
| `GET /api/games/{game}/keywords` | `{ data: KeywordEntry[] }` — the game's **rules-keyword glossary**, name-ordered. `KeywordEntry = { name, slug, kind, text, parameterized, match_mode, rule }`: `kind` is `"ability"` (a named ability a card *has*) / `"action"` (a verb the rules define) / `"ability_word"` (an italic label with no rules meaning); `text` is the official reminder text where one exists; `slug` is the `/keywords/{slug}` page segment, derived server-side so the sitemap and the SPA can't disagree; `parameterized` marks a keyword that carries a value (`Ward {2}`, `Annihilator 3`). `match_mode` tells the SPA how far the *name* can be trusted inside card text — `"anywhere"` (distinctive jargon), `"ability_line"` (also an everyday word, so only in keyword position), `"never"` (rules plumbing like `Tap`/`Destroy`: glossary page only, never linked inline). A **static table**, not a query (`crate::catalog::keywords`), so it answers in full on an unsynced instance and changes only with a release; a supported game with no table yet returns `200 []`, only an unknown game is `404`. The MCP `search_keywords` tool reads the same table through `catalog::keywords::search`. `rule` is the Comprehensive Rules number defining the keyword (`702.19` for Trample, `701.22` for Scry) — the `701.x`/`702.x` rule whose heading is the keyword's name (case-insensitive, apostrophes folded; a heading naming two, `Tap and Untap`, answers for either), matched from the vendored rules when the glossary is built — or `null`: every ability word, and the variants the CR files under a parent heading (Landcycling under Cycling, Megamorph under Morph) or doesn't define (digital-only actions) |
| `GET /api/games/{game}/rules?q&limit` | `RulesResponse = { effective_date, source, sections, query, total, data }` — the **Comprehensive Rules** (issue #761), one shape with or without `q`. `effective_date` is the date the vendored rules took effect (ISO `YYYY-MM-DD`, parsed from the file) and `source = { name, publisher, url }` the attribution ("Magic: The Gathering Comprehensive Rules", "Wizards of the Coast", `https://magic.wizards.com/en/rules`) — both on every rules response, because the text is Wizards'. `sections` is always the table of contents: the nine `RulesSection = { number, text, rules: RuleHeading[] }`, each `RuleHeading = { number, text }` a three-digit rule (`702` / `Keyword Abilities`). Without a (non-blank) `q`: `query` and `total` are `null` and `data` is `[]`. With `q`: `query` echoes it trimmed, `total` counts every match, and `data` holds the best `limit` (default 10, clamped to 1–50) `RuleHit = { number, term, kind, text, heading, examples, ancestors, child_count }` — a numbered entry (`number` set, `term` `null`) or a glossary term (`number` `null`, `term` set, `kind: "glossary"`, no examples/ancestors). The match: every whitespace-separated word of `q` at the **start of a word** in the entry's text + examples (or a glossary term + definition), case-insensitively, singular and plural matching each other (`layers` finds `layer`, and `ability` finds `abilities` — a plural tries its singular, a consonant + `y` singular its `-ies` plural), curly quotes/apostrophes and en/em dashes folded on both sides (`can't` finds `can’t`) — word-start, not mid-word, so `layers` isn't every `players`. The ranking: the rule whose number *is* `q` (`702.19b`); then headings and glossary terms equal to `q`, then starting with it, then containing every word; then every other match; each tier in document order, numbered entries before the glossary. Text keeps the CR's typography and is never truncated (the longest entry is ~3.2 KB). Static, the same for every visitor: public catalog group (CDN/ETag), per-IP limited. `404` unknown game or a game with no rules vendored; `422` a `q` over 200 characters or 32 words |
| `GET /api/games/{game}/rules/{number}` | `RuleLookup = { effective_date, source, rule, ancestors, previous, next, children, descendants_omitted }` — one CR entry by number: a section `7`, a rule `702`, a subrule `702.19` or a lettered subrule `702.19b` / `704.5aa` (surrounding whitespace, one trailing dot and an upper-case letter tolerated). `rule` and each child are a `RuleEntry = { number, kind, text, heading, examples, child_count }`: `kind` is `section` / `rule` / `subrule` / `sub_subrule`; `heading` marks a title rather than a rule (always for a section or three-digit rule; for a numbered subrule that titles its lettered children — `702.19 Trample`, `205.3 Subtypes`); `examples` are its `Example:` paragraphs (prefix dropped); an indented continuation paragraph is joined to `text` with `\n`; `child_count` counts direct children. `ancestors` (`RuleRef = { number, kind, text, heading }`) runs outermost first (`7` → `702` → `702.19`; empty for a section); `previous` / `next` are the neighbouring numbers in document order (`null` at either end). `children` is **every descendant in document order** when their text + examples total ≤ 32 KB, otherwise — and for a section always — **direct children only**, with `descendants_omitted: true` when any of them has children of its own (look it up to expand). Against the 2026-11-06 file every three-digit rule but `701` and `702` answers whole (the largest, `707`, ~25 KB on the wire); `702` answers its 196 keyword headings; a test pins every lookup under 64 KB serialized. Same caching/limits as `/rules`. `404` (one not-found) for an unknown game, a game with no rules, a malformed number or a number the rules don't have |
| `GET /api/games/{game}/formats` | `{ data: DeckFormat[] }` — the game's **legality-tracked deck formats**, in display order (issue #596). `DeckFormat = { key, label, group, aliases, popular }`: `key` is the slug a card's `legalities` object uses, `label` the display spelling (also what `deck.format` stores when picked), `group` the select grouping (`constructed`/`commander`/`arena`/`other`), `aliases` the extra spellings a free-text format is normalised through (`edh` → `commander`), and `popular` marks the six most-played. The vocabulary the deck legality read keys on, published so a CLI can complete and validate `--format` without hard-coding it. A **static table** like `/keywords`; a game with no legality data returns `200 []`, only an unknown game is `404` |
| `GET /api/games/{game}/releases?from&to` | `ReleaseCalendar` — the **release calendar** (issue #679): `{ from, to, sets: SetRelease[], secret_lair_drops: SecretLairDropRelease[] }`, both lists date-ascending. `from`/`to` are inclusive `YYYY-MM-DD` bounds (default: today through today + 90 days; the SPA sends a month-aligned seven-month window so one URL serves a whole month, and pages back through history one such window at a time); a malformed date, `to` before `from`, or a span past 366 days is `422`. `SetRelease = { set: Set, released_at, secret_lair, precons: PreconDeck[], products: Product[] }` — `set` is the `/sets` payload dressed the same way (folded `card_count`, `has_subtypes`), `secret_lair` marks an `sl`-coded top-level set such as The Zeta Set, and what the set ships is gathered across its whole catalog **group** (the set plus its `parent_set_code` children, since an expansion's Commander decks sit in its `…c` child), nested whole and never re-filtered by the child rows' own dates. `SecretLairDropRelease = { slug, title, set_code, released_at, products: Product[], sale: SecretLairSale | null, sale_time_unknown: boolean }` — a drop inside `sld` whose cards release in the window, dated off those cards, its products attributed through the cards they *contain* (never by name or date: a superdrop releases many drops on one day). `SecretLairSale = { queue_opens_at, starts_at }` (RFC 3339 UTC instants) is the drop's **usual** online sale schedule — 9:00 a.m. `America/Los_Angeles` on the drop's date, the pre-queue an hour earlier — from `catalog::releases::secret_lair_sale_schedule`; `null` unless the date is a Monday or on the curated list of confirmed off-Monday online sale days (`SECRET_LAIR_OFF_MONDAY_SALE_DAYS`, issue #750 — any other off-day date is usually a convention/promo item) **and** `released_at` is the drop's first date (a window holding only a drop's later cards gets `null`: that sale already happened). `sale_time_unknown` is `true` exactly when `released_at` is the drop's first date and `sale` is `null` (no usual schedule — the sale time is not known, not "no sale"); `false` for a drop with a `sale` and for a straggler listing. Both depend only on the catalog's card dates up to `to`, never the clock. A convention, not a promise; a `SetRelease` (even a Secret Lair set) never carries one. **Which sets and drops appear is the release heads-ups' own definition** (`catalog::releases`: top-level, the set-type allow-list incl. `box`, non-digital, never `sld` per set, drops read off `sld` alone), so the page and a subscriber's notification can never disagree. Public, the same for every visitor, CDN/ETag cached. The handler wraps `release_calendar`, the core the MCP `list_releases` tool also calls |
| `GET /api/games/{game}/trends?window&min_price` | `MarketTrends` — the catalog-wide **market trends**: `{ window, min_price_usd, singles: SinglesTrends, sealed: SealedTrends }`. `window` = `day`/`week` (default)/`month`/`year`/`two_year`/`three_year` (the collection movers' tokens and offsets; `all_time` and anything else → `422`); `min_price` = `1` (default)/`5`/`20`/`100` whole USD, the baseline floor of the two percentage lists only (anything else → `422`). Each series compares two daily snapshots of its own history table: `latest` (newest **completely captured** day — a day whose daily capture is still being written is not used until it is stamped complete), `as_of` (compared *to* — `latest`, except `day` falls back to the previous capture when the latest moved nothing) and `baseline` (compared *from*: the newest capture at or before `as_of` − window; `null` when the history doesn't reach back, every list then empty). Both series carry `gainers`/`losers` (top 25 by cent change) and `pct_gainers`/`pct_losers` (top 25 by percent, baseline ≥ the floor), rows `{ card | product, foil, price_prev, price_now, change_usd, change_pct }` — each the finish (regular/foil) that moved most by that list's measure, priced at both dates — and `market: TrendStats` = `{ priced, up, down, unchanged, total_prev, total_now, change_usd, change_pct }` over every item priced at both dates, each counted once at its primary finish (regular when compared at both, else foil). Both series also carry `total: MarketTotal` = `{ as_of, priced, total_usd }` — the **whole** market, window-independent: every item priced on `latest` (`as_of` is that date, which `day`'s fallback `as_of` can trail by one capture), one copy each at regular-else-foil (singles: listed printings only, no folded ★), with neither exclusion below applied (nothing is paired); identical for every `window` and `min_price`, present when `baseline` is `null`, `{ as_of: null, priced: 0, total_usd: "0.00" }` with no history. `market` covers fewer items as the window lengthens; `total` does not. `singles` adds `by_rarity`/`by_price_tier: TrendBucket[]` (`{ key, stats }`; tiers `under_1`/`1_to_5`/`5_to_20`/`20_to_100`/`100_plus` on the baseline price, always all five), `sets_up`/`sets_down: TrendSet[]` (`{ code, name, set_type, released_at, stats }`, top 10 by summed-value percent among sets with ≥ `set_min_priced` (20) priced printings) and `set_min_priced`. Money is a 2-dp USD string (changes signed), `change_pct` `null` only on a zero baseline. Folded foil-★ variants never appear on their own; etched prices take no part. Two exclusions apply before anything is compared, so an excluded item is in no list and no count (`priced` included): an item **released after `baseline`** (its baseline price is preorder pricing — a printing's own release date, else its set's; a product's, else its set's; an unknown date is compared, one equal to `baseline` is too), and an **implausible pair** — one finish whose lower price is under $0.10 and whose higher is at least 500× it, either direction (an upstream placeholder, not a move) — dropped for that finish only, so the primary finish is regular when its pair is compared, else foil. Same answer for every visitor (CDN + `ETag`); an empty or too-short history is a well-formed `200`. Computed once per price epoch from two date slices (the latest slice shared by a game's windows) and memoised (`handlers::catalog::trends`; `docs/invariants.md` §Market trends) |
| `GET /api/games/{game}/stats/timeline` | `AlmanacTimeline` — the **catalog almanac**'s year-by-year view: `{ method: AlmanacMethod, partial_year, years: AlmanacYear[], keyword_trends }`. Two units: **printings** (every counted printing, in its own release year: `printings`, `new_printings`/`reprint_printings` by the provider's `reprint` flag — a printing flagged neither way is in `printings` only) and **new cards** (one per `oracle_id` — a printing without one is its own card — counted once, in the year of its **first** counted printing, so a reprint never dilutes a later year): `new_cards`, `lands` (any face a land; excluded from the next two), `avg_mana_value`, `colors: AlmanacColorCounts` (`{ white, blue, black, red, green, multicolor, colorless }` by the card's own colours — a double-faced card's front-face cost when its stored colours are `NULL`), `creatures_averaged` + `avg_power`/`avg_toughness` (front-face creatures with both stats plain integers; `*`, `1+*`, `X` … skipped), `avg_rules_text_chars` (every face, reminder text included, none = 0), `avg_keywords`, `top_keywords` (≤ 8), plus `sets_released`/`sets_by_type` (paper sets of a counted type dated in the year). Averages are 2-dp numbers, `null` when nothing was averaged. Years oldest first, a year with no data absent; `keyword_trends` (≤ 8 overall commonest keywords) carry one `{ year, cards }` per `years` entry, zeros included. `partial_year` is `as_of`'s year when it has data and `as_of` isn't 31 December |
| `GET /api/games/{game}/stats/records` | `AlmanacRecords = { method, records: AlmanacRecord[], unavailable: string[] }` — superlatives, each `{ key, unit, entries: { card: Card, value, detail }[] }` (top 5, best first, ties by name then printing id; `card` = the card's newest counted printing, a `★` only when nothing else). Keys in order: `longest_name`/`shortest_name` (front face, characters), `longest_rules_text`, `highest_mana_value`, `most_colored_pips` (coloured cost symbols), `biggest_power`/`biggest_toughness` (plain integers), `most_keywords`, `most_printings` (counted printings outside the joke sets), `most_rulings`, `oldest_never_reprinted` (exactly one such printing; `value` the year, `detail` the date). A record with nothing to rank (no rulings imported, no integer power …) is listed in `unavailable`, never a row of zeros |
| `GET /api/games/{game}/stats/color-pie` | `AlmanacColorPie = { method, available, totals: AlmanacColorCounts, tags: AlmanacPieTag[], missing_tags }` — a curated list of function (oracle) tags (`handlers/catalog/almanac/pie.rs` `CURATED`, each with alias slugs — the first present wins), each `{ slug, label, description, cards, counts: AlmanacColorCounts }`: distinct counted **non-land** cards carrying it (hierarchy-expanded rows), per colour bucket; `totals` every counted non-land card per bucket (a share's denominator); curated tags the data lacks are in `missing_tags`. **`available: false`** (a `200`, `tags` empty) when no oracle tags were ever imported — unknown, not zero |
| `GET /api/games/{game}/stats/function-tags` | `AlmanacFunctionTags = { method, available, total_tags, cards, tagged_cards, top, partial_year, years, rarities, types, trends }` — the **whole** function-tag vocabulary (not the colour pie's curated list) over the almanac's counted cards, **lands included** (a land can ramp or fix; the colour pie leaves them out), joke sets not. `total_tags` = tags in the imported vocabulary; `cards` = counted cards (the `share` denominator); `tagged_cards` = those carrying ≥ 1 tag. `top` (≤ 50, count desc then slug): `{ slug, label, description, cards, share }` — `cards` is our own count over the counted cards (below the lookup's `count`, which counts every stored card), `share` 0–1 at 4 dp. `years` = each year's new cards (`{ year, cards }`, the timeline's unit); `rarities` = counted cards per first-printing rarity (`common`/`uncommon`/`rare`/`mythic` only); `types` = per front-face card type (`Creature`/`Instant`/`Sorcery`/`Artifact`/`Enchantment`/`Planeswalker`/`Land`/`Battle`; an artifact creature in both). `trends` (the first 12 of `top`): `{ slug, label, cards, by_year: { year, cards, share }[], by_rarity, by_type: { key, cards, share }[] }`, one entry per `years`/`rarities`/`types` entry (zeros included), each share over that bucket's cards. `available: false` (a `200`) when no oracle tags were ever imported: then `total_tags` and `tagged_cards` are 0 and `top`/`trends` empty — unknown, not zero — while `cards`, `years`, `rarities` and `types` still describe the counted cards (no tag data is needed for them) |
| `GET /api/games/{game}/stats/reprints` | `ReprintStats` — catalog-wide **reprint statistics**, no params, the same body for every visitor (computed once per price epoch): `{ most_reprinted, basic_lands: ReprintedCards, due_for_reprint, never_reprinted: ScopedCards, reserved_list: ReservedList, price_gaps: PriceGaps }`. `ReprintedCards = { cards, reprinted, printings, top }` (exact counts over the population; `most_reprinted` = non-basic cards with ≥ 2 printings by printings, then sets, then name; `basic_lands` = every basic land, ranked apart). `ScopedCards = { min_price_usd: "5.00", eligible, top }` — non-basic, non-Reserved-List cards whose cheapest priced printing is ≥ $5: `due_for_reprint` reprinted cards oldest newest printing first, `never_reprinted` one-printing cards dearest first. `ReservedList = { cards, priced, unpriced, total_usd, top }` (total = one copy of each priced card at its cheapest printing; unpriced counted apart, never $0). `PriceGaps = { eligible, implausible, top: PriceGapCard[] }`, `PriceGapCard = { low, high: Card, low_usd, high_usd, gap_usd, ratio, printings, priced_printings }` (≥ 2 priced printings with a gap above zero; a sub-10¢ low with a high ≥ 500× it is `implausible`, not listed). List rows `ReprintCard = { card (the newest printing), printings, sets, first_printed, last_printed, priced_printings, cheapest_usd }`; every list ≤ 25. A **printing** = a `catalog_cards` row (no folded ★) that is not digital, oversized, a token/emblem/art-series layout or in a `token`/`memorabilia`/`minigame` set; a card = an `oracle_id` (none = its own sole printing); a printing's price = the cheaper of regular/foil (etched ignored). Unknown game → 404. |
| `GET /api/games/{game}/stats/artists?sort` | `ArtistStats` — the catalog **artist & art-tag statistics**: `{ sort, artists: ArtistLeaderboard, art_tags: ArtTagStats \| null, signature_min_artworks, signature_min_support, signature_min_lift }`. `sort` = `printings` (default) / `illustrations` (anything else → `422`; unknown game → `404`). `artists` = `{ total_artists, printings, credited_printings, multi_artist_printings, illustrations, limit: 100, rows: ArtistRow[] }` over the listed printings (`catalog_cards` — a folded foil-★ variant is part of its base); a co-credit (`"A & B"`, or `"A // B"` across faces) is split and each artist credited with the whole printing, so the rows' printings sum past `credited_printings` — except that a printing recording exactly one artist id (`cards.artist_ids`) is one artist whose name holds the ` & ` (`"Greg & Tim Hildebrandt"`, kept whole and not counted in `multi_artist_printings`); none recorded splits by name. On a double-sided layout (`transform`, `modal_dfc`, `reversible_card`, `double_faced_token`, `art_series`) the stored artwork is the first face's that has one — the front face's — and counts towards the credit's first artist only (the back-face artist keeps the printing; the back face's painting isn't stored, so it is nobody's artwork; a front face with no `illustration_id` would hand the back face's artwork to the front artist — none exists upstream). `ArtistRow` = `{ name, printings, illustrations (distinct illustration_id), first_year, last_year (the printing's date, else its set's; null when undated), top_artwork: { illustration_id, name, printings, card_id, set_code, collector_number, has_image } \| null (the artwork printed most, shown through its earliest printing), tagged_artworks: number \| null, signature_tags: SignatureTag[] \| null }`; `SignatureTag` = `{ slug, label, artworks, share, catalog_share, lift }` (≤ 5, over **tagged** artworks: `artworks ≥ signature_min_support`, `lift ≥ signature_min_lift`, the artist with `≥ signature_min_artworks` tagged artworks, else `null`; `[]` = none clears). `ArtTagStats` = `{ artworks, tagged_artworks, tags, common: ArtTagRow[] (≤ 40), broad: ArtTagRow[] (≤ 20) }`, `ArtTagRow` = `{ slug, label, artworks, share (of tagged artworks), nested }` — `broad` holds the tags another of the 300 most-used tags nests wholly inside (the expanded ancestors), `common` the rest. Art-tag data not loaded (no `art_tags` rows) → `art_tags`, `tagged_artworks` and `signature_tags` are `null`, never zeros. Public catalog cache group (CDN + `ETag`); computed once per catalog epoch (the game's `default_cards` + `art_tags` ingest rows and a fingerprint of its foil-★ folds) + a 6 h TTL, never per request. Links: an artist → the card search `a="<name>"` (the exact-artist leaf — see *Search syntax*: the printings whose credit names that artist as a whole, so the search lists what the row counts; never a credit that merely contains the name); a tag → `art:<slug>`. |
| `GET /api/games/{game}/stats/commander` | `CommanderLandscape` — the **commander landscape**: `{ commanders: CommanderCounts, combos: CommanderComboStats, game_changers: GameChangerList }`. No parameters. **`CommanderCounts`** `{ total, banned, not_legal, unknown_legality, years, undated, ranked_available, popular_limit, identities: CommanderIdentity[] }` counts **cards, once per gameplay identity** (`oracle_id`, else the name), over the listed printings (`catalog_cards`, no folded foil-★): a card counts when the deck rules let it lead a `commander`-format deck (`can_lead_commander_deck` — legendary creature or Vehicle, a Spacecraft with a P/T box, a Background, "can be your commander", a legendary creature off the battlefield) **and** its Commander legality is `legal` (`restricted` likewise); eligible cards that are `banned` / `not_legal` / carry no legality datum are only the three side counts, in no bucket. `identities` is always all 32 colour identities in a fixed order (colourless, then by colour count, then WUBRG — `identity` the WUBRG letters, `[]` colourless), each `CommanderIdentity = { identity, count, banned, by_year, undated, popular: RankedCommander[], unranked }`; `years` is every year from the earliest legal commander's first printing to the latest's, contiguous, and each `by_year[i]` is the new legal commanders whose **first** printing (the printing's `released_at`, else its set's) fell in `years[i]` (`sum(by_year) + undated = count`). `popular` is up to `popular_limit` (5) legal commanders by **EDHREC's global rank** (`cards.edhrec_rank`, the best over the card's printings; ties by name), `RankedCommander = { card_id, name, edhrec_rank }` (`card_id` = the newest non-reversible printing, smallest external id on a tie); `unranked` counts the legal ones with no rank. `ranked_available: false` = no listed printing carries an EDHREC rank (not loaded) — every `popular` is then empty for that reason. **`CommanderComboStats`** `{ available, total, commander_legal, by_identity: {identity, count}[] (32, same order), by_bracket: {tag: string|null, count}[] (most first, blank tags folded into `null`), top_cards: ComboCardCount[], top_cards_limit (25), source, source_url }` over the Commander Spellbook tables; `ComboCardCount = { oracle_id, name (upstream's spelling), card_id (the newest catalog printing, `null` when none), combos }`, most combos first, ties by name. `available: false` (the shared `combo_data_available` probe) = the dataset isn't synced: every count is zero and means unknown, **never** "no combos". **`GameChangerList`** `{ available, total, cards: GameChangerCard[] }` — every card the catalog flags `game_changer = true`, one per card, by name, at most 200 (`total` exact); `GameChangerCard = { card_id, name, identity, can_lead }` (`can_lead` = the same eligibility rule); `available: false` = no listed printing carries the flag at all. Computed once per game per price epoch (+ `BODY_TTL`) into an in-process single-flight memo, never per request; the same for every visitor — public catalog cache group (CDN + `ETag`), per-IP `PublicCatalog` limited. Unknown game → `404`. Not an MCP tool. |
| `GET /api/games/{game}/cards/{id}` | one `CardDetail` — every `Card` field plus the print + collector details only this route carries (see below) |
| `GET /api/games/{game}/cards/{id}/image?size&face` | the card image bytes — `image/webp`, `image/jpeg` or `image/png` by size (image proxy, see below) |
| `GET /api/games/{game}/cards/{id}/prices?range` | `{ data: PricePoint[] }` — the card's price history, **oldest first** (`[]` if none in range). No `range` = the full daily series; an explicit `range` (`7d`/`30d`/`1y`/`2y`/`3y`/`all`) windows it and returns a **downsampled subset** (coarser the longer the window). Unknown `range` = `422` |
| `GET /api/games/{game}/cards/{id}/prints` | `{ data: Card[] }` — the card's **other** printings (same `oracle_id`; a `reversible_card` printing's is its first face's, so it and its card's other printings list each other), **newest printing first**, capped at 200 (`[]` if none, or the card has no `oracle_id`) |
| `GET /api/games/{game}/cards/{id}/sealed` | `{ data: SealedProductRef[] }` — the **sealed products** this card is found in / can be pulled from, sourced from MTGJSON (see `crate::mtgjson`). See the **Sealed products** section below for `SealedProductRef` / `Product` shapes. `membership` is `"contains"` (definitely in — decks/promos/Secret Lair), `"booster"` (can be pulled from a booster sheet), or `"variable"` (may be in a randomized product) — the "found in / can be in / may be in" split. Ordered `contains` → `booster` → `variable`, then by product name; `[]` if in none |
| `GET /api/games/{game}/cards/{id}/precons?page&page_size` | `Page<CardPreconRef>` — the **preconstructed decks** containing this card — **any printing** of it (the `/prints` gameplay-identity rule), on any board — newest deck first then name/slug (the precon browse's own order, and paginated like it: a format staple is in hundreds of decks). `CardPreconRef = { precon: PreconDeck, quantity, foil, commander }`: `quantity` sums every copy across boards, printings and finishes; `foil` is `true` only when **every** copy is foil (the `/sealed` foil-only rule); `commander` when a copy sits in the deck's command zone. An empty first page when the card is in none; `404` unknown game/card |
| `GET /api/games/{game}/cards/{id}/rulings` | `{ data: Ruling[] }` — the card's "Notes and Rules Information", **oldest first**. `Ruling = { source, published_at, comment }`; `source` is who issued it (`"wotc"`/`"scryfall"`), `published_at` a `"YYYY-MM-DD"` string. Keyed by the card's gameplay identity (`oracle_id`), so every printing returns the same list; `[]` when the card has none (or has no `oracle_id`) |
| `GET /api/games/{game}/cards/{id}/combos` | `CardCombos { combos: CardCombo[], total, source, source_url }` — the Commander Spellbook combos the card is a **piece of**, most-played first, at most 50 (`total` exact); issue #683. Keyed by the card's gameplay identity (`oracle_id`), so every printing returns the same list; every piece carries `card_id`, the catalog's newest printing of it (`null` when the catalog holds none). `[]` / `0` when the card is in no combo — or when no combo data has been synced. `404` unknown game or card |
| `GET /api/games/{game}/cards/{id}/art-tags` | `{ data: ArtTagEntry[] }` — the Tagger **art tags on this card's artwork**, same `ArtTagEntry` shape as `/art-tags` above, ordered **rarest `count` first** so the specific tags precede the broad ancestors they expanded from. Keyed by `illustration_id`, so every printing of the same painting returns the same list, and the list is hierarchy-expanded exactly like the `art:` filter it mirrors (a `squirrel` artwork also carries `rodent`, `animal`, …) — every tag returned provably matches the card. `[]` when the artwork is untagged or the card has no `illustration_id`. Same first-face limit as `art:` itself: `cards.illustration_id` is the *flattened* artwork id, so a multi-faced card answers for its front face only |
| `GET /api/games/{game}/cards/{id}/oracle-tags` | `{ data: OracleTagEntry[] }` — the Tagger **oracle tags on this card**, same `OracleTagEntry` shape as `/oracle-tags` above, ordered **rarest `count` first** (`spot-removal` before `removal`). Keyed by `oracle_id`, so every printing of the card returns the same list, hierarchy-expanded exactly like the `otag:` filter it mirrors. `[]` when the card is untagged or has no `oracle_id` (a `reversible_card` printing has one: the catalog takes its first face's, since Scryfall puts it per face, so it lists its card's tags); `404` unknown game or card |

All four share `AlmanacMethod = { as_of, excluded_layouts, excluded_set_types, design_excluded_set_types, excluded: AlmanacExcluded, printings, cards }` — **one eligibility rule** (`almanac/eligibility.rs`): a printing counts when it is a listed row (`catalog_cards`: no folded foil-★), paper (printing and set), English, a game card (layout not `token`/`double_faced_token`/`emblem`/`art_series`/`planar`/`scheme`/`vanguard`), in a set not of type `memorabilia`/`token`/`minigame`, dated (own date, else its set's) and released by `as_of` — the day the card data was last refreshed (the card sync's `ingest_state` finish time; `null` when never synced = nothing judged future). `excluded` counts each rule's casualties (`folded_variants`, `digital`, `non_english`, `layout`, `set_type`, `undated`, `future`), each under the first rule it fails. Joke sets (`funny`) count as printings but never as a card's design (no new card, record or colour-pie entry — Gleemax's mana value of 1,000,000 would own every average). No query parameters; unknown game → `404`. Computed once per catalog epoch (the price epoch every sync tick bumps, + the body TTL) in one keyset-paged pass and memoised per game; same answer for every visitor (CDN + `ETag`); `docs/invariants.md` §Catalog statistics (almanac).

`Card = { id, name, set_code, set_name, collector_number, rarity, lang, released_at,
mana_cost, cmc, type_line, oracle_text, power, toughness, loyalty,
color_identity: string[], colors: string[], layout,
prices: { usd, usd_foil, usd_etched, eur, tix }, has_image,
drop_name: string | null, drop_slug: string | null, drop_noun: string | null, secret_lair_bonus: boolean,
secret_lair_spend_incentive: boolean,
faces: { name, mana_cost, type_line, oracle_text, power, toughness, loyalty }[],
legalities: { [format: string]: string } | null }`.
The `drop_*` fields name the card's Secret Lair drop (for drop-grouped sets only;
`null` elsewhere) — see the `/sets/{code}/drops` endpoint above; `drop_noun` is the set's
(`"drop"` / `"treatment"`), so the card page heads the row with what the group is. `secret_lair_bonus`
is `true` for a Secret Lair **chase/bonus** card (Scryfall's `sldbonus` promo type) —
the optional card given with a qualifying drop purchase, which has no sealed product of
its own, so the SPA marks it and links to its drop rather than a "found in" section.
`secret_lair_spend_incentive` marks the superdrop spend-reward promos instead (issue
#331, curated list). `legalities` is the card's per-format legality, the stored
Scryfall object parsed as-is (issue #557): keys are Scryfall format slugs
(`"standard"`, `"commander"`, `"paupercommander"`, …), values are
`"legal" | "not_legal" | "banned" | "restricted"`; `null` when the row has no (valid)
legality data. It rides **every** `Card` payload (lists included) so the deck views can
evaluate format breaches client-side from the deck detail they already hold.
`prices.usd_etched` is the **etched-foil** price (issue #676) — the third finish some sets
ship (Commander Legends, LOTR, Double Masters), priced separately by Scryfall; `null` on every
card with no etched printing, and USD only (Scryfall publishes no `eur_etched`, so none is
invented). It is a *catalog* price: the collection/wish-list twins hold an etched copy as
`foil` (`collection_items` has no etched bucket — holding lots, issue #594), so nothing values a
holding at it, and the SPA's price tile says so.

`CardDetail = Card + { artist, artist_ids: string[], illustration_id, flavor_text,
watermark, finishes: string[], frame, frame_effects: string[], border_color,
security_stamp, promo_types: string[], produced_mana: string[], defense, reserved,
full_art, textless, promo, variation, story_spotlight, content_warning: boolean,
edhrec_rank, penny_rank: number | null, tcgplayer_id, tcgplayer_etched_id, cardmarket_id,
mtgo_id, mtgo_foil_id, arena_id: number | null, multiverse_ids: number[] }` — what
`GET /api/games/{game}/cards/{id}` answers (issue #673; the seven **external ids** are issue
#686 — TCGplayer's product ids, Cardmarket's `idProduct`, Magic Online's regular/foil ids,
the Arena id and Gatherer's multiverse ids [one per face], each `null`/`[]` where the
provider has no mapping, so a client shows a deep link only where there is one: an Arena id
exists only for an Arena-legal printing. They are per-printing and never unioned from a
folded foil-★ star, which is a different product). The `Card` half is **flattened**: every key above sits at the top
level of the same object, so a client typed against `Card` reads the detail response
unchanged and simply ignores the extra keys. Those extras are **detail-only on purpose** —
`Card` rides every *listing* (a grid page is up to 200 rows, CDN/ETag-cached, and the deck
and holdings payloads carry hundreds more), so ~20 columns nobody reads in a grid stay off
it and live on the one route that answers for a single card. Each field is the catalog
column as stored, so `defense` is the Battle's printed box rendered like power/toughness (a
string, `null` on everything that isn't a Battle), and a multi-faced card's `flavor_text` is
its faces joined by `\n//\n` — the same join `oracle_text` gets, so `ft:` matches either
face. The **one derived pair** is `finishes` + `promo_types`: for a base whose foil-★ variant
was folded onto it (next section) they union in the star's finish and its foil-treatment tag
(`rainbowfoil`, `surgefoil`, …), because the base's stored column stays `nonfoil`-exactly by
the pairing rule while the star has no page in any listing and its foil price already rides
this very response — the same read-side answer `is:foil` gives. The stored columns are never
rewritten. The booleans are provider flags every
card carries, so a NULL column reads as **`false`**, never `null`; the comma-joined
columns (`artist_ids`, `finishes`, `frame_effects`, `promo_types`, `produced_mana`) come
back as arrays, **empty rather than null**. The response is still a pure function of its
URL and keeps the public catalog cache policy the route always had.

**Folded foil-★ variants.** Some printings are two catalog objects sharing one gameplay
identity — a nonfoil `1587` and a foil `1587★` — with the star's foil price copied onto the
base, so the base alone carries both prices. Every card **listing** therefore hides such a
star: `/cards`, a set's `/cards`, `/drops`, `/subtypes`, `/cards/{id}/prints` and both `.txt`
exports return the base only. It is a display fold, not a deletion — `GET
/api/games/{game}/cards/{id}` still resolves the star (with its prices, image, rulings, art
tags and oracle tags), and it still appears in a product's `/sealed` contents, in `/card-names`, in the scan
index and in the sitemap. A star that differs from its base in anything printed (border,
watermark, artwork, frame, flavour text, a non-foil promo type) is a printing of its own and
keeps its place in the grid. `card_count` follows the grid it names: on `GET
/api/games/{game}/sets`, `GET /api/games/{game}/sets/{code}` and the collection/wish-list
`CollectionSet` tiles it is the provider's set-object count **minus** the rows folded in that
set, floored at zero.

**Visual scanner (authed).** `POST /api/games/{game}/scan` — identify a photographed
card from its perceptual hash. Body `{ fingerprints: number[][], top_k?: number,
printing_fingerprints?: number[][], set_code?: string, collector_number?: string }`: 1–64 fingerprints of exactly **32 bytes**
each (client-computed 256-bit pHashes of the cropped card and small geometric variants of it —
only these small, non-reversible vectors are uploaded, never the image). Returns
`{ data: ScanMatch[] }`, `ScanMatch = { card: Card, face_index, distance, printing_distance? }`, nearest first, one
per printing (`distance` = the rounded mean Hamming distance over the four closest variants, for
the printing's best-matching face, 0..256; smaller is a closer visual match; `face_index` = the face that matched, `0` the
front, else its position in `card.faces`). Empty `data` = no card within the confidence radius
(`FINGERPRINT_MAX_DISTANCE`). `printing_fingerprints` (up to 16, same format) are hashes of the
same card for comparing *printings*: the scanner sends contrast-equalised `fingerprints` and
plain `printing_fingerprints`. Each match then carries `printing_distance`, the rounded mean over
the closest two, for the face that matched; without them the field is absent. They never change
which matches come back, their `distance` or their order. `set_code` + `collector_number` are an optional **hint** read off
the card (any case, zero padding ignored; one without the other is ignored): when the printing
they name — or, if it has no fingerprint within the radius and no printing of its card is
listed, the closest other printing of that card — is within the radius but was cut off by
`top_k`, it is appended at its true distance, so `data` may hold `top_k + 1` rows. A hint never
adds a card outside the radius and never changes the order. Auth-gated
(`Authorization: Bearer …`) and `no-store`; `422` for no / too many fingerprints (of either kind), one that
isn't 32 bytes, or a hint field over 16 characters or with control characters; `404` with
`code: "scanner_unavailable"` if this instance has no fingerprint index built/imported yet
(distinct from an unknown game's code-less `404` and from an empty-`data` "no match").
Matching is an in-memory Hamming scan — the only DB work is dressing the matches, plus up to
three indexed lookups for a hint over a full list. See `docs/tradeoffs.md` → *Visual card
scanner*.

`PricePoint = { date (YYYY-MM-DD), usd, usd_foil, usd_etched, eur, tix }` — prices are the
decimal strings exactly as stored (any may be `null`). One row per `(card, day)` is captured on
every sync tick from the already-committed `cards` rows (`scryfall::price_history::snapshot_prices`),
so the *stored* series stays continuous even on a tick where the version-gated import is
skipped. `usd_etched` is captured since the column arrived (`m..081`, issue #676) and is `null`
on every older row — there is no backfill, since a past day's etched price is not recoverable —
so the chart's etched line starts where the capture did, and gaps rather than reads as zero. The `?range` **downsampling** is response-shaping only: it never averages — it
keeps the **last real row per bucket** (one ~real day per week/fortnight/month as the window
grows), so every returned point is a genuine, internally-consistent snapshot and the newest
day is always included; the underlying `card_price_history` rows are untouched. The read
is a single index range scan over `card_price_history` (the unique `(game, card, date)`
index seeks one card's rows and yields them already date-ordered — no separate sort, no
timeseries extension); the storage model + why-not-Timescale rationale is in
`docs/tradeoffs.md` ("Price history & the historic-price chart", issue #297).

### Search syntax (`q`)

The MTG card-list endpoints parse `q` as (near-)full
[Scryfall syntax](https://scryfall.com/docs/syntax) (`api/src/scryfall/search/`).
Bare words / `"quoted phrases"` are card-name substrings (ANDed); `!"exact name"`
is an exact match; `/regex/` (on `name`/`t`/`o`/`ft`) runs a case-insensitive
regular expression — on SQLite via the registered `REGEXP` UDF (Rust `regex` crate;
sqlx's `regexp` feature, enabled by `with_regexp()` in `db.rs`), on Postgres via POSIX
`~*`, chosen by the `db::Dialect` seam. The pattern is pre-validated by the `regex`
crate on both backends (a bad pattern → 422); a Rust-valid but POSIX-invalid pattern
is a 422 on Postgres too (its `~*` raises SQLSTATE `2201B`, mapped to the same 422 in
`error.rs`). The two engines parse exotic constructs differently, so a given regex can
match different rows per backend. On Postgres a regex on `name`/`t`/`o` matches the
lower-cased text (`LOWER(COALESCE(col, '')) ~* …`, the expression the trigram indexes are
built on, so the index can answer it); under `~*` that is identical except for characters
whose lower-casing is not 1:1 — `İ` (U+0130), the titlecase digraphs `ǅ ǈ ǋ ǲ`, Greek final
sigma — none of which occur in card names, type lines or rules text. Supported filters: `name`/`n`,
`t`/`type`, `o`/`oracle`/`fulloracle`, `m`/`mana` (incl. `>`/`!=`; subset `<`/`<=`
still 422), `c`/`color` and `id`/`identity`/`commander` (set comparison, `:` means
`>=`, colour names + guild/shard nicknames), `produces`, `cmc`/`mv` (incl.
`:even`/`:odd`), `pow`/`tou`/`loy`/`pt`/`def` (numeric, incl. cross-column like
`pow>tou`), `usd`/`usdfoil`/`eur`/`tix`, `year`, `date`, `r`/`rarity` (ordered),
`s`/`set`/`e`, `st`/`settype` (game-scoped subquery on `card_sets`), `cn`/`number`
(a bare integer with `:` — `cn:234` — matches that collector number **and** its
single-letter variants `234a`/`234b`/…, issue #479; `cn=234` and an already-suffixed
`cn:234a` stay exact, and `cn>`/`cn>=`/… compare the leading integer),
`lang`, `layout`, `game`, `oracleid`, `f`/`legal`/`banned`/`restricted` (per-format
legality via `json_extract` over the stored `legalities` JSON), `kw`/`keyword`,
`a`/`artist` (+ `artists>N`; `a:` is a substring of the credit, `a=` **one whole credited
artist** — see below), `ft`/`flavor`, `wm`/`watermark`, `border`, `frame`,
`stamp`, `has:` (flavor/watermark/indicator), `prints`/`sets`/`papersets` (printing
counts via an `oracle_id`-sibling subquery), and a broad `is:`/`not:` vocabulary
(layout/colour/mana/type-derived — incl. `permanent`/`spell`/`vanilla` — plus finish
`foil`/`nonfoil`/`etched`, print flags `reprint`/`fullart`/`textless`/`oversized`/
`promo`/`reserved`/…, and promo categories), and `art`/`arttag`/`atag` (community
Tagger **art tags**, issue #140 — what the artwork depicts, from Scryfall's daily
`art_tags` bulk dataset via a correlated `EXISTS` on `card_art_tags`). An art-tag
value is the tag's slug (input is lowercased, whitespace → hyphens, so
`art:"Rashida Scalebane"` works); matching is by tagged **artwork**
(`illustration_id`, so every reprint of a tagged painting matches), the tag hierarchy
is expanded **at ingest** (a parent tag like `art:animal` also matches artworks
tagged with any descendant), and an unknown tag simply matches nothing — all
mirroring Scryfall. `otag`/`oracletag`/`function` (community Tagger **oracle tags**,
issue #760 — what the card *does*: `otag:ramp`, `function:removal`) are the same leaf over
the other kind: Scryfall's `oracle_tags` bulk dataset via a correlated `EXISTS` on
`card_oracle_tags`, the value normalised to a slug exactly as `art:` (`otag:"spot removal"`
→ `spot-removal`), matching by the card's gameplay identity (`oracle_id`, so every printing
of a tagged card matches — a `reversible_card` printing included, its `oracle_id` taken from
its first face), the hierarchy expanded at ingest (`otag:removal` also matches cards
tagged `spot-removal` or `sweeper`), and an unknown tag an empty result, never a 422. Both
are card properties, so they work in the collection, wish-list and deck searches too (the
compiler is shared): `otag:ramp id<=bg usd<2` over a collection lists the held cards only.
Both datasets sync on the regular catalog tick (version-gated, each in its own `ingest_state`
row, swapped atomically, after the card sync; on by default like rulings, no flag).
`is:foil` and the foil-treatment leaves (`is:rainbowfoil`, `is:surgefoil`, …) also match a
**base** card whose foil-★ variant is folded onto it (see *Folded foil-★ variants* above): the
finish and the treatment token live on the folded star, so the base answers for both.
**Exact artist (`a=` / `artist=`, a TCGLense extension — Scryfall has no exact-artist
operator).** `a:"Ann Lee"` is a case-insensitive substring of the stored credit, so it also
finds "Joann Lee"; `a="Ann Lee"` finds the printings whose credit names her **as a whole**:
the credit's parts are what ` & ` (co-artists) and ` // ` (faces) separate, and the value —
whitespace collapsed, case-folded, its own ` // ` read as ` & ` — must be a whole run of
consecutive parts (`"Ann Lee"`, `"Ann Lee & Bo"`, `"Bo // Ann Lee"` match; `"Joann Lee"` does
not; `a="Ann Lee & Bo"` finds that joint credit, `a="Greg & Tim Hildebrandt"` a duo credited
under one name). It reads the credit string only, never `artist_ids`, so a ` & ` inside a
one-id duo's name is a separator to it: `a="Tim Hildebrandt"` would also list the duo's
printings. Quote the name; `\"` and `\\` escape inside quotes; LIKE wildcards (`%`, `_`) are
literal; a `/regex/` value stays a regex under `=`; `!=`/`<`/`>` are a 422 (negate with
`-a="…"`). Every artist link in the SPA (card page, artist leaderboard, set stats) opens this
form. SQL: one `LIKE` over `' & ' || REPLACE(LOWER(COALESCE(artist, '')), ' // ', ' & ') ||
' & '` on both backends — Postgres answers it index-only from `idx_cards_listing`, whose
`INCLUDE` carries `artist`.
Global **result-shaping** directives
`order:` (name/set/rarity/released/cmc/color/power/toughness/usd/eur/tix/edhrec/
artist/number), `direction:` (asc/desc) and `unique:` (cards/art/prints) are honoured
on the public catalog lists (URL `?sort`/`?dir` win over an in-query directive; the
collection lists parse-and-ignore them). Comparison operators `: = != > >= < <=`,
boolean `and`/`or`, `-` negation, and parentheses. Filters backed by datasets we
don't ingest — `cube:` (issue #141) and the curated `is:` land-cycle subjects — plus
malformed queries return **422** `{ error }` (surfaced in the UI under the search
box). All user values bind as SeaORM/SQL parameters — never interpolated into SQL.

### Search export (`.txt`)

`GET /api/games/{game}/cards/export` and `GET /api/games/{game}/sets/{code}/cards/export`
(`handlers::catalog::export`) return the **whole result set** of the corresponding card
listing as a `text/plain; charset=utf-8` attachment, so a visitor can take a search away
rather than paging a grid 60 cards at a time. Both are ordinary **public** catalog reads
(no auth, same `PUBLIC_CATALOG_CACHE` as the listing they mirror — but no ETag; see below) and accept the
same params as their listing — `q` (the full search grammar above), `name`/`include_related`,
`sort`, `dir` — minus paging, which an export has no use for. They build their query with
the *listing's own* builders (`cards::all_cards_query` / `sets::set_cards_query`), so the
file can never disagree with the grid it was triggered from.

`?format=` picks the shape (unknown value = `422`, like a malformed `q`):

| `format` | Body | Filename |
|---|---|---|
| `text` (default) | `1 Name (SET) 123`, one line per printing | `tcglense-{game}[-{set}]-cards.txt` |
| `names` | bare card names, de-duplicated across printings, in query order | `tcglense-{game}[-{set}]-card-names.txt` |

The `text` shape is the same line grammar the deck export's `moxfield-text` emits and
`deck_import::parser` / `collection_import::text_list` read back, so an exported search
re-imports here and pastes into any deck site. The leading `1` is the quantity the format
requires, not a claim about owned copies (the catalog knows nothing about the caller).

**Uncapped, and streamed to stay that way.** There is no row limit — a search matching
the whole catalog exports the whole catalog, and the response body is never materialised.

The drain is deliberately **two-phase**, and the shape is load-bearing rather than an
optimisation. SeaORM's row stream owns the pooled connection it was created from for the
stream's entire life, and sea-orm pins the **SQLite** backend — the default — to a *single*
pooled connection. Streaming one query straight to the client therefore let a single
unauthenticated slow reader hold the process's only connection for as long as it cared to,
after which every other request (`/api/ready` included) died on the pool's 30s acquire
timeout. So instead:

1. one query resolves the matching card **ids** in the listing's order (4 bytes a row, so a
   whole-catalog export is a couple of MB, and it is never awaited against the client); then
2. each chunk of ~500 ids is hydrated by its own short query and rendered out, with the
   connection given back *before* the client-paced send.

Combined with a bounded channel (so a slow reader backpressures the drain rather than piling
chunks up), that is both memory-safe and availability-safe — either property alone is not.
The stream also selects **only** the three columns a line is made of rather than hydrating
all ~70; on a 300k-card catalog that alone took a full export from 31.5s to 2.5s. Measured on
a release build: 300k rows / 11 MB in ~4s for no measurable change in RSS (the per-chunk
re-acquire costs ~1.5s against a single streamed query — the price of the availability
property above).

The trade-off is snapshot consistency: the id list and each chunk are separate reads, so a
card edited mid-export can render with newer values and one deleted mid-export drops out.
For a catalog that changes on a daily sync that is a fair price for not being trivially
DoS-able.

Two further consequences. The response carries **no `Content-Length` and no `ETag`** (a
streaming body reports no size hint, which is exactly what stops `conditional_request_layer`
buffering it back up to hash it — that guard is load-bearing here, not defensive). And the
`200` is committed before the first row is read, so a mid-export database error can't become
a `500`: it appends `# This export failed part-way and is incomplete…` **and** ends the
transfer in error, so neither a reader nor the browser mistakes a short file for the whole
search. `#` is the comment marker every decklist parser involved already skips, so the
marker can't corrupt a paste. A healthy export is pure card lines.

The SPA flags a large download before it starts (`CardExportMenu`): at or above
`LARGE_EXPORT_CARDS` (5,000 — a UI threshold only, mirroring no server constant) it shows
"Exporting all 47,231 matches — this may take a moment." It informs rather than blocks,
and stays silent for ordinary searches, since nothing is capped or withheld.

**Collection / wish-list card exports.** `GET /api/collection/{game}/cards/export` and
`GET /api/wishlist/{game}/cards/export` (`handlers::{collection,wishlist}::export`) are the
holdings twins of the catalog export: the **whole result set** of the corresponding holdings
listing, through the same shared streaming engine (`handlers::shared::card_export` — every
property above holds: uncapped, two-phase drain, bounded channel, no size hint/ETag, the
`#`-marker failure contract). Differences from the catalog pair:

- **Authenticated** (`AuthUser` — session JWT or any `tcgl_` key, a read) and `no-store`,
  like every other holdings read — and in the per-user limiter's **Analytics** class
  (`ratelimit/per_user.rs`), same as the CSV export: an uncapped whole-holdings drain is
  too heavy for the General browse budget.
- Params are the *holdings listing's* own — `q`, `set`, `include_related`, `sort`
  (`updated`/`quantity`/card sorts), `dir`, the copy-count filter (`min_copies` /
  `max_copies` / `finish`, issue #677), plus `?format=` — resolved and built through
  the very seams the listing uses (`resolve_holdings_list` +
  `collection_query`/`wishlist_query`), so the file can never disagree with the browse grid.
- `text` lines carry the **real held counts**, one line per non-empty finish: regular
  copies as `4 Sol Ring (LTC) 284`, foil copies on a second ` *F*`-tagged line — exactly
  the grammar `collection_import::text_list` reads back, so a collection round-trips
  through the paste importer with quantities and finishes intact. `names` stays
  de-duplicated bare names.
- Filenames are scope-free (`tcglense-{game}-{collection,wishlist}-cards.txt` /
  `…-card-names.txt`): the `?set=` scope is caller input, and a filename never carries
  anything the visitor typed.

The SPA offers these from the collection/wish-list browse views' flat modes (held mode →
the holdings export; show-ghosts mode is the catalog listing, so it exports the public
catalog search; the grouped by-drop/by-sub-type views hide the button, same as the
catalog set view, because they serve a different endpoint than the export reuses).

### HTTP caching (CDN)

The router splits routes into two cache policies via response middleware
(`handlers::cache`, wired in `router.rs`). Public catalog reads (`/api/games/...`)
are the same for everyone and change at most daily, so a successful response carries
`Cache-Control: public, max-age=300, s-maxage=3600, stale-while-revalidate=86400` —
browser- and CDN-cacheable, served stale-while-revalidate so a cache miss never blocks
on the origin. Per-user, live, and error responses are `no-store`: all `/api/auth/*`
(access tokens + `Set-Cookie`), the import-`status` route (a live progress signal the
SPA polls), and any non-2xx (so a CDN can't pin a transient `404`/`5xx`). The image/icon
routes — and the dataset mirror's dated TCGCSV archives — set their own longer
`immutable` header, which the layer preserves. Two public catalog reads opt *out* per
request: a **seedless** roll (`.../precons/{slug}/goldfish`, `.../products/{id}/open`) mints
a random seed, so the response isn't a function of its URL and is returned `no-store` rather
than letting the edge pin one visitor's hand or box for the TTL; with a `seed` both are
ordinary cacheable catalog.

**Cloudflare (issue #284 bullet 3).** These directives are all standard and
Cloudflare-honored: `public` makes a response edge-storable, `s-maxage` sets the edge
TTL (Cloudflare respects it over `max-age` at the edge), `stale-while-revalidate` is
supported, and the weak `ETag` + `If-None-Match → 304` revalidation (below) lets the
edge revalidate cheaply. Public reads set **no** `Set-Cookie` and **no** `Vary`, so
nothing defeats shared caching, and errors are forced to `no-store` so the edge never
pins a negative. The origin is therefore Cloudflare-ready as shipped. Operational
caveat: Cloudflare does **not** cache `/api/...` (JSON) paths by default — the edge only
stores a response once a **Cache Rule** marks its path eligible. Those rules already
exist and are documented in the [self-hosting guide](./self-hosting.md#behind-a-cdn-cloudflare) (*Behind a CDN (Cloudflare)*): its catalog rule
(extended to also match `/api/openapi.json`, and — on a mirror host — the dataset mirror
`/api/mirror/*`, issue #192) makes the public reads edge-cacheable, and its bypass rule
keeps the per-user `/api/auth/*` (incl. the API-key management routes),
`/api/collection/*`, and `/api/wishlist/*` responses off the edge.
The header work is done; enabling edge caching is a dashboard step per deployment.

### Conditional requests (ETag / 304)

On top of the freshness policy, a second public-router middleware
(`cache::conditional_request_layer`, layered *outside* `public_cache_layer` so it can
read the `Cache-Control` that layer set) adds **validators** so a revalidation of a
stale cache entry transfers headers, not the whole body. It hashes each
cacheable-success body into a **weak `ETag`** (`W/"<128-bit hex>"`, a SHA-256 prefix —
weak because a downstream CDN may re-encode the payload in transit) and turns a matching
`If-None-Match` (RFC 9110 weak comparison, incl. `*` and comma-separated lists) into a
bodyless `304 Not Modified` carrying the `ETag` + `Cache-Control`. It deliberately
**skips** `immutable` responses (the image/icon proxy and the mirror's dated TCGCSV
archives — never revalidated within `max-age`, and hashing a large binary would be
wasteful) and `no-store` responses
(errors / per-user), and only runs for `GET` (axum serves `HEAD` off the same handler
but strips the body, so a `HEAD` carries no validator). Buffering the body to hash it is
bounded by `MAX_ETAG_BODY_BYTES` (a body of unknown or over-cap size is served
un-`ETag`ged).

### Sitemaps (crawlers)

A DB-backed XML sitemap advertises the public catalog (`handlers::sitemap`).
`GET /sitemap.xml` is a **sitemap index** pointing at child sitemaps:
`/sitemaps/pages.xml` (static + per-game routes, the sealed hubs, each game's flat
sealed-product browse, the release-calendar hub and each game's calendar, the market-trends hub and each game's `/trends/{game}` page (the view toggles ride the query string, never listed), the catalog-statistics hub, each game's `/stats/{game}` landing and its `timeline` / `records` / `color-pie` / `function-tags` / `artists` / `precons` pages (the artists page's `?sort=` never listed) and the bare tag-browser pages `tags/function` / `tags/art` (search, sort and later pages ride the query string), each game's commander landscape (`/stats/{game}/commander`), the keyword glossary — its game hub, each game's index, and one
URL per keyword, from the static `crate::catalog::keywords` table, so no query — the
Comprehensive Rules — `/rules`, `/rules/{game}` for each game with a vendored rulebook and
its nine sections `/rules/{game}/{1..9}` only, never a URL per rule or subrule, from the
in-memory `catalog::rules`, so no query — and the legal pages), `/sitemaps/sets.xml` (every card set,
plus every sealed-catalog set that actually holds products, and every set that published a
preconstructed deck — `/decks/{game}/precons/sets/{code}`), `/sitemaps/cards-{n}.xml`
(cards), `/sitemaps/products-{n}.xml` (sealed products) and `/sitemaps/precons-{n}.xml`
(preconstructed decks, by slug — `/decks/{game}/precons/{slug}`). Cards, products and
precons are chunked at 5 000 URLs/file — well under the protocol's 50 000 cap, because Google
timed out fetching the full-size chunks (issues #294, #318); a chunk is a primary-key keyset
window, and a chunk past the end is a `404`. The `<loc>`s are the
SPA's own routes (e.g. `/cards/mtg/sets/blb`, `/sealed/mtg/sets/blb`,
`/sealed/mtg/{id}`), built against `PUBLIC_SITE_URL` — not the API's `/api/...` URLs.
`<lastmod>` is a `YYYY-MM-DD` date that is never in the future, or absent:

| Entry | `<lastmod>` |
|---|---|
| card, sealed product | the date its row last actually changed — `cards`/`products.updated_at`, bumped only by a real datum change (a price move included), never wholesale by the sync; a stamp past today is clamped to today, a zeroed (pre-2000) one falls back to the release date. Known exception: a nonfoil base card with a foil-★ sibling is re-stamped on every card re-import, so it reads the latest sync date |
| card set, sealed-catalog set, precon set, precon | the release date (the matching card set's for a sealed-catalog or precon set page, when one resolves) — none of them has an honest change stamp |
| any release date that is in the future, unparseable or before 1990 | omitted |
| the index's child entries | the latest card-data sync |
| `pages.xml` URLs | none |
Served at the **site root** so the sitemap-protocol
scope rule covers the whole site (dev Vite and the split-deploy Caddyfiles proxy
`/sitemap.xml` + `/sitemaps/*` to the API; the combined image routes them natively);
`/api/sitemap.xml` and `/api/sitemaps/{name}` still answer as aliases for
already-submitted URLs. The web build's `robots.txt` points crawlers at
`/sitemap.xml`. Each success carries a long `Cache-Control` (a day fresh, a week
stale-while-revalidate, preserved by the cache layer); an unknown/out-of-range child
is a `no-store` `404`.

Alongside `robots.txt`, the web build also emits **`/llms.txt`** — the
[llmstxt.org](https://llmstxt.org) convention for an LLM/agent-friendly map of the site.
Because TCGLense is API-first, it's a curated entry point pointing agents at the
machine-readable OpenAPI spec (`/api/openapi.json`), the interactive docs (`/docs`), and
the main public/authenticated endpoint groups — so an agent reads the contract rather
than scraping the SPA. Like `robots.txt` it's a static build-time file (no DB needed, so
not an API route), generated from `VITE_SITE_URL` by the `seoDiscoveryFiles` Vite plugin
and served at the site root; keep its endpoint facts in sync with this document.

### Page documents (server-rendered SPA HTML)

With `WEB_ROOT` (the combined image) or `WEB_SHELL_URL` (split deploys, where Caddy forwards
`/` and every path that isn't a file in the bundle), the API answers **page documents**:
every request no API route, discovery catch-all or real static file matches goes to
`handlers::spa::serve_document`. Fallback service only — not in the OpenAPI document. Only
`GET`/`HEAD`; any other method is `405` with `Allow: GET, HEAD`.

| Request | Status | Body | `Cache-Control` |
|---|---|---|---|
| a covered page that resolves — `/`, `/cards/{game}/cards/{id}`, `/cards/{game}/sets/{code}`, `/sealed/{game}/{id}`, `/sealed/{game}/sets/{code}`, `/decks/{game}/precons/{slug}`, `/keywords`, `/keywords/{game}`, `/keywords/{game}/{slug}`, `/rules`, `/rules/{game}`, `/rules/{game}/{number}`, `/releases`, `/releases/{game}`, `/stats/{game}/precons`, `/stats/{game}/commander` | `200` | the shell with the page's head and a summary inside `<div id="app">` | `public, no-cache` + weak `ETag` |
| any other SPA route (authed pages, browses, tools, `/u/…`, `/docs`, …), or `/rules/{game}?q=<non-blank>` | `200` | the shell as built | `public, no-cache` + weak `ETag` |
| a path the SPA has no route for, or a covered URL naming nothing (unknown game, card/product id, set code, a sealed set no product holds, precon slug, keyword, rulebook or rule) | `404` | the shell + `<meta name="robots" content="noindex, nofollow" data-managed="seo">` | `no-store` |
| …such a path whose last segment looks like a file (`/assets/gone.js`, `/favicon.png`) | `404` | `Not Found`, `text/plain` | `no-store` |
| any request, when no shell has ever loaded | `503` | plain text, **no** marker | `no-store` |

Every answer except the `503` carries **`X-Tcglense-Document: 1`** — a split deploy's Caddy
serves its own `index.html` (with a `200`) for any answer without it, and when the API is
unreachable (502–504). A matching `If-None-Match` on a `200` is a bodyless `304` (same
`ETag`, `Cache-Control` and marker); the `ETag` is over the rendered bytes, so a `304` still
costs the render. The head carries `<title>` (`{title} · TCGLense`), `description`,
`robots` (`index, follow`), `canonical`, `og:site_name|type|title|description|url|image`,
`twitter:card|title|description|image` and, where the page has one, a JSON-LD `@graph`
(a card or sealed product: `Product` — only when priced, since it carries `offers` — +
`BreadcrumbList`; a precon: `BreadcrumbList` + its sealed product's `Product` when it has
one; the keyword index: `DefinedTermSet`; a keyword: `DefinedTerm` + `BreadcrumbList`; a
rule: `BreadcrumbList`); robots, canonical, `og:url` and the JSON-LD carry `data-managed="seo"`. The
values are exactly `web/src/lib/pageMeta.ts`'s for the same data (pinned by the shared golden
fixture), with prices in en-US. The response depends on the URL alone — no cookie,
`Authorization` or `Host` is read; absolute URLs use `PUBLIC_SITE_URL` — and degrades to the
plain shell (`200`) on any read error, a 3 s render timeout, or past the concurrent-render
cap (half the DB pool, 1–16: 5 on the default Postgres pool, 1 on SQLite). A sealed set's code
is matched case-insensitively (its canonical is the lowercase code). Any method but `GET`/`HEAD`
is a `405` with `Allow: GET, HEAD` and the marker.
Documents are not per-IP rate limited. During startup migrations the gate's maintenance
`503` (JSON, no marker) answers instead.

### Image proxy

`size` ∈ `small|normal|large|png|art_crop` (default `normal`), `face` is a 0-based face
index for double-faced cards. The sizes are semantic slots over Scryfall's renditions:
`small` = `thumb` (WebP 146×204), `normal` = `jpeg` (the 488×680 **JPEG**, kept JPEG on
purpose), `large` = `display` (WebP 672×936), `art_crop` = `art` (WebP), `png` = `png` —
each falling back to the legacy JPEG key (`small`/`normal`/`large`/`art_crop`) while
Scryfall still sends it. The response is `image/webp`, `image/jpeg` or `image/png`: the
`Content-Type`, file extension and cache key come from the stored URL's extension, never
from `size`. `size=png` falls back to the `large` rendition when the card has no PNG or
the provider definitively refuses it (Scryfall ends PNG hotlinking on 1 January 2027);
the refusal is negatively cached, so the fallback costs no extra upstream request per view.
A fallback response carries `Cache-Control: public, max-age=21600` (the 6h negative-cache
window, not `immutable`), so caches don't pin the substitute to the `?size=png` URL; every
direct hit keeps the 30-day `immutable` header.
On first request the image is downloaded from Scryfall
(HTTPS, host allow-listed to `scryfall.io`, redirects disabled), written under
`<DATA_DIR>/images/<game>/<size>/`, and served from disk thereafter (`Cache-Control:
immutable`). We never bulk-download the whole image catalogue — images are cached lazily,
on view. Set icons are cached the same way (`.../sets/{code}/icon`, served as
`image/svg+xml`). With **`CDN_MODE=true`** the on-disk step is skipped entirely: the
origin still fetches each asset on demand and serves it with the same `immutable`
headers, but never persists it — for deployments fronted by a CDN that caches those
responses, so the origin needs no writable image dir and is only hit on a CDN cache miss
(leave it off when no CDN sits in front, or every view re-fetches upstream).

With an **object-storage bucket** configured (`IMAGE_BUCKET_*`, any S3-compatible store —
DigitalOcean Spaces, R2, AWS S3, MinIO) the bucket *is* the store, taking precedence over
both the disk directory and `CDN_MODE` (`<DATA_DIR>/images` is never touched): the origin
GETs `<game>/<size>/<key>.<ext>` (the disk layout's relative path) from the bucket, and on
a `404` downloads from the provider as above, serves the bytes and PUTs them with their
`Content-Type` in the background — so each asset is fetched upstream once per image version,
surviving redeploys.
Requests are SigV4-presigned and sent on the same no-redirect client; objects get no ACL
(the bucket stays private). The store fails open: any other bucket outcome (bad
credentials, `5xx`, timeout, an empty object) is treated as a miss and a failed PUT still
serves the download, with a throttled warning (≤ 1/min); a transport-level failure also
skips the bucket for 30 s. Nothing is stored for a failed, `3xx` or `4xx` provider fetch,
or for an empty body. The wire response is identical in every mode.

**Refresh on a new image version** (bucket and disk stores): a card image URL ends in
`?<epoch>` (Scryfall's `image_updated_at`, rewritten by every sync). Each stored copy
records the version it was fetched for — the bucket as `x-amz-meta-source-version` object
metadata (an older object without it counts as fresh only when its `Last-Modified` is ≥ 2
days past the version), disk as the file's mtime — and a copy **strictly older** than the
current URL's version is re-fetched on that view, served, and overwritten in place (same
key). Every refresh attempt — success or failure — is remembered for 6h under the refresh's
own key, so the provider is asked at most once per image version per 6h per process. If
the refresh fails (5xx, a 4xx, an empty body) or its store write fails, the stale copy is
served until that window passes; the image never turns into a 404. URLs without a numeric query (TCGplayer products) and set icons
never refresh; there is no background sweep. The public image URL carries no version, so a
browser or CDN that already cached the old bytes under the 30-day `immutable` header keeps
them until it expires (and `CDN_MODE` without a bucket stores nothing to refresh).

Not every id has an image upstream — the TCGplayer product CDN, for one, `403`s the URL
for a product with no art (its `has_image` flag is only a best-effort hint). When the
provider says an asset isn't there (a definitive `4xx`, or a `3xx` — redirects are disabled), the proxy returns **404** and
remembers the miss in-process for 6h (the negative cache), so a dead URL isn't re-fetched
or re-logged on every view; a *transient* upstream failure (`5xx` / rate-limit / network)
is a **502** and isn't cached, so it retries next request. The SPA falls back to a
placeholder on any non-2xx either way. Logging: a definitive `4xx` is logged once per actual
provider request (never on a negative-cache hit) with the URL, status, `server` / edge
headers and a short body snippet — at **warn** for a Scryfall host or an unusual status,
at debug for the TCGplayer CDN's routine `403`/`404`; a **502** logs at warn with the full
error cause chain, the upstream host/status and reqwest's timeout/connect classification.

## Sealed products API contract

Public (no auth), game-namespaced reads under `/api/games/{game}/products`, sourced from
TCGCSV (booster boxes, bundles, decks, …). Handlers live in
`api/src/handlers/catalog/products.rs`; wired in `router.rs` (the `facets` route is a
static sibling of `/products/{id}`, so it never collides with a product id). `{id}` in a
path is the product's **external** (TCGplayer) id (a string). An unknown game/product is
`404`. The list endpoint paginates like the card lists (`?page` 1-based, `?page_size`
default 60 / max 200, `{ data, page, page_size, total, has_more }`).

Unlike cards, products don't wire the Scryfall search compiler — `q` is a plain
case-insensitive **name substring** (ASCII-folded on both backends). Set names are
resolved against `card_sets` (falling back to `null` when a product's group has no
matching catalog set), mirroring the collection set builder's graceful degradation.

| Method & path | Returns |
|---------------|---------|
| `GET /api/games/{game}/products?q&set&type&sort&dir&page&page_size` | page of `Product` (`{ data, page, page_size, total, has_more }`). `q` = case-insensitive name substring; `set` = one set code (matched case-insensitively); `type` = one `product_type`; `sort` ∈ `name` / `price`(=`usd`) / `released`(=`date`), `dir` ∈ `asc`/`desc`. Unknown `sort`/`dir` = `422` |
| `GET /api/games/{game}/products/facets` | `{ data: ProductFacets }` — the distinct filter values that actually occur among the game's products, so the SPA builds dropdowns without hardcoding. `ProductFacets = { types: string[], sets: ProductSetRef[] }`; `ProductSetRef = { code, name: string | null, product_count: number }`. `types` alphabetical; `sets` are the sets that have products, in resolved-name-then-code order (a blank set code is excluded), each carrying how many products it has (grouped count, for the sealed-catalog set-landing tiles) |
| `GET /api/games/{game}/products/{id}` | one `Product` |
| `GET /api/games/{game}/products/{id}/image?size` | the product image bytes, proxied + cached from the TCGplayer CDN (`tcgplayer-cdn.tcgplayer.com`, host allow-listed). `size` ∈ `normal` (1000×1000, default) / `small` (200w); the on-disk cache + `Cache-Control: immutable` + `CDN_MODE` behave exactly like the card image proxy |
| `GET /api/games/{game}/products/{id}/prices?range` | `{ data: ProductPricePoint[] }` — the product's price history, **oldest first** (`[]` if none in range). Reuses the exact `?range` windowing/downsampling as the card price endpoint (`api/src/handlers/catalog/pricing.rs`): no `range` = the full daily series, an explicit `range` (`7d`/`30d`/`1y`/`2y`/`3y`/`all`) windows + downsamples it, unknown `range` = `422` |
| `GET /api/games/{game}/products/{id}/ev` | `{ data: ProductEv }` — what **one copy** of the product is worth on average at today's prices, broken down per booster and per sheet (issue #682), computed from the booster sheet/slot tables the MTGJSON sealed sync writes (`sealed_packs` / `booster_configs` / `booster_sheets`). `{ "data": null }` — **not** a `404` — when the product has no booster data: MTGJSON doesn't describe it, it opens nothing (a commander deck), or its packs are a randomised `contents.variable` choice, which has no defined expected value; a client hides the panel off that one response rather than treating "nothing to say" as an error. Ordinary **public catalog** cache group (shared-cacheable + ETagged): an expected value is the same number for every visitor and moves only when prices do. `404` for an unknown game/product |
| `GET /api/games/{game}/products/{id}/open?seed&copies` | `PackOpening` — **one simulated opening** of the product against those same sheets: every pack it holds, the variant each rolled, what each slot dealt, and what the pulls are worth today. Stateless and seeded exactly like the deck goldfish — the run is a pure function of `(product, seed, copies)`, all of which ride in the URL, so a URL reproduces (and shares) a run, and there is no session state. `seed` is a `u32`; omitted, the server mints a random one, echoes it back, and answers **`Cache-Control: no-store`** (a random roll is not a function of its URL, and this route sits in the CDN-cached catalog group — a shared cache would otherwise pin one visitor's box as everyone's for the best part of a day). With a `seed` it is ordinary cacheable catalog. `copies` defaults to 1. Pack *n* of an opening is the same pack whatever `copies` was, so raising it extends the run rather than rerolling it. `422` — refused **before** anything is drawn — when the product has no booster data, when `copies` is 0, when the opening would exceed **36 packs** (`MAX_PACKS_PER_OPENING`, one sealed booster box), or when it would deal more than **1200 cards** (`MAX_CARDS_PER_OPENING`, measured off each pack's fattest variant: a `quantity` and a slot count are both ingested data, so the pack count alone is not a bound). `404` for an unknown game/product |
| `GET /api/games/{game}/products/{id}/cards?page&page_size&section` | page of `ProductCardEntry` — the cards this product is found to contain / can be pulled from, the **reverse** of `.../cards/{id}/sealed` (issue #204). Ordered by membership (`contains` → `booster` → `variable`, so the guaranteed cards lead) and, within the booster pool, **family-exclusive cards first** (a collector booster's special printings no other booster in the set can pull — each flagged `exclusive`, PR #221), then set code + collector number; each card deduped to its **strongest** membership with a foil-only flag. Optional `?section` (`contains`/`exclusive`/`booster`/`variable`) pages just one display section so the SPA paginates each on its own (issue #224); omit it for the whole ordered list — `total`/`has_more` then describe the selected section. A plain `?section` page spans the product's own cards plus those inherited through **listed** sub-products; the optional `?component` param (a `component` value from the sections manifest) instead pages the cards packed in one **unlisted** box component, with `?section` narrowing to one certainty within it — a name matching no component is an empty page, not an error (names are data, not vocabulary). Empty page when the product has no ingested contents; `404` for an unknown game/product, `422` for an unknown section |
| `GET /api/games/{game}/products/{id}/cards/sections` | `{ data: ProductCardSection[] }` — the **non-empty** display sections of the cards above, with per-section counts, so the SPA knows which independently-paginated blocks to render (issue #224) before fetching any card. Display order: the plain `contains` section, then one section per certainty of each **unlisted** box component (`component` = its name, in box order), then the plain `exclusive` → `booster` → `variable` sections. A plain section whose every card arrived through a **listed** sub-product is flagged `inherited`. `[]` when the product has no ingested contents; `404` for an unknown game/product |
| `GET /api/games/{game}/products/{id}/contents` | `{ data: ProductComponent[] }` — the product's **structural composition** ("what's in the box"): the nested packs/boxes it bundles (each linked to its own product page), precon decks, fixed promo cards (linked to the card), and physical extras, in display order with quantities. Sourced from MTGJSON's sealed-product `contents` via `sealed_components` (with curated fallback). `[]` when the product has no ingested composition (a bare booster pack, or a product neither MTGJSON nor the fallback describes); `404` for an unknown game/product |
| `GET /api/games/{game}/products/{id}/containers` | `{ data: ProductContainer[] }` — the **reverse structural composition**: parent sealed products that directly contain this product, so an individual booster page can link to its booster boxes and bundles. Each entry embeds the parent `Product` plus the quantity of the viewed product it contains; duplicate component lines for one parent are summed. Ordered by parent name; `[]` when no ingested composition references the product; `404` for an unknown game/product |

`Product = { id, name, set_code, set_name: string | null, product_type, url: string |
null, has_image, prices: { usd, usd_foil }, msrp: string | null, released_at: string |
null }`. `id` is the external (TCGplayer) product id; `url` is the tcgplayer.com product
page (for buy-links); `has_image` is whether an image is available through the product
image proxy. Prices are **USD only** — TCGCSV carries no eur/tix (`ProductPrices = { usd,
usd_foil }`, decimal strings or `null`). `msrp` is the manufacturer's suggested **retail
list** price (USD decimal string, or `null`) — a separate, curated field from the market
`prices`: no feed carries sealed-product MSRP, so it comes from a committed, hand-curated
map (`tcgcsv::msrp`, keyed by TCGplayer product id) and is `null` for products not listed
there (issue #296).

`ProductPricePoint = { date (YYYY-MM-DD), usd, usd_foil }` — decimal strings exactly as
stored (any may be `null`), USD only. Same one-row-per-`(product, day)` model + last-real-
row-per-bucket downsampling as `PricePoint`.

The product price sort orders on a **numeric** cast of `usd` (falling back to `usd_foil`),
NULL/empty-guarded so truly-unpriced products sort **last** regardless of direction. The
natural default direction is `asc` for `name`, `desc` for `price`/`released` (priciest /
newest first reads better); an `id` tiebreak makes pagination deterministic.

The card→sealed-product membership endpoint (`GET .../cards/{id}/sealed`, in the card
catalog table above) returns `SealedProductRef = { product: Product, membership: string,
foil: bool }` — it wraps this same `Product` DTO (so the SPA reuses the product tile/grid)
with the membership bucket (`"contains"` / `"booster"` / `"variable"`) and a `foil` flag
(true when the card appears **only** as a foil in that product). Sourced from MTGJSON via
`sealed_contents`; the product-list/detail/price endpoints above are sourced from TCGCSV
(`products` / `product_price_history`).

`ProductCardEntry = { card: Card, membership, foil, exclusive }` is the reverse wrapper
(the `.../products/{id}/cards` endpoint above): the shared `Card` shape plus the membership
bucket, the foil-only flag, and `exclusive` (a `booster` card the product's booster line yields
but no *other* booster family in the set can — a collector booster's special printings). The
family judged is the product's **own**, so only a booster product (pack / display / box forms)
ever flags exclusivity — the split used to borrow a **bundle / gift box**'s *contained* premium
booster's family (issue #290), which surfaced an "Exclusive to Collector Boosters" section on
the bundle itself whenever its pool rows were direct; a bundle's pool now always renders whole,
and the exclusive call-out lives only on the wrapped boosters' own pages (issue #646
follow-up). `false` for any non-`booster` card, any non-booster product, or a set with no
other booster family to compare against. A card that
is both contained in and pullable from the same product reports its **strongest** membership
(lowest rank), so it shows once, in the "found in" group. The by-card-id lookups are chunked
(`PRODUCT_CARDS_IN_CHUNK`, 900) so a giant product — Secret Lair "festival" bundles reference
thousands of cards — can't blow SQLite's per-statement bind limit.

`ProductCardSection = { key, total, booster_family, component, inherited }` (the
`.../cards/sections` endpoint) is the display-section manifest: `key` is `contains` /
`exclusive` / `booster` / `variable` (the value the `?section` filter takes), `total` its card
count. `booster_family` is set **only on the plain `exclusive` section** — a representative
`product_type` slug naming the family those cards are exclusive to by its single-pack form
(one canonical slug per family: `collector_pack` on a collector display's section too, so a
client needn't re-derive the family from the product's own type); `null` on every other
section, and only booster products ever get the section at all. `component` names the
**unlisted** box component the
section's cards are packed in (a sub-product with no catalog listing of its own — a bundle's
land pack, a starter kit's half-deck; the same string as the matching `ProductComponent.name`,
and the `?component` page key), `null` for a plain section. `inherited` is `true` when every
card of a plain section arrived through a **listed** sub-product (the ingest attributes
inherited rows to the component they came through), so a client can defer to that sub-product's
own page instead of duplicating its pool — the SPA hides inherited `booster`/`exclusive`
sections for exactly that reason; always `false` on component sections. Only non-empty sections
are returned, in display order — so the SPA renders one independently-paginated block per
section (issue #224) and knows each's size without fetching its cards. The plain sections are
the membership buckets over the product's own + listed-inherited cards, with the `booster` pool
split by `exclusive`; a card two unlisted packs share appears in each pack's section (each
section's own count is exact), while the unfiltered `.../cards` list still dedupes it.

**Only `contains` is a containment claim.** `exclusive` is a *subset* of the `booster` pull pool
(never additional to it) and `variable` is a randomized configuration, so a `total` summed across
sections is a pool size, not a pack's worth — a booster with a 600-card pool holds ~15 of them.
`sealed_contents` carries no quantity either, so a `total` counts **distinct cards** (a precon's
30 Forests are one row); only `ProductComponent.quantity` counts physical pieces.
`web/src/lib/productCounts.ts` mirrors this key set, the display order, and the
unknown-key-to-`variable` fallback, and words every heading and chip on the sealed-product page
from it — a fifth key, or a reordering, has to land on both sides.

**A pack's size and its value are the two exceptions — and both are expectations, not counts.**
Since issue #682 the API *does* hold each booster's own sheet configuration, so
`PackEv.cards_per_pack` (the cards an **average** pack deals) and the expected values beside it are
genuine per-pack numbers, and the only ones on a sealed product's page. Neither is a containment
claim: `cards_per_pack` is an average over the pack's variants (a pack that is three-in-four a
fifteen-card configuration and one-in-four a sixteen-card one reports 15.25, a number no pack ever
holds), an `ev_usd` is an average over many openings at today's prices, and a `PackOpening` is one
seeded roll of the dice. Every one of those responses carries server-authored `caveats` saying so,
and `productCounts.ts` is the wording seam for these too — `expectedValueHeading`,
`cardsPerPackLabel`, `oddsLabel`, `boosterLabel`, `evVersusPrice`, `openingSummary`,
`openingVersusPrice` — so no per-pack figure reaches the page unqualified.

`ProductComponent = { kind, name, quantity, product: Product | null, card: Card | null }`
(the `.../products/{id}/contents` endpoint) is one "what's in the box" line item: `kind` is
`sealed` (a nested pack/box), `deck` (a precon deck), `card` (a fixed promo), or `other` (a
physical extra — a die, storage box, land pack…); `name` is the display label (the linked
child's catalog name when one resolves, else MTGJSON's); `quantity` how many the product
holds. A `sealed` component links its sub-product via the embedded `product` (reusing the
`Product` shape, so the SPA renders a linked tile — "the products this box contains"); a
`card` component links its card via `card`; `deck`/`other` (and unresolved links) leave both
`null`. Sourced from MTGJSON's `contents` (nested `sealed` w/ counts, `deck`, `card`, `other`)
via `sealed_components`; `pack`/`variable` are left to the card-membership pass above. The
component list is **non-recursive** (a box's direct contents, not its packs' cards).

`ProductContainer = { product: Product, quantity }` (the `.../products/{id}/containers`
endpoint) reverses linked `sealed` components: `product` is the direct parent and `quantity`
is how many copies of the viewed child it contains. It uses the same non-recursive
`sealed_components` data as `ProductComponent`; it does not infer case/box relationships
from product names.

### Booster expected value & the pack opener (issue #682)

`ProductEv = { ev_usd, packs: PackEv[], top: PackCardOdds[], caveats: string[] }` (the
`.../products/{id}/ev` endpoint; handlers in `api/src/handlers/catalog/boosters/`) is what **one
copy** of the product is worth on average. `ev_usd` is 2-dp USD, `Σ pack.quantity × pack.ev_usd`
over every booster a copy opens, **summed before rounding** — so it can differ by a cent from
adding up the rendered per-pack figures, and the unrounded sum is the honest one. `packs` is every
*distinct* booster one copy opens, with how many of each. `top` is at most **12** of the biggest expected
contributors across the whole copy, ranked by `contribution_usd` descending — and for this list
alone that money figure is **per copy** (`expected_per_pack × price × quantity`), while
`expected_per_pack` and `one_in` stay per pack, because that is the unit odds are meaningful in.
`caveats` is generated server-side and is meant to be **shown** (see below).

`PackEv = { set_code, booster_code, name: string | null, quantity, cards_per_pack, ev_usd,
priced_share, slots: SlotEv[], top: PackCardOdds[] }` is one booster configuration. `set_code` is
the lowercased set code (`blb`) and `booster_code` MTGJSON's booster key (`play`, `collector`,
`draft`, `set`, …) — together the configuration's identity; `name` is upstream's display name
(`Play Booster`) or `null`. `quantity` is how many of this pack **one copy** of the product opens
(a bundle's six, a box's thirty-six). `cards_per_pack` is `Σ_variants P(variant) × Σ slot counts` —
an expectation, fractional when the variants differ. `ev_usd` is 2-dp USD for **one** pack.
`priced_share` is `0..1`, the share of the pack's expected picks that land on a card with a market
price (everything else counts as $0). `slots` is one entry per sheet the pack draws from, in the
order the sheets first appear in the configuration's variants (stable — in practice sheet-name
order, since the ingest sorts an unordered upstream JSON object); `top` is the pack's ten biggest
contributors.

`SlotEv = { sheet, foil, picks, ev_usd, card_count, priced_share, top: PackCardOdds[] }` is what one
**sheet** contributes to an average pack. `sheet` is upstream's own sheet name (`common`,
`rareMythic`, `foil`, …), not a label; `foil` says the sheet's cards are valued at their **foil**
price. `picks` is `Σ_variants P(variant) × count` — cards this sheet puts in an average pack, not
how many it holds; `ev_usd` is `picks × Σ_c (w_c / T) × price_c`, where `T` is the sheet's stated
total weight (see the model below). `card_count` is the distinct catalog cards the sheet holds;
`priced_share` the share of *its* picks landing on a priced card — below 1 either because some
cards are unpriced or because part of the sheet's weight sits on cards the catalog doesn't hold.
`top` is its three biggest contributors.

`PackCardOdds = { card: Card, foil, sheet, expected_per_pack, one_in, price_usd: string | null,
contribution_usd }` is one card's pull odds and what they are worth — the unit both `top` lists are
made of, wrapping the shared `Card` DTO. `expected_per_pack` is expected copies of that card in one
pack (a with-replacement approximation); `one_in` is `1 / expected_per_pack`, i.e. "one in N packs,
**on average**", and is finite by construction — a line is never emitted for a card that can't be
pulled or is worth nothing. `price_usd` is the price actually used (the foil price on a foil sheet),
`null` when the card has no market price, in which case it counted as $0. `contribution_usd` is
`expected_per_pack × price`, per pack — except in `ProductEv.top`, where it is per copy.

`PackOpening = { seed, copies, packs: OpenedPack[], value_usd, priced_count, unpriced_count,
caveats: string[] }` (the `.../products/{id}/open` endpoint) is **one seeded roll of the dice**, not
an average. `seed` is echoed back so a server-minted roll can be replayed or shared as a URL;
`packs` is every pack in opening order — copy by copy, and within a copy in the product's own pack
order (`sealed_packs`, configuration id ascending) — and each pack's roll is derived from
`(seed, its ordinal in the whole opening)` rather than from one stream walked pack after pack,
which together make pack *n* the same pack whatever `copies` was. `value_usd` is 2-dp USD of everything pulled (unpriced cards at $0), and
`priced_count` / `unpriced_count` split the pulls that had a price from those that didn't.
`OpenedPack = { set_code, booster_code, name, variant, cards: OpenedCard[], value_usd }` adds
`variant`, the index of the variant that pack rolled within its configuration's variant list;
`OpenedCard = { card: Card, foil, sheet, price_usd: string | null }` is one dealt card, `foil` (and
so `price_usd`) coming from the sheet it came off.

**The model, in one place.** A pack rolls **one variant** with probability `weight / Σ weights`,
then draws `count` cards from each sheet that variant's slots name; a card `c` on a sheet is drawn
with probability `w_c / T`. `T` is the sheet's stored `total_weight`, which **includes** the weight
of cards our catalog doesn't hold: that unaccounted share is *reported* (through `priced_share` and
a caveat) and never re-normalised away, since re-normalising would quietly inflate every remaining
card's odds. The EV treats each pick as an **independent** weighted draw even where the real sheet
is drawn without replacement — invisible on any sheet of size, and named in a caveat where it isn't
— while the **opener genuinely draws without replacement** unless upstream marked the sheet
`allowDuplicates`, because it deals actual cards where a repeat would be a visible lie. (The
opener's pool is the cards we hold, so its draw is the one place a simulated pack differs from a
real one; that too is a caveat.) A `fixed` sheet isn't drawn at all: its slot takes its first
`count` cards **in stored order**, so a card at position *i* appears in exactly the variants whose
count exceeds *i*. Upstream's colour balancing of common slots is recorded in the data and
deliberately **not** simulated. A **foil** sheet prices at the card's foil price and never falls
back to the regular one — that would be a different card's price.

**`caveats` is part of the answer.** Both responses generate their caveats server-side, in a fixed
order, each emitted only when it applies (so a caveat that *is* there always means something), and
they are meant to be **shown**: they are what stops an average or a lucky roll being read as a
promise. An EV always leads with "an average over many packs at today's market prices — no single
pack is worth this"; an opening always leads with "one simulated opening … a roll of the dice".
The rest name the with-replacement approximation, un-simulated colour balancing, unpriced cards
counted as $0 (with the priced share), and the sheets whose weight the catalog can't account for
(worst first, at most three named and the rest counted).

**Where the sheet data comes from.** MTGJSON's per-set `booster` maps, kept by the sealed sync's
booster pass (`api/src/mtgjson/boosters.rs` → `api/src/mtgjson/ingest/boosters.rs`) into three
tables rebuilt **wholesale** with `sealed_contents`, in the same transaction: `booster_configs`
(one row per `(game, set_code, code)` — the booster's `name`, its pack variants as a JSON
`[{ weight, slots: [[sheet, count], …] }]` list in upstream order — a zero-weight variant
dropped, and each variant's slots sorted by sheet name, since upstream states them as a JSON
object with no order to keep — and `total_weight`, Σ of the variants *we stored*, recomputed
rather than trusting upstream's `boostersTotalWeight` so the shares always sum to one), `booster_sheets` (one row per `(config, sheet name)` — the `foil`,
`balance_colors`, `allow_duplicates` and `fixed` flags, the sheet's `total_weight`, and its cards
as a JSON `[[card_id, weight], …]` list in **upstream order**, which a `fixed` sheet's slot depends
on), and `sealed_packs` (one row per `(game, product, config)` with the `quantity` one copy of the
product opens, nested box → pack references flattened at ingest). Only configurations some catalog
product actually opens are stored — the reads are product-keyed. A sheet's `total_weight` counts
every parsed card, **including** the ones our catalog couldn't resolve, which is exactly what makes
the unaccounted share knowable; a sheet whose every card dropped is still written as an empty list,
so a slot naming it reads as "we hold none of these" rather than as a missing slot. Row ids are not
stable across rebuilds and never reach the wire — the wire carries external ids and upstream's own
set/booster codes.

## Collection API contract

Per-user, **authenticated** (`Authorization: Bearer <access_token>`, via `AuthUser`),
game-namespaced under `/api/collection/{game}`. Every route is in the router's
`private` group, so responses are `Cache-Control: no-store` (per-user data is never
shared-cached). Ownership is always scoped to the token's user id, so one user can
neither read nor mutate another's collection. Card ids in the path are the **external**
card id (the same id the public catalog exposes); the handler resolves it to the
internal `cards.id` before storage (so a holding survives a catalog re-import). A
missing token is `401`; an unknown game/card is `404`. These endpoints are **per-user
rate limited** (issue #168, `ratelimit::user_rate_limit`, keyed by the token's user
id): a generous `general` quota covers reads/edits/batch lookups, a middle `analytics`
quota covers the whole-collection scans (`value-history`, `value-change`, `movers`, `breakdown`, the
exports, the `buildable/…` precon reads), and a tighter `import` quota covers the expensive import/CSV endpoints;
over-limit is `429` + `Retry-After` (and, being per-user, `no-store`).

A "holding" is `(user, game, card) → { quantity, foil_quantity }`; there is no row for
a card you don't own (setting both counts to zero deletes the row), so the table holds
only owned cards. Model: `entities/collection_item.rs` (`collection_items`, unique on
`(user_id, game, card_id)`, `user_id` FK → `users` `ON DELETE CASCADE`).

The collection also holds **sealed products** (issue #435) in the independent
`collection_product_items` table. Product ids on the wire are external TCGplayer ids;
the handler resolves them to `products.id` for storage so rows survive catalog re-syncs
(with the same one exception as the wish-list twin below: the sweep deleting a product
the feed reclassifies as a single card orphans the FK-less holding row, and every read —
including the paginated list's `total` — then skips it).
The UI exposes one quantity while preserving `foil_quantity` (foil sealed variants are
separate TCGplayer SKUs), and both counts zero deletes the row. Collection product routes
share their wire shaping, validation, pagination, and valuation with the wish list through
`handlers/shared/product_holdings.rs`, while each surface keeps its own SeaORM queries and
rows:

**A seat carries more than one number** (issue #595). Besides life it can hold `poison`,
`energy`, `experience`, and **commander damage keyed by the seat whose commander dealt it** — one
of the two ways a Commander game actually ends, and before this the pod that died to a commander
was logged as if it died to life loss. Four things follow from how it is modelled:

* **The counter rides the event, not the seat.** `life_events` gained one `counter` discriminator
  (defaulting to `life`, so every pre-existing row backfills correctly) and one nullable
  `source_player_id`. Nothing else changed, which means the finished-game gate, the 5000-change
  cap, the session write lock and the whole undo/replay contract apply to every counter without
  being written twice. `life_after` is the value *that counter* stood at afterwards.
* **`life` is still written in exactly two places.** It is the only counter denormalised onto the
  seat; the rest are folded out of the history. A commander-damage tap therefore does **not** move
  the target's life — it is a separate counter the player reconciles against life, exactly as at a
  real table, and moving it for them would double-count every hit already tapped in.
* **The fold is per `(seat, counter, source)` chain.** `replay.rs`'s `replay_seat` splits a seat's
  rows into chains and folds each from its own start (life from the seat's `starting_life`,
  everything else from `0`) within its own bounds (life may go negative, no other counter can;
  the rest cap at `999`). So 7 damage from one commander and 6 from another is never 13 from
  either — the number 21 is measured against — and undoing a poison tap leaves life and every
  other commander's damage exactly where they were.
* **The source link is orphan-tolerant**, like `deck_id` and `commander_card_id`. A seat removed
  mid-game cascades away with *its own* events, but the damage it dealt is the surviving seat's
  history and stays. Reads keep reporting the id; the SPA renders it as "a player who left" and
  offers no stepper for it.

**Which counters a game tracks is a session setting**, not a global one: `life_sessions.counters`
is a CSV of slugs (`life` implicit and never listed), defaulted from the format at creation — a
Commander pod opens with the damage matrix on, a Standard pod with nothing — copied by a rematch,
and editable afterwards. A write to a counter the session isn't tracking is a **422**: a value
recorded against a row the mat doesn't show would be invisible state, and for commander damage
that is the state deciding who won. Switching a counter **off** hides its row and **keeps** its
values (the SPA shows any counter that still holds one) — a display choice must not rewrite
history, which is also why an undo works on a counter the game has since stopped tracking.

**Reaching a lethal counter suggests, never finishes.** 21 commander damage from one source and
ten poison mark the seat as out on the mat and label it in the finish dialog. The server does not
close the game: a recorded result is immutable and counts towards the per-deck record, and the
last player standing still isn't reliably the winner.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/collection/{game}/products?page&page_size&set` | — | `Page<ProductHoldingEntry>`, most-recently-updated first (fixed recency sort, no `q`/`sort`), default page size 60 / max 200. Optional `set` restricts to one set code (an unknown/unheld code → empty page, `total` 0) — the set-scoped drill-in for the tiles below |
| `GET /api/collection/{game}/products/sets` | — | `{ data: ProductHoldingSet[] }` — every set the user owns sealed products in, **unpaginated**, newest set first (the catalog set's `released_at`, or the newest `released_at` among the set's held products when it has no `card_sets` row; date-less last; ties by code asc). Each is an aggregate tile; drill into one via `?set=<code>` on the flat list above |
| `GET /api/collection/{game}/products/summary` | — | `ProductHoldingSummary { unique_products, total_products, total_value_usd }`; value = regular×`usd` + foil×`usd_foil`, `null` when nothing owned is priced |
| `POST /api/collection/{game}/products/owned` | `{ ids }` | `{ data: { <external id>: { quantity, foil_quantity } } }`; unowned ids absent, > 500 ids `422` |
| `GET /api/collection/{game}/products/{id}` | — | `{ quantity, foil_quantity }`, zeros if not owned; unknown game/product `404` |
| `PUT /api/collection/{game}/products/{id}` | `{ quantity, foil_quantity }` | absolute-count upsert; both-zero deletes, negative/oversized `422`, read-only key `403` |

`ProductHoldingEntry = { product: Product, quantity, foil_quantity }`;
`ProductHoldingSet = { code, name: string | null, unique_products, total_products,
total_value_usd: string | null }` (a held-product-set tile, its aggregates scoped to the one
set, `name` null for a set with no `card_sets` row; drill into a set with `?set=<code>` on the
flat products list). Collection import/export remain card-only; value
history, the daily value change and movers include both card and sealed-product holdings. **Public sharing exposes these
sealed products** through read-only `/api/u/{handle}/{game}/products{,/summary,/sets}` mirrors of
the three authed reads above — handle-resolved + gated by the same per-game visibility flag as the
public card reads (a private/unknown handle → uniform 404), served from the CDN-cacheable
`public_holdings` group (ETag'd, `PUBLIC_HOLDINGS_CACHE`); the wish-list twin has no public
surface.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/collection/{game}?…&set&include_related&min_copies&max_copies&finish` | — | page of `CollectionEntry`, most-recently-updated first (`?page`/`?page_size`, default 60 / max 200) — `{ data, page, page_size, total, has_more }`. Optional `?set=<code>` scopes to one set (ANDed with `q`) — the per-set collection view; with `?include_related=true` the scope spans the set's whole **group** (root + related sub-sets), the collection mirror of the catalog's `include_related` (resolved via the same `group_set_codes`). `min_copies`/`max_copies`/`finish` narrow by how many copies are held — see **Copy-count filter** below |
| `GET /api/collection/{game}/summary?set&include_related` | — | `CollectionSummary` `{ unique_cards, total_cards, total_value_usd, bulk_value_usd }` (see below). Optional `?set=<code>` scopes the stats to one set; `?include_related=true` (with a set) spans the set's whole **group** (root + related sub-sets, same `group_set_codes` as the list) so the value matches the include-related browse view. Backs the scoped collection value shown next to the browse count (issue #119) |
| `GET /api/collection/{game}/value-history?range` | — | `{ data: CollectionValuePoint[] }`, oldest first, with separate card and sealed-product value lines (see below). No `range` = the full daily series; `7d`/`30d`/`1y`/`2y`/`3y`/`all` windows and downsamples like item price history; unknown range `422`. |
| `GET /api/collection/{game}/value-change?window` | — | `CollectionValueChange` `{ window, cards, sealed, total }` — the collection's **movement over a window**: each kind a `ValueChange` `{ as_of, value_usd, previous_usd, change_usd, change_pct }` giving the holdings' value at the newest captured snapshot and the signed difference from the window's baseline (see below). `window` takes the movers' tokens (`day`/`week`/`month`/`year`/`two_year`/`three_year`/`all_time`), defaults to `week`, is echoed in the response, and `422`s on anything else. A fixed window's baseline is `as_of - N` days carried forward; `all_time` measures each finish from its own earliest captured price. Cards and sealed products are anchored to their **own** newest snapshot; `total` sums the two and reports the later date. Quantity-weighted (the whole basket, unlike the movers' single-copy figures); a finish counts toward the movement only when priced at both anchors. All fields `null` when nothing owned has captured history; `change_usd`, `previous_usd` and `change_pct` are `null` when no capture reaches back to the baseline (the value is still reported). Analytics-cached per window and in the per-user `analytics` bucket like its siblings. Backs the delta lines under the landing's combined and cards "Total value" stats and the sealed section's "Products value" stat (`total`, `cards`, `sealed` respectively), all scoped by one shared window picked from any line's window tag; "Bulk value" carries none |
| `GET /api/collection/{game}/movers?window&min_price` | — | `CollectionMovers` keeps the card series and a parallel `sealed` series with the same windows — each contains its own five biggest single-copy price gainers/losers by `$` and by `%` (never scaled by the counts held) for 1d / 7d / 30d / 1y / 2y / 3y / all captured history (see below). An empty latest-day comparison retries from the previous available snapshot. No `window` = every window (the original response); an optional `window` (`day`/`week`/`month`/`year`/`two_year`/`three_year`/`all_time`) computes only that date range on demand — the requested window is populated for both the card and `sealed` series while the rest come back empty (the `as_of` reference dates are always returned); `min_price` = `1` (default)/`5`/`20`/`100` whole USD, the `%` lists' baseline floor (the market trends' vocabulary); unknown `window` or `min_price` `422`. |
| `GET /api/collection/{game}/breakdown?bulk_max_cents` | — | `HoldingBreakdown` — **where the collection's value sits** (issue #680): copies + estimated USD value by rarity, by colour-identity bucket, by card type and by finish, plus the ten most valuable holdings by **held** value (price × copies — not a single copy's price, which is the list's `sort=price`). Cards only (sealed products have none of these facets). The embedded `summary` is `/summary`'s own answer over the same rows, so every bucket is a slice of that total; `bulk_max_cents` sets the cutoff for its bulk slice exactly as it does there. `AuthUser` — a read-only key may call it. Rides the analytics response cache under the collection's holdings version + the price epoch + the UTC date (an edit through any handler invalidates it) and the per-user `analytics` bucket. See `HoldingBreakdown` below |
| `GET /api/collection/{game}/buildable/precons?page&page_size&q&set&include_related&type&sort` | — | `Page<BuildablePrecon>` — **what can I build** (issue #762): the game's precons ranked against the caller's collection. `BuildablePrecon = { precon: PreconDeck (the public browse tile, unchanged), total, owned, missing_count, missing_cards, nonbasic_total, nonbasic_owned, nonbasic_missing_count, share, missing_cheapest_usd, missing_unpriced_cards }`. Every count is **copies of the deck proper** — the command zone and mainboard (the copies `card_count` and the tile price count; **never the sideboard**), over cards still in the catalog. The list is folded **by gameplay identity** (oracle id, else name) over any printing, its regular and foil rows combined (a precon row is one finish); `owned` is per card `min(copies held — any printing, both finishes — , copies the list runs)`, summed; `missing_count = total − owned`; `missing_cards` the distinct cards short. The `nonbasic_*` trio is the same over the cards that are **not basic lands** (`decks::is_basic_land_type_line` — the front type line carries both "basic" and "land": the five basics, snow basics, Wastes). `share` (0–1, four decimals) is `nonbasic_owned / nonbasic_total` — **basic lands never inflate it** — or `owned / total` for a list of only basics. `missing_cheapest_usd` is each missing copy at the card's **cheapest printing** anywhere (else the cheapest printing the list runs — the needed list's `cheapest_usd` rule), over the missing cards that have a price: an unpriced missing card is **counted** in `missing_unpriced_cards`, never valued at $0, and the field is `null` — never `"0.00"` — when nothing missing is priced or nothing is missing. The supply is the **whole collection** — the caller's own decks' demand is not subtracted. Filters are the public browse's own (`q` every word a name substring, `set` + `include_related`, `type` — one `filtered_query`, so the ranking can't hold a different set of decks than the browse); a precon with no deck-proper card in the catalog is left out. `sort=share` (default): the exact non-basic fraction, highest first, then fewest missing copies, name, slug; `sort=cost` (cheapest to finish): complete lists first, then lists whose missing cards are all priced by that cost, then lists whose cost is a floor (an unpriced missing card) by the floor and fewest unpriced cards, then lists none of whose missing cards is priced (`missing_cheapest_usd: null` — no floor, never read as $0) by fewest unpriced cards — ties by share, name, slug; any other `sort` is `400`. Paging is the browse's (default 60, max 200, clamped). Rides `analytics_cache` (Collection surface: holdings version, price epoch, UTC day; the params and the precon catalog's version — `MAX(precon_decks.id)` — in the key), over a per-process memo of every precon folded by identity (keyed on that version and the price epoch). `AuthUser` (a read-only key reads it), no-store, **Analytics** class; unknown game `404` |
| `GET /api/collection/{game}/buildable/precons/{slug}` | — | `BuildablePreconDetail { summary: BuildablePrecon, data: NeededCard[], totals: NeededTotals }` — one precon's **missing cards**: `summary` is its ranking row (same fold, same numbers — tested equal), `data` the shortfall as the **needed list's own rows** (`decks::precon_shortfall_rows`: the `needed_rows` fold with the precon's deck proper as the only demand, `card` mode, unscoped `sum`) — by name, `required` the list's copies, `owned` the copies held (any printing, both finishes), `needed` the shortfall, `held_usd` priced as the list holds the card (its finishes), `cheapest_usd` at the cheapest printing, `decks` **always `[]`** (a precon is no deck of yours; its internal id never reaches the wire). `totals.copies` / `cards` / `cheapest_usd` / `cheapest_unpriced_cards` **are** the summary's `missing_count` / `missing_cards` / `missing_cheapest_usd` / `missing_unpriced_cards`. The supply is the whole collection. Computed per request (one precon is bounded), not cached. `404` (`preconstructed deck not found`) for an unknown slug, before any collection read; unknown game `404`. `AuthUser`, no-store, Analytics class |
| `GET /api/collection/{game}/buildable/precons/{slug}/buy-list` | — | `BuyList` — the same missing cards as bulk-buy rows through `handlers::shared::buy_list` (`decks::buy_list_from`, the needed buy list's shaping): each card's missing copies as `quantity` at the printing the list runs most, `foil_quantity` always `0` (the fold keeps no finish — pick it at the store), `tcgplayer_id` `null` when TCGplayer doesn't list it; never any products; capped at 500 rows (`truncated`, `total_cards`). `404` for an unknown precon. `AuthUser`, no-store, Analytics class |
| `GET /api/collection/{game}/sets` | — | `{ data: CollectionSet[] }`, newest set first — the sets the user owns cards in, each the catalog `Set` shape plus owned aggregates (see `CollectionSet` below). Powers the collection's per-set landing (mirrors the catalog's game → sets view) |
| `GET /api/collection/{game}/sets/{code}/drops?q&min_copies&max_copies&finish&page&page_size` | — | the signed-in user's **owned** cards in a drop-grouped set (e.g. Secret Lair), grouped by **Secret Lair drop** and **paginated by drop** — `{ data: CollectionDropGroup[], page, page_size, total, has_more }` where `CollectionDropGroup = { slug, title, card_count, cards: CollectionEntry[] }` and `total` counts drops. The collection mirror of the catalog's set-drops endpoint (owned cards only, each carrying its owned counts); a drop the user owns nothing in is absent, cards not in the snapshot fall into a trailing `"Other"` group. `404` if the set isn't drop-grouped (use `has_drops`); optional `q` filters, dropping now-empty drops |
| `GET /api/collection/{game}/sets/{code}/subtypes?q&min_copies&max_copies&finish&page&page_size` | — | the signed-in user's **owned** cards in a set, grouped by **sub-type** (card treatment) and **paginated by sub-type** — `{ data: CollectionSubtypeGroup[], page, page_size, total, has_more }`, `CollectionSubtypeGroup = { slug, title, card_count, cards: CollectionEntry[] }`, `total` counts sub-types. The collection mirror of the catalog's `/subtypes` endpoint (owned cards only, each carrying its owned counts); a sub-type the user owns nothing in is absent. Any set works (no drop-table gate; the SPA gates on `has_subtypes`); optional `q` filters, dropping now-empty sub-types |
| `GET /api/collection/{game}/cards/{id}` | — | `{ quantity, foil_quantity }` — the owned counts for one card (zeros if not owned) |
| `PUT /api/collection/{game}/cards/{id}` | `{ quantity, foil_quantity }` | `{ quantity, foil_quantity }` — sets the **absolute** counts (not a delta); both zero removes the card; a negative or oversized (`> 1_000_000`) count is `422`. Upserts on the unique key (a concurrent first-add that loses the race falls back to an update) |
| `POST /api/collection/{game}/cards/{id}/adjust` | `AdjustQuantitiesRequest { quantity_delta?, foil_quantity_delta? }` (signed ints, each defaults to `0`) | `{ quantity, foil_quantity }` — the **resulting** counts. The PUT's additive twin: moves the counts **by** the deltas, atomically (`{ "quantity_delta": 1 }` adds one; `{ "quantity_delta": -1, "foil_quantity_delta": 1 }` is a regular→foil correction in one call). A removal **saturates at zero** (removing 3 of 1 leaves 0, no error); both counts reaching zero deletes the row; a removal on an unheld card is a successful no-op answering zeros (nothing written). `422` for both deltas zero, a delta magnitude `> 1_000_000`, or a resulting count `> 1_000_000` (nothing written). Same `404`s, `WritableUser` gate (read-only key `403`), General rate class and analytics-cache bump as the PUT. One transaction whose first statement is the write (`INSERT … ON CONFLICT DO UPDATE SET quantity = CASE …` / a plain `UPDATE` for a pure removal), so concurrent adjusts never lose an update on SQLite or Postgres — `handlers/shared/holdings_adjust.rs` |
| `POST /api/collection/{game}/owned` | `{ ids: string[] }` | `{ data: { [externalId]: { quantity, foil_quantity } } }` — batch owned counts for the given cards, **owned cards only** (unowned ids are absent, so nothing owned → `{ "data": {} }`). Blank/duplicate ids are trimmed away; **> 500 ids** is `422`. A `POST` (not a `GET` query) so a big browse page's id list can't blow the request-line length behind a proxy. Powers the owned-count badges overlaid on the public browse grids |
| `POST /api/collection/{game}/import` | `{ provider, source, mode }` | **`202`** `ImportJob` `{ job_id, status: "queued" }` — enqueues a one-off import (runs async; poll the job below). Validated synchronously: `422` for an unknown provider / unparseable source; `503` if too many imports are queued. `provider` is `"archidekt"` or `"moxfield"`; `source` is a collection URL or bare id; `mode` ∈ `overwrite`/`replace`/`merge` (see below). Always one-off — nothing about the source is remembered |
| `POST /api/collection/{game}/import/csv?mode=` | raw file body (`text/csv`) | **`200`** `ImportSummary` — import an uploaded collection export, sniffing the shape from the content: **Mythic Tools** (an `Amount` column — checked first, since its export also carries a Scryfall ID; rows take their Scryfall ID when present, else Set Code + Collector Number), **ManaBox** (a `ManaBox ID` column — also checked before Archidekt, since its export carries a Scryfall ID too and spells its finish `Foil`; same id-else-set+number rows, `Quantity` as the count, and a missing `Foil` column is refused), **Archidekt** (a Scryfall ID column, plus Finish + Quantity), **Moxfield** (no card id — Count + Edition + Collector Number + Foil, resolved against the catalog by set + collector number; `Proxy=True` rows are skipped), or — when no CSV header matches — a **plain-text card list** (`2 Sol Ring (C21) 263 *F*`), so a `.txt` export imports here too. Runs **synchronously** (no upstream fetch → no job/rate-limiter): parses, reconciles per `?mode` (`overwrite`/`replace`/`merge`), returns the summary directly (its `provider` reflects the detected shape). Body is bounded by a route body limit (`MAX_CSV_UPLOAD_BYTES`, 16 MB) → `413` if larger; `422` for a bad mode / unreadable content / one missing a required column / a body matching no supported format / an empty upload |
| `POST /api/collection/{game}/import/text?mode=` | raw text body (`text/plain`) | **`200`** `ImportSummary` — the same import from **pasted** text rather than a file (issue #572: Mythic Tools is a phone app, where copying an export out beats saving it and finding it in a file picker; ManaBox, issue #669, is the same case). Identical sniffing, validation, body limit, quota class and response as `import/csv` — a pasted card list *and* a pasted CSV both work, so the client never asks the user to name their format. `422` when nothing was pasted or the text holds no readable card lines |
| `GET /api/collection/{game}/import/jobs/{job_id}` | — | `ImportJob` `{ job_id, status, progress?, summary?, error? }` — poll an import job. `status` ∈ `queued`/`running`/`complete`/`error`; `progress` (`ImportProgress = { fetched, total? }` — provider rows fetched so far + the provider-reported total, absent until the first page reports it) present only while `running`; `summary` (an `ImportSummary`) present on `complete`, `error` message on `error`. `404` for an unknown job or another user's |
| `GET /api/collection/{game}/export?format=` | — | **`text/csv`** download (`Content-Disposition: attachment; filename="tcglense-{game}-collection-{format}.csv"`) of the whole collection in a provider shape — `?format=archidekt` (default) or `moxfield`. Unpaginated; one row per non-empty finish bucket (a card owned in both finishes yields a Normal/regular row **and** a Foil row), name-sorted. The inverse of the CSV upload, and a re-importable round trip (see **Export** below). `422` for an unknown `format` |
| `GET /api/collection/{game}/cards/export?q&set&include_related&sort&dir&min_copies&max_copies&finish&format` | — | the **whole result set** of the owned-card listing above, streamed as a `text/plain` attachment with the real owned counts (foil copies on a ` *F*`-tagged line) — the collection twin of the catalog's search export; see **Search export** in the catalog section. `422` malformed `q`/`sort`/copy-count filter/`format` |

`CollectionEntry = { card: Card, quantity: number, foil_quantity: number }` — `card` is
the full catalog `Card` shape (reusing the shared `CardResponse`).

**Copy-count filter** (issue #677 — "which cards do I own more than four of?", "which
playsets am I one short of?"). Three optional params on every holdings *listing* — the flat
list, the by-drop and by-sub-type views, the `.txt` card export, and the public `/api/u/…`
mirrors of each — for both twins:

| Param | Meaning |
|---|---|
| `min_copies=<n>` | keep only holdings with **at least** `n` copies |
| `max_copies=<n>` | keep only holdings with **at most** `n` copies |
| `finish=any\|regular\|foil` | which counter the bounds read: `any` (default) is the regular + foil **total** — the same key `sort=quantity` orders on; `regular` / `foil` read that one counter **and require at least one copy of it**, so `finish=foil` alone is "every card I hold a foil of" |

So `min_copies=5` is the trade fodder, `min_copies=1&max_copies=3` the playsets to finish,
`finish=foil&min_copies=4` the foil playsets. Both bounds are inclusive and non-negative; a
negative bound, `max_copies < min_copies`, or an unknown `finish` is `422` (like a malformed
`q`). The filter is **not** a `q:` leaf and never will be: the search compiler is shared with
the public, CDN-cached catalog listing and must not learn per-user state — `is:foil` in `q`
matches the *catalog's* finishes, which is why `finish=` exists. It lives on the shared
`ListParams` and is resolved once (`resolve_holdings_list` → `CopyFilter`, applied inside
`collection_query`/`wishlist_query`), so the export and the grouped views inherit it and can't
disagree with the grid. The three params are silently ignored by the public catalog routes,
which don't read them (a `security_tests/collection.rs` case pins that).

`CollectionSummary = { unique_cards, total_cards, total_value_usd, bulk_value_usd }`
(`api/src/handlers/shared/holdings.rs`): distinct cards owned, total copies (regular +
foil), an estimated USD value (regular copies at `usd`, foil at `usd_foil`, a 2-dp string,
`null` if nothing owned is priced), and a **bulk slice** — `bulk_value_usd` is the value
of just the finishes priced **under $1 each** (the low-value commons/uncommons), a 2-dp
string; `"0.00"` when something is priced but none of it is bulk, `null` when nothing owned
is priced.

`CollectionValuePoint = { date, value_usd, sealed_value_usd }`: `value_usd` is the card
holding value and `sealed_value_usd` is the sealed-product holding value, each as a 2-dp USD
string or `null` until that holding kind has a captured price on/before the day. Both lines
share the union of their snapshot dates and independently carry their last captured prices
forward. Each revalues the user's **current** quantities across every captured historic date,
regardless of when the holding was added. Quantity changes before today are not stored, so the
graph intentionally answers what the current basket would have been worth at historic prices,
not what the user actually owned on each date.

`CollectionValueChange = { window, cards, sealed, total }`, each kind a
`ValueChange = { as_of, value_usd, previous_usd, change_usd, change_pct }`
(`api/src/handlers/collection/value_change.rs`): the collection's movement over `window` (the
requested token echoed; `week` when absent). Per holding kind, `as_of` is the newest
`YYYY-MM-DD` snapshot across the user's held items of that kind (cards and sealed products are
captured on independent cadences, so each is anchored on its own; `total.as_of` is the later of
the two) and the baseline is picked exactly as the movers pick theirs: a fixed window's is the
calendar day `as_of - N` (1 / 7 / 30 / 365 / 730 / 1095), **carried forward** — an item's
baseline price is its newest snapshot at or before that day, so a capture gap never blanks the
figure — and `all_time`'s is each finish's own earliest captured non-null price, so a newer
printing is measured across all of *its* history. `value_usd` is the current basket
at `as_of`, each held finish valued at its newest snapshot at or before `as_of` (an item whose
feed stopped keeps its last captured price, as in the chart and the movers), quantity-weighted
(regular copies × `usd`, foil copies × `usd_foil`); `change_usd` is the signed `Σ (price_now − price_prev) × copies` over the
finishes priced at **both** anchors — a printing whose history began inside the window is worth
its price but did not *gain* it within the window (the movers apply the same both-anchors rule;
the value-history chart is where such a step shows) — so `previous_usd = value_usd − change_usd`
by construction
and `change_pct = change_usd / previous_usd × 100` (`null` on a zero baseline). Every money
field is `null` for a kind with nothing priced — `as_of` is still reported whenever that kind has
any captured history, and all five fields are `null` only when nothing of that kind is held or
nothing held has any captured history; `change_usd`/`previous_usd`/`change_pct` alone are `null`
when no held finish has a capture reaching back to the baseline (history shorter than the window)
— the SPA then shows the value without a delta rather than a fabricated `0.00`. An unchanged
capture is an honest `"0.00"`. Each window caches independently under the same holdings/price
version keys; the SPA passes the one window its lines share (picked from any line's tag,
persisted per device, opening on a week).
`total.as_of` is donated only by a kind that contributed a value, so it always names a capture
one of the reported figures was measured to.
Like value history and the movers this re-prices the **current** basket: quantity history is not
reconstructed, and the figures ride the snapshot day while the landing's totals beside them are
the live summary, so on a day the capture lags the live prices the two can differ by that lag.

`CollectionMovers = { as_of, day_as_of, min_price_usd, day, week, month, year, two_year,
three_year, all_time, sealed }`:
`as_of` is the newest `YYYY-MM-DD` price snapshot across the user's priced card holdings, or
`null` when none has history. `day_as_of` is the date used by the 1d comparison: normally
`as_of`, but when that comparison has no non-zero movers it retries from the previous
available snapshot and, when the retry finds movement, reports that date instead (a retry
that also finds nothing keeps `day_as_of` at `as_of`; the `%` lists never trigger it — they are
a subset of the `$` movers — but the retried window carries them). Every window is a required
`CollectionMoverList = { gainers, losers, pct_gainers, pct_losers }`: `gainers`/`losers` are
ordered by the single-copy price change, `pct_gainers`/`pct_losers` by percent change (then the
bigger cent change, then the lower id — the market trends' order) among owned finishes whose
baseline price is at least `min_price_usd` (the requested `?min_price=` floor as a 2-dp USD
string, `"1.00"` by default, on the empty answer too); each list is capped at five. A
`CollectionMover` is
`{ card, quantity, foil_quantity, foil, price_now, price_prev, change_usd, change_pct }`.
`sealed` is an independent `CollectionSealedMovers` with its own
`as_of`, `day_as_of`, and the same seven window keys; its lists contain
`CollectionSealedMover` rows with `product` in place of `card`. Singles and sealed products
do not compete in one ranking; the SPA switches between the two series. The three prices are
2-dp USD strings and `change_pct` is null when the baseline price is zero.
The optional `?window=<day|week|month|year|two_year|three_year|all_time>` scopes the whole
computation to one date range: only that window's lists are ranked (for both series) and the
rest are returned empty, so a landing that only ever shows its default window seeks ~two
anchors per held item instead of ten and skips the all-time earliest-price scan. `as_of` /
`day_as_of` (and their `sealed` counterparts) are computed regardless of window, so the panel
still renders; omitting the param keeps the original all-windows response for API-key
consumers. Each `(window, min_price)` pair caches independently under the same holdings/price
version keys. The SPA passes the active window and floor (the window selector and the `%` floor
then fetch on demand and cache per key, while the Singles/Sealed and `$`/`%` switches stay
client-side toggles because both series and both rankings ship together).
Movement is the price change of **one copy** of an owned finish — never multiplied by the
user's counts (`quantity`/`foil_quantity` ride along as context only). A holding owned in
both finishes is represented by the finish whose single-copy price moved the most over the
window (ties prefer regular) — in the `%` lists, by the qualifying owned finish whose price
moved the most in percent, so the two rankings can show one holding at different finishes;
`foil` says when the reported `price_now`/`price_prev`/
`change_usd` are the foil printing's. Fixed windows carry forward the latest snapshot at or
before their calendar baseline
measured back from `as_of`; the 1d fallback alone measures from `day_as_of`. A finish
is a candidate only when both endpoints have a price. `all_time` instead compares each finish
with its own earliest non-null captured price, so a newer catalog item is not excluded by an
older item's history (that earliest price is also what the `%` floor is judged on). A holding
kind with no captured history has null `as_of` / `day_as_of` and twenty-eight empty arrays,
independently of the other kind.

`HoldingBreakdown = { summary, rarity, color, card_type, finish, top, unpriced_cards }`
(`api/src/handlers/shared/breakdown.rs`, issue #680): `summary` is a `CollectionSummary`; the
four facets are `BreakdownBucket[] = { key, cards, copies, value_usd }[]` — distinct held
cards, held copies, and their estimated USD value (a 2-dp string, `null` when none of them is
priced) — listing **non-empty buckets only**, each facet a partition of the same rows so its
values sum to `summary.total_value_usd` and its copies to `summary.total_cards`. Keys:
`rarity` uses Scryfall's spelling (`common`/`uncommon`/`rare`/`mythic`/`special`/`bonus`,
`unknown` for a card with none), in that order then alphabetically with `unknown` last;
`color` is `white`/`blue`/`black`/`red`/`green` for a mono-coloured identity, `multicolor` for
two or more colours, `colorless` for none, in WUBRG-then-multicolour-then-colourless order;
`card_type` is the type line's **first card type** past the supertypes, lower-cased
(`creature`, `land`, … — an artifact creature files under `artifact`; the front face of a
multi-faced line; `other` when the line names none), most valuable bucket first (then most
copies, then key); `finish` is `regular` / `foil`, each counting **only that finish's**
copies (a card held in both is in both). `top: TopHolding[] = { card: Card, quantity,
foil_quantity, value_usd }[]` ranks by held value — `usd × quantity + usd_foil ×
foil_quantity` over the finishes the card is priced in — highest first, at most ten, ties by
internal id; a holding with no priced held finish never ranks and is counted in
`unpriced_cards` instead (so a small total can be told from an unpriced one). A price counts
only for a finish that is actually held. The SPA's labels/swatches for the keys are
`web/src/lib/holdingBreakdown.ts`.

`CollectionSet` is the catalog `Set` shape (`code`, `name`, `set_type`, `released_at`,
`card_count`, `icon_svg_uri`, `parent_set_code`, `has_drops`, `drop_noun`, `has_subtypes` — the
last derived from the user's *owned* cards in the set) plus owned aggregates:
`owned_cards` (distinct owned), `owned_copies` (regular + foil), `owned_value_usd`
(estimated USD value, same semantics as the summary's `total_value_usd`, scoped to the one
set, `null` if none priced), and `owned_bulk_value_usd` (the set-scoped bulk slice — value
of just the finishes priced under $1 each; `"0.00"` when priced-but-none-bulk, `null` when
nothing owned in the set is priced). Built by `build_collection_sets`
(`handlers/shared/holdings.rs`, generic over `HoldingCounts` and shared with the wish
list), which aggregates owned holdings per `set_code` — dressing each with its `card_sets` metadata
(falling back to the card's own `set_name` when the set row is missing) — and orders newest
set first.

`CollectionDropGroup = { slug, title, card_count, cards: CollectionEntry[] }` is the
collection mirror of the catalog's `DropGroupResponse` (owned cards only, each carrying its
counts); the `.../sets/{code}/drops` handler reuses the shared generic `group_into_drops`
(generic over the grouped item, so it folds `(collection_item, card)` pairs) and paginates
by drop in memory. `CollectionSubtypeGroup` is the same shape for the `.../sets/{code}/subtypes`
handler, which reuses the sibling `group_into_subtypes` over the same pairs. The batch/import `POST`s, the `PUT`s, and the saved-source `DELETE` need
CORS `POST`/`PUT`/`DELETE` (all in the allow-list alongside `GET`); in dev/prod the SPA is
same-origin so CORS isn't exercised, but a direct cross-origin call needs it. (An origin in
`CORS_ALLOWED_ORIGINS` — the packaged app — is also allowed `PATCH`, may reuse a
preflight for 10 minutes (`Access-Control-Max-Age: 600`), and never gets credentials.)

The **owned-count badges** (issue #85) reuse the same stacked-cards / sparkles chip the
collection grid shows (`components/cards/OwnedCountBadge.vue`): while signed in, the
catalog browse grids (all-cards, a set — flat or by-drop — and a card's other printings)
overlay each owned card with its total + foil counts. The web side looks up the visible
page's ids via `useOwnedCounts` (gated on auth, empty while signed out) — splitting them
into batches of ≤ 400 under the server cap (so even a big drop-grouped "Other" page never
trips the 422) and merging the results — and `CardGrid` renders the badge for any card
present in the map.

### Import / sync

Two more bulk writers ride this engine's `merge` without a provider: `POST /api/decks/{game}/{deck_id}/collection` and `POST /api/decks/{game}/precons/{slug}/collection` (the Decks and Preconstructed decks contracts) — "I bought this", added on top of what is owned through `collection_import::merge_holdings`, so they inherit the foil-★ fold and the one-transaction apply described below.

`handlers::collection` + the `collection_import` module pull a collection from an external
provider **server-side** (via the shared `AppState.http` client) and reconcile it into
`collection_items`. Because the provider enforces a strict request cap (Archidekt ≈20
req/min), an import of a large collection takes minutes, so it runs **asynchronously**: the
handler validates synchronously, enqueues a background job (`collection_import::jobs`), and
returns `202` + a `job_id`; the SPA polls the job-status route until `complete`/`error`.
Imports run **one at a time** (a job waiting for the slot reports `queued`), and a
**per-provider** `RateLimiter` (`collection_import::rate_limit`'s `ProviderLimiters`, one
limiter per provider — Archidekt + Moxfield both 20/min ⇒ one request every 3s for now,
tunable independently) throttles **every** request to that provider across all imports (so
one provider's spacing/back-off never stalls another's). If the provider still returns
**`429`**, the fetch **backs off** that provider's limiter by at least a minute (honoring a
larger `Retry-After`, capped at 5 min) so all imports for *that provider* pause, then
retries the same page — giving up (`503`) after a few attempts.

Providers are dispatched by a `Provider` enum (Archidekt + Moxfield + Mythic Tools +
ManaBox — the last two **file/paste-only**, with no public API to fetch from, so they exist
to label an import and pick parse rules; everything that fetches gates on
`network_import_enabled()` first). Each network provider fetches + parses to normalized `(external_card_id, foil, quantity)`
holdings; the provider-independent engine aggregates by card (`(uid, foil)` — the same
printing can span several provider rows), resolves each `external_card_id` to
`cards.external_id` (for both providers that's the Scryfall id: Archidekt's `card.uid`,
Moxfield's `card.scryfall_id`) in chunked `IN` lookups, skips unmatched cards, then applies
the chosen `ReconcileMode` in one transaction (atomic `ON CONFLICT` upserts + keyed
deletes).

The **file upload / paste** path (`collection_import::csv_import` + `text_list` +
`execute_file_import`, behind both `import/csv` and `import/text`) is a second *source* of
the very same holdings. It sniffs the shape from the content, in order:

* **Mythic Tools** — identified by an `Amount` column (no other service spells its
  quantity column that way, and its export also carries a Scryfall ID, so this must be
  checked before Archidekt). Each row takes its Scryfall ID when present and falls back to
  Set Code + Collector Number when not, so one export can yield both keyed shapes. At least
  one card key **and** the `Finish` column are required — the app lets the user choose export
  columns, and a missing finish would file a foil collection as regular copies (the same
  refusal Moxfield's `Foil` column gets, for the same reason).
* **ManaBox** (issue #669) — identified by its `ManaBox ID` column (the app's own row id;
  nothing else writes one, and the id itself is never read). Also checked before Archidekt:
  its export carries a Scryfall ID too, and read as Archidekt it was refused for spelling
  its finish column `Foil` rather than `Finish` — the first thing the default phone
  scanner's users hit. Same rows as Mythic Tools (Scryfall ID when present, else
  Set code + Collector number), `Quantity` as the count, `Foil` (`normal` / `foil` /
  `etched`) as the finish, **shared parser** (`csv_import::parse_id_or_pair_rows`, told
  apart only by the provider it reports and the finish column a refusal names). A missing
  `Foil` or `Quantity` column is refused. `Condition` / `Language` / `Purchase price` are
  ignored for now (the natural feed for holding lots later, #594).
* **Archidekt** — a Scryfall ID column (only Scryfall ID / Finish / Quantity are read).
* **Moxfield** — no card id: Count / Edition / Collector Number / Foil, plus optional Name
  for unmatched labels and Proxy to skip proxies.
* **A plain-text card list** — the fallback when no CSV header matches, so a genuine CSV
  never silently degrades into it. The grammar (`collection_import::text_list`) is one line
  per holding — `2 Sol Ring (C21) 263 *F*` — with the `4x` quantity spelling, `(SET)` or
  `[SET]` printing keys, and `*F*` / `*E*` / `[foil]` / `[etched]` markers all accepted;
  blank lines, `#` comments and non-card lines (a deck export's section headers) are
  skipped. It is **shared with the deck importer**, which layers section tracking on top,
  so a pasted list means the same thing in both surfaces.

Rows carrying no card id pre-resolve to external ids by `(set_code, collector_number)` in
per-set chunked lookups, with unmatched rows keeping a readable `"Name (set #num)"`
placeholder that surfaces in the summary sample. A text line that names **no** printing at
all resolves to the newest catalog printing of that exact name (`released_at` desc, id desc,
NULLs last, **excluding foil-`…★` variant objects** — the same shared rule the deck importer
uses); a line that *did* name a printing never takes that fallback, so an unmatched
`(set, number)` stays unmatched rather than silently importing different art at a different
price.

The `…★` exclusion is load-bearing, not tidiness: a star shares its base's name *and* release
date and is ingested second, so it wins the id tie-break — and `consolidate` folds a star
holding onto its base **as a foil**, which would turn `4 Sol Ring` into four foils at foil
prices. Naming the star explicitly (`4 Sol Ring (SLD) 741★`) still resolves it, through the
pair lookup.

Every path is defensive (the `csv` crate handles quoting/escaping, a leading BOM is
stripped, a non-UTF-8 body is rejected, rows are capped at `MAX_IMPORT_ROWS`, per-field
length bounds, and the finish is keyed off the shared foil rules — which know each
service's "not a foil" spelling, `Normal` for Archidekt, `Nonfoil` for Mythic Tools and
`normal` for ManaBox).
All yield `Vec<FetchedHolding>` and then run the exact same
aggregate/resolve/reconcile/apply engine — but with no upstream fetch, so no rate limiter
or job, reconciling inline in the request (the handler bounds the body with a route-scoped
`DefaultBodyLimit`).

`ImportSummary = { provider, mode, total_rows, distinct_cards, matched_cards,
unmatched_cards, unmatched_sample, regular_copies, foil_copies, removed_cards }`. Import
jobs live in-memory in `AppState.imports` (lost on restart; the client just re-imports).
**Every import is one-off**: nothing about the source is stored, so there is no saved link
and no re-sync endpoint — an import states its own provider, source, and mode (the
incremental "smart" sync and the `collection_sources` table it hung off were removed;
`m..072` drops the table). All four providers are MTG-only. **Moxfield's live URL import
is currently disabled** (`Provider::network_import_enabled()` returns `false` pending an
approved `MOXFIELD_USER_AGENT`): the handlers reject a Moxfield URL import with a `422`
pointing at the upload/paste tabs, and the web import dialog greys Moxfield out in the
link picker — see `docs/tradeoffs.md`. Archidekt is fetched at `https://archidekt.com/api/collection/{id}/?page={n}`
(25 rows/page, capped at `MAX_IMPORT_ROWS`); the id is validated all-digits. Moxfield is
fetched at `https://api2.moxfield.com/v1/collections/search/{id}?pageNumber={n}&pageSize=100`
(paged on the envelope's `totalPages`, same row cap; `isProxy` rows skipped); the id is
validated against the base64url charset, and it sends the approved `MOXFIELD_USER_AGENT`
when configured (Moxfield's bot wall only serves approved clients — a `403` maps to a clear
"needs an approved User-Agent" error). Either way the URL is built host-side from the
validated id, so there's no SSRF surface.

### Export

`GET /api/collection/{game}/export` (`handlers::collection::export`) is the inverse of the
CSV upload: it streams the signed-in user's whole collection as a CSV shaped like a genuine
**Archidekt** or **Moxfield** export (`?format=`, default Archidekt), so it round-trips —
re-uploading an exported file reproduces the same holdings. It reuses the collection list's
`owned_with_cards` base query (unpaginated — an export is the entire collection; a holding
whose catalog card row is gone is skipped, as every other read does), name-sorts, and writes
one row **per non-empty finish bucket** (regular `quantity` + foil `foil_quantity` become up
to two rows per card). The `csv` crate handles quoting/escaping (Moxfield quotes every
field, Archidekt only when needed) with RFC 4180 CRLF terminators, matching the real files.

Because a holding only stores two counts, the export fills the provider columns we don't
track with the neutral values a fresh export uses — Condition `NM`/`Near Mint`, Language
`EN`/`English`, blank Purchase Price/Tags, `Alter`/`Proxy` `False` — and the Archidekt-only
`Multiverse Id`/`MTGO ID` columns (which the catalog never ingests) as `0`, exactly as
Archidekt does for a card it can't map. Card metadata comes from the joined `cards` row: the
foil finish is `Foil`/`foil` (regular is `Normal`/blank, both of which the importer reads
back as non-foil), the round-trip key is the `Scryfall ID` column (Archidekt) or the
`Edition` (set code) + `Collector Number` pair (Moxfield), and the derived Archidekt columns
map our stored data — colour letters → full names (`W` → `White`), `cmc` → an integer-when-
whole Mana Value, and the `type_line` split into `Types`/`Sub-types`/`Super-types` on the em
dash. See `docs/tradeoffs.md` for the field-omission rationale.

## Wish list API contract

Per-user **wish list** (issue #167) — the cards a user wants to buy. Same auth, id
resolution, and holding semantics as the collection (bearer `AuthUser`, private
`no-store` group, external card ids resolved to internal, `(user, game, card) →
{ quantity, foil_quantity }`, both-zero deletes the row) over its **own, fully
independent table**: `entities/wishlist_item.rs` (`wishlist_items`, unique on
`(user_id, game, card_id)`, `user_id` FK → `users` `ON DELETE CASCADE`). There is
**no import layer** (scoped out by the issue), and the wire shapes are the
**same DTOs the collection returns** (`CollectionEntry`/`CollectionSummary`/
`CollectionSet`/`CollectionDropGroup`/quantities — hoisted into
`handlers/shared/holdings.rs`), so the `owned_*` field names read as "wanted" here.
(The summary/set DTOs still carry the `bulk_value_usd` / `owned_bulk_value_usd` fields,
but the wish-list UI shows only the **total** value — a wish list is a shopping list, so
only what it costs matters — and ignores the bulk slice.) The **card** routes below each
mirror their collection twin exactly (params, ordering, errors, caps):

| Method & path | Mirrors |
|---------------|---------|
| `GET /api/wishlist/{game}?q&sort&dir&set&include_related&min_copies&max_copies&finish&page&page_size` | the collection list (most-recently-updated first, Scryfall `q`, set/group scope, the **copy-count filter** — read on the wanted counts) |
| `GET /api/wishlist/{game}/summary?set&include_related` | the collection summary (unique / copies / value of what's wanted) |
| `GET /api/wishlist/{game}/breakdown` | the collection breakdown (issue #680): what buying the list costs by rarity / colour / type / finish, and the ten most valuable wanted lines by wanted value — the same `HoldingBreakdown` shape and fold over `wishlist_items`; no `bulk_max_cents` on the SPA side (a wish list has no bulk preference), though the param is accepted. Cached under the wish list's **own** holdings version (`analytics_cache::HoldingsSurface::Wishlist`, bumped by every wish-list card write), so a wish-list edit invalidates it and a collection edit doesn't; same `analytics` rate bucket |
| `GET /api/wishlist/{game}/sets` | the collection per-set aggregates (sets holding wishlisted cards, newest first, counts + value) |
| `GET /api/wishlist/{game}/sets/{code}/drops?q&min_copies&max_copies&finish&page&page_size` | the collection by-drop view (`404` if the set isn't drop-grouped) |
| `GET /api/wishlist/{game}/sets/{code}/subtypes?q&min_copies&max_copies&finish&page&page_size` | the collection by-sub-type view (any set; the SPA gates on `has_subtypes`) |
| `POST /api/wishlist/{game}/counts` `{ ids }` | `POST .../owned` (batch counts, listed cards only, > 500 ids `422`) — named `/counts` because a wish list doesn't track ownership |
| `GET /api/wishlist/{game}/cards/export?q&set&include_related&sort&dir&min_copies&max_copies&finish&format` | `GET /api/collection/{game}/cards/export` (the streamed `.txt` search export with real wanted counts; filename `tcglense-{game}-wishlist-…`) — see **Search export** in the catalog section |
| `GET /api/wishlist/{game}/buy-list?q&set&include_related&sort&dir&min_copies&max_copies&finish` | **no collection twin** (you don't buy what you own) — the **shopping list** behind "Buy all" (issue #292): `BuyList = { cards: BuyListCard[], products: BuyListProduct[], total_cards, total_products, truncated }`, where a `BuyListCard` is `{ card_id, name, set_code, collector_number, quantity, foil_quantity, tcgplayer_id: number \| null }` and a `BuyListProduct` `{ product_id, name, quantity, foil_quantity }` (`product_id` is the sealed product's external id, its TCGplayer id). The card rows are the listing's own query (same params, resolved through `resolve_holdings_list` + `wishlist_query`), so "buy what's on screen" is the filtered grid; the wanted **sealed products** ride only an *unfiltered* request (no `q`/`set`/copy-count filter — "buy the whole list"), since every card filter is a card filter. Capped at **500** card rows + one page (200) of products, `truncated` + the totals say what was cut (a holding whose card row is gone is excluded from the rows *and* the count, so `truncated` only ever means the cap). Rows, not store URLs: the stores and their bulk-entry link spellings (TCGplayer mass entry by product id, MTG Mate's decklist search by pasted list) are the SPA's `lib/bulkBuy.ts` — a CLI builds its own link off the same rows. A read (`AuthUser`), `no-store`, in the per-user limiter's **Analytics** class like the export |
| `GET /api/wishlist/{game}/cards/{id}` | the single-card counts read (zeros if absent) |
| `PUT /api/wishlist/{game}/cards/{id}` `{ quantity, foil_quantity }` | the absolute-count upsert (both-zero deletes, negative/oversized `422`) |
| `POST /api/wishlist/{game}/cards/{id}/adjust` `{ quantity_delta?, foil_quantity_delta? }` | the additive adjust (same shared core: saturates at zero, both-zero deletes, no-op/oversized/over-max `422`, resulting counts back) — bumps the wish list's own analytics holdings version like its PUT |

The wish list additionally holds **sealed products** (issue #364) —
`(user, game, product) → { quantity, foil_quantity }` over its own, fully independent
`entities/wishlist_product_item.rs` (`wishlist_product_items`, unique on
`(user_id, game, product_id)`, `user_id` FK → `users` `ON DELETE CASCADE`). This is
independent from the collection's matching product surface introduced by issue #435.
`{id}` is the external (TCGplayer) product id, resolved to the internal `products.id` on
write so a row survives catalog re-syncs (the daily TCGCSV sweep upserts sealed products
in place; its one delete — a product the feed reclassifies as a single card — orphans the
FK-less holding row, which every read then skips — the paginated list excludes it from
its `total` too, so the pager, the rows, and the summary all agree); both
counts zero deletes the row. The wire keeps the shared two-count
`{ quantity, foil_quantity }` shape (foil sealed variants are separate TCGplayer SKUs),
but the UI exposes a single **Quantity** and preserves an existing foil count. Both
surfaces use `ProductHoldingEntry` (`{ product: Product, quantity, foil_quantity }`),
`ProductHoldingSummary` (`{ unique_products, total_products, total_value_usd }`), and
`ProductHoldingSet` (the held-product-set tile) from `handlers/shared/product_holdings.rs`:

| Method & path | Returns |
|---------------|---------|
| `GET /api/wishlist/{game}/products?page&page_size&set` | `Page<ProductHoldingEntry>`, most-recently-updated first (fixed recency sort, no `q`/`sort`), `page`/`page_size` default 60 max 200. Optional `set` restricts to one set code (unknown/unheld code → empty page, `total` 0), the drill-in for the tiles below |
| `GET /api/wishlist/{game}/products/sets` | `{ data: ProductHoldingSet[] }` — every set the user wants sealed products in, **unpaginated**, same grouping/order as the collection `products/sets` above (newest set first; date-less last; ties by code asc); each an aggregate tile drilled into via `?set=<code>` on the flat list |
| `GET /api/wishlist/{game}/products/summary` | `ProductHoldingSummary { unique_products, total_products, total_value_usd }`; value = regular×`usd` + foil×`usd_foil` (market prices; msrp never used); `total_value_usd` null when nothing wanted is priced; no set scope, no bulk split |
| `POST /api/wishlist/{game}/products/counts` `{ ids }` | `{ data: { <external id>: { quantity, foil_quantity } } }` — batch wanted counts for the product-tile badges; un-wanted ids absent (never zero); > 500 ids = `422` |
| `GET /api/wishlist/{game}/products/{id}` | the single-product wanted counts (`CollectionQuantities`; zeros if absent, `404` unknown game/product) |
| `PUT /api/wishlist/{game}/products/{id}` `{ quantity, foil_quantity }` | the absolute-count upsert (both-zero removes, negative/oversized `422` before product resolution, read-only key → `403`) |

The wish list and collection never read or write each other's card or product rows
(pinned by security tests); browse-grid badges on each surface come from its own batch
counts route.

**Public wish-list sharing (issue #493).** A wish list can be made public independently of
the collection, through a separate per-`(user, game)` flag (`wishlist_is_public`, a new column
on the same `collection_visibility` row — the collection's `is_public` twin). The authed toggle
mirrors the collection's:

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/wishlist/{game}/visibility` | — | `WishlistVisibility { public, handle }` — whether this game's wish list is public + the caller's handle (null until a username is set). Defaults `public: false` when no row exists. `AuthUser` |
| `PUT /api/wishlist/{game}/visibility` | `{ public? }` | `WishlistVisibility` — flip the flag. Enabling public **requires a username first** (a public wish list is addressed by handle) — else **409** (the SPA prompts the username step). `WritableUser`, so a read-only key is 403. Touches only the wish-list flag, never the collection's sharing or landing display prefs on the same row |

When public, a read-only view of the owner's wanted cards **and** sealed products is served,
handle-resolved under a static `wishlist` segment (`/api/u/{handle}/wishlist/{game}...`, which
outranks the `{game}` capture in axum, like `decks`), gated on `wishlist_is_public` — a
private/unknown handle is a uniform **404** (no oracle). These mirror the authed reads above
(and the public collection reads' cache policy: CDN-cacheable + ETag'd `public_holdings`, except
the body-keyed `/owned` POST which is `no-store`):

| Method & path | Mirrors the authed |
|---------------|--------------------|
| `GET /api/u/{handle}/wishlist/{game}` | `GET /api/wishlist/{game}` |
| `GET /api/u/{handle}/wishlist/{game}/summary` | `.../summary` |
| `GET /api/u/{handle}/wishlist/{game}/sets` | `.../sets` |
| `GET /api/u/{handle}/wishlist/{game}/sets/{code}/{drops,subtypes}` | `.../sets/{code}/{drops,subtypes}` |
| `GET /api/u/{handle}/wishlist/{game}/products{,/summary,/sets}` | `.../products{,/summary,/sets}` |
| `POST /api/u/{handle}/wishlist/{game}/owned` `{ ids }` | `.../counts` (show-ghosts overlay; `no-store`) |

The public **profile** (`GET /api/u/{handle}`) gains a `wishlists: PublicGameSummary[]` array
alongside its `games` (public collections); a user who has shared **only** a wish list still
resolves (200), and the profile 404s only when nothing — no public collection, wish list, or
deck — is shared.

## Decks API contract

Per-user **decks** (issue #363) — build and organise decks of cards for a game.
Authenticated (`Authorization: Bearer <access_token>`, via `AuthUser` reads /
`WritableUser` writes), game-namespaced under `/api/decks/{game}`, in the router's
`private` group (so every response is `Cache-Control: no-store` and per-user rate
limited). Unlike the collection / wish list (one implicit list per `(user, game)`), a
user has **many** decks, so the routes nest a `{deck_id}` and add CRUD verbs. Card ids in
a path are the **external** card id, resolved to the internal `cards.id` on write (so a
deck card survives a catalog re-import — same as the collection).

A deck is three tables: `entities/deck.rs` (`decks` — the deck row, carrying `name`,
`description`, `format` (free text on the wire; the SPA's create/edit dialogs offer the
curated format list from `web/src/lib/legality.ts` with a "Custom…" free-text escape
hatch, and the deck views map whatever string is stored to a legality key client-side —
issue #557), a nullable `folder_id`, and an `is_public` flag), `deck_section.rs`
(`deck_sections` — the Archidekt-style categories a deck's cards are filed into, one row per
`(deck, name)`, ordered by `position`, each with an `is_maybeboard` flag putting it outside
the deck proper — issue #570), and `deck_card.rs` (`deck_cards` — one row per
`(deck, card, section)`, the same two-count `{ quantity, foil_quantity }` shape as a holding
so it reuses the shared valuation/summary machinery; both counts zero deletes the row). Decks
are grouped at the deck level into `deck_folder.rs` (`deck_folders`). All four cascade-delete
from `users`; deleting a deck cascades its sections + cards (and its `deck_snapshots`,
issue #764), and deleting a folder **ungroups**
its decks (`folder_id → NULL`) rather than deleting them.

**Ownership.** A `deck_card`/`deck_section` has no `user_id` — it hangs off `deck_id` — so
every deck-scoped route first proves the parent deck belongs to the token user; a deck (or
folder/section) that isn't the caller's is a **404** (never 403 — no existence oracle over
deck ids), matching the public-sharing surface.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/decks/{game}` | — | `{ data: Deck[] }` — the user's decks, most-recently-updated first (not paginated; a user has few decks). Each `Deck = { id, game, name, description, format, folder_id, is_public, card_count, color_identity, commanders, value_usd, created_at, updated_at }` (`card_count` = total copies across all sections **except maybeboards**, so it agrees with the deck page's own `summary.total_cards`; `color_identity` + `commanders` are the derived facets below; `value_usd` = the estimated USD value at the same grain, through the same valuation as the deck page's `summary.total_value_usd` — `null` when nothing in the deck is priced, never `"0.00"`) |
| `POST /api/decks/{game}` | `{ name, description?, format?, folder_id? }` | `DeckDetail` — creates a deck **seeded with the default sections** and returns its full detail. `422` blank/oversized name or over the per-game cap (1000); `404` if `folder_id` isn't one of the caller's folders |
| `POST /api/decks/{game}/from-opening` | `{ product_id, seed, copies?, name? }` | `DeckFromOpeningResponse { deck: DeckDetail, opening: DeckOpeningSummary }` — save a **simulated sealed opening** as a new deck (issue #763; `WritableUser`, so a read-only key is **403**; **Import** rate class). The server re-runs `GET /api/games/{game}/products/{product_id}/open?seed&copies` through the same core (`catalog::product_opening_pool` — same loader, bounds and SplitMix64 stream) so the pool is that response's cards, card for card, folded per card and finish into `{ quantity, foil_quantity }` (a foil-sheet pull is a foil copy). The deck is private, loose and format-less (no Limited/Sealed format exists), with two sections: an empty `Mainboard` and `Pool` (`is_maybeboard: true`) holding the pool — so `summary`, every analysis read and add-to-collection skip it until cards are moved across. `description` records the run ("Simulated opening of N × <product>, seed S — one seeded roll …, not the contents of a real copy …") and warns that the cards are not owned. `name` defaults to `"<product> pool"`. `opening: { product_id, product_name, seed, copies, pool_copies, note, caveats }` — `note` is the fixed qualification (`POOL_NOTE`), `caveats` the `/open` run's own, verbatim; show both. Nothing touches the collection. `seed` is **required** (`422` without — a seedless save would store a roll nobody saw); `copies` defaults to 1. `404` unknown game/product; `422` before anything is drawn for no booster data, `copies` 0, past 36 packs / 1200 cards, a blank/oversized `name` or a missing `seed`; `422` after the draw but before anything is written for an opening that dealt nothing the catalog holds or the per-game deck cap |
| `POST /api/decks/{game}/import` | `{ provider, source, contents, format, name, auto_categorize }` | `DeckImportResponse { deck: Deck, provider, total_rows, matched_cards, unmatched_cards, unmatched_sample }` — creates a new deck from exactly one source: a public deck URL/id (`source`; Archidekt live import) or uploaded file text (`contents`; Archidekt CSV or Moxfield CSV/plain text). `deck` is the lightweight list header; load `GET /api/decks/{game}/{deck_id}` for sections/cards. The unused source fields are `null`. Explicit provider categories/boards become deck sections. `auto_categorize` defaults to `true` when omitted and files generic Mainboard rows into the matching preset type section; set it to `false` to preserve Mainboard exactly. `422` for malformed/empty/zero-match sources or more than 2000 source rows; nothing is created on failure |
| `GET /api/decks/{game}/{deck_id}` | — | `DeckDetail` — the full deck: metadata, the owner handle, a value summary, every section in order, and every card (returned whole — a deck is bounded — so the SPA groups `cards` by `section_id`). `404` if not the caller's |
| `GET /api/decks/{game}/{deck_id}/export?format=archidekt\|moxfield\|moxfield-text` | — | Owner-scoped deck-list download. `archidekt` (default) and `moxfield` return CSV; `moxfield-text` returns a sectioned plain-text list. Regular and foil quantities are separate rows, and sections round-trip through each format — a text section header the plain-text grammar would misread (a leading quantity like `2 Drops`, a leading `#`, or edge `~ / : [ ]` characters) is emitted wrapped in one bracket pair (`[2 Drops]`), which the importer strips back off verbatim. Two text-format caveats: line breaks inside a section name flatten to spaces, and a name that reduces to a standard board alias (`Deck`, `Considering`, …) re-imports as that board. `404` if not the caller's |
| `POST /api/decks/{game}/{deck_id}/copy` | — | `Deck` — **duplicate one of your own decks** (issue #674): a new private deck named `"<name> (copy)"`, filed in the **same folder** as its source, carrying every section (name, order, maybeboard flag) and every card (regular + foil counts) verbatim — the clone `POST /api/u/{handle}/decks/{deck_id}/copy` makes, without having to publish first. Returns the list header (like an import); load `GET /api/decks/{game}/{deck_id}` for the copy's cards. Goes through the same `insert_deck_with_cards` seam as the public and precon copies (deck cap, one transaction, chunked insert stated once). `WritableUser` (read-only key **403**); `404` if the deck isn't the caller's; `422` at the per-game deck cap (1000) |
| `GET /api/decks/{game}/{deck_id}/diff/{other_id}` | — | `DeckDiff` — **what changed between two of your decks** (issue #674). Both must be the caller's (either foreign is the uniform **404**, never 403); a deck against itself is an empty diff. `AuthUser` — a read-only key may call it. Folded by card **name** across every printing and both finishes (`decks::analysis::fold_by_name`'s identity — the bracket's and the mana base's), so a printing swap is not a change and a playset split across two arts is one card; a card whose copies match but whose regular/foil split moved is reported apart as `finish`. `cards` + `summary` are the deck-wide fold over the **deck proper** (maybeboards excluded — a card under consideration isn't a change to the deck) where a card moved between sections nets to nothing; `sections` is the per-section view, matched by section name, base order first then the other deck's extra sections, listing only sections with something to report (a move shows as removed from one and added to the other, which is what happened there). See the DTO below |
| `GET /api/decks/{game}/{deck_id}/snapshots` | — | `{ data: DeckSnapshotSummary[] }` — **the deck's snapshots** (issue #764), newest first, without their contents. `DeckSnapshotSummary = { id, label (string \| null), origin ("manual" \| "auto" \| "assistant"), card_count (copies in the deck proper at capture — the list's `card_count` grain), created_at }` — `auto` is a restore's undo, `assistant` the automatic snapshot the MCP deck-editing tools take before an assistant's edit (label "Before an assistant's edit"; never taken by any REST route — [MCP server](#mcp-server)). At most 25 `manual` + 5 `auto` + 5 `assistant` per deck, each automatic kind pruning only its own oldest. `AuthUser`; `404` if the deck isn't the caller's |
| `POST /api/decks/{game}/{deck_id}/snapshots` | `{ label? }` (send `{}` for none) | `DeckSnapshotSummary` — **freeze the deck's sections and cards as they are now** (origin `manual`). The label is trimmed, blank = `null`, at most 100 characters (`422` over). `422` when the deck already keeps **25 manual snapshots** ("delete one first" — a manual snapshot is never pruned), or when the capture fails the payload's own validation ("this deck can't be snapshotted (…)" — in practice only a deck raced past the 200-section cap), so nothing is ever stored that the read could not decode. Never bumps the deck's `updated_at`. `WritableUser` (read-only credential **403** `read_only_credential`); `404` foreign deck |
| `GET /api/decks/{game}/{deck_id}/snapshots/{snapshot_id}` | — | `DeckSnapshotDetail { snapshot: DeckSnapshotSummary, deck: DeckDetail, missing: DeckSnapshotMissingCard[] }` — **the snapshot read as a deck**: `deck` is the `GET /api/decks/{game}/{deck_id}` shape built from the snapshot's sections and cards against the live catalog (summaries, card payloads, maybeboard split all the deck page's own). Its header (`id`, `name`, `format`, `description`, `folder_id`, `is_public`, `handle`, `created_at`) is the deck's **current** one — a snapshot holds contents only — and `updated_at` is the snapshot's `created_at`; section ids are **synthetic negatives** that only tie `cards[].section_id` to `sections[]` (never a live section id). A card the snapshot holds whose catalog row has since gone is absent from `deck` and listed in `missing` as `{ name, section, quantity, foil_quantity }` (named from the snapshot). `AuthUser`; `404` for a foreign deck, an unknown snapshot, or **another deck's snapshot** (even another deck of the caller's) — all `"snapshot not found"` once the deck is the caller's |
| `GET /api/decks/{game}/{deck_id}/snapshots/{snapshot_id}/diff` | — | `DeckSnapshotDiff { snapshot, diff: DeckDiff, missing }` — **what changed since the snapshot**: the `…/diff/{other_id}` fold (`decks::diff::diff_decks` — by card name, finish-only changes apart, maybeboards per section only) with the **snapshot as `base`** and **the deck now as `other`**, so `added` = in the deck now but not the snapshot, `removed` = in the snapshot but no longer in the deck (`diff.base.id` and `diff.other.id` are both the deck's id). `missing` as above — those cards can't be compared. `AuthUser`; same `404`s as the read. General rate class, like the deck diff |
| `POST /api/decks/{game}/{deck_id}/snapshots/{snapshot_id}/restore` | — (send `{}`) | `DeckSnapshotRestore { deck: Deck, restored: DeckSnapshotSummary, undo_snapshot: DeckSnapshotSummary, restored_cards, skipped: DeckSnapshotMissingCard[] }` — **roll the deck back to the snapshot**: one transaction (`touch_deck` first) that takes an **automatic snapshot of the current state** (`undo_snapshot`, origin `auto`, label `Before restoring “<label>”`, or `Before restoring the snapshot of <date>` for an unlabelled one and `Before restoring the automatic snapshot of <date>` for an `auto` or `assistant` one, so undoing a restore never nests labels — restore it to undo), then replaces the deck's sections (order, names, maybeboard flags; positions compacted to `0..n`) and cards (regular + foil counts, per section) with the snapshot's. **Cards and sections only**: the deck keeps its id and its current name, format, description, folder and sharing. A card that no longer resolves is **skipped and reported** in `skipped`, never a failed restore. `restored_cards` = copies written back (every section, maybeboards included). The undo snapshot prunes the oldest `auto` ones to keep 5 (never the one being restored; `assistant` and `manual` snapshots untouched) and is never refused at the manual cap. `deck` is the list header through `deck_header` (fresh `updated_at`). `422` (nothing written) when the undo snapshot is refused as the take's is. `WritableUser` (read-only **403**); same `404`s as the read. A stored payload that fails to decode is a `500` on the read, the diff and the restore — the restore before anything is written |
| `DELETE /api/decks/{game}/{deck_id}/snapshots/{snapshot_id}` | — | `204` — delete one snapshot (either origin). The deck is untouched. `WritableUser` (read-only **403**); same `404`s as the read |
| `POST /api/decks/{game}/{deck_id}/collection` | — | `CollectionAddSummary { cards, regular_copies, foil_copies, skipped_cards }` — add every card of the deck **to the caller's collection, on top of what they already own** ("I bought this"): the deck proper plus its sideboard, maybeboards skipped (the same split `needed` and the deck's own `summary` make — a card under consideration wasn't bought). The write is the collection importer's own `merge` (`collection_import::merge_holdings`, the provider-less half of `reconcile_holdings`), never a loop over the per-card `PUT`: a foil-★ variant folds onto its base as foil, a printing in two sections is one holding, and it is one all-or-nothing transaction. **Additive and not idempotent by design** — a second call records a second copy of everything, which is why the SPA confirms first. `cards` counts distinct printings and `skipped_cards` the distinct cards whose catalog row has gone since (the same unit, so the two add up to what the deck listed; zero for anything built since the last sync). `WritableUser` (a read-only key is **403**); `404` if the deck isn't the caller's; `422` when the deck has nothing outside its maybeboards, or more than the engine's 100k-row ceiling. Shares the per-user **`Import`** rate-limit bucket (10/min) with the CSV/paste import, since it runs the same engine |
| `GET /api/decks/{game}/{deck_id}/odds` | `conditions` (required), `sections?`, `cards_seen?` | `DeckGroupOdds` — **group draw odds** (issue #763): the exact chance (no simulation) that every condition holds after `cards_seen` cards from the library, plus the whole `curve` over 1..min(30, library) and each condition's own odds. The library is the stats read's (`default_library_section_ids` / `?sections=`, derived from `rules::deck_zone`); `command_zone_copies` says how many copies sit in the command zone outside it (never drawn, in no group). The command zone is out of the library **by default**, unless `sections` names it — the first caveat follows the library actually used (the default's "the command zone is not in the library", or "the `sections` override put the command zone in the library, so its cards count as drawn"). **The `conditions` grammar:** up to **4** conditions joined by `;`, each `<min>[-<max>]:<group>` — `min` "at least", `min-max` "between, inclusive" (`min`/`max` 0–**8**, `max ≥ min`, a bare `0` refused as vacuous) — where a group is `lands` (the composition's land test), `role:<role>` (`ramp`, `card_draw`, `removal`, `board_wipe`, `counterspell`, `tutor`, `recursion`, `protection` — the roles read's `matches_role`), `section:<name>` (exact, else case-insensitive when unique; an unknown name is `422` listing the deck's sections) or `cards:<name>\|<name>…` (≤ **20** card names, each ≤ 200, matched case-insensitively across printings against a card's full name **or either `//` half** — `rules::own_names`, so "Fire" counts "Fire // Ice", a double-faced card answers to its front face, and a Secret Lair reversible `Name // Name` printing to its card's name; a row is in a group once however many of the group's names it answers to). The count leads so a name may contain `:`; a `;`, `\|` or backslash inside a name is escaped with a single backslash (so a literal backslash is written as two). One value rather than repeated keys because the query extractor does not collect repeated keys. Example: `?conditions=2:lands;1:role:ramp&cards_seen=3` (URL-encoded). Each `conditions[]` echoes its `group` (a `kind`-tagged object), `label`, `min`/`max`, the `copies` it resolved to in the library, its own `probability`, `unmatched_names` (a cards group's names no library card answers to) and `is_floor`. **A role group is a floor** — the role grammar declines when unsure, so the true odds can only be higher: `is_floor` is set and `caveats` (never empty; the first is the library note) say so; a role group takes **no `max`** (an upper bound would undo the floor — `422`). Every bound is a `422` before anything is computed: no/too many conditions, a count out of range, a malformed piece, an unknown role, too many names, `cards_seen` outside 1–30 (refused, unlike `/stats`' clamp; it is still clamped to the library size), a non-numeric section id. Exact maths: the library is partitioned into disjoint classes by group-membership bitmask and a multivariate-hypergeometric DP runs over them with each condition's count capped at its threshold (`max + 1` with a max) — nothing per-copy, worst case ~10⁴ states. `404` if not the caller's. Same `Analytics` bucket as the siblings |
| `GET /api/decks/{game}/{deck_id}/stats` | — | `DeckAnalytics` — the deck's copy-weighted composition and its draw odds (issue #596). `deck` folds the deck **proper** (maybeboards excluded) and `library` folds only the sections a player would shuffle; `?sections=1,2` overrides which those are (`?sections=` = none, omitted = `default_library_section_ids`, which is everything that isn't a maybeboard, command zone, or sideboard). `odds` is the hypergeometric P(≥1 copy) for `?card=<name>` (default: the most-copied), returned as the whole `curve` over 1..min(30, library) so a client can scrub without another request. `404` if not the caller's; `422` for a non-numeric section id. Analytics, group odds, legality, bracket, tokens, mana, roles, goldfish, pricing, combos and suggestions share the per-user `Analytics` rate-limit bucket (30/min), not the general one — each folds every card in the deck |
| `GET /api/decks/{game}/{deck_id}/legality` | — | `{ data: DeckLegality \| null }` — the deck's verdict against its own `format` (issues #557/#596), evaluated over the deck proper. `issues` hold one entry per **card** — printings folded by gameplay identity (oracle id, else name), so a Secret Lair reversible `Name // Name` printing counts with its card toward the copy limit and the restricted count, and the issue carries the plain name — while `card_statuses` keep one chip per printing. `data` is **null** when the format isn't legality-tracked — that means "nothing to evaluate", never "illegal". `404` if not the caller's |
| `GET /api/decks/{game}/{deck_id}/bracket` | — | `{ data: DeckBracketEstimate \| null }` — where the deck sits on Wizards' 1–5 **Commander bracket** ladder, estimated from its cards over the deck proper. `data` is **null** unless the deck's format normalises to `commander` — the one format the ladder is defined for. `404` if not the caller's |
| `GET /api/decks/{game}/{deck_id}/tokens` | — | `DeckTokens { tokens: DeckToken[], unchecked_count }` — the tokens and emblems the deck's cards make, over the deck proper: what a player brings to a game *besides* the deck. Read off the catalog's per-card token relations (Scryfall `all_parts`, stored in `cards.token_parts`), never inferred from rules text. One entry per distinct token — grouped by the token printing's own `oracle_id`, so a Treasure referenced under a dozen per-set ids is one entry and Wurmcoil Engine's two same-named Wurms stay two — carrying `card` (the newest referenced printing, `null` when none is in the catalog; `name`/`type_line` still describe it), `sources` (the deck's cards that make it, by name, capped at 20) and an exact `source_count`. Ordered most-made first. **No count of tokens to bring:** nothing upstream separates "create a Treasure" from "create X Treasures", so the response states cards, not tokens. `unchecked_count` is the deck's cards whose catalog row predates the column (NULL, not `[]`) — while it is non-zero the list is a floor, not the whole answer. `404` if not the caller's |
| `GET /api/decks/{game}/{deck_id}/roles` | — | `DeckRoles` — the deck's **card roles** (issue #671): how many pieces of ramp, card draw, removal, board wipes, counterspells, tutors, recursion and protection it holds, read off each card's rules text over the deck proper (maybeboards out, command zone in — a commander that draws is draw). One grammar per role (`handlers/decks/analysis/signals/roles.rs`, sharing its clause grammar with the bracket's signals; the tutor *is* the bracket's reader), every predicate declining when unsure, and every counted card handed back so a number can be audited. Every format gets an answer — the roles are a deckbuilding vocabulary, not a format's rule. `404` if not the caller's; shares the `Analytics` rate-limit bucket |
| `GET /api/decks/{game}/{deck_id}/mana` | — | `DeckManaBase` — the deck's **mana base** (issue #670): per colour, the pips its spells demand against the sources its library produces, judged by Frank Karsten's 2022 source counts, with a plain verdict (`"Short 2 black sources: …"`). **Demand** is the deck a player casts from — the shuffled library **plus** the command zone (a commander's own pips count) — and **supply** is the library alone (a commander is never a source for the 99); maybeboards and sideboards are in neither. The zone split borrows both of `rules`' answers, like the deck list's facets: which sections are the zone is `deck_zone`'s, and whether the zone leads this deck's format is `format_leads_with_command_zone`'s — so in a format with no command zone the cards in the seeded `Commander` section supply mana like the rest of the 60. Colours include `C` (an Eldrazi's `{C}` is a real requirement). Hybrid, Phyrexian and `{2/C}` pips ride `hybrid_pips` and are never counted against a colour. `table_size` (40/60/80/99) is the format's stated deck size when it has one (Commander → the 99-card column, however few cards are in it yet), else the nearest to `deck_size`. Always answers — never `null`; an empty deck has an empty `colors`. `404` if not the caller's |
| `GET /api/decks/{game}/{deck_id}/goldfish` | — | `GoldfishHand` — shuffle the library and deal an opening hand (issue #596). Stateless and seeded: `?seed=` (u32; omitted = a fresh one, echoed back), `?mulligans=` (London — each reshuffles and owes one card to the bottom), `?bottom=<card ids>` (at most one per mulligan, each must be in the hand), `?draws=` (the draw step, clamped to the library), `?opening=` (default 7), `?sections=` as above. The same URL always deals the same cards. The shuffled library is capped at 20,000 cards (a deck row's counts are caller-controlled and the shuffle materialises one slot per copy, so a bigger one is refused rather than allocated). `404` if not the caller's; `422` for a parameter out of range, a library too large to shuffle, or a bottomed card that isn't in hand |
| `GET /api/decks/{game}/{deck_id}/pricing` | — | `DeckPricing` — **where the deck's money is** (issue #672): every row of the deck **proper** (maybeboard rows are neither listed nor counted) priced as held, most expensive first, each carrying the cheapest priced printing of its card **at that row's own finish split** — what `PUT …/cards/{id}/printing` would land on — and the saving. `total_usd` is the deck detail's `summary.total_value_usd`, not a second fold of it (same rows, same `Valuation` accumulator), `cheapest_total_usd` is that total minus `saving_usd`, and `null` always means **unpriced**, never `"0.00"`. Three bounded queries; nothing goes per copy. This read writes nothing, so a read-only key may call it — the swap it suggests is the existing `WritableUser` printing write, and "swap all" is that same write batched client-side. `404` if not the caller's |
| `GET /api/decks/{game}/{deck_id}/combos` | — | `DeckCombos` — **the combos in the deck** (issue #683): which Commander Spellbook combos the deck **proper** can assemble (`combos`, fewest pieces first then most-played, capped at 100 with `combo_count` exact) and which it is exactly **one card short** of (`almost`, most-played first, capped at 50 with `almost_count` exact). Read off the synced combo database (`combos` + `combo_pieces`, keyed by **oracle id** — any printing counts), never inferred from rules text. "Held" is decided once: maybeboards out, sideboards and the command zone in; a piece flagged `must_be_commander` counts only from the command zone of a format that leads with one (`rules::deck_zone` + `rules::format_leads_with_command_zone`, the pair the facets borrow — in a 60-card format nothing is ever the commander, so a combo needing one is unreachable there and listed in neither list); a piece wanting more copies than held is short; a **template** ("any free sacrifice outlet", a Scryfall query this app can't run) always counts as one missing card, so a combo with one is never reported complete. `almost` is filtered to the commander's colour identity where the format leads with a command zone (a deck can't add its way to a colour). `available: false` means **no combo data has been synced** (or `COMBOS_SYNC_ENABLED=false`) — an empty list is then "unknown", never "none". `source` / `source_url` carry the attribution Commander Spellbook asks for. `404` if not the caller's |
| `GET /api/decks/{game}/{deck_id}/suggestions` | — | `DeckSuggestions` — **cards you already own that the deck could play** (issue #684): every card in the caller's collection that is legal in the deck's format, inside its colour identity, and not already in the deck (any section, maybeboards included), ranked by EDHREC's **global** popularity (`cards.edhrec_rank` — unranked cards are never listed) and grouped by the role each fills through the roles read's own grammar, with the deck's current count per role beside it. The colour identity is the facets' rule over the loaded deck — the command zone's when `format_leads_with_command_zone` and it holds a card, else the union over the deck proper (sideboard out) — and `null` when there is nothing to read one off, in which case **no colour filter applied**; `format_key` is `null` for an untracked format, in which case **no legality filter applied**; both are stated on the wire and in `caveats`, never implied. `candidate_count` is exact; only the `scanned_count` most popular (a cap of 500) are loaded in full and classified, and each list is capped. Memoised in the analytics cache under the holdings version, the price epoch, the day **and a fingerprint of the deck's rows**, so a deck edit misses rather than serving the pre-edit answer. It reads the caller's collection, so — alone among the analysis reads — it has **no public mirror**. `404` if not the caller's; shares the `Analytics` rate-limit bucket |
| `PUT /api/decks/{game}/{deck_id}` | `{ name, description?, format? }` | `Deck` — replace the deck's editable metadata (folder + sharing are their own routes) |
| `DELETE /api/decks/{game}/{deck_id}` | — | `204` — delete the deck (sections, cards and snapshots cascade) |
| `PUT /api/decks/{game}/{deck_id}/folder` | `{ folder_id }` | `Deck` — file the deck under a folder, or `null` to loosen it (`404` for a folder that isn't the caller's) |
| `PUT /api/decks/{game}/{deck_id}/visibility` | `{ public }` | `DeckVisibility { public, handle }` — enable/disable public sharing. Enabling **requires a username first** (a public deck is addressed by handle) — else **409** (the SPA prompts the username step). `WritableUser`, so a read-only key is 403 |
| `GET /api/decks/{game}/folders` | — | `{ data: DeckFolder[] }` — the user's folders (alphabetical), each `DeckFolder = { id, name, deck_count }` |
| `POST /api/decks/{game}/folders` | `{ name }` | `DeckFolder` — create a folder. `409` if the name already exists; `422` over the cap (500) |
| `PUT /api/decks/{game}/folders/{folder_id}` | `{ name }` | `DeckFolder` — rename |
| `DELETE /api/decks/{game}/folders/{folder_id}` | — | `204` — delete (its decks are ungrouped, not deleted) |
| `POST /api/decks/{game}/{deck_id}/sections` | `{ name, is_maybeboard? }` | `DeckSection { id, name, position, is_maybeboard }` — add a custom section (appended); `is_maybeboard` defaults to `false`. `409` duplicate name; `422` over the per-deck cap (200) |
| `PUT /api/decks/{game}/{deck_id}/sections/{section_id}` | `{ name?, position?, is_maybeboard? }` | `DeckSection` — rename, reposition, and/or move the whole section in or out of the deck proper (no card rows are touched) |
| `DELETE /api/decks/{game}/{deck_id}/sections/{section_id}` | — | `204` — delete a section, **moving its cards** to the deck's first remaining section (merging counts on a collision). `409` if it's the deck's only section (a deck must keep ≥ 1) |
| `PUT /api/decks/{game}/{deck_id}/sections/reorder` | `{ section_ids }` | `{ data: DeckSection[] }` — set the section order; `section_ids` must be exactly the deck's sections (`422` otherwise) |
| `PUT /api/decks/{game}/{deck_id}/cards/{id}` | `{ quantity, foil_quantity, section_id }` | `{ quantity, foil_quantity }` — set the absolute counts for a card in one section (both zero removes it there). `404` unknown deck/section/card, `422` negative/oversized |
| `PUT /api/decks/{game}/{deck_id}/cards/{id}/move` | `{ from_section_id, to_section_id }` | `{ quantity, foil_quantity }` — move a card between two of the deck's sections (merging counts on a collision) |
| `GET /api/decks/{game}/needed?mode=card\|printing&demand=sum\|max&deck_id=` | — | `NeededCards { data: NeededCard[], deck, totals }` — the **shopping list** (issues #499/#675): every card the caller's decks want more copies of than their collection holds, by name. `NeededCard = { card, needed, required, owned, decks, held_usd, cheapest_usd }`: `required` copies wanted (regular + foil, maybeboards skipped — a card under consideration isn't one to buy), `owned` in the collection, `needed = required − owned` (always > 0; covered cards are omitted), and `decks = { id, name }[]` naming every deck that wants it. `mode=card` (default) matches by gameplay identity — any printing you own covers any printing a deck wants, and `card` is the printing the decks want most; `mode=printing` matches the exact printing. **`deck_id=` scopes the list to one deck** — the cost to finish *it*: `deck` echoes `{ id, name }`, `required` becomes what that deck wants, and `needed` is its **share of the shortfall across every deck**, `min(required, every deck's demand − owned)`, so two decks that share one owned Sol Ring are both told they still need one rather than both claiming it (supply is never split per deck); `owned` and `decks` keep their game-wide meaning, and a card only the other decks want is absent. A `deck_id` that isn't the caller's is **404** (the deck routes' gate). **`demand=max`** (issue #762; `sum`, everything above, is the default; anything else is a `400`) is for a player who moves cards between decks: a deck's demand for a card is still the sum of its own rows (sections and printings add up), but decks fold by the **maximum** — unscoped, `required` is the hungriest deck's demand and `needed = required − owned` (four decks wanting one Sol Ring, one held: nothing needed); scoped to a `deck_id`, `required` is the deck's own demand and `needed = required − owned` — the deck judged on its own (copies move to it), **not** its share of a cross-deck shortfall. `owned`, `decks` and the matching `mode` are unchanged, and the per-copy prices too — `held_usd` / `cheapest_usd` charge the `max` shortfall at the same per-copy price as `sum`. **Money** (issue #675): `held_usd` prices the `needed` copies at the printings and finishes the decks hold — the decks' own demand valued as held (regular at `usd`, foil at `usd_foil`, over every contributing printing) charged per copy — and `cheapest_usd` at the card's cheapest printing anywhere in the catalog (the lower finish, folded foil-★ variants excluded, through `handlers::shared::cheapest`), `× needed`; each is `null` when nothing relevant is priced, never `"0.00"`. `totals = { cards, copies, held_usd, held_unpriced_cards, cheapest_usd, cheapest_unpriced_cards }` sums the entries (`null` when none carries the column) and counts the ones that don't, so a total is known to be a floor. Canonical USD strings; `AuthUser`, so a read-only key may read it; no-store |
| `GET /api/decks/{game}/needed/buy-list?mode&demand&deck_id` | — | `BuyList` (the wish list's shopping-list shape, issue #292) — **the same shortfall `…/needed` reports, as bulk-buy rows**: both handlers call the one `needed_rows` fold, so the same `mode`/`demand`/`deck_id` semantics, the same ownership gate (a foreign `deck_id` is 404), the same maybeboard exclusion. Each card's `needed` copies ride as `quantity` (`foil_quantity` is always `0`: the identity fold keeps no finish, and a bulk-entry page picks it), with the printing's `tcgplayer_id`; `products` is always `[]`. Capped at 500 rows (`truncated` + `total_cards`). Rows, not store URLs — the SPA's `lib/bulkBuy.ts` builds the TCGplayer mass-entry link and the MTG Mate paste from them, through the same dialog the wish list uses. `AuthUser`, no-store, per-user **Analytics** rate-limit class |
| `GET /api/decks/{game}/shared-cards?deck_ids=1,2,3` or `?folder_id=` | — | `SharedCards { data: SharedCard[], totals: { cards, copies_short }, deck_count, folder: { id, name } \| null }` — **cards shared across decks** (issue #762): the cards the caller **holds at least once** that **two or more** of the chosen decks run in more copies between them than the collection holds, by name. `SharedCard = { card, owned, required, short_by, decks: SharedCardDeck[] }`: `owned` copies held — **by gameplay identity (oracle id, else name), any printing, regular and foil together**; `required` copies the chosen decks run between them (each deck's rows summed — **maybeboards skipped, sideboards counted**); `short_by = required − owned` (always > 0); `card` the printing the decks run most. `SharedCardDeck = { id, name, quantity, card_ids }` — every contending deck by name, its copies, and the **external ids** of the printings it runs for the card (most copies first), so a deck page can mark its own row contended by matching `(deck id, card id)`. A card held zero times (a purchase: `…/needed`) or run by one deck only (a shortfall: `…/needed?demand=max`) is never listed. **Scope**: every deck of the game (default), `deck_ids` (comma-separated, ≤ 200, duplicates ignored) or `folder_id` — both is `422`, as is an empty, malformed or over-cap list; any `deck_ids` entry that isn't the caller's deck of this game is **404 `deck not found`** (never a partial answer), a folder that isn't theirs **404 `folder not found`**, a non-numeric `folder_id` `400`. `deck_count` is the scope's size (fewer than two decks answers `[]`); `folder` echoes a folder scope. `AuthUser` (a read-only key may read it), no-store, per-user **Analytics** rate-limit class; static `shared-cards` wins over `{deck_id}` like `needed` |
| `GET /api/decks/{game}/containing/{id}` | — | `{ data: CardDeckRef[] }` — the caller's decks containing the card — **any printing** of it (the `/prints` gameplay-identity rule) — most-recently-updated first, matching the deck list. `CardDeckRef = { deck: Deck, quantity, maybeboard_quantity, printings }`: `quantity` counts copies (regular + foil) in the deck **proper**, `maybeboard_quantity` the ones its maybeboards are only *considering* (an entry exists when either is positive, so a considering-only deck is named rather than hidden), and `printings = { id, set_code, collector_number, quantity }[]` (most copies first, maybeboard included) names the exact printings behind them, so a client can say when a deck runs a *different* printing than the one on screen. The card page's "In your decks" panel; static `containing` wins over `{deck_id}` like `needed`. `[]` when no deck holds it; `404` unknown game/card |
| `PUT /api/decks/{game}/{deck_id}/cards/{id}/printing` | `{ new_card_id, section_id }` | `{ quantity, foil_quantity }` — atomically replace a card with another printing of the same gameplay card in that section, preserving finish counts (or merging when the target printing is already present). Serialized with count-set and section-move writes through the parent deck row. `404` unknown/non-owned source row, `422` unrelated target card |

**Deck analysis DTOs (issue #596).**
`DeckAnalytics = { deck, library, library_section_ids, default_library_section_ids, odds }`,
where `deck`/`library` are `DeckComposition = { total_copies, unique_cards, land_copies,
average_mana_value, mana_curve, colors, card_types, card_odds }` — the three distributions
are `DeckStatItem[] = { key, label, count, color }` (`color` is an advisory hex swatch, set
only on the colour bars) and `card_odds` is `{ name, copies }[]` most-copied first — and
`odds` is `DeckDrawOdds = { name, copies, library_size, cards_seen, at_least_one, curve }`
(null only when the library is empty).
`DeckLegality = { format_key, format_label, issues, violations, card_statuses, unknown_count,
legal }`: `issues` are `{ card_id, name, status, quantity }` folded to one per card **name**
and sorted most severe first, `card_statuses` maps each offending **printing**'s external id
to its worst status (what a deck view chips onto a tile), `violations` are
`{ rule, severity, message }` with ready-to-render sentences, and `unknown_count` counts
cards whose catalog row carries no legality data — never an issue, because a false "in
breach" is worse than a miss. A `severity` of `warning` means "not finished being built yet"
and leaves `legal` true; only an `error` clears it.

`DeckBracketEstimate = { format_key, format_label, bracket, label, description, ladder,
reasons, caveats, categories, exhibition_possible, rules_as_of, rules_source }` — the
**estimated Commander bracket**, against Wizards' ladder of Exhibition, Battlecruiser, Clash,
High-Power and Unlimited. `bracket` is the *lowest* rung the deck's cards don't rule out and
is only ever **2, 3, 4 or 5**: bracket 1 (Exhibition) shares bracket 2's card restrictions and
differs only in intent, which no decklist settles, so the estimate never asserts it
(`exhibition_possible` is true exactly when `bracket` is 2 — nothing in the list rules
bracket 1 out). `rules_as_of` (`YYYY-MM-DD`) and `rules_source` (the Wizards article URL) name
the revision of the bracket definitions the estimate applies. The whole `ladder` (`DeckBracketLevel[] = { bracket, label,
description }`, all five rungs) ships **with every response** rather than being mirrored
client-side — unlike the format table, the panel that draws it doesn't exist until the
response lands. `categories` is always all four `DeckBracketCategory = { signal, label,
description, count, decisive, cards }` in a fixed order (`game_changer`, `mass_land_denial`,
`extra_turn`, `tutor`), where `count` is distinct card **names** and `cards`
(`{ card_id, name, quantity }`) is that list capped at 50 — so a count can always be audited
against the cards it was made of. Only the first two decide the number: **any** mass land
denial or **more than six** Game Changers is bracket 5, four to six Game Changers is bracket 4,
one to three is bracket 3, none of either is bracket 2. Extra turns and tutors are reported and
never decide: the extra-turn rule is about *intent* to take more than one, and no bracket
limits tutors. Fast mana among the Game Changers is not modelled (a caveat says so). `reasons`
and `caveats` are ready-to-render sentences; `caveats` is never empty, since a floor is only
honest alongside what it couldn't see (fast mana, two-card combos, an extra-turn plan,
intent) — at bracket 5 it is the one sentence saying nothing above it remains to rule out.
`GoldfishHand = { seed, mulligans, opening, draws, to_bottom, hand, bottomed, library_size,
library_total, section_ids }`, where `hand`/`bottomed` are full `Card` payloads and `hand` is
in draw order (opening first, then each draw-step card).
`DeckRoles = { roles, card_roles, card_count, unclassified_count }` — the **card roles**.
`roles` is always all eight `DeckRoleGroup = { role, label, description, count, copies, cards }`
in a fixed order (`ramp`, `card_draw`, `removal`, `board_wipe`, `counterspell`, `tutor`,
`recursion`, `protection`), where `count` is distinct card **names**, `copies` is copy-weighted
(what a 60-card builder counts; equal to `count` in a singleton deck) and `cards`
(`{ card_id, name, quantity }`) is that list capped at 50 — `count` and `copies` stay exact.
`card_roles` maps every **printing** in the deck that fills at least one role (by external
id) to its roles, so a deck page can narrow its list to "the removal" without a second reader
of the rules text — a name held in two arts appears under both ids, and **maybeboard rows are
in the map** though out of every count, because the list the page narrows shows them. A card may
fill several roles (a cantripping removal spell is both), so the groups are **not a partition**
of the deck: `unclassified_count` says how many of the `card_count` distinct names matched
nothing (most creatures, every land), and labels + descriptions ship in the payload, like the
bracket ladder's. The near-misses each grammar declines are the point: a land search to *hand*
is not ramp and a bare "a land card" search isn't either (Crop Rotation swaps a land for a
land); "Whenever you draw a card" is a trigger, not draw; a target you control is a flicker, a
target card in a graveyard is recursion, a prevention is protection — none is removal; a wipe
of "all lands" is the bracket's mass land denial, not a board wipe; `Hexproof` on its own line
and "this creature gains indestructible" protect only the card itself; a card returning
*itself* from the graveyard (Bloodghast, or an old-style text naming the card, read through
`rules::own_names` so a reversible printing's `Name // Name` still answers) is not recursion.
`DeckTokens = { tokens, unchecked_count }` — the **tokens to bring**. `DeckToken =
{ key, name, type_line, card, sources, source_count }`, where `key` is the token's identity
across sets (the token printing's `oracle_id`, falling back to a name+type key) and `card` is
a full `Card` payload for the newest referenced printing, or `null` when none of them is in
the catalog — in which case `name`/`type_line` still describe it, because they were stored
beside the reference. `sources` is `DeckTokenSource[] = { card_id, name, quantity }`, the
deck's own cards that make it (by name, capped at 20); `source_count` stays exact. A source is
one **card**, not one printing — a split playset is one entry whose `quantity` sums both arts
(and both finishes, and every section), because counting printings would claim two cards make
a token that one does. `card_id` is then the lowest-sorting printing the deck holds it under,
so the link is stable. Three properties are load-bearing and match `cards.token_parts`
(Scryfall's `all_parts`, filtered to tokens + emblems at ingest — see `scryfall::map`):
the relation is **oracle-level**, so which printing a deck holds never changes what it makes;
the referenced id is **set-specific**, which is why the grouping key is the token's own
`oracle_id` and not its name (Wurmcoil Engine makes two different Wurms with one name); and
a **NULL column is not an empty one** — it is a row not yet rewritten by a bulk import, which
`unchecked_count` reports rather than reading as "makes no tokens". Since the Scryfall import
is version-gated on the bulk file's `updated_at` and that file is republished daily, an
instance deployed onto an existing catalog reports its cards unchecked for up to a day and
then heals itself; no backfill guesses `[]`.
`DeckManaBase = { deck_size, table_size, library_size, land_count, colors, unchecked_count,
caveats, source }` — the **mana base** (issue #670). `colors` is one `DeckManaColor` per
colour the deck demands or produces, in WUBRG-then-colourless order: `{ color, label, pips,
hybrid_pips, demand_count, demand, sources, land_sources, nonland_sources, source_count,
source_cards, sources_needed, shortfall, status, verdict }`. `pips` and `sources` are
copy-weighted over a per-name fold (a card in two arts is one card running the copies of
both); `demand` is `DeckManaDemandCard[] = { card_id, name, quantity, mana_cost, pips, turn,
cost_key, gold, sources_needed, x_cost, clamped }`, hungriest first and capped at 10
(`demand_count` stays exact), where `cost_key` (`"1CC"`) names the table row the spell was
judged as and `turn` is its mana value; `source_cards` is `DeckManaSource[] = { card_id, name,
quantity, land }`, lands first, capped at 50 (`source_count` exact). `sources_needed` is the
largest `demand[].sources_needed` among the **non-`x_cost`** spells — **Karsten's number** for
the deck's `table_size`, plus one for a multicoloured card (his gold-card rule) — or `null`
when nothing sets one; `status` is `enough` / `short` / `no_demand` / `undecided` (demanded,
but only by X-cost spells) and `shortfall` is `max(0, needed − sources)`. An **X-cost** spell
is listed with the number its fixed pips imply but never decides the colour — Karsten's own
advice for one is to judge it by the lands you expect to tap, which only the player knows.
`clamped` marks a spell the table had to be stretched for (more than four pips of the colour,
judged as four — a floor; or a mana value past its pip group's last row, judged as that row —
an over-estimate); `cost_key` is then not the cost's own row, and a caveat says which way it
errs. The thresholds are a **citation, not a model**: Frank Karsten, *How Many Sources Do You
Need to Consistently Cast Your Spells? A 2022 Update* (TCGplayer Infinite, 2022), reproduced
as a data constant in `analysis/mana.rs` (a test pins every number) and named in `source`.
Only the gold-card rule is his; the hybrid exemption is this read's own simplification and is
**narrower** than his (he asks for the table number in *combined* sources across a hybrid's
colours, a union requirement this read reports as `hybrid_pips` but does not compute), as is
the past-the-table clamp. `caveats` (never empty) state all of that — and that a tapped land,
a fetch, a mana creature or a rock each count as one source here where Karsten weighs some as
less. A `mana_cost` is read off the front half of a split card only (the two halves are two
spells). `unchecked_count` is the library's distinct cards whose `produced_mana` is NULL: the
ingest stores "produces nothing" as `""` (Scryfall omits the field for a non-producer, so
absence upstream *is* "none"; migration 79 backfilled every existing NULL to `""` without
touching `updated_at`), so a NULL is a row that has somehow never been rewritten — reported,
like `tokens`' `unchecked_count`, rather than read as a non-source.

`DeckDiff = { base, other, summary, cards, sections }` — the **deck diff** (issue #674). `base`/`other`
are `DeckDiffSide = { id, name, format, total_cards }` (`total_cards` = each deck's own
`summary.total_cards`); `summary` is `DeckDiffSummary = { added, removed, changed, finish_changed,
unchanged }`, counts of **cards** (names, never rows) over `cards`; `cards` and each section's
`entries` are `DeckDiffEntry[] = { card, name, change, base_quantity, other_quantity, delta,
base_foil_quantity, other_foil_quantity }` — `card` is a full `Card` payload for the first printing
the base deck holds the card under (the other deck's first when the base holds none), `change` is
`added` / `removed` / `changed` (different copies) / `finish` (same copies, different regular/foil
split), the quantities are regular + foil across every printing, and `delta` is
`other_quantity − base_quantity`; entries are ordered by kind in that order, then by name.
`sections` is `DeckDiffSection[] = { name, base_section_id, other_section_id, is_maybeboard,
entries, unchanged }`, one per section name that differs (`base_section_id` / `other_section_id`
is `null` on the side that lacks the section; `unchanged` counts the cards held identically there).

`DeckPricing = { lines, total_usd, cheapest_total_usd, saving_usd, unpriced_count,
swappable_count }` — **where the money is** (issue #672). `lines` is one
`DeckPricingLine = { card, section_id, quantity, foil_quantity, price_usd, cheapest,
saving_usd }` per row of the deck **proper** (maybeboard rows are neither listed nor counted —
issue #570's split again), and `cheapest` is `DeckCheapestPrinting = { card, price_usd }`, a
full `Card` payload so a client can show the printing and hand its `id` straight to
`PUT …/cards/{id}/printing` (which is why the line carries `section_id`: the same printing in
two sections is two rows, and the swap addresses one). Five rules make the numbers honest:
* **The total is the deck page's own total.** `total_usd` is `summary.total_value_usd` — the
  same rows folded through the same `Valuation`, not a second computation of it — so the two
  can never disagree, and the lines sum to it.
* **Cheapest is judged at the row's own finish split.** A candidate printing costs
  `usd × quantity + usd_foil × foil_quantity`, because the printing swap *preserves* that
  split. This is deliberately **not** the drops surface's "cheapest single copy of any finish"
  question: a printing with a cheap foil and a dear nonfoil would win that one and make a
  nonfoil row **dearer** after the swap. A printing unpriced in a finish the row holds is not
  a candidate at all. Ties go to the held printing, then to the lowest internal id — so the
  answer is stable across requests and a row already holding the cheapest is never told to
  swap.
* **A saving is stated only when both sides are known.** `saving_usd` is the held cost minus
  the cheapest cost, and exists only when the *held* printing is itself priced in every finish
  the row holds; otherwise the held side is a floor and a saving off it could be wrong in
  either direction. A line may therefore carry a `cheapest` with a `null` saving. `"0.00"` is
  a real answer — the row already holds the cheapest printing.
* **`null` is "unpriced", never `$0.00`** (the valuation's own line), for a line's `price_usd`
  and for all three deck totals.
* **The totals are coherent by construction.** `cheapest_total_usd` is `total_usd` minus
  `saving_usd` — the deck's value once every line with a *known* saving is swapped — so a line
  whose saving is unknown moves none of the three. `unpriced_count` counts rows with no price
  in either held finish (while it is non-zero, `total_usd` is a floor) and `swappable_count`
  the rows with a saving above zero — what a "swap all" would touch.

`DeckCombos = { combos, combo_count, almost, almost_count, available, source, source_url }` —
**the combos in the deck** (issue #683). Each `DeckCombo` flattens a `ComboSummary = { id, url,
identity, mana_needed, mana_value_needed, prerequisites, description, popularity, bracket_tag,
templates, produces }` — Commander Spellbook's own data for the variant: `id` its variant id,
`url` its page (`commanderspellbook.com/combo/{id}`), `identity` WUBRG letters, `produces` the
results by name (standalone + contextual features; every feature when a combo names only
helpers), `templates` the wildcard requirements — and adds `pieces` (`DeckComboPiece[] =
{ oracle_id, name, quantity, must_be_commander, card_id, in_deck }`, in the combo's own order;
`card_id` is the deck's own printing when held — the lowest-sorting one — else the catalog's
newest, or `null`) and `missing` (`DeckComboMissing[] = { name, kind, card_id }`, `kind` one of
`card` / `template` / `commander`; empty for a combo the deck can assemble). The same
`ComboSummary` fronts the card page's `CardCombos = { combos: CardCombo[], total, source,
source_url }`, where `CardCombo` carries `pieces: ComboPiece[] = { oracle_id, name, quantity,
must_be_commander, card_id }` (no deck to be relative to).

`lines` is sorted most expensive first, unpriced rows last, then by name/id/section, so a
top-N panel is a prefix rather than a client-side sort. Candidates come from the shared
`handlers::shared::cheapest` seam: every **non-folded** printing of the card's `oracle_id` with
at least one USD price. A folded foil-★ variant can therefore never *win* — its foil price is
already copied onto its base, so it could only tie, and a swap that took the tie would land on
a printing no card grid shows — though the row's own printing is always compared against, star
or not. A card with no `oracle_id` has no siblings to find (the `/prints` rule), so it is its
own only candidate. Three bounded queries, nothing per copy.

`DeckSuggestions = { format_key, format_label, color_identity, commanders, candidate_count,
scanned_count, cards, top, roles, unclassified_count, caveats }` — **cards you own that the deck
could play** (issue #684). `cards` is the **one pool** every list indexes into, most popular
first, each card once: `DeckSuggestionCard = { card, edhrec_rank, owned, roles }` — one printing
the caller owns (the lowest catalog id among those held, so the same collection answers
identically across requests), its EDHREC rank (the sort key, 1 = most played), copies owned
across every held printing (ranked or not), and the roles it fills in the roles read's order.
`top` is the most popular candidates' external ids (capped at 24) and `roles` is always all
eight `DeckSuggestionRole = { role, label, description, in_deck, count, card_ids }`: `in_deck` is
the roles read's `count` for the deck proper ("you have 6"), `count` the scanned candidates
filling the role ("you own 14 more"), and `card_ids` those candidates' ids, most popular first,
capped at 12 (`count` stays exact). Ids rather than cards because a card fills several roles: a
full `Card` duplicated across nine lists was a body the analytics cache could not afford to
hold. `commanders` names at most four command-zone cards. What the read is, honestly:

* **The rank is global popularity, not synergy.** EDHREC's per-commander tables have no bulk
  export and would be a scrape, so the claim made is "popular cards in your colours that you
  own", and the first caveat says so on every response. Cards with no rank aren't listed — they
  have no popularity claim to make.
* **The filters are named, and their absence is named too.** `color_identity` is the identity
  candidates had to fit inside (WUBRG-ordered; `[]` is a colourless deck, which only colourless
  cards fit) and `commanders` the command-zone cards whose identity it is (empty when the colours
  are a union over the deck proper); `null` means no colour filter applied. `format_key` /
  `format_label` are the legality key applied; `null` means no legality filter applied. A card
  with no legality data, or none for the format, is left out rather than vouched for; a
  `restricted` card counts as playable except in Pauper Commander, where the provider spells
  "commander only" that way.
* **Bounded two ways.** The collection is scanned through one narrow query (identity, colours,
  legality object, rank, counts — never the wide catalog row) and folded by gameplay identity
  (`oracle_id`, else name — the shopping list's key), so four printings of a card are one
  candidate holding four copies; then only the 500 most popular survivors are loaded in full for
  the role grammar and the wire. `candidate_count` stays exact, `scanned_count` says how many
  were classified, and a caveat names the gap when there is one. `unclassified_count` is the
  scanned cards filling no role, so the groups are never read as a partition.

`DeckDetail = { id, game, name, description, format, folder_id, is_public, handle, summary,
maybeboard_summary, sections, cards, created_at, updated_at }` — `summary` and
`maybeboard_summary` are both the shared `CollectionSummary` (reused for the value/copy
aggregates; the deck UI ignores the bulk slice), `sections` are `DeckSection[]` in display
order, and `cards` are `DeckCardEntry[]` (`{ card, section_id, quantity, foil_quantity }`, the
full catalog `Card` plus which section it sits in — a deck-specific DTO, since a
`CollectionEntry` has no section). The default seeded sections are Archidekt-flavoured
(Commander, Creatures, …, the functional categories Ramp / Removal / Tutor / …, and
Maybeboard).

**Deck-list facets.** The `Deck` header also carries the two things that make a shelf of decks
scannable without opening each one, both **derived** (nothing is stored on the deck row) and
folded for the whole list in three bounded queries (`handlers::decks::facets`):
`color_identity` is WUBRG-ordered colour letters (`["W","U"]`; empty = colourless) and
`commanders` is `DeckCommander[]` (`{ card_id, name }`, the **external** card id) — one entry
for most Commander decks, two for a partner pair or an Oathbreaker + signature spell, empty
for every deck without a command zone. **A deck's colours are its command zone's when it has
one, and the union over its deck proper otherwise:** a Commander deck *is* Mardu because its
commander is, even in a build that plays no black card yet, while a 60-card deck has no such
declaration and can only be described by what's in it. Three rules keep that from
contradicting the deck page:

* Which sections *are* the command zone is `rules::deck_zone`'s — the same section-name split
  legality and the goldfish library use, never a second list of names.
* Whether the command zone **leads** the deck is the format's call
  (`rules::format_leads_with_command_zone`). Every new deck is seeded with a `Commander`
  section, so a Modern deck can easily have cards in one; in a format with no command zone
  those are just part of the 60 (they colour the deck and name no commander), exactly as
  `evaluate_deck_rules` treats them. A deck with **no format**, or one the rules have no
  profile for, is taken at the owner's word — there is no verdict to contradict.
* The union is over the **deck proper**: maybeboards are out by their column, and a
  *sideboard* doesn't colour the deck either (the 75 you register isn't the deck you cast
  from). `card_count` does count both sideboard and command zone, so the two fields describe
  the deck at different grains — only `color_identity` claims to name its colours.

`commanders` is capped at 4 entries per deck (deduplicated by card name, so a second printing
of one legend isn't a second commander): neither list endpoint is paginated, and a real
command zone holds one or two cards. Colours are folded from the whole command zone, so the
cap can never change the pips. Both fields ride the identical header on the public list
(`GET /api/u/{handle}/decks`), and every other endpoint returning a `Deck` (rename, folder
move, import) builds it through the same `deck_headers`/`deck_header` seam.

**Maybeboards (issue #570).** `deck_sections.is_maybeboard` marks a section as sitting
*outside the deck proper* — cards the owner is only considering. `cards` still returns them
(a maybeboard is shown, just not counted) and they're edited through the identical card
routes, but every reader that answers "what is this deck" splits on the flag: `summary`
covers the deck proper and `maybeboard_summary` the maybeboards, the deck list's `card_count`
excludes them, and `GET /api/decks/{game}/needed` skips their demand (a card you're
considering is not one you need to buy). It's a **column, not a name match**, so renaming a
maybeboard keeps it excluded and a section merely *called* "Considering" stays in the deck;
the name is only consulted when a section is first created from an untyped name — a provider
maybeboard / "considering" board on import, and migration 62's backfill of pre-flag decks. A
new deck seeds exactly one flagged section (`Maybeboard`), and a public copy carries every
section's flag across. The SPA mirrors the same split client-side for format legality and the
analytics panel. The SPA's default add target uses the front-face card type to
pick the matching preset type bucket, while an explicit section choice always wins — see
`docs/tradeoffs.md`. Unknown types use a Mainboard/Other catch-all when present; otherwise
the SPA requires an explicit section instead of defaulting to the deck's first section.

Deck imports run inline because each provider deck endpoint is a single-object fetch, unlike
the paginated collection job. They still share the collection importer's per-provider rate
limiter, `429` back-off, foil detection, external-id resolution, and Moxfield
`(set, collector_number)` lookup. Archidekt uses the first category as the card's primary
section; Moxfield boards map to Mainboard / Sideboard / Commander / Maybeboard / Companion /
Signature Spells, with per-board fallback for older top-level payloads. With the default
`auto_categorize: true`, only generic Mainboard rows are re-filed into Creatures / Artifacts /
Enchantments / Instants / Sorceries / Planeswalkers / Lands; explicit categories remain exact.
Name-only plain text resolves to the newest exact-name printing; an explicit printing tuple
that is absent from the local catalog stays unmatched. The write is one transaction and goes
straight to `decks` / `deck_sections` / `deck_cards` — it never invokes collection reconcile.

Moxfield **live URL** import uses the same deployment gate as collection import and remains
disabled until the operator has an approved `MOXFIELD_USER_AGENT`; upload is the supported
Moxfield path. Upload bodies are capped at 16 MiB and deck lists at a deck-specific 2000-row
cap. The synchronous response stays bounded by returning a `Deck` header, never every card.
CSV parsers accept the provider's relevant columns plus extra export metadata. The app's own
minimal exports are deliberately re-importable: Archidekt uses Quantity / Name / Finish /
Scryfall ID / Categories, while Moxfield uses Count / Name / Edition / Foil / Collector
Number / Board.

**Public deck sharing** reuses the collection's handle namespace (issue #361's model, but per
deck): a deck's `is_public` column exposes a read-only view, and these token-less reads live in
the CDN-cacheable `public_holdings` router group (ETag'd, `PUBLIC_HOLDINGS_CACHE`). Deck ids are
globally unique, so no game segment is needed. Every miss — unknown handle, or a private/absent
deck — is the same **404** (no existence oracle), and the public `DeckDetail` carries only the
owner handle (no email/PII).

| Method & path | Returns |
|---------------|---------|
| `GET /api/u/{handle}/decks` | `{ data: Deck[] }` — the owner's public decks (across games), newest first. `404` when the handle is unknown **or** the user has no public deck (non-oracle, like the public profile) |
| `GET /api/u/{handle}/decks/{deck_id}` | `DeckDetail` — one public deck (the shareable view). `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/stats` | `DeckAnalytics` — the public mirror of the owner's analytics read, same query parameters (issue #596). `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/odds` | `DeckGroupOdds` — the public mirror of the group draw odds (issue #763), same `conditions` grammar, bounds and `422`s, through the same `analyse_odds` core. `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/legality` | `{ data: DeckLegality \| null }` — the public mirror of the owner's legality read. `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/bracket` | `{ data: DeckBracketEstimate \| null }` — the public mirror of the owner's bracket read, through the same `analyse_bracket` core. `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/tokens` | `DeckTokens` — the public mirror of the owner's token read, through the same `analyse_tokens` core. `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/combos` | `DeckCombos` — the public mirror of the owner's combo read, through the same `analyse_combos` core (issue #683). `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/mana` | `DeckManaBase` — the public mirror of the owner's mana-base read, through the same `analyse_mana` core. `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/roles` | `DeckRoles` — the public mirror of the owner's card-roles read, through the same `analyse_roles` core. `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/goldfish` | `GoldfishHand` — the public mirror of the goldfish read, same query parameters; one seed deals one hand whoever asks. Shared-cacheable **only when `seed` is given** — without it the server mints a random one, so the response is not a function of its URL and is returned `no-store` rather than letting a CDN pin one visitor's roll for the whole TTL. `404` if private/absent |
| `GET /api/u/{handle}/decks/{deck_id}/pricing` | `DeckPricing` — the public mirror of the pricing breakdown, through the same `analyse_pricing` core, so a shared deck and the owner's own copy can never quote different money. A pure function of the deck and the catalog's prices, so it is shared-cacheable like the reads above (no seed, unlike the goldfish). `404` if private/absent |
| `POST /api/u/{handle}/decks/{deck_id}/collection` | `CollectionAddSummary` — add every card of someone's **public** deck to the **caller's** collection, on top of what they own ("I bought the singles for this list"): the deck proper plus its sideboard, maybeboards skipped — the owner-deck `POST /api/decks/{game}/{deck_id}/collection` addressed by handle, through the same `to_collection` seam, and in the same per-user `Import` bucket. Authenticated (`WritableUser`; read-only key **403**) and `no-store`, so it lives in the `private` group beside the copy, not the CDN-cached public reads. `404` when the handle is unknown or the deck is private/absent (one identical body — no existence oracle, via `load_public_deck`); `422` when the deck has nothing to add. The owner's collection is never touched |

## Binders API contract

A binder is a named, coloured grid of card slots — `rows` × `cols` per page — filled one
physical copy per slot. Authenticated (`AuthUser` reads / `WritableUser` writes — a read-only
key is `403 read_only_credential` on every write), in the `private` group (`no-store`, per-user
General class), OpenAPI tag `Binders`. Tables: `binders` (`entities/binder.rs`) and
`binder_cards` (`entities/binder_card.rs`, one row per copy: `position`, internal `card_id`
FK-less, `foil`). A binder that isn't the caller's (or is another game's) is a **404** on every
route. Rules: [`invariants.md` § Binders](./invariants.md#binders).

**Kinds** (`linked`, required on create, never changeable): a **linked** binder holds copies of
the collection — a placement the collection can't cover (counting the copies already in **all**
your linked binders, per printing and finish; etched = foil) is **`422` with `code:
"not_in_collection"`** (`{"error": "...", "code": "not_in_collection"}`) unless the request sets
`add_to_collection: true`, which adds exactly the uncovered new copies to the collection in the
same transaction (the collection adjust's side effects included) and reports them as
`added_to_collection`. A **standalone** binder takes any card of the game and never touches the
collection (`add_to_collection: true` there is a plain `422`). Removing a slot or deleting a
binder never touches the collection; when the collection later holds fewer copies than your
linked binders, the excess slots (the oldest placed — a copy just placed always reads covered)
read `missing_from_collection: true`.

**Bounds:** name 1–200 chars (trimmed), description ≤ 2000 (blank clears), `color` `#rrggbb`
(any case, stored lowercase; default `#64748b`), `rows`/`cols` 1–6 (default 3), `cover_slots`
0–12 (default 0 = no cover page), position a page slot `0..1080` or a cover pocket
`-1..=-cover_slots`, a placement 1–100 items, 100 binders per game. Making a binder public
needs a username first (`409`).

**Cover page.** A binder may have a cover page of `cover_slots` display pockets (real binders
often have pockets on the front cover). Cover pocket `i` (0-based) is **`position = -(i + 1)`**
— the first pocket is `-1`, the last `-cover_slots` — so every position-taking route (place,
remove, move/swap, reserve, clear a reservation) addresses it with no new endpoint. A cover position the binder doesn't have
is a `422` (`"position -3 is not a cover pocket: this binder has 2 cover pockets (-1 to -2)"`;
`"… this binder has no cover page"` with none); beyond `-12` (or `≥ 1080`) is the plain range
`422`. A cover copy is a **full copy**: counted, valued, allocated in a linked binder
(`not_in_collection` / `add_to_collection` / `missing_from_collection` exactly as a page slot),
listed by the containing lookup. A cover pocket can be **reserved by hand**, with an explicit
`position` only. A placement item **without** a `position` reaches the cover only to fill a
pocket reserved for its printing (cover pockets first, in cover order); a reserve item without
a `position` and an import **never** do (they use page slots; "binder full" is about the 1,080
page slots, which don't count the pockets). `PATCH { cover_slots }` grows freely and moves
nothing; shrinking it below a filled or reserved pocket is a `422` (`"cover pocket 2 (position
-2) still holds a card — move or remove it before shrinking the cover to 1"`, or `"… is still
reserved — clear it before …"`) — nothing is hidden or deleted.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/binders/{game}` | — | `{ data: Binder[] }` — newest-updated first |
| `POST /api/binders/{game}` | `CreateBinderRequest { name, description?, color?, rows?, cols?, cover_slots?, linked, is_public?, import?: ImportBinderRequest }` | `BinderDetail` (empty, or filled by `import` in the **same transaction** — a refused import creates nothing; it never fills the cover). `422` bounds (`cover_slots` outside 0–12 included) / unknown field / cap / any import refusal (below, `not_in_collection` included); `404` the import's unknown set/product; `409` public without a username; `429` with `import` past the per-user import budget (charged in-handler) |
| `GET /api/binders/{game}/{binder_id}` | — | `BinderDetail` |
| `PATCH /api/binders/{game}/{binder_id}` | `UpdateBinderRequest { name?, description?, color?, rows?, cols?, cover_slots?, is_public? }` | `BinderDetail`. Absent = unchanged; `linked` (or any unknown field) is `422`; `cover_slots` outside 0–12, or shrunk below a filled or reserved cover pocket, is `422` (nothing changed); `409` public without a username. Re-shaping and growing the cover move no card. Runs under the binder write lock |
| `DELETE /api/binders/{game}/{binder_id}` | — | `204` |
| `POST /api/binders/{game}/{binder_id}/cards` | `PlaceBinderCardsRequest { items: { card_id, foil?, position? }[], add_to_collection?, reserved_only? }` | `PlaceBinderCardsResponse { positions, added_to_collection, binder: BinderDetail }` — all or nothing; `positions` in request order; `position` a page slot or one of the binder's cover pockets; an item without `position` takes the first slot reserved for its printing (cover pockets first, in cover order, then page slots ascending), else the lowest **page** slot neither filled nor reserved (after the explicit ones are claimed) — never an unreserved cover pocket. `404` unknown card; `409` a filled slot; `422` empty/oversized batch, a position out of range (a cover pocket the binder doesn't have included) or repeated, the binder's page slots full, `add_to_collection` on a standalone binder, `not_in_collection`. **`reserved_only: true`** (default `false`, the "scan into the gaps" mode): every copy lands on the first still-unclaimed slot reserved for its printing's grid row (display order) or nothing is placed — an item with a `position` is a plain `422` (before anything is read), and an item with no reserved slot left for it is a **`422` with `code: "no_reserved_gap"`** (`{"error": "N of these copies have no reserved slot waiting for them in this binder", "code": "no_reserved_gap"}`), never the lowest free slot; the linked cover (`not_in_collection` / `add_to_collection`) applies unchanged |
| `DELETE /api/binders/{game}/{binder_id}/cards/{position}` | — | `BinderDetail` (`position` may be a cover pocket, e.g. `…/cards/-1`). `404` empty slot |
| `POST /api/binders/{game}/{binder_id}/cards/move` | `MoveBinderCardRequest { from, to }` | `BinderDetail` — moves the copy; a filled `to` swaps; either may be a cover pocket. `404` empty `from`; `422` out of range (a cover pocket the binder doesn't have included) or `from == to` |
| `POST /api/binders/{game}/{binder_id}/arrange` | `ArrangeBinderRequest` — one of `{ op: "move", positions, to }`, `{ op: "shift", from, to }`, `{ op: "remove", positions, close_up? }`, `{ op: "compact", from? }` (unknown field per op refused) | `ArrangeBinderResponse { moved, removed, cleared, binder: BinderDetail }` — rearranges the **page slots** (never the cover) in one transaction; cards **and** reserved gaps move together, each copy keeping its identity (its `missing_from_collection` flag travels with it). `move`: the pockets at `positions` (1–1080 distinct, taken ascending; an empty one is spacing) become one block starting at `to`, the rest of the span between old and new place keeps its order, nothing outside moves. `shift`: everything at `from` or later moves by `to - from` (nothing there = no-op). `remove`: empty the selected pockets (card deleted — never the collection — gap cleared, empty fine); `close_up: true` (default `false`) also closes them up. `compact`: pack everything at `from` (default `0`) or later, in order. `moved` = cards + gaps whose slot changed, `removed` = cards deleted, `cleared` = gaps deleted; a no-op is `200` with zeros and writes nothing. General class. `404` unknown game/binder; `409` a leftward shift onto a card or gap (`slot N is in the way — move or remove it first`); `422` unknown op/field, a cover (negative) position, out of range, an empty/oversized/repeated selection, `from == to`, a block or shift past the last page slot |
| `POST /api/binders/{game}/{binder_id}/import` | `ImportBinderRequest { source, order?, fill?, leave_gaps?, start?, add_to_collection? }` | `ImportBinderResponse { plan: BinderImportPlan, added_to_collection, binder: BinderDetail }` — per-user **Import** class. `404` unknown set/product (or binder); `422` a product with no fixed card list, nothing to import, `fits: false` (needed vs available in the message — never truncated), `fill: "owned"` or `add_to_collection` on a standalone binder, `add_to_collection` with `fill: "owned"`, unknown field, or code `not_in_collection` |
| `POST /api/binders/{game}/import/preview` | `PreviewBinderImportRequest { import: BinderImportSpec, binder_id?, linked?, rows?, cols? }` — exactly one of `binder_id` (an existing binder, `AuthUser`) / `linked` (a new empty binder, shape `rows`/`cols` default 3) | `BinderImportPlan` — writes nothing; per-user **Analytics** class. The import refuses exactly when this reports `placed + reserved == 0`, `fits: false`, or `uncovered > 0` without `add_to_collection`. `422` neither/both, `rows`/`cols` with `binder_id`, the option refusals above |
| `POST /api/binders/{game}/{binder_id}/reservations` | `ReserveBinderSlotsRequest { items: { card_id, position? }[] }` | `ReserveBinderSlotsResponse { positions, binder: BinderDetail }` — reserve gaps by hand, all or nothing, in a linked **or** standalone binder (a gap is never a copy: no collection read or write, no `add_to_collection`); `positions` in request order. An explicit `position` — a page slot or one of the binder's cover pockets — on an already reserved slot **replaces** that reservation (the gap now waits for the new card); an item without `position` takes the lowest **page** slot neither filled nor reserved (after the explicit ones are claimed) — never a cover pocket. Stores the card's grid row (a foil-★ reserves its base, like an import's gap). General class. `404` unknown card (`card '<id>' not found`) or binder; `409` a filled slot (`slot N is already filled`); `422` empty/oversized batch (`reserve between 1 and 100 slots at a time`), a position out of range (a cover pocket the binder doesn't have included) or repeated, the binder's page slots full (reserved slots counted as taken), unknown field (`foil` included) |
| `DELETE /api/binders/{game}/{binder_id}/reservations/{position}` | — | `BinderDetail` (`position` may be a cover pocket, e.g. `…/reservations/-1`). `404` slot not reserved |
| `DELETE /api/binders/{game}/{binder_id}/reservations` | — | `BinderDetail` — every reservation cleared (none is fine) |
| `POST /api/binders/{game}/{binder_id}/reservations/fill` | — (no body) | `FillBinderReservationsResponse { filled, remaining, positions, binder: BinderDetail }` — fills each reserved slot (an import's or reserved by hand, a reserved cover pocket included, alike) of a **linked** binder that the collection has a **free** copy for (owned, not already in one of your linked binders; a held foil-★ fills its base's gap; either finish) at that slot; the rest stay reserved (`remaining` = `binder.summary.reserved_count`), `positions` in display order (cover pockets first, `-1`, `-2`, …, then page slots ascending) — the order gaps are covered in, so when free copies are scarcer than one printing's gaps the earlier gaps get them (the detail's `fill_copy`s name the same ones). Never adds to or removes from the collection. One transaction; nothing fillable is `200` with `filled: 0` (nothing written). Per-user **Import** class. `404` unknown game/binder; `422` a standalone binder (even one holding hand-reserved gaps) |
| `GET /api/binders/{game}/{binder_id}/reservations/buy-list` | — | `BuyList { cards, products: [], total_cards, total_products: 0, truncated }` (the wish list's shopping-list shape) — the binder's **gaps to buy**: every reserved slot whose card still exists, minus — in a **linked** binder — the gaps the collection can fill right now (exactly those with a `fill_copy`); a standalone binder lists all of them. One row per reserved printing (its grid row) with its number of gaps as `quantity`, `foil_quantity` always `0`, in display order of each printing's first gap (cover first); capped at 500 rows. `AuthUser`; per-user **Analytics** class. `404` unknown game/binder |
| `POST /api/binders/{game}/{binder_id}/reservations/wishlist` | — (no body) | `BinderGapsToWishlistResponse { added, cards_added, already_wanted, skipped_fillable }` — the same gaps to buy, added to the **wish list** as "raise to at least": per printing the wish list is made to want at least its gap count (regular + foil wanted counted together), only the shortfall added, as regular copies — so a repeat adds `0`. `added` = copies added, `cards_added` = printings whose count rose, `already_wanted` = gap copies the wish list already covered, `skipped_fillable` = gaps left out because the collection can fill them (`0` standalone). One transaction through the wish list's adjust engine; the binder is not changed (`updated_at` kept); nothing to add is `200` with zeros, nothing written. `WritableUser` (read-only key `403`); per-user **Import** class. `404` unknown game/binder |
| `GET /api/binders/{game}/containing/{id}` | — | `{ data: CardBinderRef[] }` — your binders holding this **exact printing** (external id), newest-updated first. `404` unknown card |
| `GET /api/u/{handle}/binders` | — | `{ data: Binder[] }` — public, across games (`public_holdings` group, CDN-cached). `404` unknown handle or nothing public |
| `GET /api/u/{handle}/binders/{binder_id}` | — | `BinderDetail` with `missing_from_collection` / `summary.missing_count` **`null`**. `404` unknown handle, private or absent |

`Binder = { id, game, name, description, color, rows, cols, cover_slots, linked, is_public,
card_count, value_usd, preview: BinderPreviewCard[], created_at, updated_at }` — `card_count`
every filled slot (orphans and cover pockets included), `value_usd` the priced slots at their
finish (`null` when none is priced, never `"0.00"`), `preview` **every filled cover pocket in
cover order** (`-1`, `-2`, …; ≤ 12) when any is filled, else the first four filled page slots
by position — catalog-resolved slots only (`BinderPreviewCard = { position, foil, card: Card
}`).

`BinderDetail = { id, game, name, description, color, rows, cols, cover_slots, linked, is_public, handle,
summary: BinderSummary, slots: BinderSlot[], reserved: BinderReservedSlot[], created_at,
updated_at }`; `BinderSummary = { card_count, value_usd, unpriced_count, missing_count,
reserved_count, reserved_value_usd, reserved_unpriced_count, fillable_count }` (`missing_count`
`0` for a standalone binder, `null` publicly; `reserved_count` = `reserved.length`, `null`
publicly; `reserved_value_usd` = what the gaps are worth — one copy of each `reserved` entry at its
card's cheapest non-etched finish (the lower of `usd`/`usd_foil`, as "what a set lacks" values),
fillable or not, 2-dp USD, never part of `value_usd`, `null` when no listed gap is priced (never
`"0.00"`) and publicly; `reserved_unpriced_count` = the `reserved` entries with neither price —
while non-zero the gap value is a floor — `null` publicly; `fillable_count` = the reserved slots
`…/reservations/fill` would fill right now, reserved cover pockets included — the same planner,
a dry run, = the non-null `fill_copy`s — `0` for a standalone binder, `null` publicly);
`BinderSlot = { position, foil, card: Card | null, price_usd, missing_from_collection }`
ordered ascending by position — so the cover pockets (negative) come first, the last pocket
first; key slots by `position` (`card` `null` = the catalog row is gone; `price_usd` at the
slot's finish); `BinderReservedSlot = { position, card: Card, fill_copy: BinderFillCopy | null }`
ordered by position (`fill_copy` = `{ card_id, foil }`: the copy the fill would place here —
`card_id` the printing's external id, as a placement item takes it, which may be another
printing of the gap's grid row (a held foil-★ for its base); `null` when the collection has no
free copy, and always in a standalone binder) — **always `[]` on a public read**; a reservation
whose card is gone is left out but still holds its slot (and the fill skips it).

**Reserved slots** are the gaps an import leaves (`leave_gaps: true`) — or the owner reserves
by hand (`POST …/reservations`) — for cards the owner doesn't have: an empty slot that remembers its printing. Never a copy — not in `card_count`,
the value, the linked allocation, `missing_*`, the containing lookup or the list preview. A
slot is filled xor reserved xor empty: placing any card on it with an explicit `position`, or
moving/swapping a card onto it, ends the reservation; a placement item **without** a
`position` first takes the first slot reserved for that printing's grid row (a foil-★ takes
its base's) in display order — cover pockets first (`-1`, `-2`, …), then page slots ascending —
else the lowest page slot neither filled nor reserved — a binder whose free page slots are all
reserved is "full" for it.

**Imports.** `BinderImportSource = { kind: "set", code } | { kind: "product", id }` — `code` a
set code (any case), `id` the product's id as `/api/games/{game}/products/{id}` takes it. A
set's entries are its printings, **one per grid row** (`catalog_cards` — a folded foil-★ is not
a printing of its own), each in the regular finish unless the printing is foil-only (no
`nonfoil` finish); a product's are its **guaranteed** cards (the `contains` section — one per
distinct card, in the finish the list states, else as a set's), and a product with none (a
booster, a box of boosters) is `422`. `BinderImportSpec = { source, order?, fill?, leave_gaps?,
start? }`: `order` `number` (default — set, then collector number) | `name` (case-insensitive,
ties in collector order) | `type` (primary type in the order creature, planeswalker, battle,
instant, sorcery, artifact, enchantment, land, then other types alphabetically, then none; an
artifact creature is an artifact — the breakdown's reading; then name); `fill` `owned` (linked
default: an entry is placed only from a **free** copy — owned minus what all your linked
binders hold, per printing and finish; a held foil-★ covers its base and is the copy placed;
each copy used once, every entry's own printing matched before another printing of its grid
row; regular preferred unless the entry states foil) | `all` (standalone
default and its only option: every entry; on a linked binder the copies not covered are
`uncovered` → `not_in_collection` unless `add_to_collection`, which adds exactly them);
`leave_gaps` (default `false`): entry *i* sits at `start + i` and every unplaced entry gets a
reserved slot, else the placed entries pack from the start; `start` `next_page` (default — the
first slot of the page after the one holding the last filled or reserved slot, pages at the
binder's current `rows × cols`) | `next_slot` (right after it); an empty binder starts at 0.
Only **page** slots count here — the cover is never read or filled by an import, so a binder
holding only cover cards starts at 0 and `start_position` is never negative.
`ImportBinderRequest` = the spec + `add_to_collection?`. `BinderImportPlan = { source_name,
total, placed, reserved, uncovered, start_position, slots_needed, slots_available, fits }`
(`slots_needed` = `total` with gaps, else `placed`; `slots_available` = `1080 −
start_position`, never negative). All or nothing in one transaction; with copies added, the
collection's analytics bump follows as for any `add_to_collection`.

`CardBinderRef = { binder_id, name, color, rows, cols, cover_slots, linked, is_public, quantity,
foil_quantity, positions }` — `positions` ascending (cover pockets, negative, first); page =
`position / (rows * cols)` for a page slot, a negative position is cover pocket `-position`.

The public profile (`GET /api/u/{handle}`) resolves for a user whose only public thing is a
binder; its shape is unchanged (binders are listed at `/api/u/{handle}/binders`).

## Preconstructed decks API contract

The decklists a publisher **shipped**: Commander decks, Planeswalker / Challenger / Starter
decks, Jumpstart themes, intro packs. A **Secret Lair drop is not a preconstructed deck** —
MTGJSON files one under `decks[]` because it is a fixed card list, but it is a product's
contents, so `NOT_A_DECK_TYPES` excludes the category at derivation and it appears in no
listing, facet or count (it is already modelled as a sealed product with `sealed_contents`).
Derived from MTGJSON's per-set `decks[]` during
the sealed-contents sync (no extra fetch: it's the same `AllPrintings.json`, and the same
parse — see `api/src/mtgjson/precons.rs`), plus `api/src/mtgjson/precon_overlay.json` for the
decks upstream has a sealed *product* for but no card list yet — MTGJSON does ship dangling
`contents.deck` references, and an overlay entry is derived as if it had been listed, then
**stands itself down** the moment upstream publishes the deck (matched on the TCGplayer product
id or the name, within the set). Either way they are **catalog** data, not the user's: the
three reads are anonymous, live in the router's `public` group beside `/products`
(`PUBLIC_CATALOG_CACHE`, ETag'd) and take no token — and **never carry a per-user field**: how
much of each precon the caller holds is the separate authed collection read
`GET /api/collection/{game}/buildable/precons` (+ `…/{slug}`, `…/{slug}/buy-list`; Collection
API contract above). The two writes — copying a precon into
your own decks, and adding every card it ships to your collection — are authenticated and
filed under `/api/decks/...`, because what they touch is the caller's own surfaces.

Two tables: `entities/precon_deck.rs` (`precon_decks` — the deck row, with the facets folded
at ingest: `card_count`, `sideboard_count`, `color_identity`, a `face_card_id` and the
`product_id` of the sealed product that ships it) and `precon_deck_card.rs`
(`precon_deck_cards` — one row per `(deck, board, card, finish)`; `board` is `commander` /
`main` / `side`, and a row states a **single finish**, because that is how a published
decklist reads). Both are **rebuilt wholesale** on every sync, so a row's `id` is not stable
and never appears on the wire: a precon is addressed by its **`slug`** (`turtle-power-tmc`),
derived deterministically from `(name, set)` with a numeric suffix on collision. Card ids are
internal `cards.id` with no FK, so a precon card survives a catalog re-import and a card whose
row is gone is LEFT-joined away — the same tolerance `deck_cards` has.

| Method & path | Returns |
|---------------|---------|
| `GET /api/games/{game}/precons?page&page_size&q&set&type&sort` | `Page<PreconDeck>` — the game's precons, newest first (`sort=name` orders alphabetically; `sort=price` most valuable first, unpriced decks last). `q` matches each whitespace-separated word as an order-independent name substring (the sealed list's rule, not Scryfall syntax); `set` and `type` are equality filters over the facet vocabulary. `PreconDeck = { slug, game, name, set_code, set_name, deck_type, released_at, color_identity, card_count, sideboard_count, price_usd, face_card }` — `price_usd` is the deck proper's estimated singles value (the detail's own `summary.total_value_usd`, folded from live card prices once per sync tick by `catalog::precon_values`; `null` = nothing priced, never `"0.00"`) |
| `GET /api/games/{game}/precons/groups?group&page&page_size&q&set&type&sort` | `Page<PreconGroup>` — the same decks bucketed and **paginated by group**, so a group is never split across a boundary (the precon mirror of `/sets/{code}/drops`). `group=set` (default) buckets by the publishing set, newest **set** first — a set's date is the catalog's, not its decks', so a Secret Lair deck released years after the `sld` set still sits with `sld`. `group=type` buckets by deck category, **biggest first** (the facets dropdown's own order), which is what makes a 70-deck set readable — Marvel ships 51 Jumpstart themes beside 12 Box Sets, and 136 of 295 sets span more than one type. `sort=name` orders either grouping by heading; `sort=price` orders the decks **inside** each group (the groups keep their natural order — a group has no price of its own to claim). `PreconGroup = { slug, title, released_at, set_code, deck_count, decks }` — the drop/sub-type group shape, so one client component renders either. Shares the flat list's filter builder, so a filter selects exactly the same decks in every view (a test pins that; only the order may differ) |
| `GET /api/games/{game}/precons/facets` | `{ data: PreconFacets }` — `{ types: { type, count }[]` (most decks first)`, sets: { code, name, count, released_at }[]` (newest first)`, total }`. Published rather than hardcoded: upstream adds deck categories over time. `facets` is a static segment, so it wins over `/{slug}` in axum |
| `GET /api/games/{game}/precons/{slug}` | `PreconDeckDetail` — the header (flattened) plus `summary` (the deck proper), `sideboard_summary`, `cards: PreconCardEntry[] = { card, board, quantity, foil }` in board order (command zone → deck → sideboard, upstream's order within each), and `product` — the sealed product it ships in, when the catalog holds it. Returned whole; a precon is bounded. `404` for an unknown game or slug |
| `GET /api/games/{game}/precons/{slug}/{stats,odds,legality,bracket,tokens,mana,roles,goldfish,combos}` | The nine deck-analysis reads, over the published decklist and through the identical `analyse_*` cores the deck surface uses — so a precon and the deck you get from "Copy to my decks" can never disagree. Payloads and query parameters are the deck rows' above, with three precon-specific answers: `legality` is `null` for the ~9 in 10 precons whose deck *type* states no format, `mana` is judged against the deck size that format states (a Commander precon against the 99-card column) else the size the list is, and a seedless `goldfish` answers `no-store` (a random seed makes the response not a function of its URL, and these sit in the CDN-cached catalog group). Sections are synthesised per board (`0` Command zone / `1` Deck / `2` Sideboard), mirrored in `web/src/lib/precons.ts`. `404` for an unknown game or slug |
| `GET /api/games/{game}/stats/precons` | `PreconCatalogStats` — catalog-wide stats over **every** precon of the game (the browse's own population — `filtered_query`, unfiltered — so `deck_count` is the browse `total`), no parameters, the same for every visitor (public catalog cache group, CDN + `ETag`; per-IP `PublicCatalog`). `staples: { card, decks, share, copies }[]` — the ≤ 25 cards in the most decks' **deck proper** (command zone + mainboard, never the sideboard), folded **by card** (`identity_key`: oracle id else name — any printing, either finish), basic lands excluded, only cards in ≥ `staple_min_decks` (2) decks; `decks` counts decks, not copies; `share` = `decks / staple_basis` (decks with ≥ 1 deck-proper catalog card); `card` the printing the decks run in the most copies; most decks first, then name. `by_year: { year, deck_count, by_type: { type, count }[], priced, median_value_usd }[]` oldest first, undated decks in a last `year: null` row; `by_type` over all decks (most first); `by_color_identity: { color_identity, count }[]` — all 32 identities (zeros included; by colour count then WUBRG) — plus `color_identity_unknown`. `value: { compared, above_msrp, below_msrp, at_msrp, no_product, shared_product, no_msrp, unpriced, median_ratio, top_above, top_below }` — each deck's estimated value (`price_cents`, the tile's `price_usd`: deck-proper singles at today's prices, an estimate) against its linked product's curated `msrp`; every deck in exactly one bucket (`compared + no_product + shared_product + no_msrp + unpriced = deck_count`, judged in that order), unknown never $0; a product linked by more than one deck (a multi-deck box/kit) is never compared — those decks are `shared_product` — and the linked product is the first one upstream lists, so it may be a premium/collector's SKU; `top_above` / `top_below` ≤ 10 rows `{ precon, product_id, product_name, msrp_usd, value_usd, difference_usd, ratio }` (biggest gap first). `valuable_cards: { card, foil, price_usd, precon_count, precons: { slug, name, set_code, released_at }[] }[]` — the ≤ 25 priciest printing-finishes a deck proper lists, priced at the finish shipped (the `precon_values` convention), ≤ 3 decks named newest first. Money is a 2-dp USD string, ratios/shares 4-dp numbers, `null` when unknowable. Computed once per price epoch + precon catalog version (`MAX(precon_decks.id)`) and memoised; a fold the catalog rebuilt under twice is served `Cache-Control: no-store` without an `ETag` and not memoised (`handlers::precons::stats`; `docs/invariants.md` §Preconstructed-deck stats). `404` for an unknown game |
| `POST /api/decks/{game}/precons/{slug}/copy` | `DeckDetail` — copy the precon into the caller's own decks (`WritableUser`, so a read-only key is **403**), returning the new deck. The copy is private and loose, named after the precon, and takes a format **only when the deck type states one** (`Commander Deck` → `commander`; a Secret Lair drop or a theme deck gets none, since a wrong guess would have the deck page judge it against rules it was never built for). `404` unknown game/slug; `422` at the per-game deck cap, or when nothing in the list is still in the catalog |
| `POST /api/decks/{game}/precons/{slug}/collection` | `CollectionAddSummary` — add every card the precon ships — command zone, deck and sideboard, in the finishes the list states — to the caller's collection, **on top of** what they own ("I bought this precon"). The deck route's twin: the same `merge_holdings` write through the same `handlers/decks/to_collection.rs` seam, so a printing listed in both finishes (two rows by design) lands as **one** holding carrying both counts. Additive and not idempotent, like the deck route, and in the same per-user `Import` bucket. `WritableUser`; `404` unknown game/slug; `422` when none of its cards is still in the catalog |

**`color_identity` is the deck list's own three-state answer**, folded by the same rule
(`api/src/handlers/decks/facets.rs`): the command zone's colours when the deck has one, the
union over its mainboard otherwise — never its sideboard. `["W","U"]` = those colours, `[]` =
genuinely colourless, **`null`** = there was nothing to read a colour off.

**Board → section is decided once, by the copy** (`handlers/precons/copy.rs`): the command
zone becomes a section named exactly `Commander` and the sideboard exactly `Sideboard`,
because those spellings are what `decks::analysis::rules` reads a deck's zones off — a
commander filed anywhere else comes back as "no commander". The mainboard is filed into the
preset type buckets through `deck_import::categorize::preset_section`, the same table a deck
import uses, so a copied precon arrives sorted rather than as one pile, and a precon row's
single finish folds back into the deck card's regular/foil pair — **by card**, since a board
may list one printing in both finishes (two rows by design) and `deck_cards` is unique on
`(deck, card, section)`. The SPA mirrors that board
vocabulary in `web/src/lib/precons.ts` (tests pin both sides, like `lifeLayout.ts`) so the
precon page renders through the *deck* display engine rather than a second one.

## Price alerts API contract (issue #525)

Per-user **price alerts**: a below/above threshold on a single card's or sealed product's
live catalog price. When crossed, the background evaluator (`crate::alerts`) notifies the
owner over their configured channels — a Discord webhook, a Telegram bot, and (opt-in per
deployment) email. The whole surface is **session-only** (`SessionUser` — a JWT sign-in,
never an API key): the channel settings hold delivery credentials, so a leaked API key must
be unable to read or redirect a user's notifications (the same reasoning that gates API-key
management). All routes are in the router's `private`, `no-store`, per-user-rate-limited
group and are **intentionally undocumented in the OpenAPI spec** (allow-listed like the other
account/session-flow endpoints). The alert **rules** — never the channels — are additionally
reachable through the [MCP server](#mcp-server)'s price-alert tools, which call these routes'
own cores and report the channels only as booleans. An alert stores its target by the **internal** catalog id
(resolved from the provider external id on create) and is orphan-tolerant; an alert that
isn't the caller's is a **404**, never 403.

The evaluator is **edge-triggered** (hysteresis): an alert fires **once** when its condition
first becomes true (`met && !triggered`) and re-arms silently when the price crosses back
(`!met && triggered`), so a persistently-crossed alert doesn't re-notify every tick. Prices
are decimal strings compared in integer USD cents (`valuation::price_cents`); an unpriced or
orphaned target is skipped. A fired alert **latches only once delivery reaches ≥1 channel**,
so an alert created before any channel exists (or a transient all-channel failure) is retried
next pass rather than swallowed. `ALERTS_ENABLED` / `ALERTS_INTERVAL_MINUTES` /
`ALERTS_EMAIL_ENABLED` tune it (see `docs/operations.md`).

**Scaling.** The evaluation pass is built for a very large alert population: it
**keyset-paginates** the armed alerts in batches (memory stays O(batch), not "every alert +
target at once"), and **narrows** each pass with a `since` cursor to only the alerts whose own
row or whose target's price changed since the last pass — the catalog upsert bumps
`cards`/`products.updated_at` only on a real change, so an unchanged alert on an unchanged
target can't have flipped and is skipped. A restart / leadership change does one full pass to
re-establish the baseline (safe: an older cursor only ever over-evaluates, and evaluation is
idempotent). The tick is leader-gated so only one replica evaluates.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/alerts` | — | `{ data: PriceAlert[] }` — the caller's alerts across all games, most-recently-updated first. `PriceAlert = { id, game, target, finish, direction, threshold, is_active, triggered, last_triggered_at, last_price, created_at }`; `target = { kind, external_id, name, set_code, image_url, current_price }` (a removed catalog target renders as an orphan placeholder so a stale alert can still be seen + deleted) |
| `POST /api/alerts` | `{ game, target_kind, external_id, finish, direction, threshold }` | `PriceAlert` — create. `target_kind` ∈ `card`/`product`; `finish` ∈ `nonfoil`/`foil`/`etched` (etched card-only, else `422` — an `etched` alert watches `cards.price_usd_etched` and *only* that column: a card with no etched price is unpriced for it, never priced at its foil; the SPA offers each finish only when the card is priced in it, `web/src/lib/alertFinishes.ts`); `direction` ∈ `below`/`above`; `threshold` a positive USD number, normalised to a 2-dp string. `404` unknown game/target; `422` bad field or over the per-user cap (**500**) |
| `PUT /api/alerts/{id}` | `{ finish?, direction?, threshold?, is_active? }` | `PriceAlert` — change any subset (absent = unchanged). Changing finish/direction/threshold **re-arms** the alert. `404` if not the caller's; `422` bad field |
| `DELETE /api/alerts/{id}` | — | `204` — delete. `404` if not the caller's |
| `GET /api/alerts/channels` | — | `AlertChannels { discord_webhook_url, discord_enabled, telegram_bot_token, telegram_chat_id, telegram_enabled, email_enabled, email_available }` — the caller's delivery settings (empty defaults if never set, the free channels defaulting to `enabled`). A channel delivers only when its `*_enabled` flag is on **and** it's configured, so a user can pause a channel without clearing its credential. `email_available` = `ALERTS_EMAIL_ENABLED` **and** an email provider is configured. Returned to the owner to prefill the settings form |
| `PUT /api/alerts/channels` | `{ discord_webhook_url?, discord_enabled?, telegram_bot_token?, telegram_chat_id?, telegram_enabled?, email_enabled }` | `AlertChannels` — replace the settings (a blank string clears a field; the `*_enabled` flags default to `true` when omitted). The Discord webhook URL is **host-allow-listed** to a `discord.com` webhook (`422` otherwise — SSRF gate); Telegram needs both the token and the chat id, or neither (`422`) |
| `POST /api/alerts/channels/test` | — | `AlertTestResponse { results: AlertTestResult[] }` (`{ channel, ok, detail }` per configured channel) — send a test notification to every configured channel and report the outcome. Empty `results` when nothing is configured |

The Discord webhook + Telegram/email dispatch rides a dedicated HTTP client
(`AppState::notify_http`) with **redirects disabled** and a request timeout, so a validated
webhook URL cannot bounce to an internal host and a hung endpoint cannot stall a send. Both
credentials are redacted in the entity's `Debug` so they never reach logs.

## Thermal printers API contract

Pairing a **thermal token printer** — a 58 mm receipt printer on an ESP32 (the reference
device is the M5Stack ATOM Printer, 384 dots across) — to an account, printing cards on it,
and the print queue it polls. Opt-in: with `PRINTERS_ENABLED` unset (the default) **none** of
these routes exist (`404`), the MCP printer tools are not listed, and `/api/config`'s
`printers_enabled` is `false`. Every route is `no-store`. The **server renders every print**
(`api/src/printers/render/` — the SPA, the REST API and MCP print a card identically; the SPA
only paints the raster it is sent). Rules and rationale:
[`invariants.md`](./invariants.md#thermal-printers), [`tradeoffs.md`](./tradeoffs.md#thermal-printers).
Its pairing machinery (the code flow, the device token, the long-poll wake-ups, the prune) is
shared with every paired-device kind (`api/src/devices/`; see the
[life-counter devices](#life-counter-devices-api-contract)) — no change to anything below: a
code, secret, token or id of another kind is simply this contract's own `404`/`401`.

### Session-only routes (pairing and device management)

Out of the OpenAPI spec (SPA session flow): an API key or OAuth token is `403`
`session_required` — a delegated credential never pairs, renames or unpairs a device. A foreign
or unknown printer is `404`. Per-user General bucket; the two pairing routes also have a
per-IP class (`printer_claim`, 30/min).

| Method & path | Body | Returns |
|---------------|------|---------|
| `POST /api/printers/pairing/preview` | `PairingPreviewRequest { code }` | `PairingPreview { model, firmware, created_at, expires_at }`. The code matches case-insensitively, ignoring `-` and whitespace. Unknown, expired, already approved or malformed → one generic `404` |
| `POST /api/printers/pairing/approve` | `ApprovePairingRequest { code, name }` | `201 PrinterInfo` (`online: false` until the device polls). `name` 1–40 characters after control/bidi characters are dropped (`422`, checked **before** the code, so a bad name never spends it). Same lookup and `404` as the preview; single use. `422` when the account already has **5** printers |
| `PATCH /api/printers/{id}` | `RenamePrinterRequest { name }` | `PrinterInfo` — rename (same name rule) |
| `DELETE /api/printers/{id}` | — | `204` — unpair: the token stops working at once, the printer's jobs are deleted, a waiting long poll ends (`401`) |

### Printing and the queue (API keys, OAuth apps, the SPA)

In the OpenAPI spec under **Printers** (`security: api_key`; a session works too). Reads are
`AuthUser`; writes are `WritableUser` (a read-only key or `read` grant is `403`
`read_only_credential`). A foreign or unknown printer or job is `404` on every route, checked
before any rendering. Per-user General bucket, except the card print (**Import**, 10/min —
shared with imports and the MCP `print_card` / `print_slip` tools), its preview (**Analytics**, 30/min) and the
slip print (**Import**); the slip catalog and preview stay General.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/printers` | — | `PrinterList { printers: PrinterInfo[] }`, oldest first. `PrinterInfo = { id, name, model, firmware, created_at, last_seen_at, online }` — `model`/`firmware` as the device reported them (nullable), `last_seen_at` its last job poll, raster read or ack (`null` before the first), `online` = seen in the last 60 s. Never a token or hash |
| `POST /api/printers/{id}/print` (write) | `PrintCardRequest { game?, card_id, copies? }` | `201 PrintCardResponse { job: PrintJobInfo, render: PrintRenderInfo }`. The server renders the catalog card (`game` default `mtg`; `card_id` the external id, ≤ 64) for the 58 mm strip — name + mana cost, the art crop dithered (Atkinson, full width, ≤ 300 rows), type line, rules text (reminder text italic, symbols drawn), the P/T or loyalty box, `SET · #number · rarity`; every face of a multi-faced card, separated by a dashed rule — and queues it (`title` = the card name, `card_id` set). `PrintRenderInfo = { layout, height, art_slots, missing_art }`: `layout` is `regular`, or `compact` (smaller text, art ≤ 190 rows) when the card doesn't fit one strip at the regular size; `missing_art` counts art crops that couldn't be fetched (printed text-only there — never an error). `404` unknown game or card; `422` copies outside 1–10, a malformed card id, a card too long for one strip even compact (never truncated), or 20 jobs already waiting |
| `GET /api/printers/preview?game=&card_id=` (read) | — | `PrintPreview { title, width, height, raster, render }`: exactly the raster the print route would queue for the card (`width` 384; `raster` standard base64 of `48 × height` bytes in the wire format below; `render` as above). Needs no printer. A render is memoised per card version, so a preview followed by its print renders once. `404`/`422` as the print route |
| `POST /api/printers/{id}/test-print` (write) | — | `201 PrintJobInfo` — the calibration strip (a millimetre ruler across all 384 dots, a dithered grey ramp, 1/2/4-dot checkerboards, sample text at print size, the printer's name and a UTC timestamp), rendered and queued. `422` for a full queue |
| `GET /api/printers/slips` (read) | — | `SlipCatalog { helpers: HelperSlipInfo[], custom: CustomSlipLimits }` — what prints without a catalog card. `HelperSlipInfo = { id, name, summary }`, in picker order: `monarch` (The Monarch), `initiative` (The Initiative), `day_night` (Day / Night — both sides on one strip), `citys_blessing` (City's Blessing), `ring` (The Ring Tempts You). `CustomSlipLimits = { name_max: 60, type_line_max: 60, text_max: 500, pt_max: 4 }` (characters after cleaning) |
| `POST /api/printers/slips/preview` (read) | `SlipRequest { helper?, custom? }` | `PrintPreview` (as the card preview; `title` = the helper's name or the custom name, `render.layout` `regular`/`compact`, `art_slots`/`missing_art` 0) — exactly the raster the slip print would queue. A `POST` (a custom token's text doesn't belong in a URL); writes nothing, needs no printer, not memoised. **Exactly one** of `helper` (an id above; unknown → `422` listing the valid ids) or `custom: CustomSlipRequest { name, type_line?, text?, power?, toughness? }` — both or neither `422`. Custom fields: control and bidi characters dropped (the newline kept in `text` as a paragraph break), trimmed, a blank optional field = absent; `name` 1–60, `type_line` ≤ 60, `text` ≤ 500 (`{T}`-style symbols and `(reminder text)` print as on a card), `power`/`toughness` ≤ 4 each, no whitespace inside, both or neither — any violation `422`, never truncated. Every whitespace character (a tab too) becomes a space and runs collapse. In `text` a `{…}` body must be 1–5 characters without whitespace (`422` "text has an unsupported symbol {…}: symbols in braces are short, like {T} or {2/W}"; a lone `{` or `}` is plain text; the name and type line are never tokenised); any character the embedded font can't draw — it has Latin letters and common punctuation, not Greek, Cyrillic, CJK, Arabic, emoji or arrows — is `422` "<field> has a character the printer can't print: \"猫\" (U+732B); its font has Latin letters and common punctuation only"; a slip too long for one strip even compact `422` |
| `POST /api/printers/{id}/slips` (write) | `PrintSlipRequest { helper?, custom?, copies? }` | `201 PrintCardResponse { job, render }` — the slip rendered as the preview and queued: `job.card_id` `null`, `job.title` the slip's name, `copies` 1–10 (default 1). Order: the slip and `copies` (`422`) → the printer (`404`) → render (`422` too long) → queue (`422` for 20 waiting). Helper wording is fixed server-side (`printers::slips`) |
| `GET /api/printers/{id}/jobs` | — | `PrintJobList { jobs: PrintJobInfo[] }`, newest first, ≤ 50. `PrintJobInfo = { id, title, card_id, status, copies, height, created_at, finished_at, detail }`, `status` ∈ `queued`/`sent`/`printed`/`failed`/`expired`/`canceled` (a queued job past its 10-minute TTL reads `expired` even before the prune rewrites it). Never the raster |
| `POST /api/printers/{id}/jobs` (write) | `EnqueuePrintJobRequest { title, card_id?, width, height, copies?, raster }` | `201 PrintJobInfo` (`status: "queued"`). `title` 1–100 characters (control/bidi dropped); `card_id` an optional external card id ≤ 64; `width` exactly `384`; `height` 1–1600; `copies` 1–10 (default 1); `raster` **standard base64** of the packed bytes (format below), exactly `48 × height` bytes. Any violation, or **20** live jobs already queued on the printer, is `422`. The only printer route with a large body: 128 KiB (every other is 4 KiB; a body over the cap is `400`) For an API client's **own** artwork or label; card prints go through `…/print` |
| `DELETE /api/printers/{id}/jobs/{job_id}` (write) | — | `204` — cancel a job still queued. `409` once it was claimed, finished, canceled or expired |

**MCP.** With `MCP_ENABLED` too, six tools over the same cores: `list_printers` (read: each
printer's `printer_id`, name, model, `online`, `last_seen_at`, `queued_jobs`; a `note` with the
app's `/printers` link when none is paired) and `print_card` (write: `printer_id`, `card_id`,
`copies?` 1–10, `game?` → `{ job_id, status, printer_id, copies, card { card_id, name,
set_code, collector_number, url }, layout, length_mm, missing_art }`). `print_card` has no
`preview`, is refused for a read-only credential, charges the Import class, and its
description requires the user's explicit confirmation of the card, printer and copies (a print
cannot be undone). `print_slip` (a helper or a custom token; Import), `print_test_page`,
`list_print_jobs` and `cancel_print_job` (General) follow the slip, test-print, job-list and
cancel routes above under the same rules — shapes in the [MCP](#mcp-server) tool
table. The raw raster, the previews, pairing, rename and unpair have no tool.

Rows are deleted 24 h after creation; a `sent` job the device never acknowledges stays
`sent` until then.

### Thermal printer device protocol

The contract the printer firmware implements. Base: `{server}/api/printers/device`. JSON
bodies need `Content-Type: application/json` and are at most 4 KiB. Errors are
`{ "error": "<message>" }`; a `429` (per-IP limit) carries `Retry-After` (whole seconds).
Nothing here is cacheable (`Cache-Control: no-store`).

**Credentials.** Two, never mixed:

- During pairing, the device's `device_secret` (64 hex characters) in the body of
  `/token`.
- After pairing, the printer token `tcgp_<64 hex>` as `Authorization: Bearer tcgp_…` on
  the job routes. It is the printer's whole authority — it reaches only this printer's own
  jobs — and is accepted by no other route (a plain `401` there). The job routes accept
  nothing but it: a session, an API key or an OAuth token is a `401`. **A `401` on any job
  route means the token is dead** (the user unpaired the printer, or reset their password):
  wipe it and start pairing again.

**1. `POST /pair`** — open a pairing. Unauthenticated; per-IP class `printer_pair`,
10/min.

```json
{ "model": "atom-printer", "firmware": "0.1.0" }
```

Both optional (`{}` is fine); each ≤ 40 characters after control characters are dropped
(longer → `422`). `200`:

```json
{
  "device_secret": "<64 hex>",
  "user_code": "ABCD-EFGH",
  "verification_url": "https://tcglense.example/printers/pair?code=ABCD-EFGH",
  "expires_in": 600,
  "interval": 5
}
```

Print `user_code` (and, if you like, `verification_url` as a QR code) for the user, keep
`device_secret` in RAM. The code is 8 characters from `ABCDEFGHJKLMNPQRSTUVWXYZ23456789`
shown as `XXXX-XXXX`; the user types it on the signed-in `/printers/pair` page.
`expires_in` is seconds; `interval` the poll period for step 2, in seconds.

**2. `POST /token`** — poll every `interval` seconds until approved. Unauthenticated;
per-IP class `printer_token`, 120/min.

```json
{ "device_secret": "<64 hex>" }
```

- `200 { "status": "pending" }` — not approved yet; poll again.
- `200 { "status": "approved", "token": "tcgp_…", "printer_id": 12, "name": "Desk printer" }`
  — **exactly once**. The pairing is spent by this response and the token is never shown
  again: persist it (e.g. NVS) before anything else. If this response is lost, the device
  cannot recover the token; the user unpairs the stranded printer and pairs again.
- `401` — unknown, expired (10 minutes after `/pair`, or after approval), or already
  exchanged: start over at step 1.

**3. `GET /jobs/next?wait=<0..25>`** — Bearer `tcgp_…`; per-IP class `printer_device`,
300/min (shared with steps 4–5). Claims the printer's oldest live queued job, waiting up to
`wait` seconds (default `0`, values above 25 clamped) for one to arrive; also stamps the
printer's `last_seen_at` (the SPA's "online" = a poll in the last 60 s, so poll at least
every ~30 s). `200`:

```json
{ "job": null }
{ "job": { "id": 7, "width": 384, "height": 620, "size": 29760, "copies": 1 } }
```

Returning a job **claims** it (queued → sent) atomically: a job is delivered **at most
once** and never re-delivered — if the device fails after this, report `failed` (step 5) or
the job simply stays `sent`. A job not claimed within 10 minutes of being queued expires
and is never delivered. Recommended loop: `wait=25` back to back (the server holds no
connection to its database while waiting); after a network error back off a few seconds.

**4. `GET /jobs/{id}/raster?offset=<n>&limit=<m>`** — Bearer `tcgp_…`.
`Content-Type: application/octet-stream`, `Content-Length` always set: the raw raster bytes.
With neither parameter, the whole raster (`size` bytes, ≤ 76,800). With either, a chunk:
`offset` defaults to 0 and `limit` defaults to — and is capped at — 16,384 bytes; the
response may be shorter than `limit` at the end. An `offset` **at or past the end is
`416`** with `Content-Range: bytes */<size>` (so read while `offset < size`). `404` unless
the job is this printer's and in state `sent` (claimed and not yet acknowledged) — and
`404` from 10 minutes after the claim, enforced in the read itself whether or not the prune
has dropped the bytes yet.

**5. `POST /jobs/{id}/ack`** — Bearer `tcgp_…`. Body
`{ "status": "printed" | "failed", "detail": "optional, ≤ 200 characters" }` → `204`. Only
for this printer's `sent` job (else `404`); repeating the same status on a job already in
it is `204` again (safe to retry after a lost response). The raster is dropped on ack.
Any other `status` value, or a longer `detail`, is `422`.

**Raster format.** 1 bit per pixel, row-major, the most significant bit of each byte the
leftmost pixel, `1` = black (burn), `0` = white. `width` is always 384, so a row is exactly
**48 bytes**; `1 ≤ height ≤ 1600`; `size == 48 × height`. This is byte for byte the payload
of ESC/POS `GS v 0` (`1D 76 30 00 30 00 <height lo> <height hi>` followed by the bytes),
which the device may stream straight to the print head; print it `copies` times.

## Life-counter devices API contract

Pairing a **physical life counter** — a small table device driving the life counter (the
reference device is the Guition JC3636K718C knob display: an ESP32-S3, a round 360 × 360 touch
screen and a knob that only turns — two direction switches, no press; firmware in its own
repository, `PNRxA/tcglense-life-counter-firmware`) — to an account, and the protocol it uses
to list, start, read and change the account's tracked games.
It is the second **paired-device kind**: pairing, the device credential, the long-poll
wake-ups and the prune are the printer's machinery, shared (`api/src/devices/`), so the
pairing steps below are the printer's word for word but for the paths, the token prefix and
the id field. Opt-in: with `LIFE_DEVICES_ENABLED` unset (the default) **none** of these
routes exist (`404`) and `/api/config`'s `life_devices_enabled` is `false`. Every route is
`no-store`. Rules and rationale:
[`invariants.md`](./invariants.md#life-counter-devices),
[`tradeoffs.md`](./tradeoffs.md#life-counter-devices).

**Scope (v1).** A device reaches only its owner's **life-counter games for `mtg`** (the game
slug is fixed server-side; a later `?game=` is reserved) and moves only the **life** total —
no commander damage, poison or other counters, no undo, no finishing a game (all done in the
app, which the device then picks up). Every life change goes through the life counter's own
core (`adjust_life_for`), so it is recorded exactly like a change made in the app: history,
undo, play stats, deck records and league standings see no difference. Where the server also
has the print assistant, a device can take a **spoken print request** (steps 7–9): it prints
only what the assistant proposed to it and its user confirmed.

### Session-only routes (pairing and device management)

Out of the OpenAPI spec (SPA session flow): an API key or OAuth token is `403`
`session_required` — a delegated credential never pairs, lists, renames or unpairs a device.
A foreign or unknown device is `404`. Per-user General bucket; the two pairing routes also
have a per-IP class (`life_device_claim`, 30/min). Codes are per kind: a printer's code typed
here (or a life counter's typed on `/printers/pair`) is the generic `404`.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/life-devices` | — | `LifeDeviceList { devices: LifeDeviceInfo[] }`, oldest first. `LifeDeviceInfo = { id, name, model, firmware, created_at, last_seen_at, online }` — exactly `PrinterInfo`'s fields: `model`/`firmware` as the device reported them (nullable), `last_seen_at` its last games list or game read/poll (`null` before the first), `online` = seen in the last 60 s. Never a token or hash |
| `POST /api/life-devices/pairing/preview` | `PairingPreviewRequest { code }` | `PairingPreview { model, firmware, created_at, expires_at }` (the printer's DTOs). The code matches case-insensitively, ignoring `-` and whitespace. Unknown, expired, already approved, malformed, or another kind's code → one generic `404` |
| `POST /api/life-devices/pairing/approve` | `ApprovePairingRequest { code, name }` | `201 LifeDeviceInfo` (`online: false` until the device first lists or reads a game). `name` 1–40 characters after control/bidi characters are dropped (`422`, checked **before** the code, so a bad name never spends it). Same lookup and `404` as the preview; single use. `422` when the account already has **12** life counters |
| `PATCH /api/life-devices/{id}` | `RenameLifeDeviceRequest { name }` | `LifeDeviceInfo` — rename (same name rule) |
| `DELETE /api/life-devices/{id}` | — | `204` — unpair: the token stops working at once, its remembered `change_id`s and print proposals go with it, a waiting long poll ends (`401`). The account's games are untouched |

A password reset unpairs every device of every kind (and spends any pairing approved but not
yet collected); deleting the account cascades.

### Life-counter device protocol

The contract the life-counter firmware implements. Base: `{server}/api/life-devices/device`.
JSON bodies need `Content-Type: application/json` and are at most 4 KiB (8 KiB in step 8).
Errors are `{ "error": "<message>" }`, plus a stable `"code"` where noted (`game_finished`,
`change_id_reused`, `no_printer`, `proposal_expired`, `print_unknown`) — branch on the status and the `code`, never on the message. A `429`
(per-IP limit) carries `Retry-After` (whole seconds). Nothing here is cacheable
(`Cache-Control: no-store`). Every response object may gain fields: **ignore unknown
fields**.

**Credentials.** Two, never mixed:

- During pairing, the device's `device_secret` (64 hex characters) in the body of `/token`.
- After pairing, the device token `tcgd_<64 hex>` (69 characters) as
  `Authorization: Bearer tcgd_…` on the game routes (steps 3–6) and the voice routes (7–9). It
  is the device's whole authority — it reaches only its owner's life-counter games, and prints
  only what was proposed to this device — and is accepted by no other route (a plain `401` there, including the printer's device routes and `/api/mcp`). The game
  routes accept nothing but it: a session, an API key, an OAuth token or a printer's `tcgp_`
  token is a `401`. **A `401` on any game route means the token is dead** (the user unpaired
  the device, or reset their password): wipe it and start pairing again.

**1. `POST /pair`** — open a pairing. Unauthenticated; per-IP class `life_device_pair`,
10/min.

```json
{ "model": "jc3636k718c", "firmware": "0.1.0" }
```

Both optional (`{}` is fine); each ≤ 40 characters after control characters are dropped
(longer → `422`). `200`:

```json
{
  "device_secret": "<64 hex>",
  "user_code": "ABCD-EFGH",
  "verification_url": "https://tcglense.example/life-devices/pair?code=ABCD-EFGH",
  "expires_in": 600,
  "interval": 5
}
```

Show `user_code` on the screen and `verification_url` as a QR code (it is exactly
`{PUBLIC_SITE_URL}/life-devices/pair?code=<user_code>`); keep `device_secret` in RAM. The code
is 8 characters from `ABCDEFGHJKLMNPQRSTUVWXYZ23456789` shown as `XXXX-XXXX`; the user types
it (or the QR opens it pre-filled) on the signed-in `/life-devices/pair` page. `expires_in`
is seconds (the code lives 10 minutes); `interval` the poll period for step 2, in seconds.

**2. `POST /token`** — poll every `interval` seconds until approved. Unauthenticated; per-IP
class `life_device_token`, 120/min.

```json
{ "device_secret": "<64 hex>" }
```

- `200 { "status": "pending" }` — not approved yet; poll again.
- `200 { "status": "approved", "token": "tcgd_…", "device_id": 12, "name": "Kitchen table" }`
  — **exactly once**. The pairing is spent by this response and the token is never shown
  again: persist it (NVS, together with the server URL it belongs to) before anything else.
  `name` is what the user called the device. If this response is lost, the device cannot
  recover the token; the user unpairs the stranded device and pairs again.
- `401` — unknown, expired (10 minutes after `/pair`, or 10 minutes after approval), already
  exchanged, or another kind's secret: start over at step 1. Keep polling past your own
  countdown until this `401` — approval re-arms the expiry server-side.

**The game routes (3–6)** — Bearer `tcgd_…`; per-IP class `life_device`, 600/min shared by
all four. Each answers in terms of two shapes:

```json
// DeviceGame
{
  "id": 42,
  "version": "3f9a1c0b7d2e4a61",
  "name": "Friday pod",
  "format": "commander",
  "status": "active",
  "starting_life": 40,
  "started_at": "2026-12-21T19:04:11.512Z",
  "finished_at": null,
  "players": [
    { "id": 101, "position": 0, "name": "Player 1", "life": 37, "starting_life": 40,
      "rotation": 0, "result": "none" }
  ]
}
```

- `id` — the game (a life-counter session) id; `name`/`format` nullable free text (≤ 200 /
  ≤ 50 characters, control/bidi characters already removed); `status` `active` or
  `finished`; `starting_life` the game's default; `started_at`/`finished_at` RFC 3339 UTC
  (`finished_at` null while active).
- `players` — **every** seat (1–12), in `position` order (0-based, gap-free, the order the
  app shows them). `DevicePlayer = { id, position, name, life, starting_life, rotation,
  result }`: `name` 1–60 characters (an unnamed seat is `Player {n}`), `life` the current
  total (`-9999..=9999`), `rotation` the seat's screen rotation in degrees (`0`/`90`/`180`/
  `270`; ignore it if you show one seat at a time), `result` `none` while active, then
  `win`/`loss`/`draw`.
- `version` — an **opaque** string (≤ 64 characters; today 16 lowercase hex): a digest of
  every other field of this `DeviceGame`. Two answers carry the same `version` exactly when
  their content is the same, whichever server instance computed them; versions are **not
  ordered** (never compare them other than for equality). Anything the app, an MCP client or
  another device changes that this shape shows — a life total, a seat added, removed,
  renamed or reordered, the game renamed or finished — changes it; a change to something the
  shape doesn't show (commander damage, poison, a seat's deck link) does not.

**3. `GET /games?limit=<1..20>`** — the owner's **active** games, newest-started first
(`limit` default 10, clamped to 1–20).
`200 { "games": DeviceGame[], "voice_print": bool }` (`games` `[]` when none). `voice_print`
says whether this server has steps 7–9; missing means `false`. It describes the server, not a
game, so it is in no `DeviceGame` and moves no `version`. Stamps the device's `last_seen_at`. A finished game is never listed.

**4. `POST /games`** — start a game. Body, exactly one of `player_count` / `from_game_id`
(neither or both → `422`):

```json
{ "player_count": 4, "starting_life": 40, "format": "Commander" }
{ "from_game_id": 42 }
```

- `player_count` 1–12: that many unnamed seats (`Player 1` … `Player n`), each on
  `starting_life`, in the app's default arrangement for that count.
- `from_game_id` — a **rematch** of one of the owner's games (active or finished): its seats,
  names, deck links, starting life, layout and format are copied and every seat starts on its
  full total (the app's rematch, `from_session_id`). `404` when it isn't the owner's.
- `starting_life` optional, 1–9999 (default 20, or the rematched game's); `format` optional,
  ≤ 50 characters (a Commander-family format also switches on the app's commander-damage
  matrix — invisible to the device, useful in the app).

`201 { "game": DeviceGame }`. `422` for any bound above, or when the account already tracks
2000 games. **Not idempotent**: if the response is lost, do not resend — re-list (step 3);
the new game is the newest. Does not stamp `last_seen_at`.

**5. `GET /games/{game_id}?since=<version>&wait=<0..25>`** — read one game, optionally
waiting for it to change (the long poll). Stamps `last_seen_at`.

- No `since`, or a `since` different from the game's current `version`:
  `200 { "changed": true, "game": DeviceGame }` at once.
- `since` equal to the current `version`: wait up to `wait` seconds (default `0`, values
  above 25 clamped) for the game to change, then answer as above the moment it does; if it
  doesn't, `200 { "changed": false, "game": null }` when the wait is up.
- The server holds no database connection while waiting; a change made through this server
  instance ends the wait at once, and the game is re-read at least every 5 s (so a change made
  through another instance of a multi-instance deploy arrives within ~5 s).
- A game finishing is a change: the answer carries `status: "finished"` and the results.
  A finished game's results and life totals never change again; its name and format can still
  be edited in the app, which moves `version`. A device that only cares about the result may
  stop polling it (or poll rarely).
- `404` — not the owner's game, or deleted (also while waiting). `401` — the token died
  (also while waiting: an unpair or a password reset ends the wait with `401`).

**6. `POST /games/{game_id}/players/{player_id}/life`** — change one seat's life by a delta.

```json
{ "delta": -3, "change_id": "9f2c41d07a3be815-42" }
```

- `delta` — an integer, **non-zero**, `-1000..=1000` (`422` otherwise). It is applied
  relative to the seat's total **when it commits**, so changes from the app, an assistant or
  another device in the meantime compose with it instead of being overwritten. The total is
  clamped to `-9999..=9999` and the history records the movement that actually happened. One
  history row per call (`kind: "adjust"`, `counter: "life"`) — the same row the app's own tap
  commit writes — so coalesce a run of knob turns into one delta per seat before sending.
- `change_id` — required, 8–64 characters of `A–Z a–z 0–9 _ -` (`422` otherwise), unique per
  device: this change's identity, so a retry can never apply it twice. Generate it once when
  the change is frozen for sending (e.g. 16 random hex digits + `-` + a counter) and resend
  the **identical** body on every retry. The server remembers each device's `change_id`s for
  **24 hours**.
- `200 { "duplicate": false, "event_id": 555, "game": DeviceGame }` — applied; `event_id` the
  history row it wrote; `game` the whole game after it (adopt it, and its `version`).
- `200 { "duplicate": true, "event_id": 555, "game": DeviceGame }` — this `change_id` was
  already applied to this seat (a retry after a lost response): **nothing** was applied
  again; `event_id` is the original row's (it may since have been undone in the app);
  `game` is the game now.
- `422` with `"code": "change_id_reused"` — this device already used this `change_id` for a
  different game or seat in the last 24 h; nothing applied. A firmware bug — drop the change.
- `409` with `"code": "game_finished"` — the game was finished (in the app) before this change
  committed; nothing applied (a retry of a change that did apply before the finish also gets
  this). Drop every change buffered for the game and re-read it (step 5) to show the result.
- `404` — the game isn't the owner's (or was deleted), or `player_id` isn't one of its seats
  (removed in the app): nothing applied; drop the change and re-read the game.
- `422` without a `code` — a bad `delta`, or the game's 5000-change history is full: nothing
  applied; drop the change.

Checks run in this order: credential (`401`); body shape and field bounds — `delta`,
`change_id` (`400`/`415`/`422`); game (`404`); finished (`409`); seat (`404`); then, under the
game's write lock, `change_id` (duplicate / `change_id_reused`), the history cap (`422`),
apply. A duplicate is recognised only while the game is active.

**The voice routes (7–9)** — Bearer `tcgd_…`; per-IP class `life_device_voice`, 30/min shared by
the three. They exist only with `PRINT_ASSISTANT_ENABLED` (`voice_print` in step 3), and are a
plain `404` otherwise. Steps 7 and 8 have spend caps, counted apart for each: 5 a minute and
`PRINT_ASSISTANT[_VOICE]_USER_DAILY_LIMIT` a UTC day per account, whichever of its counters asks,
and `PRINT_ASSISTANT[_VOICE]_DAILY_LIMIT` a day for the whole deployment. `error` is always a
sentence fit to show. In 7 and 8 the checks run: credential (`401`), content type and
body (`400`/`413`/`415`/`422`), game (`404`), printers (`409`), then the clip's or request's own
bounds (`422`), then the caps (`429`).

**7. `POST /games/{game_id}/voice/transcribe`** — what was said. The body is the clip itself:
raw 16 kHz mono signed 16-bit little-endian samples, `Content-Type: audio/pcm`, at least a tenth
of a second, at most 512 KiB.

- `200 { "text": "two human tokens" }` — 1–500 characters: show them, then send them to step 8.
- `409` with `"code": "no_printer"` — the account has no paired printer. Answered before
  anything is spent.
- `404` — not the owner's game, or deleted. `415` — not `audio/pcm`. `413` — over 512 KiB.
  `422` — too short, not whole samples, or no words heard. `429` — a cap is used up
  (`Retry-After`). `503` — busy, or the speech service failed.
- Nothing identifies the request, so a resend is a second charge: don't retry by itself.

**8. `POST /games/{game_id}/voice/assist`** — prints for a request. Takes up to about 45 s and
prints nothing.

```json
{ "request": "two human tokens" }
```

`200`:

```json
{
  "message": "Two Human tokens.",
  "printers": [{ "id": 3, "name": "Kitchen", "online": true }],
  "proposals": [
    { "id": "<opaque>", "title": "Human", "detail": "Token Creature - Human 1/1 (TMOM 1)",
      "copies": 2 }
  ]
}
```

- `message` — a sentence to show, ≤ 300 characters. With no proposal it says why.
- `printers` — 1–5, the one to offer first in front: those online, then the longest paired.
- `proposals` — 0–5. `id` opaque, ≤ 64 URL-safe characters; `title` ≤ 80 characters; `detail`
  ≤ 80, one line, may be `""`; `copies` 1–10, what was asked for. The server remembers each for
  **this device only**, for **10 minutes**.
- `request` is 1–500 characters after trimming (`422`). The other errors are step 7's (without
  `413`/`415` for a clip); `503` also while the account has another request running.

**9. `POST /voice/proposals/{proposal_id}/print`** — print one, once its user confirmed it.

```json
{ "printer_id": 3, "copies": 2 }
```

- `200 { "duplicate": false, "job_id": 41 }` — queued, exactly once.
- `200 { "duplicate": true, "job_id": 41 }` — this proposal was already printed: `job_id` is that
  job and nothing was queued, whatever `printer_id` and `copies` say. Still answered after the
  10 minutes, for about a day.
- `404` with `"code": "proposal_expired"` — unknown, another device's, or past its 10 minutes.
  `404` without a `code` — not one of the owner's printers, or the card has left the catalog.
- `422` — `copies` outside 1–10, 20 prints already waiting on that printer, or it doesn't fit a
  strip. `429` — the account's print rate (`Retry-After`; the Import class every print shares).
- `503` with `"code": "print_unknown"` — the server lost its database while queuing: the print may
  or may not exist. Say so; send it again to find out.
- Any other error of this server's (its JSON body) means **that attempt** queued nothing. It says
  nothing about an earlier one: after an attempt whose answer was lost (a timeout, a dropped
  connection, a gateway's own error) or was `print_unknown`, only a `200` settles whether it
  printed. A `401` or a per-IP `429`, for one, is answered before the proposal is looked up.
- The same `proposal_id` may always be sent again: it can't print twice.

### What the firmware must do

- **Pairing.** Steps 1–2 exactly like the printer firmware: show the code and the QR, poll
  `/token` every `interval` s past the local countdown until `approved` or `401`, and only on
  `401` open a fresh pairing (the user may ask for one sooner). Store the token with the
  server URL it belongs to; a different server means pairing again.
- **`401` on any game route** → wipe the token, drop every buffered change, go back to
  pairing. (Never on a `404`/`409`.)
- **Choosing a game.** List active games (step 3) and let the user pick, or start one
  (step 4: a player count + starting-life preset, or a rematch of the game just finished).
  With exactly one active game the firmware may open it directly.
- **Showing a game.** Display `life + pending` for each seat, where *pending* is the sum of
  that seat's unsent and in-flight deltas, so the number moves the instant the knob does.
- **Coalescing and retries (per seat).** Each seat has an **accumulating** delta (knob turns
  not yet sent) and at most one **in-flight** change (`delta` + `change_id`, frozen). After
  ~700 ms without a turn on that seat — or when the accumulating delta would leave
  `-1000..=1000` — freeze it into the in-flight slot with a fresh `change_id` if the slot is
  empty; turns meanwhile keep accumulating separately. Never merge new turns into a frozen
  change. Send it (step 6); on `200` (either `duplicate` value) clear the slot and adopt
  `game`; on `404`/`409`/`422` drop it (and, for `404`/`409`, everything buffered for that
  game) and re-read the game; on a network error, a timeout, `5xx` or `429` **keep it and
  resend the identical body** after the backoff. Seats are independent; send at most one
  request per seat at a time and no more than ~4 writes a second in all.
- **Offline.** Turns keep accumulating while the server is unreachable (the delta stays
  bounded per seat as above); everything is replayed as deltas on reconnect, so changes made
  elsewhere meanwhile are kept, never overwritten. Buffers live in RAM only (lost on power
  loss). A frozen change whose first send is more than **12 hours** old is dropped unsent
  (past 24 h the server no longer remembers its `change_id`, so a resend could apply twice);
  tell the user.
- **Staying in sync.** Loop step 5 with `wait=25` and `since` = the `version` you hold; adopt
  every `changed: true` game and keep the new `version`. A poll answer is stale if a write
  answer was adopted after that poll was sent — discard it and poll again at once (the server
  answers immediately when your `since` is out of date). Use one connection for the long poll
  and a second for writes, so a knob turn never waits behind a 25 s poll. Poll at least every
  ~30 s while a game is open (the app's "online" is a call in the last 60 s).
- **Game ended underneath you.** `status: "finished"` (from a poll or a write's `game`) → show
  the results and stop polling; `409 game_finished` → same, after a re-read. `404` on the
  game → it was deleted: return to the list.
- **Voice.** Offer it only while `voice_print` is `true`. Show the words, then the proposals, and
  send step 9 only when the user confirms one. Never retry step 7 or 8 by itself. A `404` from
  7–9 is never a reason to pair again.
- **Backoff (steps 3–6).** Network errors and `5xx`: exponential with jitter, 2 s doubling to a 5-minute
  cap, reset by any success; `429`: wait `Retry-After`. The HTTPS connection may be kept alive
  between requests. Verify TLS (no insecure mode; plain `http://` only for a LAN self-host).
- **Clock.** The device needs none; for "time since the game started" use the response's
  `Date` header against `started_at`.

## Card displays API contract

Pairing a **card display** — an e-paper device that shows the card its owner last sent it (the
reference hardware is the Xteink X3 / X4 / X4 Pro e-readers; firmware in its own repository,
`PNRxA/tcglense-card-display-firmware`; any e-paper board can implement the protocol) — to an
account, sending it a card, and the protocol it uses to learn, fetch and acknowledge what to
show. It is the third **paired-device kind**: pairing, the device credential, the long-poll
wake-ups and the prune are the machinery it shares with the
[thermal printers](#thermal-printers-api-contract) and the
[life-counter devices](#life-counter-devices-api-contract) (`api/src/devices/`). Opt-in: with
`CARD_DISPLAYS_ENABLED` unset (the default) **none** of these routes exist (`404`) and
`/api/config`'s `card_displays_enabled` is `false`. Every route is `no-store`. Rules and
rationale: [`invariants.md`](./invariants.md#card-displays),
[`tradeoffs.md`](./tradeoffs.md#card-displays).

**Latest wins — not a queue.** A display has at most one **current card**, stored as an intent
(game, card, face, when), never as pixels. Sending a card replaces it, clearing removes it,
nothing expires and there is no history: a display asleep for a week shows the latest card when
it next wakes. The server renders the raster on demand, for the panel the display last described.

### Session-only routes (pairing, management, sending)

Out of the OpenAPI spec (SPA session flow): an API key or OAuth token is `403`
`session_required` on **every** route, sending included (v1), and there is no MCP tool. A foreign,
unknown or other-kind display is `404`, checked before the card is looked at. Per-user General
bucket, except the preview (Analytics); the two pairing routes also have a per-IP class
(`card_display_claim`, 30/min). Codes are per kind: another kind's code typed here is the generic
`404`, and vice versa. JSON bodies are at most 4 KiB.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/card-displays` | — | `CardDisplayList { displays: CardDisplayInfo[] }`, oldest first |
| `POST /api/card-displays/pairing/preview` | `PairingPreviewRequest { code }` | `PairingPreview { model, firmware, created_at, expires_at }` (the shared DTOs). The code matches case-insensitively, ignoring `-` and whitespace. Unknown, expired, already approved, malformed, or another kind's code → one generic `404` |
| `POST /api/card-displays/pairing/approve` | `ApprovePairingRequest { code, name }` | `201 CardDisplayInfo`. `name` 1–40 characters after control/bidi characters are dropped (`422`, checked **before** the code, so a bad name never spends it). Same lookup and `404` as the preview; single use. `422` when the account already has **12** card displays |
| `PATCH /api/card-displays/{id}` | `RenameCardDisplayRequest { name }` | `CardDisplayInfo` — rename (same name rule) |
| `DELETE /api/card-displays/{id}` | — | `204` — unpair: the token stops working at once, the display's state goes with it, a waiting long poll ends (`401`) |
| `PUT /api/card-displays/{id}/card` | `SendDisplayCardRequest { game, card_id, face? }` | `CardDisplayInfo` — this is now the display's card. Nothing is rendered here; a waiting poll is woken. `card_id` is the external card id (1–64 characters, else `422`); unknown game or card `404`; `face` is 0-based, default `0` (the card itself, or a multi-faced card's front), out of range `422`; a card (or face) with no image of its own `422` with `code: "no_image"` — including face `1` of a split or adventure card, whose one image is face `0`. Sending the same card again is a new version: it asks for a redraw |
| `DELETE /api/card-displays/{id}/card` | — | `CardDisplayInfo` — nothing to show; a waiting poll is woken. Idempotent: clearing an already empty display changes nothing, its version included |
| `GET /api/card-displays/{id}/preview?game=&card_id=&face=` | — | `CardDisplayPreview` — the raster the display would get for that card (`game` defaults to `mtg`), or with no parameters for its current card (`404` when it has none; `game` or `face` without a `card_id` is `422`), on the panel it last reported — before its first check-in, 480 × 800, 1-bit, rotation 0. Sends nothing. The send's refusals, plus `503` when the card's image could not be fetched just now |

```ts
CardDisplayInfo = {
  id, name, model: string | null, firmware: string | null,
  created_at, last_seen_at: string | null, online: boolean,
  panel: { width, height, bits, rotation } | null,          // null before the first check-in
  battery_percent: number | null,                            // 0..100, when it has reported one
  current: { game, card_id, face, name, set_code, collector_number, sent_at, version } | null,
  shown: { version, status: 'shown' | 'failed', at, detail: string | null } | null,
}
CardDisplayPreview = { width, height, bits, rotation, upright_width, upright_height, raster }
```

- **On screen or waiting:** the card is on the display when `current.version == shown.version`
  and `shown.status == "shown"`; `failed` with the same version means the display tried and could
  not; anything else means it has not woken yet. `online` keeps the shared meaning (seen in the
  last 60 s), so a healthy display, which mostly sleeps, usually reads `false`. `last_seen_at` is
  its last `/state` call.
- `current.name` / `set_code` / `collector_number` come from the catalog. If it has since dropped
  the printing, `name` is the `card_id` and the other two are empty strings.
- `CardDisplayPreview.raster` is standard base64 (the printer preview's field and encoding) of
  exactly the bytes the device would fetch, in the panel's **native** scan order
  (`width × height`). Turn it **counter-clockwise** by `rotation` degrees to draw it upright
  (`upright_width × upright_height`).

Never a token or hash. A password reset unpairs every device of every kind (and spends any
pairing approved but not yet collected); deleting the account cascades.

### Card display device protocol

The contract the display firmware implements. Base: `{server}/api/card-displays/device`. JSON
bodies need `Content-Type: application/json` and are at most 4 KiB. Errors are
`{ "error": "<message>" }` — branch on the status, never on the message. A `429` (per-IP limit)
carries `Retry-After` (whole seconds). Nothing here is cacheable (`Cache-Control: no-store`).
Every response object may gain fields: **ignore unknown fields**.

**Credentials.** Two, never mixed:

- During pairing, the device's `device_secret` (64 hex characters) in the body of `/token`.
- After pairing, the device token `tcge_<64 hex>` (69 characters) as
  `Authorization: Bearer tcge_…` on steps 3–5. It reaches only this display's own current card
  and is accepted by no other route (a plain `401` there, including the other kinds' device
  routes and `/api/mcp`); steps 3–5 accept nothing but it. **A `401` on steps 3–5 means the token
  is dead** (the user unpaired the display, or reset their password): wipe it and pair again.

**1. `POST /pair`** — open a pairing. Unauthenticated; per-IP class `card_display_pair`, 10/min.

```json
{ "model": "xteink-x4-pro", "firmware": "0.1.0" }
```

Both optional (`{}` is fine); each ≤ 40 characters after control characters are dropped
(longer → `422`). `200`:

```json
{
  "device_secret": "<64 hex>",
  "user_code": "ABCD-EFGH",
  "verification_url": "https://tcglense.example/card-displays/pair?code=ABCD-EFGH",
  "expires_in": 600,
  "interval": 5
}
```

Show `user_code` and `verification_url` as a QR code (it is exactly
`{PUBLIC_SITE_URL}/card-displays/pair?code=<user_code>`); keep `device_secret` in RAM. The code
is 8 characters from `ABCDEFGHJKLMNPQRSTUVWXYZ23456789` shown as `XXXX-XXXX`; the user types it
(or the QR opens it pre-filled) on the signed-in `/card-displays/pair` page. `expires_in` is
seconds; `interval` the poll period for step 2, in seconds.

**2. `POST /token`** — poll every `interval` seconds until approved. Unauthenticated; per-IP
class `card_display_token`, 120/min.

```json
{ "device_secret": "<64 hex>" }
```

- `200 { "status": "pending" }` — not approved yet; poll again.
- `200 { "status": "approved", "token": "tcge_…", "device_id": 12, "name": "Desk display" }`
  — **exactly once**. The pairing is spent by this response and the token is never shown again:
  persist it (NVS, together with the server URL it belongs to) before anything else. If this
  response is lost, the device cannot recover the token; the user unpairs the stranded display
  and pairs again.
- `401` — unknown, expired (10 minutes after `/pair`, or after approval), already exchanged, or
  another kind's secret: start over at step 1.

**The frame routes (3–5)** — Bearer `tcge_…`; per-IP class `card_display_device`, 300/min shared
by all three.

**3. `GET /state?width=&height=&bits=&rotation=&have=&wait=&battery=`** — describe the panel,
learn what to show. Stamps the display's `last_seen_at` and stores the panel.

- `width`, `height` (required) — the raster's dimensions in pixels in the panel's **native scan
  order**, so its bytes can be copied straight into a framebuffer. Each 64–1600, and
  `width × height ≤ 1 000 000`.
- `bits` (required) — grey depth, `1` or `2`.
- `rotation` (default `0`) — `0`, `90`, `180` or `270`. The server composes an **upright** image
  of `width × height` (rotation 0/180) or `height × width` (90/270) and turns it **clockwise** by
  `rotation` degrees to get the native raster. An 800 × 480 landscape panel held portrait reports
  `width=800&height=480` with `rotation=90` or `270`, depending on how it is mounted.
- A missing, malformed or out-of-range panel value is `422` (and not recorded as a check-in).
- `have` — the `version` the display is showing now (omit it when it shows none).
- `wait` — seconds, `0`–`25` (default `0`, larger is clamped; not a whole number is `400`). When
  `have` **is** the current version the answer is held until that changes or the wait is up;
  otherwise it comes at once. The server holds no database connection while waiting. A change made
  through this server instance ends the wait at once; one made through another instance of a
  multi-instance deploy arrives within ~5 s. An unpair or password reset ends it with `401`.
- `battery` — optional whole percent `0`–`100`, shown on the management page. Anything else is
  ignored.

`200`:

```json
{ "version": "9f2c41d07a3be815", "frame": null, "next_check_seconds": 900 }
{ "version": "41ab09c3d2e4f560",
  "frame": { "width": 800, "height": 480, "bits": 1, "size": 48000 },
  "next_check_seconds": 900 }
```

- `version` — an **opaque** string (today 16 lowercase hex characters), the identity of what the
  display should be showing. It changes whenever that does: a card sent (even the same one again),
  a clear, a different panel report, or a server renderer change. Persist the version last drawn
  and compare for equality only; versions are not ordered. "Nothing to show" has a version too.
- `frame` — the raster to fetch (`size` in bytes), or `null`: nothing to show, draw the idle
  screen.
- `next_check_seconds` — the server's suggested sleep before the next timed wake (900 today).
  Clamp it to 60–86400; a device may ignore it.

**4. `GET /frames/{version}/raster?offset=<n>&limit=<m>`** — the raster of the version `/state`
answered. `Content-Type: application/octet-stream`, `Content-Length` always set. With neither
parameter, all `size` bytes. With either, a chunk: `offset` defaults to 0 and `limit` defaults to
— and is capped at — 16,384 bytes; the last chunk may be shorter.

- `416` with `Content-Range: bytes */<size>` — `offset` at or past the end (read while
  `offset < size`).
- `404` — `version` is not this display's **current** version (a newer card was sent, maybe
  between two chunks; or there is nothing to show). Drop what was read and call `/state` again.
- `503` — the card's image can't be had just now. Keep showing the old card, keep the old `have`,
  and try again on the next wake. A transient failure (a timeout, a provider 5xx) is retried by
  the very next request; an image the provider definitively refuses (a 4xx such as 403 or 404) is
  remembered by the image cache for up to 6 h, in that server process, so the 503 can last that
  long.

**5. `POST /frames/{version}/ack`** — how drawing it went. Body
`{ "status": "shown" | "failed", "detail": "optional, ≤ 200 characters" }` → `204`. Send it for a
`frame: null` version too, once the idle screen is drawn. Any version is accepted, but only a
report on the still-current one is recorded; safe to repeat. Any other `status`, or a longer
`detail`, is `422`.

**Raster format.** Row-major, rows top to bottom, each row padded with zero bits to a whole byte,
in the native scan order of the panel the display described. `size == row bytes × height`.

- `bits=1` — 1 bit per pixel, the most significant bit of each byte the leftmost pixel, `1` =
  black, `0` = white (the printer raster's convention). A row is `ceil(width / 8)` bytes.
- `bits=2` — 2 bits per pixel, the most significant pair the leftmost pixel, the value its
  **darkness**: `0` white, `1` light grey, `2` dark grey, `3` black. A row is `ceil(width / 4)`
  bytes.

Many e-paper controllers use the opposite polarity (`1` = white): invert while copying. The card
is scaled to fit the upright image, centred, on white; error-diffused to the panel's levels.

**Wake behaviour.** E-paper keeps its image unpowered, so a battery device sleeps (deep sleep,
Wi-Fi off) between checks:

- **Timed wake**, every `next_check_seconds` (clamped to 60 s–24 h): Wi-Fi up, one
  `/state?wait=0` with `have`; if the version changed, fetch, draw, persist the version, ack;
  sleep.
- **Button wake**: the same check, then stay awake long-polling (`wait=25` back to back) for an
  "awake window" — 120 s by default, restarted by each new frame or button press — so "press the
  button, then send from the phone" updates within a second or two. Then sleep.
- Never a permanently open long poll on battery. A mains-powered device may long-poll
  continuously; the server allows it.
- After a network error or a `5xx`, back off a few seconds while awake, or just sleep until the
  next wake.

## Tools API contract — life counter

`/api/tools/{game}/...` is the **tools** namespace: play aids backed by the caller's own rows,
which are neither catalog reads nor holdings. Grouped under `tools` so a second tool adds a path
segment rather than a new top-level route family — the API mirror of the SPA's `/tools` section
(placed the way `/keywords` is: a hub, a per-game index, then the tool).

The first tool is the **life counter** (leagues, the second, sit on top of it — see
[below](#tools-api-contract--leagues)). Authenticated (`AuthUser` reads /
`WritableUser` writes), game-namespaced, in the router's `private` group (so every response is
`Cache-Control: no-store` and per-user rate limited), and documented in the OpenAPI doc under the
`Tools` tag — an API key can drive it.

A tracked game is three tables: `entities/life_session.rs` (`life_sessions` — one game, carrying
an optional `name`/`format`, its `starting_life`, a seat-placement `layout` slug, `status`
(`active` / `finished`) and `started_at`/`finished_at`), `life_session_player.rs`
(`life_session_players` — one **seat**: `position`, `name`, an optional `deck_id` **or**
`commander_card_id`, its own `starting_life`, the current `life`, a screen `rotation`, and a
`result`), and `life_event.rs`
(`life_events` — one **change**: `delta`, `life_after`, `kind`, plus the counter axis `counter` +
`source_player_id`). Sessions cascade-delete from `users`; seats and events cascade from the
session.

**Ownership.** A seat and an event have no `user_id` — they hang off `session_id` — so every
seat/event-scoped route first proves the parent session belongs to the token user; a session, seat
or event that isn't the caller's is a **404** (never 403 — no existence oracle over session ids),
matching the decks surface.

**A finished game is immutable.** Life changes, seat edits, seat add/remove/reorder and undo all
require `status == "active"` and answer **409** otherwise — a recorded result already counts
towards the per-deck record, so letting the game move afterwards would rewrite history. Start a
rematch instead (`from_session_id`).

**A seat says what was played in one of two mutually exclusive ways.** `deck_id` names one of
*your* decks, which is what builds a per-deck record. `commander_card_id` instead names a card — for
the opponents you'll never have a deck for but whose commander you always know. A seat carrying both
is a **422**: a deck already knows its own commander, so the pair would leave "what was played here"
ambiguous, and it's the kind of ambiguity that shows up as a wrong record rather than an error.

**Both links are orphan-tolerant.** Neither column carries a **foreign key** (the call
`price_alerts.card_id` makes): deleting a deck you've played — or a catalog re-import removing a card
row — must neither fail nor delete the game. Reads report the link as absent (both the id *and* the
resolved name come back `null`), and the record read inner-joins `decks` scoped to the caller, so a
deleted — or never-owned — deck contributes nothing rather than dangling. A **rematch** treats a
*copied* reference differently from an explicit one: a copied id that no longer resolves is dropped
so the old pod stays re-playable, where an explicit one is still a `404`.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/tools/{game}/life/sessions` | — | `{ data: LifeSession[] }` — the caller's tracked games, newest-started first, each with its seats inlined but **no** history. `?status=active\|finished` narrows (`422` for anything else); `?limit` is clamped to `1..=200` (default 50). Four queries regardless of page size |
| `POST /api/tools/{game}/life/sessions` | `{ name?, format?, starting_life?, layout?, counters?, players[], from_session_id? }` | `LifeSessionDetail` — start a game. Each `players[]` entry is `{ name?, deck_id?, commander_card_id?, starting_life?, rotation? }` (`commander_card_id` is an **external** card id, and is mutually exclusive with `deck_id` — both is a `422`, one the catalog doesn't hold is a `404`); an unnamed seat becomes `Player {n}`, a seat with no `starting_life` inherits the session's (default 20), and a seat with no `rotation` takes the layout's own. `from_session_id` **rematches**: the seats, decks, rotations, starting life, layout and format of that earlier game are copied and a fresh game begins on full life; any field stated explicitly still wins, and a non-empty `players` replaces the copied seats. `422` no seats / more than 12 / unknown `layout` / off-vocabulary `rotation` / `starting_life` outside `1..=9999` / over the per-game cap (2000); `404` unknown game, a `from_session_id` that isn't the caller's, or a `deck_id` that isn't one of their decks. `counters` is any of `commander_damage` / `poison` / `energy` / `experience` (naming `life` is a `422` — it is always tracked); absent takes the rematched game's, else the format's default. The session and its seats commit as one transaction |
| `GET /api/tools/{game}/life/sessions/{session_id}` | — | `LifeSessionDetail` — one game in full: header, seats, **every** recorded change in order (returned whole — a session is capped at 5000 changes), and `counters`: where every non-life counter now stands, folded out of those same events by the same `replay_seat` an undo uses, so a client never re-implements the replay. `league` is the league match the game is (see [leagues](#tools-api-contract--leagues)), or `null` — carried by every `LifeSessionDetail`, the write echoes included |
| `PUT /api/tools/{game}/life/sessions/{session_id}` | `{ name?, format?, layout?, counters? }` | `LifeSession` — relabel, re-seat, or change what the game tracks. Each field optional (absent = unchanged, blank clears `name`/`format`, an empty `counters` array turns them all off). Allowed on a finished game too: relabelling history isn't rewriting it — and neither is choosing what to show of it, so a counter switched off keeps its recorded values |
| `DELETE /api/tools/{game}/life/sessions/{session_id}` | — | `204` — delete the game (seats + history cascade; a finished game's contribution to the deck records goes with it) |
| `POST /api/tools/{game}/life/sessions/{session_id}/finish` | `{ winner_player_id }` | `LifeSessionDetail` — record the result: the named seat is a `win` and every other a `loss`; `null` records a `draw` for the whole table. Stamps `finished_at`, flips `status`, and from here the game counts towards the per-deck record. `404` a winner that isn't one of the game's seats; `409` already finished |
| `POST /api/tools/{game}/life/sessions/{session_id}/players` | `{ name?, deck_id?, commander_card_id?, starting_life?, rotation? }` | `LifeSessionDetail` — seat another player (appended, on their own full life). Takes the same seat shape as `players[]` above, so `deck_id`/`commander_card_id` stay mutually exclusive (`422` for both). `422` over 12 seats; `409` on a finished game |
| `PUT /api/tools/{game}/life/sessions/{session_id}/players/reorder` | `{ player_ids }` | `LifeSessionDetail` — set the seat order (the other half of "where does everyone sit"). Must be **exactly** the game's seats, each once (`422` otherwise — a partial list would silently collapse the order the client didn't send). Positions are rewritten 0-based and gap-free |
| `PUT /api/tools/{game}/life/sessions/{session_id}/players/{player_id}` | `{ name, deck_id?, commander_card_id?, rotation? }` | `LifeSeat` — a **full replace** of the seat's editable state, not a patch: an absent/null `deck_id`/`commander_card_id` unlinks what was there and an absent `rotation` resets the seat upright. The two links stay mutually exclusive (`422` for both). Life and starting life are deliberately not editable here — a wrong total is corrected through the life route, so it lands in the history |
| `DELETE /api/tools/{game}/life/sessions/{session_id}/players/{player_id}` | — | `LifeSessionDetail` — remove a seat (its history goes with it) and renumber the rest. `422` on the last seat — delete the game instead |
| `POST /api/tools/{game}/life/sessions/{session_id}/players/{player_id}/life` | `{ delta }` **or** `{ life }`, plus `{ counter?, source_player_id? }` | `LifeChange { player, event, counter }` — the hot path. Send **exactly one** of `delta`/`life` (`422` for neither or both): `delta` is a relative change (what the SPA commits after batching a run of taps, so the history reads "lost 5" rather than five "lost 1" rows, `\|delta\| <= 1000`), `life` an absolute correction recorded as `kind: "set"`. `counter` picks which number moves — absent means `life`, so a pre-#595 client is unaffected; `commander_damage` **requires** a `source_player_id` and every other counter **refuses** one (both `422`), a source that isn't a seat of this game is a `404`, and a seat sourcing damage to itself is a `422`. Values clamp to the counter's own range (`-9999..=9999` for life, `0..=999` for the rest) and the stored `delta` is the movement that **actually** happened, so a tap at the floor records `0`, not a phantom loss. Answers with just the seat, its event, and — for a non-life counter — where that counter now stands, so the client patches its state without a re-read; deliberately not the whole game. `422` an untracked/unknown `counter`, or when the session's 5000-change cap is full |
| `DELETE /api/tools/{game}/life/sessions/{session_id}/events/{event_id}` | — | `LifeSessionDetail` — undo one change, from **anywhere** in the history. The seat's remaining chains are re-folded from their starting values (`handlers/tools/life/replay.rs`), so a mis-tap found three turns later is undone correctly instead of leaving every later value off by the same amount: a relative change shifts, an absolute `set` still pins its own value and only its derived `delta` moves. Chains are independent, so undoing a poison tap leaves life — and every other commander's damage — untouched. Works on a counter the game has since stopped tracking: hiding a counter must not strand its rows |
| `GET /api/tools/{game}/life/decks` | — | `{ data: LifeDeckRecord[] }` — the per-deck win/loss record, most-played first (then by name). `?deck_id=` narrows to one deck (what a deck's own page asks for). Derived, never stored: only **finished** sessions with a recorded result count, so an abandoned game can't dilute a win rate |
| `GET /api/tools/{game}/life/stats` | — | `LifePlayStats` — the caller's **play stats** over finished games, three sections kept apart: `tracked` (every finished game, no seat is "you": `games`, tracked time = `finished_at − started_at` as `average_/median_/longest_seconds` over `timed_games` (null/negative skipped), `by_month` contiguous UTC `YYYY-MM` with zero months, `by_pod_size`, `by_format` case-folded, `null` = no format); `your_decks` (exactly the per-deck record's seats — its `summary` equals `life/decks` summed; `tables`, `shared_table_games` = games with two or more such seats, both counted; `by_commander` keyed by the deck's **current** command zone by card name (any printing), partners one row, `commanders: []` = no commander; `by_seat` = 0-based seat order, not turn order; `by_pod_size`; `by_format`); `combat` (commander damage `damage_dealt`/`damage_taken` + per-game over `games` that tracked it, `knockouts` dealt (21+ from one of those seats), `losses` = one cause per lost seat: 21 commander damage from one source → 10 poison → life ≤ 0 → `not_recorded`; `lethal_sources` top 10 by typed name + `playing`, `name: null` = a seat that left, `lethal_sources_total` exact). Every `win_rate` null with no games. Events summed in grouped SQL; per-user Analytics class |

`LifeSession = { id, game, name, format, starting_life, layout, counters, status, players,
started_at, finished_at, created_at, updated_at }`, `LifeSessionDetail = { session, events,
counters, league }` (`league` is `LifeLeagueRef = { league_id, league_name, match_id, round,
table_number }` or `null`; a wrapper rather than a second copy of the header's fields — the session's `counters`
is *which* are tracked, the detail's is *where they stand*), `LifeSeat = { id, position, name, deck_id,
deck_name, commander_card_id, commander_name, starting_life, life, rotation, result }` (the
commander id is **external**, and both resolved names are `null` when the reference no longer looks
up), `LifeEvent = { id, player_id, delta,
life_after, kind, counter, source_player_id, created_at }`, `LifeCounter = { player_id, counter,
source_player_id, value }` (only counters a seat's history has touched appear — an absent entry is
`0`, and a seat's life is on the seat itself), and `LifeDeckRecord = { deck_id, deck_name, games, wins, losses,
draws, win_rate, last_played_at }` — `win_rate` is `wins / games` in `0.0..=1.0`, or **`null`**
with no games (never a misleading `0%` for an unplayed deck; the SPA additionally withholds the
figure below 5 games while still showing the raw W–L–D).

**Vocabularies** (all validated server-side, so a stored value is always one the client can
render). `status`: `active` / `finished`. `result`: `none` / `win` / `loss` / `draw`. `kind`:
`adjust` / `set`. `counter`: `life` / `poison` / `energy` / `experience` / `commander_damage`
(a session's own `counters` list is the same minus `life`, which is always tracked, in the display
order `commander_damage`, `poison`, `energy`, `experience`). `rotation`: `0` / `90` / `180` / `270` degrees clockwise, naming the table edge
that seat reads from — `0` the near edge, `90` the **left**, `180` the far, `270` the right (a
clockwise quarter turn sends the text's "up" from the near edge to the left one). `layout`, each a
physical arrangement rather than a cosmetic one:

| Slug | Arrangement | Default at |
|------|-------------|-----------|
| `rows` | One seat per full-width row, all upright — one person holding a phone | 1 player |
| `facing` | Two banks split **near/far** (bottom and top rows), the far bank rotated 180° — the device flat between two sides of a table, short edge towards you. An odd seat count joins **your** bank (three players = two here, one across) | 2–3 players |
| `facing-solo` | `facing` with the odd seat sent **across** instead (three players = you alone, two across) | — |
| `sides` | Two banks split **left/right** (columns), read from the left (90°) and right (270°) edges — the device lying *lengthways* between the two sides, which is the split a landscape screen wants. Odd seat joins **your** (left) bank | — |
| `sides-solo` | `sides` with the odd seat sent **across** instead (three players = you alone on the left, two on the right) | — |
| `pinwheel` | One seat per edge, each a quarter turn from the last — a pod around a device in the middle | 4 players |
| `grid` | Two columns, all upright — one person holding a tablet | 5+ players |

The four **two-bank** slugs are one table (`two_bank` server-side, `TWO_BANK` in the SPA) crossing
two independent choices — the **axis** the banks split on (`facing*` near/far vs `sides*`
left/right) and where an odd table's **extra seat** goes (the plain slug keeps it in your bank,
the `-solo` one sends it across, so the lone seat can be on either side). Neither is expressible
as a rotation or a seat reorder, which is why each combination is its own slug; at an even count
the banks split evenly and each `-solo` coincides with its sibling, so the SPA offers a `-solo`
only at odd counts ≥ 3. Both axes stay on offer at every count they fit — the picker can't see
which way round the device is being held, so `sides` is a choice rather than a viewport inference.

`web/src/lib/lifeCounters.ts` mirrors the counter vocabulary and the format defaults the same
way, also pinned by a unit test on each side. `web/src/lib/lifeLayout.ts` mirrors the slug list,
the per-count defaults **and** the per-seat default rotations, with unit tests on each side
pinning them together — a slug added on one side
only would either be rejected by the API or render as something other than its name. The layout
only *seeds* a seat's rotation; the stored `rotation` is the truth afterwards, so one player at an
unexpected side of the table can be turned without changing the layout.

## Tools API contract — leagues

A pod / league tracker on top of the life counter: a **roster**, **rounds** of pairings (one pod
per match, or a **bye**), and **standings** plus per-deck win rates **derived** from the
life-counter games the matches are played as. Same posture as the life counter: authenticated
(`AuthUser` reads / `WritableUser` writes — a read-only key is `403` on every write), in the
`private` group (`no-store`, per-user General class), under the OpenAPI `Tools` tag. Tables:
`leagues` (`entities/league.rs`), `league_players` (the roster), `league_matches` (one pod in a
round; `session_id` the linked `life_sessions.id`, FK-less, unique), `league_match_players`
(who sits at a match, in seat order), plus the life seat column
`life_session_players.league_player_id` (which member sits in a seat — written only by this
module).

**Ownership.** A member and a match have no `user_id`; every route loads the league first, so a
league that isn't the caller's — or a member / match that isn't in **this** league — is a
**404** (never 403) on every route. **A finished league** (`status: "finished"`) refuses every
roster, round and match write with **409**; `PATCH` (header, and `status: "active"` to reopen),
`DELETE` and the reads still work.

**Results come only from the life counter.** A match is `pending` until it is started (a new
game) or a game is attached; its state is then the game's (`active` / `finished`), and a
finished game's seat results are what the standings fold. Nothing is stored: deleting the game
returns the match to `pending` and its result leaves the standings; deleting a match or a league
**never deletes a life session** — it only clears the seats' link. A rematch of a league game
(`from_session_id`) is an ordinary game — the link is never copied.

| Method & path | Body | Returns |
|---------------|------|---------|
| `GET /api/tools/{game}/leagues` | — | `{ data: League[] }` — the caller's leagues, newest first, each with its counts. Four queries whatever the count (≤ 200 per game) |
| `POST /api/tools/{game}/leagues` | `CreateLeagueRequest { name, format?, pod_size?, starting_life?, win_points?, draw_points?, loss_points?, players?: string[] }` | `LeagueDetail`. Defaults: pod size 4, starting life 40, 3 / 1 / 0 points. `422`: blank/oversized name (≤ 200), format > 50, pod size outside `2..=12`, starting life outside `1..=9999`, points outside `0..=100`, a player name blank/over 60 or listed twice (case-insensitively), over 64 players, over 200 leagues for the game |
| `GET /api/tools/{game}/leagues/{league_id}` | — | `LeagueDetail` — one bounded read (a fixed number of queries whatever the size) |
| `PATCH /api/tools/{game}/leagues/{league_id}` | `UpdateLeagueRequest { name?, format?, pod_size?, starting_life?, win_points?, draw_points?, loss_points?, status? }` | `LeagueDetail`. Absent = unchanged, a blank `format` clears it; `status` `active` / `finished` (else `422`). Allowed on a finished league. A scoring change re-scores every recorded result |
| `DELETE /api/tools/{game}/leagues/{league_id}` | — | `204` — the league, roster and matches go; the games stay (their seat links cleared) |
| `POST /api/tools/{game}/leagues/{league_id}/players` | `AddLeaguePlayerRequest { name, deck_id?, commander_card_id? }` | `LeagueDetail`. The default deck (one of yours — else `404`) **or** commander (external id — else `404`; both = `422`) is what a started match seats the member with. `409` a name already on the roster (case-insensitively); `422` a full roster (64) |
| `PATCH /api/tools/{game}/leagues/{league_id}/players/{player_id}` | `UpdateLeaguePlayerRequest { name?, deck_id?, commander_card_id?, dropped? }` | `LeagueDetail`. Absent = unchanged; `deck_id` / `commander_card_id` take `null` to unlink, and linking one clears the other unless the request names both (`422`). `dropped: true` keeps the record but skips them when pairing. A rename never touches played games' seat names |
| `DELETE /api/tools/{game}/leagues/{league_id}/players/{player_id}` | — | `LeagueDetail`. `409` if the member is in **any** match (a bye included) — drop them instead; the roster is renumbered |
| `POST /api/tools/{game}/leagues/{league_id}/rounds` | `CreateLeagueRoundRequest { method?, pod_size? }` | `LeagueDetail` — draw round `latest + 1` over the active (not dropped) members. `method` `swiss` (default: shuffle, then stable-sort by points — ties random, round 1 fully random) or `random` (a uniform shuffle). `pod_size` overrides the league's for this round. Pod size 2: an odd member out gets a bye (the lowest-ordered without one yet, else the lowest), and pairs avoid rematches whenever a rematch-free round exists. Pod size ≥ 3: no byes; `ceil(n / pod_size)` balanced pods (sizes differ by ≤ 1, larger first), or `floor` pods when `ceil` leaves the smallest more than one short — never a pod above 12 (5 at pod size 4 = one pod of 5; 6 = 3+3; 7 = 4+3; 10 = 4+3+3). `409` the latest round still has a `pending` or `active` match; `422` an unknown method, a bad pod size, fewer than two active members, over 100 rounds or 1000 matches |
| `POST /api/tools/{game}/leagues/{league_id}/matches` | `CreateLeagueMatchRequest { player_ids, round? }` | `LeagueDetail` — a hand-made pod of 1 (a **bye**) to 12 distinct members in seat order, as the next table of `round` (absent: the latest round, else 1). `422` an empty/oversized/repeating list, an id not on this roster, a round outside `1..=100`, over 1000 matches |
| `POST /api/tools/{game}/leagues/{league_id}/matches/attach` | `AttachLeagueMatchRequest { session_id, round? }` | `LeagueDetail` — turn one of your life games (active **or finished**) into a match: each seat maps to the member whose name matches it trimmed and case-insensitively; an unmatched seat name adds a member (carrying the seat's deck/commander, if it still resolves, as their default). The seats' `league_player_id` is written (on a finished game too — metadata only, never life or result). `404` a session that isn't yours for this game; `409` the game is already a match (in any league — an attach racing it into another league included); `422` fewer than two seats, two seats answering to one member, a full roster, a bad round, the match cap |
| `DELETE /api/tools/{game}/leagues/{league_id}/matches/{match_id}` | — | `LeagueDetail` — removes the match (and a bye) only; its game is kept, its seats' links cleared |
| `POST /api/tools/{game}/leagues/{league_id}/matches/{match_id}/start` | — | `LeagueMatchStarted { session: LifeSessionDetail, league: LeagueDetail }` — open a life game for a **pending** match and link it in one transaction: named `"{league} — Round {r}, Table {t}"`, the league's format and starting life, the default layout/rotations for the table size, the format's default counters, one seat per member in seat order with their default deck/commander if it still resolves. `session.league` is filled. `409` a bye, or a match whose game still exists (a deleted game's match starts afresh); `422` the per-game tracked-game cap (2000) |

`League = { id, game, name, format, pod_size, starting_life, win_points, draw_points,
loss_points, status, player_count, round_count, match_count, finished_match_count, created_at,
updated_at }` (`round_count` is the highest round, `0` before the first; `finished_match_count`
counts matches whose game exists and is finished).

`LeagueDetail = { league: League, players: LeaguePlayer[], standings: LeagueStanding[], rounds:
LeagueRound[], decks: LeagueDeckRecord[] }`:

- `LeaguePlayer = { id, position, name, deck_id, deck_name, commander_card_id, commander_name,
  dropped }` — the default link; one that no longer resolves reads as `null` (id and name).
- `LeagueStanding = { league_player_id, name, rank, played, wins, losses, draws, byes, points,
  win_rate, dropped }` — every member, dropped ones flagged. `points = wins·win_points +
  draws·draw_points + losses·loss_points + byes·win_points`; `played` excludes byes; `win_rate`
  is `wins / played` or **`null`** with no games (never `0`). Ordered by points, wins, win rate
  (null lowest), roster position; members level on the first three share a `rank` (1, 1, 3).
- `LeagueRound = { round, matches: LeagueMatch[] }`, `LeagueMatch = { id, round, table_number,
  state, session_id, players: LeagueMatchSeat[] }` — `state` is `bye` / `pending` / `active` /
  `finished`, derived; `session_id` is `null` while pending (including a deleted game).
  `LeagueMatchSeat = { league_player_id, name, result, life }` — `result` (`none` / `win` /
  `loss` / `draw`) and `life` from the member's seat in the linked game, `null` for a pending
  match, a bye, or a member whose seat has left the game.
- `LeagueDeckRecord = { league_player_id, player_name, deck_id, deck_name, commander_card_id,
  commander_name, played, wins, losses, draws, win_rate }` — per (member, what their seat
  played): the deck if it still resolves, else the commander (external id), else both `null`
  (**unknown** — a deleted deck lands here). Most-played first, then win rate, then roster
  position.

Only finished games with a recorded result count, and only seats linked to this roster: a guest
seat added mid-game is ignored.

## Tools API contract — the online table (play)

The second tool in the namespace: an **online manual table**. A host opens a *room*, shares
its six-character invite code, friends take *seats* and load a deck, and the host starts the
game — from which point the table lives on **one WebSocket per tab** and the REST routes only
get you from "nobody has a seat" to "everybody has a deck". Handlers in
`api/src/handlers/tools/play/`, the table itself in `api/src/play/` (a pure engine), rules in
`docs/invariants.md`, rationale in `docs/tradeoffs.md`.

Unlike the life counter this is **half an account feature and half a guest feature**, and the
route groups say so. Opening and listing rooms take `SessionUser` and sit in the router's
`private` group (per-user limited). Everything a *seat* does — reading a room by code,
joining, loading a deck, readying, leaving, and the socket upgrade — is reachable with no
account at all, authorized by the **seat token** rather than a session, and per-IP limited
(`IpRoute::PlayPublic` ~60/min; `join` gets its own `IpRoute::PlayJoin` ~20/min because it
writes a row per call). `DELETE .../rooms/{code}` sits in that **public** group too, despite
being host-session-only: axum wires one method router per path and it shares the public
by-code read's path, so it is per-IP rather than per-user limited — which changes nothing
about who may call it. The seat token's header is in the CORS allow-list alongside
`Authorization` (`router::cors_layer`), or a cross-origin SPA could not present it at all. Everything is `Cache-Control: no-store`, and nothing is in the OpenAPI
document (`INTENTIONALLY_UNDOCUMENTED`): an API key is refused outright, and the socket isn't
JSON at all.

Three tables. `entities/play_room.rs` (`play_rooms` — `code` [the public identity, unique,
stored upper-case], `game`, `host_user_id` [FK-less], `label`, `format`, `starting_life`,
`max_players`, `status`, `state` [the whole `RoomState` as JSON, NULL while the room is a
lobby], `created_at`/`updated_at`) and `entities/play_seat.rs` (`play_seats` — `room_id` [FK,
`ON DELETE CASCADE`], `seat_index`, `user_id` [NULL for a guest and for an assistant seat],
`assistant_user_id` [set only on an **assistant seat** — the account whose MCP credential
seated its AI assistant; FK-less; unique per `(room_id, assistant_user_id)`], `display_name`,
`token_hash`, `deck_source`/`deck_ref`/`deck_name`/`deck_json`, `ready`; indexed by
`assistant_user_id` alone too, `idx_play_seats_assistant_user`, for the MCP deck seal's per-call
probe), and `entities/play_assistant_tombstone.rs` (`play_assistant_tombstones` — `room_id`
[FK, `ON DELETE CASCADE`], `user_id` [FK-less], `created_at`; unique per `(room_id, user_id)`,
indexed by `user_id`: the **seal tombstone** an assistant's MCP `leave_play_room` leaves, so the
deck seal holds while the room is still a lobby; a re-join or the account's own seat leaving
deletes it). Migrations `m20240101_000086_create_play_tables.rs`,
`m20240101_000093_add_play_seats_assistant.rs`,
`m20240101_000094_add_play_seats_assistant_user_index.rs` and
`m20240101_000095_create_play_assistant_tombstones.rs`.

**The two opaque strings are not the same thing.** The **invite code** is six characters from
`ABCDEFGHJKLMNPQRSTUVWXYZ23456789` (no `0`/`O`/`1`/`I`, so a code read aloud can't be mistyped
into a different live room), normalised upper-case on every lookup, and **public** — it is not
a credential, which is why the routes keyed by it authorize on something else. The **seat
token** is the credential: 32 CSPRNG bytes through `auth::secret`, stored only as its SHA-256
digest, returned exactly once by a join, and presented in the `X-Play-Seat` header. A missing
token, a wrong one, and a seat id from another room all answer the same
**`401 invalid_seat_token`**.

| Method & path | Auth | Body | Returns |
|---------------|------|------|---------|
| `POST /api/tools/{game}/play/rooms` | session | `{ label?, format, starting_life?, max_players? }` | **`201`** `PlayJoinResponse` — open a table. The host is seated immediately at `seat_index` 0 (named from their username, `Host` when they have none), so the answer already carries a seat and its token. `format` is `commander` (40 life) or `constructed` (20) — `422` otherwise, and `422` for `starting_life` outside `1..=999`, `max_players` outside `2..=6` (default 4) or a `label` over 60 chars. `409` when the host already has `MAX_OPEN_ROOMS_PER_HOST` (20) rooms that aren't `finished` — each open room is an in-memory table, so the cap counts what is *open* and closing one frees a slot |
| `GET /api/tools/{game}/play/rooms` | session | — | `{ data: PlayRoomSummary[] }` — the tables you host **or** hold a seat in (one query over both), most recently active first. `?status=lobby\|playing\|finished` narrows (`422` otherwise); `?limit` clamps to `1..=50` |
| `GET /api/tools/{game}/play/rooms/{code}` | none (optional session) | — | `PlayRoomSummary` — **public**: the join page has to render the table before the visitor has any credential. Nothing secret rides it (a seat's token hash, decklist and hand are all elsewhere). `viewer_seat` is filled in when the caller is signed in and holds a seat. `404` unknown code |
| `DELETE /api/tools/{game}/play/rooms/{code}` | session (host), per-IP limited | — | `204` — close the table. **Anyone else, seated or not, gets a `404`**, so a shared code never confirms a room's existence to someone who can't act on it. The row is deleted (seats cascade) *before* the sockets are told, each of which receives a `closed` frame and is closed `4004` |
| `POST /api/tools/{game}/play/rooms/{code}/join` | none (optional session) | `{ name?, seat_token? }` | `PlayJoinResponse` — take (or re-take) a seat, in a fixed resolution order: (1) a `seat_token` matching a seat of this room re-takes **that** seat with the token unchanged (a reload must not cost you your chair); (2) otherwise a signed-in caller who already holds a seat re-takes it with a **rotated** token (a new device: the old token stops *authenticating*, but a socket already open on the other device is **not** closed — a socket authenticates once, at `hello`, so that tab plays on and only fails when it next reconnects, `4003`, after which the SPA re-joins); (3) otherwise a new seat, which needs the room to still be a lobby (`409`), a free chair below `max_players` (`409` "this table is full", the lowest free `seat_index`, re-read inside the transaction) and a name. A guest must send `name`; a signed-in caller falls back to their username, but an explicit name always wins. Names are trimmed, `1..=32` characters and profanity-checked like a username (`422`) |
| `POST .../rooms/{code}/seats/{seat_id}/deck` | seat token (+ session for `source: "deck"`) | `{ source: "deck", deck_id }` \| `{ source: "precon", slug }` \| `{ source: "text", text }` | `PlaySeatView` — resolve a decklist into `CardDef`s **once** and store it on the seat, so starting the game needs no catalog query. Lobby only (`409`). `source: "deck"` needs the caller's session *and* the seat to be that same account (`404`, never a 403 — `load_deck`'s own rule); `precon` is any published slug (`404`); `text` goes through the shared `deck_import` text grammar, resolving each name to the newest printing. A deck contributes `quantity + foil_quantity` copies (both finishes are the same card at a table). The **maybeboard** is **skipped first** — not counted, not looked up, and an unknown name inside one does not fail the load (a stored deck's `is_maybeboard` column decides, whatever the section is called; a pasted list's `Maybeboard` / `Considering` header). Everything else is brought to the table: a commander to the command zone (only in a `commander` room — elsewhere it is shuffled in), a **companion** section (`Companion`/`Companions` — `is_companion_section_name`, beside `deck_zone`) to the command zone in **every** format (`CardDef.is_companion`, not a commander), a **sideboard** section (a precon's `side` board) to the seat's hidden sideboard (`CardDef.is_sideboard`); a precon never has a companion (MTGJSON has no companion board). `422` a list with no card for the deck proper (only a sideboard / companion is "no cards to play with"), more than `MAX_DECK_CARDS` (400) cards **in all — deck, command zone, companion and sideboard together** (counted from the **quantities**, before any card is built, so `9999x Island` is refused by arithmetic), or **unresolved names — listed, up to ten, with the rest counted** rather than silently shrinking the deck (a sideboard / companion name included). Loading always clears `ready` |
| `POST .../rooms/{code}/seats/{seat_id}/ready` | seat token | `{ ready }` | `PlaySeatView` — readying without a deck is a `422` ("ready" is a promise about a list); un-readying is always allowed. Lobby only (`409`) |
| `DELETE .../rooms/{code}/seats/{seat_id}` | seat token **or** host session | — | `204` — get up, or (as the host) ask someone to. Lobby only (`409`); the host may not remove their **own** seat (`409` — close the table instead). That seat's sockets get a `closed` frame and close `4004` |
| `GET .../rooms/{code}/ws` | first frame | — | **WebSocket upgrade** (below). The room must exist (`404` before the upgrade); nothing else is checked here, because a browser WebSocket can carry no headers |

Every write that changes who is at the table pushes a fresh `lobby` frame at everyone watching
the room socket, so a lobby page never polls.

`PlayRoomSummary = { id, code, game, label, format, starting_life, max_players, status,
seats, viewer_seat, created_at, updated_at }` and `PlaySeatView = { id, seat_index,
display_name, is_host, is_user, is_assistant, ready, connected, deck_source, deck_name,
deck_card_count, commanders, sideboard_count, companions }` are **one shape for both transports** — the REST reads and the socket's `lobby`
frame build them through the same `summary_from`, so a page that polled and a page that was
pushed can't disagree. `viewer_seat` is the seat held by whoever the summary was built for
(`null` for a stranger or a spectator) and is the only per-reader field; `connected` and
`is_user` are the live socket count and "backed by an account"; `is_assistant` marks an
**assistant seat** (the user's AI assistant, seated and played over MCP — never a socket, so
its `connected` is `false` in a lobby; `is_user` is `false` and `is_host` never true for it;
`PlaySeatSnapshot.is_assistant` carries the same flag on the table); `deck_card_count` is the
deck proper (library + command zone; `null` while nothing is loaded), `commanders` names the
commanders going to the command zone, `companions` the companions going there too (public, never
in `commanders` or the count), and `sideboard_count` the cards the list brings in its sideboard
(`0` while nothing is loaded) — so a tile reads "60 + 15". `PlayJoinResponse = { room, seat, seat_token }` — the token is shown
**once**. `status` is `lobby` / `playing` / `finished` (`PlayRoomStatus`).

### Room socket

`GET /api/tools/{game}/play/rooms/{code}/ws` — JSON text frames both ways, every shape ts-rs
exported as `Play*` from `api/src/play/types.rs`, which *is* this protocol's contract (there is
no OpenAPI for it). Client frames are `PlayClientMessage`, server frames `PlayServerMessage`,
both `#[serde(tag = "type", rename_all = "snake_case")]`.

**The handshake.** The first frame must be `hello` within 10s (`HELLO_TIMEOUT`) or the socket
closes `4001`. A `seat_token` that names a seat of this room makes the connection **that
seat**; one that names none closes `4003` (a stale token must be visible to the player, not
silently demote them); **no token at all is a spectator** — a first-class thing here, which
sees exactly the public view and is refused any action (`error { code: "spectator" }`). Two
tabs of the same seat are two connections: presence is a seat property (`connected`) and only
the 0↔1 transitions are logged, but a private `peek` goes back to the *socket that asked*.

| Client → server | Meaning |
|-----------------|---------|
| `hello { seat_token }` | The credential. Answered with `lobby` while the room hasn't started, otherwise `snapshot`. A second `hello` is a no-op that re-sends that opening frame — and, being a snapshot request, shares `resync`'s throttle |
| `action { id, action }` | One `PlayAction` (below). `id` is echoed on the matching `error` so a client can attribute a rejection; the server does not ack a success — the `patch` is the ack |
| `start` | Host only, lobby only. Its own frame rather than an action because it needs the database (the seat rows and their stored decklists); everything after it is pure |
| `resync` | "I saw a version gap" — answered with a fresh `snapshot`, at most one per 2s (`RESYNC_INTERVAL`) per connection; a second inside that window is answered `error { code: "too_fast" }` instead, because a snapshot is the most expensive thing the cheapest frame can ask for |
| `ping` | Answered `pong`. The server's own keepalive is a **protocol-level WebSocket ping** every `PING_INTERVAL` (30s), which the peer's stack answers without the page seeing it — the server never sends an unsolicited `pong` |

| Server → client | Meaning |
|-----------------|---------|
| `lobby { room, viewer_seat }` | The room as `PlayRoomSummary`, on hello, after **every** REST write that changes the table while it is still a lobby, and when a seated socket connects or disconnects while it is still a lobby (a lobby has no table to record presence on, so the `connected` dots move only with a fresh summary) |
| `snapshot { snapshot }` | `PlaySnapshot` — the whole table for this viewer: `{ version, status, format, starting_life, viewer_seat, seats, cards, turn, table, log, winner }`, with the last `SNAPSHOT_LOG` (100) log entries. Sent on hello once playing, on `resync`, and to everyone on `start`. Built and queued under the table lock, so a `patch` can never arrive ahead of the snapshot it is a delta from |
| `patch { patch }` | `PlayPatch` — one applied action as this viewer sees it: `{ version, status, seats, cards, removed, turn, table, log, winner }` (`table` always in full, like `turn`). `seats` carries every changed seat in full, `cards` every changed card this viewer may see, `removed` every changed card they may *no longer* see (left the table, or went somewhere hidden — indistinguishable on purpose) |
| `peek { peek }` | `PlayPeek { cards, kind }` — the private answer to `look_top` (top first) or `search_library` (library order). To the one socket that asked, never to the seat |
| `error { id, code, message }` | A rejected action or a protocol error (codes below). Never fatal on its own |
| `pong` | — |
| `closed { reason }` | Sent just before a server-initiated close, so the SPA can say *why* |

**What one viewer may see** is decided in `play/view.rs` and nowhere else. A **library** is a
count (`library_count`) to everyone, its owner included — the order is the secret, and a
`peek` is a one-off, not a change in visibility — except its **shown top**:
`PlaySeatSnapshot.library_top` (ids, top first; the same for every viewer, spectators and the
owner included) lists the cards a `reveal_top` showed that are still the top of the library in
that order, or the top card while `keep_top_revealed` is on, and each of those is in `cards` as
a whole `PlayCardView` with `zone: "library"` and `revealed: true`;
`PlaySeatSnapshot.keeps_top_revealed` says whether the standing rule is on (public — the log
announces it — and the same for every viewer). A card that enters that
prefix arrives in a patch's `cards` for everyone; one that leaves it (still in the library) is
in everyone's `removed`. A shown top's `revealed: true` is the view's (the zone says it is a
library card); a hand card's `revealed` is told apart from it by `zone: "hand"`, and neither
`reveal_hand` nor `reveal_top` / `keep_top_revealed` touches the other. A **hand** is `hand`
(ids, in order) + its count for its own seat, and `hand_count` plus only the cards that viewer
may see for everyone else: those `revealed` to the table, and — for a seat, never a spectator —
those the owner showed to *that seat* with `show_hand` (`PlayCardView.shown_to`). `shown_to` is
the whole list on the owner's own cards and, for anyone else, filtered to their own seat id
(`[me]` = "shown to you privately", `[]` with `revealed: true` = revealed to the table), so
nobody learns who *else* was shown a card. Both end the moment the card leaves the hand (any
move, the sideboard included, or a mulligan — whose re-minted ids reach every viewer's
`removed`), and when its owner **concedes** (the hand stays, hidden again: an out seat can't
act to stop a reveal; one version, the log line `"<seat> conceded…"` unchanged); neither covers
a card drawn later. Seeing a hand card is reading only: `clone_card` answers `wrong_zone` for a
hand card the actor can read, and every other card-addressed action needs the actor to control
it. A changed card a viewer may not see lands in its patch's `removed` (as after a draw) —
except for a private show (a `show_hand`, or a concede ending one): an unseen card goes in
`removed` only for the seats it was shown to, and every other viewer's patch carries nothing
about those cards, not even their ids (the log says how many, never which). Card ids are
random per room but stable for a card's life on the table outside a randomisation, so a viewer
who once saw a card can recognise its id later (e.g. in its `removed` when the card goes back
to the library). A **sideboard** (`PlayZone` `sideboard` — the cards a seat brought from outside
the game) is `sideboard` (ids, in arrival order) + `sideboard_count` for its own seat, and **only**
`sideboard_count` for everyone else — opponents, spectators and an assistant seat alike (`sideboard:
[]`); nothing there is ever revealed, and a card moving into it is `removed` in everyone else's
patch. `PlayCardDef.is_sideboard` is load-time only (it marks a stored decklist's sideboard
card): `start_game` clears it on every table card, so a card fetched from a sideboard and later
revealed or played carries exactly a main-deck copy's def. **Battlefield / graveyard / exile / command** are public, except a face-down
battlefield card, which its controller sees whole and everyone else receives as a `PlayCardView`
with **`def: null`** — an id with no identity. A spectator sees what "everyone else" sees. Card
ids (`PlayCardView.id`) are random `u32`s minted per room, **never catalog ids**, and stable —
except that **every action that randomises a library's order re-mints the ids it randomises**
(`shuffle` and `mulligan` the whole library, the redrawn hand included; `bottom_random` the cards
it moves): an id a client held for one of them (a revealed top, a hand card) arrives in
`removed`, and the card, if still visible, under its new id in `cards` — so no card can be
followed by id through a randomisation. A client must never assume a library card keeps its id
across those. A **face-down card in exile** is seen whole only by the one seat in its
`PlayCardView.visible_to` (`number | null` — sent to every viewer; `null` while face down in
exile = nobody may look, and `null` on every other card): everyone else, **its owner too**
when it is not that seat, gets `def: null`, `face_index: 0`, `power_toughness: null`,
`counters: {}`, `x: 0`, `y: 0`, `tapped`/`revealed: false`, `attached_to: null`,
`controller` = `owner`, with `id`, `owner`, `zone`, `face_down: true` and `visible_to` kept.
The same **re-mint** also runs in both face-down directions: a card going face down (exile or
battlefield) out of a hidden zone — a library outside its shown top, an unrevealed hand, a
sideboard — and a face-down card (exile or battlefield) going back into a hand, library or
sideboard comes back under a **new id**, so no id ties a face-down card to the card it is.
In every re-mint the old id rides `removed` only for a viewer whose view could hold it (every
viewer for a shown top, a mulligan's old hand or a face-down card; the owner alone for a hand,
sideboard or peeked library source; nobody for an unseen library card); the new one rides
`cards` for a viewer who may see it and is **never** in `removed` — a viewer that may not see
the re-minted card is told nothing about it. The catalog id
is on `PlayCardDef.card_id`, which is what the image URL is built from (`has_image` false, or no
`card_id` at all, means the client renders a text card). The **log is public and leak-free**: a
card the table was never shown is "a card", a face-down permanent is "a face-down card", a draw
says how many and not what, a scry logs only that it happened, and a move between the sideboard
and a hand or library (or face down onto the battlefield) is "a card" — a card is named only when
it lands somewhere public or came from somewhere public. A companion is an ordinary public
command-zone card with `def.is_companion` (`is_commander` false — no commander damage). A `PlayLogEntry.kind` is
`action` (something a seat did), `chat`, `system` (not attributed to a seat's action: the start,
presence, the end) or **`random`** — the outcome of something the engine drew for a seat (`roll`,
`flip_coin`, `random_from_hand`, `random_card`, `random_player`; never a shuffle or
`bottom_random`, which have no outcome to announce), so a client can surface it to the whole
table.

**Counters, casts, designations.** `PlayCardView.counters` rides any visible card — counters
live only on cards in a public zone, so one in a graveyard, exile or the command zone is seen
by every viewer, spectators included, and a face-down permanent keeps its counters for everyone.
`PlayCardView.commander_casts` (`0` for every non-commander, and zeroed for a face-down card
seen by anyone but its controller — it would be a tell) counts casts from the command zone.
`PlaySeatSnapshot.counters` is the seat's player counters (free-text names, at most 12),
`PlaySeatSnapshot.flags` its `PlaySeatFlag`s (`["citys_blessing"]`, sorted). `PlaySnapshot.table`
/ `PlayPatch.table` is `PlayTableState = { monarch: SeatId | null, initiative: SeatId | null,
day_night: "day" | "night" | null }`, public and carried in full by every snapshot and patch.
A new game starts with `table` cleared and every seat's `flags` empty. Every one of these keys
is `#[serde(default)]`, so a table persisted before it existed still loads.

**Versions and resync.** `PlaySnapshot.version` is the table's version; every applied action
bumps it by **exactly one** and produces one `patch` per connection. A client that receives a
patch whose version isn't its own `+ 1` must send `resync` and adopt the snapshot rather than
guess — that ordering rule is the whole reason there are no acks and no replay buffer.

`PlayAction` is `{ "type": "<snake_case>", … }`. The engine validates **ownership and shape,
never Magic's rules**: a seat acts only on cards it controls (the battlefield by `controller`,
every other zone by `owner` — and a face-down exiled card also by its `visible_to` seat), changes only its own totals, and everything but `chat` requires
`status: playing` (`not_playing`) and a seat that hasn't conceded (`seat_out`) — except that a
host who is out keeps `set_active` and `end_game`, so a host's concession never strands the
table. **A change that leaves its total where it was** — `life`, `player_counter`,
`commander_damage`, `counter`, `commander_cast` at a floor or a cap (a "−" at zero, an increment
at the ceiling, removing a counter the card doesn't have) — and a `set_seat_flag` /
`set_day_night` to the value it already has are refused with `invalid`, each with its own
message saying why (in the rows below — "life is already at its minimum", "that counter is
already at zero", "that commander hasn't been cast", "it is already day", …; a
`set_designation` the actor already holds / doesn't hold, "you already hold that" / "you don't
hold that"): no version, no log line.

| Action | Rules & bounds |
|--------|----------------|
| `draw { n }` | `1..=30` (`MAX_DRAW`), clamped to what the library holds |
| `shuffle` | Fisher–Yates over the actor's library; every card in it gets a fresh id (the old shown top's ids in everyone's `removed`) |
| `mulligan { hand_size }` | Hand back into the library, shuffle, draw `hand_size` (`<= MAX_HAND_SIZE`, 30); every card of the merged library gets a fresh id **before** the redraw — the old hand's ids reach every viewer as `removed`, the new hand reaches its owner as cards |
| `move_card { card, zone, placement?, x?, y?, face_down?, face? }` | A card the actor controls, **not** one in a library (that is the next action). Ordered zones take `placement` — `PlayPlacement` is `"top"` (default) / `"bottom"` / `{ "from_top": n }` (1-based: `1` is the top, `7` puts six cards above it; a shorter zone puts it on the bottom; `0` or more than `MAX_DECK_CARDS` (400) is `invalid`, checked before anything moves) — `library[0]` and `graveyard[0]` are the tops, a hand and the sideboard append (a `placement` into the sideboard is ignored, though still validated). A card put into a library is logged by where it **actually** landed: "… put a card on top of / on the bottom of / 7th from the top of their library" ("a card" unless it came from a public zone); the battlefield takes `x`/`y` fractions — **neither** given = the auto-layout (`engine::layout`): the first free slot of the row for the card's type (creatures top, then enchantments / planeswalkers / battles / anything else, then artifacts, lands bottom; a **face-down** card always the creature row, so its row can't leak what it is), one given = the other at `0.5`. Only the battlefield is the controller's — **every other destination is the owner's zone**, so a borrowed permanent goes to its owner's graveyard. Entering or leaving the battlefield untaps, detaches (both ways), resets to face 0 unless `face_down` (or `face`); leaving it also puts `x`/`y` back to `0.5` (a stale position would fingerprint the card wherever it goes next — a re-minted morph included); **every** other change of zone lands the card on face 0 too (a card turned over in hand never shows its back in a graveyard, on a shown library top or when drawn back), while a move within one zone keeps its face; **any** change of zone clears the card's counters (`commander_casts` stays) — into or out of the sideboard included — and so does an exile → exile move that leaves a card face down. `face` (optional; absent = `0`, backward compatible) enters the battlefield **face up** showing that `def.faces` index — a modal double-faced card played as its back; the auto-layout row is read off that face and the log adds "as <face name>"; an index the card doesn't have is `invalid` (a back face exists iff `def.faces.length > 1`, `toggle_face`'s test); ignored for any other destination, with `face_down: true`, and for a card the actor can't read (a face-down exiled card its owner may not look at — so accept-or-refuse never says whether it has a back). **A token leaving the battlefield is deleted**. `face_down: true` is honoured onto the battlefield and into **exile** (the owner's exile, face down, face 0, `visible_to` = the actor; logged "… moved a card to the exile face down"), ignored anywhere else; an exile → exile move of a face-down card keeps it face down with its `visible_to` unless `face_down: false`; any other move out of exile clears both. A face-down exiled card may be moved by its owner **or** its `visible_to` seat (onto the mover's battlefield, any other zone the owner's — its owner's sideboard only by its owner). Going face down out of a hidden zone (a library outside its shown top, an unrevealed hand, a sideboard), and a face-down card (exile or battlefield) going to a hand, library or sideboard, **re-mint** the id (above; the whole card moves to the new id, `commander_casts` included) and are logged "a card". The **sideboard** is reached with this action alone: out of the actor's own sideboard to any zone (a wish, a companion-style cast), and into it (appended) only a card the actor **owns** that is not a token (every `create_token` — the token dialog's emblems, dungeons, helper cards and "any card" copies too — and every `clone_card` copy is one) — a token or a borrowed permanent is `not_sideboardable`, nothing changes. Another seat's sideboard card is `no_such_card` here and for **every** action that names a card (exactly as a made-up id), and on the actor's own sideboard card every other card action is refused — `wrong_zone` for the actions that address a card where it sits (`toggle_face` included — its owner already sees both faces), `no_such_card` for `reorder_top` / `bottom_random` (their ids must come from the last peek, which never shows a sideboard). Out of the sideboard onto the battlefield `face` applies exactly as from a hand (face down, the log still says "a card"); into it, `face` is ignored and the card waits on face `0` |
| `move_library_card { … }` | The same, for a card a `look_top` / `search_library` showed the actor, or one it shows the whole table (its `library_top`) — a card of the actor's own that is not in the library is `wrong_zone`; an own card no peek showed, **any card of another seat's** (whatever zone it is in — checked before the zone, so the answer never probes where it is) and a made-up id all answer `no_such_card` (never `not_your_card`: no existence oracle). Moving it within the library drops it from the peek and keeps the rest of the peek addressable. `face_down: true` into exile (hideaway) works as for `move_card` — under a new id unless the card is on the shown top. Into the actor's own **sideboard** it follows `move_card`'s rule (owned, not a token — `not_sideboardable` otherwise — landing on face `0`) |
| `reorder_top { cards }` | Put those cards back on top in that order — they must be exactly the current top *n*, each once |
| `bottom_random { cards }` | Put those cards on the bottom of the library in a random order the **engine** draws (its RNG — the client neither chooses nor learns it): each once (`invalid`), each shown to the actor by `look_top` / `search_library`, or in their shown top (`library_top`), and still in their library — anywhere in it, not only the top — or `no_such_card` (an unshown own card, another seat's library card and a made-up id answer alike); the rest of the library keeps its order and its ids, the moved cards get **fresh ids** (an old one that was shown is in everyone's `removed`), drop out of the peek and the reveal, and the rest of the peek stays addressable. Logged as a count only ("… put 3 cards on the bottom of their library in a random order") |
| `move_from_library { n, zone, from?, face_down? }` | **No look**: `n` cards (`1..=30`, clamped to what is there; an empty library succeeds with "… tried to put 3 cards from an empty library into their graveyard" / "… tried to exile 1 card from an empty library") straight off the `from` end (`PlayLibraryEnd`: `"top"` default / `"bottom"`) of the actor's **own** library into `zone` — `graveyard` / `exile` / `battlefield` / `hand` (`library` / `command` / `sideboard` are `invalid`, refused before anything moves — a blind move never fills the sideboard; a shown card goes there with `move_library_card`). From the top the cards leave top-first, each onto the top of an ordered zone in turn (so the deepest lands on top of the graveyard, as if milled one at a time); from the bottom the bottom-most leaves first. `face_down: true` only with `battlefield` or `exile` (else `invalid`): onto the battlefield each arrives face down in the creature row (manifest); into exile each lands in the actor's exile face down with **nobody** allowed to look (`visible_to: null` — the actor did not see it either; its owner can hand the look on with `let_look`). Either way a card the table was not shown on top gets a **new id** (the old one in nobody's `removed` unless a peek held it — then its owner's), and a shown top card keeps its id. Battlefield arrivals are auto-placed (no `x`/`y`), controlled by the actor, untapped, face 0. No `peek` — nothing is answered privately; each moved id drops out of the peek and the reveal alone. One log line: a public destination names the cards (at most ten, then "and N more") — "Ann put the top 3 cards of their library into their graveyard: A, B, C", "Ann exiled the bottom card of their library: A", "Ann put the top card of their library onto the battlefield: A" — a hidden one only counts them: "… into their hand", "… onto the battlefield face down", "Ann exiled the top card of their library face down" |
| `reveal_top { n }` | Show the top `n` (`1..=30`, clamped) cards of the actor's library to the **whole table**, in place, replacing an earlier reveal (an empty library is `invalid`); `n: 0` stops it (`invalid` "nothing is revealed" when nothing is). Logged with the names: "Ann revealed the top 3 cards of their library: A, B, C" / "Ann stopped revealing the top of their library". It lasts while those cards stay on top in that order — a draw, shuffle, mulligan, a card put into the library from another zone or a `reorder_top` of them ends it; a card leaving the top (a mill, playing it) or put on the bottom by `bottom_random` drops out alone, and the rest stays shown while it still forms the top (a `bottom_random` of the second of three revealed cards leaves just the first shown) |
| `keep_top_revealed { on }` | The standing "play with the top card of your library revealed" (Future Sight, Courser of Kruphix): while on, whatever card is on top is shown to everyone; `invalid` if unchanged. Logged "Ann is playing with the top card of their library revealed" / "Ann is no longer playing …" — each new top card is not announced (the table sees it) |
| `set_position { card, x, y }` | Battlefield only, fractions clamped to `0..=1`, **not logged** (a drag must not narrate itself) |
| `tap { card, tapped }` / `untap_all` | Battlefield only; `untap_all` covers everything the actor controls |
| `toggle_face { card }` | Flip to the other `def.faces` entry (a single-faced card is unchanged); not in a sideboard; a face-down exiled card is `wrong_zone`. On a card the table can't read — an unrevealed hand card (one shown to a seat included) or a face-down permanent — it is a **private read**: one version, **no log line** ("transformed" / "turned over" — or any line, since the SPA offers it only for a card with a back — would say whether the hidden card is double-faced), and the card reaches only the viewers who may read it (`Changes::readers_only`) — everyone else gets neither its id in `removed` nor a face-down permanent's unchanged scrubbed view in `cards`, only the version moving; a publicly readable card is logged "… transformed X" / "… turned X over" |
| `set_face_down { card, face_down }` | Battlefield (its controller), or exile: a face-up exiled card turned face down by its owner (`visible_to` = the owner, named in the log, id kept, its counters cleared — a face-down exiled card carries none, and they don't come back when it is turned up); a face-down one turned face up by its owner or its `visible_to` seat (public, `visible_to: null`, named). The ownership check runs first: a card the actor's view does not hold (a library id, another seat's unrevealed hand or sideboard card) is `no_such_card`, like a made-up id, one it sees but neither holds nor may look at `not_your_card`, and `wrong_zone` only a card the actor holds in another zone. Setting the face it already shows is a step, not a refused no-op, in both zones |
| `let_look { card, seat }` | Hand the look at a face-down exiled card to `seat` (any seat at the table, the actor included — else `no_such_seat`) or to nobody (`seat: null`). Its owner or its current `visible_to` seat only. The ownership check runs first: a card the actor's view does not hold (a library id, another seat's unrevealed hand or sideboard card) is `no_such_card`, like a made-up id, one it sees but neither holds nor may look at `not_your_card`, and `wrong_zone` only a card the actor holds that is not face down in exile. A seat that is `out` is `invalid` "that seat is out of the game" (as `give_control` and `set_active` answer; a looker that concedes later keeps the look but, out, can't act). Handing it to whoever already has it is `invalid` "you may already look at that card" / "that seat may already look at that card" / "nobody may look at that card already". Logged naming the seats, never the card ("… let Bob look at a face-down card in exile" / "… may now look at …" / "… let nobody look at …") |
| `counter { card, name, delta }` | Free-text counter name, `1..=24` chars (`MAX_COUNTER_NAME`), non-zero delta (`\|delta\| <= 1000`); a result `<= 0` removes the key, the total caps at 9999 (`MAX_TOTAL`); a step that changes nothing is `invalid` "that card has none of that counter to remove" / "that counter is already at its maximum". A card carries at most `MAX_CARD_COUNTERS` (12, the player counters' bound) names: a **new** name past that is `invalid` "a card can carry at most 12 kinds of counter", and a new name must also hold no control character and be at most 48 bytes (`MAX_PLAYER_COUNTER_NAME_BYTES`; else `invalid` "that counter name is out of bounds") — a name the card already carries always moves, so a table saved before those bounds keeps working. The name is stored as typed (trimmed, case kept). On a card the actor controls in a **public** zone — battlefield, graveyard, exile or command (a suspended card's `time` counters go on after it lands in exile; a companion there too); checked first by `table::tracked_card` over `view::knows_of` (the view's own readability rule): a card the actor's view does not hold — an unshown library card, another seat's sideboard or unrevealed hand card — is `no_such_card`, like a made-up id; a readable card in a hidden zone — a hand card (its own, or one revealed), the actor's own sideboard card, a library top shown by `reveal_top` / `keep_top_revealed` (its owner's or any other seat's) — is `wrong_zone`; a **face-down card in exile** is refused there for every seat, before anything about the card is read — `wrong_zone` to its owner and its `visible_to` seat, `not_your_card` to everyone else (it carries no counters: turning one down clears them); then off the battlefield only the **owner** may (`not_your_card`). **Every zone change clears a card's counters** (`move_card` — into and out of the sideboard included — `move_library_card`, `move_from_library`, `draw`, `mulligan`: all through `moves::relocate` or clearing in place — CR 400.7); a move within one zone and `take_control` keep them. The log names the card unless it is a face-down permanent |
| `commander_cast { card, delta }` | Record a cast of the actor's **own** commander from the command zone (`delta` +1, −1 to correct): `commander_casts` moves, floored at 0, capped at `MAX_COMMANDER_CASTS` (99); the tax is `2 × commander_casts`. Owner only, wherever the card is (`not_your_card`); the card must be in a public zone, by the same check as `counter` (`table::tracked_card` over `view::knows_of`, before ownership: a card the actor's view does not hold — an unshown library card, another seat's sideboard or unrevealed hand card — is `no_such_card`; a readable one in a hidden zone — a hand card, the owner's own sideboard, a library top shown by `reveal_top` / `keep_top_revealed`, for its owner and every other seat alike — `wrong_zone`; a face-down card in exile as for `counter`, before the commander check, so the answer never says whether it is a commander), face up (`invalid` "that card is face down") and a commander (`invalid` "that card isn't a commander"); a step that changes nothing is `invalid` "that commander hasn't been cast" (`−` at 0) / "that cast count is already at its maximum". **Not a counter**: it survives every zone change — and a re-mint (a shuffle gives the commander a fresh id, its cast count moves with it; it is visible only to who may read the card — zeroed for a face-down permanent's non-controllers and a face-down exiled card's non-lookers — so it pairs no ids; `relocate`'s face-down re-mints keep it too); a `clone_card` copy starts at 0. Log: "Alice has cast Atraxa from the command zone 2 times (tax 4)" |
| `reveal { card, revealed }` | Hand only — shows a card to the table while it stays there |
| `reveal_hand { revealed }` | The actor's whole hand to the table (`true`) or back to hidden (`false`) in **one** action — one version, one log line, one frame on the socket's bucket. Flags the cards in the hand *now*: a card drawn later is not revealed. Logged by name ("Alice revealed their hand: A, B, C", at most 10 names then "and N more"; an empty hand succeeds as "… revealed their hand (no cards)", every time); revealing a non-empty hand every card of which is already revealed is a no-op and `invalid` ("your hand is already revealed"), like every other no-op; stopping logs "… stopped revealing their hand" and is `invalid` when no hand card is revealed |
| `show_hand { seat, cards, shown }` | Show hand cards to **one other seat only** (`shown: true`) or stop (`false`). `cards: null` = the whole hand as it is now (stopping: every hand card shown to that seat); a list = exactly those, each a card in the actor's hand (`no_such_card` / `not_your_card` / `wrong_zone` as `reveal`). `seat` must be another seat at the table (the actor → `invalid`, unknown → `no_such_seat`; an out seat is fine). Refused (`invalid`), changing nothing: an empty list, a repeated card, more cards than the hand, `shown` on an empty hand, a call that would change nothing. Per card (`shown_to`), until it leaves the hand or the owner stops; never extended to a later draw. Logged without names or which cards: "… showed their hand to Bob", "… showed 2 cards from their hand to Bob", "… stopped showing their hand to Bob", "… stopped showing 1 card to Bob" |
| `attach { card, to }` | Battlefield to battlefield, any controller (`to: null` detaches). Refuses self-attachment and a loop. A target the actor's view does not hold (another seat's unrevealed hand or sideboard card, an unshown library card) is `no_such_card` before the zone answer; a readable one off the battlefield (a revealed hand card, a shown library top) `wrong_zone` |
| `take_control { card, x?, y? }` | The one legal reach across the table for a permanent: a battlefield card another seat controls moves to the actor's battlefield (at `x`/`y`, or with neither the auto-layout's slot for its visible type). Ownership doesn't move with it. The SPA's menu "Take control" sends neither (a drag onto my board sends the drop point). A card the actor's view does not hold — another seat's unrevealed hand or sideboard card, an unshown library card — is `no_such_card` (checked first, like a made-up id); a readable card off the battlefield (the actor's own sideboard card, a revealed hand card, a shown library top) `wrong_zone` |
| `give_control { card, to }` | The giving direction: a battlefield card the actor controls (`not_your_card` / `wrong_zone` / `no_such_card` as for any card) moves to seat `to`'s battlefield at the auto-layout slot for its visible type. `to` must be another seat (`invalid`), a real one (`no_such_seat`) and not `out` (`invalid`). Same body as `take_control`: ownership, tapped state, counters, face-down-ness and attachments are unchanged (a face-down card is then seen whole by its new controller only). Logged "A gave control of X to B". A sideboard card: another seat's is `no_such_card`, the actor's own `wrong_zone`; a face-down exiled card (owner or looker) `wrong_zone`, like any card off the battlefield; the receiver of a given card never owns it, so it can't put it in a sideboard (`not_sideboardable`) and the owner can't move it until it leaves the battlefield or comes back |
| `create_token { name, card_id?, type_line?, power_toughness?, colors, x?, y?, count }` | `1..=20` copies (`MAX_TOKEN_COUNT`); a seat owns at most 400 live tokens (`MAX_SEAT_TOKENS` = `MAX_DECK_CARDS`: the tokens it owns on the battlefield, `clone_card` copies included — a token leaving the battlefield is deleted, freeing its room), and a request that would pass that is `invalid` "a seat can have at most 400 tokens on the table", nothing made (never cut short); copies at `x`/`y` each nudged apart, with neither each in the next free auto-layout slot of the row for its `type_line`, side by side; a number still reads and an absent field is `null` (backward compatible); `name`/`type_line` bounded at 120 chars. `card_id` is a catalog token printing when one was picked from the search, otherwise the token renders as a text card |
| `clone_card { card }` | Copy, as a token the actor owns and controls, any card the actor can **see** (`view::sees_def`) on any seat's battlefield, graveyard, exile or command zone. A card it may not see (another seat's face-down permanent or unrevealed hand card, any library card outside its owner's shown top) is `no_such_card`, exactly like a made-up id; a hand card it may see is `wrong_zone`, and so is a card shown on top of a library (`library_top` — readable by every seat, but a library is not a zone a copy comes out of). A **sideboard** card is never copied: another seat's is `no_such_card` (before any other answer — `sees_def` is false for every seat but the owner), the actor's own `wrong_zone` (not a public zone — a copy would show the table a hidden card). A copy of the actor's own permanent lands beside it; anything else takes the auto-layout slot on the actor's battlefield. Carries the `def` (a token, never a commander) and, from a battlefield source only, `face_index`, `power_toughness` and face-down-ness — never counters (a battlefield copy included — a copy doesn't copy counters), `commander_casts` (the copy starts at 0), attachments or tapped state. Logged "A copied B's X" / "A copied X from B's graveyard" (a face-down card stays "a face-down card"). A **face-down exiled card** follows the same rule: `sees_def` lets only its `visible_to` seat read it, so everyone else — its owner too, when the owner may not look — is `no_such_card`; the seat that may look may copy it, and the copy (a public face-up token) shows the table the card, so the line names it ("A copied X from B's exile"); the original stays face down. Leaving the battlefield deletes it. It counts towards the seat's 400 live tokens (`create_token`'s cap): at the cap it is `invalid` "a seat can have at most 400 tokens on the table" |
| `life { delta }` | The actor's **own** life. Non-zero, `\|delta\| <= 1000` (`MAX_LIFE_DELTA`; beyond it `invalid` "that life change is out of bounds"), total clamped to `-999..=9999`; a step at the floor/ceiling that changes nothing is `invalid` "life is already at its maximum" / "life is already at its minimum" |
| `player_counter { name, delta }` | **Bounded free text**: the name is trimmed, internal whitespace collapsed, lowercased (`"  Rad "` → `rad`), 1–24 characters and at most 48 bytes after that (`MAX_COUNTER_NAME` / `MAX_PLAYER_COUNTER_NAME_BYTES`), no control characters (else `invalid` "that counter name is out of bounds"). `PLAYER_COUNTERS` (`poison`, `energy`, `experience`, `rad`, `ticket`, `speed`, `storm`, `ring` — the Ring's temptation level) are **suggestions** only. A seat holds at most `MAX_PLAYER_COUNTERS` (12) non-zero names — a 13th new one is `invalid` "a seat can track at most 12 player counters", moving an existing one is fine, and one taken to 0 frees its slot. Floors at 0 (the key is removed), clamps at 9999; a step that changes nothing is `invalid` "that counter is already at zero" (`−` at 0) / "that counter is already at its maximum" |
| `commander_damage { from_seat, delta }` | Damage the actor **took** from `from_seat`'s commander — stored on, and written by, the seat that took it, keyed by source (as at a real table); floors at 0, caps at 9999, a step that changes nothing is `invalid` "that commander damage is already at zero" (`−` at 0) / "that commander damage is already at its maximum", and deliberately does not move life |
| `set_designation { designation, held }` | `designation`: `monarch` / `initiative` (`PlayDesignation`). `held: true` — the actor takes it (from whoever held it; any seat still in the game); already holding it is `invalid` "you already hold that". `held: false` — only the current holder gives it up, else `invalid` "you don't hold that". Recorded only: nothing draws or ventures. Log: "Alice became the monarch" / "Alice took the initiative" / "Alice is no longer the monarch" / "Alice gave up the initiative" |
| `set_seat_flag { flag, on }` | `flag`: `citys_blessing` (`PlaySeatFlag`). The actor's **own** seat only; setting it to what it already is is refused (`invalid` "you already have the city's blessing" / "you don't have the city's blessing"). Log: "Alice has the city's blessing" / "Alice no longer has the city's blessing" |
| `set_day_night { value }` | `value`: `day` / `night` / `null` (clears; an absent field reads as `null`). Any seat still in the game; unchanged is `invalid` "it is already day" / "it is already night" / "it is already neither day nor night". Log: "Alice made it day" / "… made it night" / "Alice cleared day/night" |
| `pass_turn` | To the next seat still in the game; turn number up, phase back to `untap` |
| `set_phase { phase }` | `untap` / `upkeep` / `draw` / `main1` / `combat` / `main2` / `end` — a shared pointer, never a gate |
| `set_active { seat }` | **Host only** (an out host included); points the turn at a seat without counting a turn. A seat that is out is `invalid` |
| `roll { sides, count? }` / `flip_coin` | `2..=1000` sides, `count` `1..=20` dice (`MAX_DICE`; missing = 1); every result is drawn by the **engine** and goes to the log, where the whole table reads it — one `random`-kind line: one die keeps "… rolled a d6: 4", several read "… rolled 3d6: 4, 2, 6 (total 12)"; "… flipped a coin: heads" |
| `random_from_hand { count, outcome }` | The **actor's own** hand only (no seat parameter): the engine picks `count` cards (`1..=20`, `MAX_RANDOM_CARDS`, else `invalid`; then clamped to the hand size) uniformly without replacement over the whole hand (a revealed card, or one shown to a seat, included — its visibility never weighs the pick), in random order, then `outcome` `discard` (owner's graveyard, top) / `exile` (owner's exile) — through the ordinary face-up move, so every move side effect holds (a reveal or a `show_hand` show ends as the card leaves the hand; and, as for a hand card moved face up into a graveyard or exile, no re-mint: the table watches it land) — or `reveal` (they stay in the hand, `revealed` — the very flag `reveal` / `reveal_hand` set, so the card renders, and ends, exactly like theirs; any `shown_to` is left as it was) — exactly those three, never the sideboard or a library. An empty hand is `invalid` ("your hand is empty") and changes nothing; so is `reveal` on a non-empty hand every card of which is already revealed (`invalid` "your hand is already revealed", `reveal_hand`'s own no-op refusal) — a partly revealed hand is drawn over whole, a pick already revealed staying so. One `random` line naming the picked cards (names only, never a hand position), its count the cards actually moved: "… discarded 2 cards at random: Forest, Island", "… exiled a card at random from their hand: …", "… revealed a card at random from their hand: …" |
| `random_card { seat, zone, cards? }` | **Announces only — nothing moves, no card changes** (whoever's pile it is; the owner then moves the named card the ordinary way). `zone` is `graveyard` or `exile` (anything else `invalid`), of any seat (`no_such_seat` for an unknown one; an out seat's pile too). `cards` (missing = the whole zone) proposes the candidates — "a *creature* card at random": each once (`invalid`), at most 100 (`MAX_RANDOM_CANDIDATES`), each in that seat's that zone — else `wrong_zone` for a card the actor can see elsewhere, `no_such_card` for one it can't or a made-up id. Only cards a spectator may read are candidates (`view::sees_def` with no viewer — the view's one readability rule, which the log's `hidden_label` asks too; one named that isn't is `invalid` "the table can't see that card"); none = `invalid` ("there is no card there to pick"). So a **face-down exiled card** is never picked or named — not even when the actor is its owner or its `visible_to` seat (eligibility is the public's view, not the actor's) — and naming one in `cards` is that same `invalid` (its back and id are on the table for everyone, so the refusal tells nobody anything the pile didn't). A `sideboard` zone is `invalid` like any other non-pile, and another seat's sideboard card in `cards` is `no_such_card` like a library card or a made-up id (the actor's own sideboard card, which it knows is there, `wrong_zone`). The engine draws among them in the zone's order; one `random` line: "… picked a card at random from Bob's graveyard: Grizzly Bears" ("their" for the actor's own), with a subset "… at random from 3 of the 7 cards in Bob's graveyard: …" — the 7 counts only the cards everyone can read there (a face-down exiled card never counts), so the announced odds say nothing about the face-down ones |
| `random_player { opponent? }` | **Announces only** (it does not set the active seat): the engine picks a seat not `out` (with `opponent: true`, never the actor; missing = `false`); none = `invalid`. One `random` line: "… picked a player at random: Cara" / "… picked an opponent at random: Cara" |
| `chat { text }` | `1..=500` chars after trimming (`MAX_CHAT`). The one action the engine allows outside `playing` and from a seat that is out — which in practice means **after** the game ends: a lobby has no `RoomState` for an action to reach, so a `chat` sent before `start` is answered `not_playing` on the wire. If chat in the lobby is ever wanted, it needs a frame of its own, not a rule change here |
| `look_top { n }` / `search_library` | Answered with a private `peek`; the log says only that it happened |
| `concede` | The actor drops out (still watching). With one seat left the game **finishes** with that seat as winner (the turn untouched); otherwise, if the actor held the turn, it passes on exactly as `pass_turn` would (next seat still in, turn number up, phase `untap`) in the same version. A designation the seat held is left **unclaimed** (`table.monarch` / `table.initiative` → `null`; nothing passes on automatically); its `flags` stay. All of it is one log line ("Alice conceded — the monarch is unclaimed — Bob wins", "Bob conceded — Cara's turn (turn 4)") |
| `end_game { winner? }` | **Host only** (an out host included); `status` becomes `finished` and the table is read-only apart from chat |
| `move_cards { cards, zone, placement?, face_down? }` | `move_card` for many cards as **one** action: `1..=400` distinct ids (`MAX_BATCH_CARDS` = `MAX_DECK_CARDS`, so any one zone of a seat's own deck fits; an empty list, a repeat or more than 400 is `invalid`; a `from_top` of 0 or past 400 is `invalid` as for `move_card`), each checked by `move_card`'s own check (`moves::check_move`: a library card and another seat's sideboard card are `no_such_card` — the library stays peek-only — another seat's unrevealed hand card `no_such_card` too (`controlled`: any card the actor's view does not hold, before ownership), another seat's card it can see `not_your_card` (`controlled` → `answers_to`: a face-down exiled card answers to its owner and its `visible_to` seat), and into a `sideboard` only an owned non-token card, else `not_sideboardable`), **all or nothing**: every id is checked against the table *before* anything moves, so one bad id refuses the batch and nothing changes. Each card then goes through the one log-free move body, `moves::relocate` (owner's zone off the battlefield, tokens deleted, attachments detached, resets, the peek cleared when a card enters a library from elsewhere). No `x`/`y` and no `face`: battlefield arrivals enter on their front face and take the auto-layout one after another, never sharing a slot. `face_down` is `move_card`'s one rule (`moves::going_face_down`): `true` puts every card face down onto the battlefield (creature row) or into **exile** — each face down with the actor as the one seat that may look, exactly as `move_card` — and a face-down exiled card re-ordered within exile stays down unless `false`. Each card is concealed by its own move (a revealed or privately shown hand card stops being either), and its re-mint's old id reaches exactly the viewers a single `move_card` would tell (`held_by` plus `private_to`). A card's own move may **re-mint** it (a hidden card going face down, a face-down card going back into a hand / library / sideboard — `relocate`'s rule): that re-keys that card alone, rides `Changes::reminted` as for a single move (every viewer's patch follows it, the old id told only to who held it), and the batch follows the new id; so a later frame naming the old id is `no_such_card`. For an ordered zone (library, graveyard, exile, command) the list is the moved block's final **top-to-bottom** order — `top` (default) leaves the first listed on top, `bottom` the last listed at the very bottom, `{ from_top: n }` puts the block in **contiguously**, in list order, with the first listed n-th from the top of the zone **as it stands without the batch's own cards** (clamped: past the zone's end the block lands at the bottom, still in list order) — graveyard top to bottom `[A, B, C, D]` with `[A, B]` at `from_top: 3` is `[C, D, A, B]` — and each destination list takes its own cards as its own run from that depth (an ordered zone off the battlefield is the **owner's**: a borrowed permanent's card goes home, at depth n of its owner's library, without pushing the actor's cards deeper); a hand, battlefield or sideboard appends in list order. A card already in `zone` is moved as `move_card` moves it (out and back in at the placement; on the battlefield re-slotted and reset). One version, one log line: **one card is exactly `move_card`** (same body, same line — "Alice put a card 4th from the top of their library"); two or more name up to 6 (`NAMED_BATCH_CAP`) cards when every one may be named ("Alice moved Forest, Island and Swamp to the graveyard"), else a count — with the source zone when all left one zone, and whose ("Alice moved 7 cards from their hand to the sideboard"; a looker moving face-down cards out of another seat's exile: "… from Bob's exile …") — exile face down says so ("Alice moved 2 cards from their hand to the exile face down") — and into a library say where, as a single move does ("Alice put 7 cards from their hand on top of their library", "… on the bottom of …", "… 3rd from the top of …", whose library: `their` / `Bob's` / `their owners'`). A frame of 400 ids is ~4.4 KB, far inside the socket's 64 KiB frame cap |
| `tap_cards { cards, tapped }` | `tap` for many battlefield cards (`1..=400` distinct, each checked as `tap` checks one — `not_your_card` / `wrong_zone` / `no_such_card` — all or nothing). Like `tap` (which refuses no no-op), a card already in that state is not refused (left as it is, still named / counted). One log line: one card is exactly `tap`'s ("Alice tapped Forest"), up to 6 nameable cards are named ("Alice tapped Forest and Island"), else a count ("Alice untapped 8 cards"; any face-down card in the batch makes it a count) |
| `counter_cards { cards, name, delta }` | `counter` for many cards in **public zones** (the battlefield, a graveyard, exile face up, the command zone — as `counter`): the name and delta checked as for `counter` (first), then every card by `counter`'s own check (`cards::countable` = `table::tracked_card` — unreadable `no_such_card`, a readable card in a hidden zone `wrong_zone`, a face-down exiled card `wrong_zone` to who it answers to and `not_your_card` to anyone else — then the holder) (all or nothing, `1..=400` distinct). A card the step would not change (none of that counter to remove, already at the ceiling) is **skipped**; a card the step would put a **new** name on past its cap of 12 (or a new name out of bounds) refuses the **whole** batch with `counter`'s own `invalid` — it would change, so it is never skipped, and nothing is half-applied; the batch is refused with `counter`'s own `invalid` ("that card has none of that counter to remove" / "that counter is already at its maximum") only when it would change **no** card — so a batch of one refuses exactly what `counter` does. One log line over the cards that changed: one is exactly `counter`'s, total included; several have no totals — "Alice added 1 +1/+1 counter on each of Bear and Elf" / "… on each of 9 cards" |
| `redraw_hand { n? }` | Shuffle the hand into the library, then draw `n` (`null` = as many as the hand held, capped at 30; an explicit `n` over `MAX_HAND_SIZE` is `invalid`), clamped to the library — `mulligan`'s body (`hand_into_library_and_draw`), so the whole library is re-minted exactly as a mulligan's (one `Changes::reminted` mechanism), worded honestly: "Alice shuffled their hand into their library and drew 7 cards". An empty hand is allowed (a shuffle, then a draw of `n`, 0 by default). Clears the peek |

`error.code` is the engine's `ActionError::code()` — `not_playing`, `not_lobby`, `host_only`,
`no_such_seat`, `no_such_card`, `not_your_card`, `wrong_zone`, `seat_out`, `no_deck` (a `start`
naming the seat that hasn't loaded one), `too_few_seats`, `invalid`, `not_sideboardable` (a
token or a card the actor doesn't own sent into a sideboard) — plus the socket's own
`bad_frame` (unreadable JSON), `spectator`, `too_fast` and `no_such_room`. `message` is the
same error's `Display`, written to be shown to a player as-is. **`no_such_card` is no oracle:** every action that names a card answers it — the code and the message a made-up id gets — for any card the actor's view does not hold (`view::knows_of`: an unshown library card, another seat's unrevealed hand or sideboard card), **before** any zone or ownership answer; `not_your_card` / `wrong_zone` only ever describe a card the actor can see (a public one, a hand card revealed or shown to it, a shown library top). A remembered id therefore never says whether the card is still in that hand or was the one re-minted face down.

**Close codes.** The `4xxx` application codes are what the SPA
(`web/src/lib/playSocket.ts`) reads as "final, do not reconnect"; anything else is a transport
drop and is retried with backoff, which is exactly why the two failures that are the
*server's* fault sit outside that range:

| Code | Why |
|------|-----|
| `4001` | No `hello` within 10s, or a first frame that wasn't one |
| `4003` | A seat token that names no seat of this room |
| `4004` | The room was deleted, or this seat was removed (`CLOSE_ROOM_GONE`) |
| `4008` | Flooding — `MAX_CONSECUTIVE_REJECTS` (200) refused frames in a row |
| `1011` | A database error behind the `hello` lookup. Deliberately **not** `4003`: the token may be perfectly good, and the SPA must come back rather than drop the seat. Preceded by `closed { reason: "internal" }` |
| `1001` | Nothing received for `IDLE_TIMEOUT` (90s), so the peer is gone and must stop holding its seat "connected". The SPA's own ping every 25s keeps a live tab well clear of it |

Every server-initiated close sends its `closed { reason }` frame first, and the socket keeps
**reading** the peer until that has flushed — a socket closed with unread bytes in its receive
queue is reset, and a reset would take the close code with it.

**Throttle.** The per-IP and per-user HTTP limiters run on the upgrade request and never again,
so the socket carries its own per-connection token bucket over **every inbound frame** —
`action`, `hello`, `resync`, `ping`, a binary frame, and text that doesn't parse alike:
`FRAME_RATE` 20 frames/second sustained, `FRAME_BURST` 40 at once. Over it the frame is
**refused with `error { code: "too_fast" }`** (echoing the action's `id` when it had one)
rather than dropped silently, and a client that ignores that 200 consecutive times is closed
`4008`. On top of the bucket, a snapshot request (`resync`, or a repeated `hello`) is limited
to one per 2s per connection, because it is the one frame whose answer is the whole table.
Inbound messages and frames are capped at 64 KiB (`MAX_FRAME_BYTES`) by the upgrade itself —
tungstenite's default is 64 MiB, which is not a bound a socket outside both HTTP limiters may
keep. A peer that has gone away without a close frame is noticed by the write failing, by its
missing answer to the 30s protocol ping, or at the latest by the 90s idle close; its seat's
presence clears either way.

## Dataset mirror

Optional public endpoints (`handlers::mirror`), wired **only when `MIRROR_ENABLED=true`**
(off by default — an enabled mirror is a public read proxy to the upstream dataset
hosts; rationale + trade-offs in `docs/tradeoffs.md`). Each dataset route streams the file
from its fixed upstream host on demand — no disk persistence, the same fetch-and-serve
model as `CDN_MODE` — stamping its own CDN-cacheable `Cache-Control` (preserved by the shared
`public_cache_layer`). A fronting CDN only *absorbs* these repeats once a **Cache Rule**
marks `/api/mirror/*` edge-eligible — the deploy guides fold it into the honor-origin
catalog rule ([self-hosting.md](./self-hosting.md#behind-a-cdn-cloudflare) *Behind a CDN (Cloudflare)*); without that rule Cloudflare bypasses
`/api/…` by default, so every consumer pull re-streams from upstream. The
`kind`/path inputs are sanitised (host-locked, no traversal). The MTGJSON route forwards
`If-None-Match` and relays the upstream `304`, so an unchanged file stays a cheap
conditional.

TCGCSV's dated price **archives** (`archive/…`) are the one mirror route cached
**`immutable`** (a year): `prices-{date}.ppmd.7z` is fixed once published, unlike the live
JSON beside it. The short meta TTL was actively wrong there — the historic price
backfill's first run walks ~900 archive days and **each day is a distinct URL fetched once
per walk**, so no shared cache ever serves a repeat *within* one walk, and a one-hour TTL
has long expired before the next self-host walks; the year-long cache is also what absorbs
the gap-aware backfill's later healing walks (issue #655). Pinning a *missing* day is not
a risk: an unpublished day is a `404`, which `public_cache_layer` marks `no-store`.

| Method & path | Returns |
|---------------|---------|
| `GET /api/mirror/scryfall/bulk-data` | Scryfall's bulk-data catalog JSON, **unparsed** |
| `GET /api/mirror/scryfall/sets` | Scryfall's sets listing |
| `GET /api/mirror/scryfall/file/{kind}` | the named Scryfall bulk file (`kind` validated), **as served** — i.e. still gzipped |
| `GET /api/mirror/scryfall/sld-drops` | the current Secret Lair drop snapshot (curated titles + collector numbers) as JSON, served from this origin's in-memory drop store (a strong content `ETag`, so an unchanged snapshot is a `304`) |
| `GET /api/mirror/spellbook/combos` | the combo database (issue #683) as this origin holds it: every stored combo as one gzipped JSONL line of `spellbook::model::ComboRecord`, streamed from the tables; strong `ETag` (derived from the upstream export's tag the origin last imported — kept through a later running/errored import, so the tables still held keep serving; a content hash when upstream sent no tag) → `304`; **`404` until the origin has completed an import**; a rebuild landing under an in-flight stream errors that transfer rather than ending it short |
| `GET /api/mirror/mtgjson/AllPrintings.json.gz` | MTGJSON's `AllPrintings` gzip (ETag-conditional) |
| `GET /api/mirror/tcgcsv/{*path}` | the TCGCSV path proxied through (catalog / prices / daily archives; `archive/…` is cached a year `immutable`, everything else keeps the 1-hour meta TTL) |
| `GET /api/mirror/fingerprints/{game}` | the visual-scanner match index for `game` as a compact binary payload (`application/octet-stream`), so other instances **import** it instead of hashing card images |
| `GET /api/mirror/currency` | the daily USD reference-rate (FX) feed proxied **verbatim** from the upstream provider (Frankfurter), so consumers pull exchange rates from this origin instead of the provider; shares the 1-hour meta TTL |

**Scryfall bulk files are gzipped JSONL** (one dataset object per line), advertised by the
catalog as `jsonl_download_uri` + `compressed_size` — the pre-2026-07 plain JSON array
(`download_uri` + `size`) is still read if it reappears. They are served as
`Content-Type: application/gzip` with **no `Content-Encoding`**, so no HTTP layer inflates
them for us: `scryfall::client::json_lines` sniffs the gzip magic byte and inflates the
stream itself, and the mirror deliberately proxies the compressed bytes through untouched
(inflating at the mirror would multiply every consumer's transfer). Consequences worth
knowing: the import progress bar counts **wire** bytes against `compressed_size`, and every
field of a bulk-catalog entry is **optional** in our model — one dataset missing a URL must
not fail the whole catalog for the others, since cards, rulings, art tags and oracle tags all
start from this one document (a required field there took every Scryfall import down when upstream
renamed it). `scryfall::client`'s `#[ignore]`d `live_bulk_catalog_parses_and_streams` test is
the manual canary for this contract: `cargo test -- --ignored live_bulk_catalog`.

The **fingerprint** route is not an upstream proxy: it serializes this origin's own
in-memory index (built by the operator's `FINGERPRINT_BUILD_ENABLED` instance) into a
self-describing little-endian payload — `magic "TCGLFP01"` · `algo_version i32` ·
`count u32` · then `count` records of `id_len u16` · `external_id` · `face_index i32` ·
`32-byte pHash` (see `catalog::fingerprint_sync`). It carries a strong content `ETag`, so
a consumer with the current index gets a bodyless `304`. A self-host with
`FINGERPRINT_IMPORT_ENABLED=true` (default) pulls this on the sync interval, version-gates
it against its own `FINGERPRINT_ALGO_VERSION`, and replaces its local `card_fingerprint`
rows in one transaction — the ~3–4 MB MTG index is fetched **once per change**, so every
ordinary self-host runs the scanner while fetching **zero** card images.

The **spellbook/combos** route is the third origin-only re-serve (issue #683): Commander
Spellbook's bulk export is one ~650 MB JSON document (~28 MB gzipped) and the source asks for
sparse traffic, so only the mirror origin (`SYNC_FROM_UPSTREAM=true`) fetches and parses it
(`spellbook::ingest`, streamed through the `spellbook::stream` splitter — never buffered
whole) and every other instance imports this route's compact snapshot instead
(`COMBOS_SYNC_ENABLED`, default on, on the card-sync tick). The snapshot is the tables
streamed as gzipped JSONL — one gzip member per chunk, ids resolved first and each chunk's
connection released before the send, the card export's two-phase drain — behind a strong
`ETag` derived from the upstream document's own tag (what the origin's last **completed**
import recorded in `ingest_state`), so a consumer's conditional pull is a `304` on an
unchanged day and the tag survives origin restarts. It answers `404` until an import has
completed, so a consumer can never import an empty or unvouched snapshot and version-lock it.

The **sld-drops** route is likewise not an upstream proxy: it re-serves this origin's own
in-memory Secret Lair drop snapshot as JSON (the shape of `scryfall/sld_drops.json`, one
`sets[]` entry per scraped gallery — `sld`'s drops and `slz`'s print-treatment sections). Those
curated titles aren't in the bulk card API, so the **mirror origin** (`MIRROR_ENABLED`)
scrapes Scryfall's galleries daily (`scryfall::sld_scrape::GALLERY_SETS`) and installs the fresh
snapshot into its drop store; every **other** instance imports it from this route daily
(`scryfall::sld_sync`, on by default via `SLD_DROPS_IMPORT_ENABLED`) rather than scraping
Scryfall itself. Both fall back to the committed `sld_drops.json` only on first boot (when no
snapshot has been persisted yet); a restart reseeds from the DB-persisted snapshot
(`scryfall::sld_persist`), so it serves the last-good drops, not the committed seed. A scrape
of the primary `sld` gallery that yields no drops (a markup change) is rejected, so a broken
scrape never wipes the good table; a secondary gallery (`slz`) that fails keeps its last-good
sections instead. Only `mtg/sld` is required of an imported snapshot — a consumer accepts one
without `slz` (an older mirror), and that set is then simply not drop-grouped. Version-gated by
a strong content `ETag` (a bodyless `304` when unchanged).

The **currency** route *is* an upstream proxy passthrough (like the TCGCSV / MTGJSON routes):
it re-serves the upstream FX provider's daily JSON **verbatim** under the metadata TTL. A default
self-host (a mirror consumer) points its rate cache at this route
(`currency::CurrencyRates::from_config`, chosen unless `SYNC_FROM_UPSTREAM=true` or the instance
is itself the mirror origin), so — exactly like the card datasets — it never contacts the FX
provider directly. Catalog values stay canonical USD on the wire; these rates are display-only,
cached ~12h per instance, and an unreachable feed still falls open to a labelled USD conversion.
